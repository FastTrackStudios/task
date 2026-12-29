//! A month as whole weeks: every item a bar over its days, three rows of
//! them, and "+2 more" for the rest. A bar carried to another day moves by
//! that many days (`drag.js`, over the cells). A finger's tap means the day
//! wherever it lands, since a bar here is smaller than a fingertip.

use dioxus::prelude::*;
use kit::format::{clock12, date_short, weekday_short};
use time::Date;

use crate::{
    grid::{Chip, chips, left_out, month_weeks, week_of},
    item::Item,
    look::tone,
    plan::can_edit,
    words::weekday_letter,
};

/// How many rows of bars a week shows; a row has room for no more.
const ROWS: u8 = 3;

/// A month of `items`.
#[component]
pub fn Month(
    items: Vec<Item>,
    anchor: Date,
    today: Date,
    on_open: EventHandler<Item>,
    /// A day, or the count of what did not fit on it, was chosen.
    on_day: EventHandler<Date>,
    /// A mouse clicked an empty part of a day.
    on_new: EventHandler<Date>,
) -> Element {
    let weeks = month_weeks(anchor);
    rsx! {
        div { class: "flex min-h-0 flex-1 flex-col",
            div { class: "grid shrink-0 grid-cols-7 border-b border-border/70",
                for day in week_of(anchor) {
                    span {
                        key: "{day.weekday().number()}",
                        class: "py-1.5 text-center text-[11px] font-medium uppercase text-muted-foreground md:text-[13px] md:normal-case",
                        span { class: "md:hidden", "{weekday_letter(day.weekday())}" }
                        span { class: "hidden md:inline", "{weekday_short(day.weekday())}" }
                    }
                }
            }
            div {
                "data-scroller": "true",
                "data-swipe": "page",
                class: "min-h-0 flex-1 touch-pan-y overflow-y-auto overflow-x-hidden overscroll-contain scroll-pb-[calc(6.5rem+env(safe-area-inset-bottom,0px))] md:scroll-pb-0",
                div {
                    class: "grid min-h-full pb-[calc(6.5rem+env(safe-area-inset-bottom,0px))] md:pb-0",
                    style: "grid-template-rows: repeat({weeks.len()}, minmax(6.75rem, 1fr))",
                    for week in weeks.iter().copied() {
                        MonthWeek {
                            key: "{week}",
                            week,
                            month: anchor.month(),
                            today,
                            items: of_week(week, &items),
                            on_open,
                            on_day,
                            on_new,
                        }
                    }
                }
            }
        }
    }
}

/// The items of one week, so a change in another leaves it as it is drawn.
fn of_week(week: Date, items: &[Item]) -> Vec<Item> {
    let last = week.plus_days(6).unwrap_or(week);
    items
        .iter()
        .filter(|item| item.start.date <= last && item.last_day() >= week)
        .cloned()
        .collect()
}

#[component]
fn MonthWeek(
    week: Date,
    month: u8,
    today: Date,
    items: Vec<Item>,
    on_open: EventHandler<Item>,
    on_day: EventHandler<Date>,
    on_new: EventHandler<Date>,
) -> Element {
    let laid = chips(week, 7, &items);
    let more = left_out(&laid, ROWS, 7);
    let days = week_of(week);
    let shown: Vec<(Chip, Item)> = laid
        .into_iter()
        .filter(|bar| bar.track < ROWS)
        .filter_map(|bar| {
            let item = items.iter().find(|item| item.key == bar.key)?.clone();
            Some((bar, item))
        })
        .collect();
    rsx! {
        div { class: "relative grid grid-cols-7 border-b border-foreground/[0.08]",
            for day in days.iter().copied() {
                div {
                    key: "{day}",
                    "data-cell": "true",
                    "data-day": "{day}",
                    class: "relative min-w-0 border-l border-foreground/[0.06] transition-colors first:border-l-0 hover:bg-foreground/[0.03] data-[over]:bg-primary/20",
                    onclick: move |_| on_new.call(day),
                    // Under a finger the button is the whole day.
                    button {
                        r#type: "button",
                        class: "mx-auto mt-1 flex rounded-full md:mx-1 [@media(pointer:coarse)]:after:absolute [@media(pointer:coarse)]:after:inset-0",
                        aria_label: "{weekday_short(day.weekday())} {date_short(day)}",
                        "aria-current": if day == today { "date" },
                        onclick: move |event| {
                            event.stop_propagation();
                            on_day.call(day);
                        },
                        span { class: number(day == today, day.month() == month), "{day.day()}" }
                    }
                }
            }
            div { class: "pointer-events-none absolute inset-x-0 top-8 grid auto-rows-[1.25rem] grid-cols-7",
                for (bar , item) in shown {
                    MonthBar { key: "{bar.key}", bar, item, on_open }
                }
                for (at , day) in days.iter().copied().enumerate() {
                    if more[at] > 0 {
                        button {
                            key: "more-{day}",
                            r#type: "button",
                            class: "pointer-events-auto truncate px-1 text-left text-[10px] font-medium leading-4 text-muted-foreground hover:text-foreground md:px-1.5 md:text-[11px] [@media(pointer:coarse)]:pointer-events-none",
                            style: "grid-column: {at + 1}; grid-row: {ROWS + 1}",
                            aria_label: "{more[at]} more on {date_short(day)}",
                            onclick: move |_| on_day.call(day),
                            "+{more[at]}"
                            span { class: "hidden md:inline", " more" }
                        }
                    }
                }
            }
        }
    }
}

fn number(today: bool, inside: bool) -> &'static str {
    match (today, inside) {
        (true, _) => {
            "flex size-6 items-center justify-center rounded-full bg-primary text-[12px] font-semibold tabular-nums text-primary-foreground"
        }
        (false, true) => "flex size-6 items-center justify-center text-[12px] font-medium tabular-nums text-foreground",
        (false, false) => "flex size-6 items-center justify-center text-[12px] tabular-nums text-muted-foreground/50",
    }
}

#[component]
fn MonthBar(bar: Chip, item: Item, on_open: EventHandler<Item>) -> Element {
    let (left, right) = (
        if bar.continues_left { "" } else { "rounded-l" },
        if bar.continues_right { "" } else { "rounded-r" },
    );
    rsx! {
        button {
            r#type: "button",
            "data-bar": "true",
            "data-key": "{item.key}",
            "data-readonly": if !can_edit(&item) { "true" },
            class: "pointer-events-auto mx-px my-px flex min-w-0 cursor-pointer items-center gap-1 overflow-hidden border-l-2 px-1 text-left text-[10px] font-semibold leading-4 md:mx-0.5 md:border-l-[3px] md:px-1.5 md:text-[11px] [@media(pointer:coarse)]:pointer-events-none {left} {right} {tone(item.color)}",
            style: "grid-column: {bar.start_col + 1} / span {bar.span}; grid-row: {bar.track + 1}",
            title: "{item.title}",
            onclick: {
                let item = item.clone();
                move |event: MouseEvent| {
                    event.stop_propagation();
                    on_open.call(item.clone());
                }
            },
            if !item.is_bar() {
                span { class: "hidden shrink-0 font-normal tabular-nums text-white/80 lg:inline", "{clock12(item.start.minute)}" }
            }
            span { class: "min-w-0 truncate", "{item.title}" }
        }
    }
}
