//! Toasts: the line that says what just happened ("Filed", "Marked done"),
//! with an **Undo** when the thing can be taken back. Where they sit is
//! decided here: bottom-centre on a phone, above whatever stands at the
//! page's foot (`--toast-foot`, see `tailwind.css`) and above the keyboard
//! while it is up (`--kb`, which the shell's page script keeps); bottom-right
//! on a desk.

use std::rc::Rc;

use dioxus::prelude::*;

use crate::environment::use_environment;

/// How long a toast stays: long enough to reach for Undo.
pub const TOAST_SECONDS: u32 = 6;

/// How many show at once; older ones drop off.
pub const MAX_TOASTS: usize = 4;

/// What a toast's Undo does. It is the toast's own: a `Callback` belongs to
/// the screen that made it and is gone once that screen is left, while the
/// toast is still there to be pressed. For the same reason, write to the
/// services in it, never to a signal of the screen.
#[derive(Clone)]
pub struct Undo(Rc<dyn Fn()>);

impl Undo {
    pub fn new(back: impl Fn() + 'static) -> Undo {
        Undo(Rc::new(back))
    }

    pub fn run(&self) {
        (self.0)();
    }
}

impl PartialEq for Undo {
    fn eq(&self, other: &Undo) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// One toast.
#[derive(Clone, PartialEq)]
pub struct ToastItem {
    pub id: u64,
    pub title: String,
    pub detail: Option<String>,
    pub undo: Option<Undo>,
}

/// The toasts showing, and a way to raise one. Held in context by
/// [`ToastRegion`]; every screen asks for it with [`use_toasts`].
#[derive(Clone, Copy)]
pub struct Toasts {
    items: Signal<Vec<ToastItem>>,
    next: Signal<u64>,
}

impl Toasts {
    /// Say something happened; with `undo`, offer to take it back.
    pub fn show(&mut self, title: &str, detail: Option<&str>, undo: Option<Undo>) {
        let id = *self.next.peek();
        self.next.set(id + 1);
        let item = ToastItem {
            id,
            title: title.to_string(),
            detail: detail.map(str::to_string),
            undo,
        };
        self.items.with_mut(|items| *items = keep_newest(std::mem::take(items), item));
    }

    pub fn dismiss(&mut self, id: u64) {
        self.items.with_mut(|items| items.retain(|item| item.id != id));
    }

    /// The titles showing now, oldest first (for tests).
    pub fn titles(&self) -> Vec<String> {
        self.items.peek().iter().map(|item| item.title.clone()).collect()
    }
}

/// `item` added to the end of `items`, with the oldest dropped past
/// [`MAX_TOASTS`].
pub fn keep_newest(mut items: Vec<ToastItem>, item: ToastItem) -> Vec<ToastItem> {
    items.push(item);
    let extra = items.len().saturating_sub(MAX_TOASTS);
    items.drain(..extra);
    items
}

/// The toasts of this tree.
pub fn use_toasts() -> Toasts {
    use_context::<Toasts>()
}

/// Provides [`Toasts`] to everything inside, and draws them.
#[component]
pub fn ToastRegion(children: Element) -> Element {
    let items = use_signal(Vec::<ToastItem>::new);
    let next = use_signal(|| 1u64);
    use_context_provider(|| Toasts { items, next });
    rsx! {
        {children}
        div {
            role: "region",
            aria_label: "Notifications",
            class: "pointer-events-none fixed inset-x-0 bottom-[calc(max(var(--kb,0px),_var(--toast-foot,0px))_+_0.5rem)] z-[60] flex justify-center px-3 md:inset-x-auto md:bottom-10 md:right-4 md:justify-end md:px-0",
            ol { class: "flex w-full max-w-sm flex-col gap-2",
                for item in items.read().iter().cloned() {
                    ToastView { key: "{item.id}", item }
                }
            }
        }
    }
}

#[component]
fn ToastView(item: ToastItem) -> Element {
    let environment = use_environment();
    let mut toasts = use_toasts();
    let id = item.id;
    use_future(move || {
        let environment = environment.clone();
        async move {
            environment.sleep(TOAST_SECONDS).await;
            toasts.dismiss(id);
        }
    });
    rsx! {
        li { class: "pointer-events-auto flex items-center gap-3 rounded-2xl bg-popover px-4 py-3 text-foreground shadow-[0_20px_50px_-10px_rgb(0_0_0/0.75),inset_0_0_0_1px_rgb(255_255_255/0.08)]",
            div { class: "flex min-w-0 flex-1 flex-col",
                span { class: "truncate text-[15px] font-medium md:text-sm", "{item.title}" }
                if let Some(detail) = item.detail.clone() {
                    span { class: "truncate text-[13px] text-foreground/50 md:text-xs md:text-muted-foreground", "{detail}" }
                }
            }
            if let Some(undo) = item.undo {
                button {
                    r#type: "button",
                    "data-toast-action": "true",
                    class: "tap shrink-0 rounded-lg px-2 py-1 text-[15px] font-semibold text-lilac active:opacity-60 md:text-sm md:text-primary md:active:bg-foreground/10 md:active:opacity-100",
                    onclick: move |_| {
                        toasts.dismiss(id);
                        undo.run();
                    },
                    "Undo"
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: u64) -> ToastItem {
        ToastItem {
            id,
            title: format!("t{id}"),
            detail: None,
            undo: None,
        }
    }

    #[test]
    fn an_undo_is_itself_and_runs() {
        let ran = Rc::new(std::cell::Cell::new(0));
        let counting = ran.clone();
        let undo = Undo::new(move || counting.set(counting.get() + 1));
        undo.clone().run();
        assert_eq!(ran.get(), 1);
        assert!(undo == undo.clone() && undo != Undo::new(|| ()));
    }

    #[test]
    fn the_oldest_drop_off_past_four() {
        let mut items = Vec::new();
        for id in 1..=6 {
            items = keep_newest(items, item(id));
        }
        assert_eq!(items.iter().map(|i| i.id).collect::<Vec<_>>(), [3, 4, 5, 6]);
    }
}
