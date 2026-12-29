//! What each gesture means, as plain functions: dragging to move or
//! reschedule, dragging an edge to resize, the scope of an edit to a
//! recurring event, dropping a to-do on the grid, where a new event starts,
//! the keys, and stepping between days. The page script only reports where
//! something was let go; these say what that does.

use event::{Calendar, Change, EventAction, EventId, Scope};
use time::{Date, Duration, When, Zone, Zones};
use todo::{Placed, TodoAction, TodoId, TodoList};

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

/// Minutes a drag snaps to. `drag.js` snaps to the same.
pub const SNAP: i64 = 15;

/// Minutes in a day.
pub const DAY: i64 = 24 * 60;

/// How long a new event is until someone says.
pub const NEW_LENGTH: i64 = 60;

/// What the pointer did to an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grab {
    /// Carried it: it keeps its length.
    Move,
    /// Pulled its top edge: the end stays.
    Start,
    /// Pulled its bottom edge: the start stays.
    End,
}

/// `minute` counted from the midnight `day` starts with, as a moment: below
/// zero is the evening before, past 1440 the morning after.
fn at(day: Date, minute: i64) -> Moment {
    Moment::new(day, 0).plus_minutes(minute)
}

/// Where an item is after it was let go with its block from `start` to `end`
/// minutes of `day`. A pull on an edge never makes it shorter than a quarter
/// hour, and leaves the other end alone whichever day that is on.
pub fn dropped(item: &Item, grab: Grab, day: Date, start: i64, end: i64) -> (Moment, Moment) {
    match grab {
        Grab::Move => {
            let start = at(day, start);
            (start, start.plus_minutes(item.minutes()))
        }
        Grab::Start => (at(day, start).min(item.end.plus_minutes(-SNAP)), item.end),
        Grab::End => (item.start, at(day, end).max(item.start.plus_minutes(SNAP))),
    }
}

/// Where a bar is after being picked up on `from` and let go on `day`: as
/// many days on, at the same time of day.
pub fn shifted(item: &Item, from: Date, day: Date) -> (Moment, Moment) {
    let by = day.days_after(from) * DAY;
    (item.start.plus_minutes(by), item.end.plus_minutes(by))
}

/// The time from `start` to `end` minutes of `day`, for a new event.
pub fn timed_when(day: Date, start: i64, end: i64, zone: &Zone, zones: &impl Zones) -> Option<When> {
    When::timed(at(day, start).instant(zone, zones)?, at(day, end).instant(zone, zones)?)
}

/// The minute a new event on `day` starts at when nobody pointed at one: the
/// next full hour today, nine in the morning on another day.
pub fn new_start(day: Date, now: Moment) -> i64 {
    if day == now.date {
        ((i64::from(now.minute) / 60 + 1) * 60).min(DAY - NEW_LENGTH)
    } else {
        9 * 60
    }
}

/// The event a tap on free time makes: an hour, or as much of one as fits,
/// from the start of the gap or from now when now is in it.
pub fn gap_event(start: u16, end: u16, now: Option<u16>) -> (i64, i64) {
    let (start, end) = (i64::from(start), i64::from(end));
    let from = now
        .map(i64::from)
        .filter(|now| (start..end).contains(now))
        // The next quarter hour, while there is one left before the gap ends.
        .map(|now| (now + SNAP - 1).div_euclid(SNAP) * SNAP)
        .filter(|next| next + SNAP <= end)
        .unwrap_or(start);
    (from, (from + NEW_LENGTH).min(end))
}

/// The day a new event is for when nobody pointed at one: today when it is
/// in view, else the day the page is on.
pub fn new_day(view: View, anchor: Date, today: Date) -> Date {
    let (first, last) = days_of(view, anchor);
    if (first..=last).contains(&today) { today } else { anchor }
}

// ── Keys ────────────────────────────────────────────────────────────

/// What one of the calendar's own keys does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Today,
    See(View),
    New,
    Page(i64),
}

/// What a key means: `t` today, `1` to `4` the views in their order, `n` a
/// new event, the arrows a page back or on.
pub fn key_command(key: &str) -> Option<Command> {
    match key {
        "t" => Some(Command::Today),
        "1" => Some(Command::See(View::Planner)),
        "2" => Some(Command::See(View::Day)),
        "3" => Some(Command::See(View::Week)),
        "4" => Some(Command::See(View::Month)),
        "n" => Some(Command::New),
        "ArrowLeft" => Some(Command::Page(-1)),
        "ArrowRight" => Some(Command::Page(1)),
        _ => None,
    }
}

fn when_of(item: &Item, range: (Moment, Moment), zone: &Zone, zones: &impl Zones) -> Option<When> {
    if item.all_day {
        let days = u32::try_from(range.1.minutes_after(range.0) / DAY).ok()?.max(1);
        return Some(When::AllDay { first: range.0.date, days });
    }
    When::timed(range.0.instant(zone, zones)?, range.1.instant(zone, zones)?)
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

/// Whether an item can be moved from here: an app's cannot be touched, and an
/// event still being written has its times in the editor.
pub fn can_edit(item: &Item) -> bool {
    !item.is_read_only() && !item.is_draft()
}

/// The action that moves or resizes an item to `range`, for a chosen
/// `scope` (ignored for one that is not recurring). `new_id` names the later
/// half when a series is split.
pub fn move_action(item: &Item, range: (Moment, Moment), scope: Scope, new_id: &str, zone: &Zone, zones: &impl Zones) -> Option<EditOf> {
    match &item.source {
        Source::App { .. } => None,
        Source::Todo => {
            let start = range.0.instant(zone, zones)?;
            let length = Duration::minutes(range.1.minutes_after(range.0).max(SNAP));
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

/// Everything a move or a resize takes. A meeting that was changed before is
/// an event of its own beside its series and keeps its time when the series
/// moves, so it is told as well: else the one that was carried would be the
/// one that stays where it was.
pub fn moves(
    item: &Item,
    range: (Moment, Moment),
    scope: Scope,
    new_id: &str,
    calendar: &Calendar,
    zone: &Zone,
    zones: &impl Zones,
) -> Vec<EditOf> {
    let mut edits: Vec<EditOf> = move_action(item, range, scope, new_id, zone, zones).into_iter().collect();
    let own = EventId(item.key.clone());
    if needs_scope(item)
        && scope != Scope::This
        && calendar.get(&own).is_some()
        && let Some(when) = when_of(item, range, zone, zones)
    {
        edits.push(EditOf::Event(EventAction::Edit {
            id: own,
            scope: Scope::All,
            occurrence: None,
            change: Change {
                when: Some(when),
                ..Change::default()
            },
            new_id: None,
        }));
    }
    edits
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
pub enum EditOf {
    Event(EventAction),
    Todo(TodoAction),
}

/// Put a to-do on the grid from `start` to `end` minutes of `day`.
pub fn place_todo(id: &str, day: Date, start: i64, end: i64, zone: &Zone, zones: &impl Zones) -> Option<TodoAction> {
    Some(TodoAction::Place {
        id: TodoId(id.to_string()),
        placed: Some(Placed {
            start: at(day, start).instant(zone, zones)?,
            length: Duration::minutes((end - start).max(SNAP)),
        }),
    })
}

/// What takes placing a to-do back: the place it had before, or none.
pub fn place_back(before: &TodoList, action: &TodoAction) -> Option<TodoAction> {
    let TodoAction::Place { id, .. } = action else { return None };
    Some(TodoAction::Place {
        id: id.clone(),
        placed: before.get(id)?.placed.clone(),
    })
}

/// What takes a change to the calendar back: every event it changed or
/// removed as it was before, and every one it made gone.
pub fn take_back(before: &Calendar, after: &Calendar) -> Vec<EventAction> {
    let mut back = crate::editor::put_back(before, after);
    back.extend(
        after
            .iter()
            .filter(|event| before.get(&event.id).is_none())
            .map(|event| EventAction::Delete {
                id: event.id.clone(),
                scope: Scope::All,
                occurrence: None,
            }),
    );
    back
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
    fn carrying_keeps_the_length_whatever_the_day() {
        let moved = dropped(&one_off(), Grab::Move, day("2026-12-12"), 585, 645);
        assert_eq!(moved.0, Moment::new(day("2026-12-12"), 585));
        assert_eq!(moved.1.minutes_after(moved.0), 60);
        let late = dropped(&one_off(), Grab::Move, day("2026-12-11"), 1410, 1470);
        assert_eq!(late.1, Moment::new(day("2026-12-12"), 30), "it carries on past midnight");
        let overnight = dropped(&one_off(), Grab::Move, day("2026-12-12"), -30, 30);
        assert_eq!(
            overnight.0,
            Moment::new(day("2026-12-11"), 1410),
            "carried by the part of it that is on the next day"
        );
    }

    #[test]
    fn pulling_an_edge_leaves_the_other_end_and_never_goes_under_a_quarter_hour() {
        let (item, on) = (one_off(), day("2026-12-11"));
        assert_eq!(dropped(&item, Grab::End, on, 540, 660), (item.start, Moment::new(on, 660)));
        assert_eq!(dropped(&item, Grab::Start, on, 480, 600), (Moment::new(on, 480), item.end));
        assert_eq!(dropped(&item, Grab::End, on, 540, 500).1.minute, 555);
        assert_eq!(dropped(&item, Grab::Start, on, 640, 600).0.minute, 585);
        assert_eq!(
            dropped(&item, Grab::End, on, 540, DAY).1,
            Moment::new(day("2026-12-12"), 0),
            "the last end there is is midnight"
        );
    }

    #[test]
    fn a_bar_moves_by_whole_days_from_where_it_was_held() {
        let mut trip = one_off();
        trip.all_day = true;
        trip.start = Moment::new(day("2026-12-11"), 0);
        trip.end = Moment::new(day("2026-12-13"), 0);
        let moved = shifted(&trip, day("2026-12-12"), day("2026-12-16"));
        assert_eq!((moved.0.date, moved.1.date), (day("2026-12-15"), day("2026-12-17")));
        let timed = shifted(&one_off(), day("2026-12-11"), day("2026-12-09"));
        assert_eq!(
            timed.0,
            Moment::new(day("2026-12-09"), 540),
            "in a month a timed one keeps its time"
        );
    }

    #[test]
    fn a_new_event_starts_where_a_person_would_put_it() {
        let now = Moment::new(day("2026-12-11"), 10 * 60 + 15);
        assert_eq!(new_start(now.date, now), 11 * 60);
        assert_eq!(new_start(now.date, Moment::new(now.date, 23 * 60 + 30)), 23 * 60);
        assert_eq!(new_start(day("2026-12-12"), now), 9 * 60);
        assert_eq!(
            new_day(View::Week, day("2026-12-07"), now.date),
            now.date,
            "today, while it is in view"
        );
        assert_eq!(new_day(View::Week, day("2026-12-14"), now.date), day("2026-12-14"));
        let when = timed_when(now.date, 23 * 60, DAY, &Zone::utc(), &FixedZones);
        assert!(matches!(when, Some(When::Timed { start, end }) if end.instant.0 - start.instant.0 == 3600));
    }

    #[test]
    fn a_tap_on_free_time_makes_an_hour_or_what_fits() {
        assert_eq!(gap_event(600, 840, None), (600, 660));
        assert_eq!(gap_event(600, 630, None), (600, 630));
        assert_eq!(gap_event(600, 840, Some(700)), (705, 765), "from the next quarter hour");
        assert_eq!(gap_event(600, 660, Some(640)), (645, 660));
        assert_eq!(gap_event(600, 660, Some(655)), (600, 660), "too little is left of it");
        assert_eq!(gap_event(600, 840, Some(500)), (600, 660));
    }

    #[test]
    fn a_meeting_with_a_time_of_its_own_goes_along_when_its_series_moves() {
        let range = (Moment::new(day("2026-12-11"), 600), Moment::new(day("2026-12-11"), 660));
        let mut moved = meeting();
        moved.key = "standup@2026-12-11".into();
        let of = |scope: Scope, calendar: &Calendar| moves(&moved, range, scope, "x", calendar, &Zone::utc(), &FixedZones).len();
        let when = timed_when(day("2026-12-11"), 540, 600, &Zone::utc(), &FixedZones).expect("a time");
        let own = Calendar::from_events([event::Event::new("standup@2026-12-11", "Standup", when)]);
        assert_eq!((of(Scope::All, &own), of(Scope::This, &own)), (2, 1));
        assert_eq!(
            of(Scope::All, &Calendar::new()),
            1,
            "one its rule lays out has nothing of its own to tell"
        );
    }

    #[test]
    fn placing_is_taken_back_to_the_place_before() {
        let to_do = todo::Todo::new("t", "Master the single", time::Instant(0));
        let before = TodoList::from_todos([to_do]);
        let placing = place_todo("t", day("2026-12-11"), 600, 630, &Zone::utc(), &FixedZones).expect("a place");
        assert!(matches!(
            place_back(&before, &placing),
            Some(TodoAction::Place { placed: None, .. })
        ));
        let after = before.apply(&placing).expect("placed");
        assert_eq!(place_back(&after, &placing), Some(placing.clone()));
    }

    #[test]
    fn the_keys_say_what_they_do() {
        assert_eq!(key_command("t"), Some(Command::Today));
        assert_eq!(key_command("3"), Some(Command::See(View::Week)));
        assert_eq!(key_command("ArrowLeft"), Some(Command::Page(-1)));
        assert_eq!(key_command("5"), None);
        let in_order: Vec<_> = ["1", "2", "3", "4"].into_iter().filter_map(key_command).collect();
        assert_eq!(in_order, View::ALL.map(Command::See));
    }

    #[test]
    fn a_change_is_taken_back_whole() {
        let event = |id: &str, title: &str| {
            let when = timed_when(day("2026-12-11"), 540, 600, &Zone::utc(), &FixedZones).expect("a time");
            event::Event::new(id, title, when)
        };
        let before = Calendar::from_events([event("a", "Standup"), event("b", "Lunch")]);
        let after = Calendar::from_events([event("a", "Standup, later"), event("b", "Lunch"), event("c", "Its later half")]);
        let back = take_back(&before, &after);
        assert_eq!(back.len(), 2, "{back:?}");
        let again = back
            .iter()
            .fold(after, |calendar, action| calendar.apply(&FixedZones, action).expect("taken back"));
        assert_eq!(again, before);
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
    fn an_event_being_written_is_not_moved() {
        let mut draft = one_off();
        draft.key = crate::item::DRAFT.to_string();
        assert!(can_edit(&one_off()) && !can_edit(&draft));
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
        let action = place_todo("t", day("2026-12-11"), 600, 630, &Zone::utc(), &FixedZones);
        assert!(matches!(action, Some(TodoAction::Place { placed: Some(placed), .. }) if placed.length == Duration::minutes(30)));
    }
}
