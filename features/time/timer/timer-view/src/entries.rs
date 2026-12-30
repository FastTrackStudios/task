//! The entries, newest day first: a tap on one opens it, its Play starts the
//! same work again (on a phone that is in the sheet).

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

/// How much of a day a phone shows, where the words over the list say how far
/// back it goes. From a tablet up every day has its name and its rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OnPhone {
    /// It is before the days asked for.
    Nothing,
    /// Only today was asked for, so today needs no name.
    Rows,
    All,
}

/// A day's entries under its name and its total.
#[component]
pub(crate) fn DayGroup(services: TimerServices, day: DayRows, on_phone: OnPhone, on_open: EventHandler<Sheet>) -> Element {
    let date = day.day;
    let (group, head) = match on_phone {
        OnPhone::Nothing => ("hidden flex-col gap-1.5 md:flex", "flex items-center gap-2 pl-4 pr-1"),
        OnPhone::Rows => ("flex flex-col md:gap-1.5", "hidden items-center gap-2 pl-4 pr-1 md:flex"),
        OnPhone::All => (
            "flex flex-col md:gap-1.5",
            "flex items-center gap-2 px-5 pb-1 pt-5 md:py-0 md:pl-4 md:pr-1",
        ),
    };
    rsx! {
        section { class: group,
            div { class: head,
                h2 { class: "text-[15px] font-semibold text-foreground/50 md:text-[13px] md:font-medium md:text-muted-foreground", "{day.label}" }
                span { class: "text-[15px] font-medium tabular-nums text-foreground/35 md:text-[13px] md:font-normal md:text-foreground/80", Length { live: day.total } }
                span { class: "flex-1" }
                button {
                    r#type: "button",
                    class: "tap hidden size-8 items-center justify-center rounded-full text-muted-foreground hover:bg-foreground/[0.07] hover:text-foreground active:scale-95 md:flex",
                    "aria-label": "Log time, {day.label}",
                    title: "Log time, {day.label}",
                    onclick: move |_| on_open.call(Sheet::Log(date)),
                    Plus { size: 16 }
                }
            }
            div { class: "flex flex-col md:divide-y md:divide-border/60 md:overflow-hidden md:rounded-2xl md:border md:border-border/70 md:bg-card",
                for row in day.rows {
                    EntryLine { key: "{row.id}", services: services.clone(), row, on_open }
                }
            }
        }
    }
}

/// One entry: what it was over when it was, how long, and Play. On a phone
/// its project's colour leads it, and the whole row opens it.
#[component]
fn EntryLine(services: TimerServices, row: EntryRow, on_open: EventHandler<Sheet>) -> Element {
    let hands = use_hands(&services);
    let (opened, again) = (EntryId(row.id.clone()), row.id.clone());
    let named = row.what.is_some();
    let what = row.what.unwrap_or_else(|| "No description".to_string());
    let name = if named {
        "w-full truncate text-[17px] leading-[22px] text-foreground md:text-[15px] md:leading-normal"
    } else {
        "w-full truncate text-[17px] leading-[22px] text-muted-foreground md:text-[15px] md:leading-normal"
    };
    rsx! {
        div { class: "flex items-center md:min-h-[60px] md:gap-1 md:pr-1.5 md:hover:bg-foreground/[0.03]",
            button {
                r#type: "button",
                class: "flex min-w-0 flex-1 items-center gap-3.5 pl-5 text-left active:bg-foreground/5 md:min-h-[60px] md:gap-3 md:py-2 md:pl-4 md:active:bg-foreground/[0.04]",
                title: "{what}",
                onclick: move |_| {
                    if let Some(entry) = services.timers.get(opened.clone()) {
                        on_open.call(Sheet::Edit(entry));
                    }
                },
                span { class: "h-[30px] w-[3px] shrink-0 rounded-full md:hidden {row.bar}" }
                span { class: "flex min-h-[54px] min-w-0 flex-1 items-center gap-3 border-b border-foreground/7 py-[7px] pr-5 md:min-h-0 md:border-0 md:p-0",
                    span { class: "flex min-w-0 flex-1 flex-col",
                        span { class: name, "{what}" }
                        span { class: "flex w-full min-w-0 items-center gap-1 text-[14px] leading-5 text-foreground/45 md:gap-1.5 md:text-[13px] md:leading-normal md:text-muted-foreground",
                            span { class: "shrink-0 tabular-nums", "{row.span}" }
                            if row.overlaps {
                                span { class: "shrink-0 text-amber-700 dark:text-amber-400", "overlaps" }
                            }
                            if let Some(under) = row.under {
                                span { class: "min-w-0 truncate", "· {under}" }
                            }
                        }
                    }
                    span { class: "shrink-0 text-[17px] font-medium tabular-nums text-foreground md:text-[15px] md:font-normal md:text-foreground/90",
                        Length { live: row.length }
                    }
                }
            }
            if row.runs {
                span { class: "hidden size-11 shrink-0 items-center justify-center md:flex",
                    span { class: "size-2 animate-pulse rounded-full bg-sky-400" }
                }
            } else {
                button {
                    r#type: "button",
                    class: "hidden size-11 shrink-0 items-center justify-center rounded-full text-muted-foreground hover:bg-sky-500/15 hover:text-sky-500 active:scale-95 md:flex",
                    "aria-label": "Continue {what}",
                    title: "Continue",
                    onclick: move |_| hands.again(&again),
                    Play { size: 17 }
                }
            }
        }
    }
}
