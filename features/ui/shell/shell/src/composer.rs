//! The capture surface (old Task's `ui.composer`): one key or one tap from
//! anywhere, words, Enter.
//!
//! The words are read as they are typed ([`crate::landing`]): a thought goes
//! to the inbox as it is, words with a day, a time or a mark are that to-do,
//! a from-to is an event. What it will be stands at the top and one tap
//! changes it; what was read stands under the words and a tap takes it out.
//! Process now opens the inbox's card on the words; Start timer files them
//! as what a timer is for. "Create more" keeps the surface open.
//!
//! Words are never lost: closing the surface keeps them on the device for
//! the next time, and Undo after a to-do or an event files them in the
//! inbox.

use std::{collections::BTreeSet, rc::Rc};

use capture::{Capture, CaptureAction, Captures as _, Source};
use capture_parser::PieceKind;
use dioxus::prelude::*;
use event::Events as _;
use inbox_view::{InboxServices, ProcessNow};
use kit::{
    Device, Environment,
    device::use_device,
    environment::use_environment,
    toast::{Undo, use_toasts},
};
use lucide_dioxus::{
    ArrowRight, ArrowUp, AtSign, CalendarDays, Check, Clock, Eraser, Flag, Folder, FolderPlus, Hash, Hourglass, Repeat, Tag,
    TextAlignStart, Timer, X,
};
use people::Creator;
use project::{ProjectId, Projects as _};
use time::Instant;
use timer::{EntryId, For, TimerAction, Timers as _};
use todo::{TodoAction, Todos as _};

use crate::landing::{self, Asking, Back, Chip, Kind, Making, Offer, Reading};

/// Where a device keeps the words not sent yet.
pub const DRAFT: &str = "task.composer.draft";

/// The capture that `words` make: the words as typed (trimmed at the ends
/// only), `None` when there is nothing in them.
pub fn capture_for(words: &str, id: &str, now: Instant, by: &Creator) -> Option<Capture> {
    let words = words.trim();
    (!words.is_empty()).then(|| Capture::new(id, words, Source::Ui, now, by.clone()))
}

/// What Start timer sends: stop the one running (if any) and start one for
/// `words`, not filed under anything yet.
pub fn timer_for(words: &str, id: &str, now: Instant) -> TimerAction {
    TimerAction::Switch {
        id: EntryId(id.to_string()),
        at: now,
        description: words.trim().to_string(),
        on: For::None,
    }
}

/// Make `words` a `kind`: the toast's title, what it says under it, and what
/// takes it back.
fn make(
    services: &InboxServices,
    environment: &Environment,
    kind: Kind,
    words: &str,
) -> Result<(&'static str, Option<String>, Option<Undo>), String> {
    let id = environment.new_id();
    let mut making = Making {
        now: environment.zoned_now(),
        me: services.me.clone(),
        projects: projects(services),
    };
    let reading = landing::read(words, making.now.local(), &making.projects);
    match kind {
        Kind::Inbox => {
            let capture = capture_for(words, &id, environment.now(), &services.me).ok_or("There is nothing to capture")?;
            services
                .captures
                .execute(CaptureAction::Add { capture })
                .map_err(|why| why.to_string())?;
        }
        Kind::Todo => {
            let project = ProjectId(environment.new_id());
            if let Some((by, action)) = reading.make_project(&project, &making) {
                services.projects.execute(by, action).map_err(|why| why.to_string())?;
                making.projects = projects(services);
            }
            let todo = reading.todo(&id, &making, environment);
            services.todos.execute(TodoAction::Add { todo }).map_err(|why| why.to_string())?;
        }
        Kind::Event => {
            let event = reading.event(&id, &making, environment).ok_or("That is not a time")?;
            services
                .events
                .execute(event::EventAction::Add { event })
                .map_err(|why| why.to_string())?;
        }
    }
    let (title, detail) = landing::said(kind, &reading);
    let undo = landing::take_back(kind, &id).map(|back| undo(services.clone(), environment.clone(), back, words.to_string()));
    Ok((title, detail, undo))
}

/// Takes what was made back, and files its words in the inbox.
fn undo(services: InboxServices, environment: Environment, back: Back, words: String) -> Undo {
    Undo::new(move || {
        let taken = match back.clone() {
            Back::Todo(action) => services.todos.execute(*action).is_ok(),
            Back::Event(action) => services.events.execute(*action).is_ok(),
        };
        if let (true, Some(capture)) = (taken, capture_for(&words, &environment.new_id(), environment.now(), &services.me)) {
            let _ = services.captures.execute(CaptureAction::Add { capture });
        }
    })
}

fn projects(services: &InboxServices) -> Vec<(ProjectId, String)> {
    let portfolio = services.projects.portfolio();
    portfolio
        .list()
        .into_iter()
        .map(|project| (project.id().clone(), project.core.name.clone()))
        .collect()
}

/// The names there are to finish a mark with.
#[derive(Clone, PartialEq, Default)]
struct Names {
    tags: Vec<String>,
    contexts: Vec<String>,
    projects: Vec<(ProjectId, String)>,
}

impl Names {
    fn of(services: &InboxServices) -> Names {
        let todos = services.todos.list();
        let (mut tags, mut contexts) = (BTreeSet::new(), BTreeSet::new());
        for todo in todos.iter() {
            tags.extend(todo.tags.iter().map(|tag| tag.trim_start_matches('#').to_string()));
            contexts.extend(todo.contexts.iter().map(|context| context.trim_start_matches('@').to_string()));
        }
        Names {
            tags: tags.into_iter().collect(),
            contexts: contexts.into_iter().collect(),
            projects: projects(services),
        }
    }

    /// The names that answer what is being typed.
    fn offers(&self, asked: Option<Asking>) -> Vec<Offer> {
        let among = |asked: &str, names: &[String]| -> Vec<Offer> {
            let names = landing::answers(asked, names);
            names.into_iter().map(|name| Offer { name, new: false }).collect()
        };
        match asked {
            Some(Asking::Tag(asked)) => among(&asked, &self.tags),
            Some(Asking::Context(asked)) => among(&asked, &self.contexts),
            Some(Asking::Project(asked)) => landing::project_offers(&asked, &self.projects),
            None => Vec::new(),
        }
    }
}

/// The words, and how many times the code (not the person) wrote them: the
/// field redraws for the second only, so typing is never written back.
#[derive(Clone, Copy, PartialEq)]
struct Words {
    text: Signal<String>,
    written: Signal<u32>,
}

impl Words {
    fn typed(mut self, device: &Device, words: String) {
        device.set(DRAFT, &words);
        self.text.set(words);
    }

    fn write(mut self, device: &Device, words: String) {
        self.typed(device, words);
        self.written += 1;
    }
}

/// The surface: the whole screen above the keyboard on a phone, a card on a
/// desk. It opens on `words`, or on what was typed and not sent the last
/// time. `on_timer` is called when a timer is asked for with no words while
/// one runs: there is nothing to start, so the app shows the running one.
#[component]
pub fn Composer(
    services: InboxServices,
    #[props(default)] words: String,
    #[props(default)] on_timer: EventHandler<()>,
    on_close: EventHandler<()>,
) -> Element {
    let environment = use_environment();
    let device = use_device();
    let toasts = use_toasts();
    let words = Words {
        text: use_signal(|| {
            if words.trim().is_empty() {
                device.get(DRAFT).unwrap_or_default()
            } else {
                words.clone()
            }
        }),
        written: use_signal(|| 0u32),
    };
    let mut picked = use_signal(|| None::<Kind>);
    let more = use_signal(|| false);
    let mut processing = use_signal(|| None::<String>);
    let names = use_hook(|| Rc::new(Names::of(&services)));

    let reading = landing::read(&words.text.read(), environment.zoned_now().local(), &names.projects);
    let kind = picked().unwrap_or_else(|| reading.kind());
    let blank = words.text.read().trim().is_empty();

    let submit = {
        let (services, environment, device, names) = (services.clone(), environment.clone(), device.clone(), names.clone());
        let mut toasts = toasts;
        use_callback(move |()| {
            let typed = words.text.peek().clone();
            if typed.trim().is_empty() {
                return;
            }
            let kind = picked
                .peek()
                .unwrap_or_else(|| landing::read(&typed, environment.zoned_now().local(), &names.projects).kind());
            match make(&services, &environment, kind, &typed) {
                Ok((title, detail, undo)) => {
                    toasts.show(title, detail.as_deref(), undo);
                    words.write(&device, String::new());
                    picked.set(None);
                    if !*more.peek() {
                        on_close.call(());
                    }
                }
                Err(why) => toasts.show("Could not add that", Some(&why), None),
            }
        })
    };
    let start = {
        let (services, environment, device) = (services.clone(), environment.clone(), device.clone());
        let mut toasts = toasts;
        use_callback(move |()| {
            let typed = words.text.peek().trim().to_string();
            if typed.is_empty() && services.timers.log().running().is_some() {
                on_close.call(());
                on_timer.call(());
                return;
            }
            match services.timers.execute(timer_for(&typed, &environment.new_id(), environment.now())) {
                Ok(()) => {
                    toasts.show("Timer started", (!typed.is_empty()).then_some(typed.as_str()), None);
                    words.write(&device, String::new());
                    on_close.call(());
                }
                Err(why) => toasts.show("Could not start a timer", Some(&why.to_string()), None),
            }
        })
    };
    let clear = {
        let device = device.clone();
        use_callback(move |()| words.write(&device, String::new()))
    };
    let process = {
        let device = device.clone();
        move |()| {
            let typed = words.text.peek().trim().to_string();
            if !typed.is_empty() {
                // The card files the words itself, whatever is decided.
                device.set(DRAFT, "");
                processing.set(Some(typed));
            }
        }
    };
    if let Some(words) = processing() {
        return rsx! {
            ProcessNow { services: services.clone(), words, on_close: move |()| on_close.call(()) }
        };
    }

    rsx! {
        div {
            // A phone: the visible viewport, so the bar rides the keyboard
            // (`--vv-*`, kept by the frame) instead of lying under it.
            class: "fixed inset-x-0 top-[var(--vv-top,0px)] z-50 flex h-[var(--vv-h,100dvh)] justify-center bg-popover md:inset-0 md:h-auto md:items-start md:bg-black/55 md:p-6 md:pt-[10vh]",
            role: "dialog",
            "aria-modal": "true",
            "aria-label": "Capture",
            "data-testid": "composer",
            onclick: move |_| on_close.call(()),
            onkeydown: move |event: KeyboardEvent| {
                if event.key() == Key::Named(NamedKey::Escape) {
                    on_close.call(());
                }
            },
            div {
                class: "flex h-full w-full flex-col overflow-hidden bg-popover text-foreground md:h-auto md:max-h-[80vh] md:max-w-2xl md:rounded-2xl md:border md:border-border md:shadow-2xl",
                onclick: move |event| event.stop_propagation(),
                header { class: "flex shrink-0 items-center gap-1 pb-1 pl-2 pr-3 pt-[max(0.5rem,env(safe-area-inset-top))] md:px-4 md:pt-3",
                    KindSwitch { kind, on_pick: move |kind| picked.set(Some(kind)) }
                    div { class: "hidden flex-1 md:block" }
                    if !blank {
                        button {
                            r#type: "button",
                            class: "hidden size-11 items-center justify-center rounded-full text-foreground/70 active:opacity-60 md:flex md:size-8 md:text-muted-foreground md:hover:bg-accent md:hover:text-foreground",
                            aria_label: "Clear",
                            title: "Clear",
                            onmousedown: move |event| event.prevent_default(),
                            onclick: move |_| clear.call(()),
                            Eraser { size: 20 }
                        }
                    }
                    button {
                        r#type: "button",
                        class: "order-first flex size-11 items-center justify-center rounded-full text-foreground/70 active:opacity-60 md:order-none md:size-8 md:text-muted-foreground md:hover:bg-accent md:hover:text-foreground",
                        aria_label: "Close",
                        title: "Close",
                        onclick: move |_| on_close.call(()),
                        X { size: 22 }
                    }
                    // Up here on a phone, clear of what is offered over the keys.
                    button {
                        r#type: "button",
                        class: "flex size-10 shrink-0 items-center justify-center rounded-full bg-primary text-primary-foreground transition-transform active:scale-95 disabled:bg-foreground/10 disabled:text-foreground/40 md:hidden",
                        aria_label: "{kind.verb()}",
                        disabled: blank,
                        onmousedown: move |event| event.prevent_default(),
                        onclick: move |_| submit.call(()),
                        ArrowUp { size: 22 }
                    }
                }
                div { class: "flex min-h-0 flex-1 flex-col overflow-y-auto px-5 pb-3 md:px-4",
                    Field { words, names: names.clone(), read: reading.chips(kind, &names.projects), on_submit: submit, on_close }
                    Read {
                        chips: reading.chips(kind, &names.projects),
                        assumed: reading.assumed(kind),
                        words,
                    }
                }
                Bar {
                    kind,
                    blank,
                    said: Said::of(&reading, &words.text.read()),
                    words,
                    more,
                    on_clear: move |()| clear.call(()),
                    on_process: process,
                    on_start: move |()| start.call(()),
                    on_submit: move |()| submit.call(()),
                }
            }
        }
    }
}

/// What the words become, and the other things they could be.
#[component]
fn KindSwitch(kind: Kind, on_pick: EventHandler<Kind>) -> Element {
    rsx! {
        div {
            class: "flex flex-1 justify-center md:flex-none md:rounded-full md:bg-foreground/[0.07] md:p-0.5",
            role: "radiogroup",
            "aria-label": "What it becomes",
            "data-testid": "composer-kind",
            for one in Kind::ALL {
                button {
                    key: "{one.name()}",
                    r#type: "button",
                    role: "radio",
                    "aria-checked": if one == kind { "true" } else { "false" },
                    class: if one == kind { "tap h-11 px-3 text-[17px] font-semibold text-foreground md:h-7 md:rounded-full md:bg-primary md:text-[13px] md:text-primary-foreground" } else { "tap h-11 px-3 text-[17px] font-medium text-foreground/45 hover:text-foreground md:h-7 md:text-[13px] md:text-muted-foreground" },
                    // The keyboard stays up: focus does not leave the words.
                    onmousedown: move |event| event.prevent_default(),
                    onclick: move |_| on_pick.call(one),
                    "{one.name()}"
                }
            }
        }
    }
}

/// Where the words are typed, with the names a mark can be finished with.
///
/// It redraws only when the code writes the words: on a phone each keystroke
/// goes out to the app and back, and writing back what was typed would put
/// the caret at the end and drop letters typed meanwhile.
#[component]
fn Field(words: Words, names: Rc<Names>, read: Vec<Chip>, on_submit: Callback<()>, on_close: EventHandler<()>) -> Element {
    let device = use_device();
    let mut at = use_signal(|| None::<usize>);
    let mut dismissed = use_signal(|| false);
    let offered = use_memo(move || {
        if dismissed() {
            Vec::new()
        } else {
            names.offers(landing::asking(&words.text.read()))
        }
    });
    let _ = (words.written)();

    let pick = {
        let device = device.clone();
        use_callback(move |offer: Offer| {
            let finished = landing::answered(&words.text.peek(), &offer);
            words.write(&device, finished);
            at.set(None);
        })
    };
    let on_input = {
        let device = device.clone();
        move |event: FormEvent| {
            words.typed(&device, event.value());
            at.set(None);
            dismissed.set(false);
        }
    };
    let on_key = move |event: KeyboardEvent| {
        if event.is_composing() {
            return;
        }
        let offers = offered.peek().clone();
        let chosen = landing::chosen(*at.peek(), &offers);
        let command = event.modifiers().ctrl() || event.modifiers().meta();
        match event.key() {
            Key::Named(NamedKey::ArrowDown) if !offers.is_empty() => {
                event.prevent_default();
                at.set(landing::stepped(chosen, 1, offers.len()));
            }
            Key::Named(NamedKey::ArrowUp) if !offers.is_empty() => {
                event.prevent_default();
                at.set(landing::stepped(chosen, -1, offers.len()));
            }
            Key::Named(NamedKey::Enter | NamedKey::Tab) if chosen.is_some() && !command => {
                event.prevent_default();
                if let Some(offer) = chosen.and_then(|at| offers.get(at)) {
                    pick.call(offer.clone());
                }
            }
            Key::Named(NamedKey::Enter) if submits(&words.text.peek(), command, event.modifiers().shift()) => {
                event.prevent_default();
                on_submit.call(());
            }
            Key::Named(NamedKey::Escape) => {
                event.prevent_default();
                event.stop_propagation();
                if offers.is_empty() {
                    on_close.call(());
                } else {
                    dismissed.set(true);
                }
            }
            _ => {}
        }
    };
    rsx! {
        div {
          div { class: "relative",
            textarea {
                id: "composer-words",
                class: "block w-full resize-none bg-transparent outline-none [field-sizing:content] placeholder:text-muted-foreground md:min-h-16 {WORDS}",
                rows: "2",
                placeholder: "What is on your mind?",
                aria_label: "What is on your mind?",
                "autocapitalize": "sentences",
                "enterkeyhint": "send",
                value: "{words.text.peek()}",
                onmounted: move |mounted: Event<MountedData>| {
                    spawn(async move {
                        let _ = mounted.data().set_focus(true).await;
                    });
                },
                oninput: on_input,
                onkeydown: on_key,
            }
            Marks { words, read }
          }
            Offered { offered, at, on_pick: pick }
        }
    }
}

/// How the words are set, in the field and in what is laid over it: line for
/// line the same.
const WORDS: &str =
    "whitespace-pre-wrap break-words pt-2 text-[26px] font-semibold leading-[1.3] tracking-tight md:text-[18px] md:leading-7";

/// What was read, in colour over the words where they stand. Only that is
/// drawn: the words themselves are the field's, so typing never waits.
#[component]
fn Marks(words: Words, read: Vec<Chip>) -> Element {
    let text = words.text.read();
    rsx! {
        div { class: "pointer-events-none absolute inset-0 text-transparent {WORDS}", "aria-hidden": "true",
            for (at , (part , marked)) in landing::marked(&text, &read).into_iter().enumerate() {
                span { key: "{at}", class: if marked { "text-lilac" }, "{part}" }
            }
        }
    }
}

/// Whether Enter makes the thing: in the one line, yes, and Shift goes to
/// the next line; once there are notes under it Enter is a new line and
/// Ctrl or Cmd with it makes the thing.
fn submits(words: &str, command: bool, shift: bool) -> bool {
    command || (!shift && !words.contains('\n'))
}

/// The names a mark can be finished with, under the words.
#[component]
fn Offered(offered: Memo<Vec<Offer>>, at: Signal<Option<usize>>, on_pick: Callback<Offer>) -> Element {
    let offers = offered.read().clone();
    if offers.is_empty() {
        return rsx! {};
    }
    let chosen = landing::chosen(at(), &offers);
    rsx! {
        div {
            class: "-mx-5 mt-1 flex flex-col border-t border-foreground/7 md:-mx-2 md:max-w-sm md:border-0",
            role: "listbox",
            "data-testid": "composer-names",
            for (index , offer) in offers.into_iter().enumerate() {
                button {
                    key: "{offer.name}",
                    r#type: "button",
                    role: "option",
                    "aria-selected": if Some(index) == chosen { "true" } else { "false" },
                    class: if Some(index) == chosen { "flex min-h-12 items-center gap-3 border-b border-foreground/7 bg-foreground/5 px-5 text-left text-[17px] md:min-h-8 md:gap-2 md:rounded-lg md:border-0 md:bg-accent md:px-3 md:text-[13px]" } else { "flex min-h-12 items-center gap-3 border-b border-foreground/7 px-5 text-left text-[17px] active:bg-foreground/5 md:min-h-8 md:gap-2 md:rounded-lg md:border-0 md:px-3 md:text-[13px] md:hover:bg-accent/60" },
                    onmousedown: move |event| event.prevent_default(),
                    onclick: {
                        let offer = offer.clone();
                        move |_| on_pick.call(offer.clone())
                    },
                    if offer.new {
                        FolderPlus { size: 15 }
                    }
                    span { class: "truncate", "{offer.name}" }
                    if offer.new {
                        span { class: "ml-auto shrink-0 text-sm text-foreground/45 md:text-xs", "New project" }
                    }
                }
            }
        }
    }
}

/// What was read in the words. A tap takes its words out.
#[component]
fn Read(chips: Vec<Chip>, assumed: Option<String>, words: Words) -> Element {
    let device = use_device();
    if chips.is_empty() && assumed.is_none() {
        return rsx! {};
    }
    rsx! {
        div { class: "-mr-5 flex flex-col pt-4 md:mr-0 md:flex-row md:flex-wrap md:gap-2 md:pt-3", "data-testid": "composer-read",
            for chip in chips {
                button {
                    key: "{chip.from}",
                    r#type: "button",
                    class: "tap flex min-h-12 max-w-full items-center gap-3 border-b border-foreground/7 pr-5 text-left text-[17px] active:bg-foreground/5 [&>svg]:shrink-0 [&>svg]:text-foreground/50 md:inline-flex md:h-7 md:min-h-0 md:gap-1.5 md:rounded-full md:border-0 md:bg-primary/15 md:pl-3 md:pr-2.5 md:text-[13px] md:font-medium md:text-primary md:hover:bg-primary/25 md:[&>svg]:text-current",
                    aria_label: "Leave out {chip.words}",
                    onmousedown: move |event| event.prevent_default(),
                    onclick: {
                        let device = device.clone();
                        move |_| {
                            let left = landing::without(&words.text.peek(), chip.from, chip.to);
                            words.write(&device, left);
                        }
                    },
                    {icon(chip.kind, chip.new)}
                    span { class: "min-w-0 flex-1 truncate", "{chip.words}" }
                    if chip.new {
                        span { class: "text-sm text-foreground/45 md:text-[11px] md:font-semibold md:text-current", "New" }
                    }
                    X { size: 15 }
                }
            }
            if let Some(assumed) = assumed {
                span { class: "flex min-h-12 items-center gap-3 text-[17px] text-foreground/45 md:inline-flex md:h-7 md:min-h-0 md:gap-1.5 md:rounded-full md:bg-foreground/[0.07] md:px-3 md:text-[13px] md:font-medium md:text-muted-foreground",
                    Clock { size: 17 }
                    "{assumed}"
                }
            }
        }
    }
}

fn icon(kind: PieceKind, new: bool) -> Element {
    match kind {
        PieceKind::Date => rsx! { CalendarDays { size: 17 } },
        PieceKind::Time => rsx! { Clock { size: 17 } },
        PieceKind::Length | PieceKind::Estimate => rsx! { Hourglass { size: 17 } },
        PieceKind::Repeat => rsx! { Repeat { size: 17 } },
        PieceKind::Tag => rsx! { Tag { size: 17 } },
        PieceKind::Context => rsx! { AtSign { size: 17 } },
        PieceKind::Project if new => rsx! { FolderPlus { size: 17 } },
        PieceKind::Project => rsx! { Folder { size: 17 } },
        PieceKind::Priority => rsx! { Flag { size: 17 } },
    }
}

/// What the words say already, so the bar offers only what they do not.
#[derive(Clone, Copy, PartialEq, Default)]
struct Said {
    day: bool,
    priority: bool,
    project: bool,
    notes: bool,
}

impl Said {
    fn of(reading: &Reading, words: &str) -> Said {
        Said {
            day: reading.draft.due.is_some(),
            priority: reading.draft.priority.is_some(),
            project: !reading.draft.projects.is_empty(),
            notes: words.trim_start().contains('\n'),
        }
    }
}

const QUICK: &str = "tap inline-flex h-11 min-w-11 shrink-0 items-center justify-center gap-1.5 whitespace-nowrap px-2.5 text-[16px] max-md:[&_svg]:size-[22px] text-foreground/70 active:opacity-60 disabled:opacity-40 md:h-8 md:rounded-lg md:px-2.5 md:text-[13px] md:font-medium md:text-muted-foreground md:hover:bg-accent md:hover:text-foreground";

/// The row under the words: what can still be said with one tap, the other
/// two places words can go, and the button that makes the thing. On a phone
/// it rides the keyboard and scrolls sideways.
#[component]
fn Bar(
    kind: Kind,
    blank: bool,
    said: Said,
    words: Words,
    more: Signal<bool>,
    on_clear: EventHandler<()>,
    on_process: EventHandler<()>,
    on_start: EventHandler<()>,
    on_submit: EventHandler<()>,
) -> Element {
    let device = use_device();
    let say = {
        let device = device.clone();
        use_callback(move |more: &'static str| {
            let words_now = landing::with_more(&words.text.peek(), more);
            words.write(&device, words_now);
        })
    };
    let begin = {
        let device = device.clone();
        use_callback(move |mark: char| {
            let words_now = landing::begun(&words.text.peek(), mark);
            words.write(&device, words_now);
        })
    };
    let notes = move |_: MouseEvent| {
        let line = words.text.peek().trim_end().to_string();
        words.write(&device, format!("{line}\n"));
    };
    let mut more = more;
    rsx! {
        div {
            class: "flex shrink-0 items-center gap-2 border-t border-foreground/7 py-1.5 px-2.5 pb-[max(0.375rem,env(safe-area-inset-bottom))] [.kb-open_&]:pb-1.5 md:px-3 md:py-2.5",
            // A press here leaves focus, and so the keyboard, where it is.
            onmousedown: move |event| event.prevent_default(),
            div {
                class: "flex h-12 min-w-0 flex-1 items-center gap-0.5 overflow-x-auto [scrollbar-width:none] md:h-auto md:flex-wrap md:overflow-visible [&::-webkit-scrollbar]:hidden",
                "data-testid": "composer-bar",
                if !said.day {
                    button { r#type: "button", class: QUICK, onclick: move |_| say.call("today"), CalendarDays { size: 15, class: "max-md:hidden" } "Today" }
                    button { r#type: "button", class: QUICK, onclick: move |_| say.call("tomorrow"), "Tomorrow" }
                }
                if kind != Kind::Event {
                    if !said.project {
                        button { r#type: "button", class: QUICK, aria_label: "Project", title: "Project", onclick: move |_| begin.call('+'), Folder { size: 15 } span { class: "max-md:hidden", "Project" } }
                    }
                    button { r#type: "button", class: QUICK, aria_label: "Tag", title: "Tag", onclick: move |_| begin.call('#'), Hash { size: 15 } span { class: "max-md:hidden", "Tag" } }
                    button { r#type: "button", class: QUICK, aria_label: "Place", title: "Place", onclick: move |_| begin.call('@'), AtSign { size: 15 } span { class: "max-md:hidden", "Place" } }
                    if !said.priority {
                        button { r#type: "button", class: QUICK, aria_label: "High", title: "High", onclick: move |_| say.call("!high"), Flag { size: 15 } span { class: "max-md:hidden", "High" } }
                    }
                }
                if !said.notes && !blank {
                    button { r#type: "button", class: QUICK, aria_label: "Notes", title: "Notes", onclick: notes, TextAlignStart { size: 15 } span { class: "max-md:hidden", "Notes" } }
                }
                if kind == Kind::Inbox {
                    button {
                        r#type: "button",
                        class: QUICK,
                        "data-testid": "composer-process",
                        disabled: blank,
                        onclick: move |_| on_process.call(()),
                        ArrowRight { size: 15 }
                        "Process now"
                    }
                }
                button {
                    r#type: "button",
                    class: QUICK,
                    "data-testid": "composer-timer",
                    aria_label: "Start timer",
                    title: "Start timer",
                    onclick: move |_| on_start.call(()),
                    Timer { size: 15 }
                    span { class: "max-md:hidden", "Start timer" }
                }
                button {
                    r#type: "button",
                    role: "switch",
                    "aria-checked": if more() { "true" } else { "false" },
                    class: if more() { "{QUICK} text-primary md:text-primary" } else { "{QUICK}" },
                    onclick: move |_| {
                        let on = !*more.peek();
                        more.set(on);
                    },
                    if more() {
                        Check { size: 15 }
                    }
                    "Create more"
                }
                if !blank {
                    button { r#type: "button", class: "{QUICK} md:hidden", aria_label: "Clear", onclick: move |_| on_clear.call(()), Eraser { size: 15 } }
                }
            }
            button {
                r#type: "button",
                class: "hidden h-9 shrink-0 items-center justify-center rounded-lg bg-primary px-3.5 text-[13px] font-semibold text-primary-foreground transition-transform hover:bg-primary/85 active:scale-95 disabled:opacity-40 md:flex",
                "data-testid": "composer-create",
                aria_label: "{kind.verb()}",
                disabled: blank,
                onclick: move |_| on_submit.call(()),
                "{kind.verb()}"
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use kit::KitProvider;

    use super::*;

    /// Tuesday 29 December 2026, 10:44 UTC.
    const NOW: Instant = Instant(1_798_541_040);

    fn services() -> InboxServices {
        InboxServices {
            captures: Arc::new(capture_fake::MemoryCaptures::new()),
            todos: Arc::new(todo_fake::MemoryTodos::new()),
            events: Arc::new(event_fake::MemoryEvents::new()),
            timers: Arc::new(timer_fake::MemoryTimers::new()),
            projects: Arc::new(project_fake::MemoryProjects::new()),
            me: Creator::new("user:me", "Me"),
        }
    }

    #[derive(Props, Clone, PartialEq)]
    struct Shown {
        services: InboxServices,
        words: String,
        device: Device,
    }

    fn surface(props: Shown) -> Element {
        rsx! {
            KitProvider { environment: Environment::fixed(NOW), device: props.device.clone(),
                Composer { services: props.services.clone(), words: props.words.clone(), on_close: |()| {} }
            }
        }
    }

    fn html(words: &str, device: Device) -> String {
        let props = Shown {
            services: services(),
            words: words.into(),
            device,
        };
        let mut dom = VirtualDom::new_with_props(surface, props);
        dom.rebuild_in_place();
        dioxus_ssr::render(&dom)
    }

    #[test]
    fn it_says_what_it_read_and_what_it_will_make() {
        let html = html("call the drummer tomorrow 3pm", Device::in_memory());
        for said in ["Leave out Tomorrow", "Leave out 3 PM", "Add to-do"] {
            assert!(html.contains(said), "{said}: {html}");
        }
        assert!(!html.contains("Process now"), "it is decided already");
    }

    #[test]
    fn words_not_sent_are_there_the_next_time() {
        let device = Device::in_memory();
        device.set(DRAFT, "the grey amp hums");
        assert!(html("", device.clone()).contains("the grey amp hums"));
        assert!(!html("ring Ana", device).contains("the grey amp hums"), "words given win");
    }

    #[test]
    fn what_was_made_can_be_taken_back_and_its_words_are_in_the_inbox() {
        let services = services();
        let environment = Environment::fixed(NOW);
        let words = "buy strings tomorrow [[Album]]";
        let (title, detail, undo) = make(&services, &environment, Kind::Todo, words).expect("made");
        assert_eq!((title, detail.as_deref()), ("To-do added", Some("buy strings \u{b7} Tomorrow")));
        let todos = services.todos.list();
        let todo = todos.iter().next().expect("a to-do");
        let project = services.projects.portfolio();
        assert_eq!(
            todo.project.as_ref(),
            project.list().first().map(|project| project.id()),
            "a new project is made"
        );
        undo.expect("an undo").run();
        assert!(services.todos.list().is_empty());
        let captures = services.captures.list();
        assert_eq!(captures.len(), 1);
    }

    #[test]
    fn enter_makes_it_and_goes_to_the_next_line_only_in_notes() {
        assert!(submits("call Ana", false, false));
        assert!(!submits("call Ana", false, true), "Shift+Enter is a new line");
        assert!(!submits("call Ana\nabout", false, false), "notes have lines");
        assert!(submits("call Ana\nabout", true, false));
    }
}
