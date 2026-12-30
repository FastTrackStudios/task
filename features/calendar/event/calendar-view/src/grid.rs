//! Where things go on the screen, as plain functions of days and minutes:
//! the month's weeks, the chips that span days, the time blocks that share a
//! day, the planner's timeline with its free gaps.

use time::{Date, Weekday};

use crate::item::Item;

/// A week starts on Monday.
pub fn week_start(day: Date) -> Date {
    let back = i64::from(day.weekday().number() - Weekday::Monday.number());
    day.plus_days(-back).unwrap_or(day)
}

/// The seven days of the week `anchor` is in.
pub fn week_of(anchor: Date) -> Vec<Date> {
    let first = week_start(anchor);
    (0..7).filter_map(|offset| first.plus_days(offset)).collect()
}

/// The weeks a month view shows, each as its first day: from the Monday on
/// or before the 1st until the week holding the last day.
pub fn month_weeks(anchor: Date) -> Vec<Date> {
    let first = anchor.first_of_month();
    let last = Date::new(first.year(), first.month(), time::month_length(first.year(), first.month())).unwrap_or(first);
    let mut weeks = vec![week_start(first)];
    while let Some(next) = weeks.last().and_then(|week| week.plus_days(7)) {
        if next > last {
            break;
        }
        weeks.push(next);
    }
    weeks
}

/// An item as a bar over the days of one row.
#[derive(Debug, Clone, PartialEq)]
pub struct Chip {
    pub key: String,
    pub start_col: u8,
    pub span: u8,
    pub track: u8,
    pub continues_left: bool,
    pub continues_right: bool,
}

/// Lay items over `len` days from `first` as bars: each as long as it is in
/// view, put on the first track that is free where it starts.
pub fn chips(first: Date, len: u8, items: &[Item]) -> Vec<Chip> {
    let last = first.plus_days(i64::from(len) - 1).unwrap_or(first);
    let mut hits: Vec<&Item> = items
        .iter()
        .filter(|item| item.start.date <= last && item.last_day() >= first)
        .collect();
    hits.sort_by(|a, b| {
        a.start
            .cmp(&b.start)
            .then_with(|| b.minutes().cmp(&a.minutes()))
            .then_with(|| a.key.cmp(&b.key))
    });
    let mut tracks: Vec<u8> = Vec::new();
    let mut out = Vec::new();
    for item in hits {
        let from = item.start.date.max(first);
        let to = item.last_day().min(last);
        let start_col = u8::try_from(from.days_after(first)).unwrap_or(0);
        let span = u8::try_from(to.days_after(first)).unwrap_or(0).saturating_sub(start_col) + 1;
        let track = match tracks.iter().position(|right| *right <= start_col) {
            Some(at) => {
                tracks[at] = start_col + span;
                at
            }
            None => {
                tracks.push(start_col + span);
                tracks.len() - 1
            }
        };
        out.push(Chip {
            key: item.key.clone(),
            start_col,
            span,
            track: u8::try_from(track).unwrap_or(u8::MAX),
            continues_left: item.start.date < first,
            continues_right: item.last_day() > last,
        });
    }
    out.sort_by_key(|chip| (chip.track, chip.start_col));
    out
}

/// How many bars over each of `len` days are left out when only the first
/// `rows` tracks are drawn: what "+2 more" counts.
pub fn left_out(bars: &[Chip], rows: u8, len: u8) -> Vec<usize> {
    let covers = |bar: &Chip, col: u8| (bar.start_col..bar.start_col + bar.span).contains(&col);
    (0..len)
        .map(|col| bars.iter().filter(|bar| bar.track >= rows && covers(bar, col)).count())
        .collect()
}

/// A timed item as a block in a day's column.
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub key: String,
    /// Which of `cluster` side-by-side columns it takes.
    pub column: u8,
    pub cluster: u8,
    pub top: u16,
    pub height: u16,
}

/// Shortest a block is drawn, in minutes.
pub const MIN_BLOCK: u16 = 15;

/// Lay the timed items of one day out in columns: those that overlap share
/// the width, those that only touch do not. One of a day or longer is a bar
/// over the days ([`chips`]), not a block that fills them.
pub fn blocks(day: Date, items: &[Item]) -> Vec<Block> {
    let mut hits: Vec<&Item> = items.iter().filter(|item| !item.is_bar() && item.on(day)).collect();
    hits.sort_by(|a, b| {
        a.start
            .cmp(&b.start)
            .then_with(|| b.minutes().cmp(&a.minutes()))
            .then_with(|| a.key.cmp(&b.key))
    });
    let mut out: Vec<Block> = Vec::new();
    let (mut cluster_from, mut cluster_end) = (0usize, 0i64);
    let mut columns: Vec<i64> = Vec::new();
    for item in hits {
        let start = if item.start.date < day { 0 } else { i64::from(item.start.minute) };
        let end = if item.last_day() > day || item.end.date > day {
            1440
        } else {
            i64::from(item.end.minute)
        }
        .max(start + i64::from(MIN_BLOCK));
        if start >= cluster_end && !out.is_empty() {
            seal(&mut out[cluster_from..]);
            cluster_from = out.len();
            columns.clear();
            cluster_end = 0;
        }
        let column = match columns.iter().position(|right| *right <= start) {
            Some(at) => {
                columns[at] = end;
                at
            }
            None => {
                columns.push(end);
                columns.len() - 1
            }
        };
        cluster_end = cluster_end.max(end);
        out.push(Block {
            key: item.key.clone(),
            column: u8::try_from(column).unwrap_or(u8::MAX),
            cluster: 1,
            top: u16::try_from(start).unwrap_or(0),
            height: u16::try_from(end - start).unwrap_or(MIN_BLOCK),
        });
    }
    seal(&mut out[cluster_from..]);
    out
}

fn seal(cluster: &mut [Block]) {
    let width = cluster.iter().map(|block| block.column).max().map_or(1, |most| most + 1);
    for block in cluster {
        block.cluster = width;
    }
}

/// Something on the planner's day, in time order.
#[derive(Debug, Clone, PartialEq)]
pub enum Slot {
    Item { key: String, start: u16, end: u16 },
    Free { start: u16, end: u16 },
    Now(u16),
}

impl Slot {
    pub fn start(&self) -> u16 {
        match self {
            Slot::Item { start, .. } | Slot::Free { start, .. } => *start,
            Slot::Now(at) => *at,
        }
    }
}

/// Shorter gaps than this are not called free time.
pub const MIN_FREE: u16 = 15;

/// One day as the planner reads it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DayPlan {
    /// The keys of what takes the whole day.
    pub all_day: Vec<String>,
    pub timeline: Vec<Slot>,
    /// Minutes of items, overlaps counted once.
    pub planned: u32,
    /// Free minutes left (after now, on today).
    pub free: u32,
}

impl DayPlan {
    /// Where the now line crosses a slot, as a fraction of its height.
    pub fn now_within(now: Option<u16>, start: u16, end: u16) -> Option<f32> {
        let now = now?;
        (start..end).contains(&now).then(|| f32::from(now - start) / f32::from(end - start))
    }
}

/// Read `day`: its all-day items, its timed ones in order, the gaps between
/// them as free time, and a line where `now` is (`None` for another day).
pub fn plan_day(day: Date, now: Option<u16>, items: &[Item]) -> DayPlan {
    let mut plan = DayPlan::default();
    let mut timeline = Vec::new();
    let mut spans: Vec<(u16, u16)> = Vec::new();
    for item in items.iter().filter(|item| item.on(day)) {
        if item.is_bar() {
            plan.all_day.push(item.key.clone());
            continue;
        }
        let start = if item.start.date < day { 0 } else { item.start.minute };
        let end = if item.end.date > day { 24 * 60 } else { item.end.minute.max(start) };
        spans.push((start, end));
        timeline.push(Slot::Item {
            key: item.key.clone(),
            start,
            end,
        });
    }
    spans.sort_unstable();
    let mut merged: Vec<(u16, u16)> = Vec::new();
    for (start, end) in spans {
        match merged.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    plan.planned = merged.iter().map(|(start, end)| u32::from(end - start)).sum();
    for pair in merged.windows(2) {
        let (start, end) = (pair[0].1, pair[1].0);
        if end - start >= MIN_FREE {
            timeline.push(Slot::Free { start, end });
            plan.free += u32::from(end - now.map_or(start, |now| start.max(now)).min(end));
        }
    }
    if let Some(now) = now
        && !merged.iter().any(|(start, end)| (*start..*end).contains(&now))
    {
        timeline.push(Slot::Now(now));
    }
    timeline.sort_by_key(|slot| {
        let rank = match slot {
            Slot::Now(_) => 0,
            Slot::Free { .. } => 1,
            Slot::Item { .. } => 2,
        };
        (slot.start(), rank)
    });
    plan.timeline = timeline;
    plan
}

#[cfg(test)]
mod tests {
    use event::Color;

    use super::*;
    use crate::item::{Moment, Source};

    fn day(text: &str) -> Date {
        text.parse().expect("a date")
    }

    fn timed(key: &str, date: &str, from: u16, to: u16) -> Item {
        Item {
            key: key.into(),
            title: key.into(),
            color: Color::Primary,
            source: Source::Todo,
            all_day: false,
            start: Moment::new(day(date), from),
            end: Moment::new(day(date), to),
            when: None,
        }
    }

    fn spanning(key: &str, first: &str, days: i64) -> Item {
        let start = Moment::new(day(first), 0);
        Item {
            all_day: true,
            end: start.plus_minutes(days * 1440),
            ..timed(key, first, 0, 0)
        }
    }

    #[test]
    fn weeks_start_on_monday_and_a_month_shows_whole_weeks() {
        assert_eq!(week_start(day("2026-12-11")), day("2026-12-07"));
        assert_eq!(week_start(day("2026-12-07")), day("2026-12-07"));
        let weeks = month_weeks(day("2026-12-15"));
        assert_eq!(
            (weeks.first().copied(), weeks.last().copied()),
            (Some(day("2026-11-30")), Some(day("2026-12-28")))
        );
        assert_eq!(weeks.len(), 5);
    }

    #[test]
    fn back_to_back_share_a_column_and_overlaps_split() {
        let touching = blocks(
            day("2026-12-11"),
            &[timed("a", "2026-12-11", 540, 600), timed("b", "2026-12-11", 600, 660)],
        );
        assert!(touching.iter().all(|block| block.column == 0 && block.cluster == 1));
        let overlapping = blocks(
            day("2026-12-11"),
            &[timed("a", "2026-12-11", 540, 660), timed("b", "2026-12-11", 600, 720)],
        );
        assert!(overlapping.iter().all(|block| block.cluster == 2));
        assert_eq!((overlapping[0].column, overlapping[1].column), (0, 1));
    }

    #[test]
    fn a_short_item_is_still_tall_enough_to_press() {
        let out = blocks(day("2026-12-11"), &[timed("a", "2026-12-11", 540, 541)]);
        assert_eq!(out[0].height, MIN_BLOCK);
    }

    #[test]
    fn a_three_day_trip_is_one_bar_three_wide() {
        let out = chips(day("2026-12-07"), 7, &[spanning("trip", "2026-12-07", 3)]);
        assert_eq!(
            (out[0].start_col, out[0].span, out[0].continues_left, out[0].continues_right),
            (0, 3, false, false)
        );
    }

    #[test]
    fn a_bar_that_runs_off_the_week_says_so_and_the_next_week_picks_it_up() {
        let trip = spanning("trip", "2026-12-13", 3);
        let first = chips(day("2026-12-07"), 7, std::slice::from_ref(&trip));
        assert_eq!((first[0].start_col, first[0].span, first[0].continues_right), (6, 1, true));
        let next = chips(day("2026-12-14"), 7, &[trip]);
        assert_eq!((next[0].start_col, next[0].span, next[0].continues_left), (0, 2, true));
    }

    #[test]
    fn bars_that_meet_take_other_tracks() {
        let out = chips(
            day("2026-12-07"),
            7,
            &[
                spanning("a", "2026-12-07", 3),
                spanning("b", "2026-12-08", 2),
                spanning("c", "2026-12-10", 1),
            ],
        );
        let track = |key: &str| out.iter().find(|chip| chip.key == key).map(|chip| chip.track);
        assert_eq!((track("a"), track("b"), track("c")), (Some(0), Some(1), Some(0)));
    }

    #[test]
    fn what_does_not_fit_is_counted_on_each_day_it_is_on() {
        let bars = chips(
            day("2026-12-07"),
            7,
            &[
                spanning("a", "2026-12-07", 7),
                spanning("b", "2026-12-08", 3),
                spanning("c", "2026-12-08", 1),
                spanning("d", "2026-12-09", 1),
            ],
        );
        assert_eq!(left_out(&bars, 2, 7), [0, 1, 1, 0, 0, 0, 0]);
        assert_eq!(left_out(&bars, 3, 7), [0; 7]);
    }

    #[test]
    fn something_a_day_long_is_a_bar_and_not_a_block_that_fills_the_day() {
        let mut flight = timed("flight", "2026-12-11", 600, 0);
        flight.end = flight.start.plus_minutes(24 * 60);
        assert!(blocks(day("2026-12-11"), std::slice::from_ref(&flight)).is_empty());
        assert_eq!(chips(day("2026-12-07"), 7, std::slice::from_ref(&flight)).len(), 1);
        let plan = plan_day(day("2026-12-11"), None, &[flight]);
        assert_eq!((plan.all_day, plan.planned), (vec!["flight".to_string()], 0));
    }

    #[test]
    fn the_planner_names_the_gaps_and_where_now_is() {
        let items = [
            timed("a", "2026-12-11", 540, 600),
            timed("b", "2026-12-11", 660, 720),
            timed("c", "2026-12-11", 725, 780),
        ];
        let plan = plan_day(day("2026-12-11"), Some(630), &items);
        assert_eq!(plan.planned, 60 + 60 + 55);
        assert_eq!(plan.free, 30, "the gap before now is not left; the five minutes are not free time");
        let kinds: Vec<_> = plan
            .timeline
            .iter()
            .map(|slot| matches!(slot, Slot::Free { .. }) as u8 + 2 * matches!(slot, Slot::Now(_)) as u8)
            .collect();
        assert_eq!(kinds, [0, 1, 2, 0, 0], "{:?}", plan.timeline);
        assert_eq!(DayPlan::now_within(Some(630), 600, 660), Some(0.5));
        let inside = plan_day(day("2026-12-11"), Some(550), &items);
        assert!(
            !inside.timeline.iter().any(|slot| matches!(slot, Slot::Now(_))),
            "now inside an item is marked on it, not given a row"
        );
    }
}
