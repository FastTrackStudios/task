//! A section's top bar, the Linear iOS way: the section's name, large,
//! on the left; on the right one pill holding the section's **main
//! action** (compose an issue, process the inbox) and a **⋯** that opens
//! everything else the section offers — Filter, Display options, and
//! whatever is particular to it.
//!
//! The ⋯ menu's items are children ([`SectionMenuItem`]), so each page
//! says what is in its own menu; an item closes the menu when picked.
//!
//! On a phone the head is one row of 56px: the name, and at most two plain
//! symbols with nothing round them. An action's words are a small violet
//! number or word beside its symbol there, and the ⋯ menu is a sheet from the
//! bottom.
//!
//! A phone has no rail, so its way to Settings is here, on every page: the
//! last item of the ⋯ menu, or a button of its own on a page with no menu
//! ([`More`]). The shell says where it leads ([`SettingsDoor`]).

use dioxus::prelude::*;
use lucide_dioxus::{Ellipsis, Settings};

/// The way to Settings, provided by the shell for the headers inside it.
/// Without one (a test, a gallery) a header draws none.
#[derive(Clone, Copy, PartialEq)]
pub struct SettingsDoor(pub EventHandler<()>);

/// What the header holds beside its main action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum More {
    /// The ⋯ and its items, with Settings last on a phone.
    #[default]
    Menu,
    /// A page with nothing in its menu: on a phone, the button to Settings;
    /// on a desk, nothing.
    Settings,
    /// Nothing at all (Settings itself).
    Nothing,
}

/// Whether the ⋯ menu is open — shared with its items so a pick closes it.
#[derive(Clone, Copy)]
struct MenuOpen(Signal<bool>);

/// A symbol of the head: plain and 44px to touch on a phone, one of the
/// pill's from `md` up.
const SYMBOL: &str = "relative flex size-11 items-center justify-center text-foreground/70 active:opacity-60 max-md:[&_svg]:size-6 md:size-10 md:rounded-full md:text-foreground md:transition-transform md:duration-150 md:active:scale-90 md:active:bg-foreground/10 md:active:opacity-100";
/// The same with words beside it.
const SAID_SYMBOL: &str = "flex h-11 min-w-11 items-center justify-center gap-1 text-foreground/70 active:opacity-60 max-md:[&_svg]:size-6 md:h-10 md:min-w-0 md:gap-2 md:rounded-full md:pl-3 md:pr-3.5 md:text-[15px] md:font-semibold md:text-foreground md:transition-transform md:duration-150 md:active:scale-95 md:active:bg-foreground/10 md:active:opacity-100";

/// The header. `action` is the main action's icon, when there is one;
/// `action_label` names it for screen readers. `badge` marks the ⋯ (how many
/// filters narrow the view), so a filtered section is never a mystery.
#[component]
pub fn SectionHeader(
    title: String,
    #[props(default)] action: Option<Element>,
    #[props(default)] action_label: String,
    #[props(default)] on_action: Option<EventHandler<()>>,
    /// Show the action's words beside its icon ("Process 5") — for a
    /// section whose main action wants saying, not just showing.
    #[props(default)]
    action_text: Option<String>,
    #[props(default)] badge: usize,
    /// Something to lead with instead of the title — Schedule's week
    /// strip. The title is still the header's name for screen readers.
    #[props(default)]
    lead: Option<Element>,
    #[props(default)] more: More,
    /// The ⋯ menu's items.
    children: Element,
) -> Element {
    let mut open = use_signal(|| false);
    use_context_provider(|| MenuOpen(open));
    let door = try_use_context::<SettingsDoor>();
    let menu = more == More::Menu;
    let gear = door.filter(|_| more == More::Settings);
    // With only the gear in it, the pill is a phone's.
    let pill = if action.is_some() || menu { "flex" } else { "flex md:hidden" };
    rsx! {
        header {
            class: "relative flex h-14 items-center gap-2 pl-5 pr-2 md:h-auto md:justify-between md:gap-3 md:px-5 md:pb-2",
            onkeydown: move |event: KeyboardEvent| {
                if open() && event.key() == Key::Named(NamedKey::Escape) {
                    event.stop_propagation();
                    open.set(false);
                }
            },
            if let Some(lead) = lead {
                div { class: "min-w-0 flex-1", aria_label: "{title}", {lead} }
            } else {
                h1 { class: "min-w-0 flex-1 truncate text-[30px] font-bold leading-9 tracking-tight text-foreground md:flex-initial md:text-[28px] md:leading-[34px] md:tracking-[-0.02em]",
                    "{title}"
                }
            }
            if action.is_some() || menu || gear.is_some() {
                div { class: "{pill} shrink-0 items-center md:h-11 md:rounded-full md:bg-foreground/[0.06] md:px-1 md:shadow-[inset_0_0_0_1px_rgb(255_255_255/0.08),0_8px_24px_-12px_rgb(0_0_0/0.6)] md:supports-[backdrop-filter]:backdrop-blur-md",
                    if let Some(action) = action {
                        button {
                            r#type: "button",
                            class: if action_text.is_some() { SAID_SYMBOL } else { SYMBOL },
                            aria_label: "{action_label}",
                            title: "{action_label}",
                            onclick: move |_| {
                                if let Some(act) = on_action {
                                    act.call(());
                                }
                            },
                            {action}
                            if let Some(t) = action_text.clone() {
                                span { class: "text-[13px] font-bold tabular-nums text-lilac md:text-[15px] md:font-semibold md:text-foreground", "{t}" }
                            }
                        }
                        if menu {
                            span { class: "hidden h-5 w-px bg-foreground/10 md:block" }
                        }
                    }
                    if menu {
                        button {
                            r#type: "button",
                            class: SYMBOL,
                            aria_label: "More",
                            aria_expanded: "{open()}",
                            onclick: move |_| open.toggle(),
                            Ellipsis { size: 20 }
                            if badge > 0 {
                                span { class: "absolute right-0.5 top-1 rounded-md bg-background px-[3px] py-px text-[11px] font-bold leading-none text-lilac md:right-1 md:flex md:size-4 md:items-center md:justify-center md:rounded-full md:bg-primary md:p-0 md:text-[10px] md:font-semibold md:text-primary-foreground",
                                    "{badge}"
                                }
                            }
                        }
                    }
                    if let Some(SettingsDoor(door)) = gear {
                        button {
                            r#type: "button",
                            class: "{SYMBOL} md:hidden",
                            aria_label: "Settings",
                            onclick: move |_| door.call(()),
                            Settings { size: 20 }
                        }
                    }
                }
            }
            if open() {
                div {
                    class: "fixed inset-0 z-40 touch-none bg-black/55 md:bg-transparent",
                    onclick: move |_| open.set(false),
                }
                div {
                    class: "hairlines fixed inset-x-0 bottom-0 z-50 flex max-h-[85dvh] animate-sheet-in flex-col overflow-y-auto overscroll-contain rounded-t-[24px] bg-popover pb-[max(0.5rem,env(safe-area-inset-bottom,0px))] pt-2 shadow-[0_-12px_40px_-12px_rgb(0_0_0/0.6),inset_0_1px_0_rgb(255_255_255/0.07)] [--line-from:3.625rem] motion-reduce:animate-none md:absolute md:animate-none md:inset-x-auto md:bottom-auto md:right-5 md:top-[3.25rem] md:max-h-none md:min-w-[15rem] md:origin-top-right md:overflow-visible md:rounded-[22px] md:py-1.5 md:shadow-[0_20px_50px_-10px_rgb(0_0_0/0.75),inset_0_0_0_1px_rgb(255_255_255/0.08)]",
                    "data-menu-sheet": "true",
                    {children}
                    if let Some(SettingsDoor(door)) = door {
                        div { class: "flex flex-col md:hidden",
                            SectionMenuItem {
                                label: "Settings",
                                icon: rsx! { Settings { size: 18 } },
                                on_click: move |()| door.call(()),
                            }
                        }
                    }
                }
            }
        }
    }
}

/// One item in the ⋯ menu: icon, label, an optional trailing note
/// ("2 on"), and the action. Picking it closes the menu.
#[component]
pub fn SectionMenuItem(label: String, icon: Element, on_click: EventHandler<()>, #[props(default)] note: Option<String>) -> Element {
    let mut open = use_context::<MenuOpen>().0;
    rsx! {
        button {
            r#type: "button",
            class: "flex min-h-14 shrink-0 items-center gap-3.5 px-5 text-left text-[17px] text-foreground active:bg-foreground/5 md:h-12 md:min-h-0 md:gap-3 md:px-4 md:text-[16px] md:active:bg-foreground/[0.06]",
            onclick: move |_| {
                open.set(false);
                on_click.call(());
            },
            span { class: "flex w-6 shrink-0 justify-center text-foreground/70 max-md:[&_svg]:size-[22px] md:w-5 md:text-muted-foreground", {icon} }
            span { class: "min-w-0 flex-1 truncate", "{label}" }
            if let Some(n) = note {
                span { class: "text-[17px] text-foreground/45 md:text-[13px] md:text-muted-foreground", "{n}" }
            }
        }
    }
}

/// A hairline between groups of menu items. A phone's sheet has one between
/// any two rows.
#[component]
pub fn SectionMenuDivider() -> Element {
    rsx! {
        div { class: "mx-4 my-1 hidden h-px bg-foreground/[0.08] md:block" }
    }
}
