//! The card: one capture, every outcome. Its words at the top; below, the
//! decision as big tiles (do it now, make it a to-do, put it off, make it an
//! event), then the quiet ones (waiting on someone, a project, already done,
//! delete, skip). The card only decides what to ask; what each answer does
//! is `process`'s plan, carried out by `run::decide`.

use std::rc::Rc;

use capture::{Capture, Response};
use dioxus::prelude::*;
use kit::{
    environment::{use_environment, use_second_tick},
    format::fmt_hms,
    signals::set_if_changed,
};
use lucide_dioxus::{ArrowRight, Calendar, Check, Clock, FolderKanban, Hourglass, Play, Trash, UserRound};
use process::{Card, Follow, Outcome};
use project::ProjectId;
use time::Instant;
use todo::TodoId;

use crate::{
    deck::{Decided, fmt_interval},
    gesture::{Pick, Quick, Step, Waiting, finishes, first_control_has_focus, pick_for_key},
    run::{InboxServices, decide, follow},
    shape::{
        ESTIMATES, EVENT_LENGTHS, EventForm, Shape, context_suggestions, contexts_in_use, created_on, draft_todo, due_choices, lengths,
        project_choices, reading, repeats, title_rows,
    },
};

const CHIP_ON: &str = "tap rounded-full border border-primary/60 bg-primary/15 px-3 py-1.5 text-sm text-foreground";
const CHIP_OFF: &str = "tap rounded-full border border-border/70 px-3 py-1.5 text-sm text-muted-foreground hover:text-foreground";
/// 16px on a phone, or Safari zooms the page in when the field is tapped.
const FIELD: &str = "w-full rounded-lg border border-border bg-background px-3 py-2.5 text-base text-foreground outline-none focus-visible:border-primary md:py-2 md:text-sm";
/// A date or a time among the chips; the same with a value of its own.
const PICK: &str =
    "min-h-11 min-w-32 rounded-full border border-border/70 bg-transparent px-3 py-1 text-base text-foreground md:min-h-0 md:text-sm";
const PICK_ON: &str =
    "min-h-11 min-w-32 rounded-full border border-primary/60 bg-primary/15 px-3 py-1 text-base text-foreground md:min-h-0 md:text-sm";
const QUIET: &str =
    "flex h-11 items-center gap-1.5 rounded-full px-3 text-[14px] text-muted-foreground active:bg-accent hover:bg-accent/50 md:h-10";
/// The button that finishes a form.
const FINISH: &str = "flex min-h-12 items-center justify-center gap-2 rounded-xl bg-primary px-4 text-sm font-semibold text-primary-foreground active:bg-primary/85 disabled:opacity-50";

/// Give the keyboard to an element as it appears. (`autofocus` only works
/// while a page loads, not for what is put on it later.)
pub(crate) fn take_focus(mounted: &Event<MountedData>) {
    let element = mounted.data();
    spawn(async move {
        let _ = element.set_focus(true).await;
    });
}

/// Whether the key is no plain press: a shortcut, or repeating (see
/// `gesture`).
pub(crate) fn held(event: &KeyboardEvent) -> bool {
    let modifiers = event.modifiers();
    modifiers.ctrl() || modifiers.meta() || modifiers.alt() || event.is_auto_repeating()
}

/// Whether the key finishes the form it was pressed in.
fn finishes_form(event: &KeyboardEvent) -> bool {
    let modifiers = event.modifiers();
    finishes(&event.key().to_string(), modifiers.ctrl() || modifiers.meta())
}

/// The to-do the card made "do it now", while its clock runs on the card.
#[derive(Clone, PartialEq)]
struct Running {
    todo: TodoId,
    title: String,
    since: Instant,
}

/// One capture, processed. `on_done` is told what happened; a suggestion
/// kept is told too, and stays on the card to be decided.
///
/// The card belongs to one capture: put it under a `key` with the capture's
/// id **inside a `for`**, the one place a key makes a new card. (A key on a
/// component on its own does nothing, and the next capture would open on the
/// last one's half-filled form.)
#[component]
pub fn ProcessCard(
    services: InboxServices,
    capture: Capture,
    on_done: EventHandler<Decided>,
    /// Offer "Skip" (the deck does; a single fresh capture doesn't).
    #[props(default)]
    skippable: bool,
    /// Whether the capture is in the inbox yet. A fresh one from quick-add
    /// isn't: deleting it writes nothing.
    #[props(default = true)]
    stored: bool,
) -> Element {
    let environment = use_environment();
    let mut step = use_signal(|| Step::Decide);
    // Whether a key, not a tap, asked the question that is up.
    let mut by_key = use_signal(|| false);
    let mut running = use_signal(|| None::<Running>);
    let mut error = use_signal(|| None::<String>);

    // The card has the keyboard whenever no field or button of it does, so
    // every card can be decided without a click.
    let mut element = use_signal(|| None::<Rc<MountedData>>);
    let focus_card = use_callback(move |()| {
        let card = element.peek().clone();
        if let Some(card) = card {
            spawn(async move {
                let _ = card.set_focus(true).await;
            });
        }
    });
    use_effect(move || {
        if !first_control_has_focus(step(), *by_key.peek()) {
            focus_card.call(());
        }
    });
    let ask = use_callback(move |(next, key): (Step, bool)| {
        by_key.set(key);
        step.set(next);
    });

    let card = Card {
        capture: capture.clone(),
        stored,
    };

    // Every outcome, in one place: plan it, write it, say what it was.
    let outcome_callback = {
        let (services, card, environment) = (services.clone(), card.clone(), environment.clone());
        use_callback(move |outcome: Outcome| {
            let today = environment.today();
            match decide(&services, &card, &outcome, today) {
                Ok(decided) => {
                    error.set(None);
                    if let Outcome::DoNow { todo, at, .. } = &outcome {
                        // The card stays on it, clock running, until it is done or paused.
                        running.set(Some(Running {
                            todo: todo.id.clone(),
                            title: todo.title.clone(),
                            since: *at,
                        }));
                        step.set(Step::Doing);
                    } else {
                        on_done.call(decided);
                    }
                }
                Err(words) => error.set(Some(words)),
            }
        })
    };

    let quick = {
        let (card, environment, services) = (card.clone(), environment.clone(), services.clone());
        use_callback(move |quick: Quick| {
            let outcome = match quick {
                Quick::Done => Outcome::Done,
                Quick::Delete => Outcome::Delete,
                Quick::Project => {
                    let (title, _) = crate::deck::split_title_body(&card.capture.words);
                    Outcome::Project {
                        id: ProjectId(environment.new_id()),
                        name: title,
                        created: environment.now().0,
                    }
                }
                Quick::DoNow => {
                    let known = known_projects(&services);
                    let said = reading(&card.capture, &environment, &known);
                    let todo = draft_todo(&said, &environment.new_id(), &environment, &services.me, &known);
                    Outcome::DoNow {
                        todo,
                        entry: timer::EntryId(environment.new_id()),
                        at: environment.now(),
                    }
                }
            };
            outcome_callback.call(outcome);
        })
    };

    // "Do it now", finished or paused: the clock stops, the to-do records
    // how it ended, and the card moves on.
    let finish = {
        let (services, environment) = (services.clone(), environment.clone());
        use_callback(move |complete: bool| {
            let Some(now_running) = running.peek().clone() else { return };
            let (at, on) = (environment.now(), environment.today());
            let how = if complete {
                Follow::Done {
                    todo: now_running.todo.clone(),
                    at,
                    on,
                }
            } else {
                Follow::Pause {
                    todo: now_running.todo.clone(),
                    at,
                }
            };
            match follow(&services, &how) {
                Ok(()) => on_done.call(Decided::Filed(format!(
                    "{}: {}",
                    if complete { "Done" } else { "Paused" },
                    now_running.title
                ))),
                Err(words) => error.set(Some(words)),
            }
        })
    };

    let suggested = capture.status == capture::Status::Suggested;
    let (zone, kind_word) = (environment.zone(), format!("{:?}", capture.kind).to_lowercase());
    let date = created_on(&capture, &zone, &environment);
    let source = capture.source.as_str().to_string();
    let words = capture.words.clone();

    let on_key = move |event: KeyboardEvent| {
        let Some(picked) = pick_for_key(*step.peek(), &event.key().to_string(), held(&event), skippable) else {
            return;
        };
        event.prevent_default();
        event.stop_propagation();
        match picked {
            Pick::Go(next) => ask.call((next, true)),
            Pick::Decide(which) => quick.call(which),
            Pick::Skip => on_done.call(Decided::Skipped),
        }
    };
    // A button with the focus is pressed by Space: not a Skip.
    let press = |event: KeyboardEvent| {
        if event.key().to_string() == " " {
            event.stop_propagation();
        }
    };

    let keep = {
        let (card, environment, services) = (card.clone(), environment.clone(), services.clone());
        move |_: MouseEvent| match decide(&services, &card, &Outcome::Keep, environment.today()) {
            Ok(decided) => {
                error.set(None);
                // The button that was pressed is gone.
                focus_card.call(());
                on_done.call(decided);
            }
            Err(words) => error.set(Some(words)),
        }
    };
    let asking = step();
    let focus = first_control_has_focus(asking, *by_key.peek());

    rsx! {
        div {
            class: "flex min-h-0 w-full flex-col gap-4 outline-none",
            tabindex: "0",
            onmounted: move |mounted: Event<MountedData>| {
                element.set(Some(mounted.data()));
                focus_card.call(());
            },
            onkeydown: on_key,
            // The capture.
            article {
                class: "flex flex-col gap-3 rounded-2xl border border-border bg-card p-5 shadow-sm sm:p-6",
                onkeydown: press,
                div { class: "flex flex-wrap items-center gap-x-2 gap-y-1 text-[11px] font-semibold uppercase tracking-[0.16em] text-muted-foreground",
                    if suggested {
                        span { class: "rounded-full bg-primary/15 px-2 py-0.5 normal-case tracking-normal text-primary", "Suggested" }
                    }
                    span { "{kind_word}" }
                    span { class: "text-border", "·" }
                    span { "{date}" }
                    if source != "ui" && source != "cli" {
                        span { class: "text-border", "·" }
                        span { "via {source}" }
                    }
                }
                p { class: "whitespace-pre-wrap break-words text-lg font-medium leading-relaxed text-foreground sm:text-xl", "{words}" }
                if suggested && asking == Step::Decide {
                    div { class: "flex flex-wrap items-center gap-2 border-t border-border/60 pt-3 text-sm",
                        span { class: "text-muted-foreground", "Something suggested this. Keep it?" }
                        button {
                            r#type: "button",
                            class: "ml-auto min-h-11 rounded-lg px-3 py-1.5 text-muted-foreground hover:bg-accent active:bg-accent md:min-h-0",
                            onclick: move |_| quick.call(Quick::Delete),
                            "Dismiss"
                        }
                        button {
                            r#type: "button",
                            class: "min-h-11 rounded-lg bg-primary/15 px-3 py-1.5 font-medium text-primary hover:bg-primary/25 md:min-h-0",
                            onclick: keep,
                            "Keep in inbox"
                        }
                    }
                }
            }
            if let Some(words) = error() {
                p { role: "alert", class: "rounded-lg border border-destructive/40 bg-destructive/10 px-3 py-2 text-sm text-destructive", "{words}" }
            }
            // The decision.
            div { class: "flex flex-col gap-4", onkeydown: press,
                match asking {
                    Step::Decide => rsx! {
                        div { class: "grid grid-cols-2 gap-2",
                            Choice {
                                icon: rsx! { Play { size: 18 } },
                                label: "Do it now",
                                hint: "Two minutes, the clock starts",
                                primary: true,
                                on_pick: move |()| quick.call(Quick::DoNow),
                            }
                            Choice {
                                icon: rsx! { FolderKanban { size: 18 } },
                                label: "Make a to-do",
                                hint: "Its next step, with a date",
                                on_pick: move |()| ask.call((Step::Shape(Waiting::No), false)),
                            }
                            Choice {
                                icon: rsx! { Calendar { size: 18 } },
                                label: "Make an event",
                                hint: "Somewhere I need to be",
                                on_pick: move |()| ask.call((Step::Event, false)),
                            }
                            Choice {
                                icon: rsx! { Clock { size: 18 } },
                                label: "Snooze",
                                hint: "Read it again later",
                                on_pick: move |()| ask.call((Step::Later, false)),
                            }
                        }
                        div { class: "flex flex-wrap items-center gap-1",
                            button {
                                r#type: "button",
                                class: QUIET,
                                onclick: move |_| ask.call((Step::Shape(Waiting::Yes), false)),
                                UserRound { size: 15 }
                                "Waiting on someone"
                            }
                            button {
                                r#type: "button",
                                class: QUIET,
                                onclick: move |_| quick.call(Quick::Project),
                                FolderKanban { size: 15 }
                                "It's a project"
                            }
                            button {
                                r#type: "button",
                                class: QUIET,
                                onclick: move |_| quick.call(Quick::Done),
                                Check { size: 15 }
                                "Already done"
                            }
                            button {
                                r#type: "button",
                                class: "flex h-11 items-center gap-1.5 rounded-full px-3 text-[14px] text-rose-400 active:bg-rose-500/10 hover:bg-rose-500/10 md:h-10",
                                onclick: move |_| quick.call(Quick::Delete),
                                Trash { size: 15 }
                                "Delete"
                            }
                            if skippable {
                                button {
                                    r#type: "button",
                                    class: "ml-auto {QUIET}",
                                    onclick: move |_| on_done.call(Decided::Skipped),
                                    "Skip"
                                    ArrowRight { size: 15 }
                                }
                            }
                        }
                    },
                    Step::Doing => {
                        let now_running = running.read().clone();
                        rsx! {
                            div { class: "flex flex-col gap-3 rounded-2xl border border-primary/30 bg-primary/10 p-4",
                                div { class: "flex items-center gap-3",
                                    span { class: "relative flex size-3 shrink-0",
                                        span { class: "absolute inline-flex size-full animate-ping rounded-full bg-primary/60" }
                                        span { class: "relative inline-flex size-3 rounded-full bg-primary" }
                                    }
                                    span { class: "min-w-0 flex-1 truncate text-[16px] font-medium text-foreground",
                                        "Doing: {now_running.as_ref().map(|r| r.title.as_str()).unwrap_or_default()}"
                                    }
                                    if let Some(since) = now_running.as_ref().map(|r| r.since) {
                                        ElapsedClock { since }
                                    }
                                }
                                div { class: "grid grid-cols-2 gap-2",
                                    button {
                                        r#type: "button",
                                        class: "flex h-12 items-center justify-center gap-2 rounded-xl bg-primary text-[15px] font-semibold text-primary-foreground active:opacity-90",
                                        onmounted: move |mounted: Event<MountedData>| take_focus(&mounted),
                                        onclick: move |_| finish.call(true),
                                        Check { size: 18 }
                                        "Done"
                                    }
                                    button {
                                        r#type: "button",
                                        class: "flex h-12 items-center justify-center gap-2 rounded-xl bg-foreground/[0.08] text-[15px] font-medium text-foreground active:bg-foreground/[0.12]",
                                        onclick: move |_| finish.call(false),
                                        Hourglass { size: 18 }
                                        "Pause"
                                    }
                                }
                            }
                        }
                    }
                    Step::Later => rsx! {
                        LaterChoices {
                            capture: capture.clone(),
                            on_back: move |()| ask.call((Step::Decide, false)),
                            on_pick: move |response| outcome_callback.call(Outcome::Later { response }),
                        }
                    },
                    Step::Shape(waiting) => rsx! {
                        TaskShape {
                            services: services.clone(),
                            capture: capture.clone(),
                            waiting: waiting == Waiting::Yes,
                            focus,
                            on_back: move |()| ask.call((Step::Decide, false)),
                            on_save: move |outcome| outcome_callback.call(outcome),
                        }
                    },
                    Step::Event => rsx! {
                        EventShape {
                            capture: capture.clone(),
                            focus,
                            on_back: move |()| ask.call((Step::Decide, false)),
                            on_save: move |outcome| outcome_callback.call(outcome),
                        }
                    },
                }
            }
        }
    }
}

/// Projects that can take a to-do: id and name.
fn known_projects(services: &InboxServices) -> Vec<(ProjectId, String)> {
    use project::Projects as _;
    project_choices(&services.projects.portfolio())
}

/// Time since `since`, ticking each second: the clock "do it now" started.
#[component]
fn ElapsedClock(since: Instant) -> Element {
    let environment = use_environment();
    let tick = use_second_tick();
    let _ = tick();
    let seconds = since.until(environment.now()).as_seconds().max(0);
    let text = if seconds >= 3600 {
        fmt_hms(seconds)
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    };
    rsx! { span { class: "shrink-0 font-mono text-[15px] tabular-nums text-primary", "{text}" } }
}

#[component]
fn Question(text: &'static str, on_back: EventHandler<()>) -> Element {
    rsx! {
        div { class: "flex items-center gap-2",
            button {
                r#type: "button",
                class: "-ml-2 min-h-11 rounded-md px-2 text-sm text-muted-foreground hover:bg-accent hover:text-foreground md:ml-0 md:min-h-0 md:py-1 md:text-xs",
                onclick: move |_| on_back.call(()),
                "‹ Back"
            }
            h2 { class: "text-base font-semibold text-foreground", "{text}" }
        }
    }
}

/// One outcome, as a tile big enough to hit with a thumb.
#[component]
fn Choice(
    label: &'static str,
    hint: String,
    on_pick: EventHandler<()>,
    #[props(default)] icon: Option<Element>,
    #[props(default)] primary: bool,
    /// Take the keyboard as it appears, so Enter picks it.
    #[props(default)]
    focus: bool,
) -> Element {
    let tone = if primary {
        "border-primary/50 bg-primary/10 hover:bg-primary/20"
    } else {
        "border-border/70 bg-card/60 hover:border-border hover:bg-accent/40"
    };
    rsx! {
        button {
            r#type: "button",
            class: "flex min-h-[4.5rem] flex-col items-start justify-center gap-1 rounded-xl border px-3 py-2.5 text-left transition-colors active:bg-accent/50 {tone}",
            onmounted: move |mounted: Event<MountedData>| {
                if focus {
                    take_focus(&mounted);
                }
            },
            onclick: move |_| on_pick.call(()),
            span { class: "flex items-center gap-2 text-sm font-medium text-foreground",
                if let Some(icon) = icon {
                    span { class: if primary { "text-primary" } else { "text-muted-foreground" }, {icon} }
                }
                "{label}"
            }
            span { class: "text-xs leading-snug text-muted-foreground", "{hint}" }
        }
    }
}

#[component]
fn Field(label: &'static str, children: Element) -> Element {
    rsx! {
        div { class: "flex flex-col gap-1.5",
            span { class: "text-xs font-medium text-muted-foreground", "{label}" }
            {children}
        }
    }
}

/// When should it come back: soon, maybe, someday, each with the interval
/// SM-2 would give it.
#[component]
fn LaterChoices(capture: Capture, on_back: EventHandler<()>, on_pick: EventHandler<Response>) -> Element {
    let environment = use_environment();
    let today = environment.today();
    let after = |response| fmt_interval(capture.reviewed(response, today).interval);
    let (soon, mid, far) = (after(Response::Hard), after(Response::Good), after(Response::Easy));
    rsx! {
        Question { text: "When should it come back?", on_back }
        div { class: "grid grid-cols-3 gap-2",
            Choice { label: "Soon", hint: "{soon}", primary: true, focus: true, on_pick: move |()| on_pick.call(Response::Hard) }
            Choice { label: "Maybe", hint: "{mid}", on_pick: move |()| on_pick.call(Response::Good) }
            Choice { label: "Someday", hint: "{far}", on_pick: move |()| on_pick.call(Response::Easy) }
        }
    }
}

/// The title of what is being made, in a box as tall as it needs. A title is
/// one line of words, however long: Enter does not break it.
#[component]
fn TitleField(title: Signal<String>, focus: bool) -> Element {
    let mut title = title;
    let rows = title_rows(&title.read());
    rsx! {
        textarea {
            aria_label: "Title",
            rows: "{rows}",
            class: "w-full resize-none border-b border-border bg-transparent py-1 text-lg font-medium leading-snug text-foreground outline-none [field-sizing:content] focus-visible:border-primary",
            value: "{title}",
            onmounted: move |mounted: Event<MountedData>| {
                if focus {
                    take_focus(&mounted);
                }
            },
            onkeydown: move |event: KeyboardEvent| {
                if event.key() == Key::Named(NamedKey::Enter) {
                    event.prevent_default();
                }
            },
            // Pasted lines become one.
            oninput: move |event| title.set(event.value().replace('\n', " ")),
        }
    }
}

/// The to-do a capture becomes, pre-filled from what it said and editable
/// before it's made: title, project, contexts, due date, estimate, and, for
/// "waiting on someone", who.
#[component]
fn TaskShape(
    services: InboxServices,
    capture: Capture,
    waiting: bool,
    /// Take the keyboard as it appears.
    focus: bool,
    on_back: EventHandler<()>,
    on_save: EventHandler<Outcome>,
) -> Element {
    use todo::Todos as _;
    let environment = use_environment();
    let today = environment.today();
    let (known, chips) = use_hook(|| {
        let known = known_projects(&services);
        let chips = context_suggestions(&contexts_in_use(&services.todos.list()));
        (known, chips)
    });
    let draft = use_hook(|| {
        let said = reading(&capture, &environment, &known);
        draft_todo(&said, &environment.new_id(), &environment, &services.me, &known)
    });
    let estimates = use_hook(|| lengths(&ESTIMATES, draft.estimate.map(|length| length.as_seconds() / 60)));
    let has_notes = !draft.notes.is_empty();
    let has_time = draft.placed.is_some();
    let title = use_signal(|| draft.title.clone());
    let mut notes = use_signal(|| draft.notes.clone());
    let mut who = use_signal(String::new);
    let mut shape = use_signal(|| Shape::new(draft.clone()));
    let dates = due_choices(today);

    let save = {
        let environment = environment.clone();
        use_callback(move |()| {
            let mut made = shape.peek().clone();
            made.set_title(&title.peek());
            made.todo.notes = notes.peek().clone();
            made.who = who.peek().clone();
            made.place(&environment.zone(), &environment);
            let outcome = if waiting {
                made.can_wait().then(|| made.waiting(today)).flatten()
            } else {
                made.can_save().then(|| made.task())
            };
            if let Some(outcome) = outcome {
                on_save.call(outcome);
            }
        })
    };

    let heading = if waiting { "Waiting on someone" } else { "Make it a to-do" };
    let unfinished = title.read().trim().is_empty() || (waiting && who.read().trim().is_empty());
    let due = shape.read().todo.due;
    // A day no chip names shows on the date itself.
    let other_day = due.is_some_and(|due| !dates.iter().any(|(_, date)| *date == due));
    let chips = {
        let mut all = chips.clone();
        for context in shape.read().todo.contexts.iter() {
            let chip = format!("@{}", context.trim_start_matches('@').to_ascii_lowercase());
            if !all.contains(&chip) {
                all.insert(0, chip);
            }
        }
        all
    };
    rsx! {
        div {
            class: "flex flex-col gap-4",
            onkeydown: move |event: KeyboardEvent| {
                if finishes_form(&event) {
                    event.prevent_default();
                    save.call(());
                }
            },
            Question { text: heading, on_back }
            TitleField { title, focus: focus && !waiting }
            if waiting {
                input {
                    r#type: "text",
                    aria_label: "Who or what are you waiting on?",
                    required: true,
                    class: FIELD,
                    placeholder: "Who or what are you waiting on?",
                    value: "{who}",
                    onmounted: move |mounted: Event<MountedData>| {
                        if focus {
                            take_focus(&mounted);
                        }
                    },
                    oninput: move |event| who.set(event.value()),
                }
            }
            if !known.is_empty() {
                Field { label: "Project",
                    select {
                        aria_label: "Project",
                        class: FIELD,
                        onchange: move |event| {
                            let value = event.value();
                            let project = (!value.is_empty()).then_some(ProjectId(value));
                            let mut next = shape.peek().clone();
                            next.todo.project = project;
                            set_if_changed(&mut shape, next);
                        },
                        option { value: "", selected: shape.read().todo.project.is_none(), "No project" }
                        for (id, name) in known.iter() {
                            option { key: "{id.0}", value: "{id.0}", selected: shape.read().todo.project.as_ref() == Some(id), "{name}" }
                        }
                    }
                }
            }
            Field { label: "Context",
                div { class: "flex flex-wrap gap-2",
                    for chip in chips.into_iter() {
                        {
                            let on = shape.read().has_context(&chip);
                            let toggled = chip.clone();
                            rsx! {
                                button {
                                    key: "{chip}",
                                    r#type: "button",
                                    class: if on { CHIP_ON } else { CHIP_OFF },
                                    aria_pressed: on.to_string(),
                                    onclick: move |_| shape.with_mut(|shape| shape.toggle_context(&toggled)),
                                    "{chip}"
                                }
                            }
                        }
                    }
                }
            }
            Field { label: "Due",
                div { class: "flex flex-wrap items-center gap-2",
                    for (label, date) in dates.into_iter() {
                        {
                            let on = due == Some(date);
                            rsx! {
                                button {
                                    key: "{label}",
                                    r#type: "button",
                                    class: if on { CHIP_ON } else { CHIP_OFF },
                                    aria_pressed: on.to_string(),
                                    onclick: move |_| shape.with_mut(|shape| shape.toggle_due(date)),
                                    "{label}"
                                }
                            }
                        }
                    }
                    input {
                        r#type: "date",
                        aria_label: "Due date",
                        class: if other_day { PICK_ON } else { PICK },
                        value: due.map(|date| date.to_string()).unwrap_or_default(),
                        onchange: move |event| {
                            let due = event.value().parse().ok();
                            shape.with_mut(|shape| shape.todo.due = due);
                        },
                    }
                    // The words named a time, so the to-do has a slot.
                    if has_time && due.is_some() {
                        input {
                            r#type: "time",
                            aria_label: "Time",
                            class: PICK_ON,
                            value: shape.read().at.map(|at| at.to_string()).unwrap_or_default(),
                            onchange: move |event| {
                                let at = event.value().parse().ok();
                                shape.with_mut(|shape| shape.at = at);
                            },
                        }
                    }
                }
            }
            Field { label: "How long",
                div { class: "flex flex-wrap gap-2",
                    for (label, minutes) in estimates.iter().cloned() {
                        {
                            let on = shape.read().todo.estimate == Some(time::Duration::minutes(minutes));
                            rsx! {
                                button {
                                    key: "{label}",
                                    r#type: "button",
                                    class: if on { CHIP_ON } else { CHIP_OFF },
                                    aria_pressed: on.to_string(),
                                    onclick: move |_| shape.with_mut(|shape| shape.toggle_estimate(minutes)),
                                    "{label}"
                                }
                            }
                        }
                    }
                }
            }
            Notes { text: notes(), opened: has_notes, on_input: move |text| notes.set(text) }
            button {
                r#type: "button",
                class: FINISH,
                disabled: unfinished,
                onclick: move |_| save.call(()),
                if waiting { "Save as waiting" } else { "Add to-do" }
            }
        }
    }
}

/// Notes, folded away until there are some.
#[component]
fn Notes(text: String, opened: bool, on_input: EventHandler<String>) -> Element {
    rsx! {
        details { class: "text-sm", open: if opened { "true" },
            summary { class: "cursor-pointer py-3 text-muted-foreground md:py-1", "Notes" }
            textarea {
                aria_label: "Notes",
                class: "{FIELD} mt-1 min-h-24",
                value: "{text}",
                oninput: move |event| on_input.call(event.value()),
            }
        }
    }
}

/// The event a capture becomes: a title, a day, all day or a start and a
/// length, where, and notes.
#[component]
fn EventShape(
    capture: Capture,
    /// Take the keyboard as it appears.
    focus: bool,
    on_back: EventHandler<()>,
    on_save: EventHandler<Outcome>,
) -> Element {
    let environment = use_environment();
    let initial = use_hook(|| EventForm::new(&reading(&capture, &environment, &[]), environment.zoned_now().local()));
    let choices = use_hook(|| lengths(&EVENT_LENGTHS, Some(initial.minutes)));
    let has_notes = !initial.notes.is_empty();
    let title = use_signal(|| initial.title.clone());
    let mut place = use_signal(String::new);
    let mut notes = use_signal(|| initial.notes.clone());
    let mut form = use_signal(|| initial.clone());
    let repeat = initial.repeat.clone().map(|rule| (repeats(&rule), rule));

    let save = {
        let environment = environment.clone();
        use_callback(move |()| {
            let mut made = form.peek().clone();
            made.title = title.peek().clone();
            made.place = place.peek().clone();
            made.notes = notes.peek().clone();
            if let Some(event) = made.event(&environment.new_id(), &environment.zone(), &environment) {
                on_save.call(Outcome::Event { event });
            }
        })
    };
    let (date, all_day, start, minutes, repeating) = {
        let now = form.read();
        (now.date, now.all_day, now.start, now.minutes, now.repeat.is_some())
    };
    let unfinished = title.read().trim().is_empty();
    rsx! {
        div {
            class: "flex flex-col gap-4",
            onkeydown: move |event: KeyboardEvent| {
                if finishes_form(&event) {
                    event.prevent_default();
                    save.call(());
                }
            },
            Question { text: "Make it an event", on_back }
            TitleField { title, focus }
            Field { label: "When",
                div { class: "flex flex-wrap items-center gap-2",
                    input {
                        r#type: "date",
                        aria_label: "Day",
                        class: PICK,
                        value: date.to_string(),
                        onchange: move |event| {
                            if let Ok(date) = event.value().parse() {
                                form.with_mut(|form| form.date = date);
                            }
                        },
                    }
                    button {
                        r#type: "button",
                        class: if all_day { CHIP_ON } else { CHIP_OFF },
                        aria_pressed: all_day.to_string(),
                        onclick: move |_| form.with_mut(|form| form.all_day = !form.all_day),
                        "All day"
                    }
                    if !all_day {
                        input {
                            r#type: "time",
                            aria_label: "Starts",
                            class: PICK,
                            value: "{start / 60:02}:{start % 60:02}",
                            onchange: move |event| {
                                if let Ok(at) = event.value().parse::<time::TimeOfDay>() {
                                    form.with_mut(|form| form.start = at.seconds_since_midnight() / 60);
                                }
                            },
                        }
                    }
                    if let Some((label, rule)) = repeat {
                        button {
                            r#type: "button",
                            class: if repeating { CHIP_ON } else { CHIP_OFF },
                            aria_pressed: repeating.to_string(),
                            onclick: move |_| {
                                let kept = (!repeating).then(|| rule.clone());
                                form.with_mut(|form| form.repeat = kept);
                            },
                            "{label}"
                        }
                    }
                }
            }
            if !all_day {
                Field { label: "How long",
                    div { class: "flex flex-wrap gap-2",
                        for (label, length) in choices.iter().cloned() {
                            button {
                                key: "{label}",
                                r#type: "button",
                                class: if minutes == length { CHIP_ON } else { CHIP_OFF },
                                aria_pressed: (minutes == length).to_string(),
                                onclick: move |_| form.with_mut(|form| form.minutes = length),
                                "{label}"
                            }
                        }
                    }
                }
            }
            Field { label: "Where",
                input {
                    r#type: "text",
                    aria_label: "Where",
                    class: FIELD,
                    value: "{place}",
                    oninput: move |event| place.set(event.value()),
                }
            }
            Notes { text: notes(), opened: has_notes, on_input: move |text| notes.set(text) }
            button {
                r#type: "button",
                class: FINISH,
                disabled: unfinished,
                onclick: move |_| save.call(()),
                "Add event"
            }
        }
    }
}
