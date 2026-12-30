//! One to-do in full: title, notes (saved after a pause in typing, as old
//! Task did), priority, dates, estimate, the clock, complete and delete.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use dioxus::prelude::*;
use kit::{environment::use_environment, toast::use_toasts};
use lucide_dioxus::{ArrowLeft, Timer as TimerIcon, Trash};
use time::Duration;
use timer::Timers as _;
use todo::{Priority, Todo, TodoAction, TodoId, Todos as _};

use crate::{
    TodoServices,
    board::{estimate_word, priority_pill, priority_word},
    send, track,
};

/// How long typing in the notes pauses before it is saved.
pub const NOTES_PAUSE_MILLIS: u64 = 1500;

/// The estimates offered, in minutes.
pub const ESTIMATE_MINUTES: [i64; 6] = [5, 15, 30, 60, 120, 240];

/// Whether a save scheduled at `ticket` is still the latest typing.
pub fn is_latest(ticket: u64, latest: u64) -> bool {
    ticket == latest
}

/// The notes field of the to-do that is open.
pub(crate) struct Notes {
    id: TodoId,
    /// The notes the page was last given.
    given: String,
    /// What the field said when the typing now going on began.
    pub(crate) said: String,
    /// What is typed and not saved yet.
    pub(crate) typed: Option<String>,
}

impl Notes {
    pub(crate) fn of(todo: &Todo) -> Notes {
        Notes {
            id: todo.id.clone(),
            given: todo.notes.clone(),
            said: todo.notes.clone(),
            typed: None,
        }
    }

    /// The page is drawn with `todo`: words that arrived show, unless
    /// somebody is typing.
    pub(crate) fn show(&mut self, services: &TodoServices, todo: &Todo) -> String {
        if self.id != todo.id {
            self.save(services);
            *self = Notes::of(todo);
        } else if self.given != todo.notes {
            self.given.clone_from(&todo.notes);
            if self.typed.is_none() {
                self.said.clone_from(&todo.notes);
            }
        }
        self.typed.as_ref().unwrap_or(&self.said).clone()
    }

    /// Save what was typed, if anything is waiting.
    pub(crate) fn save(&mut self, services: &TodoServices) {
        let Some(typed) = self.typed.take() else { return };
        let _ = services.todos.execute(TodoAction::SetNotes {
            id: self.id.clone(),
            notes: typed.clone(),
            was: Some(core::mem::replace(&mut self.said, typed)),
        });
    }
}

/// The whole to-do.
#[component]
pub fn TodoDetail(services: TodoServices, todo: Todo, on_close: EventHandler<()>) -> Element {
    let environment = use_environment();
    let mut toasts = use_toasts();
    let ticket = use_hook(|| Rc::new(Cell::new(0u64)));
    let id = todo.id.clone();
    let moving = services.timers.log().in_progress(&timer::For::Todo(id.0.clone()));
    let today = environment.today();
    let tomorrow = today.plus_days(1);
    let done = !todo.is_open();
    let notes = use_hook(|| Rc::new(RefCell::new(Notes::of(&todo))));
    let notes_text = notes.borrow_mut().show(&services, &todo);
    // Closed before the pause is over, what was typed is saved at once.
    use_drop({
        let (services, notes) = (services.clone(), notes.clone());
        move || notes.borrow_mut().save(&services)
    });
    let notes_typed = {
        let (services, environment) = (services.clone(), environment.clone());
        move |text: String| {
            let mine = ticket.get() + 1;
            ticket.set(mine);
            notes.borrow_mut().typed = Some(text);
            let (services, environment, ticket, notes) = (services.clone(), environment.clone(), ticket.clone(), notes.clone());
            spawn(async move {
                environment.sleep_millis(NOTES_PAUSE_MILLIS).await;
                if is_latest(mine, ticket.get()) {
                    notes.borrow_mut().save(&services);
                }
            });
        }
    };
    let set = {
        let services = services.clone();
        move |action: TodoAction| send(&services, &mut toasts, action)
    };
    rsx! {
        div { class: "mx-auto flex w-full max-w-2xl flex-col gap-4 px-4 pt-5 pb-8 sm:px-8",
            button { class: "flex items-center gap-1 text-sm text-muted-foreground", onclick: move |_| on_close.call(()), ArrowLeft { size: 16 } "To-dos" }
            input {
                class: "bg-transparent text-xl font-semibold outline-none",
                value: "{todo.title}",
                onchange: {
                    let (mut set, id) = (set.clone(), id.clone());
                    move |event| set(TodoAction::SetTitle { id: id.clone(), title: event.value() })
                },
            }
            textarea {
                class: "min-h-32 rounded-lg border border-border bg-card p-3 text-[15px] outline-none",
                placeholder: "Notes",
                value: "{notes_text}",
                oninput: move |event| notes_typed(event.value()),
            }
            div { class: "flex flex-wrap items-center gap-2",
                for priority in [Priority::Critical, Priority::High, Priority::Normal, Priority::Low] {
                    button {
                        key: "{priority_word(priority)}",
                        class: "rounded-full px-3 py-1 text-xs {priority_pill(priority)}",
                        "aria-pressed": "{todo.priority == priority}",
                        onclick: {
                            let (mut set, id) = (set.clone(), id.clone());
                            move |_| set(TodoAction::SetPriority { id: id.clone(), priority })
                        },
                        "{priority_word(priority)}"
                    }
                }
            }
            div { class: "flex flex-wrap items-center gap-2 text-sm",
                span { class: "text-muted-foreground", "Due" }
                button {
                    class: "rounded-full border border-border px-3 py-1",
                    onclick: {
                        let (mut set, id) = (set.clone(), id.clone());
                        move |_| set(TodoAction::SetDue { id: id.clone(), due: Some(today) })
                    },
                    "Today"
                }
                button {
                    class: "rounded-full border border-border px-3 py-1",
                    onclick: {
                        let (mut set, id) = (set.clone(), id.clone());
                        move |_| set(TodoAction::SetDue { id: id.clone(), due: tomorrow })
                    },
                    "Tomorrow"
                }
                if let Some(due) = todo.due {
                    span { class: "text-muted-foreground", "{kit::format::date_short(due)}" }
                    button {
                        class: "text-xs text-muted-foreground",
                        onclick: {
                            let (mut set, id) = (set.clone(), id.clone());
                            move |_| set(TodoAction::SetDue { id: id.clone(), due: None })
                        },
                        "Clear"
                    }
                }
            }
            div { class: "flex flex-wrap items-center gap-2 text-sm",
                span { class: "text-muted-foreground", "Estimate" }
                for minutes in ESTIMATE_MINUTES {
                    button {
                        key: "{minutes}",
                        class: "rounded-full border border-border px-3 py-1",
                        onclick: {
                            let (mut set, id) = (set.clone(), id.clone());
                            move |_| set(TodoAction::SetEstimate { id: id.clone(), estimate: Some(Duration::seconds(minutes * 60)) })
                        },
                        "{estimate_word(Duration::seconds(minutes * 60))}"
                    }
                }
            }
            div { class: "flex flex-wrap items-center gap-2",
                button {
                    class: "flex items-center gap-1 rounded-lg border border-border px-3 py-2 text-sm",
                    onclick: {
                        let (services, environment, id, title) = (services.clone(), environment.clone(), id.clone(), todo.title.clone());
                        move |_| track(&services, &environment, &id, &title, moving)
                    },
                    TimerIcon { size: 16 }
                    if moving { "Stop the clock" } else { "Start the clock" }
                }
                button {
                    class: "rounded-lg bg-primary px-3 py-2 text-sm text-primary-foreground",
                    onclick: {
                        let (mut set, todo) = (set.clone(), todo.clone());
                        move |_| set(todo::click(&todo, today))
                    },
                    if done { "Reopen" } else { "Complete" }
                }
                button {
                    class: "ml-auto flex items-center gap-1 text-sm text-rose-400",
                    onclick: {
                        let (mut set, id) = (set.clone(), id.clone());
                        move |_| {
                            set(TodoAction::Delete { id: id.clone() });
                            on_close.call(());
                        }
                    },
                    Trash { size: 16 }
                    "Delete"
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_keystroke_saves() {
        assert!(is_latest(3, 3));
        assert!(!is_latest(2, 3), "typing again cancels the earlier save");
    }
}
