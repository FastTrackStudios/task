//! What one to-do in full shows and does, and the screen itself rendered
//! against the fakes.

use std::sync::Arc;

use kit::{Device, KitProvider, loaded::LoadedNow};
use project::{App, ProjectAction};
use project_fake::MemoryProjects;
use time::FixedZones;
use timer::{Entry, EntryId, TimerAction};
use timer_fake::MemoryTimers;
use todo_fake::MemoryTodos;

use super::*;

/// A Friday.
const TODAY: &str = "2026-12-11";
const NOW: &str = "2026-12-11T17:07:00Z";

fn day(text: &str) -> Date {
    text.parse().expect("a date")
}

fn at(text: &str) -> Instant {
    Instant::parse_rfc3339(text).expect("a time")
}

fn todo(id: &str, title: &str) -> Todo {
    Todo::new(id, title, at(NOW))
}

fn id(text: &str) -> TodoId {
    TodoId(text.into())
}

/// `todo` after `action`, by the contract's own rule.
fn after(todo: &Todo, action: &TodoAction) -> Todo {
    let list = TodoList::from_todos([todo.clone()]).apply(action).expect("done");
    list.get(&todo.id).expect("a to-do").clone()
}

// ── Words being typed ───────────────────────────────────────────────

#[test]
fn only_the_last_keystroke_saves() {
    assert!(is_latest(3, 3));
    assert!(!is_latest(2, 3));
}

#[test]
fn a_title_is_one_line_and_never_nothing() {
    assert_eq!(Part::Title.kept(" Mix\nthe  bridge ").as_deref(), Some("Mix the bridge"));
    assert_eq!(Part::Title.kept(" \n"), None);
    assert_eq!(Part::Notes.kept("one\n\ntwo ").as_deref(), Some("one\n\ntwo "));

    let mut title = Typed::new("Mix");
    title.write("   ".into());
    assert_eq!(title.take(Part::Title), None);
    assert_eq!(title.text(), "Mix");
}

#[test]
fn words_are_saved_once_and_only_when_new() {
    let mut notes = Typed::new("");
    assert_eq!(notes.take(Part::Notes), None);
    notes.write("brighter vocal".into());
    assert_eq!(notes.take(Part::Notes).as_deref(), Some("brighter vocal"));
    assert_eq!(notes.take(Part::Notes), None);
}

#[test]
fn words_that_could_not_be_saved_are_tried_again() {
    let mut notes = Typed::new("old");
    notes.write("mine".into());
    assert_eq!(notes.take(Part::Notes).as_deref(), Some("mine"));
    notes.not_saved("old".into());
    assert!(!notes.follow("from the phone"), "they are still being typed");
    assert_eq!(notes.take(Part::Notes).as_deref(), Some("mine"));
}

#[test]
fn news_from_elsewhere_never_writes_over_what_is_being_typed() {
    let mut notes = Typed::new("old");
    assert!(notes.follow("from the phone"));
    assert_eq!(notes.text(), "from the phone");

    notes.write("mine".into());
    assert!(!notes.follow("from the phone again"));
    assert_eq!(notes.text(), "mine");
    assert_eq!(notes.take(Part::Notes).as_deref(), Some("mine"));

    // The echo of an own save, come back while more is typed.
    notes.write("mine and more".into());
    notes.follow("mine");
    assert_eq!(notes.text(), "mine and more");
}

// ── What the screen shows ───────────────────────────────────────────

#[test]
fn the_facts_are_the_family_the_time_and_what_can_be_picked() {
    let mut album = todo("album", "Album");
    album.project = Some(ProjectId("p".into()));
    let mut second = todo("b", "Mix");
    second.parent = Some(album.id.clone());
    second.tags.insert("sound".into());
    let mut first = todo("c", "Record");
    first.parent = Some(album.id.clone());
    first.created = Instant(at(NOW).0 - 60);
    let list = TodoList::from_todos([album, second, first]);

    let start = at("2026-12-11T15:00:00Z");
    let entry = |id: &str, end: Option<Instant>, on: &str| Entry {
        id: EntryId(id.into()),
        start,
        end,
        description: String::new(),
        on: For::Todo(on.into()),
        clocked: None,
        project: None,
    };
    let log = TimerLog::from_entries([
        entry("1", Some(at("2026-12-11T15:30:00Z")), "album"),
        entry("2", None, "album"),
        entry("3", Some(at("2026-12-11T16:00:00Z")), "b"),
    ]);
    let portfolio = Portfolio::new()
        .apply(
            App::Task,
            &ProjectAction::Create {
                id: ProjectId("p".into()),
                name: "Studio".into(),
                kind: String::new(),
                created: 0,
            },
        )
        .expect("made");

    let shown = facts(&list, &log, &portfolio, &id("album")).expect("there");
    let titles: Vec<&str> = shown.subtasks.iter().map(|row| row.title.as_str()).collect();
    assert_eq!(titles, ["Record", "Mix"]);
    assert_eq!((shown.since, shown.spent), (Some(start), Duration::minutes(30)));
    assert_eq!(shown.projects, [(ProjectId("p".into()), "Studio".to_string())]);
    assert_eq!(shown.tags, ["sound"]);
    assert!(shown.contexts.contains(&"home".to_string()) && shown.contexts.contains(&"phone".to_string()));

    let child = facts(&list, &log, &portfolio, &id("b")).expect("there");
    assert_eq!(child.parent, Some((id("album"), "Album".to_string())));
    assert_eq!(child.since, None);
    assert_eq!(facts(&list, &log, &portfolio, &id("gone")), None);
}

#[test]
fn a_day_reads_the_way_a_person_says_it() {
    let today = day(TODAY);
    assert_eq!(day_words(today, today), "Today");
    assert_eq!(day_words(day("2026-12-14"), today), "Mon");
    assert_eq!(day_words(day("2026-12-10"), today), "Dec 10");
    assert_eq!(day_words(day("2027-01-04"), today), "Jan 4, 2027");
}

#[test]
fn the_time_spent_is_read_against_the_estimate() {
    let two = Some(Duration::hours(2));
    assert_eq!(spent_words(Duration::minutes(80), two), "1h 20m of 2h");
    assert_eq!(spent_words(Duration::minutes(80), None), "1h 20m");
    assert_eq!(spent_share(Duration::minutes(80), two), Some((66, false)));
    assert_eq!(spent_share(Duration::hours(3), two), Some((100, true)));
    assert_eq!(spent_share(Duration::hours(3), None), None);
}

#[test]
fn who_made_it_is_named_when_it_was_someone_else() {
    let me = Creator::new("user:1", "Me");
    let on = Some(day("2026-12-03"));
    assert_eq!(made_words(on, day(TODAY), &me, &me), "Created Dec 3");
    let bot = Creator::new("bot:1", "Hermes");
    assert_eq!(made_words(on, day(TODAY), &bot, &me), "Created Dec 3 · from Hermes");
}

#[test]
fn waiting_says_since_when() {
    let waiting = Waiting {
        person: Person::named("Sam").expect("a name"),
        asked_on: day("2026-12-07"),
    };
    assert_eq!(waiting_words(&waiting, day(TODAY)), "since Dec 7, 4d");
    assert_eq!(waiting_words(&waiting, day("2026-12-07")), "since Dec 7");
}

// ── What a choice does ──────────────────────────────────────────────

#[test]
fn nothing_finished_can_be_put_in_waiting() {
    let mut one = todo("a", "Mix");
    assert!(status_choices(&one).contains(&Column::Waiting));
    one.status = Status::Done;
    assert!(!status_choices(&one).contains(&Column::Waiting));
}

#[test]
fn a_key_opens_its_line() {
    assert_eq!(Field::for_key("d"), Some(Field::Due));
    assert_eq!(Field::for_key("w"), Some(Field::Waiting));
    assert_eq!(Field::for_key("z"), None);
}

#[test]
fn the_near_days_are_one_tap() {
    let days: Vec<String> = day_choices(day(TODAY))
        .into_iter()
        .map(|(words, day)| format!("{words} {day}"))
        .collect();
    assert_eq!(days, ["Today 2026-12-11", "Tomorrow 2026-12-12", "Next week 2026-12-14"]);
}

#[test]
fn a_date_field_sets_clears_and_waits_for_the_year() {
    assert_eq!(picked_day("2026-12-20"), Some(Some(day("2026-12-20"))));
    assert_eq!(picked_day(""), Some(None));
    assert_eq!(picked_day("0202-12-20"), None);
    assert_eq!(picked_minute("14:30"), Some(870));
    assert_eq!(picked_minute(""), None);
}

#[test]
fn the_first_slot_offered_is_the_next_that_makes_sense() {
    let now = DateTime::new(day(TODAY), "17:07".parse().expect("a time"));
    let mut one = todo("a", "Mix");
    let first = Slot::first(&one, now);
    assert_eq!(first.words(day(TODAY)), "Today, 6 PM, 1h");
    assert_eq!(first.starts(), "18:00");

    one.due = Some(day("2026-12-08"));
    assert_eq!(Slot::first(&one, now).day, day(TODAY), "a day that is over is no day to plan on");

    one.scheduled = Some(day("2026-12-14"));
    one.estimate = Some(Duration::minutes(30));
    assert_eq!(Slot::first(&one, now).words(day(TODAY)), "Mon, 9 AM, 30m");
}

#[test]
fn a_slot_goes_to_the_calendar_and_back() {
    let slot = Slot {
        day: day("2026-12-14"),
        minute: 870,
        minutes: 90,
    };
    let placed = slot.placed(&Zone::utc(), &FixedZones).expect("a time there is");
    assert_eq!(placed.start.instant, at("2026-12-14T14:30:00Z"));
    assert_eq!(Slot::of(&placed, &Zone::utc(), &FixedZones), slot);
}

#[test]
fn a_second_tap_on_an_estimate_clears_it() {
    let mut one = todo("a", "Mix");
    one = after(&one, &estimate_tap(&one.id, one.estimate, 30));
    assert_eq!(one.estimate, Some(Duration::minutes(30)));
    one = after(&one, &estimate_tap(&one.id, one.estimate, 30));
    assert_eq!(one.estimate, None);
}

#[test]
fn the_length_that_is_set_is_among_those_offered() {
    assert_eq!(lengths(&[15, 30, 60], Some(Duration::minutes(45))), [15, 30, 45, 60]);
    assert_eq!(lengths(&[15, 30, 60], Some(Duration::minutes(30))), [15, 30, 60]);
    assert_eq!(lengths(&[15], None), [15]);
}

#[test]
fn a_length_is_read_as_it_is_typed() {
    let today = day(TODAY);
    assert_eq!(read_length("45", today), Some(Duration::minutes(45)));
    assert_eq!(read_length("1h 30m", today), Some(Duration::minutes(90)));
    assert_eq!(read_length("0", today), None);
    assert_eq!(read_length("a while", today), None);
}

#[test]
fn a_tag_goes_on_and_comes_off_however_it_is_capitalized() {
    let mut one = todo("a", "Mix");
    one = after(&one, &toggle_tag(&one, "#Sound"));
    assert!(one.tags.contains("Sound"));
    one = after(&one, &toggle_tag(&one, "sound"));
    assert!(one.tags.is_empty());
}

#[test]
fn a_context_comes_off_however_it_was_written() {
    let mut one = todo("a", "Mix");
    one = after(&one, &toggle_context(&one, "home"));
    assert!(one.contexts.contains("home"));
    one = after(&one, &toggle_context(&one, "home"));
    assert!(one.contexts.is_empty());

    // As an older app wrote it.
    one.contexts.insert("@Home".into());
    one = after(&one, &toggle_context(&one, "home"));
    assert!(one.contexts.is_empty());
}

#[test]
fn a_new_repeat_counts_from_the_day_only_when_there_is_one() {
    let anchor = |before: Option<&Repeat>, dated: bool| repeating(before, dated, "FREQ=DAILY").expect("a rule").anchor;
    assert_eq!(anchor(None, true), Anchor::Scheduled);
    assert_eq!(anchor(None, false), Anchor::Completion);
    let kept = Repeat::new("FREQ=WEEKLY", Anchor::Completion).expect("a rule");
    assert_eq!(anchor(Some(&kept), true), Anchor::Completion);
}

#[test]
fn a_repeat_is_read_as_it_is_typed() {
    let read = |text: &str| read_repeat(text, day(TODAY)).map(|repeat| (repeat.rule_text().to_string(), repeat.anchor));
    let every_three = Some(("FREQ=DAILY;INTERVAL=3".to_string(), Anchor::Completion));
    assert_eq!(read("every 3 days"), every_three);
    assert_eq!(read("3 days"), every_three);
    assert_eq!(read("every friday"), Some(("FREQ=WEEKLY;BYDAY=FR".to_string(), Anchor::Scheduled)));
    assert_eq!(read("now and then"), None);
}

#[test]
fn a_repeat_says_all_there_is_to_it() {
    let line = |rule: &str| repeat_line(&Repeat::new(rule, Anchor::Scheduled).expect("a rule"));
    assert_eq!(line("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR"), "Every weekday");
    assert_eq!(line("FREQ=MONTHLY;BYMONTHDAY=15"), "Every month on the 15th");
    assert_eq!(line("FREQ=MONTHLY;BYMONTHDAY=-1"), "Every month on the last day");
    assert_eq!(line("FREQ=MONTHLY;BYDAY=2SU"), "Every month on the 2nd Sun");
    assert_eq!(line("FREQ=MONTHLY;BYMONTHDAY=28,29,30,31;BYSETPOS=-1"), "Every month on the 31st");
    assert_eq!(line("FREQ=YEARLY;BYMONTH=12;BYMONTHDAY=24"), "Every year on the 24th of Dec");
    assert_eq!(line("FREQ=YEARLY;BYMONTH=9"), "Every year in Sep");
    assert_eq!(line("FREQ=DAILY;INTERVAL=3;UNTIL=20270601"), "Every 3 days, until Jun 1, 2027");
}

#[test]
fn a_name_finds_the_person_with_their_contact() {
    let known = [Person::named("Sam").expect("a name")];
    assert_eq!(person_of(&known, " sam ").as_ref(), known.first());
    assert_eq!(person_of(&known, "Ana").expect("someone new").name(), "Ana");
    assert_eq!(person_of(&known, " "), None);
}

#[test]
fn a_subtask_is_in_its_parents_project_unless_it_says_another() {
    let mut album = todo("album", "Album");
    album.project = Some(ProjectId("p".into()));
    let made = subtask_of(&album, todo("a", "Mix"));
    assert_eq!((made.parent, made.project), (Some(album.id.clone()), album.project.clone()));
    let mut elsewhere = todo("b", "Invoice");
    elsewhere.project = Some(ProjectId("q".into()));
    assert_eq!(subtask_of(&album, elsewhere).project, Some(ProjectId("q".into())));
}

#[test]
fn a_link_is_an_address_with_a_name_or_any_other_key() {
    let named = read_link("https://example.com/a The chart").expect("a link");
    assert_eq!((named.target(), named.shown()), ("https://example.com/a", "The chart"));
    let path = read_link("drive:Charts/Know Me.kf").expect("a link");
    assert_eq!(path.target(), "drive:Charts/Know Me.kf");
    assert!(!is_web(path.target()));
    assert_eq!(read_link("  "), None);
}

#[test]
fn typing_finds_the_start_of_a_name_first() {
    let options = same(["Album mix", "Remix", "Mixdown"].map(String::from));
    let names: Vec<String> = found(&options, "mix").into_iter().map(|(_, name)| name).collect();
    assert_eq!(names, ["Mixdown", "Album mix", "Remix"]);
    assert_eq!(new_name(&options, "remix"), None);
    assert_eq!(new_name(&options, " Tour ").as_deref(), Some("Tour"));
    assert_eq!(new_name(&options, ""), None);
}

// ── The screen ──────────────────────────────────────────────────────

struct Fakes {
    todos: Arc<MemoryTodos>,
    timers: Arc<MemoryTimers>,
}

impl Fakes {
    fn with(todos: impl IntoIterator<Item = Todo>) -> Fakes {
        let fakes = Fakes {
            todos: Arc::new(MemoryTodos::new()),
            timers: Arc::new(MemoryTimers::new()),
        };
        for todo in todos {
            fakes.todos.execute(TodoAction::Add { todo }).expect("added");
        }
        fakes
    }

    fn render(&self, open: &str, loaded: Loaded) -> String {
        let services = TodoServices {
            todos: self.todos.clone(),
            timers: self.timers.clone(),
            projects: Arc::new(MemoryProjects::new()),
            me: Creator::new("me", "Me"),
        };
        let open = id(open);
        let mut dom = VirtualDom::new_with_props(harness, Harness { services, open, loaded });
        dom.rebuild_in_place();
        dioxus_ssr::render(&dom)
    }
}

#[derive(Props, Clone, PartialEq)]
struct Harness {
    services: TodoServices,
    open: TodoId,
    loaded: Loaded,
}

fn harness(props: Harness) -> Element {
    let loaded = use_signal(|| props.loaded);
    use_context_provider(|| LoadedNow(loaded));
    rsx! {
        KitProvider { environment: Environment::fixed(at(NOW)), device: Device::in_memory(),
            TodoDetail { services: props.services.clone(), id: props.open.clone(), on_close: |()| {} }
        }
    }
}

#[test]
fn everything_that_is_set_is_on_the_screen() {
    let mut bridge = todo("a", "Mix the bridge");
    bridge.notes = "Needs a brighter vocal".into();
    bridge.priority = Priority::High;
    bridge.due = Some(day("2026-12-12"));
    bridge.estimate = Some(Duration::minutes(90));
    bridge.tags.insert("sound".into());
    bridge.contexts.insert("@studio".into());
    bridge.repeat = Repeat::new("FREQ=WEEKLY", Anchor::Completion).ok();
    bridge.links = vec![Link::to("https://example.com/take-3").expect("a link")];
    let mut part = todo("b", "Print the stems");
    part.parent = Some(bridge.id.clone());

    let html = Fakes::with([bridge, part]).render("a", Loaded::Ready);
    for shown in [
        "Mix the bridge",
        "Needs a brighter vocal",
        "High",
        "Tomorrow",
        "1h 30m",
        "#sound",
        "@studio",
        "Every week",
        "https://example.com/take-3",
        "Print the stems",
        "0/1",
        "Start the clock",
        "Complete",
        "Delete",
    ] {
        assert!(html.contains(shown), "{shown}: {html}");
    }
}

#[test]
fn a_running_clock_shows_its_time_and_stops() {
    let fakes = Fakes::with([todo("a", "Mix")]);
    let action = TimerAction::Switch {
        id: EntryId("1".into()),
        at: at("2026-12-11T16:07:00Z"),
        description: "Mix".into(),
        on: For::Todo("a".into()),
    };
    fakes.timers.execute(action).expect("started");
    let html = fakes.render("a", Loaded::Ready);
    assert!(html.contains("Stop the clock") && html.contains("1:00:00"), "{html}");
    assert!(html.contains("In progress") && html.contains("Time spent"), "{html}");
}

#[test]
fn a_to_do_that_is_not_there_is_gone_only_once_everything_is_here() {
    let nothing = Fakes::with([]);
    assert!(nothing.render("a", Loaded::Ready).contains("That to-do is gone."));
    assert!(!nothing.render("a", Loaded::Loading).contains("gone"));
}
