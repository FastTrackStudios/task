//! Settings: where Task's documents are kept and synced, and who is signed
//! in. Signing in is at the issuer, in the browser; this screen only asks for
//! it and shows how it went.

use dioxus::prelude::*;
use kit::components::{Button, ButtonVariant, Heading, HeadingLevel, Text, TextVariant};
use lucide_dioxus::{LogIn, LogOut};

use crate::chrome::Connection;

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
    on_sign_in: EventHandler<String>,
    on_sign_out: EventHandler<()>,
    on_pick_org: EventHandler<String>,
    /// Bring what was left aside up again.
    #[props(default)]
    on_show_aside: Option<EventHandler<()>>,
) -> Element {
    let mut node = use_signal(|| account.node.clone());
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
    rsx! {
        div { class: "mx-auto flex w-full max-w-2xl flex-col gap-6 px-4 pt-5 pb-6 sm:px-8", "data-testid": "settings",
            Heading { level: HeadingLevel::H1, "Settings" }

            section { class: "flex flex-col gap-3 rounded-xl border border-border p-4",
                Heading { level: HeadingLevel::H3, "Drive" }
                Text { variant: TextVariant::Muted,
                    "Task keeps everything in documents that Drive syncs between your devices. It works with no connection and catches up when there is one."
                }
                Connection { online }
                if node_editable {
                    label { class: "flex flex-col gap-1 text-sm",
                        span { class: "text-muted-foreground", "Drive node" }
                        input {
                            class: "rounded-md border border-border bg-background px-3 py-2",
                            placeholder: "https://drive.fasttrackstudio.app",
                            "aria-label": "Drive node",
                            value: "{node}",
                            disabled: busy,
                            oninput: move |event| node.set(event.value()),
                        }
                    }
                } else {
                    p { class: "text-sm", "data-testid": "node",
                        span { class: "text-muted-foreground", "Drive node " }
                        span { class: "font-medium break-all", "{node}" }
                    }
                }
            }

            section { class: "flex flex-col gap-3 rounded-xl border border-border p-4",
                Heading { level: HeadingLevel::H3, "Account" }
                if signed_in {
                    p { class: "text-[15px]", "data-testid": "who",
                        "Signed in"
                        if let Some(who) = who {
                            " as "
                            span { class: "font-medium", "{who}" }
                        }
                    }
                    if !orgs.is_empty() {
                        label { class: "flex flex-col gap-1 text-sm",
                            span { class: "text-muted-foreground", "Organisation" }
                            select {
                                class: "rounded-md border border-border bg-background px-3 py-2",
                                "aria-label": "Organisation",
                                onchange: move |event| on_pick_org.call(event.value()),
                                for slug in orgs {
                                    option { key: "{slug}", value: "{slug}", selected: slug == org, "{slug}" }
                                }
                            }
                        }
                    }
                    div {
                        Button { variant: ButtonVariant::Outline, on_click: move |_| on_sign_out.call(()),
                            LogOut { size: 15 }
                            "Sign out"
                        }
                    }
                } else {
                    Text { variant: TextVariant::Muted,
                        "Sign in to sync with your other devices. You are taken to the sign-in page in your browser, and brought back here."
                    }
                    div { class: "flex flex-wrap gap-2",
                        Button {
                            disabled: busy,
                            on_click: move |_| on_sign_in.call(node.peek().trim().to_string()),
                            LogIn { size: 15 }
                            if busy { "Waiting for the browser..." } else { "Sign in" }
                        }
                        if ended {
                            Button { variant: ButtonVariant::Outline, disabled: busy, on_click: move |_| on_sign_out.call(()),
                                LogOut { size: 15 }
                                "Sign out"
                            }
                        }
                    }
                }
                if aside && let Some(show) = on_show_aside {
                    div { class: "flex flex-wrap items-center gap-2 text-sm", "data-testid": "aside",
                        span { class: "text-muted-foreground", "Offline changes from an earlier sign-in are kept aside." }
                        Button { variant: ButtonVariant::Outline, on_click: move |_| show.call(()), "Show them" }
                    }
                }
                if let Some(message) = message {
                    p { class: "text-sm text-rose-400", role: "alert", "{message}" }
                }
            }
        }
    }
}
