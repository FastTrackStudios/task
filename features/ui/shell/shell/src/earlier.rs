//! The one question about earlier copies on this device: offline changes that
//! nobody can say for certain whose they are.

use dioxus::prelude::*;
use kit::components::{Button, ButtonVariant};

/// "3 offline changes from an earlier sign-in, the last on 3 Dec".
pub fn earlier_words(items: usize, last: Option<&str>) -> String {
    let changes = if items == 1 {
        "1 offline change".to_string()
    } else {
        format!("{items} offline changes")
    };
    let when = match last {
        Some(day) if items == 1 => format!(", from {day}"),
        Some(day) => format!(", the last from {day}"),
        None => String::new(),
    };
    format!("This device has {changes} from an earlier sign-in{when}.")
}

/// The question, as one line with its two answers.
#[component]
pub fn EarlierChanges(
    items: usize,
    /// The day the last of it was written, as this device writes days.
    last: Option<String>,
    /// They are being added.
    busy: bool,
    /// Why adding them did not work.
    problem: Option<String>,
    on_add: EventHandler<()>,
    on_aside: EventHandler<()>,
) -> Element {
    rsx! {
        div {
            class: "flex flex-wrap items-center gap-2 border-b border-border px-4 py-2 text-sm",
            role: "status",
            "data-testid": "earlier-changes",
            p { class: "min-w-0 flex-1", {earlier_words(items, last.as_deref())} }
            div { class: "flex flex-wrap gap-2",
                Button { class: "h-11", disabled: busy, on_click: move |_| on_add.call(()),
                    if busy { "Adding..." } else { "Add them here" }
                }
                Button { class: "h-11", variant: ButtonVariant::Outline, disabled: busy, on_click: move |_| on_aside.call(()),
                    "Keep them aside"
                }
            }
            if let Some(problem) = problem {
                p { class: "w-full text-sm text-rose-400", role: "alert", "Not all of them could be added: {problem}" }
            }
        }
    }
}

/// Said for as long as it is so: what is written now is gone when the app
/// closes.
#[component]
pub fn NotKept(why: String) -> Element {
    rsx! {
        p {
            class: "border-b border-border px-4 py-2 text-sm text-rose-400",
            role: "alert",
            "data-testid": "not-kept",
            "Changes are not kept on this device. {why}"
        }
    }
}
