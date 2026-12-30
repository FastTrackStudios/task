//! What this device remembers of the to-do screen: the chips, the picks, the
//! search and the order, whether it is a list or a board, where I am, what is
//! folded, and the words on the add line. Kept in the device store, never in a
//! document: a phone at home and a desk at the studio each keep their own.

use std::collections::{BTreeMap, BTreeSet};

use kit::Device;

use crate::{
    Layout,
    board::{Filters, Sort, View},
};

const VIEW: &str = "todo.view";
const ACTIVE: &str = "todo.filter.active";
const RELEVANT: &str = "todo.filter.relevant";
const PICKS: &str = "todo.filter.picks";
const SEARCH: &str = "todo.filter.search";
const LOCATION: &str = "todo.location";
const SORT: &str = "todo.sort";
const LAYOUT: &str = "todo.layout";
const FOLDS: &str = "todo.folds";
const WORDS: &str = "todo.add.words";

/// The filters as they were left on this device.
pub fn filters(device: &Device) -> Filters {
    Filters {
        view: View::from_word(&device.get(VIEW).unwrap_or_default()),
        active: device.flag(ACTIVE, true),
        relevant: device.flag(RELEVANT, true),
        location: device.get(LOCATION).unwrap_or_default(),
        picks: device
            .get(PICKS)
            .unwrap_or_default()
            .lines()
            .filter(|pick| !pick.is_empty())
            .map(str::to_string)
            .collect::<BTreeSet<_>>(),
        search: device.get(SEARCH).unwrap_or_default(),
        sort: Sort::from_word(&device.get(SORT).unwrap_or_default()),
    }
}

/// Keep the filters for the next visit.
pub fn keep_filters(device: &Device, filters: &Filters) {
    device.set(VIEW, filters.view.word());
    device.set_flag(ACTIVE, filters.active);
    device.set_flag(RELEVANT, filters.relevant);
    device.set(LOCATION, &filters.location);
    device.set(PICKS, &filters.picks.iter().cloned().collect::<Vec<_>>().join("\n"));
    device.set(SEARCH, &filters.search);
    device.set(SORT, filters.sort.word());
}

/// A list, or the board if that is how it was left.
pub fn layout(device: &Device) -> Layout {
    match device.get(LAYOUT).as_deref() {
        Some("board") => Layout::Board,
        _ => Layout::List,
    }
}

/// Keep the layout for the next visit.
pub fn keep_layout(device: &Device, layout: Layout) {
    let word = match layout {
        Layout::List => "list",
        Layout::Board => "board",
    };
    device.set(LAYOUT, word);
}

/// What is folded and what is open, by key. Only what differs from how it
/// starts is held, so it stays small however many to-dos come and go.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Folds(BTreeMap<String, bool>);

impl Folds {
    /// Whether `key` is open; `at_first` is how it is until it is touched.
    pub fn is_open(&self, key: &str, at_first: bool) -> bool {
        self.0.get(key).copied().unwrap_or(at_first)
    }

    /// The same with `key` the other way round.
    pub fn toggled(&self, key: &str, at_first: bool) -> Folds {
        let open = !self.is_open(key, at_first);
        let mut next = self.clone();
        if open == at_first {
            next.0.remove(key);
        } else {
            next.0.insert(key.to_string(), open);
        }
        next
    }

    /// As a device keeps them: a line each, `+key` open and `-key` folded.
    fn text(&self) -> String {
        self.0
            .iter()
            .map(|(key, open)| format!("{}{key}", if *open { '+' } else { '-' }))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn read(text: &str) -> Folds {
        Folds(
            text.lines()
                .filter_map(|line| {
                    line.strip_prefix('+')
                        .map(|key| (key.to_string(), true))
                        .or_else(|| line.strip_prefix('-').map(|key| (key.to_string(), false)))
                })
                .collect(),
        )
    }
}

/// What was folded on this device.
pub fn folds(device: &Device) -> Folds {
    Folds::read(&device.get(FOLDS).unwrap_or_default())
}

/// Keep what is folded for the next visit.
pub fn keep_folds(device: &Device, folds: &Folds) {
    device.set(FOLDS, &folds.text());
}

/// What was typed on the add line and not added yet: a look at another screen
/// does not cost the words.
pub fn words(device: &Device) -> String {
    device.get(WORDS).unwrap_or_default()
}

/// Keep what stands on the add line.
pub fn keep_words(device: &Device, words: &str) {
    device.set(WORDS, words);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_filters_come_back_as_they_were_left() {
        let device = Device::in_memory();
        assert_eq!(filters(&device), Filters::default(), "a new device starts with the defaults");
        let left = Filters {
            active: false,
            relevant: false,
            location: "studio".into(),
            search: "strings".into(),
            sort: Sort::Title,
            ..Filters::default()
        }
        .with_pick("proj:house", true)
        .with_pick("tag:two words", true);
        keep_filters(&device, &left);
        assert_eq!(filters(&device), left);
        keep_filters(&device, &left.cleared());
        assert!(filters(&device).picks.is_empty());
    }

    #[test]
    fn the_board_stays_the_board() {
        let device = Device::in_memory();
        assert_eq!(layout(&device), Layout::List);
        keep_layout(&device, Layout::Board);
        assert_eq!(layout(&device), Layout::Board);
    }

    #[test]
    fn a_fold_is_kept_only_while_it_differs() {
        let device = Device::in_memory();
        let folded = Folds::default().toggled("today", true).toggled("done", false);
        assert!(!folded.is_open("today", true) && folded.is_open("done", false));
        keep_folds(&device, &folded);
        assert_eq!(folds(&device), folded);
        assert_eq!(folded.toggled("today", true).toggled("done", false), Folds::default());
    }
}
