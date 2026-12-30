//! One day or a week, drawn to the hour: the day names and what takes whole
//! days stay on top, the hours scroll under them, and the to-dos waiting for
//! a time are a row above. `drag.js` moves things over it; the data
//! attributes here are what it reads.
//!
//! Heights are shares of the day, so the page says once how tall an hour is
//! and everything else follows. A day's column is a component of its own that
//! hears nothing of the clock or of a drag: a minute that passes redraws the
//! line and not sixty events.

use dioxus::prelude::*;
use event::Color;
use kit::format::{clock12, date_short, duration_short, weekday_short};
use time::Date;

use crate::{
    ToPlace,
    grid::{Block, Chip, blocks, chips},
    item::{Item, Moment},
    look::{down, tone},
    plan::can_edit,
    tracked::Span,
    words::{time_range, weekday_letter},
};

/// How many rows of bars are over the grid before the rest are a count.
const ROWS: u8 = 3;

/// Nearer than this to the now line, in minutes, an hour's label would lie
/// under the clock on it.
const NEAR_NOW: u16 = 12;

/// The minute the grid opens at, and how far down the screen it is put: now a
/// third of the way down when today is on it, else six in the morning at the
/// top.
pub fn opens_at(days: &[Date], now: Moment) -> (u16, f32) {
    if days.contains(&now.date) {
        (now.minute, 1.0 / 3.0)
    } else {
        // A little before it, so the "6 AM" is whole.
        (6 * 60 - 10, 0.0)
    }
}

/// A block and what it is a block of.
#[derive(Debug, Clone, PartialEq)]
struct Drawn {
    item: Item,
    block: Block,
}

fn drawn_on(day: Date, items: &[Item]) -> Vec<Drawn> {
    blocks(day, items)
        .into_iter()
        .filter_map(|block| {
            let item = items.iter().find(|item| item.key == block.key)?.clone();
            Some(Drawn { item, block })
        })
        .collect()
}

/// The hours of `days`, with what is on them.
#[component]
pub fn TimeGrid(
    items: Vec<Item>,
    days: Vec<Date>,
    tray: Vec<ToPlace>,
    /// Tracked time, drawn as a strip down the edge of its day.
    spans: Vec<Span>,
    now: Moment,
    /// Written to when the grid should show its opening hour again.
    jump: Signal<u32>,
    on_open: EventHandler<Item>,
    /// A to-do of the tray was tapped.
    on_open_todo: EventHandler<String>,
    /// A day's name was tapped.
    on_day: EventHandler<Date>,
    /// The all-day row was double-clicked: an event that takes that day.
    on_new_day: EventHandler<Date>,
) -> Element {
    {
        let days = days.clone();
        use_effect(move || {
            let _ = jump();
            let eval = document::eval(include_str!("open.js"));
            let _ = eval.send(opens_at(&days, now));
        });
    }
    let bars: Vec<Item> = items.iter().filter(|item| item.is_bar()).cloned().collect();
    let shows_today = days.contains(&now.date);
    let one = days.len() == 1;
    rsx! {
        div { class: "flex min-h-0 flex-1 flex-col",
            Tray { tray, on_open: on_open_todo }
            div {
                "data-scroller": "true",
                "data-swipe": "page",
                class: "relative min-h-0 flex-1 touch-pan-y overflow-y-auto overflow-x-hidden overscroll-contain scroll-pb-[var(--bar)] [--rail:2.75rem] [container-type:size] md:scroll-pb-0 md:[--rail:3.5rem]",
                div { "data-head": "true", class: "sticky top-0 z-30 border-b border-border/70 bg-background",
                    // A phone's day is named by the strip and the title above it.
                    div { class: if one { "hidden md:flex" } else { "flex" },
                        div { class: "w-[var(--rail)] shrink-0" }
                        for day in days.iter().copied() {
                            DayName { key: "{day}", day, today: day == now.date, on_day }
                        }
                    }
                    WholeDays { bars, days: days.clone(), on_open, on_new_day }
                }
                div { class: "relative flex h-[calc(24*max(4rem,calc(100cqh/18)))] md:h-[calc(24*max(3.5rem,calc(100cqh/18)))]",
                    HourLines {}
                    HourRail { now: shows_today.then_some(now.minute) }
                    for day in days.iter().copied() {
                        DayColumn {
                            key: "{day}",
                            day,
                            // One day has no other to be told from.
                            tinted: day == now.date && !one,
                            drawn: drawn_on(day, &items),
                            spans: spans.iter().filter(|span| span.day == day).cloned().collect::<Vec<_>>(),
                            on_open,
                        }
                    }
                    if let Some(at) = days.iter().position(|day| *day == now.date) {
                        NowLine { minute: now.minute, column: at, of: days.len() }
                    }
                }
                // So the last hours come up from under the phone's tab bar.
                div { class: "h-[var(--bar)] md:h-0" }
            }
            Patterns {}
        }
    }
}

#[component]
fn DayName(day: Date, today: bool, on_day: EventHandler<Date>) -> Element {
    let weekday = day.weekday();
    rsx! {
        button {
            r#type: "button",
            class: "flex min-w-0 flex-1 flex-col items-center gap-0.5 py-1 md:h-10 md:flex-row md:justify-center md:gap-1.5 md:py-0 md:hover:bg-foreground/[0.04]",
            aria_label: "{weekday_short(weekday)} {date_short(day)}",
            "aria-current": if today { "date" },
            onclick: move |_| on_day.call(day),
            span { class: if today { "text-[11px] font-semibold uppercase text-lilac md:text-[13px] md:normal-case" } else { "text-[11px] font-medium uppercase text-muted-foreground md:text-[13px] md:normal-case" },
                span { class: "md:hidden", "{weekday_letter(weekday)}" }
                span { class: "hidden md:inline", "{weekday_short(weekday)}" }
            }
            span { class: if today { "flex size-7 items-center justify-center rounded-full bg-primary text-[15px] font-semibold tabular-nums text-primary-foreground max-md:bg-foreground/10 max-md:text-lilac" } else { "flex h-7 items-center justify-center text-[15px] font-medium tabular-nums text-foreground" },
                "{day.day()}"
            }
        }
    }
}

/// What takes whole days, as bars in the columns of their days. A few rows;
/// the count on the left opens the rest.
#[component]
fn WholeDays(bars: Vec<Item>, days: Vec<Date>, on_open: EventHandler<Item>, on_new_day: EventHandler<Date>) -> Element {
    let mut all = use_signal(|| false);
    let len = u8::try_from(days.len()).unwrap_or(1);
    let Some(first) = days.first().copied() else {
        return rsx! {};
    };
    let laid = chips(first, len, &bars);
    let tracks = laid.iter().map(|bar| bar.track + 1).max().unwrap_or(0);
    let rows = if all() { tracks } else { tracks.min(ROWS) };
    let hidden = laid.iter().filter(|bar| bar.track >= rows).count();
    let shown: Vec<(Chip, Item)> = laid
        .into_iter()
        .filter(|bar| bar.track < rows)
        .filter_map(|bar| {
            let item = bars.iter().find(|item| item.key == bar.key)?.clone();
            Some((bar, item))
        })
        .collect();
    let empty = shown.is_empty();
    rsx! {
        // With nothing on it, it is only somewhere to double-click: a desk's.
        div { class: if empty { "hidden border-t border-border/40 md:flex" } else { "flex border-t border-border/40" },
            div { class: "flex w-[var(--rail)] shrink-0 items-start justify-end pr-1.5 pt-1 text-[10px] text-muted-foreground",
                if tracks > ROWS {
                    button {
                        r#type: "button",
                        class: "tap rounded px-1 font-semibold text-foreground/80 hover:bg-foreground/10",
                        aria_expanded: "{all()}",
                        aria_label: if all() { "Show fewer all-day events" } else { "Show every all-day event" },
                        onclick: move |_| all.toggle(),
                        if hidden > 0 { "+{hidden}" } else { "less" }
                    }
                } else {
                    span { class: "hidden md:inline", "all-day" }
                }
            }
            div {
                class: "grid max-h-[40cqh] min-w-0 flex-1 auto-rows-[1.75rem] overflow-y-auto md:auto-rows-[1.5rem]",
                style: "grid-template-columns: repeat({days.len()}, minmax(0, 1fr))",
                for (at , day) in days.iter().copied().enumerate() {
                    div {
                        key: "{day}",
                        "data-cell": "true",
                        "data-day": "{day}",
                        class: "border-l border-border/40 data-[over]:bg-primary/20",
                        style: "grid-column: {at + 1}; grid-row: 1 / span {rows.max(1)}",
                        ondoubleclick: move |_| on_new_day.call(day),
                    }
                }
                for (bar , item) in shown {
                    Bar { key: "{bar.key}", bar, item, alone: days.len() == 1, on_open }
                }
            }
        }
    }
}

#[component]
fn Bar(bar: Chip, item: Item, alone: bool, on_open: EventHandler<Item>) -> Element {
    // One day on a phone has the whole width: a line of words, not a block.
    let plain = if alone {
        "max-md:bg-transparent! max-md:pl-2.5 max-md:text-[15px] max-md:font-normal"
    } else {
        ""
    };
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
            class: "mx-0.5 my-px min-w-0 cursor-pointer touch-pan-y truncate border-l-[3px] px-1.5 text-left text-[12px] font-semibold {left} {right} {tone(item.color)} {plain}",
            style: "grid-column: {bar.start_col + 1} / span {bar.span}; grid-row: {bar.track + 1}",
            title: "{item.title}",
            onclick: {
                let item = item.clone();
                move |_| on_open.call(item.clone())
            },
            "{item.title}"
        }
    }
}

/// The rules across the days, one an hour. They never change.
#[component]
fn HourLines() -> Element {
    rsx! {
        for hour in 1..24u16 {
            div {
                key: "{hour}",
                class: "pointer-events-none absolute left-[var(--rail)] right-0 border-t border-foreground/[0.07]",
                style: "top: {down(hour * 60)}%",
            }
        }
    }
}

/// The hours down the side, and the clock where now is.
#[component]
fn HourRail(now: Option<u16>) -> Element {
    rsx! {
        div { class: "pointer-events-none relative w-[var(--rail)] shrink-0 select-none",
            for hour in (1..24u16).filter(|hour| now.is_none_or(|now| now.abs_diff(hour * 60) >= NEAR_NOW)) {
                span {
                    key: "{hour}",
                    class: "absolute right-1.5 -translate-y-1/2 whitespace-nowrap text-[10px] tabular-nums text-muted-foreground md:right-2 md:text-[11px]",
                    style: "top: {down(hour * 60)}%",
                    "{clock12(hour * 60)}"
                }
            }
            if let Some(now) = now {
                span {
                    "data-testid": "now",
                    class: "absolute right-1 z-20 -translate-y-1/2 whitespace-nowrap rounded bg-background px-1 text-[10px] font-semibold leading-4 tabular-nums text-rose-400 md:bg-rose-500 md:text-white",
                    style: "top: {down(now)}%",
                    // The AM or PM would not fit, and is not in doubt.
                    {clock12(now).split(' ').next().unwrap_or_default().to_string()}
                }
            }
        }
    }
}

/// Now, across the grid: faint over the week, bold with a dot on today. It
/// lies behind the blocks, so it never strikes a name through.
#[component]
fn NowLine(minute: u16, column: usize, of: usize) -> Element {
    rsx! {
        div {
            class: "pointer-events-none absolute left-[var(--rail)] right-0 h-0",
            style: "top: {down(minute)}%",
            div { class: "absolute inset-x-0 -top-px h-px bg-rose-500/35" }
            div {
                class: "absolute -top-px h-0.5 bg-rose-500",
                style: "left: calc({column} * 100% / {of}); width: calc(100% / {of})",
            }
            // Over the blocks: it stands on the day's left edge, not on words.
            span {
                class: "absolute -top-[5px] z-20 -ml-1 size-2 rounded-full bg-rose-500",
                style: "left: calc({column} * 100% / {of})",
            }
        }
    }
}

#[component]
fn DayColumn(day: Date, tinted: bool, drawn: Vec<Drawn>, spans: Vec<Span>, on_open: EventHandler<Item>) -> Element {
    rsx! {
        div {
            "data-column": "true",
            "data-day": "{day}",
            class: if tinted { "relative min-w-0 flex-1 touch-pan-y border-l border-foreground/[0.07] bg-primary/[0.05]" } else { "relative min-w-0 flex-1 touch-pan-y border-l border-foreground/[0.07]" },
            for Drawn { item , block } in drawn {
                EventBlock { key: "{item.key}", day, item, block, on_open }
            }
            for (at , span) in spans.into_iter().enumerate() {
                div {
                    key: "tracked-{at}",
                    "data-testid": "tracked",
                    class: if span.running { "pointer-events-none absolute right-0 z-10 w-[3px] animate-pulse rounded-full bg-rose-400" } else { "pointer-events-none absolute right-0 z-10 w-[3px] rounded-full bg-rose-400/70" },
                    style: "top: {down(span.start)}%; height: {down(span.end - span.start)}%",
                    aria_label: "{span.label}, tracked {time_range(span.start, span.end)}",
                    role: "img",
                }
            }
        }
    }
}

/// How a block uses the room its length gives it: a quarter hour is one
/// line, under fifty minutes is a title, longer has its time under it. Its
/// width decides the rest (the `@` classes): three at once in a phone's week
/// are only their colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Room {
    Line,
    Title,
    Full,
}

fn room(minutes: u16) -> Room {
    match minutes {
        0..=24 => Room::Line,
        25..=49 => Room::Title,
        _ => Room::Full,
    }
}

#[component]
fn EventBlock(day: Date, item: Item, block: Block, on_open: EventHandler<Item>) -> Element {
    let midnight = Moment::new(day, 0);
    // From this day's midnight, however far outside the day it goes.
    let (start, end) = (item.start.minutes_after(midnight), item.end.minutes_after(midnight));
    let editable = can_edit(&item);
    let room = room(block.height);
    let shape = match room {
        Room::Line => "flex-row items-center gap-1.5 px-1 @[6rem]:px-1.5",
        Room::Title => "flex-col justify-start px-1 py-0.5 @[6rem]:px-1.5",
        Room::Full => "flex-col justify-start gap-0.5 px-1 py-1 @[6rem]:px-1.5",
    };
    let title = match room {
        Room::Line => "hidden min-w-0 truncate text-[10px] font-semibold leading-none @[1.75rem]:block @[6rem]:text-[11px]",
        Room::Title => "hidden truncate text-[11px] font-semibold leading-[1.3] @[1.75rem]:block @[6rem]:text-[13px]",
        Room::Full => "hidden shrink break-words text-[11px] font-semibold leading-[1.3] @[1.75rem]:line-clamp-3 @[6rem]:text-[13px]",
    };
    let held = if item.is_draft() {
        "opacity-80 outline-dashed outline-1 outline-foreground/60"
    } else if editable {
        "cursor-grab"
    } else {
        "cursor-pointer"
    };
    let time = time_range(item.start.minute, item.end.minute);
    rsx! {
        button {
            r#type: "button",
            "data-key": "{item.key}",
            "data-start": "{start}",
            "data-end": "{end}",
            "data-readonly": if !editable { "true" },
            class: "absolute z-[1] flex touch-pan-y overflow-hidden rounded-md border-l-[3px] text-left shadow-sm transition-colors [container-type:inline-size] {held} {tone(item.color)}",
            style: "top: calc({down(block.top)}% + 1px); height: calc({down(block.height)}% - 2px); left: calc({block.column} * 100% / {block.cluster} + 2px); width: calc(100% / {block.cluster} - 4px)",
            aria_label: "{item.title}, {time}",
            onclick: {
                let item = item.clone();
                move |_| {
                    if !item.is_draft() {
                        on_open.call(item.clone());
                    }
                }
            },
            span { class: "flex min-h-0 min-w-0 flex-1 {shape}",
                span { "data-part": "title", class: "{title}", "{item.title}" }
                match room {
                    Room::Line => rsx! {
                        span { "data-part": "time", class: "hidden shrink-0 truncate text-[11px] leading-none tabular-nums text-white/80 @[10rem]:block", "{time}" }
                    },
                    Room::Title => rsx! {},
                    Room::Full => rsx! {
                        span { "data-part": "time", class: "hidden shrink-0 truncate text-[11px] leading-tight tabular-nums text-white/80 @[6rem]:block", "{time}" }
                    },
                }
            }
            if editable && start >= 0 {
                span { "data-edge": "start", class: "absolute inset-x-0 top-0 h-[min(6px,25%)] cursor-ns-resize [@media(pointer:coarse)]:h-[min(16px,25%)]" }
            }
            if editable && end <= 1440 {
                span { "data-edge": "end", class: "absolute inset-x-0 bottom-0 flex h-[min(6px,25%)] cursor-ns-resize items-end justify-center [@media(pointer:coarse)]:h-[min(16px,25%)]",
                    // Where a finger can take hold of it.
                    if room == Room::Full {
                        span { class: "mb-1 hidden h-[3px] w-5 rounded-full bg-white/50 [@media(pointer:coarse)]:@[2.25rem]:block" }
                    }
                }
            }
        }
    }
}

/// The to-dos waiting for a time: one row that goes sideways, whatever there
/// is of them. Carried onto the grid, one has its time.
#[component]
fn Tray(tray: Vec<ToPlace>, on_open: EventHandler<String>) -> Element {
    if tray.is_empty() {
        return rsx! {};
    }
    rsx! {
        div { "data-testid": "to-place", class: "flex shrink-0 items-center gap-4 border-b border-foreground/7 pl-5 md:gap-3 md:border-border/60 md:pl-4",
            span { class: "shrink-0 text-[13px] text-muted-foreground",
                "To place "
                span { class: "font-semibold tabular-nums text-foreground", "{tray.len()}" }
            }
            div { class: "flex min-w-0 flex-1 touch-pan-x gap-5 overflow-x-auto pr-5 md:gap-2 md:py-1.5 [scrollbar-width:none]",
                for todo in tray {
                    button {
                        key: "{todo.id}",
                        r#type: "button",
                        "data-todo": "{todo.id}",
                        "data-length": "{todo.minutes}",
                        "data-title": "{todo.title}",
                        class: if todo.late { "flex h-11 max-w-56 shrink-0 cursor-grab touch-pan-x items-center gap-2 text-[15px] text-foreground active:opacity-60 md:h-8 md:rounded-full md:bg-rose-500/15 md:px-3 md:text-[13px] [@media(pointer:coarse)]:h-11" } else { "flex h-11 max-w-56 shrink-0 cursor-grab touch-pan-x items-center gap-2 text-[15px] text-foreground active:opacity-60 md:h-8 md:rounded-full md:bg-foreground/[0.07] md:px-3 md:text-[13px] [@media(pointer:coarse)]:h-11" },
                        title: "{todo.title}",
                        onclick: {
                            let id = todo.id.clone();
                            move |_| on_open.call(id.clone())
                        },
                        span { class: if todo.late { "h-5 w-[3px] shrink-0 rounded-full bg-rose-400 md:hidden" } else { "h-5 w-[3px] shrink-0 rounded-full bg-sky-400 md:hidden" } }
                        span { class: "min-w-0 truncate", "{todo.title}" }
                        span { class: "shrink-0 text-[12px] tabular-nums text-muted-foreground", "{duration_short(todo.minutes)}" }
                    }
                }
            }
        }
    }
}

/// What `drag.js` copies for what is not on the page yet: a new event, a
/// to-do that has come onto the grid, and the time beside what is held.
#[component]
fn Patterns() -> Element {
    rsx! {
        div { class: "hidden", aria_hidden: "true",
            for (name , title , color) in [("new", "New event", Color::default()), ("todo", "", Color::Info)] {
                div {
                    key: "{name}",
                    "data-pattern": "{name}",
                    class: "flex overflow-hidden rounded-md border-l-[3px] text-left [container-type:inline-size] {tone(color)}",
                    span { class: "flex min-h-0 min-w-0 flex-1 flex-col gap-0.5 px-1 py-1 @[6rem]:px-1.5",
                        span { "data-part": "title", class: "truncate text-[11px] font-semibold leading-[1.3] @[6rem]:text-[13px]", "{title}" }
                        span { "data-part": "time", class: "hidden truncate text-[11px] leading-tight tabular-nums text-white/80 @[6rem]:block" }
                    }
                }
            }
            div { "data-pattern": "time", class: "rounded-full bg-foreground px-2.5 py-1 text-[13px] font-semibold tabular-nums text-background shadow-lg" }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(text: &str) -> Date {
        text.parse().expect("a date")
    }

    #[test]
    fn it_opens_on_now_or_on_the_morning() {
        let now = Moment::new(day("2026-12-11"), 615);
        assert_eq!(opens_at(&[day("2026-12-10"), day("2026-12-11")], now), (615, 1.0 / 3.0));
        assert_eq!(opens_at(&[day("2026-12-12")], now), (350, 0.0));
    }

    #[test]
    fn a_block_says_as_much_as_it_has_room_for() {
        assert_eq!([15, 30, 45, 60].map(room), [Room::Line, Room::Title, Room::Title, Room::Full]);
    }
}
