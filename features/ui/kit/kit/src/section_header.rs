//! A section's top bar, the Linear iOS way: the section's name, large,
//! on the left; on the right one pill holding the section's **main
//! action** (compose an issue, process the inbox) and a **⋯** that opens
//! everything else the section offers — Filter, Display options, and
//! whatever is particular to it.
//!
//! The ⋯ menu's items are children ([`SectionMenuItem`]), so each page
//! says what is in its own menu; an item closes the menu when picked.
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
        header { class: "relative flex items-center justify-between gap-3 px-5 pb-2 pt-0",
            if let Some(lead) = lead {
                div { class: "min-w-0 flex-1", aria_label: "{title}", {lead} }
            } else {
                h1 { class: "min-w-0 truncate text-[28px] font-bold leading-[34px] tracking-[-0.02em] text-foreground",
                    "{title}"
                }
            }
            if action.is_some() || menu || gear.is_some() {
                div { class: "{pill} h-11 shrink-0 items-center rounded-full bg-foreground/[0.06] px-1 shadow-[inset_0_0_0_1px_rgb(255_255_255/0.08),0_8px_24px_-12px_rgb(0_0_0/0.6)] supports-[backdrop-filter]:backdrop-blur-md",
                    if let Some(action) = action {
                        button {
                            r#type: "button",
                            class: if action_text.is_some() { "flex h-10 items-center gap-2 rounded-full pl-3 pr-3.5 text-[15px] font-semibold text-foreground transition-transform duration-150 active:scale-95 active:bg-foreground/10" } else { "flex size-10 items-center justify-center rounded-full text-foreground transition-transform duration-150 active:scale-90 active:bg-foreground/10" },
                            aria_label: "{action_label}",
                            title: "{action_label}",
                            onclick: move |_| {
                                if let Some(act) = on_action {
                                    act.call(());
                                }
                            },
                            {action}
                            if let Some(t) = action_text.clone() {
                                span { class: "tabular-nums", "{t}" }
                            }
                        }
                        if menu {
                            span { class: "h-5 w-px bg-foreground/10" }
                        }
                    }
                    if menu {
                        button {
                            r#type: "button",
                            class: "relative flex size-10 items-center justify-center rounded-full text-foreground transition-transform duration-150 active:scale-90 active:bg-foreground/10",
                            aria_label: "More",
                            aria_expanded: "{open()}",
                            onclick: move |_| open.toggle(),
                            Ellipsis { size: 20 }
                            if badge > 0 {
                                span { class: "absolute right-1 top-1 flex size-4 items-center justify-center rounded-full bg-primary text-[10px] font-semibold text-primary-foreground",
                                    "{badge}"
                                }
                            }
                        }
                    }
                    if let Some(SettingsDoor(door)) = gear {
                        button {
                            r#type: "button",
                            class: "flex size-10 items-center justify-center rounded-full text-foreground transition-transform duration-150 active:scale-90 active:bg-foreground/10 md:hidden",
                            aria_label: "Settings",
                            onclick: move |_| door.call(()),
                            Settings { size: 20 }
                        }
                    }
                }
            }
            if open() {
                div {
                    class: "fixed inset-0 z-40",
                    onclick: move |_| open.set(false),
                }
                div { class: "absolute right-5 top-[3.25rem] z-50 flex min-w-[15rem] origin-top-right flex-col rounded-[22px] bg-popover py-1.5 shadow-[0_20px_50px_-10px_rgb(0_0_0/0.75),inset_0_0_0_1px_rgb(255_255_255/0.08)] animate-in fade-in zoom-in-95 duration-150",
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
            class: "flex h-12 items-center gap-3 px-4 text-left text-[16px] text-foreground active:bg-foreground/[0.06]",
            onclick: move |_| {
                open.set(false);
                on_click.call(());
            },
            span { class: "flex w-5 justify-center text-muted-foreground", {icon} }
            span { class: "min-w-0 flex-1 truncate", "{label}" }
            if let Some(n) = note {
                span { class: "text-[13px] text-muted-foreground", "{n}" }
            }
        }
    }
}

/// A hairline between groups of menu items.
#[component]
pub fn SectionMenuDivider() -> Element {
    rsx! {
        div { class: "mx-4 my-1 h-px bg-foreground/[0.08]" }
    }
}
