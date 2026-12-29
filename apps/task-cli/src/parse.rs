//! From the words typed after `task` to one [`Command`].

use time::Date;

use commands::{Command, Decision, Env};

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
    /// Print the usage.
    Help,
}

pub const USAGE: &str = "usage: task [--json] <command>

  capture <words...>                      put words in the inbox
  inbox                                   the captures waiting
  process <id> <task|done|soon|maybe|someday|keep|delete>
  todos [--all]                           the open to-dos (or all)
  add <words...>                          a to-do: \"Call Sam tomorrow !high #phone +Album\"
  complete <id>
  today                                   what to do, late, running, today's events
  event add <title> <start> <end>         times like 2026-12-14T19:00:00Z
  events [<from> [<to>]]                  events in a range of days (default: the next week)
  timer start <description...> [--todo <id>]
  timer stop
  timer list [--limit <n>]
  report [<from> [<to>]]                  time tracked (default: the last week)
  mcp                                     serve these commands as MCP tools on stdio
  import old-task <folder> [--dry-run] [--zone <IANA>]
                                          bring a copy of an old Task org folder in; the
                                          zone (default $TASK_ZONE) is the one its days were in

Dates are YYYY-MM-DD. It reads and writes the documents in Drive, as org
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
        "todos" => {
            let mut rest = rest.to_vec();
            let all = take_flag(&mut rest, "--all");
            if let Some(extra) = rest.first() {
                return usage(format!("todos takes no {extra}"));
            }
            Command::Todos { all }
        }
        "add" => Command::AddTodo {
            words: words(rest, "add <words...>")?,
        },
        "complete" | "done" => match rest {
            [id] => Command::Complete { id: (*id).to_string() },
            _ => return usage("complete <id>"),
        },
        "today" => Command::Today,
        "event" => match rest {
            ["add", title, start, end] => Command::AddEvent {
                title: (*title).to_string(),
                start: (*start).to_string(),
                end: (*end).to_string(),
            },
            _ => return usage("event add <title> <start> <end>"),
        },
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
            Some((&"list", rest)) => {
                let mut rest = rest.to_vec();
                let limit = take_value(&mut rest, "--limit")?
                    .map(|limit| {
                        limit
                            .parse::<usize>()
                            .map_err(|_| Usage(format!("--limit wants a number, not {limit:?}")))
                    })
                    .transpose()?;
                Command::Timers { limit }
            }
            _ => return usage("timer <start <description...> [--todo <id>] | stop | list [--limit <n>]>"),
        },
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

fn date(word: &str) -> Result<Date, Usage> {
    word.parse().map_err(|_| Usage(format!("{word:?} is not a date like 2026-12-14")))
}

/// `[<from> [<to>]]`. With none, the day today and `span` days on (a
/// negative span: that many days back, to today). With only `from`, to the
/// same day.
fn range(rest: &[&str], env: &Env, span: i64) -> Result<(Date, Date), Usage> {
    let today = env.today();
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
