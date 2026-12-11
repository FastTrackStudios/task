//! The capture surface (old Task's `ui.composer`, cut to what Task keeps):
//! words go in as they were typed. They become a capture in the inbox
//! (Capture, `Ctrl`/`Cmd` + `Enter`), or open the inbox's card on them
//! (Process now), or become what a timer is for (Start timer). "Create more"
//! keeps the surface open for the next thought.
//!
//! A capture is **never** a to-do until it is processed: this surface only
//! writes the words, as given, with who made them and when.

use capture::{Capture, CaptureAction, Captures as _, Source};
use dioxus::prelude::*;
use inbox_view::{InboxServices, ProcessNow};
use kit::{
    components::{Button, ButtonSize, ButtonVariant},
    environment::use_environment,
    toast::use_toasts,
};
use lucide_dioxus::{Play, Timer};
use people::Creator;
use time::Instant;
use timer::{EntryId, For, TimerAction, Timers as _};

/// The capture that `words` make: the words as typed (trimmed at the ends
/// only), `None` when there is nothing in them.
pub fn capture_for(words: &str, id: &str, now: Instant, by: &Creator) -> Option<Capture> {
    let words = words.trim();
    (!words.is_empty()).then(|| Capture::new(id, words, Source::Ui, now, by.clone()))
}

/// What Start timer sends: stop the one running (if any) and start one for
/// `words`, not filed under anything yet.
pub fn timer_for(words: &str, id: &str, now: Instant) -> TimerAction {
    TimerAction::Switch {
        id: EntryId(id.to_string()),
        at: now,
        description: words.trim().to_string(),
        on: For::None,
    }
}

/// The surface: a card in the middle of a desk's window, a sheet from the
/// bottom on a phone. `on_close` is called when it is dismissed.
#[component]
pub fn Composer(services: InboxServices, #[props(default)] words: String, on_close: EventHandler<()>) -> Element {
    let environment = use_environment();
    let mut toasts = use_toasts();
    let mut text = use_signal(|| words.clone());
    let mut more = use_signal(|| false);
    let mut processing = use_signal(|| None::<String>);

    if let Some(words) = processing() {
        return rsx! {
            ProcessNow { services: services.clone(), words, on_close: move |()| on_close.call(()) }
        };
    }

    let capture = {
        let (services, environment) = (services.clone(), environment.clone());
        move || {
            let id = environment.new_id();
            let Some(capture) = capture_for(&text.peek(), &id, environment.now(), &services.me) else {
                toasts.show("Nothing to capture", Some("Type what is on your mind."), None);
                return;
            };
            match services.captures.execute(CaptureAction::Add { capture }) {
                Ok(()) => {
                    toasts.show("In your inbox", None, None);
                    text.set(String::new());
                    if !*more.peek() {
                        on_close.call(());
                    }
                }
                Err(why) => toasts.show("Could not capture that", Some(&why.to_string()), None),
            }
        }
    };
    let start = {
        let (services, environment) = (services.clone(), environment.clone());
        move |_| {
            let action = timer_for(&text.peek(), &environment.new_id(), environment.now());
            match services.timers.execute(action) {
                Ok(()) => {
                    toasts.show("Timer started", None, None);
                    on_close.call(());
                }
                Err(why) => toasts.show("Could not start a timer", Some(&why.to_string()), None),
            }
        }
    };
    let blank = text.read().trim().is_empty();
    let on_enter = capture.clone();
    let mut on_button = capture;
    rsx! {
        div {
            class: "fixed inset-0 z-50 flex items-end justify-center bg-black/55 md:items-center md:p-6",
            role: "dialog",
            "aria-modal": "true",
            "aria-label": "Capture",
            "data-testid": "composer",
            onclick: move |_| on_close.call(()),
            div {
                class: "flex w-full max-w-xl flex-col gap-3 rounded-t-[28px] bg-popover p-4 text-foreground shadow-2xl md:rounded-2xl",
                style: "padding-bottom: max(1rem, env(safe-area-inset-bottom, 0px));",
                onclick: move |event| event.stop_propagation(),
                textarea {
                    class: "min-h-28 w-full resize-none rounded-xl border border-border bg-background p-3 text-[15px] outline-none focus:border-primary",
                    placeholder: "What is on your mind?",
                    "aria-label": "What is on your mind?",
                    value: "{text}",
                    onmounted: move |mounted: Event<MountedData>| {
                        spawn(async move {
                            let _ = mounted.data().set_focus(true).await;
                        });
                    },
                    oninput: move |event| text.set(event.value()),
                    onkeydown: {
                        let mut on_enter = on_enter;
                        move |event: KeyboardEvent| {
                            let modifiers = event.modifiers();
                            if event.key() == Key::Named(NamedKey::Enter) && (modifiers.ctrl() || modifiers.meta()) {
                                event.prevent_default();
                                on_enter();
                            } else if event.key() == Key::Named(NamedKey::Escape) {
                                on_close.call(());
                            }
                        }
                    },
                }
                div { class: "flex flex-wrap items-center gap-2",
                    label { class: "flex items-center gap-2 text-sm text-muted-foreground",
                        input {
                            r#type: "checkbox",
                            checked: more(),
                            onchange: move |event| more.set(event.checked()),
                        }
                        "Create more"
                    }
                    div { class: "flex-1" }
                    Button {
                        variant: ButtonVariant::Ghost,
                        size: ButtonSize::Small,
                        disabled: blank,
                        on_click: move |_| processing.set(Some(text.peek().trim().to_string())),
                        Play { size: 14 }
                        "Process now"
                    }
                    Button {
                        variant: ButtonVariant::Ghost,
                        size: ButtonSize::Small,
                        on_click: start,
                        Timer { size: 14 }
                        "Start timer"
                    }
                    Button { disabled: blank, on_click: move |_| on_button(), "Capture" }
                }
            }
        }
    }
}
