//! The parts both halves of the page are drawn with: a project's ring, a
//! group's heading, the panel a chip opens (a sheet on a phone, a popover on
//! a desk) and the choices in it.

use dioxus::prelude::*;
use kit::sheet::SheetClose;
use lucide_dioxus::{Check, ChevronRight};

use crate::plan::Tint;

/// Rows with hairlines between them: a surface of their own on a desk, the
/// page itself on a phone.
pub(crate) const CARD: &str = "-mx-5 flex flex-col divide-y divide-foreground/7 md:mx-0 md:divide-border/50 md:overflow-hidden md:rounded-2xl md:border md:border-border md:bg-card";

const HEADING: &str = "text-[15px] font-semibold text-foreground/50 md:px-1.5 md:text-[13px] md:text-muted-foreground";

/// Give the keyboard to an element as it appears. (`autofocus` only works
/// while a page loads, not for what is put on it later.)
pub(crate) fn take_focus(mounted: &Event<MountedData>) {
    let element = mounted.data();
    spawn(async move {
        let _ = element.set_focus(true).await;
    });
}

/// How far a project has come, as a ring in its colour. The length of the
/// circle is written as a hundred, so the share is the percent itself.
#[component]
pub(crate) fn Ring(tint: Tint, percent: usize) -> Element {
    rsx! {
        svg {
            "class": "size-[26px] shrink-0 -rotate-90 {tint.text()}",
            "viewBox": "0 0 26 26",
            "fill": "none",
            "stroke": "currentColor",
            "stroke-width": "3",
            "aria-hidden": "true",
            circle { "cx": "13", "cy": "13", "r": "11", "opacity": "0.25" }
            if percent > 0 {
                circle {
                    "cx": "13",
                    "cy": "13",
                    "r": "11",
                    "pathLength": "100",
                    "stroke-dasharray": "{percent} 100",
                }
            }
        }
    }
}

/// What a group is called, and how many are in it when that says something.
#[component]
pub(crate) fn GroupLabel(label: String, #[props(default)] count: Option<usize>) -> Element {
    rsx! {
        h2 { class: "{HEADING} flex items-center gap-1.5 pb-2",
            "{label}"
            if let Some(count) = count {
                span { class: "font-medium tabular-nums text-foreground/35 md:text-muted-foreground/70", "{count}" }
            }
        }
    }
}

/// The heading of a group that is folded away until it is wanted.
#[component]
pub(crate) fn FoldLabel(label: String, count: usize, folded: bool, on_toggle: EventHandler<()>) -> Element {
    let turned = if folded { "" } else { "rotate-90" };
    rsx! {
        h2 { class: "flex",
            button {
                r#type: "button",
                class: "{HEADING} -mt-3 flex min-h-11 items-center gap-1.5 rounded-lg transition-colors hover:text-foreground active:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring md:-mt-2 md:min-h-9",
                aria_expanded: if folded { "false" } else { "true" },
                onclick: move |_| on_toggle.call(()),
                "{label}"
                span { class: "font-medium tabular-nums text-foreground/35 md:text-muted-foreground/70", "{count}" }
                span { class: "transition-transform duration-150 {turned}", ChevronRight { size: 14 } }
            }
        }
    }
}

/// What a chip opens: from the bottom edge on a phone, under the chip on a
/// desk (its parent is `md:relative` there). One element either way.
#[component]
pub(crate) fn Panel(
    title: String,
    /// It hangs from the right edge of what opened it.
    #[props(default)]
    right: bool,
    on_close: EventHandler<()>,
    children: Element,
) -> Element {
    let side = if right { "md:left-auto" } else { "md:right-auto" };
    rsx! {
        div {
            class: "fixed inset-0 z-50 bg-black/55 md:z-40 md:bg-transparent",
            onclick: move |_| on_close.call(()),
        }
        div {
            class: "fixed inset-x-0 bottom-0 z-50 flex max-h-[80vh] flex-col overflow-hidden rounded-t-[30px] bg-popover text-popover-foreground shadow-[0_-12px_40px_-12px_rgb(0_0_0/0.6),inset_0_1px_0_rgb(255_255_255/0.07)] outline-none md:absolute md:bottom-auto md:top-full md:mt-1.5 md:w-72 md:rounded-xl md:shadow-[0_20px_50px_-10px_rgb(0_0_0/0.75),inset_0_0_0_1px_rgb(255_255_255/0.08)] {side}",
            role: "dialog",
            aria_modal: "true",
            aria_label: "{title}",
            tabindex: "-1",
            // So Escape is heard from the start.
            onmounted: move |mounted: Event<MountedData>| take_focus(&mounted),
            onkeydown: move |event: KeyboardEvent| {
                if event.key() == Key::Named(NamedKey::Escape) {
                    event.prevent_default();
                    event.stop_propagation();
                    on_close.call(());
                }
            },
            div { class: "shrink-0 md:hidden",
                div { class: "mx-auto mt-2 h-[5px] w-9 rounded-full bg-foreground/20" }
                div { class: "flex items-center justify-between gap-3 pb-1 pl-5 pr-3 pt-1.5",
                    h2 { class: "line-clamp-2 min-w-0 break-words text-[17px] font-semibold leading-snug tracking-[-0.01em] text-foreground",
                        "{title}"
                    }
                    SheetClose { on_close }
                }
            }
            div {
                class: "min-h-0 flex-1 overflow-y-auto overscroll-contain px-3 pt-1 md:px-1.5 md:pt-1.5",
                style: "padding-bottom: max(0.375rem, env(safe-area-inset-bottom, 0px));",
                {children}
            }
        }
    }
}

/// One line of a panel to pick.
#[component]
pub(crate) fn Choice(
    label: String,
    /// It is the one picked now.
    #[props(default)]
    on: bool,
    /// It takes something away.
    #[props(default)]
    loud: bool,
    #[props(default)] icon: Option<Element>,
    on_pick: EventHandler<()>,
) -> Element {
    let tone = if loud { "text-rose-400" } else { "text-foreground" };
    rsx! {
        button {
            r#type: "button",
            class: "flex min-h-[54px] w-full items-center gap-3.5 rounded-lg px-2 text-left text-[17px] active:bg-foreground/5 focus-visible:bg-accent focus-visible:outline-none md:min-h-8 md:gap-2.5 md:px-2.5 md:text-[13px] md:hover:bg-accent {tone}",
            aria_pressed: if on { "true" },
            onclick: move |_| on_pick.call(()),
            if let Some(icon) = icon {
                span { class: "flex w-5 shrink-0 justify-center", {icon} }
            }
            span { class: "min-w-0 flex-1 truncate", "{label}" }
            if on {
                span { class: "shrink-0 text-primary", Check { size: 16 } }
            }
        }
    }
}
