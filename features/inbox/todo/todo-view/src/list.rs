//! The list as it is drawn: sections that fold and count, the band over what
//! is late, and one row per to-do. A row is its own component and its props
//! are only what it reads, so one changed to-do redraws one row; what it asks
//! for goes through [`Hands`], in context.

use std::{cell::Cell, rc::Rc};

use dioxus::prelude::*;
use kit::{
    check::{CheckCircle, Edge},
    environment::{Environment, use_environment},
};
use lucide_dioxus::{ChevronRight, CornerDownRight, Ellipsis, Folder, Hash, Hourglass, Play, Repeat, Square, Timer as TimerIcon};
use time::Date;
use todo::{Priority, Status, TodoId};

use crate::{
    board::{Act, priority_pill, priority_word},
    menu::{MenuAt, Page},
    remember::Folds,
    rows::{RowData, Section, cut, facts, group_key, subtasks_key},
};

/// What a row, a card or a heading can ask the screen for.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Hands {
    /// Do this to that to-do.
    pub act: Callback<(TodoId, Act)>,
    /// The menu that is open.
    pub menu: Signal<Option<MenuAt>>,
    pub folds: Signal<Folds>,
    /// Fold or open what is kept under a key; the flag is how it starts.
    pub fold: Callback<(String, bool)>,
    /// Give them all this day.
    pub all_due: Callback<(Vec<TodoId>, Option<Date>)>,
}

/// How long a finger rests on a to-do before its menu opens.
const HOLD_MILLIS: u64 = 450;

/// A long press on one to-do. Not a signal: nothing is drawn from it.
#[derive(Clone, Default)]
pub(crate) struct Hold {
    /// Counts presses, so an old wait knows it is over.
    press: Rc<Cell<u64>>,
    held: Rc<Cell<bool>>,
}

impl Hold {
    /// A finger came down: `opened` runs if it is still there in a while.
    pub fn down(&self, environment: &Environment, opened: impl FnOnce() + 'static) {
        self.held.set(false);
        let mine = self.press.get() + 1;
        self.press.set(mine);
        let (hold, environment) = (self.clone(), environment.clone());
        spawn(async move {
            environment.sleep_millis(HOLD_MILLIS).await;
            if hold.press.get() == mine {
                hold.held.set(true);
                opened();
            }
        });
    }

    /// The finger left, or began to scroll.
    pub fn up(&self) {
        self.press.set(self.press.get() + 1);
    }

    /// A mouse came down: whatever a finger held before is over, though its
    /// click never came.
    pub fn forget(&self) {
        self.held.set(false);
    }

    /// Whether the click that ends a press belongs to the hold, and is no
    /// tap. Said once.
    pub fn swallows(&self) -> bool {
        self.held.replace(false)
    }

    /// Whether the menu of this press is open already.
    pub fn is_held(&self) -> bool {
        self.held.get()
    }
}

/// The long press of the to-do a component draws.
pub(crate) fn use_hold() -> Hold {
    use_hook(Hold::default)
}

/// The circle's edge for a priority.
pub(crate) fn edge(priority: Priority) -> Edge {
    match priority {
        Priority::Critical => Edge::Critical,
        Priority::High => Edge::High,
        Priority::Low => Edge::Low,
        Priority::None | Priority::Normal => Edge::Plain,
    }
}

/// A heading that folds what is under it.
#[component]
fn Heading(label: String, count: usize, open: bool, #[props(default)] small: bool, on_fold: EventHandler<()>) -> Element {
    let turn = if open { "rotate-90" } else { "" };
    let look = if small {
        "min-h-11 text-[15px] font-medium text-foreground/70 md:min-h-8 md:pl-3 md:text-[13px] md:text-foreground/80"
    } else {
        "min-h-11 text-[15px] font-semibold text-foreground/50 md:min-h-9 md:text-xs md:uppercase md:tracking-wider md:text-muted-foreground"
    };
    rsx! {
        h2 { class: "flex",
            button {
                r#type: "button",
                class: "flex min-w-0 flex-1 items-center gap-2 px-5 text-left transition-colors active:opacity-60 md:gap-1.5 md:rounded-md md:px-2 md:hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring {look}",
                aria_expanded: "{open}",
                onclick: move |_| on_fold.call(()),
                span { class: "hidden w-[22px] shrink-0 justify-center transition-transform duration-150 md:flex {turn}", ChevronRight { size: 14 } }
                span { class: "min-w-0 truncate", "{label}" }
                span { class: "shrink-0 font-medium tabular-nums text-foreground/35 md:rounded-full md:bg-muted md:px-2 md:py-0.5 md:text-xs md:normal-case md:leading-none md:tracking-normal md:text-muted-foreground",
                    "{count}"
                }
                // Folded: a phone shows it only then.
                if !open {
                    span { class: "ml-auto text-foreground/35 md:hidden", ChevronRight { size: 18 } }
                }
            }
        }
    }
}

/// One section of the list. `late` are the late ones in it, for the band.
#[component]
pub(crate) fn SectionView(section: Section, late: Vec<TodoId>) -> Element {
    let hands = use_context::<Hands>();
    let page = section.kind.page();
    let mut limit = use_signal(|| page);
    let folds = hands.folds.read();
    let key = group_key(section.kind, None);
    let at_first = section.open_at_first;
    let open = folds.is_open(&key, at_first);
    let (groups, left) = if open { cut(&section, &folds, limit()) } else { (Vec::new(), 0) };
    let groups: Vec<_> = groups
        .into_iter()
        .map(|group| {
            let key = group_key(section.kind, group.heading.as_deref());
            let open = folds.is_open(&key, true);
            let rows: Vec<(RowData, Option<bool>)> = group
                .rows
                .into_iter()
                .map(|row| {
                    let folded = row.nested.then(|| !folds.is_open(&subtasks_key(&row.id), true));
                    (row, folded)
                })
                .collect();
            (key, group.heading, group.count, open, rows)
        })
        .collect();
    let more = left.min(page);
    rsx! {
        section { class: "flex flex-col", "data-section": "{section.kind.label()}",
            Heading {
                label: section.kind.label(),
                count: section.count,
                open,
                on_fold: move |()| hands.fold.call((key.clone(), at_first)),
            }
            if open && !late.is_empty() {
                LateBand { late }
            }
            for (key, heading, count, open, rows) in groups {
                div { key: "{key}", class: "flex flex-col",
                    if let Some(heading) = heading {
                        Heading {
                            label: heading,
                            count,
                            open,
                            small: true,
                            on_fold: move |()| hands.fold.call((key.clone(), true)),
                        }
                    }
                    for (row, folded) in rows {
                        TodoRow { key: "{row.id}", row, folded }
                    }
                }
            }
            if left > 0 {
                button {
                    r#type: "button",
                    class: "flex min-h-[54px] items-center self-start pl-14 pr-5 text-[15px] font-medium text-foreground/50 transition-colors active:opacity-60 md:mt-1 md:rounded-lg md:px-3 md:text-[13px] md:text-muted-foreground md:hover:bg-accent md:hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring md:min-h-8",
                    onclick: move |_| limit += page,
                    "Show {more} more"
                }
            }
        }
    }
}

/// Over Today when something is late: how many, and the two ways out.
#[component]
fn LateBand(late: Vec<TodoId>) -> Element {
    let hands = use_context::<Hands>();
    let environment = use_environment();
    let count = late.len();
    let days = [("All to today", 0), ("Tomorrow", 1)];
    rsx! {
        div { class: "flex flex-wrap items-center gap-x-5 pl-5 pr-5 text-[15px] md:mx-2 md:mb-1 md:gap-x-2 md:gap-y-1 md:rounded-lg md:bg-rose-500/10 md:py-1 md:pl-3 md:pr-1 md:text-[13px]",
            span { class: "mr-auto font-medium tabular-nums text-rose-400", "{count} overdue" }
            for (word, ahead) in days {
                button {
                    key: "{word}",
                    r#type: "button",
                    class: "flex min-h-11 items-center font-medium text-foreground transition-colors active:opacity-60 md:rounded-md md:px-2.5 md:hover:bg-foreground/10 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring md:min-h-8",
                    onclick: {
                        let (late, environment) = (late.clone(), environment.clone());
                        move |_| hands.all_due.call((late.clone(), environment.today().plus_days(ahead)))
                    },
                    "{word}"
                }
            }
        }
    }
}

const CHIP: &str = "inline-flex min-w-0 max-w-[14rem] items-center gap-1 rounded-full px-2 py-0.5 text-xs leading-4";

/// What a to-do says besides its title, as small marks: how late, when,
/// where, how long. `folded` is there when its subtasks are right under it,
/// and then their count folds them.
#[component]
pub(crate) fn Marks(row: RowData, #[props(default)] folded: Option<bool>) -> Element {
    let hands = use_context::<Hands>();
    let urgent = !matches!(row.priority, Priority::None | Priority::Normal);
    let finished = row.status.is_terminal();
    let tags: Vec<String> = row.tags.iter().take(3).cloned().collect();
    let more_tags = row.tags.len().saturating_sub(tags.len());
    let subtasks = row.subtasks.map(|(done, all)| format!("{done}/{all}"));
    let id = row.id.clone();
    rsx! {
        if let Some(late) = row.late.clone() {
            span { class: "shrink-0 text-xs font-semibold leading-5 tabular-nums text-rose-400", "{late}" }
        }
        if let Some((label, tone)) = row.due.clone().filter(|_| row.late.is_none()) {
            span { class: "{CHIP} shrink-0 {tone}", "{label}" }
        }
        if urgent && !finished {
            span { class: "{CHIP} shrink-0 {priority_pill(row.priority)}", "{priority_word(row.priority)}" }
        }
        if row.status == Status::Cancelled {
            span { class: "{CHIP} shrink-0 bg-muted text-muted-foreground", "Won't do" }
        }
        if let Some(waiting) = row.waiting.clone() {
            span { class: "{CHIP} bg-amber-500/15 text-amber-400",
                Hourglass { size: 11 }
                span { class: "truncate", "{waiting}" }
            }
        }
        if let Some(project) = row.project.clone() {
            span { class: "{CHIP} bg-primary/10 text-foreground/85",
                span { class: "shrink-0 text-primary", Hash { size: 11 } }
                span { class: "truncate", "{project}" }
            }
        }
        if let Some(parent) = row.parent.clone() {
            span { class: "{CHIP} bg-muted text-muted-foreground",
                CornerDownRight { size: 11 }
                span { class: "truncate", "{parent}" }
            }
        }
        for tag in tags {
            span { key: "#{tag}", class: "{CHIP} bg-muted text-muted-foreground", span { class: "truncate", "#{tag}" } }
        }
        if more_tags > 0 {
            span { class: "shrink-0 text-xs text-muted-foreground", "+{more_tags}" }
        }
        for context in row.contexts.clone() {
            span { key: "@{context}", class: "{CHIP} bg-muted text-muted-foreground", span { class: "truncate", "@{context}" } }
        }
        if let Some(estimate) = row.estimate.clone() {
            span { class: "inline-flex shrink-0 items-center gap-1 text-xs tabular-nums text-muted-foreground",
                TimerIcon { size: 11 }
                "{estimate}"
            }
        }
        if row.repeats {
            span { class: "shrink-0 text-muted-foreground", title: "Repeats", Repeat { size: 12 } }
        }
        if let Some(subtasks) = subtasks {
            if let Some(folded) = folded {
                button {
                    r#type: "button",
                    class: "tap inline-flex shrink-0 items-center gap-0.5 rounded-full bg-muted py-0.5 pl-1 pr-2 text-xs leading-4 tabular-nums text-muted-foreground transition-colors hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring",
                    aria_expanded: "{!folded}",
                    aria_label: "Subtasks, {subtasks} done",
                    onclick: move |event| {
                        event.stop_propagation();
                        hands.fold.call((subtasks_key(&id), true));
                    },
                    span { class: if folded { "transition-transform duration-150" } else { "rotate-90 transition-transform duration-150" }, ChevronRight { size: 12 } }
                    "{subtasks}"
                }
            } else {
                span { class: "shrink-0 text-xs tabular-nums text-muted-foreground", title: "Subtasks done", "{subtasks}" }
            }
        }
    }
}

/// One to-do of the list. The row opens it, the circle finishes it, and a
/// long press or a right click opens its menu.
/// What a phone says under a title, on a row and on a card: one plain line,
/// where a desk has its marks.
#[component]
pub(crate) fn FactsLine(row: RowData) -> Element {
    let facts = facts(&row);
    if facts.is_empty() {
        return rsx! {};
    }
    rsx! {
        span { class: "truncate text-[14px] leading-5 tabular-nums text-foreground/45 md:hidden",
            for (at , (word , warns)) in facts.into_iter().enumerate() {
                span { key: "{at}",
                    if at > 0 {
                        " · "
                    }
                    span { class: if warns { "text-rose-400" }, "{word}" }
                }
            }
        }
    }
}

#[component]
pub(crate) fn TodoRow(row: RowData, folded: Option<bool>) -> Element {
    let hands = use_context::<Hands>();
    let environment = use_environment();
    let hold = use_hold();
    let mut menu = hands.menu;
    let done = row.status.is_terminal();
    let place = match row.depth {
        0 => "pl-5 md:pl-2",
        1 => "pl-[3.5rem] md:ml-[19px] md:rounded-l-none md:border-l md:border-border/60 md:pl-3",
        _ => "pl-[5.75rem] md:ml-[42px] md:rounded-l-none md:border-l md:border-border/60 md:pl-3",
    };
    let strike = if done {
        "text-muted-foreground line-through"
    } else {
        "text-foreground"
    };
    let clock_look = if row.moving {
        "text-sky-400"
    } else {
        "text-muted-foreground opacity-0 group-focus-within:opacity-100 group-hover:opacity-100"
    };
    let id = row.id.clone();
    let open_menu = use_callback({
        let id = row.id.clone();
        move |(page, at): (Page, Option<(f64, f64)>)| menu.set(Some(MenuAt { id: id.clone(), page, at }))
    });
    rsx! {
        div {
            class: "group flex min-h-[54px] cursor-pointer select-none items-center gap-3.5 transition-colors [-webkit-touch-callout:none] active:bg-foreground/5 md:items-start md:gap-3 md:rounded-lg md:pr-2 md:hover:bg-accent/30 md:active:bg-foreground/[0.04] has-[[data-row-focus]:focus-visible]:bg-accent/50 md:min-h-9 md:py-[7px] {place}",
            "data-todo-row": "{row.id}",
            onclick: {
                let (hold, id) = (hold.clone(), id.clone());
                move |_| {
                    if !hold.swallows() {
                        hands.act.call((id.clone(), Act::Open));
                    }
                }
            },
            oncontextmenu: {
                let hold = hold.clone();
                move |event| {
                    event.prevent_default();
                    if !hold.is_held() {
                        let at = event.client_coordinates();
                        open_menu.call((Page::Main, MenuAt::place(at.x, at.y)));
                    }
                }
            },
            onpointerdown: {
                let (hold, environment) = (hold.clone(), environment.clone());
                move |event: PointerEvent| {
                    if matches!(event.pointer_type().as_str(), "touch" | "pen") {
                        hold.down(&environment, move || open_menu.call((Page::Main, None)));
                    } else {
                        hold.forget();
                    }
                }
            },
            onpointerup: {
                let hold = hold.clone();
                move |_| hold.up()
            },
            onpointercancel: {
                let hold = hold.clone();
                move |_| hold.up()
            },
            CheckCircle {
                label: if done { "Reopen {row.title}" } else { "Complete {row.title}" },
                done,
                running: row.moving,
                edge: edge(row.priority),
                on_click: {
                    let (hold, id) = (hold.clone(), id.clone());
                    move |()| {
                        if !hold.swallows() {
                            hands.act.call((id.clone(), Act::Toggle));
                        }
                    }
                },
            }
            div { class: "flex min-h-[54px] min-w-0 flex-1 flex-col justify-center border-b border-foreground/7 py-2 pr-5 md:min-h-0 md:justify-start md:gap-1.5 md:border-0 md:p-0 lg:flex-row lg:items-center lg:gap-3",
                button {
                    r#type: "button",
                    "data-row-focus": "true",
                    class: "min-w-0 rounded-sm text-left focus-visible:outline-none",
                    span { class: "line-clamp-1 break-words text-[17px] leading-[22px] md:line-clamp-2 md:text-[14px] {strike}", "{row.title}" }
                }
                FactsLine { row: row.clone() }
                div { class: "hidden min-w-0 flex-wrap items-center gap-x-1.5 gap-y-1 empty:hidden md:flex lg:ml-auto lg:max-w-[60%] lg:shrink-0 lg:justify-end",
                    Marks { row: row.clone(), folded }
                    if row.unsorted {
                        button {
                            r#type: "button",
                            class: "tap inline-flex shrink-0 items-center gap-1 rounded-full border border-dashed border-border px-2 py-0.5 text-xs leading-4 text-muted-foreground transition-colors hover:border-solid hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring",
                            onclick: move |event| {
                                event.stop_propagation();
                                let at = event.client_coordinates();
                                open_menu.call((Page::Projects, MenuAt::place(at.x, at.y)));
                            },
                            Folder { size: 11 }
                            "Project"
                        }
                    }
                }
            }
            if let Some(folded) = folded {
                button {
                    r#type: "button",
                    class: "-ml-3.5 flex size-11 shrink-0 items-center justify-center text-foreground/35 active:opacity-60 md:hidden",
                    aria_expanded: "{!folded}",
                    aria_label: "Subtasks",
                    onclick: {
                        let id = id.clone();
                        move |event: MouseEvent| {
                            event.stop_propagation();
                            hands.fold.call((subtasks_key(&id), true));
                        }
                    },
                    span { class: if folded { "transition-transform duration-150" } else { "rotate-90 transition-transform duration-150" }, ChevronRight { size: 18 } }
                }
            }
            if row.unsorted {
                button {
                    r#type: "button",
                    class: "-ml-3.5 flex size-11 shrink-0 items-center justify-center text-foreground/45 active:opacity-60 md:hidden",
                    aria_label: "Choose a project",
                    onclick: move |event| {
                        event.stop_propagation();
                        open_menu.call((Page::Projects, None));
                    },
                    Folder { size: 20 }
                }
            }
            // A finger has the long press; nothing it can't see is under it.
            div { class: "-my-[3px] flex shrink-0 items-center gap-0.5 pointer-coarse:hidden",
                if !done {
                    button {
                        r#type: "button",
                        class: "flex size-7 items-center justify-center rounded-md transition hover:bg-accent hover:text-foreground focus-visible:opacity-100 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring {clock_look}",
                        aria_label: if row.moving { "Stop the clock" } else { "Start the clock" },
                        title: if row.moving { "Stop the clock" } else { "Start the clock" },
                        onclick: {
                            let id = id.clone();
                            move |event| {
                                event.stop_propagation();
                                hands.act.call((id.clone(), Act::Track));
                            }
                        },
                        if row.moving {
                            Square { size: 13 }
                        } else {
                            Play { size: 14 }
                        }
                    }
                }
                MenuButton { on_open: move |at| open_menu.call((Page::Main, at)) }
            }
        }
    }
}

/// The "..." of a row, there on hover or when the row has the keyboard.
#[component]
fn MenuButton(on_open: EventHandler<Option<(f64, f64)>>) -> Element {
    rsx! {
        button {
            r#type: "button",
            class: "flex size-7 items-center justify-center rounded-md text-muted-foreground opacity-0 transition hover:bg-accent hover:text-foreground focus-visible:opacity-100 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring group-focus-within:opacity-100 group-hover:opacity-100",
            aria_label: "More",
            aria_haspopup: "menu",
            title: "More",
            onclick: move |event| {
                event.stop_propagation();
                let at = event.client_coordinates();
                on_open.call(MenuAt::place(at.x, at.y));
            },
            Ellipsis { size: 16 }
        }
    }
}

/// A list with nothing in it to draw: `words` say which kind of nothing.
#[component]
pub(crate) fn Nothing(words: String) -> Element {
    rsx! {
        p { class: "py-20 text-center text-[15px] text-muted-foreground", "{words}" }
    }
}

/// What the Relevant chip holds back, at the foot, with the way to see it.
#[component]
pub(crate) fn HeldBack(words: String, on_show: EventHandler<()>) -> Element {
    rsx! {
        div { class: "flex flex-wrap items-center gap-x-1 px-5 text-[14px] text-foreground/45 md:px-2 md:text-[13px] md:text-muted-foreground",
            span { "{words}" }
            button {
                r#type: "button",
                class: "tap rounded-md px-2 py-1.5 font-medium text-foreground hover:bg-accent focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring",
                onclick: move |_| on_show.call(()),
                "Show them"
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hold_swallows_only_its_own_click() {
        let hold = Hold::default();
        assert!(!hold.swallows(), "a tap is a tap");
        hold.held.set(true);
        assert!(hold.is_held() && hold.swallows());
        assert!(!hold.swallows(), "the next tap is a tap again");
        hold.held.set(true);
        hold.forget();
        assert!(!hold.swallows(), "nor does it take a click that came long after");
    }

    #[test]
    fn what_matters_has_an_edge_of_its_own() {
        assert_eq!(edge(Priority::Normal), Edge::Plain);
        assert_eq!(edge(Priority::Critical), Edge::Critical);
    }
}
