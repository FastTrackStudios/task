//! The fake keeps the contract's promises.

use std::sync::Arc;

use app_items::{AppItem, AppItems, Span};
use app_items_conformance::Seeded;
use app_items_fake::MemoryAppItems;
use event::Color;
use time::{Date, TimeOfDay};

fn dinner(date: &str) -> AppItem {
    AppItem {
        id: format!("fake:dinner:{date}"),
        app: "fake".into(),
        title: "Dinner".into(),
        date: date.parse().expect("a date"),
        span: Span::timed(TimeOfDay::new(18, 0, 0).expect("a time"), TimeOfDay::new(19, 0, 0).expect("a time")).expect("a span"),
        color: Color::Success,
        link: format!("fake://dinner/{date}"),
    }
}

/// Lets a shared store be the one the suite reads and the one `change` writes.
struct Shared(Arc<MemoryAppItems>);

impl AppItems for Shared {
    fn between(&self, first: Date, last: Date) -> Vec<AppItem> {
        self.0.between(first, last)
    }

    fn changes(&self) -> architect::Subscription<()> {
        self.0.changes()
    }
}

fn seeded() -> Seeded<Shared> {
    let store = Arc::new(MemoryAppItems::new());
    store.set(["2026-12-14", "2026-12-12", "2026-12-13", "2026-12-20"].map(dinner).to_vec());
    let changing = store.clone();
    Seeded {
        store: Shared(store),
        first: "2026-12-12".parse().expect("a date"),
        last: "2026-12-14".parse().expect("a date"),
        change: Box::new(move || changing.set(vec![dinner("2026-12-12"), dinner("2026-12-13")])),
    }
}

app_items_conformance::suite!(seeded);
