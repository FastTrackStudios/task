//! One to-do in full: title, notes (saved after a pause in typing, as old
//! Task did), priority, dates, estimate, the clock, complete and delete.

use std::{cell::Cell, rc::Rc};

use dioxus::prelude::*;
use kit::{environment::use_environment, toast::use_toasts};
use lucide_dioxus::{ArrowLeft, Timer as TimerIcon, Trash};
use time::Duration;
use timer::Timers as _;
use todo::{Priority, Todo, TodoAction, Todos as _};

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
    let notes_save = {
        let (services, id, environment, ticket) = (services.clone(), id.clone(), environment.clone(), ticket.clone());
        move |text: String| {
            let mine = ticket.get() + 1;
            ticket.set(mine);
            let (services, id, environment, ticket) = (services.clone(), id.clone(), environment.clone(), ticket.clone());
            spawn(async move {
                environment.sleep_millis(NOTES_PAUSE_MILLIS).await;
                if is_latest(mine, ticket.get()) {
                    let _ = services.todos.execute(TodoAction::SetNotes { id, notes: text });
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
                value: "{todo.notes}",
                oninput: {
                    let save = notes_save.clone();
                    move |event| save(event.value())
                },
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
