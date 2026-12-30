//! From the words typed after `task` to one [`Command`].

use time::Date;

use commands::{
    Command, Decision, EntryEdit, Env, EventEdit, NewEvent, ProjectEdit, TimerQuery, TodoEdit, TodoQuery,
    words::{day, day_back},
};
use event::Scope;

/// What the arguments ask for.
#[derive(Debug, Clone, PartialEq)]
pub enum Invocation {
    /// Do this, and print the answer (as JSON when `json`).
    Run { command: Command, json: bool },
    /// Serve the same commands as MCP tools over stdio.
    Mcp,
    /// Bring a copy of old Task's org folder in (`task import old-task`).
    ImportOldTask {
        folder: String,
        /// Say what would happen; write nothing.
        dry_run: bool,
        /// The owner's zone (`Europe/London`): old Task never wrote it down.
        zone: Option<String>,
        /// Print the report as JSON.
        json: bool,
    },
    /// Offline changes on this device from an earlier sign-in: add them to
    /// the documents in use, or stop mentioning them (`task earlier`).
    Earlier { add: bool },
    /// Print the usage.
    Help,
}

pub const USAGE: &str = "usage: task [--json] <command>

  capture <words...>                      put words in the inbox
  inbox                                   the captures waiting
  process <id> <task|done|soon|maybe|someday|keep|delete>
  todos [--all] [--project <name>] [--status <open|waiting|done|cancelled>]
        [--tag <tag>] [--context <context>] [--due-by <day>] [--limit <n>] [--skip <n>]
                                          the open to-dos (or all), and how many there are
  add <words...>                          a to-do: \"Call Sam tomorrow !high #phone +Album\"
  edit <id> [--title <words>] [--notes <words>] [--due <day>] [--scheduled <day>]
        [--project <name>] [--parent <id>] [--repeat <\"every monday\"|RRULE>]
        [--waiting-on <who>] [--asked-on <day>] [--estimate <1h30m>] [--priority <high>]
        [--tag <tag>]... [--no-tag <tag>]... [--context <context>]... [--no-context <context>]...
        [--status <open|done|cancelled>]
                                          change a to-do; `none` takes a date, a project,
                                          a parent, a repeat, a wait or an estimate away
  complete <id>
  today                                   what to do, late, running, today's events
  events [<from> [<to>]]                  events in a range of days (default: the next week)
  event add <title> <start> <end> [--place <place>] [--notes <words>]
        [--repeat <\"every sunday\"|RRULE>] [--ref <system:id>]
                                          times like \"friday 19:00\" or 2026-12-14T19:00:00Z,
                                          or two days for an all-day event
  event edit <id> [--date <day>] [--scope <this|following|all>] [--title <words>]
        [--place <place>] [--notes <words>] [--start <time>] [--end <time>] [--repeat <rule>]
                                          one meeting of a series is <id>@2026-12-14
  event skip <id> [<day>]                 leave one meeting of a series out
  event restore <id> [<day>]              put it back, or bring back a hidden event
  event hidden                            events an outside calendar removed
  event find <system:id>                  the event an outside system calls that
  timer start <description...> [--todo <id>]
  timer stop
  timer list [--from <day>] [--to <day>] [--project <name>] [--todo <id>] [--limit <n>]
  timer edit <id> [--words <words>] [--start <time>] [--end <time>] [--todo <id>] [--project <name>]
                                          a clock alone (17:30) is on the day it started
  report [<from> [<to>]]                  time tracked (default: the last week)
  projects [--all]                        the projects in hand (or all)
  project <name> [<active|on_hold|done|cancelled|stale>] [--name <name>]
        [--start <day>] [--target <day>]
                                          say where a project stands, rename or date it
  earlier <add|keep>                      offline changes here from an earlier sign-in: add
                                          them, or keep them aside
  mcp                                     serve these commands as MCP tools on stdio
  import old-task <folder> [--dry-run] [--zone <IANA>]
                                          bring a copy of an old Task org folder in; the
                                          zone (default $TASK_ZONE) is the one its days were in

A day is YYYY-MM-DD, or today, tomorrow, friday, next friday, yesterday, last
friday. It reads and writes the documents in Drive, as org
$TASK_ORG (default `personal`), through the node at $TASK_NODE (default: this
computer's own). Days are read in the zone this computer is in, or the one in
$TASK_ZONE (Europe/London); $TASK_OFFSET (+02:00) reads them that far from UTC
instead, summer and winter.";

/// A mistake in the arguments, said in words.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}\n\n{USAGE}")]
pub struct Usage(pub String);

fn usage<T>(why: impl Into<String>) -> Result<T, Usage> {
    Err(Usage(why.into()))
}

/// Read the arguments after the program's name.
///
/// # Errors
///
/// [`Usage`] when they are not a command.
pub fn parse(args: &[String], env: &Env) -> Result<Invocation, Usage> {
    let mut args: Vec<&str> = args.iter().map(String::as_str).collect();
    let json = take_flag(&mut args, "--json");
    let Some((&word, rest)) = args.split_first() else {
        return Ok(Invocation::Help);
    };
    let command = match word {
        "help" | "--help" | "-h" => return Ok(Invocation::Help),
        "mcp" => return Ok(Invocation::Mcp),
        "earlier" => match rest {
            ["add"] => return Ok(Invocation::Earlier { add: true }),
            ["keep"] => return Ok(Invocation::Earlier { add: false }),
            _ => return usage("earlier <add|keep>"),
        },
        "import" => return import(rest, json),
        "capture" => Command::Capture {
            words: words(rest, "capture <words...>")?,
        },
        "inbox" => Command::Inbox,
        "process" => match rest {
            [id, decision] => Command::Process {
                id: (*id).to_string(),
                decision: decision_of(decision)?,
            },
            _ => return usage("process <id> <task|done|soon|maybe|someday|keep|delete>"),
        },
        "todos" => Command::Todos(todos(rest)?),
        "edit" => Command::EditTodo(Box::new(edit_todo(rest)?)),
        "add" => Command::AddTodo {
            words: words(rest, "add <words...>")?,
        },
        "complete" | "done" => match rest {
            [id] => Command::Complete { id: (*id).to_string() },
            _ => return usage("complete <id>"),
        },
        "today" => Command::Today,
        "event" => event(rest)?,
        "events" => {
            let (from, to) = range(rest, env, 6)?;
            Command::Events { from, to }
        }
        "timer" => match rest.split_first() {
            Some((&"start", rest)) => {
                let mut rest = rest.to_vec();
                let todo = take_value(&mut rest, "--todo")?;
                Command::StartTimer {
                    description: words(&rest, "timer start <description...>")?,
                    todo,
                }
            }
            Some((&"stop", [])) => Command::StopTimer,
            Some((&"list", rest)) => Command::Timers(timers(rest)?),
            Some((&"edit", rest)) => Command::EditEntry(edit_entry(rest)?),
            _ => return usage("timer <start <description...> [--todo <id>] | stop | list | edit <id>>"),
        },
        "projects" => {
            let mut rest = rest.to_vec();
            let all = take_flag(&mut rest, "--all");
            nothing_more("projects", &rest)?;
            Command::Projects { all }
        }
        "project" => Command::EditProject(edit_project(rest)?),
        "report" => {
            let (from, to) = range(rest, env, -6)?;
            // A report looks back: `from` is a week before `to` unless given.
            Command::Report { from, to }
        }
        other => return usage(format!("there is no command {other:?}")),
    };
    Ok(Invocation::Run { command, json })
}

/// `import old-task <folder> [--dry-run] [--zone <IANA>]`.
fn import(rest: &[&str], json: bool) -> Result<Invocation, Usage> {
    const SHAPE: &str = "import old-task <folder> [--dry-run] [--zone <IANA>]";
    let Some((&"old-task", rest)) = rest.split_first() else {
        return usage(SHAPE);
    };
    let mut rest = rest.to_vec();
    let dry_run = take_flag(&mut rest, "--dry-run");
    let zone = take_value(&mut rest, "--zone")?;
    match rest.as_slice() {
        [folder] => Ok(Invocation::ImportOldTask {
            folder: (*folder).to_string(),
            dry_run,
            zone,
            json,
        }),
        _ => usage(SHAPE),
    }
}

fn todos(rest: &[&str]) -> Result<TodoQuery, Usage> {
    let mut rest = rest.to_vec();
    let query = TodoQuery {
        all: take_flag(&mut rest, "--all"),
        project: take_value(&mut rest, "--project")?,
        status: take_value(&mut rest, "--status")?,
        tag: take_value(&mut rest, "--tag")?,
        context: take_value(&mut rest, "--context")?,
        due_by: take_value(&mut rest, "--due-by")?,
        limit: take_number(&mut rest, "--limit")?,
        skip: take_number(&mut rest, "--skip")?,
    };
    nothing_more("todos", &rest)?;
    Ok(query)
}

fn edit_todo(rest: &[&str]) -> Result<TodoEdit, Usage> {
    let (id, mut rest) = named(rest, "edit <id> [--due <day>] …")?;
    let edit = TodoEdit {
        id,
        title: take_value(&mut rest, "--title")?,
        notes: take_value(&mut rest, "--notes")?,
        due: take_value(&mut rest, "--due")?,
        scheduled: take_value(&mut rest, "--scheduled")?,
        project: take_value(&mut rest, "--project")?,
        add_tags: take_values(&mut rest, "--tag")?,
        remove_tags: take_values(&mut rest, "--no-tag")?,
        add_contexts: take_values(&mut rest, "--context")?,
        remove_contexts: take_values(&mut rest, "--no-context")?,
        parent: take_value(&mut rest, "--parent")?,
        repeat: take_value(&mut rest, "--repeat")?,
        waiting_on: take_value(&mut rest, "--waiting-on")?,
        asked_on: take_value(&mut rest, "--asked-on")?,
        estimate: take_value(&mut rest, "--estimate")?,
        priority: take_value(&mut rest, "--priority")?,
        status: take_value(&mut rest, "--status")?,
    };
    nothing_more("edit", &rest)?;
    Ok(edit)
}

/// `event <add|edit|skip|restore|hidden|find> …`.
fn event(rest: &[&str]) -> Result<Command, Usage> {
    let date = |date: &[&str]| date.first().map(ToString::to_string);
    Ok(match rest {
        ["add", rest @ ..] => Command::AddEvent(add_event(rest)?),
        ["edit", rest @ ..] => Command::EditEvent(edit_event(rest)?),
        ["skip", id] | ["skip", id, _] => Command::SkipEvent {
            id: (*id).to_string(),
            date: date(&rest[2..]),
        },
        ["restore", id] | ["restore", id, _] => Command::RestoreEvent {
            id: (*id).to_string(),
            date: date(&rest[2..]),
        },
        ["hidden"] => Command::HiddenEvents,
        ["find", reference] => Command::FindEvent {
            reference: (*reference).to_string(),
        },
        _ => {
            return usage(
                "event <add <title> <start> <end> | edit <id> | skip <id> [<day>] | restore <id> [<day>] | hidden | find <system:id>>",
            );
        }
    })
}

fn add_event(rest: &[&str]) -> Result<NewEvent, Usage> {
    let mut rest = rest.to_vec();
    let place = take_value(&mut rest, "--place")?;
    let notes = take_value(&mut rest, "--notes")?;
    let repeat = take_value(&mut rest, "--repeat")?;
    let reference = take_value(&mut rest, "--ref")?;
    let [title, start, end] = rest.as_slice() else {
        return usage("event add <title> <start> <end>");
    };
    Ok(NewEvent {
        title: (*title).to_string(),
        start: (*start).to_string(),
        end: (*end).to_string(),
        place,
        notes,
        repeat,
        reference,
    })
}

fn edit_event(rest: &[&str]) -> Result<EventEdit, Usage> {
    let (id, mut rest) = named(rest, "event edit <id> [--start <time>] …")?;
    let edit = EventEdit {
        id,
        date: take_value(&mut rest, "--date")?,
        scope: take_value(&mut rest, "--scope")?.map(|word| scope_of(&word)).transpose()?,
        title: take_value(&mut rest, "--title")?,
        place: take_value(&mut rest, "--place")?,
        notes: take_value(&mut rest, "--notes")?,
        start: take_value(&mut rest, "--start")?,
        end: take_value(&mut rest, "--end")?,
        repeat: take_value(&mut rest, "--repeat")?,
    };
    nothing_more("event edit", &rest)?;
    Ok(edit)
}

fn scope_of(word: &str) -> Result<Scope, Usage> {
    match word {
        "this" => Ok(Scope::This),
        "following" | "this_and_following" => Ok(Scope::ThisAndFollowing),
        "all" => Ok(Scope::All),
        other => usage(format!("{other:?} is not a scope (this, following, all)")),
    }
}

fn timers(rest: &[&str]) -> Result<TimerQuery, Usage> {
    let mut rest = rest.to_vec();
    let query = TimerQuery {
        limit: take_number(&mut rest, "--limit")?,
        from: take_value(&mut rest, "--from")?,
        to: take_value(&mut rest, "--to")?,
        project: take_value(&mut rest, "--project")?,
        todo: take_value(&mut rest, "--todo")?,
    };
    nothing_more("timer list", &rest)?;
    Ok(query)
}

fn edit_entry(rest: &[&str]) -> Result<EntryEdit, Usage> {
    let (id, mut rest) = named(rest, "timer edit <id> [--end <time>] …")?;
    let edit = EntryEdit {
        id,
        description: take_value(&mut rest, "--words")?,
        start: take_value(&mut rest, "--start")?,
        end: take_value(&mut rest, "--end")?,
        todo: take_value(&mut rest, "--todo")?,
        project: take_value(&mut rest, "--project")?,
    };
    nothing_more("timer edit", &rest)?;
    Ok(edit)
}

/// `project <name> [<state>] …`.
fn edit_project(rest: &[&str]) -> Result<ProjectEdit, Usage> {
    let (project, mut rest) = named(rest, "project <name> [<state>] [--name <name>] [--start <day>] [--target <day>]")?;
    let name = take_value(&mut rest, "--name")?;
    let start = take_value(&mut rest, "--start")?;
    let target = take_value(&mut rest, "--target")?;
    let state = (!rest.is_empty()).then(|| rest.remove(0).to_string());
    nothing_more("project", &rest)?;
    Ok(ProjectEdit {
        project,
        name,
        state,
        start,
        target,
    })
}

/// The first argument, which names what is changed, and the rest.
fn named<'a>(rest: &[&'a str], shape: &str) -> Result<(String, Vec<&'a str>), Usage> {
    match rest.split_first() {
        Some((id, rest)) if !id.starts_with("--") => Ok(((*id).to_string(), rest.to_vec())),
        _ => usage(shape),
    }
}

fn nothing_more(command: &str, rest: &[&str]) -> Result<(), Usage> {
    match rest.first() {
        Some(extra) => usage(format!("{command} takes no {extra}")),
        None => Ok(()),
    }
}

fn words(rest: &[&str], shape: &str) -> Result<String, Usage> {
    if rest.is_empty() {
        return usage(shape);
    }
    Ok(rest.join(" "))
}

fn decision_of(word: &str) -> Result<Decision, Usage> {
    Ok(match word {
        "task" => Decision::Task,
        "done" => Decision::Done,
        "soon" => Decision::Soon,
        "maybe" => Decision::Maybe,
        "someday" => Decision::Someday,
        "keep" => Decision::Keep,
        "delete" => Decision::Delete,
        other => {
            return usage(format!(
                "{other:?} is not a decision (task, done, soon, maybe, someday, keep, delete)"
            ));
        }
    })
}

/// `[<from> [<to>]]`. With none, the day today and `span` days on (a
/// negative span: that many days back, to today). With only `from`, to the
/// same day.
fn range(rest: &[&str], env: &Env, span: i64) -> Result<(Date, Date), Usage> {
    let today = env.today();
    let read = if span < 0 { day_back } else { day };
    let date = |word: &str| {
        // A longer ISO text (`date -Iseconds`) is the day it begins with. Only
        // plain letters: anything else would be cut mid-letter.
        if word.is_ascii()
            && let Ok(day) = word.parse::<Date>()
        {
            return Ok(day);
        }
        read(word, today).map_err(|why| Usage(why.to_string()))
    };
    let shifted = |days: i64| today.plus_days(days).ok_or_else(|| Usage("that is past the last date".into()));
    match rest {
        [] if span >= 0 => Ok((today, shifted(span)?)),
        [] => Ok((shifted(span)?, today)),
        [from] => {
            let from = date(from)?;
            Ok((from, from))
        }
        [from, to] => Ok((date(from)?, date(to)?)),
        _ => usage("a range is <from> [<to>]"),
    }
}

fn take_flag(args: &mut Vec<&str>, flag: &str) -> bool {
    let before = args.len();
    args.retain(|arg| *arg != flag);
    args.len() != before
}

fn take_value(args: &mut Vec<&str>, flag: &str) -> Result<Option<String>, Usage> {
    let Some(at) = args.iter().position(|arg| *arg == flag) else {
        return Ok(None);
    };
    if at + 1 >= args.len() {
        return usage(format!("{flag} wants a value"));
    }
    let value = args.remove(at + 1).to_string();
    args.remove(at);
    Ok(Some(value))
}

/// Every value of a flag that may be said more than once.
fn take_values(args: &mut Vec<&str>, flag: &str) -> Result<Vec<String>, Usage> {
    let mut values = Vec::new();
    while let Some(value) = take_value(args, flag)? {
        values.push(value);
    }
    Ok(values)
}

fn take_number(args: &mut Vec<&str>, flag: &str) -> Result<Option<usize>, Usage> {
    take_value(args, flag)?
        .map(|value| {
            value
                .parse::<usize>()
                .map_err(|_| Usage(format!("{flag} wants a number, not {value:?}")))
        })
        .transpose()
}
