//! Asking for some of the to-dos, and changing one.

use std::collections::BTreeSet;

use people::Person;
use time::Date;
use todo::{Filter, Priority, Repeat, Status, Todo, TodoAction, TodoId, Todos};

use crate::{Env, Failure, Reply, Services, TodoEdit, TodoQuery, projects, todo_row, words};

/// The to-dos that match, the oldest first, and how many match in all when
/// only some of them are given.
pub(crate) fn query(services: &Services, env: &Env, query: &TodoQuery) -> Result<Reply, Failure> {
    let status = query.status.as_deref().map(status).transpose()?;
    let project = query.project.as_deref().map(|name| projects::find(services, name)).transpose()?;
    let filter = Filter {
        project: project.map(|project| project.core.id),
        status,
        // Asking for the done ones is asking for finished ones.
        open_only: !query.all && status.is_none(),
        due_on_or_before: query.due_by.as_deref().map(|day| words::day(day, env.today())).transpose()?,
        ..Filter::default()
    };
    let list = services.todos.list();
    let found: Vec<&Todo> = list
        .query(&filter)
        .into_iter()
        .filter(|todo| query.tag.as_deref().is_none_or(|tag| !named(&todo.tags, '#', tag).is_empty()))
        .filter(|todo| {
            query
                .context
                .as_deref()
                .is_none_or(|context| !named(&todo.contexts, '@', context).is_empty())
        })
        .collect();
    let total = found.len();
    let todos = found
        .into_iter()
        .skip(query.skip.unwrap_or(0))
        .take(query.limit.unwrap_or(usize::MAX))
        .map(todo_row)
        .collect();
    Ok(Reply::Todos { todos, total })
}

/// Those of `marks` that `wanted` names, whatever the case, with or without
/// the `sign` in front.
fn named<'a>(marks: &'a BTreeSet<String>, sign: char, wanted: &str) -> Vec<&'a String> {
    let bare = |text: &str| text.trim().trim_start_matches(sign).to_lowercase();
    marks.iter().filter(|have| bare(have) == bare(wanted)).collect()
}

/// Change a to-do: all of what was asked, or (when one part is refused) none.
pub(crate) fn edit(services: &Services, env: &Env, edit: &TodoEdit) -> Result<Reply, Failure> {
    let id = TodoId(edit.id.trim().to_string());
    let todo = services.todos.get(id.clone()).ok_or_else(|| missing(&id))?;
    let nothing = TodoEdit {
        id: edit.id.clone(),
        ..TodoEdit::default()
    };
    if *edit == nothing {
        return Err(Failure::Input("say what to change about the to-do".into()));
    }
    let actions = changes(services, &todo, edit, env.today())?;
    let mut after = services.todos.list();
    for action in &actions {
        after = after.apply(action)?;
    }
    for action in actions {
        services.todos.execute(action)?;
    }
    Ok(Reply::Done { id: Some(id.0) })
}

pub(crate) fn missing(id: &TodoId) -> Failure {
    Failure::NotFound {
        what: "to-do",
        id: id.0.clone(),
    }
}

/// The actions `edit` comes to, its own words and places first, then where
/// it stands.
fn changes(services: &Services, todo: &Todo, edit: &TodoEdit, today: Date) -> Result<Vec<TodoAction>, Failure> {
    let mut actions = said(services, todo, edit, today)?;
    actions.extend(marks(todo, edit));
    if let Some(text) = &edit.repeat {
        actions.extend(repeat(todo, edit, text, today)?);
    }
    let waiting = waiting(todo, edit, today)?;
    let asked = edit.status.as_deref().map(status).transpose()?;
    // Saying who it waits on (or no one) already says waiting or open.
    let asked = asked.filter(|status| waiting.is_none() || status.is_terminal());
    actions.extend(waiting);
    if let Some(status) = asked {
        actions.extend(standing(todo, status, today)?);
    }
    Ok(actions)
}

/// The changes that each set one field.
fn said(services: &Services, todo: &Todo, edit: &TodoEdit, today: Date) -> Result<Vec<TodoAction>, Failure> {
    let id = || todo.id.clone();
    let day = |text: &str| words::day(text, today);
    let mut actions = Vec::new();
    if let Some(title) = &edit.title {
        actions.push(TodoAction::SetTitle {
            id: id(),
            title: title.clone(),
        });
    }
    if let Some(notes) = &edit.notes {
        actions.push(TodoAction::SetNotes {
            id: id(),
            notes: notes.clone(),
            was: Some(todo.notes.clone()),
        });
    }
    if let Some(word) = &edit.priority {
        actions.push(TodoAction::SetPriority {
            id: id(),
            priority: priority(word)?,
        });
    }
    if let Some(text) = &edit.due {
        actions.push(TodoAction::SetDue {
            id: id(),
            due: words::or_none(text, day)?,
        });
    }
    if let Some(text) = &edit.scheduled {
        actions.push(TodoAction::SetScheduled {
            id: id(),
            scheduled: words::or_none(text, day)?,
        });
    }
    if let Some(text) = &edit.estimate {
        actions.push(TodoAction::SetEstimate {
            id: id(),
            estimate: words::or_none(text, |text| words::length(text, today))?,
        });
    }
    if let Some(name) = &edit.project {
        let project = words::or_none(name, |name| projects::find(services, name))?;
        actions.push(TodoAction::SetProject {
            id: id(),
            project: project.map(|project| project.core.id),
        });
    }
    if let Some(parent) = &edit.parent {
        actions.push(TodoAction::SetParent {
            id: id(),
            parent: words::or_none(parent, |parent| Ok(TodoId(parent.to_string())))?,
        });
    }
    Ok(actions)
}

/// The tags and contexts to take off, as the to-do has them, and to put on.
fn marks(todo: &Todo, edit: &TodoEdit) -> Vec<TodoAction> {
    let tag = |word: &String, on: bool| TodoAction::SetTag {
        id: todo.id.clone(),
        tag: word.clone(),
        on,
    };
    let context = |word: &String, on: bool| TodoAction::SetContext {
        id: todo.id.clone(),
        context: word.clone(),
        on,
    };
    let mut actions = Vec::new();
    for gone in &edit.remove_tags {
        actions.extend(named(&todo.tags, '#', gone).into_iter().map(|word| tag(word, false)));
    }
    for gone in &edit.remove_contexts {
        actions.extend(named(&todo.contexts, '@', gone).into_iter().map(|word| context(word, false)));
    }
    actions.extend(edit.add_tags.iter().map(|word| tag(word, true)));
    actions.extend(edit.add_contexts.iter().map(|word| context(word, true)));
    actions
}

/// Start, change or stop its repeat. One with no day at all is due on the
/// repeat's first, as `every monday` typed into quick-add is.
fn repeat(todo: &Todo, edit: &TodoEdit, text: &str, today: Date) -> Result<Vec<TodoAction>, Failure> {
    let Some(phrase) = words::or_none(text, |text| words::repeat(text, today))? else {
        return Ok(vec![TodoAction::SetRepeat {
            id: todo.id.clone(),
            repeat: None,
        }]);
    };
    let mut actions = vec![TodoAction::SetRepeat {
        id: todo.id.clone(),
        repeat: Some(Repeat::new(&phrase.rule, phrase.anchor)?),
    }];
    if todo.occurrence_date().is_none() && edit.due.is_none() && edit.scheduled.is_none() {
        actions.push(TodoAction::SetDue {
            id: todo.id.clone(),
            due: Some(phrase.first),
        });
    }
    Ok(actions)
}

/// Who it waits on and since when: a new person was asked today unless the
/// edit says otherwise, and a day alone corrects when the same person was.
fn waiting(todo: &Todo, edit: &TodoEdit, today: Date) -> Result<Option<TodoAction>, Failure> {
    let asked = edit.asked_on.as_deref().map(|text| words::day_back(text, today)).transpose()?;
    let id = todo.id.clone();
    let have = todo.waiting.as_ref();
    let person = match &edit.waiting_on {
        Some(name) if words::is_none(name) => return Ok(have.map(|_| TodoAction::StopWaiting { id })),
        Some(name) => Person::named(name).map_err(|why| Failure::Input(why.to_string()))?,
        None => match (asked, have) {
            (None, _) => return Ok(None),
            (Some(_), Some(have)) => have.person.clone(),
            (Some(_), None) => return Err(Failure::Input("say who it waits on, with waiting_on".into())),
        },
    };
    let since = have.filter(|have| have.person.is_same_as(&person)).map(|have| have.asked_on);
    Ok(Some(TodoAction::WaitOn {
        id,
        person,
        asked_on: asked.or(since).unwrap_or(today),
    }))
}

/// The action that makes `todo` stand at `status`; none when it does already.
fn standing(todo: &Todo, status: Status, today: Date) -> Result<Option<TodoAction>, Failure> {
    let id = todo.id.clone();
    Ok(match status {
        same if same == todo.status => None,
        Status::Done => Some(TodoAction::Complete { id, on: today }),
        Status::Cancelled => Some(TodoAction::Cancel { id }),
        Status::Open if todo.status == Status::Waiting => Some(TodoAction::StopWaiting { id }),
        Status::Open => Some(TodoAction::Reopen { id }),
        Status::Waiting => return Err(Failure::Input("say who it waits on, with waiting_on".into())),
    })
}

/// A status can't be cleared: `none`, or no word, is not one.
fn status(word: &str) -> Result<Status, Failure> {
    let said = Some(word).filter(|word| !words::is_none(word));
    said.and_then(Status::parse)
        .ok_or_else(|| Failure::Input(format!("{word:?} is not a status: open, waiting, done or cancelled")))
}

fn priority(word: &str) -> Result<Priority, Failure> {
    Priority::parse(word.trim().trim_start_matches('!'))
        .ok_or_else(|| Failure::Input(format!("{word:?} is not a priority: none, low, normal, high or critical")))
}
