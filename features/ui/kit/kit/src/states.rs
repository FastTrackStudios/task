//! Shared loading / error / empty phase components for data pages.
//!
//! Before this, each page hand-rolled its own loading/error/empty
//! markup — and several rendered *nothing* on a failed fetch (the
//! ledger swallowed errors and showed a blank book; tasks had a
//! bespoke one-off banner), with no way to retry short of a full
//! reload. These give one consistent look across pages plus an
//! optional retry affordance. (codeberg #27, item 1.)
//!
//! On a phone none of them is a card: rows where rows will be, and an empty
//! page is one symbol and one line.

use crate::components::*;
use dioxus::prelude::*;
use lucide_dioxus::{Inbox, RotateCw, TriangleAlert};

/// The words an error is shown in: `(title, message, technical detail)`.
/// Task keeps its data on the device, so there is no "can't reach the
/// server" any more: an error is a refusal from a contract, already in
/// words, and `technical detail` is only set when a caller passes one.
#[must_use]
pub fn friendly_error(raw: &str) -> (&'static str, String, Option<String>) {
    ("Something went wrong", raw.to_string(), None)
}

/// Skeleton placeholder shown while a page's primary data loads.
/// `rows` controls how many shimmer rows (cards, on a desk) render.
#[component]
pub fn LoadingState(#[props(default = 4)] rows: usize) -> Element {
    rsx! {
        div { class: "hairlines flex flex-col [--line-from:0px] md:gap-3",
            for i in 0..rows {
                div { key: "{i}", class: "flex min-h-16 flex-col justify-center gap-2 md:min-h-0 md:rounded-xl md:border md:border-border/70 md:bg-card md:p-4",
                    Skeleton { class: "h-4 w-40 bg-foreground/8 md:h-5 md:bg-accent" }
                    Skeleton { class: "h-3 w-24 bg-foreground/5 md:h-4 md:w-full md:bg-accent" }
                }
            }
        }
    }
}

/// Error card that keeps the failure visible instead of leaving a
/// blank page, with an optional **Try again** button. Pass `on_retry`
/// when the caller can re-run the fetch (e.g. a Dioxus `Resource`'s
/// `restart()`); omit it for read models that have no cheap refetch.
#[component]
pub fn ErrorState(
    /// The error detail to show under the title. Raw transport strings
    /// are rewritten into human copy ([`friendly_error`]); the raw
    /// text moves behind a "Technical details" disclosure.
    message: String,
    /// Headline above the message. Defaults to a generic line (which a
    /// recognized transport error replaces with its own).
    #[props(default = "Something went wrong".to_string())]
    title: String,
    /// Optional retry handler — renders the **Try again** button.
    #[props(default)]
    on_retry: Option<EventHandler<()>>,
) -> Element {
    let (ftitle, fmessage, detail) = friendly_error(&message);
    // A caller-supplied headline wins; the classified one only fills
    // the generic default.
    let title = if title == "Something went wrong" {
        ftitle.to_string()
    } else {
        title
    };
    rsx! {
        div { class: "flex flex-col items-center gap-3 px-6 py-16 text-center md:rounded-2xl md:border md:border-destructive/40 md:bg-destructive/10 md:py-10",
            div { class: "flex size-11 items-center justify-center text-destructive max-md:[&_svg]:size-8 md:rounded-xl md:bg-destructive/15",
                TriangleAlert { size: 22 }
            }
            div { class: "flex flex-col gap-1",
                Heading { level: HeadingLevel::H3, class: "text-[17px] tracking-tight md:text-2xl", "{title}" }
                Text { variant: TextVariant::Muted, class: "max-w-md break-words", "{fmessage}" }
            }
            if let Some(retry) = on_retry {
                Button {
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Small,
                    class: "h-12 rounded-full bg-foreground/10 px-6 text-[17px] font-semibold text-foreground md:h-8 md:rounded-lg md:bg-secondary md:px-3 md:text-sm md:font-medium",
                    on_click: move |_| retry.call(()),
                    RotateCw { size: 14 }
                    "Try again"
                }
            }
            if let Some(raw) = detail {
                details { class: "max-w-md text-left",
                    summary { class: "cursor-pointer text-xs text-muted-foreground hover:text-foreground",
                        "Technical details"
                    }
                    pre { class: "mt-1 whitespace-pre-wrap break-all rounded-md bg-background/60 p-2 font-mono text-[11px] text-muted-foreground",
                        "{raw}"
                    }
                }
            }
        }
    }
}

/// Compact error row for panels and sidebars — the friendly headline
/// with the raw error on hover, and an optional retry icon-button.
/// Use where [`ErrorState`]'s full card would swallow a small panel.
#[component]
pub fn InlineError(
    /// The raw error string (rewritten to human copy; raw kept as the
    /// hover title).
    message: String,
    /// Optional context prefix, e.g. "Backlinks" → "Backlinks — can't
    /// reach the server".
    #[props(default)]
    label: Option<String>,
    /// Optional retry handler — renders a small refresh button.
    #[props(default)]
    on_retry: Option<EventHandler<()>>,
) -> Element {
    let (ftitle, fmessage, detail) = friendly_error(&message);
    let text = match &label {
        Some(l) => {
            let mut t = ftitle.to_string();
            if let Some(first) = t.get_mut(0..1) {
                first.make_ascii_lowercase();
            }
            format!("{l} — {t}")
        }
        None => ftitle.to_string(),
    };
    let hover = detail.unwrap_or(fmessage);
    rsx! {
        div {
            class: "flex items-center gap-2 rounded-lg border border-destructive/25 bg-destructive/5 px-2.5 py-1.5 text-xs text-destructive/90",
            title: "{hover}",
            TriangleAlert { size: 13 }
            span { class: "min-w-0 flex-1 truncate", "{text}" }
            if let Some(retry) = on_retry {
                button {
                    r#type: "button",
                    class: "tap shrink-0 rounded p-0.5 text-destructive/70 transition-colors hover:bg-destructive/10 hover:text-destructive",
                    title: "Try again",
                    onclick: move |_| retry.call(()),
                    RotateCw { size: 12 }
                }
            }
        }
    }
}

/// Empty-state placeholder for a page with no rows yet: an icon, a
/// title, and an optional hint line (a desk's; a phone's page has the line
/// alone).
#[component]
pub fn EmptyState(
    /// Headline (e.g. "No transactions yet").
    title: String,
    /// Optional secondary line explaining how to populate the view.
    #[props(default)]
    hint: Option<String>,
) -> Element {
    rsx! {
        div { class: "flex flex-col items-center gap-3 px-6 py-24 text-center md:rounded-2xl md:border md:border-dashed md:border-border/70 md:bg-card/40 md:py-16",
            div { class: "flex size-12 items-center justify-center text-foreground/30 max-md:[&_svg]:size-9 md:rounded-2xl md:bg-muted md:text-muted-foreground",
                Inbox { size: 24 }
            }
            Heading { level: HeadingLevel::H3, class: "text-[17px] font-medium tracking-tight text-foreground/60 md:text-2xl md:font-semibold md:text-foreground", "{title}" }
            if let Some(h) = hint {
                Text { variant: TextVariant::Muted, class: "hidden md:block", "{h}" }
            }
        }
    }
}
