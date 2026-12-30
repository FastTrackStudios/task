//! The card: one capture, every outcome. Its words at the top; below, the
//! decision as big tiles (do it now, make it a to-do, put it off, make it an
//! event), then the quiet ones (waiting on someone, a project, already done,
//! delete, skip). The card only decides what to ask; what each answer does
//! is `process`'s plan, carried out by `run::decide`.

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
    gesture::{Pick, Quick, Step, Waiting, pick_for_key},
    run::{InboxServices, decide, follow},
    shape::{
        ESTIMATES, EVENT_LENGTHS, EventForm, Shape, context_suggestions, contexts_in_use, created_on, draft_todo, due_choices,
        project_choices,
    },
};

const CHIP_ON: &str = "rounded-full border border-primary/60 bg-primary/15 px-3 py-1.5 text-sm text-foreground";
const CHIP_OFF: &str = "rounded-full border border-border/70 px-3 py-1.5 text-sm text-muted-foreground hover:text-foreground";
const FIELD: &str =
    "w-full rounded-lg border border-border bg-background px-3 py-2 text-sm text-foreground outline-none focus-visible:border-primary";
const QUIET: &str =
    "flex h-10 items-center gap-1.5 rounded-full px-3 text-[14px] text-muted-foreground active:bg-accent hover:bg-accent/50";

/// The to-do the card made "do it now", while its clock runs on the card.
#[derive(Clone, PartialEq)]
struct Running {
    todo: TodoId,
    title: String,
    since: Instant,
}

/// One capture, processed. `on_done` fires once with what happened.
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
    // Callers key the card by capture id, so each capture starts here.
    let mut step = use_signal(|| Step::Decide);
    let mut running = use_signal(|| None::<Running>);
    let mut error = use_signal(|| None::<String>);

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
                            todo: process::todo_id(&card.capture.id),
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
                    let todo = draft_todo(
                        &card.capture.words,
                        &environment.zoned_now(),
                        &environment.new_id(),
                        &services.me,
                        &known,
                        &environment,
                    );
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
        let Key::Character(key) = event.key() else { return };
        let Some(picked) = pick_for_key(step(), key.as_str(), skippable) else {
            return;
        };
        event.prevent_default();
        match picked {
            Pick::Go(next) => step.set(next),
            Pick::Decide(which) => quick.call(which),
            Pick::Skip => on_done.call(Decided::Skipped),
        }
    };

    let keep = {
        let id = capture.id.clone();
        let (card, environment, services) = (card.clone(), environment.clone(), services.clone());
        move |_| {
            let _ = &id;
            match decide(&services, &card, &Outcome::Keep, environment.today()) {
                Ok(decided) => on_done.call(decided),
                Err(words) => error.set(Some(words)),
            }
        }
    };

    rsx! {
        div {
            class: "flex min-h-0 w-full flex-col gap-4 outline-none",
            tabindex: "0",
            autofocus: true,
            onkeydown: on_key,
            // The capture.
            article { class: "flex flex-col gap-3 rounded-2xl border border-border bg-card p-5 shadow-sm sm:p-6",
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
                if suggested && step() == Step::Decide {
                    div { class: "flex flex-wrap items-center gap-2 border-t border-border/60 pt-3 text-sm",
                        span { class: "text-muted-foreground", "Something suggested this. Keep it?" }
                        button {
                            r#type: "button",
                            class: "ml-auto rounded-lg px-3 py-1.5 text-muted-foreground hover:bg-accent active:bg-accent",
                            onclick: move |_| quick.call(Quick::Delete),
                            "Dismiss"
                        }
                        button {
                            r#type: "button",
                            class: "rounded-lg bg-primary/15 px-3 py-1.5 font-medium text-primary hover:bg-primary/25",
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
            match step() {
                Step::Decide => rsx! {
                    div { class: "grid grid-cols-2 gap-2",
                        Choice {
                            icon: rsx! { Play { size: 18 } },
                            label: "Do it now",
                            hint: "Two minutes — the clock starts",
                            primary: true,
                            on_pick: move |()| quick.call(Quick::DoNow),
                        }
                        Choice {
                            icon: rsx! { FolderKanban { size: 18 } },
                            label: "Make a to-do",
                            hint: "Its next step, with a date",
                            on_pick: move |()| step.set(Step::Shape(Waiting::No)),
                        }
                        Choice {
                            icon: rsx! { Calendar { size: 18 } },
                            label: "Make an event",
                            hint: "Somewhere I need to be",
                            on_pick: move |()| step.set(Step::Event),
                        }
                        Choice {
                            icon: rsx! { Clock { size: 18 } },
                            label: "Snooze",
                            hint: "Read it again later",
                            on_pick: move |()| step.set(Step::Later),
                        }
                    }
                    div { class: "flex flex-wrap items-center gap-1",
                        button {
                            r#type: "button",
                            class: QUIET,
                            onclick: move |_| step.set(Step::Shape(Waiting::Yes)),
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
                            class: "flex h-10 items-center gap-1.5 rounded-full px-3 text-[14px] text-rose-400 active:bg-rose-500/10 hover:bg-rose-500/10",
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
                                span { class: "relative flex size-3",
                                    span { class: "absolute inline-flex size-full animate-ping rounded-full bg-primary/60" }
                                    span { class: "relative inline-flex size-3 rounded-full bg-primary" }
                                }
                                span { class: "min-w-0 flex-1 truncate text-[16px] font-medium text-foreground",
                                    "Doing: {now_running.as_ref().map(|r| r.title.as_str()).unwrap_or_default()}"
                                }
                                if let Some(r) = now_running {
                                    ElapsedClock { since: r.since }
                                }
                            }
                            p { class: "text-[13px] text-muted-foreground", "It's a to-do now, and the clock is running. Finish it, or pause and it stays on your list." }
                            div { class: "grid grid-cols-2 gap-2",
                                button {
                                    r#type: "button",
                                    class: "flex h-12 items-center justify-center gap-2 rounded-xl bg-primary text-[15px] font-semibold text-primary-foreground active:opacity-90",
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
                Step::Later => rsx! { LaterChoices { capture: capture.clone(), on_back: move |()| step.set(Step::Decide), on_pick: move |response| outcome_callback.call(Outcome::Later { response }) } },
                Step::Shape(waiting) => rsx! {
                    TaskShape {
                        key: "{capture.id}",
                        services: services.clone(),
                        capture: capture.clone(),
                        waiting: waiting == Waiting::Yes,
                        on_back: move |()| step.set(Step::Decide),
                        on_save: move |outcome| outcome_callback.call(outcome),
                    }
                },
                Step::Event => rsx! {
                    EventShape {
                        key: "{capture.id}",
                        capture: capture.clone(),
                        on_back: move |()| step.set(Step::Decide),
                        on_save: move |outcome| outcome_callback.call(outcome),
                    }
                },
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
                class: "rounded-md px-2 py-1 text-xs text-muted-foreground hover:bg-accent hover:text-foreground",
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
            Choice { label: "Soon", hint: "{soon}", primary: true, on_pick: move |()| on_pick.call(Response::Hard) }
            Choice { label: "Maybe", hint: "{mid}", on_pick: move |()| on_pick.call(Response::Good) }
            Choice { label: "Someday", hint: "{far}", on_pick: move |()| on_pick.call(Response::Easy) }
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
        draft_todo(
            &capture.words,
            &environment.zoned_now(),
            &environment.new_id(),
            &services.me,
            &known,
            &environment,
        )
    });
    let mut title = use_signal(|| draft.title.clone());
    let mut notes = use_signal(|| draft.notes.clone());
    let mut who = use_signal(String::new);
    let mut shape = use_signal(|| Shape::new(draft.clone()));
    let dates = due_choices(today);

    let save = move |_| {
        let mut made = shape.peek().clone();
        made.set_title(&title.peek());
        made.todo.notes = notes.peek().clone();
        made.who = who.peek().clone();
        if !made.can_save() {
            return;
        }
        let outcome = if waiting { made.waiting(today) } else { Some(made.task()) };
        if let Some(outcome) = outcome {
            on_save.call(outcome);
        }
    };

    let heading = if waiting { "Waiting on someone" } else { "Make it a to-do" };
    let chips = {
        let mut all = chips.clone();
        for context in shape.read().todo.contexts.iter() {
            let chip = format!("@{}", context.trim_start_matches('@'));
            if !all.contains(&chip) {
                all.insert(0, chip);
            }
        }
        all
    };
    rsx! {
        div { class: "flex flex-col gap-4",
            Question { text: heading, on_back }
            textarea {
                aria_label: "Title",
                rows: "1",
                class: "w-full resize-none border-b border-border bg-transparent py-1 text-lg font-medium leading-snug text-foreground outline-none [field-sizing:content] focus-visible:border-primary",
                value: "{title}",
                oninput: move |event| title.set(event.value()),
            }
            if waiting {
                input {
                    r#type: "text",
                    class: FIELD,
                    placeholder: "Who or what are you waiting on?",
                    value: "{who}",
                    oninput: move |event| who.set(event.value()),
                }
            }
            if !known.is_empty() {
                Field { label: "Project",
                    select {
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
                div { class: "flex flex-wrap gap-1.5",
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
                div { class: "flex flex-wrap gap-1.5",
                    for (label, date) in dates.into_iter() {
                        {
                            let on = shape.read().todo.due == Some(date);
                            let zones = environment.clone();
                            rsx! {
                                button {
                                    key: "{label}",
                                    r#type: "button",
                                    class: if on { CHIP_ON } else { CHIP_OFF },
                                    onclick: move |_| shape.with_mut(|shape| shape.toggle_due(date, &zones)),
                                    "{label}"
                                }
                            }
                        }
                    }
                    input {
                        r#type: "date",
                        aria_label: "Due date",
                        class: "rounded-full border border-border/70 bg-transparent px-3 py-1 text-sm text-muted-foreground",
                        value: shape.read().todo.due.map(|date| date.to_string()).unwrap_or_default(),
                        onchange: move |event| {
                            let due = event.value().parse().ok();
                            shape.with_mut(|shape| shape.set_due(due, &environment));
                        },
                    }
                }
            }
            Field { label: "How long",
                div { class: "flex flex-wrap gap-1.5",
                    for (label, minutes) in ESTIMATES {
                        {
                            let on = shape.read().todo.estimate == Some(time::Duration::minutes(minutes));
                            rsx! {
                                button {
                                    key: "{label}",
                                    r#type: "button",
                                    class: if on { CHIP_ON } else { CHIP_OFF },
                                    onclick: move |_| shape.with_mut(|shape| shape.toggle_estimate(minutes)),
                                    "{label}"
                                }
                            }
                        }
                    }
                }
            }
            details { class: "text-sm",
                summary { class: "cursor-pointer py-1 text-muted-foreground", "Notes" }
                textarea {
                    class: "{FIELD} mt-2 min-h-24",
                    value: "{notes}",
                    oninput: move |event| notes.set(event.value()),
                }
            }
            button {
                r#type: "button",
                class: "flex min-h-12 items-center justify-center gap-2 rounded-xl bg-primary px-4 text-sm font-semibold text-primary-foreground active:bg-primary/85 disabled:opacity-50",
                disabled: title.read().trim().is_empty(),
                onclick: save,
                if waiting { "Save as waiting" } else { "Add to-do" }
            }
        }
    }
}

/// The event a capture becomes: a title, a day, all day or a start and a
/// length.
#[component]
fn EventShape(capture: Capture, on_back: EventHandler<()>, on_save: EventHandler<Outcome>) -> Element {
    let environment = use_environment();
    let initial = use_hook(|| {
        let local = environment.zoned_now().local();
        EventForm::new(&capture.words, environment.today(), local.time.seconds_since_midnight() / 60)
    });
    let mut title = use_signal(|| initial.title.clone());
    let mut form = use_signal(|| initial.clone());

    let save = {
        let environment = environment.clone();
        move |_| {
            let mut made = form.peek().clone();
            made.title = title.peek().clone();
            if let Some(event) = made.event(&environment.new_id(), &environment.zone(), &environment) {
                on_save.call(Outcome::Event { event });
            }
        }
    };
    let (all_day, start, minutes) = {
        let now = form.read();
        (now.all_day, now.start, now.minutes)
    };
    rsx! {
        div { class: "flex flex-col gap-4",
            Question { text: "Make it an event", on_back }
            input {
                r#type: "text",
                aria_label: "Title",
                class: FIELD,
                value: "{title}",
                oninput: move |event| title.set(event.value()),
            }
            Field { label: "Day",
                input {
                    r#type: "date",
                    aria_label: "Day",
                    class: "{FIELD} w-auto",
                    value: form.read().date.to_string(),
                    onchange: move |event| {
                        if let Ok(date) = event.value().parse() {
                            form.with_mut(|form| form.date = date);
                        }
                    },
                }
            }
            Field { label: "When",
                div { class: "flex flex-wrap gap-1.5",
                    button {
                        r#type: "button",
                        class: if all_day { CHIP_ON } else { CHIP_OFF },
                        onclick: move |_| form.with_mut(|form| form.all_day = !form.all_day),
                        "All day"
                    }
                    if !all_day {
                        input {
                            r#type: "time",
                            aria_label: "Starts",
                            class: "rounded-full border border-border/70 bg-transparent px-3 py-1 text-sm text-foreground",
                            value: "{start / 60:02}:{start % 60:02}",
                            onchange: move |event| {
                                if let Some((hour, minute)) = event.value().split_once(':')
                                    && let (Ok(hour), Ok(minute)) = (hour.parse::<u32>(), minute.parse::<u32>())
                                {
                                    form.with_mut(|form| form.start = (hour * 60 + minute).min(23 * 60 + 59));
                                }
                            },
                        }
                    }
                }
            }
            if !all_day {
                Field { label: "How long",
                    div { class: "flex flex-wrap gap-1.5",
                        for (label, length) in EVENT_LENGTHS {
                            button {
                                key: "{label}",
                                r#type: "button",
                                class: if minutes == length { CHIP_ON } else { CHIP_OFF },
                                onclick: move |_| form.with_mut(|form| form.minutes = length),
                                "{label}"
                            }
                        }
                    }
                }
            }
            button {
                r#type: "button",
                class: "flex min-h-12 items-center justify-center gap-2 rounded-xl bg-primary px-4 text-sm font-semibold text-primary-foreground active:bg-primary/85 disabled:opacity-50",
                disabled: title.read().trim().is_empty(),
                onclick: save,
                "Add event"
            }
        }
    }
}
