//! A household written the way Season writes it, read as the calendar's
//! items, and the contract's promises kept over it.

use app_items::{AppItem, AppItems, Span};
use app_items_conformance::Seeded;
use document_items::Document;
use event::Color;
use futures_util::{FutureExt, StreamExt};
use loro::{LoroDoc, LoroMap};
use time::{Date, TimeOfDay};

use super::*;

fn day(text: &str) -> Date {
    text.parse().expect("a date")
}

fn map(doc: &LoroDoc, root: &str, id: &str) -> LoroMap {
    doc.get_map(root).ensure_mergeable_map(id).expect("map")
}

/// Season's layout (its `src/model/mod.rs`): a block of steps, a meal of
/// blocks, and a plan of `<date>:<slot>` cells.
fn household(doc: &LoroDoc) {
    // Rice keeps (it is prepped on Sunday); the sauce is made at mealtime.
    for (id, keeps, mins, wait) in [("rice", 4_i64, 10_i64, 20_i64), ("sauce", 0, 5, 10)] {
        let block = map(doc, "blocks", id);
        block.insert("name", id).expect("name");
        block.insert("keeps", keeps).expect("keeps");
        let steps = block.ensure_mergeable_movable_list("steps").expect("steps");
        let step = steps.insert_container(steps.len(), LoroMap::new()).expect("step");
        step.insert("mins", mins).expect("mins");
        step.insert("wait", wait).expect("wait");
    }
    let meal = map(doc, "meals", "m1");
    meal.insert("name", "Teriyaki bowl").expect("name");
    let slots = meal.ensure_mergeable_map("slots").expect("slots");
    slots.insert("s0", "rice").expect("slot");
    slots.insert("s1", "sauce").expect("slot");
    let plan = doc.get_map("plan");
    plan.insert("2026-12-14:dinner", "m1").expect("plan");
    plan.insert("2026-12-15:dinner", "m1").expect("plan");
    doc.commit();
}

fn season() -> (Season, LoroDoc) {
    let document = Document::local();
    household(&document.doc);
    let doc = document.doc.clone();
    (Season::new(document), doc)
}

#[test]
fn a_planned_dinner_is_a_timed_meal_that_opens_in_season() {
    let (season, _) = season();
    let items = season.between(day("2026-12-14"), day("2026-12-14"));
    let meal = items
        .iter()
        .find(|item| item.id == "season:meal:2026-12-14:dinner")
        .expect("the dinner");
    assert_eq!(meal.app, "season");
    assert_eq!(meal.title, "Teriyaki bowl");
    assert_eq!(meal.color, Color::Success);
    assert_eq!(meal.link, "season://plan/2026-12-14/dinner");
    assert!(matches!(meal.span, Span::Timed { .. }), "a dinner has its usual hour");
}

#[test]
fn the_cooking_ends_when_the_meal_begins() {
    let (season, _) = season();
    let items = season.between(day("2026-12-14"), day("2026-12-14"));
    let at = |id: &str| -> (TimeOfDay, TimeOfDay) {
        match items.iter().find(|item| item.id == id).map(|item| item.span) {
            Some(Span::Timed { start, end }) => (start, end),
            other => panic!("{id} is timed, not {other:?}"),
        }
    };
    let (_, cook_end) = at("season:cook:2026-12-14:dinner");
    let (meal_start, _) = at("season:meal:2026-12-14:dinner");
    assert_eq!(cook_end, meal_start);
}

#[test]
fn the_sunday_prep_and_the_saturday_shop_come_with_the_week() {
    let (season, _) = season();
    let items = season.between(day("2026-12-12"), day("2026-12-13"));
    let ids: Vec<&str> = items.iter().map(|item| item.id.as_str()).collect();
    assert_eq!(
        ids,
        ["season:shop:2026-12-13", "season:prep:2026-12-13"],
        "named for the Sunday they are for"
    );
    assert_eq!(items[0].date, day("2026-12-12"), "the shop is on the Saturday");
    assert_eq!(items[0].span, Span::AllDay, "the shopping is the day's");
    assert_eq!(items[1].link, "season://prep/2026-12-13");
}

#[test]
fn an_empty_household_has_nothing_and_a_window_backwards_has_nothing() {
    let empty = Season::new(Document::local());
    assert!(empty.between(day("2026-01-01"), day("2026-12-31")).is_empty());
    let (season, _) = season();
    assert!(season.between(day("2026-12-20"), day("2026-12-10")).is_empty());
}

#[test]
fn nothing_is_ever_written_to_the_household() {
    let (season, doc) = season();
    let before = doc.oplog_vv();
    let _ = season.between(day("2026-01-01"), day("2026-12-31"));
    let _ = season.changes();
    assert_eq!(doc.oplog_vv(), before);
}

#[test]
fn a_change_to_the_household_is_heard() {
    let (season, doc) = season();
    let mut changes = season.changes();
    assert!(changes.next().now_or_never().flatten().is_some(), "told how things stand");
    assert!(changes.next().now_or_never().flatten().is_none());
    doc.get_map("plan").insert("2026-12-16:dinner", "m1").expect("plan");
    doc.commit();
    assert!(changes.next().now_or_never().flatten().is_some(), "told of the new dinner");
    assert!(
        season
            .between(day("2026-12-16"), day("2026-12-16"))
            .iter()
            .any(|item| item.id.starts_with("season:meal"))
    );
}

fn seeded() -> Seeded<Season> {
    let (season, doc) = season();
    Seeded {
        store: season,
        first: day("2026-12-13"),
        last: day("2026-12-15"),
        change: Box::new(move || {
            doc.get_map("plan").insert("2026-12-17:dinner", "m1").expect("plan");
            doc.commit();
        }),
    }
}

app_items_conformance::suite!(seeded);

#[test]
fn what_cannot_be_held_is_left_out() {
    let item = season_schedule::Item {
        id: "season:meal:x".into(),
        kind: Kind::Meal,
        title: "x".into(),
        date: SeasonDate::from_calendar_date(2026, Month::December, 14).expect("a date"),
        when: When::AllDay,
        who: Vec::new(),
        deep_link: "season://plan/2026-12-14/dinner".into(),
    };
    let item: AppItem = app_item(&item).expect("an all-day meal");
    assert_eq!(item.span, Span::AllDay);
}
