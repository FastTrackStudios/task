//! What the timer draws, computed from the stores: the running or the paused
//! entry, today's and this week's totals, the entries by day, and the report
//! of one week by day, project and person. The totals are `time-report`'s.
//!
//! Nothing here grows with the clock: a total the running entry adds to is a
//! [`Live`], the part banked and since when the rest counts, so the page is
//! computed again only when something changed or a day began.

use std::collections::BTreeSet;

use kit::{environment::Environment, format::clock12};
use project::{Portfolio, ProjectId};
use time::{Date, Duration, Instant, Interval, Zone};
use time_report::{Directory, Report};
use timer::{Entry, EntryId, For, TimerLog};
use todo::{Todo, TodoId, TodoList};

use crate::plan::{self, Live, Piece, Span};

/// A project this device does not have (yet): never its id.
const UNKNOWN: &str = "Unknown project";

/// The colours projects are told apart by, as a row's bar.
const BARS: [&str; 7] = [
    "bg-violet-400",
    "bg-amber-400",
    "bg-sky-400",
    "bg-emerald-400",
    "bg-rose-400",
    "bg-fuchsia-400",
    "bg-lime-400",
];

/// The bar of time that is in no project.
const NO_BAR: &str = "bg-foreground/20";

/// Where an entry that goes on past the day's end is cut.
const MIDNIGHT: &str = "midnight";

/// The class of the bar for a project's colour. It comes from the id, by the
/// rule of the project's own page, so it is the same there, on every device
/// and after a rename.
pub fn bar_of(project: Option<&str>) -> &'static str {
    let Some(id) = project else { return NO_BAR };
    let hash = id
        .bytes()
        .fold(0x811c_9dc5_u32, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193));
    BARS[usize::try_from(hash).unwrap_or_default() % BARS.len()]
}

/// The stores as last heard, held outside reactive state.
#[derive(Default)]
pub struct Stores {
    pub log: TimerLog,
    pub todos: TodoList,
    pub portfolio: Portfolio,
}

impl Stores {
    fn todo(&self, id: &str) -> Option<&Todo> {
        self.todos.get(&TodoId(id.to_string()))
    }

    /// A project's name, if this device has the project.
    pub fn project_name(&self, id: &str) -> Option<&str> {
        self.portfolio
            .get(&ProjectId(id.to_string()))
            .map(|project| project.core.name.as_str())
    }

    /// What `on` is, in words; `None` for nothing in particular.
    pub fn name_of(&self, on: &For) -> Option<String> {
        let words = match on {
            For::None => return None,
            For::Todo(id) => self.todo(id).map_or("A to-do", |todo| todo.title.as_str()),
            For::Event(_) => "An event",
            For::Project(id) => self.project_name(id).unwrap_or(UNKNOWN),
        };
        Some(words.to_string())
    }

    /// The project `on` is in: itself, or the to-do's.
    pub fn under(&self, on: &For) -> Option<String> {
        match on {
            For::Project(_) => self.name_of(on),
            For::Todo(id) => {
                let project = self.todo(id)?.project.as_ref()?;
                self.project_name(&project.0).map(str::to_string)
            }
            For::Event(_) | For::None => None,
        }
    }

    /// Where an entry is filed, for the button that files it elsewhere: the
    /// project, else the to-do itself.
    pub fn place(&self, on: &For) -> Option<String> {
        self.under(on).or_else(|| self.name_of(on))
    }

    /// What an entry was: its own words, else the name of what it is on.
    pub fn what(&self, entry: &Entry) -> Option<String> {
        let words = entry.description.trim();
        if words.is_empty() {
            self.name_of(&entry.on)
        } else {
            Some(words.to_string())
        }
    }

    fn directory(&self) -> Directory {
        let mut directory = Directory::default();
        for todo in self.todos.iter() {
            if let Some(project) = &todo.project {
                directory.todo_project.insert(todo.id.0.clone(), project.0.clone());
            }
        }
        for project in self.portfolio.list() {
            directory
                .project_people
                .insert(project.core.id.0.clone(), project.core.people.clone());
        }
        directory
    }
}

/// The running entry, as its card and the focus view show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningRow {
    pub id: String,
    /// The words the entry holds, for the field that names it.
    pub description: String,
    /// The to-do or event it is on, for a field with no words yet. (A
    /// project is where it is filed, not what is being done.)
    pub hint: Option<String>,
    /// Where it is filed.
    pub place: Option<String>,
    pub started: Instant,
    /// "9:05 AM".
    pub since: String,
}

/// The entry paused on this device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PausedRow {
    pub id: String,
    pub what: Option<String>,
    pub banked: i64,
}

/// One entry as a row reads: under each day it touches, what it was there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryRow {
    pub id: String,
    /// `None` when it has no words and is on nothing.
    pub what: Option<String>,
    /// "9 AM to 10:30 AM"; past midnight "10 PM to midnight" in the one day
    /// and "midnight to 1 AM" in the next.
    pub span: String,
    pub under: Option<String>,
    /// The time in this day.
    pub length: Live,
    /// The class of its project's colour, for a bar.
    pub bar: &'static str,
    /// It runs.
    pub runs: bool,
    /// It shares time with another one, so that time counts twice.
    pub overlaps: bool,
}

/// One day of entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayRows {
    pub day: Date,
    pub label: String,
    /// The time spent in the day: an entry across midnight is split there.
    pub total: Live,
    pub rows: Vec<EntryRow>,
}

/// One day's column in the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayTime {
    pub day: Date,
    pub time: Live,
    pub today: bool,
}

/// One project's or person's line in the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Share {
    /// Tells two of one name apart.
    pub key: String,
    pub name: String,
    pub time: Live,
    /// Time that is not in any project: drawn quieter.
    pub unfiled: bool,
}

/// Where a week went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeekReport {
    pub label: String,
    pub total: Live,
    pub days: Vec<DayTime>,
    pub projects: Vec<Share>,
    pub people: Vec<Share>,
    /// There is time before this week.
    pub earlier: bool,
    /// There is a week after this one to go to.
    pub later: bool,
}

/// What the person asked to see.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Ask {
    /// How many weeks back the report is.
    pub back: i64,
    /// How many entries to list at least.
    pub least: usize,
    /// How far back a phone's list goes.
    pub span: Span,
    /// The entry this device paused last.
    pub paused: Option<EntryId>,
}

/// What the timer screen draws.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub day: Date,
    pub running: Option<RunningRow>,
    pub paused: Option<PausedRow>,
    pub today: Live,
    /// This week's, whichever week the report is on.
    pub week: Live,
    /// The time in the span asked for.
    pub spent: Live,
    /// The first day of that span.
    pub first: Date,
    pub days: Vec<DayRows>,
    /// Older entries are left out.
    pub older: bool,
    pub report: WeekReport,
}

/// The moment everything is read at.
struct Reading<'a> {
    environment: &'a Environment,
    zone: Zone,
    today: Date,
    now: Instant,
    running: Option<Entry>,
    /// Up to when the running entry is banked: the start of today, or its own
    /// start. From then on it is what makes a [`Live`] grow.
    cut: Instant,
    directory: Directory,
}

impl Reading<'_> {
    fn report(&self, log: &TimerLog, window: Interval) -> Report {
        time_report::report(log, window, self.cut, &self.zone, self.environment, &self.directory)
    }

    /// `banked`, growing with the running entry when it `counts` there.
    fn live(&self, banked: Duration, counts: bool) -> Live {
        Live {
            banked: banked.as_seconds(),
            since: (counts && self.running.is_some()).then_some(self.cut),
        }
    }

    fn on(&self, report: &Report, day: Date) -> Live {
        self.live(report.on(day), day == self.today)
    }

    fn week(&self, log: &TimerLog, first: Date) -> Report {
        let last = first.plus_days(6).unwrap_or(first);
        self.report(log, plan::days_window(first, last, &self.zone, self.environment))
    }

    fn clock(&self, at: Instant) -> String {
        clock12(minute_of(at, self.environment))
    }

    /// When it was, as the day it is under has it.
    fn span(&self, piece: &Piece) -> String {
        let from = if piece.first {
            self.clock(piece.part.start)
        } else {
            MIDNIGHT.to_string()
        };
        let to = match (piece.last, piece.entry.end) {
            (false, _) => MIDNIGHT.to_string(),
            (true, None) => "now".to_string(),
            (true, Some(end)) => self.clock(end),
        };
        format!("{from} to {to}")
    }

    fn row(&self, stores: &Stores, piece: &Piece, doubled: &BTreeSet<EntryId>) -> EntryRow {
        let entry = piece.entry;
        let what = stores.what(entry);
        let runs = entry.is_running();
        EntryRow {
            id: entry.id.0.clone(),
            span: self.span(piece),
            under: stores.under(&entry.on).filter(|under| what.as_ref() != Some(under)),
            length: if runs && piece.last {
                Live {
                    banked: 0,
                    since: Some(piece.part.start),
                }
            } else {
                Live {
                    banked: piece.part.length().as_seconds(),
                    since: None,
                }
            },
            bar: bar_of(self.directory.project_of(&entry.on).as_deref()),
            runs,
            overlaps: doubled.contains(&entry.id),
            what,
        }
    }
}

fn minute_of(at: Instant, environment: &Environment) -> u16 {
    let wall = plan::local(at, &environment.zone(), environment);
    u16::try_from(wall.time.seconds_since_midnight() / 60).unwrap_or(0)
}

/// The most time first, then by name.
fn ranked(mut shares: Vec<Share>, now: Instant) -> Vec<Share> {
    shares.sort_by(|a, b| b.time.seconds(now).cmp(&a.time.seconds(now)).then_with(|| a.name.cmp(&b.name)));
    shares
}

/// A person as a project names them. A Drive contact is a key Task has no
/// name for, and a key is no answer to "who for", so it is left out.
fn person_name(person: &str) -> Option<&str> {
    (!person.starts_with("doc:")).then_some(person)
}

fn week_report(reading: &Reading, stores: &Stores, first: Date) -> WeekReport {
    let report = reading.week(&stores.log, first);
    let current = first == plan::week_start(reading.today);
    // What the running entry adds to, while this week is on screen.
    let running = reading.running.as_ref().filter(|_| current).map(|entry| &entry.on);
    let growing: Option<Option<String>> = running.map(|on| reading.directory.project_of(on));
    let growing_people: BTreeSet<String> = running.map(|on| reading.directory.people_of(on)).unwrap_or_default();

    let mut by_project = report.by_project.clone();
    if let Some(project) = &growing {
        by_project.entry(project.clone()).or_insert(Duration::ZERO);
    }
    let projects = by_project
        .into_iter()
        .map(|(project, time)| Share {
            name: match &project {
                None => "No project".to_string(),
                Some(id) => stores.project_name(id).unwrap_or(UNKNOWN).to_string(),
            },
            time: reading.live(time, growing.as_ref() == Some(&project)),
            unfiled: project.is_none(),
            key: project.unwrap_or_default(),
        })
        .collect();

    let mut by_person = report.by_person.clone();
    for person in &growing_people {
        by_person.entry(person.clone()).or_insert(Duration::ZERO);
    }
    let people = by_person
        .into_iter()
        .filter_map(|(person, time)| {
            Some(Share {
                name: person_name(&person)?.to_string(),
                time: reading.live(time, growing_people.contains(&person)),
                unfiled: false,
                key: person,
            })
        })
        .collect();

    let starts = plan::midnight(first, &reading.zone, reading.environment);
    WeekReport {
        label: plan::week_label(first, reading.today),
        total: reading.live(report.total, current),
        days: (0..7)
            .filter_map(|nth| first.plus_days(nth))
            .map(|day| DayTime {
                day,
                time: reading.on(&report, day),
                today: day == reading.today,
            })
            .collect(),
        projects: ranked(projects, reading.now),
        people: ranked(people, reading.now),
        earlier: stores.log.iter().any(|entry| entry.start < starts),
        later: !current,
    }
}

fn day_rows(reading: &Reading, stores: &Stores, least: usize) -> (Vec<DayRows>, bool) {
    let (days, older) = plan::recent_days(&stores.log, least, reading.now, &reading.zone, reading.environment);
    let (Some((newest, _)), Some((oldest, _))) = (days.first(), days.last()) else {
        return (Vec::new(), older);
    };
    let window = plan::days_window(*oldest, (*newest).max(reading.today), &reading.zone, reading.environment);
    let totals = reading.report(&stores.log, window);
    let doubled = plan::overlapping(stores.log.iter(), reading.now);
    let rows = days
        .iter()
        .map(|(day, pieces)| DayRows {
            day: *day,
            label: plan::day_label(*day, reading.today),
            total: reading.on(&totals, *day),
            rows: pieces.iter().map(|piece| reading.row(stores, piece, &doubled)).collect(),
        })
        .collect();
    (rows, older)
}

/// Compute what to draw.
pub fn shown(stores: &Stores, ask: &Ask, environment: &Environment) -> Shown {
    let (zone, today, now) = (environment.zone(), environment.today(), environment.now());
    let running = stores.log.running();
    let midnight = plan::midnight(today, &zone, environment);
    let reading = Reading {
        environment,
        today,
        now,
        cut: running.as_ref().map_or(now, |entry| entry.start.max(midnight)),
        running,
        directory: stores.directory(),
        zone,
    };
    let this_week = reading.week(&stores.log, plan::week_start(today));
    let first = ask.span.first(today);
    let spent = reading.report(&stores.log, plan::days_window(first, today, &reading.zone, environment));
    let (days, older) = day_rows(&reading, stores, ask.least);
    Shown {
        day: today,
        running: reading.running.as_ref().map(|entry| RunningRow {
            id: entry.id.0.clone(),
            description: entry.description.clone(),
            hint: match entry.on {
                For::Project(_) => None,
                _ => stores.name_of(&entry.on),
            },
            place: stores.place(&entry.on),
            started: entry.start,
            since: reading.clock(entry.start),
        }),
        paused: ask
            .paused
            .as_ref()
            .and_then(|id| plan::paused(&stores.log, id, now))
            .map(|entry| PausedRow {
                id: entry.id.0.clone(),
                what: stores.what(entry),
                banked: entry.length(now).as_seconds(),
            }),
        today: reading.on(&this_week, today),
        week: reading.live(this_week.total, true),
        spent: reading.live(spent.total, true),
        first,
        days,
        older,
        report: week_report(&reading, stores, plan::week_back(today, ask.back)),
    }
}

#[cfg(test)]
mod tests {
    use project::{App, ProjectAction};

    use super::*;

    const NOW: &str = "2026-12-11T17:00:00Z";

    fn at(text: &str) -> Instant {
        Instant::parse_rfc3339(text).expect("a time")
    }

    fn entry(id: &str, start: &str, end: Option<&str>, what: &str, on: For) -> Entry {
        Entry {
            id: EntryId(id.into()),
            start: at(start),
            end: end.map(at),
            description: what.into(),
            on,
            clocked: None,
            project: None,
        }
    }

    fn stores(entries: impl IntoIterator<Item = Entry>) -> Stores {
        let id = ProjectId("p1".into());
        let mut portfolio = Portfolio::new();
        for action in [
            ProjectAction::Create {
                id: id.clone(),
                name: "Album".into(),
                kind: String::new(),
                created: 0,
            },
            ProjectAction::AddPerson {
                id: id.clone(),
                person: "Sam".into(),
            },
            ProjectAction::AddPerson {
                id: id.clone(),
                person: "doc:9f2".into(),
            },
        ] {
            portfolio = portfolio.apply(App::Task, &action).expect("done");
        }
        let mut mix = Todo::new("t1", "Mix the bridge", Instant(0));
        mix.project = Some(id);
        Stores {
            log: TimerLog::from_entries(entries),
            todos: TodoList::from_todos([mix]),
            portfolio,
        }
    }

    fn ask() -> Ask {
        Ask {
            least: 40,
            ..Ask::default()
        }
    }

    fn lines(shares: &[Share]) -> Vec<(&str, i64)> {
        shares
            .iter()
            .map(|share| (share.name.as_str(), share.time.seconds(at(NOW)) / 60))
            .collect()
    }

    #[test]
    fn a_running_entry_grows_the_totals_it_belongs_to_and_no_other() {
        let environment = Environment::fixed(at(NOW));
        let stores = stores([
            entry("a", "2026-12-11T09:00:00Z", Some("2026-12-11T10:00:00Z"), "Emails", For::None),
            // Over midnight: two hours of it are yesterday's.
            entry("r", "2026-12-10T22:00:00Z", None, "", For::Todo("t1".into())),
        ]);
        let shown = shown(&stores, &ask(), &environment);
        let midnight = Some(at("2026-12-11T00:00:00Z"));
        assert_eq!((shown.today.banked, shown.today.since), (3_600, midnight));
        assert_eq!((shown.week.banked, shown.week.since), (3 * 3_600, midnight));
        let days: Vec<(i64, bool)> = shown
            .report
            .days
            .iter()
            .map(|day| (day.time.banked, day.time.since.is_some()))
            .collect();
        assert_eq!(days[3..5], [(2 * 3_600, false), (3_600, true)]);
        assert_eq!(lines(&shown.report.projects), [("Album", 19 * 60), ("No project", 60)]);
        assert_eq!(lines(&shown.report.people), [("Sam", 19 * 60)]);
        let running = shown.running.expect("running");
        assert_eq!(
            (running.hint.as_deref(), running.place.as_deref()),
            (Some("Mix the bridge"), Some("Album"))
        );
        assert_eq!(running.since, "10 PM");
    }

    #[test]
    fn entries_read_with_real_names() {
        let environment = Environment::fixed(at(NOW));
        let stores = stores([
            entry(
                "a",
                "2026-12-11T09:00:00Z",
                Some("2026-12-11T10:30:00Z"),
                "",
                For::Project("p1".into()),
            ),
            entry("b", "2026-12-11T10:00:00Z", Some("2026-12-11T11:00:00Z"), "", For::None),
            entry(
                "c",
                "2026-12-10T22:00:00Z",
                Some("2026-12-11T01:00:00Z"),
                "Drums",
                For::Todo("t1".into()),
            ),
            entry(
                "d",
                "2026-12-08T09:00:00Z",
                Some("2026-12-10T09:30:00Z"),
                "Left on",
                For::Project("gone".into()),
            ),
        ]);
        let shown = shown(&stores, &ask(), &environment);
        let rows: Vec<String> = shown
            .days
            .iter()
            .flat_map(|day| {
                day.rows.iter().map(move |row| {
                    format!(
                        "{}: {} ({}) {}{}",
                        day.label,
                        row.what.as_deref().unwrap_or("-"),
                        row.under.as_deref().unwrap_or("-"),
                        row.span,
                        if row.overlaps { " twice" } else { "" }
                    )
                })
            })
            .collect();
        assert_eq!(
            rows,
            [
                "Today: - (-) 10 AM to 11 AM twice",
                "Today: Album (-) 9 AM to 10:30 AM twice",
                "Today: Drums (Album) midnight to 1 AM",
                "Yesterday: Drums (Album) 10 PM to midnight",
                "Yesterday: Left on (Unknown project) midnight to 9:30 AM",
                "Wed, Dec 9: Left on (Unknown project) midnight to midnight",
                "Tue, Dec 8: Left on (Unknown project) 9 AM to midnight",
            ]
        );
        // What the rows of a day say adds up to what its head says.
        for day in &shown.days {
            let rows: i64 = day.rows.iter().map(|row| row.length.seconds(at(NOW))).sum();
            assert_eq!(rows, day.total.seconds(at(NOW)), "{}", day.label);
        }
        assert_eq!(shown.report.projects[0].name, "Unknown project");
        assert_eq!((shown.report.earlier, shown.report.later), (false, false));
    }

    #[test]
    fn another_week_stands_still_while_the_clock_runs() {
        let environment = Environment::fixed(at(NOW));
        let stores = stores([
            entry("a", "2026-12-03T09:00:00Z", Some("2026-12-03T10:00:00Z"), "Emails", For::None),
            entry("r", "2026-12-11T16:00:00Z", None, "Mix", For::None),
        ]);
        let shown = shown(&stores, &Ask { back: 1, ..ask() }, &environment);
        assert_eq!(shown.report.label, "Last week");
        assert_eq!(
            shown.report.total,
            Live {
                banked: 3_600,
                since: None
            }
        );
        assert!(shown.report.days.iter().all(|day| day.time.since.is_none()));
        assert_eq!((shown.report.earlier, shown.report.later), (false, true));
        assert_eq!(shown.week.seconds(at(NOW)), 3_600);
    }

    #[test]
    fn a_timer_left_on_over_midnight_is_in_todays_list() {
        let environment = Environment::fixed(at("2026-12-11T00:30:00Z"));
        let stores = stores([entry("r", "2026-12-10T22:00:00Z", None, "Mix", For::Todo("t1".into()))]);
        let shown = shown(&stores, &ask(), &environment);
        let read: Vec<(&str, &str, i64, bool)> = shown
            .days
            .iter()
            .flat_map(|day| {
                let label = day.label.as_str();
                day.rows
                    .iter()
                    .map(move |row| (label, row.span.as_str(), row.length.banked, row.length.since.is_some()))
            })
            .collect();
        assert_eq!(
            read,
            [
                ("Today", "midnight to now", 0, true),
                ("Yesterday", "10 PM to midnight", 7_200, false)
            ]
        );
        assert_eq!(shown.days[0].rows[0].length, shown.days[0].total);
    }

    #[test]
    fn a_span_has_its_own_total_and_first_day() {
        let environment = Environment::fixed(at(NOW));
        let stores = stores([
            entry("a", "2026-11-20T09:00:00Z", Some("2026-11-20T10:00:00Z"), "Emails", For::None),
            entry("b", "2026-12-06T09:00:00Z", Some("2026-12-06T10:00:00Z"), "Emails", For::None),
            entry("r", "2026-12-11T16:00:00Z", None, "Mix", For::None),
        ]);
        let spent = Span::ALL.map(|span| {
            let shown = shown(&stores, &Ask { span, ..ask() }, &environment);
            (shown.first.to_string(), shown.spent.seconds(at(NOW)) / 3_600)
        });
        assert_eq!(
            spent,
            [
                ("2026-12-11".to_string(), 1),
                ("2026-12-05".to_string(), 2),
                ("2026-11-12".to_string(), 3)
            ]
        );
    }

    #[test]
    fn a_projects_colour_is_its_own_everywhere() {
        assert_eq!(bar_of(Some("p1")), bar_of(Some("p1")));
        assert_eq!(bar_of(None), NO_BAR);
        let used: BTreeSet<&str> = (0..40).map(|nth| bar_of(Some(&format!("project-{nth}")))).collect();
        assert!(used.len() > 4 && !used.contains(NO_BAR), "{used:?}");
    }

    #[test]
    fn a_paused_entry_shows_what_it_banked() {
        let environment = Environment::fixed(at(NOW));
        let stores = stores([entry("a", "2026-12-11T16:00:00Z", Some("2026-12-11T16:30:00Z"), "Mix", For::None)]);
        let paused = Ask {
            paused: Some(EntryId("a".into())),
            ..ask()
        };
        let row = shown(&stores, &paused, &environment).paused.expect("paused");
        assert_eq!((row.what.as_deref(), row.banked), (Some("Mix"), 1_800));
        assert_eq!(shown(&stores, &ask(), &environment).paused, None);
    }
}
