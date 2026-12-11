use super::*;

fn day(text: &str) -> Date {
    text.parse().expect("a date")
}

fn clock(hour: u8, minute: u8) -> TimeOfDay {
    TimeOfDay::new(hour, minute, 0).expect("a time")
}

fn item(id: &str, date: &str, span: Span) -> AppItem {
    AppItem {
        id: id.into(),
        app: "season".into(),
        title: id.into(),
        date: day(date),
        span,
        color: Color::Success,
        link: alloc::format!("season://x/{id}"),
    }
}

#[test]
fn a_span_that_runs_backwards_or_stands_still_is_not_one() {
    assert!(Span::timed(clock(18, 0), clock(19, 0)).is_some());
    assert_eq!(Span::timed(clock(19, 0), clock(18, 0)), None);
    assert_eq!(Span::timed(clock(18, 0), clock(18, 0)), None);
}

#[test]
fn a_day_reads_all_day_first_then_by_start_then_by_id() {
    let evening = Span::timed(clock(18, 0), clock(19, 0)).expect("a span");
    let morning = Span::timed(clock(8, 0), clock(9, 0)).expect("a span");
    let mut items = alloc::vec![
        item("c", "2026-12-12", Span::AllDay),
        item("b", "2026-12-11", evening),
        item("a", "2026-12-11", morning),
        item("z", "2026-12-11", Span::AllDay),
        item("y", "2026-12-11", Span::AllDay),
    ];
    in_order(&mut items);
    let ids: Vec<&str> = items.iter().map(|item| item.id.as_str()).collect();
    assert_eq!(ids, ["y", "z", "a", "b", "c"]);
}
