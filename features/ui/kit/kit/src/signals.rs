//! The rules every screen follows about its state (the guide's "state
//! kinds"): the session lives **outside** reactive state, behind the
//! services a screen is handed; what is drawn is a signal per thing, set
//! only when its value changed, so a change to one thing re-renders only
//! what shows it.

use std::{cell::RefCell, rc::Rc};

use dioxus::prelude::*;
use futures_util::{Stream, StreamExt};

/// Set a signal only when the value differs, so nothing that reads it
/// re-renders for a change that changed nothing.
pub fn set_if_changed<T: PartialEq + 'static>(signal: &mut Signal<T>, value: T) {
    if *signal.peek() != value {
        signal.set(value);
    }
}

/// Follow a service's changes for as long as the screen lives: `subscribe`
/// makes the stream once, and `take` gets each item (the current value
/// first, then each change, from here or from another device).
pub fn use_feed<T, S>(subscribe: impl Fn() -> S + 'static, take: impl FnMut(T) + 'static)
where
    T: 'static,
    S: Stream<Item = T> + Unpin + 'static,
{
    let take = use_hook(|| Rc::new(RefCell::new(take)));
    use_future(move || {
        let mut stream = subscribe();
        let take = take.clone();
        async move {
            while let Some(item) = stream.next().await {
                (take.borrow_mut())(item);
            }
        }
    });
}

/// Whether two handles to a service are the same one: how a screen's
/// services compare as props (an `Arc<dyn Service>` has no `PartialEq`),
/// so the screen re-renders when it is handed another service and not
/// otherwise.
pub fn same_handle<T: ?Sized>(a: &std::sync::Arc<T>, b: &std::sync::Arc<T>) -> bool {
    std::sync::Arc::ptr_eq(a, b)
}
