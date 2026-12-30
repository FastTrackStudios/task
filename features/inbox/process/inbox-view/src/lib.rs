//! The inbox: every capture, once, until it is empty.
//!
//! Capture is free (the button, quick-add, the CLI, an assistant) and lands
//! here; this screen is where each capture becomes what it is. It is a
//! **deck**: the due captures (open ones whose snooze has come, and
//! suggestions) are frozen into a queue when the screen opens, then one
//! [`ProcessCard`] at a time. The card decides; this screen keeps the place,
//! says what each decision did, and offers Undo where undoing is honest.
//!
//! Ported from old Task's `pages/inbox.rs` and `process.rs` (PARITY
//! `ui.inbox.*`, `ui.process.*`). Left behind with the things that made them:
//! the note outcomes (a note is a Drive page, not Task's), the dead Clarify
//! mode, mail/watch/reading kinds. New: an event outcome, and Waiting on
//! someone reachable from the card.
//!
//! **Handed in:** [`InboxServices`] (the five stores and who I am), and
//! `kit::KitProvider` above it (clock, device, toasts). **The session lives
//! outside reactive state**: the frozen queue is held in a hook, and the
//! signals are the things drawn (the rows, the deck's captures, where the
//! deck is), each set only when it changed.

pub mod card;
pub mod deck;
pub mod gesture;
pub mod run;
pub mod shape;

use std::{cell::RefCell, rc::Rc};

use capture::{Capture, CaptureList, Captures as _};
use dioxus::prelude::*;
use kit::{
    components::{Button, ButtonVariant, Heading, HeadingLevel, Text, TextVariant},
    environment::{Environment, use_environment},
    section_header::{SectionHeader, SectionMenuItem},
    signals::{set_if_changed, use_feed},
    toast::use_toasts,
};
use lucide_dioxus::{Bot, Check, Lightbulb, Play, Sparkles, SquarePen, X};
use process::{Card, Write};

pub use card::ProcessCard;
use deck::{CaptureKind, Decided, Queue, Reading, Row, progress_percent, row, tag_tint, toast_for};
pub use run::InboxServices;

/// What the inbox draws, computed from the store.
#[derive(Debug, Clone, Default, PartialEq)]
struct Shown {
    /// The deck's captures, in their frozen order.
    items: Vec<Capture>,
    /// The list's rows: those still due.
    rows: Vec<Row>,
    /// Whether nothing is waiting at all.
    nothing_due: bool,
}

/// The session: the frozen queue. Held outside reactive state.
#[derive(Default)]
struct Session {
    queue: Queue,
}

fn shown(session: &mut Session, list: &CaptureList, environment: &Environment, me: &people::Creator) -> Shown {
    let today = environment.today();
    session.queue.absorb(list, today);
    let zone = environment.zone();
    let reading = Reading {
        me,
        now: environment.now(),
        zone: &zone,
        zones: environment,
    };
    let rows: Vec<Row> = session
        .queue
        .open_rows(list, today)
        .into_iter()
        .map(|(at, capture)| row(at, capture, &reading))
        .collect();
    Shown {
        items: session.queue.items().to_vec(),
        nothing_due: list.due_queue(today).is_empty(),
        rows,
    }
}

/// The inbox screen. `on_capture` opens the capture surface; `on_open_todos`
/// goes to the to-do list (the two things a person does with an empty
/// inbox).
#[component]
pub fn InboxView(services: InboxServices, on_capture: EventHandler<()>, on_open_todos: EventHandler<()>) -> Element {
    let environment = use_environment();
    let session = use_hook(|| Rc::new(RefCell::new(Session::default())));
    let first = use_hook(|| shown(&mut session.borrow_mut(), &services.captures.list(), &environment, &services.me));
    let mut items = use_signal(|| first.items.clone());
    let mut rows = use_signal(|| first.rows.clone());
    let mut nothing_due = use_signal(|| first.nothing_due);
    let mut deck = use_signal(|| None::<usize>);

    let feed_services = services.clone();
    let feed_environment = environment.clone();
    let take_services = services.clone();
    use_feed(
        move || feed_services.captures.changes(),
        move |list: CaptureList| {
            let next = shown(&mut session.borrow_mut(), &list, &feed_environment, &take_services.me);
            set_if_changed(&mut items, next.items);
            set_if_changed(&mut rows, next.rows);
            set_if_changed(&mut nothing_due, next.nothing_due);
        },
    );

    // Nothing due: an ordinary page offering the two things a person does next.
    if nothing_due() && items.read().is_empty() {
        return rsx! { Clear { on_capture, on_open_todos } };
    }

    // The deck, over the list, from the row you tapped (or the top).
    if let Some(start) = deck() {
        return rsx! {
            div { class: "fixed inset-0 z-40 bg-background",
                ProcessDeck {
                    services: services.clone(),
                    items: items(),
                    start,
                    on_exit: move |()| deck.set(None),
                }
            }
        };
    }

    let left = rows.read().len();
    let header_label = if left > 0 { "Process the inbox" } else { "Capture" };
    let header_icon = if left > 0 {
        rsx! { Play { size: 17 } }
    } else {
        rsx! { SquarePen { size: 19 } }
    };
    rsx! {
        div { class: "mx-auto flex w-full max-w-3xl flex-col px-4 pt-5 pb-6 sm:px-8",
            div { class: "-mx-4 -mt-5 pb-1 sm:-mx-8",
                SectionHeader {
                    title: "Inbox".to_string(),
                    action: header_icon,
                    action_label: header_label.to_string(),
                    action_text: (left > 0).then(|| format!("Process {left}")),
                    on_action: move |()| {
                        if left > 0 {
                            deck.set(Some(0));
                        } else {
                            on_capture.call(());
                        }
                    },
                    SectionMenuItem {
                        label: "Capture",
                        icon: rsx! { SquarePen { size: 18 } },
                        on_click: move |()| on_capture.call(()),
                    }
                }
            }
            if left == 0 {
                p { class: "py-24 text-center text-[15px] text-muted-foreground", "Inbox zero. Everything you captured has a place." }
            }
            ul { class: "flex flex-col",
                for row in rows.read().iter().cloned() {
                    InboxRow { key: "{row.id}", row, on_open: move |at| deck.set(Some(at)) }
                }
            }
        }
    }
}

/// The empty inbox.
#[component]
fn Clear(on_capture: EventHandler<()>, on_open_todos: EventHandler<()>) -> Element {
    rsx! {
        div { class: "mx-auto flex max-w-md flex-col items-center gap-4 px-6 py-24 text-center",
            Heading { level: HeadingLevel::H2, "Inbox clear" }
            Text { variant: TextVariant::Muted, "Nothing waiting to be processed. Captures land here until you decide what they are." }
            div { class: "flex flex-wrap justify-center gap-2",
                Button { variant: ButtonVariant::Primary, on_click: move |_| on_capture.call(()), "Capture" }
                Button { variant: ButtonVariant::Outline, on_click: move |_| on_open_todos.call(()), "Go to to-dos" }
            }
        }
    }
}

/// The icon tile that leads a row.
#[component]
fn KindTile(kind: CaptureKind) -> Element {
    let icon = match kind {
        CaptureKind::Suggested => rsx! { Sparkles { size: 16 } },
        CaptureKind::Agent => rsx! { Bot { size: 16 } },
        CaptureKind::Thought => rsx! { Lightbulb { size: 16 } },
    };
    rsx! {
        span {
            class: "flex size-8 shrink-0 items-center justify-center rounded-[10px] {kind.tint()}",
            "aria-label": "{kind.label()}",
            {icon}
        }
    }
}

#[component]
fn InboxRow(row: Row, on_open: EventHandler<usize>) -> Element {
    let at = row.at;
    let has_meta = row.from.is_some() || !row.tags.is_empty() || !row.contexts.is_empty();
    rsx! {
        li {
            button {
                r#type: "button",
                class: "flex w-full items-start gap-3 rounded-xl px-2 py-2.5 text-left active:bg-accent/60 hover:bg-accent/40",
                onclick: move |_| on_open.call(at),
                KindTile { kind: row.kind }
                span { class: "flex min-w-0 flex-1 flex-col gap-0.5 pt-0.5",
                    span { class: "flex items-baseline gap-2",
                        span { class: "line-clamp-2 min-w-0 flex-1 text-[16px] leading-[22px] text-foreground", "{row.title}" }
                        span { class: "shrink-0 text-[13px] tabular-nums text-muted-foreground", "{row.age}" }
                    }
                    if !row.rest.is_empty() {
                        span { class: "line-clamp-1 text-[14px] leading-5 text-muted-foreground", "{row.rest}" }
                    }
                    if has_meta {
                        span { class: "mt-0.5 flex min-w-0 flex-wrap items-center gap-1.5 text-[13px] text-muted-foreground",
                            if let Some(from) = row.from.clone() {
                                span { "{from}" }
                            }
                            for tag in row.tags.iter() {
                                span {
                                    key: "t-{tag}",
                                    "data-testid": "inbox-tag",
                                    class: "rounded-md px-1.5 py-px text-[12px] font-medium leading-[18px] {tag_tint(tag)}",
                                    "#{tag}"
                                }
                            }
                            for context in row.contexts.iter() {
                                span {
                                    key: "c-{context}",
                                    "data-testid": "inbox-context",
                                    class: "inline-flex items-center gap-1 rounded-full border border-border px-2 py-px text-[12px] leading-[18px] text-foreground/80",
                                    "@{context}"
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The deck: a frozen queue, a cursor, and the card for the capture under
/// it. Every outcome advances; Undo steps back.
#[component]
fn ProcessDeck(services: InboxServices, items: Vec<Capture>, #[props(default)] start: usize, on_exit: EventHandler<()>) -> Element {
    let mut toasts = use_toasts();
    let mut cursor = use_signal(move || start);
    let total = items.len();
    let at = cursor();

    if at >= total {
        return rsx! {
            div { class: "flex h-full flex-col items-center justify-center gap-4 px-6 text-center",
                div { class: "flex size-14 items-center justify-center rounded-2xl bg-primary/15 text-primary", Check { size: 28 } }
                Heading { level: HeadingLevel::H2, "Inbox processed" }
                Text { variant: TextVariant::Muted, class: "max-w-md",
                    "Everything you captured has a place. What you put off comes back when it's due."
                }
                Button { variant: ButtonVariant::Primary, on_click: move |_| on_exit.call(()), "Done" }
            }
        };
    }

    let capture = items[at].clone();
    let percent = progress_percent(at, total);
    let ids: Vec<capture::CaptureId> = items.iter().map(|capture| capture.id.clone()).collect();
    let undo_services = services.clone();

    let on_done = move |decided: Decided| {
        if let Some((title, undo)) = toast_for(&decided) {
            let undo = undo.map(|writes: &[Write]| {
                let (writes, services) = (writes.to_vec(), undo_services.clone());
                let back_to = match &decided {
                    Decided::Later { id, .. } | Decided::Done { id, .. } | Decided::Deleted { id, .. } => {
                        ids.iter().position(|have| have == id)
                    }
                    _ => None,
                };
                // The toast can outlive the deck, so its action is nobody's.
                Callback::leak(move |()| match (run::undo(&services, &writes), back_to) {
                    (Ok(()), Some(back_to)) => {
                        let mut cursor = cursor;
                        if let Ok(mut at) = cursor.try_write() {
                            *at = back_to;
                        }
                    }
                    (Ok(()), None) => {}
                    (Err(why), _) => {
                        let mut toasts = toasts;
                        toasts.show("Could not take that back", Some(&why), None);
                    }
                })
            });
            toasts.show(&title, None, undo);
        }
        cursor += 1;
    };

    rsx! {
        div { class: "flex h-full flex-col text-foreground",
            header { class: "flex items-center gap-3 px-4 pt-[max(0.75rem,env(safe-area-inset-top))] pb-3 sm:px-8",
                button {
                    r#type: "button",
                    class: "flex h-10 w-10 shrink-0 items-center justify-center rounded-lg text-muted-foreground transition-colors hover:bg-accent hover:text-foreground",
                    title: "Leave (Esc)",
                    aria_label: "Leave processing",
                    onclick: move |_| on_exit.call(()),
                    X { size: 18 }
                }
                div { class: "flex min-w-0 flex-1 flex-col gap-1",
                    div { class: "h-1 overflow-hidden rounded-full bg-muted",
                        div { class: "h-full rounded-full bg-primary transition-all duration-300", style: "width: {percent}%" }
                    }
                    span { class: "font-mono text-[11px] tabular-nums text-muted-foreground", "{at + 1} of {total}" }
                }
            }
            div { class: "flex min-h-0 flex-1 justify-center overflow-y-auto px-4 pb-[calc(1.5rem+env(safe-area-inset-bottom))] sm:px-8",
                div { class: "flex w-full max-w-xl flex-col py-2",
                    ProcessCard { key: "{capture.id}", services: services.clone(), capture, skippable: true, on_done }
                }
            }
        }
    }
}

/// The capture surface's half of "one capture": a card on words not yet in
/// the inbox. The first decision writes the capture once (already
/// processed, or put off); closing it undecided files it, open, so nothing
/// typed is ever lost. Full screen on a phone, a centred card on a desk.
#[component]
pub fn ProcessNow(services: InboxServices, words: String, on_close: EventHandler<()>) -> Element {
    let environment = use_environment();
    let mut toasts = use_toasts();
    let capture = use_hook(|| {
        Capture::new(
            &environment.new_id(),
            &words,
            capture::Source::Ui,
            environment.now(),
            services.me.clone(),
        )
    });
    let decided = use_signal(|| false);
    let card = Card {
        capture: capture.clone(),
        stored: false,
    };
    let leave = {
        let services = services.clone();
        move |_| {
            // "Do it now" has stored it already, and there is nothing to file.
            let is_new = services.captures.get(card.capture.id.clone()).is_none();
            if !*decided.peek() && is_new && run::close_undecided(&services, &card).is_ok() {
                toasts.show("In your inbox", None, None);
            }
            on_close.call(());
        }
    };
    let on_done = {
        let mut decided = decided;
        let services = services.clone();
        move |outcome: Decided| {
            decided.set(true);
            if let Some((title, undo)) = toast_for(&outcome) {
                let undo = undo.map(|writes: &[Write]| {
                    let (writes, services) = (writes.to_vec(), services.clone());
                    // This card is gone by the time it is tapped.
                    Callback::leak(move |()| {
                        if let Err(why) = run::undo(&services, &writes) {
                            let mut toasts = toasts;
                            toasts.show("Could not take that back", Some(&why), None);
                        }
                    })
                });
                toasts.show(&title, None, undo);
            }
            on_close.call(());
        }
    };
    rsx! {
        div { class: "fixed inset-0 z-50 flex items-stretch justify-center bg-background md:items-center md:bg-black/55",
            div { class: "flex max-h-full w-full flex-col gap-3 overflow-y-auto bg-background p-4 md:max-w-xl md:rounded-2xl md:p-6",
                div { class: "flex items-center justify-between",
                    h2 { class: "text-base font-semibold text-foreground", "Process" }
                    button {
                        r#type: "button",
                        class: "flex h-10 w-10 items-center justify-center rounded-lg text-muted-foreground hover:bg-accent hover:text-foreground",
                        aria_label: "Close",
                        onclick: leave,
                        X { size: 18 }
                    }
                }
                ProcessCard { services: services.clone(), capture, stored: false, on_done }
            }
        }
    }
}

/// The captures due for processing today: the tab badge, the count on Today
/// and the length of the deck are this one number (`today.badge`).
pub fn to_process_count(list: &CaptureList, today: time::Date) -> usize {
    list.due_queue(today).len()
}

#[cfg(test)]
mod tests;
