> Copied from Drive's docs/stack.md on 2026-12-11. This is the plan for Task's rewrite.

# The stack: Auth, Drive, Task

Proposed 2026-12-11. It changes [design.md](design.md): the spine's inbox,
tasks and calendar leave Drive for a new Task, and Drive becomes storage and
sync only. Until this is accepted, design.md stands.

## Three always-on peers, everything else on devices

| Peer | Is | Does |
|---|---|---|
| **Auth** (the issuer, FastTrackStudios/auth on architect-vps) | the one real server | accounts, sign-in, refresh, the published keys; peers check tokens themselves |
| **Drive** | the Drive app, run on a server | files, the Drive tree, pages, tags, links, the graph, the registry, sharing, sync of every document |
| **Task** | the Task app, run on a server | the same Task as on a phone or a desk, always online, with the web version |

The Drive and Task peers are **not special builds**: they are the same apps
as on every device, run on a machine that never sleeps. Nothing works only
because that machine runs different code.

Studio, Session, Ignition, Meals and the rest get **no server**. They are
apps on a device: they sync peer to peer through Drive, and can hand Task a
capture, a to-do or an event through `task-client`, whether or not the
Task peer is reachable.

## Drive becomes storage and sync

Drive keeps what every app needs the same way: files and blobs, the tree,
pages, tags, `drive:links`, the graph built from them, the registry of
devices and spaces, share links, and Loro sync of any document an app
gives it.

Leaving Drive for Task: the spine's `inbox` of tasks and its `events`
(`drive_spine::{add_task, tasks, put_event, calendar, recur, …}`), and the
spine's place in the Drive app. `drive_spine::{links, pages, tags,
comments, history}` stay: they are storage-shaped and every app uses them.

Today only the Drive app itself writes spine tasks and events
(`apps/drive/src/main.rs`), so the move breaks no other app.

## What Task is

**A central inbox, calendar and time tracker** for my real life: what I
need to do, what I'm waiting on other people for, where I need to be, and
where my time went. Three jobs, one small app.

| Job | Holds |
|---|---|
| **Inbox** | captures, processed once into to-dos (mine or waiting on someone), later, done or gone |
| **Calendar** | events, recurring ones included, and to-dos placed in time |
| **Time** | timers and time entries against a to-do, an event or a project |

Task is **its own app** on every device, beside Drive (not a surface in
the Drive app).

It is simple because it **links instead of holding**, and talks to
nothing outside its own jobs; the one exception is other calendars, over
CalDAV ([Calendar](#calendar)):

- A to-do about a chart has a `drive:links` entry to the chart; opening it
  opens Studio or Keyflow. Task never draws a chart, plays a mix or shows a
  file.
- Mail, messages and calls live in their own services (a mail app, Hermes
  for Signal, WhatsApp and the rest). An assistant reads those, writes a
  capture or a to-do into Task, and links the message to it.
- Agents' own work is tracked in GitHub issues, not Task. Assistants come
  into Task only to help organize: they capture, suggest, and link, and
  what they do shows as theirs.

### Inbox

The part of old Task that worked, **capture and process**
(`legacy/task/docs/spec/capture-and-process.md`), trimmed:

- **One way in.** The button, quick-add, a phone, an app, an assistant:
  every thought lands as a capture first, word for word.
- **Process once.** Each capture is decided once: a to-do, waiting on
  someone, an event, later (comes back on a date), done, delete. A note or
  a reference is a Drive page or a link, not something Task keeps.
- **A capture is not a to-do.** Drive's spine mixes them today; Task
  keeps them apart, so a fleeting thought never clutters the real list.
- **Today first.** What to do now is the first screen; overdue is the
  loudest thing on it.
- **Waiting on someone** is a to-do with a person on it (a Drive contact
  or just a name) and the date I asked. Chasing them happens outside Task.

### Calendar

Drive-spine's events move over as they are: one-off and recurring
(RRULE), dates left out, one meeting of a series overridden. Added: a
to-do can be given a time and shows in the calendar, and an app's event
(Studio's service on the 29th) links to the app's document.

**CalDAV, both ways:**

- **Task syncs with other calendars** (Google, iCloud, Fastmail, a
  church's Nextcloud): each linked account's calendars come in as events,
  and changes go back.
- **Task is a calendar server** to phones' own calendar apps: the
  always-on peer answers CalDAV, so the phone's calendar reads and writes
  Task's events directly (this replaces a read-only ICS feed).

The two worlds disagree on how edits meet: CalDAV has one copy on its
server and refuses a stale write (ETags); Task's events are Loro and
merge. So:

- **One peer talks to each outside account**: the always-on Task peer.
  Two devices syncing the same Google calendar would each push the same
  change, and fight over its ETag.
- Each synced event keeps its outside identity (the account, `href`,
  `etag`, `UID`) beside its Task fields; Task's `Event` and its RRULE
  code already speak iCalendar, so a recurring event and its overridden
  meetings map one to one.
- Devices edit events offline as usual; the peer sends the merged result
  out when it next syncs, and takes the outside change in when the
  outside server refuses it (a conflict is resolved toward the newer edit
  and recorded in the event's history, never dropped silently).

### Time

- **One timer running at a time**, started from a to-do, an event or a
  project, or with nothing and filed later.
- **Time entries** are kept as their own records (start, end, what they
  were for), so an entry made offline on the phone and one on the laptop
  both survive.
- **Where the time went**: by day, by project, by person or client.
  A view, computed on the device; nothing stored.

### The always-on Task peer

It holds Task's documents like any device, and adds only what needs
something awake:

| Job | Why it needs the always-on peer |
|---|---|
| **Reminders and resurfacing** (a "later" capture due, an event about to start, a timer left running) | a clock that runs while every device sleeps |
| **The web version**, and a link to one to-do or event that always opens | a browser has nothing installed |
| **CalDAV**: syncing outside calendars, and serving phones' own calendar apps | one peer per outside account; phones need one address |
| **The MCP endpoint** assistants use when no device of mine is on | something has to answer |

### Projects: one shared document, a library from Task

A project is a piece of work, and both apps have a real stake in it:

- **Task**: its state and dates, its to-dos, events and time.
- **Drive**: its parts (folders on any computer, in any org), which are
  kept on the always-on peer, folders lent by another org, and who may
  read them (`drive-files/src/projects.rs` today). Drive enforces that,
  so it must work with Task absent.

So there is **one project**, one Loro document per project, and Task's
repository provides the concept as a small library both apps use:

```text
features/project/
  project/        contract: Project, ProjectAction, apply, ProjectError (no_std)
  project-document/   implementation: the project document's layout
  project-fake/
```

| Section of the project document | Written by | Holds |
|---|---|---|
| `core` | either app | id, name, kind (schema.org), created, people, app documents |
| `work` | Task | state, dates, and nothing else: to-dos, events and time point *at* the project from Task's own documents |
| `files` | Drive | parts, availability, lending, `shared_with` |

- **Drive works without Task**: it creates a project (core and files),
  and Task, installed later, sees it and adds work. Task works without
  Drive's files the same way.
- **Each app writes only its section** and leaves the other's alone, so
  one app's upgrade never rewrites the other's data; `core` changes only
  through `ProjectAction`, which both apps share.
- **The contract is a protocol** (Drive's principle 6): versioned,
  changed rarely, `no_std`, with no dependency on either app. Drive
  depends on `project` and `project-document` from Task's repository and on
  nothing else of Task's.
- Drive's rules (`AddToProject`, the `Project` scope), its MCP tools and
  the graph's `part` edges keep their names and move onto the shared
  document; the registry's `projects` map migrates into it.

## Task's data lives in Drive

Task's documents are Loro documents synced by Drive, not rows in a
database on the Task peer. A capture or a time entry made offline lands
in the org's Task document and Drive carries it everywhere. Lists, the
calendar's range and the time totals are projections built on each
device: rebuilt from the documents, never edited.

## Built the way Studio is being rebuilt

Task is rebuilt the way Studio's `rewrite` is (1,885 commits as of
2026-12-10, on the plan in `rust-best-practices/proposals/studio`):
**write the skeleton new, port the organs**, on an empty branch beside the
old code, swapped in only behind a gate a check proves.

### Where the work lives

- **A `rewrite` branch in FastTrackStudios/task**, started empty (an
  orphan, no shared history), checked out on the development drive beside
  the old code (`/run/media/Development/task/rewrite`). Work lands from
  `rw/<task>` branches, merged only when CI is green. Nothing is pushed to
  `main` until the swap.
- **Architect `lean`**, pinned the way Studio pins it (a tag, or a
  reviewed rev): the service and processor macros, `Deps`, `Traced`, and
  the shared layout check.
- The same tooling as Studio's rewrite: devenv (Rust pinned, mold,
  kache), `just test | check | fmt | ci | new | rebuilds`, `cargo xtask
  layout` and `cargo xtask new <kind> <name> [<area>/<feature>]`,
  `layout-budget.txt`, an `AGENTS.md` copied from Studio's, `TESTS.md` and
  `PERF.md`.

### The layout

Every crate declares its kind (`contract`, `library`, `impl`, `fake`,
`ui`, `assembly`, `app`, `tool`) and sits in the folder its kind belongs
in; an implementation is used by assemblies only and recompiles at most
three crates.

```text
foundation/
  time/               dates, times, durations, ranges; time-conformance
  people/             a person on a to-do: a Drive contact or a name
features/
  project/project/    the shared project (above): project, project-document, project-fake
  inbox/
    capture/          capture, capture-document, capture-fake
    todo/             todo, todo-document, todo-fake
    process/          process: the outcomes, as one action over capture and todo
    inbox-view/       ui
  calendar/
    event/            event (with RRULE and the outside identity), event-document, event-fake
    caldav/           caldav (syncing one outside calendar), caldav-client, caldav-fake
    caldav-server/    impl: Task's events served to phones
    calendar-view/    ui
  time/
    timer/            timer (one running, entries), timer-document, timer-fake
    time-report/      library: where the time went
    timer-view/       ui
  today/
    today/            library: what's now, what's overdue, what's next
    today-view/       ui
  storage/
    drive-documents/  impl: the `*-document` crates' Loro documents, carried by drive-client
apps/
  task/  task-assembly/     the app: desktop, phone (the same assembly)
  task-peer/                the always-on Task: the app's assembly plus web, clock, CalDAV, MCP
  task-web/  task-web-assembly/
  task-cli/                 `task`, including `task mcp`
```

`features/project/project` is a contract crate (`no_std`, outside crates
only from `contract-allow`), and `project-document` an implementation
with no dependency on the rest of Task: Drive depends on those two by a
pinned rev of Task's repository, and on nothing else of Task's.

### Skeleton new, organs ported

| | Do | From |
|---|---|---|
| **The skeleton**: the contracts, the actions and their rules, the documents, the assemblies, the checks | **write new** | old Task's shape (feature crates over a shared server, one crate per layer) is what's being left |
| **Recurrence and the calendar's layout of a range** | **port, tests first** | `drive-spine/src/recur.rs` and `calendar` (Drive) |
| **An event's outside identity** (the integration, `href`, `etag`, `UID`) | **port** | old Task's `features/scheduling/scheduling-proto/src/cal_event.rs` |
| **Capture and process** | **rewrite, with the old code and spec open; tests and requirement ids first** | old Task's `features/inbox` (1,493 lines, 5 test files) and `docs/spec/capture-and-process.md` |
| **Timer and time entries** | **rewrite, old tests first** | old Task's `features/timer` (2,614 lines, 3 test files) |
| **Drive's projects** | **port into `project-document`** | `drive-files/src/projects.rs`, with its tests |

### Tests and numbers

- Every contract tests every action and every refusal with plain values,
  and ships conformance tests that its implementations and fakes all run.
- Every `*-document` has a convergence test with lost messages: a phone
  and a laptop capturing, scheduling and timing offline, then meeting.
- CalDAV is tested against a fake server that refuses stale ETags, and
  against recorded responses from real ones; never against the network.
- Tests run in seconds with no sleeps, devices or network.
- One telemetry setup per app, OTLP to the local collector; every service
  `Traced` once in its assembly; a baseline in `PERF.md` as each piece
  starts working.

## Order of work

1. **Step 0**: the `rewrite` branch, the workspace, devenv, the layout
   check and budget, `just`, telemetry, CI.
2. **The skeleton, in order, few hands**: `time`, `people`, then the
   contracts (capture, todo, process, event, timer, project) with their
   rules, conformance tests and fakes. No I/O.
3. **`*-document` implementations** over drive-client, with convergence
   tests; `task-cli` capturing, processing, scheduling and timing on one
   device.
4. **The shared project**: `project-document` takes Drive's projects and
   their tests; Drive moves onto it (its rules, MCP tools and graph keep
   working).
5. **The app**: Today, the inbox, the calendar, the timer; desktop and
   phone.
6. **The always-on peer**: web, reminders, MCP, then CalDAV (serving
   phones first, then syncing outside accounts).
7. **Move the spine**: the Drive app stops showing tasks and events;
   `drive_spine` loses them. Bring over my open to-dos, inbox and events
   from old Task.

## The swap

`rewrite` replaces Task's `main` only when every one of these is shown
by a check, not by judgement:

1. Everything in a `PARITY.md` written at the start (what old Task did
   that this Task keeps, each with its check) passes.
2. On `rewrite`: `cargo xtask layout`, clippy for every target, every
   test, and CI are green.
3. My open to-dos, inbox and events from old Task are imported, and the
   counts match.
4. The old `main` is kept: a `legacy-<date>` tag and a `legacy` branch at
   its commit, pushed and confirmed on GitHub.

Then `rewrite` is pushed to `main` with `--force-with-lease` naming the
old commit. The old Task server keeps running until the import in 3.

## Decided

- The new Task is built in **FastTrackStudios/task**, on a `rewrite`
  branch, the way Studio's rewrite is.
- Task is **its own app** on each device.
- **Events are Task's**, synced with other calendars over CalDAV.
- **Projects are one shared document**, its contract and document a small
  crate pair in Task's repository; Drive depends on them and works
  without Task.

## Open questions

1. **Outside calendar accounts' credentials**: kept on the always-on
   peer only (it is the one that syncs), sealed the way the auth issuer
   keeps its keys.
