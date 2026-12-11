# Task, the rewrite: how to work here

This branch (`rewrite` of FastTrackStudios/task) is Task rebuilt as a central
inbox, calendar and time tracker, on the FastTrackStudios Rust style guide.
It started empty and shares no history with `main`; nothing here replaces
`main` until the orchestrator swaps it.

- The plan: [`docs/plan.md`](docs/plan.md) (copied from Drive's `docs/stack.md`:
  "What Task is", "Projects", "Task's data lives in Drive", "Built the way
  Studio is being rebuilt"). Task's data is Loro documents synced through
  Drive, never rows in a Task database.
- The rules every worker follows: `/run/media/Development/task/BRIEF.md`
  (never push to `main`, never disturb anything live, no secrets, kache
  rules, what "done" means and how to report).
- The style guide: `docs/content/` in `/home/cody/.t3/projects/rust-best-practices`,
  and the `rust-style` skill, which is the guide as a review. Load it before
  writing Rust here.
- Studio's rewrite (`/run/media/Development/studio/rewrite`) is the template for
  everything; copy and adapt from it.
- Work lands on `rewrite` from `rw/<task>` worktrees, merged by the
  orchestrator only after CI is green. Never push to `main`.

## Commands

```sh
just test        # every test, in seconds
just check       # clippy for every target with -D warnings, and cargo xtask layout
just fmt         # cargo fmt --all -- --check
just ci          # fmt, check, test: what CI runs
just new <kind> <name> [<area>/<feature>]    # a new crate, in the right folder
just rebuilds    # how many crates recompile when each crate is edited
```

The environment is the devenv shell (`.envrc` loads it through direnv;
otherwise `devenv shell -- <cmd>`): Rust 1.99.1, mold, just, and kache as
the rustc wrapper. Check `rustc --version` says 1.99.1 before a long build.
Never set `RUSTFLAGS`, `CARGO_TARGET_DIR` or `RUSTC_WRAPPER`, and keep the
target directory named `target`, or kache stops sharing builds.

Every action is an enum variant with a pure `apply`; the UI, CLI, MCP and web
send the same value to one `execute`. Every service has a fake and a
conformance suite that every implementation runs.

## Folders follow kinds

Every crate declares its kind in its manifest (`[package.metadata.style] kind`)
and sits in the folder its kind belongs in. `cargo xtask layout` fails on
anything else.

| Folder | What goes there |
|---|---|
| `foundation/<crate>` | the contracts everything stands on (`time`, and the rest of Task's contracts). Contracts only. Hardly ever edited |
| `features/<area>/<feature>/<crate>` | a feature's contract, its implementations and its screens, side by side. What every feature in an area shares goes in `features/<area>/shared/` |
| `apps/<crate>` | the binaries, and the assemblies that wire them |
| `xtask/` | the one tool |

Names are what a person would call the thing, with no abbreviations. Inside a
feature the bare name is the contract; `-engine`, `-player` or `-document` does
the work; `-view`, `-face` or `-lane` is on screen.

## Kinds

| Kind | What it is | May depend on (workspace crates) |
|---|---|---|
| `contract` | values, actions, the rule for each action, errors, service traits. `#![no_std]`, `#![forbid(unsafe_code)]`, outside crates only from `contract-allow` | contracts |
| `library` | pure code: an algorithm, a file format, a parser | contracts, libraries |
| `impl` | does a contract's job: a document, a processor, a device, an adapter | contracts, libraries |
| `fake` | an in-memory implementation, for tests (also allowed in anyone's `[dev-dependencies]`) | contracts, libraries |
| `ui` | a screen for one idea | contracts, libraries, ui |
| `assembly` | names implementations and wires them. No logic | all of the above |
| `app` | a binary. Calls `telemetry::setup::init` first in `main` | contracts, libraries, ui, assemblies |
| `tool` | `xtask` | contracts, libraries |

The line that does the work: **an implementation is used by assemblies only**,
so editing one recompiles itself, an assembly and the apps. `cargo xtask layout`
also fails when an implementation recompiles **more than three crates**.

Make every crate with `cargo xtask new <kind> <name> [<area>/<feature>]`. It
writes the manifest with its kind, the starting `lib.rs` or `main.rs`, and the
crate's one line in the root manifest.

## Tests each kind owes

From the guide's `testing/_index.md`: a contract tests every action and every
refusal with plain values, and ships conformance tests (`time::conformance`);
every implementation and fake runs them; a processor is tested by calling
`process` by hand with the allocator counting; a screen tests every gesture as
a pure function; an assembly tests that everything is registered and the engine
starts; an app tests that it starts and does its one thing. No sleeps, devices
or network: seconds, not minutes. A ported crate brings its old tests first.

## Telemetry

`telemetry::setup::init(name)` (`features/platform/telemetry/telemetry`) once, first in each app's `main`, keeping the
guard. It prints to stderr and exports OTLP to the collector on `:4318`, which
forwards to OpenObserve (never Teley). `OTEL_SDK_DISABLED=true` turns export
off. Every metric's name is a constant in `telemetry::metric`, listed in `ALL`.
Every service is wrapped in `architect::Traced` once, in its assembly.

## One worker, one folder

- A worker owns one folder (a feature, or one crate) and edits nothing outside it.
- **The shared files are edited only by the orchestrator**: the root `Cargo.toml`,
  the assemblies in `apps/`, and `layout-budget.txt`. The one exception is the
  line `cargo xtask new` adds to the root manifest for a new crate; say so in
  the report.
- A recompile count that goes up needs `cargo xtask layout --record` and a
  commit message saying why. Only the orchestrator records.
- A change that architect or the layout tool needs goes in the report as the
  exact change; nobody edits them from here. They're pinned by rev in the root
  manifest.
