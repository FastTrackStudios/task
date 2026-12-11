//! The clock a screen reads: this device's, in the zone it is in.
//!
//! There is no time zone database in the app, so the person's zone is one
//! named `local` whose offset is whatever the device says it is at each
//! instant (the platform's own database answers: `chrono` natively, the
//! browser's `Date` on the web). A zone an event was written in that is not
//! a fixed offset reads as the device's too: an event in another city shows
//! at the device's wall time, not its own. That is the one thing the app
//! gets wrong until a database is bundled.

use std::{future::Future, pin::Pin, time::Duration};

use kit::environment::{Clock, Environment};
use time::{Instant, Offset, Zone, Zones};

use crate::platform;

/// The name of the zone the device is in.
pub const LOCAL: &str = "local";

/// What the zones mean here.
pub struct DeviceZones;

impl Zones for DeviceZones {
    fn offset_at(&self, zone: &Zone, at: Instant) -> Option<Offset> {
        Some(zone.fixed_offset().unwrap_or_else(|| Offset(platform::local_offset(at.0))))
    }
}

/// The device's clock.
pub struct DeviceClock;

impl Clock for DeviceClock {
    fn now(&self) -> Instant {
        Instant(platform::unix_seconds())
    }

    fn zone(&self) -> Zone {
        Zone::new(LOCAL)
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
    Environment::new(DeviceClock)
}
