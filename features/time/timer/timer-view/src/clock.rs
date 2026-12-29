//! The only things on the screen that change with the clock, each as small as
//! what it shows: a running clock, and a length that may still grow.

use dioxus::prelude::*;
use kit::{
    environment::{use_environment, use_second_tick},
    format::fmt_hms,
};

use crate::plan::{Live, short};

/// "01:07:12", counting: it draws itself again each second, and nothing
/// around it does.
#[component]
pub(crate) fn Clock(live: Live) -> Element {
    let environment = use_environment();
    let tick = use_second_tick();
    let _ = tick();
    rsx! { "{fmt_hms(live.seconds(environment.now()))}" }
}

/// "1h 7m", which goes on growing while the running entry adds to it.
#[component]
pub(crate) fn Length(live: Live) -> Element {
    if live.since.is_some() {
        return rsx! {
            Growing { live }
        };
    }
    rsx! { "{short(live.banked)}" }
}

#[component]
fn Growing(live: Live) -> Element {
    let environment = use_environment();
    let tick = use_second_tick();
    let _ = tick();
    rsx! { "{short(live.seconds(environment.now()))}" }
}
