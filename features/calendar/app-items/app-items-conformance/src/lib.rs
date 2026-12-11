//! What every [`AppItems`] promises. An implementation runs
//! `app_items_conformance::suite!(<make a seeded one>)` in a test, where
//! the maker returns a [`Seeded`]: a store holding something inside a
//! window, and what makes it change. The items are the implementation's
//! own (Season's are meals); what is checked is how they are read.

use app_items::{AppItems, in_order};
use futures_util::{FutureExt, StreamExt};
use time::Date;

/// A store to check, the window its items fall in, and a way to change it.
pub struct Seeded<S> {
    pub store: S,
    /// A window holding at least two items on at least two days.
    pub first: Date,
    pub last: Date,
    /// Does something the store should tell its subscribers about.
    pub change: Box<dyn Fn()>,
}

/// A window gives what falls in it, each once, in the contract's order.
pub fn it_reads_a_window_in_order<S: AppItems>(new: impl Fn() -> Seeded<S>) {
    let Seeded { store, first, last, .. } = new();
    let items = store.between(first, last);
    assert!(items.len() >= 2, "the seeded window holds something: {items:?}");
    assert!(
        items.iter().all(|item| first <= item.date && item.date <= last),
        "only the window: {items:?}"
    );
    let mut sorted = items.clone();
    in_order(&mut sorted);
    assert_eq!(items, sorted, "in the contract's order");
    let mut ids: Vec<&str> = items.iter().map(|item| item.id.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), items.len(), "an id names one item");
    assert!(
        items.iter().all(|item| !item.link.is_empty() && !item.app.is_empty()),
        "each says its app and how to open it"
    );
}

/// A narrower window is the wider one's items on those days, and a window
/// the wrong way round, or before everything, is empty.
pub fn a_narrower_window_is_a_subset<S: AppItems>(new: impl Fn() -> Seeded<S>) {
    let Seeded { store, first, last, .. } = new();
    let all = store.between(first, last);
    let one_day = all[0].date;
    let day: Vec<_> = all.iter().filter(|item| item.date == one_day).cloned().collect();
    assert_eq!(store.between(one_day, one_day), day, "a day is the window's items of that day");
    assert!(
        store.between(last, first).is_empty() || first == last,
        "a backwards window is empty"
    );
    let before = first.plus_days(-3650).expect("a date ten years back");
    let before_end = first.plus_days(-3600).expect("a date");
    assert!(store.between(before, before_end).is_empty(), "nothing long before");
}

/// A subscriber is told once at the start, and again after a change, not
/// in between.
pub fn a_subscriber_hears_the_start_and_each_change<S: AppItems>(new: impl Fn() -> Seeded<S>) {
    let Seeded { store, change, .. } = new();
    let mut changes = store.changes();
    assert!(changes.next().now_or_never().flatten().is_some(), "told how things stand");
    assert!(changes.next().now_or_never().is_none(), "nothing more until something changes");
    change();
    assert!(changes.next().now_or_never().flatten().is_some(), "told of the change");
}

/// Every promise above as a `#[test]` of its own, in a module called
/// `conformance`. Give it `Fn() -> Seeded<impl AppItems>`. One call per test file.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        /// The other-apps schedule's promises (`app-items-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn it_reads_a_window_in_order() {
                $crate::it_reads_a_window_in_order($new);
            }

            #[test]
            fn a_narrower_window_is_a_subset() {
                $crate::a_narrower_window_is_a_subset($new);
            }

            #[test]
            fn a_subscriber_hears_the_start_and_each_change() {
                $crate::a_subscriber_hears_the_start_and_each_change($new);
            }
        }
    };
}
