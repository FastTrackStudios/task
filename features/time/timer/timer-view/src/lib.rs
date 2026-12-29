//! The timer: start (on words, a to-do or a project), pause, switch and
//! stop; the entries by day, each to open, change, delete or continue; past
//! time logged for any day; where the week went; and the focus view, one big
//! clock.
//!
//! Ported from old Task's `timer.rs` and `timer_focus.rs` (PARITY
//! `ui.timer.*`). A timer is running or it is not (`timer`'s contract), so a
//! pause is a stop this device remembers: the entry is there, and Resume
//! starts its work again.
//!
//! What a gesture means and what a typed time says is [`plan`], what the
//! start line finds is [`find`], and what is drawn is [`rows`]: plain
//! functions. The components draw that and send actions through the service.
//!
//! The screen is computed when something changed, and once a minute for the
//! day that begins; the clocks and the totals the running entry adds to tick
//! by themselves, each as small as its text.
//!
//! **Handed in:** [`TimerServices`], and `kit::KitProvider` above it.

mod clock;
mod entries;
pub mod find;
mod focus;
mod hands;
pub mod plan;
mod report;
pub mod rows;
mod sheet;
mod start;

use std::{cell::RefCell, rc::Rc};

use dioxus::prelude::*;
use kit::{
    Environment,
    device::use_device,
    environment::{use_environment, use_minute},
    loaded::{Loaded, use_loaded},
    section_header::{SectionHeader, SectionMenuItem},
    signals::{same_handle, set_if_changed, use_feed},
    states::LoadingState,
};
use lucide_dioxus::{Maximize2, Plus, Timer};
use project::{Portfolio, Projects as _, ProjectsRef};
use timer::{EntryId, TimerLog, Timers as _, TimersRef};
use todo::{TodoList, Todos as _, TodosRef};

use clock::Length;
use entries::DayGroup;
use focus::Focus;
use hands::{PausedEntry, paused_on};
use plan::Live;
use report::Report;
use rows::{Ask, Shown, Stores, shown};
use sheet::{Sheet, TimerSheet};
use start::{PausedCard, RunningCard, StartLine};

/// How many entries show at first, and how many more each "Show more" adds.
const PAGE: usize = 40;

/// What the timer reads and writes, handed in by the app.
#[derive(Clone)]
pub struct TimerServices {
    pub timers: TimersRef,
    /// To name what an entry was for, to start on one, and to find its
    /// project for the report.
    pub todos: TodosRef,
    pub projects: ProjectsRef,
}

impl PartialEq for TimerServices {
    fn eq(&self, other: &TimerServices) -> bool {
        same_handle(&self.timers, &other.timers) && same_handle(&self.todos, &other.todos) && same_handle(&self.projects, &other.projects)
    }
}

/// The stores as last heard, for the lists that open over the screen.
#[derive(Clone)]
pub(crate) struct Held(pub Rc<RefCell<Stores>>);

/// Which screen of the timer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Timer,
    Focus,
}

/// What a screen too narrow for both shows under the clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Part {
    #[default]
    Entries,
    Report,
}

/// What the person asked to see.
#[derive(Clone, Copy)]
struct Asked {
    week: Signal<i64>,
    least: Signal<usize>,
    paused: Signal<Option<EntryId>>,
}

impl Asked {
    /// What it is, computing the screen again when it changes.
    fn followed(&self) -> Ask {
        let _ = (self.week.read(), self.least.read(), self.paused.read());
        self.now()
    }

    fn now(&self) -> Ask {
        Ask {
            back: *self.week.peek(),
            least: *self.least.peek(),
            paused: self.paused.peek().clone(),
        }
    }
}

fn look(held: &Held, ask: &Ask, environment: &Environment) -> Shown {
    shown(&held.0.borrow(), ask, environment)
}

/// The timer screen, or its focus view.
#[component]
pub fn TimerView(
    services: TimerServices,
    #[props(default)] mode: Mode,
    /// For an app that gives the focus view an address of its own: called
    /// when the person opens or leaves it, and `mode` says which one shows.
    /// Without it the screen changes over by itself, from `mode` on.
    #[props(default)]
    on_mode: Option<EventHandler<Mode>>,
) -> Element {
    let environment = use_environment();
    let device = use_device();
    let loaded = use_loaded();
    let minute = use_minute();
    let held = use_context_provider(|| {
        Held(Rc::new(RefCell::new(Stores {
            log: services.timers.log(),
            todos: services.todos.list(),
            portfolio: services.projects.portfolio(),
        })))
    });
    let paused = use_signal(|| paused_on(&device));
    use_context_provider(|| PausedEntry(paused));
    let mut week = use_signal(|| 0i64);
    let mut least = use_signal(|| PAGE);
    let asked = Asked { week, least, paused };
    let mut sheet = use_signal(|| None::<Sheet>);
    let mut part = use_signal(Part::default);
    let mut own_mode = use_signal(|| mode);

    let mut drawn = use_signal(|| look(&held, &asked.now(), &environment));
    let redraw = {
        let (held, environment) = (held.clone(), environment.clone());
        use_callback(move |ask: Ask| {
            let next = look(&held, &ask, &environment);
            set_if_changed(&mut drawn, next);
        })
    };
    // Asked for something else, or a new minute (which may be a new day).
    use_effect(move || {
        let _ = minute();
        redraw.call(asked.followed());
    });
    let heard = use_callback(move |()| redraw.call(asked.now()));
    let (source, stores) = (services.timers.clone(), held.0.clone());
    use_feed(
        move || source.changes(),
        move |log: TimerLog| {
            stores.borrow_mut().log = log;
            heard.call(());
        },
    );
    let (source, stores) = (services.todos.clone(), held.0.clone());
    use_feed(
        move || source.changes(),
        move |todos: TodoList| {
            stores.borrow_mut().todos = todos;
            heard.call(());
        },
    );
    let (source, stores) = (services.projects.clone(), held.0.clone());
    use_feed(
        move || source.changes(),
        move |portfolio: Portfolio| {
            stores.borrow_mut().portfolio = portfolio;
            heard.call(());
        },
    );

    let go = use_callback(move |next: Mode| match on_mode {
        Some(on_mode) => on_mode.call(next),
        None => own_mode.set(next),
    });
    let timers = services.timers.clone();
    let file = use_callback(move |()| {
        if let Some(entry) = timers.log().running() {
            sheet.set(Some(Sheet::File(entry)));
        }
    });

    let now = drawn.read().clone();
    let showing = if on_mode.is_some() { mode } else { own_mode() };
    let over = sheet().map(|open| {
        rsx! {
            TimerSheet { services: services.clone(), sheet: open, on_close: move |()| sheet.set(None) }
        }
    });
    if showing == Mode::Focus {
        return rsx! {
            Focus {
                services: services.clone(),
                running: now.running,
                paused: now.paused,
                today: now.today,
                on_file: file,
                on_close: move |()| go.call(Mode::Timer),
            }
            {over}
        };
    }

    let today = now.day;
    let empty = now.days.is_empty();
    let entries = *part.read() == Part::Entries;
    rsx! {
        div { class: if empty { "mx-auto flex w-full max-w-3xl flex-col pb-6 md:pt-5" } else { "mx-auto flex w-full max-w-3xl flex-col pb-6 md:pt-5 xl:max-w-6xl" },
            SectionHeader {
                title: "Timer",
                action: rsx! { Plus { size: 20 } },
                action_label: "Log past time",
                on_action: move |()| sheet.set(Some(Sheet::Log(today))),
                SectionMenuItem {
                    label: "Focus view",
                    icon: rsx! { Maximize2 { size: 18 } },
                    on_click: move |()| go.call(Mode::Focus),
                }
            }
            div { class: if empty { "flex flex-col gap-5 px-4 pt-2 md:px-5" } else { "flex flex-col gap-5 px-4 pt-2 md:px-5 xl:grid xl:grid-cols-[minmax(0,1fr)_22rem] xl:items-start xl:gap-6" },
                div { class: "flex min-w-0 flex-col gap-5",
                    if let Some(running) = now.running {
                        RunningCard {
                            services: services.clone(),
                            running,
                            on_file: file,
                            on_focus: move |()| go.call(Mode::Focus),
                        }
                    } else {
                        if let Some(paused) = now.paused {
                            PausedCard { services: services.clone(), paused }
                        }
                        StartLine { services: services.clone() }
                    }
                    if !empty {
                        div { class: "grid grid-cols-2 divide-x divide-border/60 rounded-2xl border border-border/70 bg-card",
                            Total { name: "Today", live: now.today }
                            Total { name: "This week", live: now.week }
                        }
                        div {
                            class: "flex rounded-full bg-foreground/[0.06] p-0.5 xl:hidden",
                            role: "tablist",
                            PartTab { name: "Entries", on: entries, on_pick: move |()| part.set(Part::Entries) }
                            PartTab { name: "Report", on: !entries, on_pick: move |()| part.set(Part::Report) }
                        }
                        div { class: if entries { "flex flex-col gap-5" } else { "hidden flex-col gap-5 xl:flex" },
                            for day in now.days {
                                DayGroup {
                                    key: "{day.day}",
                                    services: services.clone(),
                                    day,
                                    on_open: move |next: Sheet| sheet.set(Some(next)),
                                }
                            }
                            if now.older {
                                button {
                                    r#type: "button",
                                    class: "min-h-11 self-center rounded-full bg-foreground/[0.06] px-5 text-[15px] text-foreground/90 hover:bg-foreground/[0.1] active:scale-[0.98]",
                                    onclick: move |_| least += PAGE,
                                    "Show more"
                                }
                            }
                        }
                    } else if loaded == Loaded::Loading {
                        LoadingState {}
                    } else {
                        div { class: "flex flex-col items-center gap-3 px-6 py-16 text-center text-muted-foreground",
                            div { class: "flex size-14 items-center justify-center rounded-2xl bg-foreground/[0.06]",
                                Timer { size: 26 }
                            }
                            p { class: "text-[16px]", "No time logged yet" }
                        }
                    }
                }
                if !empty {
                    div { class: if entries { "hidden min-w-0 xl:block" } else { "min-w-0" },
                        Report {
                            report: now.report,
                            on_turn: move |weeks: i64| {
                                let back = (*week.peek() + weeks).max(0);
                                week.set(back);
                            },
                        }
                    }
                }
            }
        }
        {over}
    }
}

/// One of the two totals.
#[component]
fn Total(name: String, live: Live) -> Element {
    rsx! {
        div { class: "flex min-w-0 flex-col gap-0.5 px-4 py-3",
            span { class: "text-[13px] text-muted-foreground", "{name}" }
            span { class: "text-[22px] font-semibold leading-7 tabular-nums", Length { live } }
        }
    }
}

/// Entries or the report, where there is no room for both.
#[component]
fn PartTab(name: String, on: bool, on_pick: EventHandler<()>) -> Element {
    let look = if on {
        "min-h-11 flex-1 rounded-full bg-foreground/[0.1] text-[15px] font-medium text-foreground md:min-h-9"
    } else {
        "min-h-11 flex-1 rounded-full text-[15px] text-muted-foreground hover:text-foreground md:min-h-9"
    };
    rsx! {
        button {
            r#type: "button",
            class: look,
            role: "tab",
            "aria-selected": "{on}",
            onclick: move |_| on_pick.call(()),
            "{name}"
        }
    }
}

#[cfg(test)]
mod tests;
