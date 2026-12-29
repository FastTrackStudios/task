//! The entries, newest day first: a tap on one opens it, its Play starts the
//! same work again.

use dioxus::prelude::*;
use lucide_dioxus::{Play, Plus};
use timer::{EntryId, Timers as _};

use crate::{
    TimerServices,
    clock::Length,
    hands::use_hands,
    rows::{DayRows, EntryRow},
    sheet::Sheet,
};

/// A day's entries under its name and its total.
#[component]
pub(crate) fn DayGroup(services: TimerServices, day: DayRows, on_open: EventHandler<Sheet>) -> Element {
    let date = day.day;
    rsx! {
        section { class: "flex flex-col gap-1.5",
            div { class: "flex items-center gap-2 pl-4 pr-1",
                h2 { class: "text-[13px] font-medium text-muted-foreground", "{day.label}" }
                span { class: "text-[13px] tabular-nums text-foreground/80", Length { live: day.total } }
                span { class: "flex-1" }
                button {
                    r#type: "button",
                    class: "tap flex size-8 items-center justify-center rounded-full text-muted-foreground hover:bg-foreground/[0.07] hover:text-foreground active:scale-95",
                    "aria-label": "Log time, {day.label}",
                    title: "Log time, {day.label}",
                    onclick: move |_| on_open.call(Sheet::Log(date)),
                    Plus { size: 16 }
                }
            }
            div { class: "flex flex-col divide-y divide-border/60 overflow-hidden rounded-2xl border border-border/70 bg-card",
                for row in day.rows {
                    EntryLine { key: "{row.id}", services: services.clone(), row, on_open }
                }
            }
        }
    }
}

/// One entry: what it was over when it was, how long, and Play.
#[component]
fn EntryLine(services: TimerServices, row: EntryRow, on_open: EventHandler<Sheet>) -> Element {
    let hands = use_hands(&services);
    let (opened, again) = (EntryId(row.id.clone()), row.id.clone());
    let runs = row.length.since.is_some();
    let named = row.what.is_some();
    let what = row.what.unwrap_or_else(|| "No description".to_string());
    let name = if named {
        "w-full truncate text-[16px] text-foreground md:text-[15px]"
    } else {
        "w-full truncate text-[16px] text-muted-foreground md:text-[15px]"
    };
    rsx! {
        div { class: "flex min-h-[60px] items-center gap-1 pr-1.5 hover:bg-foreground/[0.03]",
            button {
                r#type: "button",
                class: "flex min-h-[60px] min-w-0 flex-1 items-center gap-3 py-2 pl-4 text-left active:bg-foreground/[0.04]",
                title: "{what}",
                onclick: move |_| {
                    if let Some(entry) = services.timers.get(opened.clone()) {
                        on_open.call(Sheet::Edit(entry));
                    }
                },
                span { class: "flex min-w-0 flex-1 flex-col",
                    span { class: name, "{what}" }
                    span { class: "flex w-full min-w-0 items-center gap-1.5 text-[13px] text-muted-foreground",
                        span { class: "shrink-0 tabular-nums", "{row.span}" }
                        if row.overlaps {
                            span { class: "shrink-0 text-amber-700 dark:text-amber-400", "overlaps" }
                        }
                        if let Some(under) = row.under {
                            span { class: "min-w-0 truncate", "· {under}" }
                        }
                    }
                }
                span { class: "shrink-0 text-[15px] tabular-nums text-foreground/90", Length { live: row.length } }
            }
            if runs {
                span { class: "flex size-11 shrink-0 items-center justify-center",
                    span { class: "size-2 animate-pulse rounded-full bg-sky-400" }
                }
            } else {
                button {
                    r#type: "button",
                    class: "flex size-11 shrink-0 items-center justify-center rounded-full text-muted-foreground hover:bg-sky-500/15 hover:text-sky-500 active:scale-95",
                    "aria-label": "Continue {what}",
                    title: "Continue",
                    onclick: move |_| hands.again(&again),
                    Play { size: 17 }
                }
            }
        }
    }
}
