//! What opens over the to-dos (the filter, the display options, a to-do's
//! menu): a sheet from the bottom edge on a phone, a popover on a desk. One
//! element either way, so what is typed or scrolled in it is never in two
//! places. And the choices such a panel is made of.

use dioxus::prelude::*;
use kit::sheet::SheetClose;
use lucide_dioxus::{Check, Search};

/// Where a panel that belongs to the header opens on a desk.
pub(crate) const UNDER_HEADER: &str =
    "md:absolute md:left-auto md:right-8 md:bottom-auto md:top-[4.25rem] md:w-80 md:max-h-[min(36rem,75vh)]";

/// Where a panel that belongs to nothing on screen opens on a desk.
pub(crate) const IN_THE_MIDDLE: &str = "md:left-1/2 md:right-auto md:bottom-auto md:top-[18vh] md:w-80 md:max-h-[60vh] md:-translate-x-1/2";

/// Where a menu opens on a desk: at the pointer, moved in from the edges.
pub(crate) const AT_POINTER: &str =
    "md:left-[var(--menu-x)] md:right-auto md:bottom-auto md:top-[var(--menu-y)] md:w-72 md:max-h-[min(31rem,calc(100vh-1rem))]";

/// The panel. `place` is one of the constants above; `style` holds what only
/// the moment knows, the pointer's place. On a phone it stands on the
/// keyboard while that is up, and is no taller than what is left over it (the
/// shell's page script keeps `--kb` and `--vv-h`).
#[component]
pub(crate) fn Panel(
    title: String,
    place: &'static str,
    #[props(default)] style: String,
    /// It starts with a field to type in: as tall on a phone however much is
    /// found, so the field stays where it is, and the keys go to the field.
    #[props(default)]
    typing: bool,
    on_close: EventHandler<()>,
    children: Element,
) -> Element {
    // A long press ends over the dimmed page, which is no press on it.
    let mut pressed = use_signal(|| false);
    let height = if typing { "h-[calc(var(--vv-h,100dvh)*0.8)] md:h-auto" } else { "" };
    rsx! {
        div {
            class: "fixed inset-0 z-50 bg-black/55 md:bg-transparent",
            onpointerdown: move |_| pressed.set(true),
            onclick: move |_| {
                if pressed() {
                    on_close.call(());
                }
            },
            oncontextmenu: move |event| {
                event.prevent_default();
                if pressed() {
                    on_close.call(());
                }
            },
        }
        div {
            class: "fixed inset-x-0 bottom-[var(--kb,0px)] z-50 flex max-h-[calc(var(--vv-h,100dvh)*0.86)] flex-col overflow-hidden rounded-t-[30px] bg-popover text-popover-foreground shadow-[0_-12px_40px_-12px_rgb(0_0_0/0.6),inset_0_1px_0_rgb(255_255_255/0.07)] outline-none md:rounded-xl md:shadow-[0_20px_50px_-10px_rgb(0_0_0/0.75),inset_0_0_0_1px_rgb(255_255_255/0.08)] {height} {place}",
            style: "{style}",
            role: "dialog",
            aria_modal: "true",
            aria_label: "{title}",
            tabindex: "-1",
            "data-todo-sheet": "true",
            onmounted: move |mounted: Event<MountedData>| {
                if !typing {
                    spawn(async move {
                        let _ = mounted.data().set_focus(true).await;
                    });
                }
            },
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
                class: "min-h-0 flex-1 overflow-y-auto overflow-x-hidden overscroll-contain px-3 pt-1 md:px-2 md:pt-2",
                style: "padding-bottom: max(0.75rem, env(safe-area-inset-bottom, 0px));",
                {children}
            }
        }
    }
}

/// A small heading over some choices.
#[component]
pub(crate) fn Caption(label: String) -> Element {
    rsx! {
        p { class: "px-2 pb-1.5 pt-3 text-[13px] font-medium text-muted-foreground md:pt-2 md:text-xs", "{label}" }
    }
}

/// Words being typed, and how many times the code (not the person) wrote
/// them. A field is drawn again for the second only: on a phone each letter
/// goes to Rust and back, and writing the field for every one of them would
/// take back what was typed meanwhile.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Typing {
    text: Signal<String>,
    written: Signal<u32>,
}

/// The words of a field, starting with `first`.
pub(crate) fn use_typing(first: impl FnOnce() -> String) -> Typing {
    Typing {
        text: use_signal(first),
        written: use_signal(|| 0),
    }
}

impl Typing {
    /// What stands in the field. Whoever asks is drawn again with each letter.
    pub fn text(self) -> String {
        self.text.read().clone()
    }

    /// What stands in the field, for whoever asks once.
    pub fn peek(self) -> String {
        self.text.peek().clone()
    }

    /// What to draw in the field. It is asked again when the code wrote it.
    pub fn written(self) -> String {
        let _ = self.written.read();
        self.peek()
    }

    /// The person typed.
    pub fn typed(mut self, words: String) {
        self.text.set(words);
    }

    /// The code wrote: the field shows it.
    pub fn write(mut self, words: String) {
        self.text.set(words);
        self.written += 1;
    }
}

/// The field a panel starts with. It has the keys as soon as it is there.
/// `on_input` is for whoever does something with each letter.
#[component]
pub(crate) fn Field(
    typing: Typing,
    placeholder: String,
    #[props(default)] on_input: EventHandler<String>,
    #[props(default)] on_enter: EventHandler<()>,
) -> Element {
    // The same two at every draw, so the field under this is not drawn again.
    let typed = use_callback(move |words: String| {
        typing.typed(words.clone());
        on_input.call(words);
    });
    let entered = use_callback(move |()| on_enter.call(()));
    rsx! {
        label { class: "mb-1 flex h-[54px] items-center gap-3 border-b border-foreground/7 px-2 text-foreground/45 md:h-9 md:gap-2.5 md:rounded-lg md:border-0 md:bg-foreground/[0.07] md:px-3 md:text-muted-foreground",
            Search { size: 16 }
            FieldWords { typing, placeholder, on_typed: typed, on_enter: entered }
        }
    }
}

/// Where a [`Field`] is typed in, on its own so a letter does not draw it
/// again (see [`Typing`]).
#[component]
fn FieldWords(typing: Typing, placeholder: String, on_typed: Callback<String>, on_enter: Callback<()>) -> Element {
    let words = typing.written();
    rsx! {
        input {
            class: "min-w-0 flex-1 bg-transparent text-[17px] text-foreground outline-none placeholder:text-foreground/35 md:text-[13px] md:placeholder:text-muted-foreground",
            r#type: "text",
            autocomplete: "off",
            aria_label: "{placeholder}",
            placeholder: "{placeholder}",
            value: "{words}",
            onmounted: move |mounted: Event<MountedData>| {
                spawn(async move {
                    let _ = mounted.data().set_focus(true).await;
                });
            },
            oninput: move |event| on_typed.call(event.value()),
            onkeydown: move |event: KeyboardEvent| {
                if event.key() == Key::Named(NamedKey::Enter) && !event.is_composing() {
                    event.prevent_default();
                    on_enter.call(());
                }
            },
        }
    }
}

/// One of a few short choices.
#[component]
pub(crate) fn Pick(label: String, on: bool, on_pick: EventHandler<()>) -> Element {
    let look = if on {
        "font-semibold text-foreground md:border-primary md:bg-primary/15 md:font-medium"
    } else {
        "text-foreground/45 active:opacity-60 md:border-border md:text-muted-foreground md:hover:bg-accent md:hover:text-foreground"
    };
    rsx! {
        button {
            r#type: "button",
            class: "inline-flex min-h-11 items-center justify-center text-[17px] transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring md:min-h-8 md:min-w-11 md:rounded-full md:border md:px-3 md:text-[13px] {look}",
            aria_pressed: "{on}",
            onclick: move |_| on_pick.call(()),
            "{label}"
        }
    }
}

/// One line of a menu: what it does, with an icon. `loud` is for what takes
/// something away.
#[component]
pub(crate) fn Line(
    label: String,
    icon: Element,
    #[props(default)] note: String,
    #[props(default)] loud: bool,
    /// It is the one chosen now.
    #[props(default)]
    on: bool,
    on_pick: EventHandler<()>,
) -> Element {
    let tone = if loud { "text-rose-400" } else { "text-foreground" };
    let tint = if loud { "text-rose-400" } else { "text-muted-foreground" };
    rsx! {
        button {
            r#type: "button",
            class: "flex min-h-[54px] w-full items-center gap-3.5 rounded-lg px-2 text-left text-[17px] active:bg-foreground/5 focus-visible:bg-accent focus-visible:outline-none md:min-h-8 md:gap-2.5 md:px-2.5 md:text-[13px] md:hover:bg-accent {tone}",
            onclick: move |_| on_pick.call(()),
            span { class: "flex w-5 shrink-0 justify-center {tint}", {icon} }
            span { class: "min-w-0 flex-1 truncate", "{label}" }
            if !note.is_empty() {
                span { class: "max-w-[45%] shrink-0 truncate text-[14px] text-muted-foreground md:text-xs", "{note}" }
            }
            if on {
                span { class: "shrink-0 text-primary", Check { size: 16 } }
            }
        }
    }
}

/// A hairline between groups of lines.
#[component]
pub(crate) fn Hairline() -> Element {
    rsx! {
        div { class: "mx-2 my-1.5 h-px bg-foreground/[0.08]" }
    }
}
