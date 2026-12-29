//! The clock a screen reads: this device's, in the zone it is in.
//!
//! The person's zone is the device's own, **by its IANA name**
//! (`America/New_York`: the system says it natively, `Intl` in a page), so an
//! event made here says where it was made: a weekly 19:00 stays at 19:00 after
//! the clocks change, on every device and on the phone's own calendar. What any
//! zone's clock says on a day is the zone database's to answer, compiled in
//! with the services (`task_assembly::PersonZones`), so a meeting kept in
//! another city's zone is shown at the hour it is here.
//!
//! **The zone called `local`** is what this app stamped its events with before
//! it knew the name. It means the zone the device is in; the services answer
//! with the real name. It is written only by a device that can't say its
//! zone's name, or says one no database has: its offset is then whatever the
//! device says it is at each instant.

use std::{cell::RefCell, future::Future, pin::Pin, sync::OnceLock, time::Duration};

use kit::environment::{Clock, Environment};
use task_assembly::PersonZones;
use time::{Instant, Offset, Zone, Zoned, Zones};

use crate::platform;

/// The name of the device's zone, when it has no better one.
pub use task_assembly::LOCAL;

/// How long, in seconds, the device is taken to be in the zone it last said:
/// a phone that lands in another city follows within a minute, and a screen of
/// rows doesn't ask the system once for each.
const LOOK_AGAIN: i64 = 60;

/// What the zones mean here, for the screens and the services alike.
#[derive(Debug, Clone, Copy, Default)]
pub struct DeviceZones;

/// The zone database for the person at this device. `local` stays the zone the
/// device was in when the app started: that is where those events were made,
/// not the city it is carried to.
fn person() -> &'static PersonZones {
    static PERSON: OnceLock<PersonZones> = OnceLock::new();
    PERSON.get_or_init(|| PersonZones::new(platform::zone_name().map(Zone::new)))
}

/// What the device itself says, for `local` when nobody knows its name.
fn device_offset(zone: &Zone, at: Instant) -> Option<Offset> {
    (zone.name() == LOCAL).then(|| Offset(platform::local_offset(at.0)))
}

impl Zones for DeviceZones {
    fn offset_at(&self, zone: &Zone, at: Instant) -> Option<Offset> {
        person().offset_at(zone, at).or_else(|| device_offset(zone, at))
    }

    fn zoned(&self, zone: &Zone, at: Instant) -> Option<Zoned> {
        person()
            .zoned(zone, at)
            .or_else(|| Some(Zoned::new(at, zone.clone(), device_offset(zone, at)?)))
    }
}

/// The zone called `name`, if the database has it; else [`LOCAL`].
fn zone_called(name: Option<String>) -> Zone {
    let zones = PersonZones::new(name.map(Zone::new));
    zones.home().cloned().unwrap_or_else(|| Zone::new(LOCAL))
}

/// The device's clock.
#[derive(Default)]
pub struct DeviceClock {
    /// The zone the device last said it was in, and when it was asked.
    said: RefCell<Option<(Instant, Zone)>>,
}

impl Clock for DeviceClock {
    fn now(&self) -> Instant {
        Instant(platform::unix_seconds())
    }

    fn zone(&self) -> Zone {
        let now = self.now();
        if let Some((asked, zone)) = &*self.said.borrow()
            && (0..LOOK_AGAIN).contains(&asked.until(now).as_seconds())
        {
            return zone.clone();
        }
        let zone = zone_called(platform::zone_name());
        self.said.replace(Some((now, zone.clone())));
        zone
    }

    fn zones(&self) -> &dyn Zones {
        &DeviceZones
    }

    fn new_id(&self) -> String {
        uuid::Uuid::new_v4().to_string()
    }

    fn sleep(&self, millis: u64) -> Pin<Box<dyn Future<Output = ()>>> {
        Box::pin(futures_timer::Delay::new(Duration::from_millis(millis)))
    }
}

/// The environment of the running app.
pub fn environment() -> Environment {
    Environment::new(DeviceClock::default())
}

#[cfg(test)]
mod tests {
    use event::{Calendar, Event, Recurrence, Window};
    use time::When;

    use super::*;

    fn at(text: &str) -> Instant {
        Instant::parse_rfc3339(text).expect("an instant")
    }

    /// Mondays at 19:00 in Berlin, from 5 October.
    fn berlin_choir() -> Event {
        let start = Zoned::new(at("2026-10-05T17:00:00Z"), Zone::new("Europe/Berlin"), Offset::hours_minutes(2, 0));
        let when = When::Timed {
            end: start.plus(time::Duration::hours(2)),
            start,
        };
        let mut event = Event::new("choir", "Choir", when);
        event.recurrence = Some(Recurrence::new("FREQ=WEEKLY"));
        event
    }

    #[test]
    fn a_meeting_kept_in_berlin_keeps_berlins_hour_on_any_device() {
        let calendar = Calendar::from_events([berlin_choir()]);
        // The clocks go back in Berlin on 25 October.
        let window = Window::new(at("2026-10-18T00:00:00Z"), at("2026-10-28T00:00:00Z"), Zone::utc());
        let starts: Vec<String> = calendar
            .range(&DeviceZones, &window, &[])
            .iter()
            .map(|shown| match &shown.event.when {
                When::Timed { start, .. } => start.instant.to_string(),
                When::AllDay { .. } => panic!("it has an hour"),
            })
            .collect();
        assert_eq!(starts, ["2026-10-19T17:00:00Z", "2026-10-26T18:00:00Z"], "19:00 there, both weeks");
    }

    #[test]
    fn the_devices_zone_goes_by_its_real_name_and_by_local_when_it_has_none() {
        assert_eq!(zone_called(Some("America/New_York".into())).name(), "America/New_York");
        for nameless in [None, Some("Etc/Unknown".to_string()), Some("Mars/Olympus".to_string())] {
            assert_eq!(zone_called(nameless).name(), LOCAL);
        }
    }

    #[test]
    fn what_the_app_writes_reads_the_same_by_the_devices_zone_and_by_local() {
        // Whatever zone this test runs in.
        let (zone, now) = (DeviceClock::default().zone(), at("2026-07-15T12:00:00Z"));
        let written = DeviceZones.zoned(&zone, now).expect("the device knows its own zone");
        assert_eq!(DeviceZones.zoned(&Zone::new(LOCAL), now), Some(written));
        assert_eq!(
            DeviceZones.offset_at(&Zone::new("Mars/Olympus"), now),
            None,
            "a zone nobody has is not guessed"
        );
    }
}
