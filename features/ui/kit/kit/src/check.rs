//! The circle a to-do is completed with: the same on Today, in the list and
//! in the detail. Its edge says how urgent the to-do is, a pulse that its
//! clock runs, a tick that it is done.

use dioxus::prelude::*;
use lucide_dioxus::Check;

/// How much the edge says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Edge {
    #[default]
    Plain,
    Low,
    High,
    Critical,
}

impl Edge {
    pub fn classes(self) -> &'static str {
        match self {
            Edge::Plain => "border-muted-foreground/60",
            Edge::Low => "border-sky-400/60",
            Edge::High => "border-amber-400",
            Edge::Critical => "border-rose-400",
        }
    }
}

/// The circle. A finger gets 44px of it (`tap`), whatever it looks like.
#[component]
pub fn CheckCircle(
    /// What it does, for a screen reader: "Complete Call Ana".
    label: String,
    #[props(default)] done: bool,
    /// Its clock is running.
    #[props(default)]
    running: bool,
    #[props(default)] edge: Edge,
    on_click: EventHandler<()>,
) -> Element {
    let look = if done {
        "border-primary bg-primary text-primary-foreground"
    } else {
        edge.classes()
    };
    rsx! {
        button {
            r#type: "button",
            role: "checkbox",
            "aria-checked": if done { "true" } else { "false" },
            "aria-label": "{label}",
            class: "tap relative flex size-[22px] shrink-0 items-center justify-center rounded-full border-2 transition-[transform,background-color] duration-150 hover:bg-foreground/10 active:scale-90 {look}",
            onclick: move |event| {
                event.stop_propagation();
                on_click.call(());
            },
            if done {
                Check { size: 13, stroke_width: 3 }
            } else if running {
                span { class: "size-2 animate-pulse rounded-full bg-sky-400" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urgent_edges_differ() {
        let all = [Edge::Plain, Edge::Low, Edge::High, Edge::Critical].map(Edge::classes);
        for (at, one) in all.iter().enumerate() {
            assert!(!all[at + 1..].contains(one), "{one} twice");
        }
    }
}
