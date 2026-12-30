//! The few general components the kept screens draw with: a button, headings
//! and text, a keyboard hint and a skeleton. Their classes are architect-ui's
//! (shadcn "maia"), as old Task drew them, so the look is the same; the
//! rewrite does not depend on architect-ui. On a phone a button is glass or a
//! word alone: the one bright thing there is the frame's capture button.

use dioxus::prelude::*;

use crate::cn::merge_slice;

/// How a button looks.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ButtonVariant {
    #[default]
    Primary,
    Secondary,
    Outline,
    Ghost,
    Link,
    Destructive,
}

/// How big a button is.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ButtonSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl ButtonVariant {
    /// The classes of the look.
    pub fn classes(self) -> &'static str {
        match self {
            ButtonVariant::Primary => {
                "bg-foreground/10 font-semibold text-foreground md:bg-primary md:font-medium md:text-primary-foreground md:hover:bg-primary/80"
            }
            ButtonVariant::Secondary => {
                "bg-foreground/[0.07] text-foreground md:bg-secondary md:text-secondary-foreground md:hover:bg-secondary/80"
            }
            ButtonVariant::Outline => {
                "text-foreground/70 md:border-border md:bg-background md:text-foreground md:hover:bg-accent md:hover:text-accent-foreground"
            }
            ButtonVariant::Ghost => "text-foreground/70 md:text-foreground md:hover:bg-accent md:hover:text-accent-foreground",
            ButtonVariant::Destructive => {
                "text-destructive md:bg-destructive/10 md:hover:bg-destructive/20 md:dark:bg-destructive/20 md:dark:hover:bg-destructive/30"
            }
            ButtonVariant::Link => "text-primary underline-offset-4 hover:underline border-none",
        }
    }
}

impl ButtonSize {
    /// The classes of the size. A phone has one: a finger's 44px at least.
    pub fn classes(self) -> &'static str {
        match self {
            ButtonSize::Small => "h-11 gap-1.5 px-4 rounded-full md:h-8 md:gap-1 md:px-3 md:rounded-lg",
            ButtonSize::Medium => "h-11 gap-1.5 px-4 rounded-full md:h-9 md:px-3 md:rounded-lg",
            ButtonSize::Large => "h-12 gap-1.5 px-6 rounded-full md:h-10 md:px-4 md:rounded-lg",
        }
    }
}

const BUTTON_BASE: &str = "inline-flex items-center justify-center font-medium border border-transparent bg-clip-padding text-[16px] transition-colors active:opacity-60 md:text-sm md:active:opacity-100 focus-visible:outline-none focus-visible:border-ring focus-visible:ring-ring/50 focus-visible:ring-[3px] disabled:pointer-events-none disabled:opacity-50 [&_svg:not([class*='size-'])]:size-4";

/// The classes of a button of this look and size, with `extra` last so it
/// wins a conflict.
pub fn button_class(variant: ButtonVariant, size: ButtonSize, extra: &str) -> String {
    merge_slice(&[BUTTON_BASE, variant.classes(), size.classes(), extra])
}

#[derive(Props, Clone, PartialEq)]
pub struct ButtonProps {
    #[props(default)]
    pub variant: ButtonVariant,
    #[props(default)]
    pub size: ButtonSize,
    #[props(default)]
    pub on_click: Option<Callback<MouseEvent>>,
    #[props(default = false)]
    pub disabled: bool,
    #[props(default)]
    pub class: String,
    pub children: Element,
}

/// A button.
#[component]
pub fn Button(props: ButtonProps) -> Element {
    let class = button_class(props.variant, props.size, &props.class);
    rsx! {
        button {
            class,
            // The attribute's presence disables, whatever its value: omit it.
            disabled: if props.disabled { Some("true") } else { None },
            r#type: "button",
            onclick: move |event| {
                if let Some(call) = &props.on_click {
                    call.call(event);
                }
            },
            {props.children}
        }
    }
}

/// A heading's level.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum HeadingLevel {
    H1,
    H2,
    #[default]
    H3,
    H4,
}

impl HeadingLevel {
    fn classes(self) -> &'static str {
        match self {
            HeadingLevel::H1 => "scroll-m-20 text-4xl font-extrabold tracking-tight",
            HeadingLevel::H2 => "scroll-m-20 text-3xl font-semibold tracking-tight",
            HeadingLevel::H3 => "scroll-m-20 text-2xl font-semibold tracking-tight",
            HeadingLevel::H4 => "scroll-m-20 text-xl font-semibold tracking-tight",
        }
    }
}

#[derive(Props, Clone, PartialEq)]
pub struct HeadingProps {
    #[props(default)]
    pub level: HeadingLevel,
    #[props(default)]
    pub class: String,
    pub children: Element,
}

/// A heading.
#[component]
pub fn Heading(props: HeadingProps) -> Element {
    let class = merge_slice(&[props.level.classes(), props.class.as_str()]);
    match props.level {
        HeadingLevel::H1 => rsx! { h1 { class, {props.children} } },
        HeadingLevel::H2 => rsx! { h2 { class, {props.children} } },
        HeadingLevel::H3 => rsx! { h3 { class, {props.children} } },
        HeadingLevel::H4 => rsx! { h4 { class, {props.children} } },
    }
}

/// How body text looks.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum TextVariant {
    #[default]
    Body,
    Small,
    Muted,
    Code,
}

impl TextVariant {
    fn classes(self) -> &'static str {
        match self {
            TextVariant::Body => "text-sm",
            TextVariant::Small => "text-xs",
            TextVariant::Muted => "text-sm text-muted-foreground",
            TextVariant::Code => "relative rounded bg-muted px-[0.3rem] py-[0.2rem] font-mono text-sm font-semibold",
        }
    }
}

#[derive(Props, Clone, PartialEq)]
pub struct TextProps {
    #[props(default)]
    pub variant: TextVariant,
    #[props(default)]
    pub class: String,
    pub children: Element,
}

/// Body text.
#[component]
pub fn Text(props: TextProps) -> Element {
    let class = merge_slice(&[props.variant.classes(), props.class.as_str()]);
    match props.variant {
        TextVariant::Code => rsx! { code { class, {props.children} } },
        _ => rsx! { p { class, {props.children} } },
    }
}

/// A key on the keyboard, as a hint.
#[component]
pub fn Kbd(children: Element) -> Element {
    rsx! {
        kbd { class: "pointer-events-none inline-flex h-5 min-w-5 select-none items-center justify-center gap-1 rounded-sm bg-muted px-1 font-sans text-xs font-medium text-muted-foreground",
            {children}
        }
    }
}

/// A grey placeholder where something is loading.
#[component]
pub fn Skeleton(#[props(default)] class: String) -> Element {
    let class = merge_slice(&["animate-pulse rounded-md bg-accent", class.as_str()]);
    rsx! { div { class } }
}
