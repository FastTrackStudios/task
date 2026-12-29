//! The theme: the token sheets Task's screens are drawn with, carried over
//! from old Task, and the provider that sets them on the page.
//!
//! - `fts-theme.css` is architect-ui's canonical token sheet, as it was.
//! - `task-theme.css` is Task's departures from it: nine Obsidian dark tokens
//!   and the purple, and which palette is on (`data-theme` on the page).
//! - `tailwind.css` is the one Tailwind input an app compiles.
//!
//! Dark is the look Task opens with, whatever the system says; Settings
//! changes it ([`use_theme`]), and the device keeps the choice.
//!
//! Tailwind reads them from disk, so an app builds `TAILWIND_INPUT`'s file;
//! the consts here are for hosts that can't (a test, a Blitz renderer that
//! wants the raw tokens).

use dioxus::prelude::*;

use crate::{Device, device::use_device};

/// Where a device keeps the palette the person chose.
pub const THEME_KEY: &str = "task.theme";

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

/// Which palette is on: the system's, or one chosen. Dark unless the person
/// says otherwise: a computer set to light still opens Task dark.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ThemeMode {
    System,
    Light,
    #[default]
    Dark,
}

impl ThemeMode {
    /// Every choice, in the order Settings offers them.
    pub const ALL: [ThemeMode; 3] = [ThemeMode::Dark, ThemeMode::Light, ThemeMode::System];

    /// The `data-theme` the page carries (`system` leaves the choice to the
    /// browser's colour scheme).
    pub fn attribute(self) -> &'static str {
        match self {
            ThemeMode::System => "system",
            ThemeMode::Light => "light",
            ThemeMode::Dark => "dark",
        }
    }

    /// The choice an [`attribute`](ThemeMode::attribute) names, which is how
    /// a device keeps it.
    pub fn from_attribute(text: &str) -> Option<ThemeMode> {
        ThemeMode::ALL.into_iter().find(|mode| mode.attribute() == text)
    }

    /// Its name in Settings.
    pub fn label(self) -> &'static str {
        match self {
            ThemeMode::System => "System",
            ThemeMode::Light => "Light",
            ThemeMode::Dark => "Dark",
        }
    }
}

/// The palette that is on, for whoever draws with it or changes it. Held in
/// context by `KitProvider`; [`use_theme`] asks for it.
#[derive(Clone, Copy, PartialEq)]
pub struct Theme(Signal<ThemeMode>);

impl Theme {
    /// The one this device keeps, else `otherwise`. In a component: the
    /// signal lives as long as it does.
    pub fn kept(device: &Device, otherwise: ThemeMode) -> Theme {
        let kept = device.get(THEME_KEY).and_then(|text| ThemeMode::from_attribute(&text));
        Theme(Signal::new(kept.unwrap_or(otherwise)))
    }

    /// The palette now; reading it follows it.
    pub fn mode(self) -> ThemeMode {
        *self.0.read()
    }

    /// Change it, and keep the choice on `device`.
    pub fn choose(mut self, device: &Device, mode: ThemeMode) {
        device.set(THEME_KEY, mode.attribute());
        self.0.set(mode);
    }
}

/// The palette that is on, and what changes it.
pub fn use_theme() -> (Theme, Callback<ThemeMode>) {
    let theme = use_context::<Theme>();
    let device = use_device();
    let choose = use_callback(move |mode: ThemeMode| theme.choose(&device, mode));
    (theme, choose)
}

/// The script that tells the whole page: `ThemeProvider`'s element is inside
/// it, and what is outside (the page behind an overscroll, the browser's own
/// controls and address bar) follows the root element.
fn page_script(mode: ThemeMode) -> String {
    format!(
        "document.documentElement.dataset.theme = '{}';\
         const bar = document.querySelector('meta[name=\"theme-color\"]');\
         if (bar) bar.content = getComputedStyle(document.documentElement).backgroundColor;",
        mode.attribute()
    )
}

/// The page every screen sits on: background, foreground and font from the
/// tokens.
#[component]
pub fn ThemeProvider(#[props(default)] mode: ThemeMode, children: Element) -> Element {
    use_effect(use_reactive((&mode,), |(mode,)| {
        let _ = document::eval(&page_script(mode));
    }));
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

    /// Every palette the page can be told has its tokens in the sheet, and
    /// dark is what a page that was told nothing gets.
    #[test]
    fn each_choice_is_in_the_sheet_and_dark_is_the_default() {
        for mode in ThemeMode::ALL {
            let selector = format!("[data-theme=\"{}\"]", mode.attribute());
            assert!(TASK_THEME_CSS.contains(&selector), "task-theme.css lacks `{selector}`");
            assert_eq!(ThemeMode::from_attribute(mode.attribute()), Some(mode));
        }
        assert_eq!(ThemeMode::default(), ThemeMode::Dark);
        assert!(TASK_THEME_CSS.contains(":root,\n[data-theme=\"dark\"] {"));
        assert_eq!(ThemeMode::from_attribute("sepia"), None);
    }

    #[test]
    fn the_input_names_both_sheets() {
        assert!(TAILWIND_INPUT.contains("./fts-theme.css") && TAILWIND_INPUT.contains("./task-theme.css"));
    }
}
