//! What each gesture means, as plain functions: dragging to move or
//! reschedule, dragging an edge to resize, the scope of an edit to a
//! recurring event, dropping a to-do on the grid, and stepping between days.
//! The screen only reports where the pointer went; these say what that does.

use event::{Change, EventAction, EventId, Scope};
use time::{Date, Duration, Instant, When, Zone, Zones};
use todo::{Placed, TodoAction, TodoId};

use crate::item::{Item, Moment, Source};

/// The calendar's views.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum View {
    #[default]
    Planner,
    Day,
    Week,
    Month,
}

impl View {
    pub const ALL: [View; 4] = [View::Planner, View::Day, View::Week, View::Month];

    pub fn label(self) -> &'static str {
        match self {
            View::Planner => "Planner",
            View::Day => "Day",
            View::Week => "Week",
            View::Month => "Month",
        }
    }

    /// The word the device store keeps the choice by.
    pub fn key(self) -> &'static str {
        match self {
            View::Planner => "planner",
            View::Day => "day",
            View::Week => "week",
            View::Month => "month",
        }
    }

    pub fn from_key(key: &str) -> Option<View> {
        View::ALL.into_iter().find(|view| view.key() == key)
    }
}

/// The day a view shows after stepping `by` pages: a day, a week or a month
/// at a time (a month keeps the day where it can).
pub fn step(view: View, anchor: Date, by: i64) -> Date {
    match view {
        View::Planner | View::Day => anchor.plus_days(by).unwrap_or(anchor),
        View::Week => anchor.plus_days(7 * by).unwrap_or(anchor),
        View::Month => {
            let months = i64::from(anchor.year()) * 12 + i64::from(anchor.month()) - 1 + by;
            let (year, month) = (
                i32::try_from(months.div_euclid(12)).unwrap_or(anchor.year()),
                u8::try_from(months.rem_euclid(12) + 1).unwrap_or(1),
            );
            let day = anchor.day().min(time::month_length(year, month));
            Date::new(year, month, day).unwrap_or(anchor)
        }
    }
}

/// The first and last day a view needs events for.
pub fn days_of(view: View, anchor: Date) -> (Date, Date) {
    match view {
        View::Planner | View::Day => (anchor, anchor),
        View::Week => {
            let first = crate::grid::week_start(anchor);
            (first, first.plus_days(6).unwrap_or(first))
        }
        View::Month => {
            let weeks = crate::grid::month_weeks(anchor);
            let first = weeks.first().copied().unwrap_or(anchor);
            let last = weeks.last().and_then(|week| week.plus_days(6)).unwrap_or(anchor);
            (first, last)
        }
    }
}

// ── Dragging in time ────────────────────────────────────────────────

/// Minutes a drag snaps to.
pub const SNAP: u16 = 15;

/// Pixels a minute is drawn as.
pub const PX_PER_MINUTE: f64 = 1.0;

/// A minute rounded to the nearest quarter hour.
pub fn snap(minute: i64) -> i64 {
    (minute + i64::from(SNAP) / 2).div_euclid(i64::from(SNAP)) * i64::from(SNAP)
}

/// The minute of the day a pointer `y` pixels down a column is at, snapped
/// and kept inside the day (the last quarter hour is the latest start).
pub fn minute_at(y: f64) -> u16 {
    let minute = snap((y / PX_PER_MINUTE).round() as i64);
    u16::try_from(minute.clamp(0, 24 * 60 - i64::from(SNAP))).unwrap_or(0)
}

/// What the pointer is doing to an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grab {
    /// Holding the body, `offset` minutes after its start (on a later day's
    /// column too): the item follows.
    Move { offset: i64 },
    /// Holding the bottom edge: the end follows.
    Resize,
}

/// Where an item is after the pointer is released at `(day, minute)`: its
/// start and end. A move keeps the length and the grab point, so letting go
/// where it was held moves nothing; a resize keeps the start and never makes
/// it shorter than a quarter hour. An all-day item moves by whole days.
pub fn dropped(item: &Item, grab: Grab, day: Date, minute: u16) -> (Moment, Moment) {
    match grab {
        Grab::Move { .. } if item.all_day => {
            let by = day.days_after(item.start.date);
            (Moment::new(day, 0), item.end.plus_minutes(by * 1440))
        }
        Grab::Move { offset } => {
            let held = item.start.plus_minutes(offset);
            let by = snap(Moment::new(day, minute).minutes_after(held));
            let start = item.start.plus_minutes(by);
            // Held by its first day it stays in the day it is dropped on;
            // held by a later one it began on a day before.
            let start = if held.date == item.start.date {
                start.max(Moment::new(day, 0))
            } else {
                start
            };
            (start, start.plus_minutes(item.minutes()))
        }
        Grab::Resize => {
            // The edge is in the column of the day it ends on, which for a
            // party past midnight isn't the one it starts on.
            let on = if day == item.end.date { day } else { item.start.date };
            let shortest = item.start.plus_minutes(i64::from(SNAP));
            (item.start, Moment::new(on, minute).max(shortest))
        }
    }
}

/// `range` on the viewer's wall as the event's own `when`: in the zones it is
/// in, so New York's first Tuesday stays that when it is moved from Tokyo.
fn when_of(item: &Item, range: (Moment, Moment), zone: &Zone, zones: &impl Zones) -> Option<When> {
    if item.all_day {
        let days = u32::try_from(range.1.minutes_after(range.0) / 1440).ok()?.max(1);
        return Some(When::AllDay { first: range.0.date, days });
    }
    let start = range.0.instant(zone, zones)?.instant;
    let end = match &item.when {
        // Moved, not resized: it lasts as long as it did, whatever the clocks
        // do that night.
        Some(was) if range.1.minutes_after(range.0) == item.minutes() => start.plus(was.length()),
        _ => range.1.instant(zone, zones)?.instant,
    };
    let (starts_in, ends_in) = match &item.when {
        Some(When::Timed { start, end }) => (&start.zone, &end.zone),
        _ => (zone, zone),
    };
    let read = |own: &Zone, at: Instant| zones.zoned(own, at).or_else(|| zones.zoned(zone, at));
    When::timed(read(starts_in, start)?, read(ends_in, end)?)
}

// ── Recurring edits ─────────────────────────────────────────────────

/// What to ask before changing a recurring event: the three scopes, with
/// the words a person reads.
pub const SCOPES: [(Scope, &str); 3] = [
    (Scope::This, "This event"),
    (Scope::ThisAndFollowing, "This and following events"),
    (Scope::All, "All events"),
];

/// Whether changing the item needs the scope asked: a meeting of a series.
pub fn needs_scope(item: &Item) -> bool {
    item.is_recurring()
}

/// What an item can be done to: an app's cannot be touched, and a to-do is
/// moved, not edited.
pub fn can_edit(item: &Item) -> bool {
    !item.is_read_only()
}

/// Whether the edge that sets its end is in `day`'s column: only the last
/// day it touches has it.
pub fn can_resize(item: &Item, day: Date) -> bool {
    can_edit(item) && item.last_day() == day
}

/// The action that moves or resizes an item to `range`, for a chosen
/// `scope` (ignored for one that is not recurring). `new_id` names the later
/// half when a series is split.
pub fn move_action(item: &Item, range: (Moment, Moment), scope: Scope, new_id: &str, zone: &Zone, zones: &impl Zones) -> Option<EditOf> {
    match &item.source {
        Source::App { .. } => None,
        Source::Todo => {
            let start = range.0.instant(zone, zones)?;
            let length = Duration::minutes(range.1.minutes_after(range.0).max(i64::from(SNAP)));
            Some(EditOf::Todo(TodoAction::Place {
                id: TodoId(item.key.clone()),
                placed: Some(Placed { start, length }),
            }))
        }
        Source::Event { series, occurrence } => {
            let when = when_of(item, range, zone, zones)?;
            let change = Change {
                when: Some(when),
                ..Change::default()
            };
            Some(EditOf::Event(match series {
                Some(series) => EventAction::Edit {
                    id: EventId(series.clone()),
                    scope,
                    occurrence: *occurrence,
                    change,
                    new_id: (scope == Scope::ThisAndFollowing).then(|| EventId(new_id.to_string())),
                },
                None => EventAction::Edit {
                    id: EventId(item.key.clone()),
                    scope: Scope::All,
                    occurrence: None,
                    change,
                    new_id: None,
                },
            }))
        }
    }
}

/// The action that deletes an item (or some meetings of it).
pub fn delete_action(item: &Item, scope: Scope) -> Option<EditOf> {
    match &item.source {
        Source::App { .. } => None,
        Source::Todo => Some(EditOf::Todo(TodoAction::Place {
            id: TodoId(item.key.clone()),
            placed: None,
        })),
        Source::Event {
            series: Some(series),
            occurrence,
        } => Some(EditOf::Event(EventAction::Delete {
            id: EventId(series.clone()),
            scope,
            occurrence: *occurrence,
        })),
        Source::Event { series: None, .. } => Some(EditOf::Event(EventAction::Delete {
            id: EventId(item.key.clone()),
            scope: Scope::All,
            occurrence: None,
        })),
    }
}

/// An action for the event store or for the to-do store. Deleting a placed
/// to-do from the calendar only takes it out of time: the to-do stays.
#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::large_enum_variant, reason = "short-lived values, built and written in one gesture")]
pub enum EditOf {
    Event(EventAction),
    Todo(TodoAction),
}

/// Put a to-do on the grid at `(day, minute)`, for `length`.
pub fn place_todo(id: &str, day: Date, minute: u16, length: Duration, zone: &Zone, zones: &impl Zones) -> Option<TodoAction> {
    Some(TodoAction::Place {
        id: TodoId(id.to_string()),
        placed: Some(Placed {
            start: Moment::new(day, minute).instant(zone, zones)?,
            length,
        }),
    })
}

#[cfg(test)]
mod tests {
    use event::Color;
    use time::FixedZones;

    use super::*;

    fn day(text: &str) -> Date {
        text.parse().expect("a date")
    }

    fn item(source: Source, from: u16, to: u16) -> Item {
        Item {
            key: "studio:set:cya_2026-11-19".into(),
            title: "Standup".into(),
            color: Color::Primary,
            source,
            all_day: false,
            start: Moment::new(day("2026-12-11"), from),
            end: Moment::new(day("2026-12-11"), to),
            when: None,
        }
    }

    fn one_off() -> Item {
        item(
            Source::Event {
                series: None,
                occurrence: None,
            },
            540,
            600,
        )
    }

    fn meeting() -> Item {
        item(
            Source::Event {
                series: Some("standup".into()),
                occurrence: Some(day("2026-12-11")),
            },
            540,
            600,
        )
    }

    #[test]
    fn a_pointer_snaps_to_a_quarter_hour_inside_the_day() {
        assert_eq!([0.0, 6.0, 8.0, 540.0, 2000.0, -50.0].map(minute_at), [0, 0, 15, 540, 1425, 0]);
    }

    #[test]
    fn dragging_keeps_the_length_and_the_grab_point() {
        let moved = dropped(&one_off(), Grab::Move { offset: 20 }, day("2026-12-12"), 600);
        assert_eq!(
            moved.0,
            Moment::new(day("2026-12-12"), 585),
            "600 minus the 20 grabbed is 580, snapped to the nearest quarter hour"
        );
        assert_eq!(moved.1.minutes_after(moved.0), 60);
    }

    #[test]
    fn a_drag_across_midnight_carries_the_end_into_the_next_day() {
        let moved = dropped(&one_off(), Grab::Move { offset: 0 }, day("2026-12-11"), 1410);
        assert_eq!(moved.1.date, day("2026-12-12"));
    }

    #[test]
    fn resizing_keeps_the_start_and_never_goes_under_a_quarter_hour() {
        let longer = dropped(&one_off(), Grab::Resize, day("2026-12-11"), 660);
        assert_eq!(longer, (one_off().start, Moment::new(day("2026-12-11"), 660)));
        let shortest = dropped(&one_off(), Grab::Resize, day("2026-12-11"), 500);
        assert_eq!(shortest.1.minute, 555);
    }

    /// 22:00 on Friday to 02:00 on Saturday.
    fn party() -> Item {
        Item {
            start: Moment::new(day("2026-12-11"), 1320),
            end: Moment::new(day("2026-12-12"), 120),
            ..one_off()
        }
    }

    #[test]
    fn an_event_past_midnight_is_held_and_resized_by_its_second_day() {
        let party = party();
        // Held at 00:30 on the second day, 150 minutes after it starts.
        let grab = Grab::Move { offset: 150 };
        assert_eq!(
            dropped(&party, grab, day("2026-12-12"), 30),
            (party.start, party.end),
            "a click moves nothing"
        );
        let later = dropped(&party, grab, day("2026-12-13"), 90);
        assert_eq!(
            later,
            (Moment::new(day("2026-12-12"), 1380), Moment::new(day("2026-12-13"), 180)),
            "a day and an hour later"
        );
        let longer = dropped(&party, Grab::Resize, day("2026-12-12"), 180);
        assert_eq!(longer, (party.start, Moment::new(day("2026-12-12"), 180)));
        let ends_on_friday = dropped(&party, Grab::Resize, day("2026-12-11"), 1410);
        assert_eq!(ends_on_friday, (party.start, Moment::new(day("2026-12-11"), 1410)));
    }

    #[test]
    fn only_the_last_day_of_an_event_has_the_edge_that_ends_it() {
        let days = ["2026-12-11", "2026-12-12"].map(day);
        assert_eq!(days.map(|on| can_resize(&party(), on)), [false, true]);
        assert_eq!(days.map(|on| can_resize(&one_off(), on)), [true, false]);
        let until_midnight = Item {
            end: Moment::new(day("2026-12-12"), 0),
            ..party()
        };
        assert_eq!(days.map(|on| can_resize(&until_midnight, on)), [true, false]);
    }

    #[test]
    fn a_click_on_an_event_off_the_quarter_hour_moves_nothing() {
        let mut call = one_off();
        call.start = Moment::new(day("2026-12-11"), 550);
        call.end = Moment::new(day("2026-12-11"), 590);
        // The pointer, ten minutes into it, reads as the quarter hour next to it.
        let clicked = dropped(&call, Grab::Move { offset: 10 }, day("2026-12-11"), minute_at(560.0));
        assert_eq!(clicked, (call.start, call.end));
    }

    #[test]
    fn a_drag_past_the_top_of_the_day_stops_there() {
        let moved = dropped(&one_off(), Grab::Move { offset: 45 }, day("2026-12-12"), 15);
        assert_eq!(moved, (Moment::new(day("2026-12-12"), 0), Moment::new(day("2026-12-12"), 60)));
    }

    #[test]
    fn an_all_day_item_moves_by_whole_days() {
        let mut trip = one_off();
        trip.all_day = true;
        trip.start = Moment::new(day("2026-12-11"), 0);
        trip.end = Moment::new(day("2026-12-13"), 0);
        let moved = dropped(&trip, Grab::Move { offset: 0 }, day("2026-12-15"), 300);
        assert_eq!((moved.0.date, moved.1.date), (day("2026-12-15"), day("2026-12-17")));
    }

    #[test]
    fn only_a_meeting_of_a_series_asks_which_ones() {
        assert!(!needs_scope(&one_off()));
        assert!(needs_scope(&meeting()));
        assert_eq!(SCOPES.map(|(scope, _)| scope), [Scope::This, Scope::ThisAndFollowing, Scope::All]);
    }

    #[test]
    fn moving_a_meeting_edits_its_series_in_the_chosen_scope() {
        let range = (Moment::new(day("2026-12-11"), 600), Moment::new(day("2026-12-11"), 660));
        let edit = move_action(
            &meeting(),
            range,
            Scope::ThisAndFollowing,
            "standup@2026-12-11",
            &Zone::utc(),
            &FixedZones,
        );
        let Some(EditOf::Event(EventAction::Edit {
            id,
            scope,
            occurrence,
            new_id,
            change,
        })) = edit
        else {
            panic!("an edit: {edit:?}")
        };
        assert_eq!(
            (id.0.as_str(), scope, occurrence),
            ("standup", Scope::ThisAndFollowing, Some(day("2026-12-11")))
        );
        assert_eq!(new_id, Some(EventId("standup@2026-12-11".into())), "a split names the later half");
        assert!(change.when.is_some());
        let this = move_action(&meeting(), range, Scope::This, "unused", &Zone::utc(), &FixedZones);
        assert!(matches!(
            this,
            Some(EditOf::Event(EventAction::Edit {
                new_id: None,
                scope: Scope::This,
                ..
            }))
        ));
    }

    #[test]
    fn a_one_off_whose_id_is_not_a_uuid_moves_by_its_own_id() {
        let range = (Moment::new(day("2026-12-11"), 600), Moment::new(day("2026-12-11"), 660));
        let edit = move_action(&one_off(), range, Scope::This, "x", &Zone::utc(), &FixedZones);
        assert!(
            matches!(&edit, Some(EditOf::Event(EventAction::Edit { id, scope: Scope::All, .. })) if id.0 == "studio:set:cya_2026-11-19"),
            "{edit:?}"
        );
    }

    #[test]
    fn another_apps_item_is_never_edited() {
        let app = item(
            Source::App {
                app: "season".into(),
                link: "/season/meal/1".into(),
            },
            1080,
            1140,
        );
        let range = (app.start, app.end);
        assert!(!can_edit(&app));
        assert_eq!(move_action(&app, range, Scope::All, "x", &Zone::utc(), &FixedZones), None);
        assert_eq!(delete_action(&app, Scope::All), None);
    }

    #[test]
    fn moving_a_placed_todo_places_it_and_deleting_it_only_unplaces() {
        let todo = item(Source::Todo, 540, 600);
        let range = (Moment::new(day("2026-12-12"), 840), Moment::new(day("2026-12-12"), 930));
        let Some(EditOf::Todo(TodoAction::Place { placed: Some(placed), .. })) =
            move_action(&todo, range, Scope::All, "x", &Zone::utc(), &FixedZones)
        else {
            panic!("a place")
        };
        assert_eq!(placed.length, Duration::minutes(90));
        assert!(matches!(
            delete_action(&todo, Scope::All),
            Some(EditOf::Todo(TodoAction::Place { placed: None, .. }))
        ));
    }

    #[test]
    fn deleting_a_meeting_names_the_series_and_the_scope() {
        let gone = delete_action(&meeting(), Scope::This);
        assert!(matches!(
            gone,
            Some(EditOf::Event(EventAction::Delete {
                scope: Scope::This,
                occurrence: Some(_),
                ..
            }))
        ));
    }

    #[test]
    fn views_step_by_their_own_page() {
        let from = day("2026-01-31");
        assert_eq!(step(View::Day, from, 1), day("2026-02-01"));
        assert_eq!(step(View::Week, from, -1), day("2026-01-24"));
        assert_eq!(step(View::Month, from, 1), day("2026-02-28"), "a month keeps the day where it can");
        assert_eq!(step(View::Month, day("2026-01-15"), -1), day("2025-12-15"));
        assert_eq!(days_of(View::Week, day("2026-12-11")), (day("2026-12-07"), day("2026-12-13")));
        assert_eq!(View::from_key("week"), Some(View::Week));
    }

    #[test]
    fn dropping_a_todo_on_the_grid_places_it_there() {
        let action = place_todo("t", day("2026-12-11"), 600, Duration::minutes(30), &Zone::utc(), &FixedZones);
        assert!(matches!(action, Some(TodoAction::Place { placed: Some(placed), .. }) if placed.length == Duration::minutes(30)));
    }
}
