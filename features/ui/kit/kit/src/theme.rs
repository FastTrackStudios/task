//! The theme: the token sheets Task's screens are drawn with, carried over
//! from old Task, and the provider that sets them on the page.
//!
//! - `fts-theme.css` is architect-ui's canonical token sheet, as it was.
//! - `task-theme.css` is Task's nine departures from it (Obsidian dark).
//! - `tailwind.css` is the one Tailwind input an app compiles.
//!
//! Tailwind reads them from disk, so an app builds `TAILWIND_INPUT`'s file;
//! the consts here are for hosts that can't (a test, a Blitz renderer that
//! wants the raw tokens).

use dioxus::prelude::*;

/// The canonical FTS design tokens, as written.
pub const FTS_THEME_CSS: &str = include_str!("../assets/fts-theme.css");

/// Task's overrides of them.
pub const TASK_THEME_CSS: &str = include_str!("../assets/task-theme.css");

/// The Tailwind input an app compiles to its stylesheet.
pub const TAILWIND_INPUT: &str = include_str!("../assets/tailwind.css");

/// Task's nine dark tokens, the runtime twin of `task-theme.css`: name and
/// value, for a host that sets custom properties itself.
pub const OBSIDIAN_DARK: [(&str, &str); 9] = [
    ("--background", "#1e1e1e"),
    ("--foreground", "#dadada"),
    ("--card", "#161616"),
    ("--card-foreground", "#dadada"),
    ("--popover", "#1e1e1e"),
    ("--popover-foreground", "#dadada"),
    ("--primary", "#7f6df2"),
    ("--primary-foreground", "oklch(0.985 0 0)"),
    ("--sidebar", "#161616"),
];

/// Which palette is on: the system's, or one chosen.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeMode {
    /// The `data-theme` the page carries (`system` leaves the choice to the
    /// browser's colour scheme).
    pub fn attribute(self) -> &'static str {
        match self {
            ThemeMode::System => "system",
            ThemeMode::Light => "light",
            ThemeMode::Dark => "dark",
        }
    }
}

/// The page every screen sits on: background, foreground and font from the
/// tokens.
#[component]
pub fn ThemeProvider(#[props(default)] mode: ThemeMode, children: Element) -> Element {
    rsx! {
        div {
            class: "min-h-full bg-background font-sans text-foreground antialiased",
            "data-theme": mode.attribute(),
            {children}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The runtime tokens and the sheet say the same thing (the sheet is
    /// the one Tailwind reads; this list is the one a host sets).
    #[test]
    fn the_runtime_tokens_match_the_sheet() {
        for (name, value) in OBSIDIAN_DARK {
            let line = format!("{name}: {value};");
            assert!(TASK_THEME_CSS.contains(&line), "task-theme.css lacks `{line}`");
        }
    }

    #[test]
    fn the_input_names_both_sheets() {
        assert!(TAILWIND_INPUT.contains("./fts-theme.css") && TAILWIND_INPUT.contains("./task-theme.css"));
    }
}
