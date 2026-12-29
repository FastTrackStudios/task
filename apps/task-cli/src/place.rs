//! Where the person at this computer is: which zone their days are read in,
//! and which one an event that only says `local` was in.

use task_assembly::PersonZones;
use time::{Offset, Zone};

/// What there is to go by.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Said {
    /// `$TASK_OFFSET` (`+02:00`): days are read this far from UTC, summer and
    /// winter.
    pub offset: Option<String>,
    /// `$TASK_ZONE` (`Europe/London`), over the computer's own.
    pub zone: Option<String>,
    /// The zone the computer is in, by its name, when it has one.
    pub computer: Option<String>,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// The zone days are read in, and an event added here is stored in.
    pub days: Zone,
    /// The zone database, for someone whose own zone is this one.
    pub zones: PersonZones,
}

/// Why nobody can say where the person is.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlaceError {
    #[error("TASK_ZONE is {0:?}, which is not a time zone (try Europe/London, America/New_York)")]
    Zone(String),
    #[error("TASK_OFFSET is {0:?}, which is not an offset from UTC (try +02:00)")]
    Offset(String),
}

impl Place {
    /// Days are read in `$TASK_OFFSET`, else in `$TASK_ZONE`, else in the
    /// computer's own zone; in UTC when even that has no name.
    ///
    /// # Errors
    ///
    /// [`PlaceError`] when one of the two is set to something it can't be: the
    /// wrong day without a word would be worse.
    pub fn read(said: &Said) -> Result<Place, PlaceError> {
        let zones = home(said)?;
        let days = match given(&said.offset) {
            Some(text) => Zone::fixed(text.parse::<Offset>().map_err(|_| PlaceError::Offset(text.to_string()))?),
            None => zones.home().cloned().unwrap_or_else(Zone::utc),
        };
        Ok(Place { days, zones })
    }
}

/// The person's own zone: the one they set, else the computer's.
fn home(said: &Said) -> Result<PersonZones, PlaceError> {
    let Some(name) = given(&said.zone) else {
        return Ok(PersonZones::new(said.computer.clone().map(Zone::new)));
    };
    let zones = PersonZones::new(Some(Zone::new(name)));
    match zones.home() {
        Some(_) => Ok(zones),
        None => Err(PlaceError::Zone(name.to_string())),
    }
}

/// A variable set to nothing is not set.
fn given(variable: &Option<String>) -> Option<&str> {
    variable.as_deref().map(str::trim).filter(|text| !text.is_empty())
}
