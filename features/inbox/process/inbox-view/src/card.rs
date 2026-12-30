//! The card: one capture, every outcome. Its words at the top; below, the
//! decision (do it now, make it a to-do, put it off, make it an event), then
//! the quiet ones (waiting on someone, a project, already done, delete,
//! skip). The card only decides what to ask; what each answer does is
//! `process`'s plan, carried out by `run::decide`.
//!
//! On a phone everything stands on one ground: the words big, each answer
//! and each field a row with a plain symbol and a hairline that starts at the
//! text ([`ROW`]). From `md:` the answers are tiles and the fields boxes. It
//! is the same markup, so every class below says the phone first.

use std::rc::Rc;

use capture::{Capture, Response};
use dioxus::prelude::*;
use kit::{
    environment::{use_environment, use_second_tick},
    format::{age, clock12, fmt_hms},
    signals::set_if_changed,
};
use lucide_dioxus::{
    ArrowRight, AtSign, Calendar, Check, ChevronLeft, ChevronRight, CircleCheck, Clock, Folder, FolderKanban, MapPin, Pause, Play,
    TextAlignStart, Timer, Trash, UserRound,
};
use process::{Card, Follow, Outcome};
use project::ProjectId;
use time::Instant;
use todo::TodoId;

use crate::{
    deck::{Decided, fmt_interval},
    gesture::{Pick, Quick, Step, Waiting, finishes, first_control_has_focus, pick_for_key},
    run::{InboxServices, decide, follow},
    shape::{
        ESTIMATES, EVENT_LENGTHS, EventForm, Shape, context_suggestions, contexts_in_use, created_on, day_words, draft_todo, due_choices,
        lengths, project_choices, project_of, reading, repeats, rows,
    },
};

/// A row on a phone: its symbol 20px in, its text from 56px on.
const ROW: &str = "flex w-full items-stretch gap-3.5 pl-5 text-left";
/// The symbol of a row.
const SYMBOL: &str = "flex w-[22px] shrink-0 items-center justify-center text-foreground/50 [&>svg]:size-[22px]";

/// One of a few: a word on a phone, a pill on a desk.
const CHIP_ON: &str = "tap flex h-11 shrink-0 items-center whitespace-nowrap text-base font-semibold text-foreground active:opacity-60 md:h-auto md:rounded-full md:border md:border-primary/60 md:bg-primary/15 md:px-3 md:py-1.5 md:text-sm md:font-normal";
const CHIP_OFF: &str = "tap flex h-11 shrink-0 items-center whitespace-nowrap text-base font-medium text-foreground/45 active:opacity-60 md:h-auto md:rounded-full md:border md:border-border/70 md:px-3 md:py-1.5 md:text-sm md:font-normal md:text-muted-foreground md:hover:text-foreground";
/// The words of a field, all of them seen.
const CHIPS: &str = "flex w-full flex-wrap items-center gap-x-[22px] py-1 pr-5 md:gap-2 md:p-0";
/// The words of a field there can be many of: on a phone one row, scrolled
/// sideways.
const CHIPS_LONG: &str = "flex w-full items-center gap-[22px] overflow-x-auto pr-5 [scrollbar-width:none] md:flex-wrap md:gap-2 md:overflow-visible md:pr-0 [&::-webkit-scrollbar]:hidden";
/// Where words are typed. Its size on a desk is written out: on a phone the
/// kit's sheet makes every field that says `text-sm` anywhere 16px.
const FIELD: &str = "w-full bg-transparent pr-5 text-[17px] text-foreground outline-none placeholder:text-foreground/35 md:rounded-lg md:border md:border-border md:bg-background md:px-3 md:py-2 md:text-[0.875rem] md:leading-5 md:focus-visible:border-primary";
/// The browser's own field for a day or a time. On a phone it lies, clear,
/// over the word that says its value, see [`Picker`].
const PICK: &str = "absolute inset-0 size-full opacity-0 max-md:[&::-webkit-calendar-picker-indicator]:absolute max-md:[&::-webkit-calendar-picker-indicator]:inset-0 max-md:[&::-webkit-calendar-picker-indicator]:size-full md:static md:h-auto md:w-auto md:min-w-32 md:rounded-full md:border md:border-border/70 md:bg-transparent md:px-3 md:py-1 md:text-[0.875rem] md:leading-5 md:text-foreground md:opacity-100";
const PICK_ON: &str = "absolute inset-0 size-full opacity-0 max-md:[&::-webkit-calendar-picker-indicator]:absolute max-md:[&::-webkit-calendar-picker-indicator]:inset-0 max-md:[&::-webkit-calendar-picker-indicator]:size-full md:static md:h-auto md:w-auto md:min-w-32 md:rounded-full md:border md:border-primary/60 md:bg-primary/15 md:px-3 md:py-1 md:text-[0.875rem] md:leading-5 md:text-foreground md:opacity-100";
/// The button that finishes a form: the one bright thing on it.
const FINISH: &str = "mx-5 mt-5 flex h-12 shrink-0 items-center justify-center gap-2 rounded-full bg-primary px-4 text-[17px] font-semibold text-primary-foreground active:opacity-80 disabled:opacity-40 md:mx-0 md:mt-0 md:rounded-xl md:text-sm md:active:bg-primary/85 md:active:opacity-100 md:disabled:opacity-50";
/// A form's parts, one under the other.
const FORM: &str = "flex flex-col md:gap-4";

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
                Quick::Project => project_of(&card.capture.words, environment.new_id(), environment.now()),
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
    let ago = age(capture.created, environment.now(), &zone, &environment);
    // Said only when it was not typed here.
    let source = Some(capture.source.as_str().to_string()).filter(|source| source != "ui" && source != "cli");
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
    let words_class = match asking {
        // The form says it all again; what was typed stays in sight.
        Step::Shape(_) | Step::Event => WORDS_ASIDE,
        _ if words.chars().count() > MANY_LETTERS => WORDS_MANY,
        _ => WORDS,
    };

    rsx! {
        // The card is all there is to press beside its controls, blank space
        // too, so a click anywhere on it leaves it the letter keys.
        div {
            class: "flex w-full shrink-0 grow flex-col pb-[calc(1.5rem+env(safe-area-inset-bottom,0px))] outline-none md:px-4 md:pt-2",
            tabindex: "0",
            onmounted: move |mounted: Event<MountedData>| {
                element.set(Some(mounted.data()));
                focus_card.call(());
            },
            onkeydown: on_key,
            div { class: "flex w-full flex-col md:mx-auto md:max-w-xl md:gap-4",
                // The capture.
                article {
                    class: "flex flex-col gap-1.5 px-5 pt-3 pb-5 md:gap-3 md:rounded-2xl md:border md:border-border md:bg-card md:p-6 md:shadow-sm",
                    onkeydown: press,
                    div { class: "flex flex-wrap items-center gap-x-1.5 gap-y-1 text-[14px] text-foreground/45 md:gap-x-2 md:text-[11px] md:font-semibold md:uppercase md:tracking-[0.16em] md:text-muted-foreground",
                        if suggested {
                            span { class: "md:rounded-full md:bg-primary/15 md:px-2 md:py-0.5 md:normal-case md:tracking-normal md:text-primary", "Suggested" }
                            span { class: "md:hidden", "·" }
                        }
                        span { class: "md:hidden", "{ago}" }
                        span { class: "hidden md:inline", "{kind_word}" }
                        span { class: "hidden text-border md:inline", "·" }
                        span { class: "hidden md:inline", "{date}" }
                        if let Some(source) = source {
                            span { class: "md:text-border", "·" }
                            span { "via {source}" }
                        }
                    }
                    p { class: "order-first md:order-none {words_class}", "{words}" }
                    if suggested && asking == Step::Decide {
                        div { class: "flex items-center gap-[22px] text-[17px] md:flex-wrap md:gap-2 md:border-t md:border-border/60 md:pt-3 md:text-sm",
                            span { class: "hidden text-muted-foreground md:inline", "Something suggested this. Keep it?" }
                            button {
                                r#type: "button",
                                class: "order-last min-h-11 text-foreground/60 active:opacity-60 md:order-none md:ml-auto md:min-h-0 md:rounded-lg md:px-3 md:py-1.5 md:text-muted-foreground md:hover:bg-accent md:active:bg-accent md:active:opacity-100",
                                onclick: move |_| quick.call(Quick::Delete),
                                "Dismiss"
                            }
                            button {
                                r#type: "button",
                                class: "min-h-11 font-semibold text-foreground active:opacity-60 md:min-h-0 md:rounded-lg md:bg-primary/15 md:px-3 md:py-1.5 md:font-medium md:text-primary md:hover:bg-primary/25",
                                onclick: keep,
                                "Keep in inbox"
                            }
                        }
                    }
                }
                if let Some(words) = error() {
                    p {
                        role: "alert",
                        class: "px-5 pb-4 text-[15px] text-destructive md:rounded-lg md:border md:border-destructive/40 md:bg-destructive/10 md:px-3 md:py-2 md:text-sm",
                        "{words}"
                    }
                }
                // The decision.
                div { class: "flex flex-col md:gap-4", onkeydown: press,
                    match asking {
                        Step::Decide => rsx! {
                            div { class: "flex flex-col md:grid md:grid-cols-2 md:gap-2",
                                Choice {
                                    icon: rsx! { Play { size: 18 } },
                                    label: "Do it now",
                                    hint: "Two minutes, the clock starts",
                                    primary: true,
                                    on_pick: move |()| quick.call(Quick::DoNow),
                                }
                                Choice {
                                    icon: rsx! { CircleCheck { size: 18 } },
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
                            div { class: "flex flex-col md:flex-row md:flex-wrap md:items-center md:gap-1",
                                Quiet {
                                    icon: rsx! { UserRound { size: 15 } },
                                    label: "Waiting on someone",
                                    on_pick: move |()| ask.call((Step::Shape(Waiting::Yes), false)),
                                }
                                Quiet {
                                    icon: rsx! { FolderKanban { size: 15 } },
                                    label: "It's a project",
                                    on_pick: move |()| quick.call(Quick::Project),
                                }
                                Quiet {
                                    icon: rsx! { Check { size: 15 } },
                                    label: "Already done",
                                    on_pick: move |()| quick.call(Quick::Done),
                                }
                                Quiet {
                                    icon: rsx! { Trash { size: 15 } },
                                    label: "Delete",
                                    tone: "md:text-rose-400 md:hover:bg-rose-500/10 md:active:bg-rose-500/10",
                                    on_pick: move |()| quick.call(Quick::Delete),
                                }
                                // On a phone it is in the head of the deck.
                                if skippable {
                                    button {
                                        r#type: "button",
                                        class: "ml-auto hidden h-10 items-center gap-1.5 rounded-full px-3 text-[14px] text-muted-foreground hover:bg-accent/50 active:bg-accent md:flex",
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
                                div { class: "flex flex-col items-center gap-6 px-5 pt-6 md:items-stretch md:gap-3 md:rounded-2xl md:border md:border-primary/30 md:bg-primary/10 md:p-4",
                                    if let Some(now_running) = now_running {
                                        div { class: "flex w-full flex-col items-center gap-1 md:flex-row md:gap-3",
                                            span { class: "relative hidden size-3 shrink-0 md:flex",
                                                span { class: "absolute inline-flex size-full animate-ping rounded-full bg-primary/60" }
                                                span { class: "relative inline-flex size-3 rounded-full bg-primary" }
                                            }
                                            span { class: "max-w-full truncate text-[17px] text-foreground/60 md:min-w-0 md:flex-1 md:text-[16px] md:font-medium md:text-foreground",
                                                "Doing: {now_running.title}"
                                            }
                                            ElapsedClock { since: now_running.since }
                                        }
                                    }
                                    div { class: "grid w-full grid-cols-2 gap-3 md:gap-2",
                                        button {
                                            r#type: "button",
                                            class: "flex h-12 items-center justify-center gap-2 rounded-full bg-foreground/10 text-[17px] font-semibold text-foreground active:opacity-60 md:rounded-xl md:bg-primary md:text-[15px] md:text-primary-foreground md:active:opacity-90",
                                            onmounted: move |mounted: Event<MountedData>| take_focus(&mounted),
                                            onclick: move |_| finish.call(true),
                                            Check { size: 18 }
                                            "Done"
                                        }
                                        button {
                                            r#type: "button",
                                            class: "flex h-12 items-center justify-center gap-2 rounded-full text-[17px] font-medium text-foreground/70 active:opacity-60 md:rounded-xl md:bg-foreground/[0.08] md:text-[15px] md:text-foreground md:active:bg-foreground/[0.12] md:active:opacity-100",
                                            onclick: move |_| finish.call(false),
                                            Pause { size: 18 }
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
}

/// How many letters are still a line or a few of big words on a phone; more
/// is a text, and reads like one.
const MANY_LETTERS: usize = 140;

/// The capture's words: big on a phone, a text when there are many, one grey
/// line or two over a form. The same on a desk, whatever they are.
const WORDS: &str = "whitespace-pre-wrap break-words text-[26px] font-semibold leading-[1.3] tracking-tight text-foreground md:text-xl md:font-medium md:leading-relaxed md:tracking-normal";
const WORDS_MANY: &str =
    "whitespace-pre-wrap break-words text-[17px] leading-relaxed text-foreground md:text-xl md:font-medium md:leading-relaxed";
const WORDS_ASIDE: &str = "line-clamp-2 break-words text-[15px] leading-snug text-foreground/45 md:line-clamp-none md:whitespace-pre-wrap md:text-xl md:font-medium md:leading-relaxed md:text-foreground";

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
    rsx! {
        span { class: "shrink-0 text-[68px] font-semibold leading-[1.15] tracking-tighter tabular-nums text-foreground md:font-mono md:text-[15px] md:font-normal md:leading-normal md:tracking-normal md:text-primary",
            "{text}"
        }
    }
}

#[component]
fn Question(text: &'static str, on_back: EventHandler<()>) -> Element {
    rsx! {
        div { class: "flex items-center pl-2 pr-5 md:gap-2 md:p-0",
            button {
                r#type: "button",
                class: "flex size-11 items-center justify-center text-foreground/70 active:opacity-60 md:size-auto md:rounded-md md:px-2 md:py-1 md:text-xs md:text-muted-foreground md:hover:bg-accent md:hover:text-foreground",
                aria_label: "Back",
                onclick: move |_| on_back.call(()),
                ChevronLeft { size: 24, class: "md:hidden" }
                span { class: "hidden md:inline", "‹ Back" }
            }
            h2 { class: "text-[17px] font-semibold text-foreground md:text-base", "{text}" }
        }
    }
}

/// One outcome, big enough to hit with a thumb: a row on a phone, a tile on
/// a desk.
#[component]
fn Choice(
    label: &'static str,
    /// A word more, under the label of a tile. A phone's row has it at its
    /// end, and only when it is `said_always`: an answer, not a hint.
    hint: String,
    on_pick: EventHandler<()>,
    #[props(default)] icon: Option<Element>,
    #[props(default)] primary: bool,
    #[props(default)] said_always: bool,
    /// Take the keyboard as it appears, so Enter picks it.
    #[props(default)]
    focus: bool,
) -> Element {
    let tone = if primary {
        "md:border-primary/50 md:bg-primary/10 md:hover:bg-primary/20"
    } else {
        "md:border-border/70 md:bg-card/60 md:hover:border-border md:hover:bg-accent/40"
    };
    let ink = if primary { "md:text-primary" } else { "md:text-muted-foreground" };
    let shown = if said_always { "" } else { "hidden md:block" };
    rsx! {
        button {
            r#type: "button",
            // On a desk the symbol and the label are one line, the hint the
            // next: the two cells of the phone's row are gone from the grid.
            class: "{ROW} active:bg-foreground/5 md:grid md:min-h-[4.5rem] md:grid-cols-[auto_1fr] md:content-center md:items-center md:gap-x-2 md:gap-y-1 md:rounded-xl md:border md:px-3 md:py-2.5 md:transition-colors md:active:bg-accent/50 {tone}",
            onmounted: move |mounted: Event<MountedData>| {
                if focus {
                    take_focus(&mounted);
                }
            },
            onclick: move |_| on_pick.call(()),
            if let Some(icon) = icon {
                span { class: "{SYMBOL} md:w-auto md:[&>svg]:size-[18px] {ink}", {icon} }
            }
            span { class: "flex min-h-[54px] min-w-0 flex-1 items-center justify-between gap-3 border-b border-foreground/7 pr-5 md:contents",
                span { class: "text-[17px] text-foreground md:text-sm md:font-medium", "{label}" }
                span { class: "text-[15px] text-foreground/45 md:col-span-2 md:text-xs md:leading-snug md:text-muted-foreground {shown}", "{hint}" }
            }
        }
    }
}

/// An outcome that is not asked for often: a row on a phone, a word with its
/// symbol on a desk.
#[component]
fn Quiet(
    label: &'static str,
    icon: Element,
    on_pick: EventHandler<()>,
    /// Its colours on a desk.
    #[props(default = "md:text-muted-foreground md:hover:bg-accent/50 md:active:bg-accent")]
    tone: &'static str,
) -> Element {
    rsx! {
        button {
            r#type: "button",
            class: "{ROW} active:bg-foreground/5 md:h-10 md:w-auto md:items-center md:gap-1.5 md:rounded-full md:px-3 {tone}",
            onclick: move |_| on_pick.call(()),
            span { class: "{SYMBOL} md:w-auto md:text-current md:[&>svg]:size-[15px]", {icon} }
            span { class: "flex min-h-[54px] min-w-0 flex-1 items-center border-b border-foreground/7 pr-5 text-[17px] text-foreground/60 md:min-h-0 md:flex-none md:border-0 md:pr-0 md:text-[14px] md:text-current",
                "{label}"
            }
        }
    }
}

/// One thing to fill in: on a phone a row with its symbol and a hairline, on
/// a desk its name over it.
#[component]
fn Field(label: &'static str, icon: Element, children: Element) -> Element {
    rsx! {
        div { class: "{ROW} md:flex-col md:gap-1.5 md:pl-0",
            span { class: "{SYMBOL} md:hidden", {icon} }
            span { class: "hidden text-xs font-medium text-muted-foreground md:block", "{label}" }
            div {
                role: "group",
                aria_label: "{label}",
                class: "flex min-h-[54px] min-w-0 flex-1 items-center border-b border-foreground/7 md:block md:min-h-0 md:flex-none md:border-0",
                {children}
            }
        }
    }
}

/// A day or a time, among the words of a field. On a phone it is a word too,
/// `said`, and the browser's own field lies clear over it: a tap on the word
/// opens the phone's picker. (Left to itself, an iPhone draws nothing at all
/// for a date field that is empty.) What was picked leads the words. On a
/// desk it is the browser's field.
#[component]
fn Picker(
    /// `date` or `time`.
    kind: &'static str,
    label: &'static str,
    said: String,
    /// The value, as the browser writes it; empty for none.
    value: String,
    /// Whether it is what was picked, among the words beside it.
    on: bool,
    /// Whether a pill on a desk says that too. A field with only this in it
    /// has nothing to tell apart.
    #[props(default)]
    plain: bool,
    on_change: EventHandler<String>,
) -> Element {
    let word = if on {
        "whitespace-nowrap text-base font-semibold text-foreground md:hidden"
    } else {
        "whitespace-nowrap text-base font-medium text-foreground/45 md:hidden"
    };
    rsx! {
        label { class: if on { "relative order-first flex h-11 min-w-11 shrink-0 items-center active:opacity-60 md:contents" } else { "relative flex h-11 min-w-11 shrink-0 items-center active:opacity-60 md:contents" },
            span { class: word, "{said}" }
            input {
                r#type: "{kind}",
                aria_label: "{label}",
                class: if on && !plain { PICK_ON } else { PICK },
                value: "{value}",
                onchange: move |event| on_change.call(event.value()),
            }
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
        div { class: "flex flex-col md:grid md:grid-cols-3 md:gap-2",
            Choice { label: "Soon", hint: soon, said_always: true, primary: true, focus: true, on_pick: move |()| on_pick.call(Response::Hard) }
            Choice { label: "Maybe", hint: mid, said_always: true, on_pick: move |()| on_pick.call(Response::Good) }
            Choice { label: "Someday", hint: far, said_always: true, on_pick: move |()| on_pick.call(Response::Easy) }
        }
    }
}

/// The title of what is being made, in a box as tall as it needs. A title is
/// one line of words, however long: Enter does not break it.
#[component]
fn TitleField(title: Signal<String>, focus: bool) -> Element {
    let mut title = title;
    let rows = rows(&title.read(), 28, 4);
    rsx! {
        textarea {
            aria_label: "Title",
            rows: "{rows}",
            class: "w-full resize-none bg-transparent px-5 pt-1 pb-3 text-[24px] font-semibold leading-[1.3] tracking-tight text-foreground outline-none [field-sizing:content] md:border-b md:border-border md:px-0 md:py-1 md:text-lg md:font-medium md:leading-snug md:tracking-normal md:focus-visible:border-primary",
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
    let known = use_hook(|| known_projects(&services));
    let draft = use_hook(|| {
        let said = reading(&capture, &environment, &known);
        draft_todo(&said, &environment.new_id(), &environment, &services.me, &known)
    });
    // The ones the words named lead, so they are seen without scrolling.
    let contexts = use_hook(|| {
        let mut names: Vec<String> = draft.contexts.iter().cloned().collect();
        names.extend(contexts_in_use(&services.todos.list()));
        context_suggestions(&names)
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
    let at = shape.read().at;
    let filed = shape.read().todo.project.is_some();
    rsx! {
        div {
            class: FORM,
            onkeydown: move |event: KeyboardEvent| {
                if finishes_form(&event) {
                    event.prevent_default();
                    save.call(());
                }
            },
            Question { text: heading, on_back }
            TitleField { title, focus: focus && !waiting }
            if waiting {
                div { class: "{ROW} md:pl-0",
                    span { class: "{SYMBOL} md:hidden", UserRound { size: 22 } }
                    input {
                        r#type: "text",
                        aria_label: "Who or what are you waiting on?",
                        required: true,
                        class: "{FIELD} h-[54px] border-b border-foreground/7 md:h-auto",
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
            }
            if !known.is_empty() {
                Field { label: "Project", icon: rsx! { Folder { size: 22 } },
                    select {
                        aria_label: "Project",
                        class: if filed { "{FIELD} h-[54px] appearance-none md:h-auto md:appearance-auto" } else { "{FIELD} h-[54px] appearance-none text-foreground/45 md:h-auto md:appearance-auto md:text-foreground" },
                        onchange: move |event| {
                            let value = event.value();
                            let project = (!value.is_empty()).then_some(ProjectId(value));
                            let mut next = shape.peek().clone();
                            next.todo.project = project;
                            set_if_changed(&mut shape, next);
                        },
                        option { value: "", selected: !filed, "No project" }
                        for (id, name) in known.iter() {
                            option { key: "{id.0}", value: "{id.0}", selected: shape.read().todo.project.as_ref() == Some(id), "{name}" }
                        }
                    }
                }
            }
            Field { label: "Context", icon: rsx! { AtSign { size: 22 } },
                div { class: CHIPS_LONG,
                    for chip in contexts.iter().cloned() {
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
            Field { label: "Due", icon: rsx! { Calendar { size: 22 } },
                div { class: CHIPS,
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
                    Picker {
                        kind: "date",
                        label: "Due date",
                        said: due.filter(|_| other_day).map_or_else(|| "Other day".to_string(), |due| day_words(due, today)),
                        value: due.map(|date| date.to_string()).unwrap_or_default(),
                        on: other_day,
                        on_change: move |value: String| {
                            let due = value.parse().ok();
                            shape.with_mut(|shape| shape.todo.due = due);
                        },
                    }
                    // The words named a time, so the to-do has a slot.
                    if has_time && due.is_some() {
                        Picker {
                            kind: "time",
                            label: "Time",
                            said: at.map_or_else(|| "No time".to_string(), clock_words),
                            value: at.map(|at| at.to_string()).unwrap_or_default(),
                            on: true,
                            on_change: move |value: String| {
                                let at = value.parse().ok();
                                shape.with_mut(|shape| shape.at = at);
                            },
                        }
                    }
                }
            }
            Field { label: "How long", icon: rsx! { Timer { size: 22 } },
                div { class: CHIPS,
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

/// A time of day as a person says it: "3 PM".
fn clock_words(at: time::TimeOfDay) -> String {
    clock12(u16::from(at.hour()) * 60 + u16::from(at.minute()))
}

/// Notes: on a phone a row like the others that grows as it is written in;
/// on a desk folded away until there are some.
#[component]
fn Notes(text: String, opened: bool, on_input: EventHandler<String>) -> Element {
    let mut open = use_signal(|| opened);
    let rows = rows(&text, 36, 8);
    let turned = if open() { "rotate-90" } else { "rotate-0" };
    rsx! {
        div { class: "{ROW} md:flex-col md:gap-0 md:pl-0",
            span { class: "{SYMBOL} h-[54px] md:hidden", TextAlignStart { size: 22 } }
            button {
                r#type: "button",
                class: "hidden items-center gap-1 self-start py-1 text-sm text-muted-foreground hover:text-foreground md:flex",
                aria_expanded: open().to_string(),
                onclick: move |_| open.toggle(),
                ChevronRight { size: 14, class: "{turned}" }
                "Notes"
            }
            textarea {
                aria_label: "Notes",
                placeholder: "Notes",
                rows: "{rows}",
                class: if open() { "{FIELD} {NOTES}" } else { "{FIELD} {NOTES} md:hidden" },
                value: "{text}",
                oninput: move |event| on_input.call(event.value()),
            }
        }
    }
}

const NOTES: &str = "min-h-[54px] resize-none border-b border-foreground/7 py-4 leading-[22px] [field-sizing:content] md:mt-1 md:min-h-24 md:resize md:[field-sizing:fixed]";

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
            class: FORM,
            onkeydown: move |event: KeyboardEvent| {
                if finishes_form(&event) {
                    event.prevent_default();
                    save.call(());
                }
            },
            Question { text: "Make it an event", on_back }
            TitleField { title, focus }
            Field { label: "When", icon: rsx! { Calendar { size: 22 } },
                div { class: CHIPS,
                    Picker {
                        kind: "date",
                        label: "Day",
                        said: day_words(date, environment.today()),
                        value: date.to_string(),
                        on: true,
                        plain: true,
                        on_change: move |value: String| {
                            if let Ok(date) = value.parse() {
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
                        Picker {
                            kind: "time",
                            label: "Starts",
                            said: clock12(u16::try_from(start).unwrap_or_default()),
                            value: "{start / 60:02}:{start % 60:02}",
                            on: true,
                            plain: true,
                            on_change: move |value: String| {
                                if let Ok(at) = value.parse::<time::TimeOfDay>() {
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
                Field { label: "How long", icon: rsx! { Timer { size: 22 } },
                    div { class: CHIPS,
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
            Field { label: "Where", icon: rsx! { MapPin { size: 22 } },
                input {
                    r#type: "text",
                    aria_label: "Where",
                    // A desk has the name over the field.
                    placeholder: "Where",
                    class: "{FIELD} h-[54px] md:h-auto md:placeholder:text-transparent",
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
