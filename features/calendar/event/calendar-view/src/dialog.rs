//! The two small questions the calendar asks by itself: which meetings a
//! drag is for, and what to do with a to-do that has a time. Events have
//! their own editor.

use dioxus::prelude::*;
use event::Scope;
use kit::sheet::{SheetClose, SheetGroup};

use crate::{item::Item, plan::SCOPES, words::placed_words};

const CHOICE: &str = "flex min-h-[54px] w-full items-center px-4 text-left text-[16px] text-foreground hover:bg-foreground/[0.04] active:bg-foreground/[0.06]";

/// A sheet at the foot of a phone, a panel in the middle of a desk. A tap
/// beside it and Escape both close it.
#[component]
fn Panel(title: String, #[props(default)] detail: Option<String>, on_close: EventHandler<()>, children: Element) -> Element {
    rsx! {
        div {
            class: "fixed inset-0 z-50 flex items-end justify-center bg-black/55 supports-[backdrop-filter]:backdrop-blur-[2px] md:items-center md:p-4",
            onclick: move |_| on_close.call(()),
            div {
                class: "w-full rounded-t-[30px] bg-popover px-3 pt-4 pb-[max(0.25rem,env(safe-area-inset-bottom,0px))] text-foreground shadow-[0_-12px_40px_-12px_rgb(0_0_0/0.6),inset_0_1px_0_rgb(255_255_255/0.07)] outline-none md:max-w-sm md:rounded-[24px] md:pb-0",
                role: "dialog",
                aria_modal: "true",
                aria_label: "{title}",
                tabindex: "-1",
                // So Escape is heard.
                onmounted: move |mounted: Event<MountedData>| {
                    spawn(async move {
                        let _ = mounted.data().set_focus(true).await;
                    });
                },
                onclick: move |event| event.stop_propagation(),
                onkeydown: move |event: KeyboardEvent| {
                    if event.key() == Key::Named(NamedKey::Escape) {
                        on_close.call(());
                    }
                },
                div { class: "flex items-start gap-2 pb-3 pl-2",
                    div { class: "min-w-0 flex-1 pt-1.5",
                        h2 { class: "line-clamp-3 break-words text-[17px] font-semibold tracking-[-0.01em]", "{title}" }
                        if let Some(detail) = detail {
                            p { class: "pt-0.5 text-[13px] text-muted-foreground", "{detail}" }
                        }
                    }
                    SheetClose { on_close }
                }
                {children}
            }
        }
    }
}

/// Which meetings of a repeating event a drag is for. Closing it leaves them
/// all where they were.
#[component]
pub fn ScopeChoice(on_close: EventHandler<()>, on_choose: EventHandler<Scope>) -> Element {
    rsx! {
        Panel { title: "Move which events?", on_close,
            SheetGroup {
                for (scope , label) in SCOPES {
                    button {
                        key: "{label}",
                        r#type: "button",
                        class: CHOICE,
                        onclick: move |_| on_choose.call(scope),
                        "{label}"
                    }
                }
            }
        }
    }
}

/// A to-do that has a time: open it, or give the time back.
#[component]
pub fn PlacedTodo(
    item: Item,
    /// Whether the app has a page for it to go to.
    can_open: bool,
    on_open: EventHandler<()>,
    on_take_out: EventHandler<()>,
    on_close: EventHandler<()>,
) -> Element {
    rsx! {
        Panel {
            title: item.title.clone(),
            detail: Some(placed_words(item.start, item.end, item.all_day)),
            on_close,
            SheetGroup {
                if can_open {
                    button { r#type: "button", class: CHOICE, onclick: move |_| on_open.call(()), "Open the to-do" }
                }
                button { r#type: "button", class: CHOICE, onclick: move |_| on_take_out.call(()), "Take out of the calendar" }
            }
        }
    }
}
