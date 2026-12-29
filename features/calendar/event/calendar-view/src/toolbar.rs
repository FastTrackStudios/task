//! What stands above every view: which days are shown, how to get to others,
//! and the way to a new event. A phone has the page title every screen has,
//! with the views in its menu and the week under it; a desk has one row of
//! controls. Both only say what was asked for, as the keys do.

use dioxus::prelude::*;
use kit::{
    format::{date_short, weekday_short},
    section_header::{SectionHeader, SectionMenuDivider, SectionMenuItem},
};
use lucide_dioxus::{CalendarCheck, CalendarDays, ChevronLeft, ChevronRight, Columns3, ListTodo, Plus, Square};
use time::Date;

use crate::{
    grid::week_of,
    plan::{Command, View},
    words::{phone_title, range_title, weekday_letter},
};

/// The top of the calendar on a phone.
#[component]
pub fn PhoneBar(
    view: View,
    anchor: Date,
    today: Date,
    /// The days of this week with something on them, for their dots.
    busy: Vec<Date>,
    on_command: EventHandler<Command>,
    on_day: EventHandler<Date>,
) -> Element {
    rsx! {
        div { class: "shrink-0 md:hidden",
            SectionHeader {
                title: phone_title(view, anchor, today),
                action: Some(rsx! {
                    Plus { size: 20 }
                }),
                action_label: "New event",
                on_action: move |()| on_command.call(Command::New),
                SectionMenuItem {
                    label: "Go to today",
                    icon: rsx! {
                        CalendarCheck { size: 18 }
                    },
                    on_click: move |()| on_command.call(Command::Today),
                }
                SectionMenuDivider {}
                for option in View::ALL {
                    SectionMenuItem {
                        key: "{option.key()}",
                        label: option.label(),
                        icon: icon(option, 18),
                        note: (option == view).then(|| "\u{2713}".to_string()),
                        on_click: move |()| on_command.call(Command::See(option)),
                    }
                }
            }
            // The week and the month name their own days.
            if matches!(view, View::Planner | View::Day) {
                WeekStrip { anchor, today, busy, on_day }
            }
        }
    }
}

fn icon(view: View, size: usize) -> Element {
    match view {
        View::Planner => rsx! {
            ListTodo { size }
        },
        View::Day => rsx! {
            Square { size }
        },
        View::Week => rsx! {
            Columns3 { size }
        },
        View::Month => rsx! {
            CalendarDays { size }
        },
    }
}

/// The week in reach of a thumb: a tap goes to a day, a swipe to the next
/// week or the one before.
#[component]
fn WeekStrip(anchor: Date, today: Date, busy: Vec<Date>, on_day: EventHandler<Date>) -> Element {
    rsx! {
        div { "data-swipe": "week", class: "grid touch-pan-y grid-cols-7 border-b border-border/50 px-2 pb-1",
            for day in week_of(anchor) {
                button {
                    key: "{day}",
                    r#type: "button",
                    class: "flex min-h-14 touch-pan-y flex-col items-center gap-0.5 pt-0.5",
                    aria_label: "{weekday_short(day.weekday())} {date_short(day)}",
                    aria_pressed: if day == anchor { "true" } else { "false" },
                    "aria-current": if day == today { "date" },
                    onclick: move |_| on_day.call(day),
                    span { class: if day == today { "text-[11px] font-semibold uppercase text-primary" } else { "text-[11px] font-medium uppercase text-muted-foreground" },
                        "{weekday_letter(day.weekday())}"
                    }
                    span { class: number(day == anchor, day == today), "{day.day()}" }
                    span { class: if busy.contains(&day) && day != anchor { "size-1 rounded-full bg-muted-foreground/60" } else { "size-1" } }
                }
            }
        }
    }
}

fn number(picked: bool, today: bool) -> &'static str {
    match (picked, today) {
        (true, _) => {
            "flex size-9 items-center justify-center rounded-full bg-primary text-[17px] font-semibold tabular-nums text-primary-foreground"
        }
        (false, true) => "flex size-9 items-center justify-center rounded-full text-[17px] font-semibold tabular-nums text-primary",
        (false, false) => "flex size-9 items-center justify-center rounded-full text-[17px] tabular-nums text-foreground",
    }
}

/// The top of the calendar from a tablet up: one row, whatever the width.
#[component]
pub fn DeskBar(view: View, anchor: Date, on_command: EventHandler<Command>) -> Element {
    rsx! {
        div { class: "hidden h-14 shrink-0 items-center gap-2 border-b border-border/70 px-4 md:flex",
            button {
                r#type: "button",
                class: "h-9 shrink-0 rounded-lg border border-border px-3 text-sm font-medium text-foreground transition-colors hover:bg-accent/60 [@media(pointer:coarse)]:h-11",
                title: "Today (t)",
                onclick: move |_| on_command.call(Command::Today),
                "Today"
            }
            div { class: "flex shrink-0 items-center",
                Turn { label: "Previous", by: -1, on_command,
                    ChevronLeft { size: 18 }
                }
                Turn { label: "Next", by: 1, on_command,
                    ChevronRight { size: 18 }
                }
            }
            h1 { class: "min-w-0 flex-1 truncate text-lg font-semibold tracking-[-0.01em] text-foreground", "{range_title(view, anchor)}" }
            div { class: "flex shrink-0 items-center gap-0.5 rounded-lg bg-muted/50 p-0.5", role: "group", aria_label: "View",
                for (at , option) in View::ALL.into_iter().enumerate() {
                    button {
                        key: "{option.key()}",
                        r#type: "button",
                        class: if option == view { "h-8 rounded-md bg-background px-3 text-[13px] font-medium text-foreground shadow-sm [@media(pointer:coarse)]:h-10" } else { "h-8 rounded-md px-3 text-[13px] text-muted-foreground transition-colors hover:text-foreground [@media(pointer:coarse)]:h-10" },
                        aria_pressed: if option == view { "true" } else { "false" },
                        title: "{option.label()} ({at + 1})",
                        onclick: move |_| on_command.call(Command::See(option)),
                        "{option.label()}"
                    }
                }
            }
            button {
                r#type: "button",
                class: "flex h-9 shrink-0 items-center gap-1.5 rounded-lg bg-primary px-2.5 text-sm font-medium text-primary-foreground transition-colors hover:bg-primary/85 lg:px-3 [@media(pointer:coarse)]:h-11",
                title: "New event (n)",
                aria_label: "New event",
                onclick: move |_| on_command.call(Command::New),
                Plus { size: 16 }
                span { class: "hidden lg:inline", "New event" }
            }
        }
    }
}

#[component]
fn Turn(label: String, by: i64, on_command: EventHandler<Command>, children: Element) -> Element {
    rsx! {
        button {
            r#type: "button",
            class: "flex size-9 items-center justify-center rounded-lg text-muted-foreground transition-colors hover:bg-accent/60 hover:text-foreground [@media(pointer:coarse)]:size-11",
            aria_label: "{label}",
            title: "{label}",
            onclick: move |_| on_command.call(Command::Page(by)),
            {children}
        }
    }
}
