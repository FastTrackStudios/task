//! The top of the to-dos: the title, the chips, the list or board switch, and
//! the filter and display panels. A phone has kit's section header with a
//! filter button and the rest behind its "..."; a desk has it all in a row.
//! The filters that are on stay in sight under it, each with its way off.

use dioxus::prelude::*;
use kit::{
    section_header::{SectionHeader, SectionMenuItem},
    sheet::{SheetGroup, SheetToggle},
};
use lucide_dioxus::{Check, FolderKanban, Keyboard, List, ListFilter, Search, SlidersHorizontal, SquareKanban, X};
use project::ProjectId;

use crate::{
    Layout,
    board::{Facet, Filters, LOCATIONS, Sort, View, pick_label},
    panel::{Caption, Field, Panel, Pick, UNDER_HEADER, use_typing},
};

/// Which panel of the header is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HeaderPanel {
    Filter,
    Display,
}

/// The title and its controls. `note` is the line under the title on a desk.
#[component]
pub(crate) fn Header(
    filters: Filters,
    layout: Layout,
    note: String,
    on_change: EventHandler<Filters>,
    on_layout: EventHandler<Layout>,
    on_panel: EventHandler<HeaderPanel>,
    on_help: EventHandler<()>,
    #[props(default)] on_projects: Option<EventHandler<()>>,
) -> Element {
    let on = filters.on();
    let board = layout == Layout::Board;
    let other = if board { Layout::List } else { Layout::Board };
    let other_icon = if board {
        rsx! { List { size: 18 } }
    } else {
        rsx! { SquareKanban { size: 18 } }
    };
    let (active, relevant, viewed) = (filters.clone(), filters.clone(), filters.clone());
    rsx! {
        div { class: "md:hidden",
            SectionHeader {
                title: "To-dos",
                action: rsx! { Search { size: 20 } },
                action_label: "Search and filter",
                action_text: (on > 0).then(|| on.to_string()),
                on_action: move |()| on_panel.call(HeaderPanel::Filter),
                if let Some(projects) = on_projects {
                    SectionMenuItem {
                        label: "Projects",
                        icon: rsx! { FolderKanban { size: 18 } },
                        on_click: move |()| projects.call(()),
                    }
                }
                SectionMenuItem {
                    label: if board { "Show as a list" } else { "Show as a board" },
                    icon: other_icon,
                    on_click: move |()| on_layout.call(other),
                }
                SectionMenuItem {
                    label: "Display options",
                    icon: rsx! { SlidersHorizontal { size: 18 } },
                    on_click: move |()| on_panel.call(HeaderPanel::Display),
                }
            }
            if !board {
                Views { on: filters.view, on_view: move |view| on_change.call(Filters { view, ..viewed.clone() }) }
            }
        }
        header { class: "hidden items-center gap-2 md:flex",
            div { class: "mr-auto flex min-w-0 flex-col",
                h1 { class: "truncate text-[28px] font-bold leading-[34px] tracking-[-0.02em] text-foreground", "To-dos" }
                p { class: "truncate text-xs tabular-nums text-muted-foreground", "{note}" }
            }
            div { class: "hidden items-center gap-2 lg:flex",
                if !board {
                    Chip {
                        label: "Active",
                        on: filters.active,
                        on_toggle: move |on| on_change.call(Filters { active: on, ..active.clone() }),
                    }
                }
                Chip {
                    label: "Relevant",
                    on: filters.relevant,
                    on_toggle: move |on| on_change.call(Filters { relevant: on, ..relevant.clone() }),
                }
            }
            HeaderButton { label: "Filter", count: on, on_press: move |()| on_panel.call(HeaderPanel::Filter), ListFilter { size: 15 } }
            HeaderButton { label: "Display", on_press: move |()| on_panel.call(HeaderPanel::Display), SlidersHorizontal { size: 15 } }
            Switcher { layout, on_layout }
            div { class: "pointer-coarse:hidden",
                button {
                    r#type: "button",
                    class: "flex size-9 items-center justify-center rounded-lg text-muted-foreground transition-colors hover:bg-accent hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring",
                    aria_label: "Keyboard shortcuts",
                    title: "Keyboard shortcuts",
                    onclick: move |_| on_help.call(()),
                    Keyboard { size: 16 }
                }
            }
        }
    }
}

/// Which to-dos, as words under a phone's title.
#[component]
fn Views(on: View, on_view: EventHandler<View>) -> Element {
    rsx! {
        div { class: "flex h-11 items-center gap-[22px] px-5", role: "group", aria_label: "Which to-dos",
            for view in View::ALL {
                button {
                    key: "{view.word()}",
                    r#type: "button",
                    class: if view == on { "h-11 text-base font-semibold text-foreground active:opacity-60" } else { "h-11 text-base font-medium text-foreground/45 active:opacity-60" },
                    aria_pressed: if view == on { "true" } else { "false" },
                    onclick: move |_| on_view.call(view),
                    "{view.label()}"
                }
            }
        }
    }
}

/// A chip that is on or off.
#[component]
fn Chip(label: String, on: bool, on_toggle: EventHandler<bool>) -> Element {
    let tone = if on {
        "border-primary/40 bg-primary/15 text-foreground"
    } else {
        "border-border text-muted-foreground hover:bg-accent hover:text-foreground"
    };
    rsx! {
        button {
            r#type: "button",
            class: "inline-flex h-9 items-center rounded-full border px-3 text-[13px] transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring pointer-coarse:h-11 {tone}",
            aria_pressed: "{on}",
            onclick: move |_| on_toggle.call(!on),
            "{label}"
        }
    }
}

/// A button of the header on a desk, with how many are on behind it.
#[component]
fn HeaderButton(label: String, #[props(default)] count: usize, on_press: EventHandler<()>, children: Element) -> Element {
    rsx! {
        button {
            r#type: "button",
            class: "flex h-9 min-w-9 items-center justify-center gap-1.5 rounded-lg border border-border px-2.5 text-[13px] text-muted-foreground transition-colors hover:bg-accent hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring pointer-coarse:h-11 pointer-coarse:min-w-11",
            aria_label: "{label}",
            aria_haspopup: "dialog",
            title: "{label}",
            onclick: move |_| on_press.call(()),
            {children}
            span { class: "hidden lg:inline", "{label}" }
            if count > 0 {
                span { class: "flex h-4 min-w-4 items-center justify-center rounded-full bg-primary px-1 text-[10px] font-semibold tabular-nums text-primary-foreground",
                    "{count}"
                }
            }
        }
    }
}

/// List or board.
#[component]
fn Switcher(layout: Layout, on_layout: EventHandler<Layout>) -> Element {
    let sides = [(Layout::List, "List"), (Layout::Board, "Board")];
    rsx! {
        div {
            class: "flex h-9 items-center rounded-lg bg-muted/60 p-0.5 pointer-coarse:h-11",
            role: "group",
            aria_label: "Layout",
            for (side, label) in sides {
                button {
                    key: "{label}",
                    r#type: "button",
                    class: if side == layout {
                        "flex h-full min-w-9 items-center justify-center gap-1.5 rounded-md bg-background px-2.5 text-[13px] font-medium text-foreground shadow-sm focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring pointer-coarse:min-w-11"
                    } else {
                        "flex h-full min-w-9 items-center justify-center gap-1.5 rounded-md px-2.5 text-[13px] text-muted-foreground transition-colors hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring pointer-coarse:min-w-11"
                    },
                    aria_label: "{label}",
                    aria_pressed: "{side == layout}",
                    title: "{label}",
                    onclick: move |_| on_layout.call(side),
                    if side == Layout::Board {
                        SquareKanban { size: 15 }
                    } else {
                        List { size: 15 }
                    }
                    span { class: "hidden lg:inline", "{label}" }
                }
            }
        }
    }
}

/// What narrows the list now, each with its way off, and Clear for all of it.
/// `count` is how many to-dos are left.
#[component]
pub(crate) fn ActiveFilters(filters: Filters, names: Vec<(ProjectId, String)>, count: usize, on_change: EventHandler<Filters>) -> Element {
    let search = filters.search.trim();
    let (searching, quoted) = (!search.is_empty(), format!("\"{search}\""));
    let picks: Vec<(String, String)> = filters.picks.iter().map(|key| (pick_label(key, &names), key.clone())).collect();
    let (unsearched, cleared) = (
        Filters {
            search: String::new(),
            ..filters.clone()
        },
        filters.cleared(),
    );
    let left = if count == 1 {
        "1 to-do".to_string()
    } else {
        format!("{count} to-dos")
    };
    rsx! {
        div { class: "flex flex-wrap items-center gap-x-4 gap-y-1 px-5 md:gap-2 md:px-1",
            if searching {
                FilterChip { label: quoted, on_remove: move |()| on_change.call(unsearched.clone()) }
            }
            for (label, key) in picks {
                FilterChip {
                    key: "{key}",
                    label,
                    on_remove: {
                        let without = filters.with_pick(&key, false);
                        move |()| on_change.call(without.clone())
                    },
                }
            }
            span { class: "px-1 text-[13px] tabular-nums text-muted-foreground", "{left}" }
            button {
                r#type: "button",
                class: "tap rounded-md py-1 text-[15px] font-medium text-foreground transition-colors md:px-2 md:text-[13px] md:hover:bg-accent focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring",
                onclick: move |_| on_change.call(cleared.clone()),
                "Clear"
            }
        }
    }
}

/// One filter that is on: a press takes it off.
#[component]
fn FilterChip(label: String, on_remove: EventHandler<()>) -> Element {
    rsx! {
        button {
            r#type: "button",
            class: "tap inline-flex h-9 min-w-0 max-w-[16rem] items-center gap-1.5 text-[15px] text-lilac transition-colors active:opacity-60 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring md:h-8 md:rounded-full md:border md:border-primary/40 md:bg-primary/15 md:pl-3 md:pr-2.5 md:text-[13px] md:text-foreground md:hover:bg-primary/25",
            aria_label: "Remove filter {label}",
            onclick: move |_| on_remove.call(()),
            span { class: "truncate", "{label}" }
            span { class: "shrink-0 text-muted-foreground", X { size: 13 } }
        }
    }
}

/// The filter panel: words to look for, then what to pick, by project, tag,
/// context and priority.
#[component]
pub(crate) fn FilterPanel(filters: Filters, facets: Vec<Facet>, on_change: EventHandler<Filters>, on_close: EventHandler<()>) -> Element {
    let (searched, cleared) = (filters.clone(), filters.cleared());
    let typing = use_typing(|| filters.search.clone());
    let on = filters.on();
    rsx! {
        Panel { title: "Filter", place: UNDER_HEADER, typing: true, on_close,
            Field {
                typing,
                placeholder: "Search to-dos",
                on_input: move |words: String| on_change.call(Filters { search: words, ..searched.clone() }),
                on_enter: move |()| on_close.call(()),
            }
            for (title, entries) in facets {
                FacetGroup { key: "{title}", title, entries, filters: filters.clone(), on_change }
            }
            if on > 0 {
                div { class: "flex justify-center pt-3",
                    Pick {
                        label: "Clear",
                        on: false,
                        on_pick: move |()| {
                            typing.write(String::new());
                            on_change.call(cleared.clone());
                        },
                    }
                }
            }
        }
    }
}

/// How many entries of a facet show before "Show all": a year of projects is
/// not a filter to scroll past.
const FACET_PAGE: usize = 8;

/// The entries of a facet to draw: the first few, and any picked one.
fn facet_rows(entries: &[(String, String)], filters: &Filters, all: bool) -> Vec<(String, String)> {
    entries
        .iter()
        .enumerate()
        .filter(|(at, (key, _))| all || *at < FACET_PAGE || filters.picks.contains(key))
        .map(|(_, entry)| entry.clone())
        .collect()
}

#[component]
fn FacetGroup(title: &'static str, entries: Vec<(String, String)>, filters: Filters, on_change: EventHandler<Filters>) -> Element {
    let mut all = use_signal(|| false);
    let rows = facet_rows(&entries, &filters, all());
    let hidden = entries.len() - rows.len();
    rsx! {
        Caption { label: title }
        div { role: "group", aria_label: "{title}",
            for (key, label) in rows {
                Tick {
                    key: "{key}",
                    label,
                    on: filters.picks.contains(&key),
                    on_toggle: {
                        let (filters, key) = (filters.clone(), key.clone());
                        move |on| on_change.call(filters.with_pick(&key, on))
                    },
                }
            }
            if hidden > 0 {
                button {
                    r#type: "button",
                    class: "flex min-h-11 w-full items-center rounded-lg px-3 text-left text-[15px] text-muted-foreground active:bg-foreground/[0.06] md:min-h-8 md:px-2.5 md:text-[13px] md:hover:bg-accent",
                    onclick: move |_| all.set(true),
                    "Show {hidden} more"
                }
            }
        }
    }
}

/// One entry to tick.
#[component]
fn Tick(label: String, on: bool, on_toggle: EventHandler<bool>) -> Element {
    let look = if on {
        "border-primary bg-primary text-primary-foreground"
    } else {
        "border-muted-foreground/50"
    };
    rsx! {
        button {
            r#type: "button",
            role: "checkbox",
            aria_checked: "{on}",
            class: "flex min-h-[54px] w-full items-center gap-3 rounded-lg px-2 text-left text-[17px] text-foreground active:bg-foreground/5 focus-visible:bg-accent focus-visible:outline-none md:min-h-8 md:gap-2.5 md:px-2.5 md:text-[13px] md:hover:bg-accent",
            onclick: move |_| on_toggle.call(!on),
            span { class: "flex size-5 shrink-0 items-center justify-center rounded-md border md:size-4 md:rounded {look}",
                if on {
                    Check { size: 12, stroke_width: 3 }
                }
            }
            span { class: "min-w-0 flex-1 truncate", "{label}" }
        }
    }
}

/// The display panel: the order, where I am, and the two chips a phone has no
/// room for.
#[component]
pub(crate) fn DisplayPanel(filters: Filters, layout: Layout, on_change: EventHandler<Filters>, on_close: EventHandler<()>) -> Element {
    let places: Vec<(String, String)> = std::iter::once((String::new(), "Anywhere".to_string()))
        .chain(LOCATIONS.iter().map(|place| (place.to_string(), format!("@{place}"))))
        .collect();
    let (relevant, completed) = (filters.clone(), filters.clone());
    rsx! {
        Panel { title: "Display", place: UNDER_HEADER, on_close,
            Caption { label: "Sort by" }
            div { class: "flex flex-wrap gap-x-[22px] px-2 md:gap-2 md:px-1",
                for sort in Sort::ALL {
                    Pick {
                        key: "{sort.word()}",
                        label: sort.label(),
                        on: filters.sort == sort,
                        on_pick: {
                            let filters = filters.clone();
                            move |()| on_change.call(Filters { sort, ..filters.clone() })
                        },
                    }
                }
            }
            Caption { label: "I'm at" }
            div { class: "flex flex-wrap gap-x-[22px] px-2 md:gap-2 md:px-1",
                for (place, label) in places {
                    Pick {
                        key: "{label}",
                        label,
                        on: filters.location == place,
                        on_pick: {
                            let next = Filters { location: place, ..filters.clone() };
                            move |()| on_change.call(next.clone())
                        },
                    }
                }
            }
            div { class: "pt-4",
                SheetGroup {
                    SheetToggle {
                        label: "Only what fits here and now",
                        on: filters.relevant,
                        on_toggle: move |on| on_change.call(Filters { relevant: on, ..relevant.clone() }),
                    }
                    if layout == Layout::List {
                        SheetToggle {
                            label: "Completed",
                            on: !filters.active,
                            on_toggle: move |on: bool| on_change.call(Filters { active: !on, ..completed.clone() }),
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

    #[test]
    fn a_long_facet_shows_a_few_and_what_is_picked() {
        let entries: Vec<(String, String)> = (0..20).map(|at| (format!("proj:{at}"), format!("Project {at}"))).collect();
        let filters = Filters::default().with_pick("proj:15", true);
        let rows = facet_rows(&entries, &filters, false);
        assert_eq!(rows.len(), FACET_PAGE + 1);
        assert_eq!(rows.last().map(|(key, _)| key.as_str()), Some("proj:15"));
        assert_eq!(facet_rows(&entries, &filters, true).len(), 20);
    }
}
