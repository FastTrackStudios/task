//! Parts and capabilities — `project.part.*`, `project.capability.*`.
//!
//! # A part is not a small project
//!
//! `project.part.unit`: a project's work divides into named parts — a
//! song, a scene, an episode — and a part "costs nothing: no directory,
//! no marker, no capabilities of its own". So a [`Part`] is two fields
//! in its project's own frontmatter, and there is deliberately nowhere
//! else to look for one. Dividing an album into ten songs creates ten
//! list entries, not ten files.
//!
//! That is the rule doing real work rather than being tidy. The archive
//! this model was drawn from has albums of fifteen tracks; making each
//! one project-shaped would mean fifteen pages, fifteen ids to keep in
//! step, and fifteen things to delete when someone renames the album.
//!
//! ## Why a part has an id from the moment it is named
//!
//! `project.part.promotion` says a part is promotable to a subproject
//! and back, and that "links, deliverables, setlist references and time
//! already attached to the part continue to resolve" across both moves.
//! Nothing can continue to resolve through a promotion unless it was
//! addressing something stable to begin with.
//!
//! An id assigned at promotion time would be an id that everything
//! referencing the part predates. So parts get one when they are
//! created, before anything can point at them, which is the only moment
//! at which it is free.
//!
//! # Capabilities are a set, and the set is closed
//!
//! `project.capability.multiple` wants a set rather than a type;
//! `project.capability.closed` wants that set drawn from a small closed
//! vocabulary. Both are about the same field, and the field that exists
//! today — `project_type`, a free string — is neither.
//!
//! ## Reading is tolerant, writing is not
//!
//! A vault is hand-editable and gets edited in Obsidian, so a closed
//! vocabulary cannot be a claim about what is on disk. It is a claim
//! about what *we* write:
//!
//! - `capabilities: [music-production]` parses as itself.
//! - `projectType: music` parses as `[MusicProduction]` — the
//!   compatibility path, since every project page in every vault
//!   predates this module.
//! - anything unrecognised parses as **no** capability and is reported
//!   through [`Capabilities::unrecognised`], never guessed at. A
//!   project whose type nobody can interpret is a project with no
//!   conventions, which is a legible state; inventing a capability for
//!   it is not.
//!
//! And serialising always emits `capabilities`, never `projectType`. A
//! page migrates the first time it is saved and a page nobody touches
//! keeps working, which is the most migration a vault we do not host
//! can be given.

use facet::Facet;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

// t[impl project.part.unit] — a part is two fields in its project's
// frontmatter: "no directory, no marker, no capabilities of its own",
// and nowhere else to look for one
/// One named division of a project's work.
///
/// Deliberately two fields. Anything richer — a status, a lead, a date
/// — is the thing that makes a part want to be a project, and
/// `project.part.promotion` is how it becomes one rather than growing
/// into one field at a time.
#[cfg_attr(feature = "fake", derive(::fake::Dummy))]
#[derive(Debug, Clone, PartialEq, Eq, Facet, Serialize, Deserialize)]
#[repr(C)]
pub struct Part {
    /// Stable from creation — see the module docs on why not from
    /// promotion.
    pub id: Uuid,
    /// What a person calls it: "Overture", "Scene 4", "Episode 2".
    pub name: String,
    /// For a setlist entry: the piece this references, elsewhere.
    ///
    /// `project.setlist.source` — a setlist is assembled "by reference
    /// rather than by copying", so a `live-set`'s roster entries point
    /// at songs owned by other projects instead of holding copies of
    /// them. `None` for an ordinary part, which *is* the thing rather
    /// than a reference to it.
    ///
    /// The same roster either way, so reordering a setlist is the same
    /// operation as reordering an album's tracks, and a song can be
    /// referenced by any number of setlists because a reference costs
    /// the referenced project nothing.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub references: Option<Uuid>,

    /// What this piece is kept in — its chart, its sessions.
    ///
    /// On the roster rather than on the promoted project, which is what
    /// makes `project.form.components`' "components survive a part's
    /// promotion unchanged" true by construction: promotion does not
    /// touch the roster, so it cannot touch these.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<Component>,
}

/// A project's parts — the optional `parts:` list in frontmatter.
///
/// `Vec<Part>` newtype so architect can store it as a JSON column, the
/// same pattern as `Tags` and `StatesConfig`.
#[cfg_attr(feature = "fake", derive(::fake::Dummy))]
#[derive(
    architect::JsonField, Debug, Clone, Default, PartialEq, Eq, Facet, Serialize, Deserialize,
)]
#[repr(transparent)]
#[serde(transparent)]
pub struct Parts(pub Vec<Part>);

impl Parts {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// The part with this id.
    #[must_use]
    pub fn get(&self, id: Uuid) -> Option<&Part> {
        self.0.iter().find(|p| p.id == id)
    }

    /// Whether a part of this name already exists, case-insensitively.
    ///
    /// Case-insensitive because "Overture" and "overture" are one song
    /// with two spellings, and a project holding both is a project
    /// whose setlist references are ambiguous.
    #[must_use]
    pub fn has_name(&self, name: &str) -> bool {
        self.0.iter().any(|p| p.name.eq_ignore_ascii_case(name))
    }
}

// t[impl project.capability.closed] — a closed enum, small enough to
// enumerate, so adding one is a design act rather than a string
// t[impl project.part.listing] — the type that makes one list possible:
// a piece says what it is called and, only if asked, whether it has a page
/// One piece of a project's work, whichever side of the line it is on.
///
/// `project.part.listing`: a caller asking what an album consists of
/// gets ten songs, and learns which have pages only if it asks. The
/// alternative — two surfaces to query and merge — would make every
/// caller that starts from the project need to know exactly the thing
/// `project.part.promotion` says it should not.
#[cfg_attr(feature = "fake", derive(::fake::Dummy))]
#[derive(Debug, Clone, PartialEq, Eq, Facet, Serialize, Deserialize)]
#[repr(C)]
pub struct Piece {
    /// The same id on both sides. A promotion does not mint one and a
    /// demotion does not retire one — see [`Part`].
    pub id: Uuid,
    pub name: String,
    /// Whether this piece has a page of its own.
    ///
    /// Present so a surface *can* ask, not so it must: a track listing
    /// ignores it, and a "promote" button reads it.
    pub promoted: bool,
}

/// What a project does, and therefore what conventions apply to it.
///
/// Closed and small on purpose (`project.capability.closed`): each
/// variant carries a whole convention set — which tool directories are
/// recognised, which facets exist, which surfaces appear — so adding one
/// is a design act rather than a string.
///
/// # What may be added here, and what may not
///
/// ADR 0003 added `Session`, `Signal`, `Ignition` and `Keyflow` — the
/// names of four applications built on Task — and argued for them
/// explicitly: "what `keyflow` means is precisely *Keyflow opens this*."
/// ADR 0004 removed them, and the reason is worth having in front of
/// anyone tempted to put them back.
///
/// A capability says what **work** a project holds. `music-production`
/// and `video-production` are kinds of work: each one is a claim about
/// what tools wrote this tree, and it pays for itself immediately —
/// `files_domain::ignore` drops a Reaper `.rpp-bak` because the project
/// said it does music production, and it would be wrong to drop it
/// otherwise. That is a convention set, and declaring it is a design
/// act.
///
/// `keyflow` was not that. It carried no tool layout, no facet and no
/// ignore pattern — `layouts_for` and `ignores_for` in `files-domain`
/// both returned the empty slice for all four — because none of those
/// applications writes a session folder into a project tree. What it
/// carried was a *name*, and a name is the one thing a store must not
/// hold on its consumers' behalf. A primitive that enumerates its
/// consumers is not a primitive: it makes every application wait on a
/// release of the thing it is built on before it can say a word about
/// its own domain, and it means a sixth application cannot exist until
/// this enum admits it.
///
/// Which application opens a project is the application's business,
/// answered by looking at what is actually there — the node kinds and
/// asset shapes the project holds — rather than by a label maintained
/// here. So the rule for a new variant is: it names a *kind of work*
/// and it brings a convention set with it. If the honest description of
/// a proposed variant is "and then App X opens it", the answer is no,
/// and `docs/spec/unmet.md` records the resulting gap rather than
/// papering over it with a word.
#[cfg_attr(feature = "fake", derive(::fake::Dummy))]
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Facet, Serialize, Deserialize,
)]
#[serde(rename_all = "kebab-case")]
#[repr(u8)]
pub enum Capability {
    /// Sessions, stems, mixes. Reaper and Pro Tools layouts.
    MusicProduction,
    /// Footage, proxies, cuts, renders. Resolve and Premiere layouts.
    VideoProduction,
    /// Playing it live: live sets, backing tracks, rigs and setlists.
    /// Ableton Live and MainStage layouts. Beside `MusicProduction`,
    /// not instead of it — a live song that is also recorded holds both.
    LivePerformance,
}

impl Capability {
    /// The wire and frontmatter spelling.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MusicProduction => "music-production",
            Self::VideoProduction => "video-production",
            Self::LivePerformance => "live-performance",
        }
    }

    /// Parse a capability name. `None` for anything outside the
    /// vocabulary — the caller reports it rather than guessing.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "music-production" | "music_production" => Some(Self::MusicProduction),
            "video-production" | "video_production" => Some(Self::VideoProduction),
            "live-performance" | "live_performance" => Some(Self::LivePerformance),
            // `session`, `signal`, `ignition` and `keyflow` used to
            // parse, and deliberately no longer do. A project whose
            // frontmatter still carries one is not silently dropped:
            // `Capabilities` keeps it in `unrecognised`, which is the
            // whole reason that field exists, so a surface can say
            // "this project declares a word I do not know" instead of
            // pretending the line was never written.
            _ => None,
        }
    }

    /// Interpret a legacy `projectType` value.
    ///
    /// Separate from [`Self::parse`] because these are not capability
    /// names — they are the free-string type field this replaces, and
    /// keeping the two readings apart is what stops `projectType`'s
    /// vocabulary quietly becoming the capability vocabulary.
    #[must_use]
    pub fn from_project_type(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "music" | "audio" | "album" | "song" | "music-production" => {
                Some(Self::MusicProduction)
            }
            "video" | "film" | "documentary" | "video-production" => Some(Self::VideoProduction),
            // `general` and everything else: a project with no declared
            // conventions, which is a legible state and the honest
            // reading of a field that meant nothing in particular.
            _ => None,
        }
    }

    /// Every capability there is. Small enough to enumerate, which is
    /// the point of the vocabulary being closed.
    #[must_use]
    pub fn all() -> &'static [Self] {
        &[
            Self::MusicProduction,
            Self::VideoProduction,
            Self::LivePerformance,
        ]
    }
}

impl std::fmt::Display for Capability {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

// t[impl project.capability.multiple] — a set, not a type: `held` is a
// collection and every reader asks `has()` rather than comparing one value
/// A project's capabilities — the `capabilities:` list in frontmatter.
///
/// Holds what it recognised *and* what it did not, because
/// "unrecognised" is a thing a surface should be able to say. Dropping
/// the unknown values silently would make a typo indistinguishable from
/// an intentionally plain project.
/// On disk this is a **list of names**, not this struct:
///
/// ```yaml
/// capabilities: [music-production, video-production]
/// ```
///
/// The struct is the parsed form, and it carries a second field
/// (`unrecognised`) that has no business in frontmatter — it is what
/// *this* reader made of what was written, which the next reader must
/// work out for itself rather than inherit. So the serde impls below are
/// hand-written: a sequence out, a sequence in, and the sorting happens
/// on the way in.
#[cfg_attr(feature = "fake", derive(::fake::Dummy))]
#[derive(architect::JsonField, Debug, Clone, Default, PartialEq, Eq, Facet)]
#[repr(C)]
pub struct Capabilities {
    /// In the vocabulary, deduplicated, in declaration order.
    pub held: Vec<Capability>,
    /// Names that are not in the vocabulary, as written. Reported, not
    /// guessed at, and never written back — see the type's docs.
    pub unrecognised: Vec<String>,
}

impl Capabilities {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.held.is_empty() && self.unrecognised.is_empty()
    }

    #[must_use]
    pub fn has(&self, capability: Capability) -> bool {
        self.held.contains(&capability)
    }

    /// Build from written names, sorting the recognised from the not.
    ///
    /// Deduplicates while keeping declaration order: a project that
    /// lists a capability twice holds it once, and the order a human
    /// wrote is the order they read back.
    pub fn from_names<I, S>(names: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut out = Self::default();
        for name in names {
            let name = name.as_ref();
            match Capability::parse(name) {
                Some(c) if !out.held.contains(&c) => out.held.push(c),
                Some(_) => {}
                None if name.trim().is_empty() => {}
                None => out.unrecognised.push(name.trim().to_owned()),
            }
        }
        out
    }

    /// The single legacy `projectType`, read as a capability set.
    #[must_use]
    pub fn from_project_type(project_type: &str) -> Self {
        Capability::from_project_type(project_type).map_or_else(Self::default, |c| Self {
            held: vec![c],
            unrecognised: Vec::new(),
        })
    }

    /// What to write: recognised names only.
    ///
    /// Unrecognised values are not echoed back. Writing them would make
    /// this the field that accumulates every typo any editor ever made,
    /// which is the opposite of a closed vocabulary.
    #[must_use]
    pub fn to_names(&self) -> Vec<String> {
        self.held.iter().map(|c| c.as_str().to_owned()).collect()
    }
}

impl Serialize for Capabilities {
    /// Recognised names, as a plain sequence. See the type's docs on why
    /// `unrecognised` does not go out.
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeSeq;
        let names = self.to_names();
        let mut seq = s.serialize_seq(Some(names.len()))?;
        for name in &names {
            seq.serialize_element(name)?;
        }
        seq.end()
    }
}

impl<'de> Deserialize<'de> for Capabilities {
    /// A sequence of names, or a single name — `capabilities:
    /// music-production` is what a person writes when there is one.
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Written {
            One(String),
            Many(Vec<String>),
        }
        Ok(match Written::deserialize(d)? {
            Written::One(one) => Self::from_names([one]),
            Written::Many(many) => Self::from_names(many),
        })
    }
}

// ── Form ─────────────────────────────────────────────────────────────

// t[impl project.form.closed] — a fixed enum, and *optional*: the
// absence is `None` rather than a member, so "unclassified" never became
// a classification every match arm has to guess the meaning of
/// What shape of thing a project is — `project.form.closed`.
///
/// A fixed enum extended only in code, so conventions and UI can be
/// written against every member. **Optional**, and the absence is a real
/// state rather than a member: a project whose shape is not one we
/// recognise declares no form and is valid, nestable and complete
/// without one. A `Form::Other` would have made "unclassified" into a
/// classification, and every match arm would then have to guess what it
/// meant.
#[cfg_attr(feature = "fake", derive(::fake::Dummy))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Facet, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[repr(u8)]
pub enum Form {
    Song,
    Single,
    Ep,
    Lp,
    Album,
    Concert,
    LiveSet,
}

// t[impl project.form.components] — a component has no identity to
// promote, no parts and no deliverables. That is the whole difference
// between it and a project, and the reason a session is one
/// Something that may attach to a project or to one of its parts.
///
/// `project.form.components`: "a session is a component, not a project".
/// The distinction is that a component has no identity of its own to
/// promote, no parts, and no deliverables — it is a thing the work is
/// kept in.
#[cfg_attr(feature = "fake", derive(::fake::Dummy))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Facet, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[repr(u8)]
pub enum ComponentKind {
    /// A chart or lead sheet. **One chart is one arrangement**, so a
    /// song carries as many as it is played ways — the original, the
    /// condensed live cut, the acoustic reading. Which of them is the
    /// main one is the resources tier's business, not the roster's:
    /// `resources_proto::ChartDoc::is_default` (ADR 0003).
    Chart,
    /// A DAW session — Reaper, Pro Tools, Resolve.
    Session,
    /// A written score.
    Score,
    /// Lyrics.
    Lyrics,
}

/// How many of a component a thing may carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cardinality {
    /// Absent or present. A song has at most one set of lyrics — there
    /// is one text, however many ways it is played.
    Optional,
    /// Absent, present, or present several times. A song may be tracked
    /// in Reaper *and* Pro Tools, which the real archive does.
    Many,
}

/// One component actually attached.
#[cfg_attr(feature = "fake", derive(::fake::Dummy))]
#[derive(Debug, Clone, PartialEq, Eq, Facet, Serialize, Deserialize)]
#[repr(C)]
pub struct Component {
    pub kind: ComponentKind,
    /// What it is called. Where its bytes are is the Files layer's
    /// business — see `project.deliverable.binding`, which is the same
    /// distinction for the same reason.
    pub name: String,
}

impl Form {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Song => "song",
            Self::Single => "single",
            Self::Ep => "ep",
            Self::Lp => "lp",
            Self::Album => "album",
            Self::Concert => "concert",
            Self::LiveSet => "live-set",
        }
    }

    /// Parse a form name. `None` for anything outside the vocabulary —
    /// which reads as *no form*, because unclassified is a real state.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "song" => Some(Self::Song),
            "single" => Some(Self::Single),
            "ep" => Some(Self::Ep),
            "lp" => Some(Self::Lp),
            "album" => Some(Self::Album),
            "concert" => Some(Self::Concert),
            "live-set" | "live_set" | "liveset" => Some(Self::LiveSet),
            _ => None,
        }
    }

    #[must_use]
    pub fn all() -> &'static [Self] {
        &[
            Self::Song,
            Self::Single,
            Self::Ep,
            Self::Lp,
            Self::Album,
            Self::Concert,
            Self::LiveSet,
        ]
    }

    // t[impl project.form.grammar] — the grammar describes parts, and
    // says nothing about how many are promoted
    /// What this form expects its parts to be — `project.form.grammar`.
    ///
    /// `None` where the form expects no parts at all: a song is the unit
    /// its containers are made of, so a song expecting songs would be a
    /// grammar that never bottoms out.
    #[must_use]
    pub fn expects(self) -> Option<&'static str> {
        match self {
            Self::Song => None,
            Self::Single | Self::Ep | Self::Lp | Self::Album | Self::Concert | Self::LiveSet => {
                Some("song")
            }
        }
    }

    /// The components a part of this form may carry.
    #[must_use]
    pub fn part_components(self) -> &'static [(ComponentKind, Cardinality)] {
        match self {
            Self::Song => &[],
            // A song carries a chart per arrangement and zero or more
            // sessions, and one set of lyrics — the words are the same
            // however the song is played, which is exactly what makes
            // charts the plural one.
            Self::Single | Self::Ep | Self::Lp | Self::Album => &[
                (ComponentKind::Chart, Cardinality::Many),
                (ComponentKind::Session, Cardinality::Many),
                (ComponentKind::Lyrics, Cardinality::Optional),
            ],
            // A live set is where the several arrangements actually
            // show up: the same song charted long for the album and
            // short for the night.
            Self::Concert | Self::LiveSet => &[
                (ComponentKind::Chart, Cardinality::Many),
                (ComponentKind::Score, Cardinality::Optional),
                (ComponentKind::Lyrics, Cardinality::Optional),
            ],
        }
    }
}

impl std::fmt::Display for Form {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Where a project does not match the form it declared.
///
/// `project.form.grammar`: "a project that does not match its form is
/// valid and flagged, never rejected". So this is what a surface renders
/// as a note beside the project, and nothing anywhere refuses a write on
/// the strength of it.
#[cfg_attr(feature = "fake", derive(::fake::Dummy))]
#[derive(Debug, Clone, PartialEq, Eq, Facet, Serialize, Deserialize)]
#[repr(C)]
pub struct Divergence {
    /// The piece this is about, where it is about one.
    pub part: Option<Uuid>,
    /// What a person should read.
    pub note: String,
}

/// Where a project diverges from the form it declared.
///
/// Reports; never refuses. `project.form.grammar` is explicit that a
/// project not matching its form "is valid and flagged, never
/// rejected" — a studio's real tree diverges from every grammar
/// somebody writes for it, and software that refused the divergence
/// would be software they stop using rather than a tree that changes.
///
/// Empty for a project that declares no form, because there is nothing
/// to diverge from. Not "everything is wrong" — unclassified is a state,
/// not a violation.
#[must_use]
pub fn divergences(form: Option<Form>, parts: &Parts) -> Vec<Divergence> {
    let mut out = Vec::new();
    let Some(form) = form else {
        return out;
    };

    match form.expects() {
        // A container with nothing in it. Worth saying — an album with
        // no songs is a job someone has not started describing — and
        // worth saying gently, since that is exactly what a project
        // looks like on day one.
        Some(expected) if parts.is_empty() => out.push(Divergence {
            part: None,
            note: format!("a {form} expects {expected}s, and none are named yet"),
        }),
        Some(_) => {}
        // A form that expects no parts, carrying some. Not an error
        // either: a song divided into movements is a real thing, and
        // the grammar simply does not describe it.
        None if !parts.is_empty() => out.push(Divergence {
            part: None,
            note: format!(
                "a {form} expects no parts, and this one names {}",
                parts.len()
            ),
        }),
        None => {}
    }

    // Components a piece carries that its form does not describe. The
    // useful direction: a missing optional component is not news, and an
    // unexpected one means either the grammar is short or somebody typed
    // something odd — and both are worth a person seeing.
    let allowed = form.part_components();
    for part in &parts.0 {
        for component in &part.components {
            if !allowed.iter().any(|(kind, _)| *kind == component.kind) {
                out.push(Divergence {
                    part: Some(part.id),
                    note: format!(
                        "{} carries a {:?}, which a {form}'s parts do not describe",
                        part.name, component.kind
                    ),
                });
            }
        }
        // And cardinality: at most one set of lyrics, however many
        // charts and sessions.
        for (kind, card) in allowed {
            if *card == Cardinality::Optional {
                let n = part.components.iter().filter(|c| c.kind == *kind).count();
                if n > 1 {
                    out.push(Divergence {
                        part: Some(part.id),
                        note: format!(
                            "{} carries {n} {kind:?}s, and a {form}'s parts carry at most one",
                            part.name
                        ),
                    });
                }
            }
        }
    }
    out
}

// ── Lifecycle ────────────────────────────────────────────────────────

/// Something the two halves of a merge disagreed about.
///
/// `project.lifecycle.merge` says "a human chooses, and nothing is
/// silently discarded". A conflict is how the disagreement survives long
/// enough for that to happen: both values are here, the merged project
/// holds the one it was merged *into*, and a surface asks.
///
/// Not an error. A merge with conflicts is a successful merge — the two
/// halves of one job were started separately, which is the normal
/// outcome the rule describes, and people who did that disagree about
/// titles.
#[cfg_attr(feature = "fake", derive(::fake::Dummy))]
#[derive(Debug, Clone, PartialEq, Eq, Facet, Serialize, Deserialize)]
#[repr(C)]
pub struct Conflict {
    /// What disagreed: `title`, `form`, or a part's name.
    pub field: String,
    /// What the surviving project says.
    pub kept: String,
    /// What the absorbed project said. Kept, not discarded.
    pub absorbed: String,
}

/// The result of a merge.
#[cfg_attr(feature = "fake", derive(::fake::Dummy))]
#[derive(Debug, Clone, PartialEq, Eq, Facet, Serialize, Deserialize)]
#[repr(C)]
pub struct Merged {
    /// The project that now holds everything.
    pub project: Uuid,
    /// The id that was absorbed. Still resolves — see
    /// `project.lifecycle.merge-identity`.
    pub absorbed: Uuid,
    /// What a human has to settle. Empty is the ordinary case.
    pub conflicts: Vec<Conflict>,
}

// ── Deliverables ─────────────────────────────────────────────────────

/// What a deliverable is made of.
#[cfg_attr(feature = "fake", derive(::fake::Dummy))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Facet, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[repr(u8)]
pub enum Medium {
    Audio,
    Video,
    Image,
    Document,
}

/// Who a deliverable is for.
///
/// The ordering is deliberate and load-bearing: `Internal < Client <
/// Public`, so "reachable by at most this audience" is a comparison
/// rather than a match somebody has to keep exhaustive.
#[cfg_attr(feature = "fake", derive(::fake::Dummy))]
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Facet, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
#[repr(u8)]
pub enum Audience {
    /// The org's own. Never reachable from a client view.
    Internal,
    /// The people who commissioned the work.
    Client,
    /// Anyone.
    Public,
}

/// How much of the project one deliverable covers.
#[cfg_attr(feature = "fake", derive(::fake::Dummy))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Facet, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[repr(u8)]
pub enum Scope {
    /// One, for the project as a whole — the album master.
    WholeProject,
    /// One per piece, and it stays in step as pieces come and go.
    PerPart,
    /// A chosen extract. Does not expand on its own: an excerpt is
    /// picked rather than derived, so it exists once something is bound
    /// to it.
    Excerpt,
}

// t[impl project.deliverable.kind] — named, with a medium, a scope and
// an audience, and *declared*: there is no path here for anything to be
// discovered by looking at which renders seem final
/// A declaration of output the project owes someone.
///
/// `project.deliverable.scope`: five declarations, not twenty-one files
/// named individually. A `PerPart` audio deliverable of a ten-song album
/// is **one** of these.
#[cfg_attr(feature = "fake", derive(::fake::Dummy))]
#[derive(Debug, Clone, PartialEq, Eq, Facet, Serialize, Deserialize)]
#[repr(C)]
pub struct Deliverable {
    pub id: Uuid,
    /// What it is called: "Album master", "Per-song video".
    pub name: String,
    pub medium: Medium,
    pub scope: Scope,
    pub audience: Audience,
}

/// A project's deliverable declarations.
#[cfg_attr(feature = "fake", derive(::fake::Dummy))]
#[derive(
    architect::JsonField, Debug, Clone, Default, PartialEq, Eq, Facet, Serialize, Deserialize,
)]
#[repr(transparent)]
#[serde(transparent)]
pub struct Deliverables(pub Vec<Deliverable>);

impl Deliverables {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    #[must_use]
    pub fn get(&self, id: Uuid) -> Option<&Deliverable> {
        self.0.iter().find(|d| d.id == id)
    }

    #[must_use]
    pub fn has_name(&self, name: &str) -> bool {
        self.0.iter().any(|d| d.name.eq_ignore_ascii_case(name))
    }
}

// t[impl project.deliverable.binding] — an item exists as soon as it is
// declared, with nothing attached. Declared-and-unbound is the state a
// project is in at the start of a job, and the client view shows it as
// outstanding rather than hiding it
/// One concrete thing a declaration resolves to.
///
/// The expansion of a declaration against the project's pieces. A
/// `PerPart` audio declaration over ten songs is ten of these, and
/// eleven the moment an eleventh song is named — which is what
/// `project.deliverable.scope` means by "stay in step".
///
/// Derived on every read rather than stored. Storing it would make
/// "stays in step" a job somebody has to remember to run, and the
/// failure would be an album quietly owing ten deliverables after
/// growing an eleventh song.
#[cfg_attr(feature = "fake", derive(::fake::Dummy))]
#[derive(Debug, Clone, PartialEq, Eq, Facet, Serialize, Deserialize)]
#[repr(C)]
pub struct DeliverableItem {
    /// The declaration this came from.
    pub deliverable: Uuid,
    pub name: String,
    pub medium: Medium,
    pub audience: Audience,
    /// The piece it covers, for a per-part item. `None` for a
    /// whole-project one.
    pub part: Option<Uuid>,
    /// What to call this item — the declaration's name for a
    /// whole-project item, the piece's for a per-part one.
    pub title: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_vocabulary_round_trips_through_its_own_spelling() {
        for c in Capability::all() {
            assert_eq!(Capability::parse(c.as_str()), Some(*c));
        }
    }

    /// `live-performance` is in the vocabulary: it parses, it writes back
    /// as itself, and it sits beside `music-production` rather than
    /// replacing it — a live song that is also recorded holds both.
    #[test]
    fn live_performance_round_trips_beside_music_production() {
        assert_eq!(
            Capability::parse("live-performance"),
            Some(Capability::LivePerformance)
        );
        assert_eq!(
            Capability::parse(" Live_Performance "),
            Some(Capability::LivePerformance)
        );
        assert_eq!(Capability::LivePerformance.to_string(), "live-performance");
        assert!(Capability::all().contains(&Capability::LivePerformance));

        let caps = Capabilities::from_names(["music-production", "live-performance"]);
        assert!(caps.has(Capability::MusicProduction));
        assert!(caps.has(Capability::LivePerformance));
        assert!(caps.unrecognised.is_empty());
        assert_eq!(
            caps.to_names(),
            vec!["music-production".to_owned(), "live-performance".to_owned()]
        );

        // Through serde, the way frontmatter carries it: a sequence of
        // names out, the same set back in; a single name is a set of one.
        let json = serde_json::to_string(&caps).unwrap();
        assert_eq!(json, r#"["music-production","live-performance"]"#);
        let back: Capabilities = serde_json::from_str(&json).unwrap();
        assert_eq!(back, caps);
        let one: Capabilities = serde_json::from_str(r#""live-performance""#).unwrap();
        assert_eq!(one.held, vec![Capability::LivePerformance]);
        // The enum's own serde spelling is the frontmatter spelling.
        assert_eq!(
            serde_json::to_string(&Capability::LivePerformance).unwrap(),
            r#""live-performance""#
        );
    }

    /// An unrecognised name is kept as text, not turned into a
    /// capability and not dropped.
    #[test]
    fn an_unrecognised_capability_is_reported_rather_than_guessed() {
        let caps = Capabilities::from_names(["music-production", "wedding-videography"]);
        assert_eq!(caps.held, vec![Capability::MusicProduction]);
        assert_eq!(caps.unrecognised, vec!["wedding-videography".to_owned()]);
        // And it is never written back.
        assert_eq!(caps.to_names(), vec!["music-production".to_owned()]);
    }

    #[test]
    fn a_capability_listed_twice_is_held_once() {
        let caps = Capabilities::from_names(["music-production", "music_production"]);
        assert_eq!(caps.held, vec![Capability::MusicProduction]);
    }

    /// The compatibility path: the free string every existing page
    /// carries.
    #[test]
    fn a_legacy_project_type_reads_as_a_capability() {
        assert_eq!(
            Capabilities::from_project_type("video").held,
            vec![Capability::VideoProduction]
        );
        assert_eq!(
            Capabilities::from_project_type("album").held,
            vec![Capability::MusicProduction]
        );
        // `general` meant nothing in particular, and still does.
        assert!(Capabilities::from_project_type("general").is_empty());
        assert!(Capabilities::from_project_type("").is_empty());
    }

    #[test]
    fn parts_are_named_case_insensitively() {
        let parts = Parts(vec![Part {
            id: Uuid::nil(),
            name: "Overture".into(),
            references: None,
            components: Vec::new(),
        }]);
        assert!(parts.has_name("overture"));
        assert!(!parts.has_name("Daybreak"));
    }
}
