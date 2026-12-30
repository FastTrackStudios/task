//! The keys of a desk: one table, read by the listener, by Settings and by
//! the sheet `?` opens, so what is listed is what works.
//!
//! What a press means is [`read`], a pure function: a chord (`mod+k`, where
//! `mod` is Ctrl or Cmd), a key by itself (`c`), or two keys one after the
//! other (`g t`). A key never acts while a person is typing in a field or has
//! a dialog up, except the two that open capture from anywhere.

use dioxus::prelude::*;
use kit::components::Kbd;
use time::Instant;

use crate::Place;

/// What a key does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    Capture,
    Go(Place),
    /// Show or hide the side column.
    Column,
    /// Show the list of keys.
    Help,
}

/// One line of the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Binding {
    /// `mod+k`, `c`, or `g t`: a space is "then".
    pub keys: &'static str,
    pub does: KeyAction,
    /// What it does, in the list.
    pub label: &'static str,
    /// It acts while a field or a dialog has the keyboard too.
    pub anywhere: bool,
}

const fn key(keys: &'static str, does: KeyAction, label: &'static str) -> Binding {
    Binding {
        keys,
        does,
        label,
        anywhere: false,
    }
}

/// Every key of the app's own. A screen may have more of its own.
pub static BINDINGS: [Binding; 14] = [
    key("c", KeyAction::Capture, "Capture"),
    key("q", KeyAction::Capture, "Capture"),
    Binding {
        anywhere: true,
        ..key("mod+k", KeyAction::Capture, "Capture")
    },
    Binding {
        anywhere: true,
        ..key("mod+shift+f", KeyAction::Capture, "Capture")
    },
    key("g t", KeyAction::Go(Place::Today), "Today"),
    key("g i", KeyAction::Go(Place::Inbox), "Inbox"),
    key("g d", KeyAction::Go(Place::Todos), "To-dos"),
    key("g p", KeyAction::Go(Place::Projects), "Projects"),
    key("g c", KeyAction::Go(Place::Calendar), "Calendar"),
    key("g m", KeyAction::Go(Place::Timer), "Timer"),
    key("g s", KeyAction::Go(Place::Settings), "Settings"),
    key("mod+,", KeyAction::Go(Place::Settings), "Settings"),
    key("mod+\\", KeyAction::Column, "Side column"),
    key("?", KeyAction::Help, "These keys"),
];

/// How long the first of two keys is waited on, in seconds.
const WAIT: i64 = 2;

/// A key as it was pressed.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Press {
    /// The character it types, or its name (`Enter`).
    pub key: String,
    /// Ctrl or Cmd.
    pub command: bool,
    pub shift: bool,
    pub alt: bool,
    /// A person is typing in a field.
    pub field: bool,
    /// A dialog or a sheet is up.
    pub dialog: bool,
}

impl Press {
    /// How the table writes it. None for what the table never holds: a key
    /// with Alt (another alphabet's characters), a capital.
    fn chord(&self) -> Option<String> {
        let key = self.key.to_lowercase();
        if self.alt || (self.shift && !self.command && key != self.key) {
            return None;
        }
        let shift = if self.shift && self.command { "shift+" } else { "" };
        Some(if self.command { format!("mod+{shift}{key}") } else { key })
    }
}

/// The first of two keys, pressed and waited on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Begun {
    first: String,
    at: Instant,
}

/// What a press comes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Meaning {
    Nothing,
    /// The first of two keys: wait for the other.
    Wait(Begun),
    Do(KeyAction),
}

/// What `press` means at `now`, after the key that was `begun`, if one was.
pub fn read(press: &Press, begun: Option<&Begun>, now: Instant) -> Meaning {
    let Some(chord) = press.chord() else {
        return Meaning::Nothing;
    };
    let busy = press.field || press.dialog;
    let bound = |keys: &str| BINDINGS.iter().find(|binding| binding.keys == keys && (binding.anywhere || !busy));
    if let Some(first) = begun.filter(|begun| (0..=WAIT).contains(&(now.0 - begun.at.0)))
        && let Some(binding) = bound(&format!("{} {chord}", first.first))
    {
        return Meaning::Do(binding.does);
    }
    if let Some(binding) = bound(&chord) {
        return Meaning::Do(binding.does);
    }
    let begins = |binding: &Binding| binding.keys.split_once(' ').is_some_and(|(first, _)| first == chord);
    if !busy && BINDINGS.iter().any(begins) {
        return Meaning::Wait(Begun { first: chord, at: now });
    }
    Meaning::Nothing
}

/// The script that hears the keys, with the table's own written into it.
pub(crate) fn script() -> String {
    let first = |keys: &'static str| keys.split(' ').next().unwrap_or(keys);
    let own: Vec<&str> = BINDINGS.iter().map(|binding| first(binding.keys)).collect();
    let anywhere: Vec<&str> = BINDINGS
        .iter()
        .filter(|binding| binding.anywhere)
        .map(|binding| binding.keys)
        .collect();
    let pairs: Vec<&str> = BINDINGS
        .iter()
        .map(|binding| binding.keys)
        .filter(|keys| keys.contains(' '))
        .collect();
    let wait = WAIT * 1000;
    format!(
        "const own = {own:?};\nconst anywhere = {anywhere:?};\nconst pairs = {pairs:?};\nconst wait = {wait};\n{}",
        include_str!("keys.js")
    )
}

/// The table as a list: each thing once, with every way to it.
pub fn list() -> Vec<(&'static str, Vec<&'static str>)> {
    let mut rows: Vec<(&'static str, Vec<&'static str>)> = Vec::new();
    for binding in BINDINGS {
        match rows.iter_mut().find(|(label, _)| *label == binding.label) {
            Some((_, ways)) => ways.push(binding.keys),
            None => rows.push((binding.label, vec![binding.keys])),
        }
    }
    rows
}

/// What a key of the table is called on this computer.
fn cap(key: &str) -> String {
    match key {
        "mod" if cfg!(target_os = "macos") => "Cmd".to_string(),
        "mod" => "Ctrl".to_string(),
        "shift" => "Shift".to_string(),
        key => key.to_uppercase(),
    }
}

/// The list of keys, as rows: for Settings and for the sheet `?` opens.
#[component]
pub fn KeyList() -> Element {
    rsx! {
        ul { class: "flex flex-col divide-y divide-foreground/[0.06]", "data-testid": "keys",
            for (label , ways) in list() {
                li { key: "{label}", class: "flex min-h-11 flex-wrap items-center justify-between gap-x-6 gap-y-1 px-4 py-2 text-[15px] text-foreground",
                    span { "{label}" }
                    span { class: "flex flex-wrap items-center justify-end gap-x-4 gap-y-1",
                        for way in ways {
                            span { key: "{way}", class: "flex items-center gap-1",
                                for (at , chord) in way.split(' ').enumerate() {
                                    if at > 0 {
                                        span { class: "px-0.5 text-xs text-muted-foreground", "then" }
                                    }
                                    for one in chord.split('+') {
                                        Kbd { key: "{at}-{one}", "{cap(one)}" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: Instant = Instant(1_000);

    fn plain(key: &str) -> Press {
        Press {
            key: key.to_string(),
            ..Press::default()
        }
    }

    fn command(key: &str) -> Press {
        Press {
            command: true,
            ..plain(key)
        }
    }

    fn after_g(key: &str, seconds: i64) -> Meaning {
        let Meaning::Wait(begun) = read(&plain("g"), None, NOW) else {
            panic!("g is the first of two")
        };
        read(&plain(key), Some(&begun), Instant(NOW.0 + seconds))
    }

    #[test]
    fn a_key_captures_and_two_keys_go_somewhere() {
        assert_eq!(read(&plain("c"), None, NOW), Meaning::Do(KeyAction::Capture));
        assert_eq!(read(&plain("q"), None, NOW), Meaning::Do(KeyAction::Capture));
        for (key, place) in [
            ("t", Place::Today),
            ("i", Place::Inbox),
            ("d", Place::Todos),
            ("p", Place::Projects),
            ("c", Place::Calendar),
            ("m", Place::Timer),
            ("s", Place::Settings),
        ] {
            assert_eq!(after_g(key, 1), Meaning::Do(KeyAction::Go(place)), "g then {key}");
        }
        assert_eq!(after_g("x", 1), Meaning::Nothing);
        assert_eq!(after_g("q", 1), Meaning::Do(KeyAction::Capture), "no pair: q by itself");
        assert!(matches!(after_g("g", 1), Meaning::Wait(_)), "g again begins again");
        assert_eq!(read(&plain("t"), None, NOW), Meaning::Nothing, "a screen's own");
    }

    #[test]
    fn the_first_of_two_keys_is_forgotten_after_a_while() {
        assert_eq!(after_g("c", WAIT + 1), Meaning::Do(KeyAction::Capture), "c by itself again");
        assert_eq!(after_g("t", WAIT + 1), Meaning::Nothing);
    }

    #[test]
    fn ctrl_and_cmd_have_their_own_and_leave_the_browsers() {
        assert_eq!(read(&command("k"), None, NOW), Meaning::Do(KeyAction::Capture));
        assert_eq!(read(&command(","), None, NOW), Meaning::Do(KeyAction::Go(Place::Settings)));
        assert_eq!(read(&command("\\"), None, NOW), Meaning::Do(KeyAction::Column));
        let find = Press {
            shift: true,
            ..command("F")
        };
        assert_eq!(read(&find, None, NOW), Meaning::Do(KeyAction::Capture));
        for key in ["c", "f", "q", "t", "z"] {
            assert_eq!(read(&command(key), None, NOW), Meaning::Nothing, "Ctrl+{key}");
        }
    }

    #[test]
    fn typing_is_never_taken_and_capture_is_reached_from_anywhere() {
        for (field, dialog) in [(true, false), (false, true), (true, true)] {
            let there = |press: Press| Press { field, dialog, ..press };
            for key in ["c", "q", "g", "?"] {
                assert_eq!(read(&there(plain(key)), None, NOW), Meaning::Nothing, "{key}");
            }
            assert_eq!(read(&there(command(",")), None, NOW), Meaning::Nothing);
            assert_eq!(read(&there(command("k")), None, NOW), Meaning::Do(KeyAction::Capture));
        }
    }

    #[test]
    fn a_question_mark_needs_shift_and_a_capital_is_not_ours() {
        let shifted = |key: &str| Press { shift: true, ..plain(key) };
        assert_eq!(read(&shifted("?"), None, NOW), Meaning::Do(KeyAction::Help));
        assert_eq!(read(&shifted("C"), None, NOW), Meaning::Nothing);
        let alt = Press { alt: true, ..plain("c") };
        assert_eq!(read(&alt, None, NOW), Meaning::Nothing);
    }

    #[test]
    fn no_two_lines_are_the_same_keys_and_the_list_names_each_thing_once() {
        for (at, one) in BINDINGS.iter().enumerate() {
            assert!(BINDINGS[at + 1..].iter().all(|other| other.keys != one.keys), "{} twice", one.keys);
        }
        let list = list();
        assert_eq!(list[0], ("Capture", vec!["c", "q", "mod+k", "mod+shift+f"]));
        assert_eq!(list.iter().map(|(_, ways)| ways.len()).sum::<usize>(), BINDINGS.len());
    }

    #[test]
    fn the_script_is_told_the_tables_keys() {
        let script = script();
        assert!(script.starts_with("const own = [\"c\", \"q\", \"mod+k\""), "{script}");
        assert!(script.contains("\"mod+\\\\\""), "a backslash is escaped");
        assert!(script.contains("const anywhere = [\"mod+k\", \"mod+shift+f\"];"));
        assert!(script.contains("const pairs = [\"g t\", \"g i\"") && script.contains("const wait = 2000;"));
    }
}
