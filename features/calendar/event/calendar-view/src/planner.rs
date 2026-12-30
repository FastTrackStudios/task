//! One day, read top to bottom: what is on it, the free time between, and
//! where now is. Tapping something opens it; tapping free time makes an
//! event there.

use dioxus::prelude::*;
use kit::{
    format::{clock12, duration_short},
    loaded::{Loaded, use_loaded},
    states::LoadingState,
};
use lucide_dioxus::Plus;
use time::Date;

use crate::{
    grid::{DayPlan, Slot, plan_day},
    item::{Item, Moment},
    look::stripe,
    plan::gap_event,
};

/// The planner's `day`.
#[component]
pub fn Planner(
    items: Vec<Item>,
    day: Date,
    now: Moment,
    on_open: EventHandler<Item>,
    /// Free time was tapped: an event from one minute of the day to another.
    on_gap: EventHandler<(i64, i64)>,
    /// A new event, wherever the calendar thinks best.
    on_new: EventHandler<()>,
) -> Element {
    let loading = use_loaded() == Loaded::Loading;
    let minute = (now.date == day).then_some(now.minute);
    // A day gone by is all past; one to come has none.
    let over = |end: u16| now.date > day || minute.is_some_and(|now| end <= now);
    let plan = plan_day(day, minute, &items);
    let find = |key: &str| items.iter().find(|item| item.key == key).cloned();
    let bars: Vec<Item> = plan.all_day.iter().filter_map(|key| find(key)).collect();
    let rows: Vec<(Slot, Option<Item>)> = plan
        .timeline
        .iter()
        .map(|slot| {
            let item = match slot {
                Slot::Item { key, .. } => find(key),
                _ => None,
            };
            (slot.clone(), item)
        })
        .collect();
    // Now is marked once, however many things are on.
    let first_on = rows
        .iter()
        .position(|(slot, _)| matches!(slot, Slot::Item { start, end, .. } if DayPlan::now_within(minute, *start, *end).is_some()));
    let empty = bars.is_empty() && !rows.iter().any(|(_, item)| item.is_some());
    rsx! {
        div {
            "data-scroller": "true",
            "data-swipe": "page",
            class: "min-h-0 flex-1 touch-pan-y overflow-y-auto overflow-x-hidden overscroll-contain",
            div { class: "mx-auto flex min-h-full w-full max-w-2xl flex-col px-5 pt-3 pb-[calc(var(--bar)+1rem)] sm:px-6 md:pt-6 md:pb-10",
                if empty && loading {
                    LoadingState {}
                } else if empty {
                    div { class: "flex flex-1 flex-col items-center justify-center gap-5 pb-10 text-center",
                        p { class: "text-[17px] font-medium text-foreground", "Nothing planned" }
                        button {
                            r#type: "button",
                            class: "inline-flex min-h-11 items-center gap-2 rounded-full bg-foreground/[0.08] px-5 text-[15px] font-semibold text-foreground transition-transform duration-150 hover:bg-foreground/[0.12] active:scale-95",
                            onclick: move |_| on_new.call(()),
                            Plus { size: 18 }
                            "New event"
                        }
                    }
                } else {
                    p { class: "px-1 pb-2 text-[13px] tabular-nums text-muted-foreground",
                        "{duration_short(plan.planned)} planned"
                        if plan.free > 0 {
                            " · {duration_short(plan.free)} free"
                        }
                    }
                    if !bars.is_empty() {
                        div { class: "flex flex-col pb-2 md:flex-row md:flex-wrap md:gap-2",
                            for item in bars {
                                WholeDay { key: "{item.key}", item, on_open }
                            }
                        }
                    }
                    for (at , (slot , item)) in rows.into_iter().enumerate() {
                        match (slot, item) {
                            (Slot::Item { start, end, .. }, Some(item)) => rsx! {
                                Row { key: "{at}-{item.key}", item, start, end, now: minute.filter(|_| first_on == Some(at)), past: over(end), on_open }
                            },
                            (Slot::Free { start, end }, _) => rsx! {
                                Free { key: "{at}-free", start, end, past: over(end), on_tap: move |()| on_gap.call(gap_event(start, end, minute)) }
                            },
                            (Slot::Now(minute), _) => rsx! {
                                div { key: "{at}-now", "data-testid": "now", class: "flex items-center gap-3 py-1",
                                    span { class: "w-16 shrink-0 text-right text-[12px] font-semibold tabular-nums text-rose-400", "{clock12(minute)}" }
                                    span { class: "-ml-0.5 size-2 shrink-0 rounded-full bg-rose-400" }
                                    span { class: "-ml-3 h-px flex-1 bg-rose-400/60" }
                                }
                            },
                            // Taken away between the plan and the row: nothing to draw.
                            (Slot::Item { .. }, None) => rsx! {},
                        }
                    }
                }
            }
        }
    }
}

/// Something on the day for all of it.
#[component]
fn WholeDay(item: Item, on_open: EventHandler<Item>) -> Element {
    rsx! {
        button {
            r#type: "button",
            class: "flex min-h-11 max-w-full items-center gap-3 text-[17px] text-foreground active:opacity-60 md:min-h-8 md:gap-2 md:rounded-full md:bg-foreground/[0.07] md:px-3 md:text-[13px] md:text-foreground/90 md:transition-colors md:hover:bg-foreground/[0.11] md:active:bg-foreground/[0.14] md:active:opacity-100",
            onclick: {
                let item = item.clone();
                move |_| on_open.call(item.clone())
            },
            span { class: "h-6 w-[3px] shrink-0 rounded-full md:size-2 {stripe(item.color)}" }
            span { class: "min-w-0 truncate", "{item.title}" }
        }
    }
}

/// One thing on the day: when it starts and ends, its colour, its name, and
/// how long it is.
#[component]
fn Row(item: Item, start: u16, end: u16, now: Option<u16>, past: bool, on_open: EventHandler<Item>) -> Element {
    let across = DayPlan::now_within(now, start, end);
    let class = if across.is_some() {
        "relative flex min-h-32 w-full items-stretch gap-3 rounded-xl py-2 text-left transition-colors active:bg-foreground/5 md:bg-accent/50 md:pr-3 md:hover:bg-accent/70 md:active:bg-accent"
    } else if past {
        "relative flex min-h-11 w-full items-stretch gap-3 rounded-xl py-2 text-left opacity-50 transition-colors active:bg-foreground/5 md:pr-3 md:hover:bg-accent/40"
    } else {
        "relative flex min-h-11 w-full items-stretch gap-3 rounded-xl py-2 text-left transition-colors active:bg-foreground/5 md:pr-3 md:hover:bg-accent/40"
    };
    let times = if across.is_some() {
        "flex w-16 shrink-0 flex-col items-end justify-between"
    } else {
        "flex w-16 shrink-0 flex-col items-end"
    };
    rsx! {
        button {
            r#type: "button",
            "data-testid": "planner-row",
            class,
            onclick: {
                let item = item.clone();
                move |_| on_open.call(item.clone())
            },
            if let (Some(share), Some(now)) = (across, now) {
                NowAcross { minute: now, share }
            }
            span { class: times,
                span { class: "whitespace-nowrap text-[13px] font-medium tabular-nums text-foreground/85", "{clock12(start)}" }
                span { class: "whitespace-nowrap text-[12px] tabular-nums text-muted-foreground/80", "{clock12(end)}" }
            }
            span { class: "w-[3px] shrink-0 rounded-full md:w-1 {stripe(item.color)}" }
            span { class: "flex min-w-0 flex-1 flex-col",
                span { class: "line-clamp-2 break-words text-[17px] leading-6 text-foreground md:text-[16px]", "{item.title}" }
                if item.is_read_only() {
                    span { class: "text-[12px] text-muted-foreground", "read-only" }
                }
            }
            span { class: "shrink-0 pt-0.5 text-[13px] tabular-nums text-muted-foreground", "{duration_short(u32::from(end.saturating_sub(start)))}" }
        }
    }
}

/// Now, over the thing that is on. The row is drawn tall, with its name and
/// times at its top and bottom, and the line keeps to what is between them,
/// so it never strikes a word through.
#[component]
fn NowAcross(minute: u16, share: f32) -> Element {
    let top = 44.0 + share * 30.0;
    rsx! {
        span {
            "data-testid": "now",
            class: "pointer-events-none absolute inset-x-0 z-10 flex -translate-y-1/2 items-center gap-3",
            style: "top: {top}%",
            span { class: "w-16 shrink-0 text-right text-[12px] font-semibold tabular-nums text-rose-400", "{clock12(minute)}" }
            span { class: "-ml-0.5 size-2 shrink-0 rounded-full bg-rose-400" }
            span { class: "-ml-3 h-px flex-1 bg-rose-400/60" }
        }
    }
}

/// Free time: how much of it, and a tap away from being used.
#[component]
fn Free(start: u16, end: u16, past: bool, on_tap: EventHandler<()>) -> Element {
    rsx! {
        button {
            r#type: "button",
            "data-testid": "planner-free",
            class: if past { "group flex min-h-11 w-full items-center gap-3 rounded-xl pr-3 text-left opacity-40 transition-colors hover:bg-accent/40 active:bg-accent/50 md:min-h-9" } else { "group flex min-h-11 w-full items-center gap-3 rounded-xl pr-3 text-left transition-colors hover:bg-accent/40 active:bg-accent/50 md:min-h-9" },
            aria_label: "New event at {clock12(start)}",
            onclick: move |_| on_tap.call(()),
            span { class: "w-16 shrink-0" }
            span { class: "w-[3px] shrink-0 self-stretch border-l-2 border-dashed border-foreground/15 md:w-1" }
            span { class: "flex-1 text-[13px] tabular-nums text-muted-foreground", "{duration_short(u32::from(end - start))} free" }
            span { class: "text-muted-foreground/60 transition-colors group-hover:text-foreground", Plus { size: 16 } }
        }
    }
}
