//! The inbox: every capture, once, until it is empty.
//!
//! Capture is free (the button, quick-add, the CLI, an assistant) and lands
//! here; this screen is where each capture becomes what it is. It is a list,
//! and over it a **deck**: the due captures (open ones whose snooze has
//! come, and suggestions), in an order that is frozen once they have loaded,
//! one [`ProcessCard`] at a time. The card decides; this screen keeps the
//! place, says what each decision did, and offers Undo where undoing is
//! honest.
//!
//! Ported from old Task's `pages/inbox.rs` and `process.rs` (PARITY
//! `ui.inbox.*`, `ui.process.*`). Left behind with the things that made them:
//! the note outcomes (a note is a Drive page, not Task's), the dead Clarify
//! mode, mail/watch/reading kinds. New: an event outcome, and Waiting on
//! someone reachable from the card.
//!
//! **Handed in:** [`InboxServices`] (the five stores and who I am), and
//! `kit::KitProvider` above it (clock, device, toasts). **The queue lives
//! outside reactive state**, in a hook; the signals are the things drawn
//! (the rows, the deck's places, where the deck is), each set only when it
//! changed.

pub mod card;
pub mod deck;
pub mod gesture;
pub mod run;
pub mod shape;

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use capture::{Capture, CaptureId, CaptureList, Captures as _};
use dioxus::prelude::*;
use kit::{
    components::{Button, ButtonVariant, Heading, HeadingLevel, Text, TextVariant},
    environment::{Environment, use_environment, use_minute},
    loaded::{Loaded, use_loaded},
    section_header::{SectionHeader, SectionMenuItem},
    signals::{set_if_changed, use_feed},
    states::LoadingState,
    toast::{Toasts, Undo, use_toasts},
};
use lucide_dioxus::{Bot, Check, Lightbulb, Play, Sparkles, SquarePen, X};
use process::{Card, Write};

pub use card::ProcessCard;
use card::{held, take_focus};
use deck::{CaptureKind, Decided, Place, Queue, Reading, Round, Row, progress_percent, row, tag_tint, toast_for};
use gesture::leaves;
pub use run::InboxServices;
use shape::{context_suggestions, contexts_in_use};

/// What the inbox draws, computed from the stores.
#[derive(Debug, PartialEq)]
struct Shown {
    /// The deck's places, in their frozen order.
    places: Vec<Place>,
    /// The list's rows: the captures still waiting.
    rows: Vec<Row>,
}

/// Take `list` into the queue, and say what to draw of it now.
fn shown(queue: &mut Queue, list: &CaptureList, services: &InboxServices, environment: &Environment) -> Shown {
    use todo::Todos as _;
    queue.absorb(list, environment.today());
    let zone = environment.zone();
    let contexts = context_suggestions(&contexts_in_use(&services.todos.list()));
    let reading = Reading {
        me: &services.me,
        now: environment.now(),
        zone: &zone,
        zones: environment,
        contexts: &contexts,
    };
    Shown {
        rows: queue
            .waiting()
            .into_iter()
            .map(|(at, capture)| row(at, capture, &reading))
            .collect(),
        places: queue.places().to_vec(),
    }
}

/// Carry out an Undo from its toast, whatever screen is up by then. A store
/// that refuses is said too: a press that did nothing would look like one
/// that worked. Whether it was undone.
fn take_back(services: &InboxServices, mut toasts: Toasts, writes: &[Write]) -> bool {
    match run::undo(services, writes) {
        Ok(()) => true,
        Err(words) => {
            toasts.show("That could not be undone", Some(&words), None);
            false
        }
    }
}

/// The inbox screen. `on_capture` opens the capture surface; `on_open_todos`
/// goes to the to-do list (the two things a person does with an empty
/// inbox).
#[component]
pub fn InboxView(services: InboxServices, on_capture: EventHandler<()>, on_open_todos: EventHandler<()>) -> Element {
    let environment = use_environment();
    let mut toasts = use_toasts();
    let loaded = use_loaded();
    let queue = use_hook(|| Rc::new(RefCell::new(Queue::default())));
    let first = use_hook(|| Rc::new(shown(&mut queue.borrow_mut(), &services.captures.list(), &services, &environment)));
    let mut places = use_signal(|| first.places.clone());
    let mut rows = use_signal(|| first.rows.clone());
    let mut deck = use_signal(|| None::<Round>);
    // The capture an Undo is putting back, for the deck to step back to when
    // the store says it is there. No signal: the toast outlives this screen.
    let put_back = use_hook(|| Rc::new(Cell::new(None::<CaptureId>)));
    if loaded == Loaded::Ready {
        queue.borrow_mut().settle();
    }

    let refresh = {
        let (services, environment, queue, put_back) = (services.clone(), environment.clone(), queue.clone(), put_back.clone());
        use_callback(move |list: CaptureList| {
            let next = shown(&mut queue.borrow_mut(), &list, &services, &environment);
            set_if_changed(&mut places, next.places);
            set_if_changed(&mut rows, next.rows);
            let Some(id) = put_back.take() else { return };
            let at = rows.peek().iter().find(|row| row.id == id).map(|row| row.at);
            let round = deck.peek().clone();
            match (at, round) {
                (Some(at), Some(round)) => deck.set(Some(round.back_to(at))),
                (Some(_), None) => {}
                // Not there yet.
                (None, _) => put_back.set(Some(id)),
            }
        })
    };
    let feed = services.captures.clone();
    use_feed(move || feed.changes(), move |list: CaptureList| refresh.call(list));
    // Ages grow, and what was put off until today is due after midnight.
    let minute = use_minute();
    let captures = services.captures.clone();
    use_effect(move || {
        let _ = minute();
        refresh.call(captures.list());
    });

    let open_at = {
        let queue = queue.clone();
        use_callback(move |at: usize| {
            // The cards never move under the person's hands.
            queue.borrow_mut().settle();
            deck.set(Some(Round::open(&places.peek(), at)));
        })
    };
    let on_done = {
        let (services, put_back) = (services.clone(), put_back.clone());
        use_callback(move |decided: Decided| {
            if let Some((title, undo)) = toast_for(&decided) {
                let undo = undo.map(|writes| {
                    let (services, put_back, writes) = (services.clone(), put_back.clone(), writes.to_vec());
                    let id = decided.id().cloned();
                    Undo::new(move || {
                        put_back.set(id.clone());
                        if !take_back(&services, toasts, &writes) {
                            put_back.set(None);
                        }
                    })
                });
                toasts.show(&title, None, undo);
            }
            // The store has it already; its news comes a moment later, and
            // the next card is chosen now.
            refresh.call(services.captures.list());
            if decided.moves_on() {
                let round = deck.peek().clone();
                if let Some(round) = round {
                    deck.set(Some(round.next(&places.peek())));
                }
            }
        })
    };

    let round = deck();
    let covered = round.is_some();
    let left = rows.read().len();
    let had_some = !places.read().is_empty();
    let header_label = if left > 0 { "Process the inbox" } else { "Capture" };
    let header_icon = if left > 0 {
        rsx! { Play { size: 17 } }
    } else {
        rsx! { SquarePen { size: 19 } }
    };
    rsx! {
        // The list stays under the deck, so leaving it comes back to the
        // same rows at the same height.
        div {
            class: "mx-auto flex w-full max-w-3xl flex-col px-4 pt-5 pb-6 sm:px-8",
            "inert": if covered { "true" },
            div { class: "-mx-4 -mt-5 pb-1 sm:-mx-5 md:-mt-1",
                SectionHeader {
                    title: "Inbox".to_string(),
                    action: header_icon,
                    action_label: header_label.to_string(),
                    action_text: (left > 0).then(|| format!("Process {left}")),
                    on_action: move |()| {
                        if left > 0 {
                            open_at.call(0);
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
            if left > 0 {
                ul { class: "flex flex-col",
                    for row in rows.read().iter().cloned() {
                        InboxRow { key: "{row.id}", row, on_open: move |at| open_at.call(at) }
                    }
                }
            } else if loaded == Loaded::Loading {
                LoadingState {}
            } else {
                Clear { had_some, on_capture, on_open_todos }
            }
        }
        // The deck, over the list, from the row you tapped (or the top).
        if let Some(round) = round {
            div {
                class: "fixed inset-0 z-40 bg-background outline-none",
                role: "dialog",
                aria_modal: "true",
                aria_label: "Process the inbox",
                tabindex: "-1",
                onkeydown: move |event: KeyboardEvent| {
                    if leaves(&event.key().to_string(), held(&event)) {
                        event.prevent_default();
                        deck.set(None);
                    }
                },
                ProcessDeck {
                    services: services.clone(),
                    places: places(),
                    round,
                    on_done,
                    on_again: move |()| open_at.call(0),
                    on_exit: move |()| deck.set(None),
                }
            }
        }
    }
}

/// The empty inbox: nothing came yet, or everything that did was dealt with.
#[component]
fn Clear(had_some: bool, on_capture: EventHandler<()>, on_open_todos: EventHandler<()>) -> Element {
    let (title, words) = if had_some {
        ("Inbox zero", "Everything you captured has a place.")
    } else {
        ("Inbox clear", "Nothing waiting to be processed.")
    };
    rsx! {
        div { class: "mx-auto flex max-w-md flex-col items-center gap-4 px-2 py-20 text-center md:py-28",
            Heading { level: HeadingLevel::H2, class: "text-xl", "{title}" }
            Text { variant: TextVariant::Muted, class: "text-[15px]", "{words}" }
            div { class: "flex flex-wrap justify-center gap-2",
                Button {
                    variant: ButtonVariant::Primary,
                    class: "min-h-11 md:min-h-0",
                    on_click: move |_| on_capture.call(()),
                    "Capture"
                }
                Button {
                    variant: ButtonVariant::Outline,
                    class: "min-h-11 md:min-h-0",
                    on_click: move |_| on_open_todos.call(()),
                    "Go to to-dos"
                }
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
                        span { class: "line-clamp-2 min-w-0 flex-1 break-words text-[16px] leading-[22px] text-foreground", "{row.title}" }
                        span { class: "shrink-0 text-[13px] tabular-nums text-muted-foreground", "{row.age}" }
                    }
                    if !row.rest.is_empty() {
                        span { class: "line-clamp-1 break-words text-[14px] leading-5 text-muted-foreground", "{row.rest}" }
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

/// The deck: the card that is up, how far along it is, and what is said once
/// through. `on_done` is told each decision and moves the deck on.
#[component]
fn ProcessDeck(
    services: InboxServices,
    places: Vec<Place>,
    round: Round,
    on_done: EventHandler<Decided>,
    on_again: EventHandler<()>,
    on_exit: EventHandler<()>,
) -> Element {
    let up = round.card().and_then(|at| places.get(at)).map(|place| place.capture.clone());
    let Some(capture) = up else {
        let left = places.iter().filter(|place| place.waiting).count();
        return rsx! { Through { left, on_again, on_exit } };
    };
    let (number, total) = round.progress(&places);
    let percent = progress_percent(number.saturating_sub(1), total);

    rsx! {
        // As tall as what is seen of the page, so the end of a form can be
        // reached with the phone's keyboard up (`--vv-*`, as in the capture
        // surface).
        div { class: "absolute inset-x-0 top-[var(--vv-top,0px)] flex h-[var(--vv-h,100dvh)] flex-col text-foreground",
            header { class: "flex items-center gap-3 px-4 pt-[max(0.75rem,env(safe-area-inset-top))] pb-3 sm:px-8",
                button {
                    r#type: "button",
                    class: "-ml-2 flex size-11 shrink-0 items-center justify-center rounded-lg text-muted-foreground transition-colors hover:bg-accent hover:text-foreground",
                    title: "Leave (Esc)",
                    aria_label: "Leave processing",
                    onclick: move |_| on_exit.call(()),
                    X { size: 18 }
                }
                div { class: "flex min-w-0 flex-1 flex-col gap-1",
                    div { class: "h-1 overflow-hidden rounded-full bg-muted",
                        div { class: "h-full rounded-full bg-primary transition-all duration-300", style: "width: {percent}%" }
                    }
                    span { class: "font-mono text-[11px] tabular-nums text-muted-foreground", "{number} of {total}" }
                }
            }
            // One card, in a `for`: only there does a key make a new card
            // (and a new scroller, at the top) of the next capture.
            for capture in [capture] {
                div {
                    key: "{capture.id}",
                    class: "flex min-h-0 flex-1 justify-center overflow-y-auto overscroll-contain px-4 pb-[calc(1.5rem+env(safe-area-inset-bottom))] sm:px-8",
                    div { class: "flex w-full max-w-xl flex-col py-2",
                        ProcessCard {
                            services: services.clone(),
                            capture,
                            skippable: true,
                            on_done,
                        }
                    }
                }
            }
        }
    }
}

/// The end of the deck: everything has a place, or `left` captures were
/// skipped and can be gone through again.
#[component]
fn Through(left: usize, on_again: EventHandler<()>, on_exit: EventHandler<()>) -> Element {
    rsx! {
        div {
            class: "flex h-full flex-col items-center justify-center gap-4 px-6 text-center outline-none",
            // The keyboard was the last card's: Esc still leaves.
            tabindex: "-1",
            onmounted: move |mounted: Event<MountedData>| take_focus(&mounted),
            div { class: "flex size-14 items-center justify-center rounded-2xl bg-primary/15 text-primary", Check { size: 28 } }
            if left > 0 {
                Heading { level: HeadingLevel::H2, class: "text-xl", "{left} still waiting" }
                div { class: "flex flex-wrap justify-center gap-2",
                    Button {
                        variant: ButtonVariant::Primary,
                        class: "min-h-11 md:min-h-0",
                        on_click: move |_| on_again.call(()),
                        "Go through them"
                    }
                    Button {
                        variant: ButtonVariant::Outline,
                        class: "min-h-11 md:min-h-0",
                        on_click: move |_| on_exit.call(()),
                        "Done"
                    }
                }
            } else {
                Heading { level: HeadingLevel::H2, class: "text-xl", "Inbox processed" }
                Text { variant: TextVariant::Muted, class: "text-[15px]", "Everything you captured has a place." }
                Button {
                    variant: ButtonVariant::Primary,
                    class: "min-h-11 md:min-h-0",
                    on_click: move |_| on_exit.call(()),
                    "Done"
                }
            }
        }
    }
}

/// The capture surface's half of "one capture": a card on words not yet in
/// the inbox. The first decision writes the capture once (already
/// processed, or put off); closing it undecided files it, open, and so does
/// Undo after a decision, so nothing typed is ever lost. Full screen on a
/// phone, a centred card on a desk.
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
    let leave = {
        let services = services.clone();
        let card = Card {
            capture: capture.clone(),
            stored: false,
        };
        use_callback(move |()| {
            // "Do it now" has written it already, and its clock runs on.
            if services.captures.get(card.capture.id.clone()).is_none() {
                match run::close_undecided(&services, &card) {
                    Ok(()) => toasts.show("In your inbox", None, None),
                    Err(words) => {
                        // The card stays: these words are nowhere else.
                        toasts.show("Not in your inbox yet", Some(&words), None);
                        return;
                    }
                }
            }
            on_close.call(());
        })
    };
    let on_done = {
        let (services, capture) = (services.clone(), capture.clone());
        move |decided: Decided| {
            if let Some((title, undo)) = toast_for(&decided) {
                let undo = undo.map(|_| {
                    let (services, writes) = (services.clone(), run::file_open(&capture));
                    Undo::new(move || {
                        take_back(&services, toasts, &writes);
                    })
                });
                toasts.show(&title, None, undo);
            }
            on_close.call(());
        }
    };
    rsx! {
        div {
            class: "fixed inset-0 z-50 bg-background outline-none md:bg-black/55",
            tabindex: "-1",
            onclick: move |_| leave.call(()),
            onkeydown: move |event: KeyboardEvent| {
                if leaves(&event.key().to_string(), held(&event)) {
                    event.prevent_default();
                    leave.call(());
                }
            },
            div { class: "absolute inset-x-0 top-[var(--vv-top,0px)] flex h-[var(--vv-h,100dvh)] justify-center md:items-start md:p-6 md:pt-[10vh]",
                div {
                    class: "flex h-full w-full flex-col overflow-hidden bg-background md:h-auto md:max-h-full md:max-w-xl md:rounded-2xl md:border md:border-border md:shadow-2xl",
                    role: "dialog",
                    aria_modal: "true",
                    aria_label: "Process",
                    "data-testid": "process-now",
                    onclick: move |event: MouseEvent| event.stop_propagation(),
                    header { class: "flex items-center gap-1 px-2 pt-[max(0.5rem,env(safe-area-inset-top))] pb-1",
                        button {
                            r#type: "button",
                            class: "flex size-11 shrink-0 items-center justify-center rounded-lg text-muted-foreground hover:bg-accent hover:text-foreground",
                            title: "Keep in inbox (Esc)",
                            aria_label: "Keep in inbox",
                            onclick: move |_| leave.call(()),
                            X { size: 18 }
                        }
                        h2 { class: "text-base font-semibold text-foreground", "Process" }
                    }
                    div { class: "min-h-0 flex-1 overflow-y-auto overscroll-contain px-4 pt-1 pb-[calc(1.5rem+env(safe-area-inset-bottom))] md:pb-6",
                        ProcessCard { services: services.clone(), capture, stored: false, on_done }
                    }
                }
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
