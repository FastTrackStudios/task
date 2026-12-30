//! Settings: who is signed in and which org's documents are open, how the app
//! looks on this device, the keys of a desk, and which version it is. Signing
//! in is at the issuer, in the browser; this screen only asks for it and
//! shows how it went.

use dioxus::prelude::*;
use kit::{
    section_header::{More, SectionHeader},
    sheet::{SheetGroup, SheetSection, SheetSelect},
    theme::{ThemeMode, use_theme},
};
use lucide_dioxus::{CloudOff, LogIn, LogOut};

use crate::{chrome::connection_words, keys::KeyList};

/// What Settings shows: plain values, computed by the app.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Account {
    /// The Drive node's address in use: the one chosen, else this device's
    /// default (this computer's own, or the hosted one).
    pub node: String,
    /// Whether the address can be changed here (not on the web, where the
    /// node is the page's own).
    pub node_editable: bool,
    pub signed_in: bool,
    pub who: Option<String>,
    /// Somebody's sign-in ended and their documents are still open here:
    /// they can sign in again, or sign out.
    pub ended: bool,
    /// Offline changes from an earlier sign-in were left aside.
    pub aside: bool,
    /// The org whose documents are open.
    pub org: String,
    /// The orgs the person is in, to choose from.
    pub orgs: Vec<String>,
    /// Whether the node is reachable now; `None`: no node to reach.
    pub online: Option<bool>,
    /// A sign-in is waiting for the browser.
    pub busy: bool,
    /// How the last attempt went, when it did not go well.
    pub message: Option<String>,
}

/// The Settings screen.
#[component]
pub fn SettingsView(
    account: Account,
    /// The node was only just called and has not answered.
    #[props(default)]
    connecting: bool,
    /// The app's version; empty shows none.
    #[props(default)]
    version: String,
    on_sign_in: EventHandler<String>,
    on_sign_out: EventHandler<()>,
    on_pick_org: EventHandler<String>,
    /// Bring what was left aside up again.
    #[props(default)]
    on_show_aside: Option<EventHandler<()>>,
) -> Element {
    rsx! {
        div { class: "mx-auto flex w-full max-w-2xl flex-col pb-8 md:pt-6", "data-testid": "settings",
            SectionHeader { title: "Settings", more: More::Nothing }
            div { class: "flex flex-col gap-7 px-3 pt-3 md:gap-4 md:px-4 md:pt-2",
                AccountSection { account, connecting, on_sign_in, on_sign_out, on_pick_org, on_show_aside }
                LookSection {}
                section { class: "hidden md:block",
                    SheetSection { label: "Keys" }
                    SheetGroup { KeyList {} }
                }
                if !version.is_empty() {
                    section {
                        SheetSection { label: "About" }
                        SheetGroup {
                            Line { label: "Version", span { "data-testid": "version", "{version}" } }
                        }
                    }
                }
            }
        }
    }
}

/// Who is signed in, which org is open, and the node it is kept on.
#[component]
fn AccountSection(
    account: Account,
    connecting: bool,
    on_sign_in: EventHandler<String>,
    on_sign_out: EventHandler<()>,
    on_pick_org: EventHandler<String>,
    /// Bring what was left aside up again.
    #[props(default)]
    on_show_aside: Option<EventHandler<()>>,
) -> Element {
    let mut node = use_signal(|| account.node.clone());
    let sign_in = use_callback(move |()| {
        let typed = node.peek().trim().to_string();
        on_sign_in.call(typed);
    });
    let Account {
        node_editable,
        signed_in,
        who,
        ended,
        aside,
        org,
        orgs,
        online,
        busy,
        message,
        ..
    } = account;
    let (dot, words) = connection_words(online, connecting);
    // The address is only used to sign in at, so it is only asked for then.
    let asked = node_editable && !signed_in;
    rsx! {
        section {
            SheetSection { label: "Account" }
            SheetGroup {
                if signed_in {
                    Line { label: "Signed in",
                        span { "data-testid": "who", {who.unwrap_or_default()} }
                    }
                    if orgs.len() > 1 {
                        SheetSelect {
                            label: "Organisation",
                            value: org.clone(),
                            options: orgs.iter().map(|slug| (slug.clone(), slug.clone())).collect::<Vec<_>>(),
                            on_change: on_pick_org,
                        }
                    } else if !org.is_empty() {
                        Line { label: "Organisation", "{org}" }
                    }
                }
                Line { label: "Drive",
                    span { class: "flex items-center justify-end gap-2", "data-testid": "connection",
                        span { class: "size-2 shrink-0 rounded-full {dot}" }
                        "{words}"
                    }
                }
                if asked {
                    label { class: "flex min-h-[54px] items-center gap-6 px-4 text-[17px] text-foreground md:text-[16px]",
                        span { class: "shrink-0", "Drive node" }
                        input {
                            class: "min-w-0 flex-1 bg-transparent py-3 text-right text-[17px] text-foreground/45 outline-none placeholder:text-foreground/30 focus:text-foreground md:text-[16px] md:text-muted-foreground md:placeholder:text-muted-foreground/60 md:focus:text-foreground",
                            r#type: "url",
                            autocapitalize: "off",
                            autocomplete: "off",
                            spellcheck: "false",
                            placeholder: "https://drive.fasttrackstudio.app",
                            "aria-label": "Drive node",
                            // Typing does not redraw it, so no letter typed on a
                            // phone is written over by the one before.
                            value: "{node.peek()}",
                            disabled: busy,
                            oninput: move |event| node.set(event.value()),
                            onkeydown: move |event: KeyboardEvent| {
                                if event.key() == Key::Named(NamedKey::Enter) {
                                    sign_in.call(());
                                }
                            },
                        }
                    }
                } else {
                    Line { label: "Drive node",
                        span { "data-testid": "node", "{node}" }
                    }
                }
                if signed_in {
                    ActionLine {
                        icon: rsx! { LogOut { size: 18 } },
                        label: "Sign out",
                        on_click: move |()| on_sign_out.call(()),
                    }
                } else {
                    ActionLine {
                        icon: rsx! { LogIn { size: 18 } },
                        label: if busy { "Waiting for the browser" } else { "Sign in" },
                        main: true,
                        disabled: busy,
                        on_click: move |()| sign_in.call(()),
                    }
                    if ended {
                        ActionLine {
                            icon: rsx! { LogOut { size: 18 } },
                            label: "Sign out",
                            disabled: busy,
                            on_click: move |()| on_sign_out.call(()),
                        }
                    }
                }
                if aside && let Some(show) = on_show_aside {
                    div { "data-testid": "aside",
                        ActionLine {
                            icon: rsx! { CloudOff { size: 18 } },
                            label: "Offline changes kept aside",
                            on_click: move |()| show.call(()),
                        }
                    }
                }
            }
            if let Some(message) = message {
                p { class: "px-2 pt-3 text-[15px] text-destructive md:px-4 md:pt-0 md:pb-1 md:text-rose-400", role: "alert", "{message}" }
            }
        }
    }
}

/// How the app looks on this device.
#[component]
fn LookSection() -> Element {
    let (theme, choose) = use_theme();
    rsx! {
        section { "data-testid": "look",
            SheetSection { label: "Look" }
            SheetGroup {
                SheetSelect {
                    label: "Theme",
                    value: theme.mode().attribute(),
                    options: ThemeMode::ALL
                        .iter()
                        .map(|mode| (mode.attribute().to_string(), mode.label().to_string()))
                        .collect::<Vec<_>>(),
                    on_change: move |picked: String| {
                        if let Some(mode) = ThemeMode::from_attribute(&picked) {
                            choose.call(mode);
                        }
                    },
                }
            }
        }
    }
}

/// A row that says something: its value may be long (an address), and wraps.
#[component]
fn Line(label: String, children: Element) -> Element {
    rsx! {
        div { class: "flex min-h-[54px] items-center justify-between gap-6 px-4 py-2.5 text-[17px] text-foreground md:text-[16px]",
            span { class: "shrink-0", "{label}" }
            div { class: "min-w-0 text-right text-foreground/45 [overflow-wrap:anywhere] md:text-muted-foreground", {children} }
        }
    }
}

/// A row that does something. `main` is the one the screen is waiting for.
#[component]
fn ActionLine(
    icon: Element,
    label: String,
    #[props(default)] main: bool,
    #[props(default)] disabled: bool,
    on_click: EventHandler<()>,
) -> Element {
    let tone = if main {
        "font-semibold text-lilac md:text-primary"
    } else {
        "text-foreground"
    };
    rsx! {
        button {
            r#type: "button",
            class: "flex min-h-[54px] w-full items-center gap-3 px-4 text-left text-[17px] hover:bg-foreground/[0.04] active:bg-foreground/5 disabled:opacity-60 md:text-[16px] md:active:bg-foreground/[0.06] {tone}",
            // The attribute's presence disables, whatever its value.
            disabled: if disabled { Some("true") } else { None },
            onclick: move |_| on_click.call(()),
            {icon}
            "{label}"
        }
    }
}
