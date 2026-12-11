//! Other apps' items, as the calendar draws them.

use time::{DateTime, Zone, Zoned, Zones};

/// `items` as the calendar's own kind, read on the viewer's wall: an item is
/// a day and clock times with no zone, so it is at those times wherever the
/// viewer is. One whose wall time the zone cannot place is left out.
pub fn for_calendar(items: &[app_items::AppItem], zone: &Zone, zones: &impl Zones) -> Vec<calendar_view::AppItem> {
    let place = |date, at: time::TimeOfDay| -> Option<Zoned> { zones.resolve(zone, DateTime::new(date, at)).map(|found| found.chosen()) };
    items
        .iter()
        .filter_map(|item| {
            let when = match item.span {
                app_items::Span::AllDay => time::When::all_day(item.date),
                app_items::Span::Timed { start, end } => time::When::timed(place(item.date, start)?, place(item.date, end)?)?,
            };
            Some(calendar_view::AppItem {
                id: item.id.clone(),
                app: item.app.clone(),
                title: item.title.clone(),
                when,
                color: item.color,
                link: item.link.clone(),
            })
        })
        .collect()
}
