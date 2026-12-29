//! What each colour looks like, and the few shapes the views share. The six
//! solid colours are old Task's: a day is read by them from across a desk.

use event::Color;

/// A block or a bar: solid, white on it, a lighter edge down the left.
pub fn tone(color: Color) -> &'static str {
    match color {
        Color::Neutral => "border-slate-300 bg-slate-600/90 text-white hover:bg-slate-600 hover:ring-1 hover:ring-slate-300/60",
        Color::Primary => "border-violet-300 bg-violet-600/90 text-white hover:bg-violet-600 hover:ring-1 hover:ring-violet-300/60",
        Color::Success => "border-emerald-300 bg-emerald-600/90 text-white hover:bg-emerald-600 hover:ring-1 hover:ring-emerald-300/60",
        Color::Warning => "border-amber-300 bg-amber-600/90 text-white hover:bg-amber-600 hover:ring-1 hover:ring-amber-200/60",
        Color::Danger => "border-rose-300 bg-rose-600/90 text-white hover:bg-rose-600 hover:ring-1 hover:ring-rose-300/60",
        Color::Info => "border-sky-300 bg-sky-600/90 text-white hover:bg-sky-600 hover:ring-1 hover:ring-sky-300/60",
    }
}

/// The thin bar beside a row of the planner.
pub fn stripe(color: Color) -> &'static str {
    match color {
        Color::Neutral => "bg-foreground/30",
        Color::Primary => "bg-primary",
        Color::Success => "bg-emerald-400",
        Color::Warning => "bg-amber-400",
        Color::Danger => "bg-rose-400",
        Color::Info => "bg-sky-400",
    }
}

/// `minute` of a day as the per cent of it that has passed: how far down a
/// column it is, whatever height the column has.
pub fn down(minute: u16) -> String {
    format!("{:.3}", f64::from(minute) / 14.4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_minute_is_a_share_of_the_day() {
        assert_eq!([0, 720, 1080, 1440].map(down), ["0.000", "50.000", "75.000", "100.000"]);
    }
}
