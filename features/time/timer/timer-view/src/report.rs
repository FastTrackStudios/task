//! Where a week went: its days as columns, then its projects and the people
//! they are for, each with its time. A card beside the entries where there is
//! room; on a phone it stands in a sheet, with no card of its own.

use dioxus::prelude::*;
use kit::{
    environment::{use_environment, use_minute},
    format::weekday_short,
};
use lucide_dioxus::{ChevronLeft, ChevronRight};
use time::Instant;

use crate::{
    clock::Length,
    plan::{Live, column_text, share},
    rows::{DayTime, Share, WeekReport},
};

/// How many projects or people show before the rest is asked for.
const FIRST: usize = 8;

const TURN: &str = "flex size-11 shrink-0 items-center justify-center text-foreground/70 active:opacity-60 disabled:pointer-events-none disabled:opacity-30 md:size-9 md:rounded-full md:text-muted-foreground md:transition-colors md:hover:bg-foreground/[0.07] md:hover:text-foreground md:active:scale-95 md:active:opacity-100 md:disabled:opacity-30";

/// The report of one week, and the way to the others.
#[component]
pub(crate) fn Report(
    report: WeekReport,
    /// Go this many weeks back (forward, when negative).
    on_turn: EventHandler<i64>,
) -> Element {
    rsx! {
        div { class: "flex flex-col gap-6 px-5 pb-4 md:gap-5 md:rounded-2xl md:border md:border-border/70 md:bg-card md:p-4",
            div { class: "flex items-center gap-1",
                button {
                    r#type: "button",
                    class: "-ml-2 {TURN}",
                    "aria-label": "Week before",
                    disabled: !report.earlier,
                    onclick: move |_| on_turn.call(1),
                    ChevronLeft { size: 20, class: "size-6 md:size-5" }
                }
                div { class: "flex min-w-0 flex-1 flex-col items-center",
                    span { class: "max-w-full truncate text-[15px] text-foreground/50 md:text-[13px] md:text-muted-foreground", "{report.label}" }
                    span { class: "text-[28px] font-semibold leading-9 tracking-tight tabular-nums md:text-[22px] md:leading-7 md:tracking-normal", Length { live: report.total } }
                }
                button {
                    r#type: "button",
                    class: "-mr-2 {TURN}",
                    "aria-label": "Week after",
                    disabled: !report.later,
                    onclick: move |_| on_turn.call(-1),
                    ChevronRight { size: 20, class: "size-6 md:size-5" }
                }
            }
            Columns { days: report.days }
            if !report.projects.is_empty() {
                Shares { title: "Projects", shares: report.projects }
            }
            if !report.people.is_empty() {
                Shares { title: "People", shares: report.people }
            }
        }
    }
}

/// The seconds of each at `now`, and the most of them.
fn measured(times: impl Iterator<Item = Live>, now: Instant) -> (Vec<i64>, i64) {
    let seconds: Vec<i64> = times.map(|time| time.seconds(now)).collect();
    let most = seconds.iter().copied().max().unwrap_or(0);
    (seconds, most)
}

/// The seven days, side by side, as high as the time on them.
#[component]
fn Columns(days: Vec<DayTime>) -> Element {
    let environment = use_environment();
    // Today's grows by the minute.
    let minute = use_minute();
    let _ = minute();
    let (seconds, most) = measured(days.iter().map(|day| day.time), environment.now());
    rsx! {
        div { class: "grid grid-cols-7 gap-1.5",
            for (day , seconds) in days.into_iter().zip(seconds) {
                Column { key: "{day.day}", day, seconds, most }
            }
        }
    }
}

#[component]
fn Column(day: DayTime, seconds: i64, most: i64) -> Element {
    let height = share(seconds, most, 100);
    let name = weekday_short(day.day.weekday());
    let bar = if day.today {
        "w-full rounded-t-md rounded-b-sm bg-sky-400"
    } else {
        "w-full rounded-t-md rounded-b-sm bg-sky-400/40"
    };
    let label = if day.today {
        "text-[12px] font-semibold text-foreground"
    } else {
        "text-[12px] text-muted-foreground"
    };
    rsx! {
        div { class: "flex min-w-0 flex-col items-center gap-1",
            span { class: "h-4 text-[11px] leading-4 tabular-nums text-muted-foreground", "{column_text(seconds)}" }
            div { class: "flex h-24 w-full items-end justify-center border-b border-border",
                if height > 0 {
                    div { class: bar, style: "height: {height}%;" }
                }
            }
            span { class: label, "{name}" }
        }
    }
}

/// Names with their time and a bar under each, the longest first. The name
/// has the whole line, so a long one stays readable.
#[component]
fn Shares(title: String, shares: Vec<Share>) -> Element {
    let environment = use_environment();
    let minute = use_minute();
    let _ = minute();
    let mut all = use_signal(|| false);
    let count = shares.len();
    let (seconds, most) = measured(shares.iter().map(|share| share.time), environment.now());
    let shown = if all() { count } else { FIRST };
    rsx! {
        div { class: "flex flex-col gap-3",
            h3 { class: "text-[15px] font-semibold text-foreground/50 md:text-[13px] md:font-medium md:text-muted-foreground", "{title}" }
            for (line , seconds) in shares.into_iter().zip(seconds).take(shown) {
                Bar { key: "{line.key}", line, seconds, most }
            }
            if count > FIRST {
                button {
                    r#type: "button",
                    class: "min-h-11 self-start text-base font-medium text-foreground/70 active:opacity-60 md:min-h-8 md:text-[14px] md:font-normal md:text-muted-foreground md:hover:text-foreground md:active:opacity-100",
                    onclick: move |_| all.toggle(),
                    if all() { "Show fewer" } else { "Show all {count}" }
                }
            }
        }
    }
}

#[component]
fn Bar(line: Share, seconds: i64, most: i64) -> Element {
    let width = share(seconds, most, 100);
    let bar = if line.unfiled {
        "h-full rounded-full bg-muted-foreground/40"
    } else {
        "h-full rounded-full bg-sky-400/70"
    };
    let name = if line.unfiled { "text-muted-foreground" } else { "text-foreground" };
    rsx! {
        div { class: "flex flex-col gap-1.5",
            div { class: "flex items-baseline justify-between gap-3 text-[17px] leading-[22px] md:text-[15px] md:leading-5",
                span { class: "line-clamp-2 min-w-0 break-words {name}", "{line.name}" }
                span { class: "shrink-0 tabular-nums text-muted-foreground", Length { live: line.time } }
            }
            div { class: "h-1.5 overflow-hidden rounded-full bg-foreground/[0.06]",
                div { class: bar, style: "width: {width}%;" }
            }
        }
    }
}
