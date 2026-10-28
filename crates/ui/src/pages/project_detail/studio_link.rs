//! The project's Studio link — the row in the details panel that opens a
//! music session in Studio, the way Linear shows a linked GitHub issue
//! in its properties.
//!
//! A Studio session *is* a Task project with the `music-production`
//! capability (studio `docs/design/studio-app-shell.md`), so the link is
//! not stored: it is a function of the org and the project's id, which
//! is all Studio needs to find the project and its File Root
//! (`session/<slug>`). Nothing to keep in step on a rename, and nothing
//! in the project model names an application — which project Studio
//! opens is answered here, at the surface, by the capability the
//! project declares.
//!
//! Two targets:
//!
//! - **Web** — `https://studio.fasttrackstudio.app/session/?session=<org>/<project-id>`,
//!   the Studio web app. `TASK_STUDIO_URL` at build time points it at
//!   another deployment.
//! - **App** — `fasttrackstudio://session/<org>/<project-id>`, the
//!   desktop and iOS app, once Studio registers the scheme.
//!
//! Studio reads neither yet: its web app opens `?live=` and `?share=`
//! links today, and the app has no URL scheme. The row is the Task half;
//! the Studio half is a `session` query parameter and the scheme.

use architect_ui::prelude::*;
use dioxus::prelude::*;
use project_proto::{Capability, ProjectInfo};

/// Where the Studio web app is served, unless the build says otherwise.
const STUDIO_WEB: &str = "https://studio.fasttrackstudio.app";

/// The app's URL scheme.
const STUDIO_SCHEME: &str = "fasttrackstudio";

/// Where a project opens in Studio.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StudioLink {
    /// The Studio web app, on this session.
    pub web: String,
    /// The desktop / iOS app, on this session.
    pub app: String,
}

impl StudioLink {
    /// The links for `project` in `org` — `None` unless the project
    /// declares `music-production`, which is what makes it a session.
    #[must_use]
    pub(crate) fn for_project(org: &str, project: &ProjectInfo) -> Option<Self> {
        Self::build(
            option_env!("TASK_STUDIO_URL").unwrap_or(STUDIO_WEB),
            org,
            project,
        )
    }

    fn build(base: &str, org: &str, project: &ProjectInfo) -> Option<Self> {
        if !project.capabilities.has(Capability::MusicProduction) || org.trim().is_empty() {
            return None;
        }
        let session = format!("{}/{}", encode(org.trim()), project.id);
        Some(Self {
            web: format!("{}/session/?session={session}", base.trim_end_matches('/')),
            app: format!("{STUDIO_SCHEME}://session/{session}"),
        })
    }
}

/// Percent-encode everything but RFC 3986's unreserved characters. An
/// org slug is already plain; this is for the one that is not.
fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The details panel's Studio row: nothing for a project that is not a
/// session.
#[component]
pub(super) fn StudioLinkRow(org: String, project: ProjectInfo) -> Element {
    let Some(link) = StudioLink::for_project(&org, &project) else {
        return rsx! {};
    };
    rsx! {
        div {
            class: "flex items-center justify-between gap-3 text-sm",
            "data-studio-link": "true",
            span { class: "shrink-0 text-muted-foreground", "Studio" }
            div { class: "flex items-center gap-2",
                a {
                    href: "{link.web}",
                    target: "_blank",
                    rel: "noopener",
                    title: "Open this session in Studio",
                    class: "inline-flex items-center gap-1 font-medium text-primary hover:underline",
                    architect_ui::lucide_dioxus::Music { size: 14 }
                    "Open session"
                }
                a {
                    href: "{link.app}",
                    title: "Open this session in the Studio app",
                    class: "text-xs text-muted-foreground hover:text-foreground hover:underline",
                    "App"
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::dioxus_core::NoOpMutations;
    use project_proto::Capabilities;
    use uuid::Uuid;

    fn project(caps: &[&str]) -> ProjectInfo {
        ProjectInfo {
            id: Uuid::parse_str("018f0000-0000-7000-8000-00000000abcd").unwrap(),
            title: "Gratitude".into(),
            capabilities: Capabilities::from_names(caps),
            ..ProjectInfo::default()
        }
    }

    #[test]
    fn a_music_session_links_to_studio_by_org_and_id() {
        let p = project(&["music-production", "live-performance"]);
        let link = StudioLink::build(STUDIO_WEB, "fasttrackstudio", &p).unwrap();
        assert_eq!(
            link.web,
            "https://studio.fasttrackstudio.app/session/?session=fasttrackstudio/018f0000-0000-7000-8000-00000000abcd"
        );
        assert_eq!(
            link.app,
            "fasttrackstudio://session/fasttrackstudio/018f0000-0000-7000-8000-00000000abcd"
        );
        // Another deployment, trailing slash or not.
        let local = StudioLink::build("http://localhost:8080/", "acme audio", &p).unwrap();
        assert!(
            local
                .web
                .starts_with("http://localhost:8080/session/?session=acme%20audio/"),
            "{}",
            local.web
        );
    }

    #[test]
    fn only_a_music_session_has_a_studio_link() {
        assert!(StudioLink::build(STUDIO_WEB, "acme", &project(&["video-production"])).is_none());
        assert!(StudioLink::build(STUDIO_WEB, "acme", &project(&["live-performance"])).is_none());
        assert!(StudioLink::build(STUDIO_WEB, "acme", &project(&[])).is_none());
        assert!(StudioLink::build(STUDIO_WEB, "", &project(&["music-production"])).is_none());
    }

    fn render(org: &str, p: ProjectInfo) -> String {
        #[derive(Props, Clone, PartialEq)]
        struct Args {
            org: String,
            project: ProjectInfo,
        }
        #[allow(non_snake_case)]
        fn Root(a: Args) -> Element {
            rsx! { StudioLinkRow { org: a.org, project: a.project } }
        }
        let mut dom = VirtualDom::new_with_props(
            Root,
            Args {
                org: org.into(),
                project: p,
            },
        );
        dom.rebuild_in_place();
        dom.render_immediate(&mut NoOpMutations);
        dioxus_ssr::render(&dom)
    }

    /// The row as the panel draws it: both targets for a session, and
    /// no row at all for anything else.
    #[test]
    fn the_row_renders_for_a_session_and_not_otherwise() {
        let html = render("acme", project(&["music-production"]));
        assert!(html.contains("data-studio-link"), "{html}");
        assert!(html.contains(">Studio<"), "{html}");
        assert!(
            html.contains(
                "href=\"https://studio.fasttrackstudio.app/session/?session=acme/018f0000-0000-7000-8000-00000000abcd\""
            ),
            "{html}"
        );
        assert!(
            html.contains(
                "href=\"fasttrackstudio://session/acme/018f0000-0000-7000-8000-00000000abcd\""
            ),
            "{html}"
        );
        assert!(!render("acme", project(&["video-production"])).contains("data-studio-link"));
    }
}
