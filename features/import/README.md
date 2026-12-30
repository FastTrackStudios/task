# Importing old Task's data

Two crates, one job: bring an org's data from old Task into the new Task.

| Crate | Kind | Does |
|---|---|---|
| `old-task/old-task` | library | Pure. Turns what the old files said (`OldOrg`) into a `Plan` of the contracts' actions, and replays a plan into the stores (`Sinks`), answering with a `Report`. |
| `old-task/old-task-folder` | impl | Reads a copy of an org folder from disk (markdown, `timer.sqlite`) and offers `import(folder, &sinks, &options, &zones) -> Result<Report, FolderError>`. |

`task import old-task <folder> [--dry-run]` is wired by the CLI worker; it calls
`old_task_folder::import` with `Options { zone, dry_run, now }`. The owner's time zone
is required: old Task read a bare day, and expanded repeats, in its server's zone
and wrote nothing down.

## What it promises

- **Idempotent.** A record whose id is already in the store is left exactly as it
  is and counted `already_there`. Importing twice changes nothing, and a later
  edit in the new Task is never written over. (A record deleted in the new Task
  comes back on the next import: the old data still has it.)
- **Sure of what is there.** `task import old-task` first waits (up to a minute)
  until the Drive node has said what the other devices have. If it doesn't, nothing
  is imported: a record this computer hasn't heard of looks new, and writing it again
  would undo what was changed since. A dry run goes on, and its report says so. What
  one computer imported must have reached the node before another imports the same
  copy; the first one says so when it hasn't ("not on the Drive node yet").
- **Families arrive as they were.** An open or waiting to-do with finished subtasks
  stays open or waiting, and a subtask added later never finishes, or opens, a to-do
  that was there. Only a finished to-do with an open subtask is changed (it is opened),
  and the report says which.
- **Every minute counts once, and a forgotten clock is not work.** Where two stretches
  overlap the longer is cut around the shorter (a timer session comes before an inline
  row). A stretch over 16 hours is left out, and named with when it began, so its real
  end can be put in the copy and the import run again.
- **Nothing silently dropped.** Every record read is either imported, already
  there, or skipped with a reason. A field with a value and no place in the new
  contracts is a *loss* in the report. A guess is a *caveat*.
- **Counts match.** For every kind, `read = imported + already_there + skipped`
  (`Report::is_accounted`). After the swap, compare the report with the new
  stores' own counts.
- **Dry run.** `dry_run: true` applies the same actions to a copy of what the
  stores hold now, with the contracts' own rules, and writes nothing. Its counts
  are the ones a real run would give.
- **Read-only.** It never opens the folder for writing and never talks to a server.

## Making the copy of an org folder

The copy is made by the owner, from the old server, not by an agent. Old Task
runs as the `task-server` deployment in the `task` namespace of the k3s cluster
on `starcommand`. Each org is a folder under `/data/orgs/<slug>` (the data root
is `TASK_DATA_ROOT=/data`). Slugs seen in the old docs: `codywright`,
`fasttrackstudios`, `fasttrackaudio`, `days-to-praise`, `tombrooksmusic`.

What the importer reads from an org folder:

```
<org>/vault/            to-dos, captures (Records/inbox), events (Records/events)
<org>/projects/**/project.md
<org>/timer.sqlite      billable time
```

Anything else in the folder (wikis, mail, attachments) is not read, so it does
not need copying.

1. Pick a quiet moment, or pause writes. The server checkpoints the SQLite
   write-ahead log on its snapshot cycle; a copy taken mid-write can miss rows.
2. Make a consistent copy of `timer.sqlite`. The importer opens it immutable, which
   ignores a `-wal` file, and refuses a non-empty `timer.sqlite-wal` rather than
   miss rows silently. Either checkpoint on the server and copy the one file, or
   ask SQLite for a consistent copy:

   ```sh
   ssh starcommand
   kubectl -n task exec deploy/task-server -- sh -c \
     'sqlite3 /data/orgs/<slug>/timer.sqlite ".backup /tmp/timer.sqlite"'
   ```

   (If the image has no `sqlite3`, stop the writes, copy `timer.sqlite`,
   `timer.sqlite-wal` and `timer.sqlite-shm` together, and open the copy once
   with any SQLite tool so it checkpoints, then delete the two extra files. The
   `task admin snapshot` command also quiesces the server; it is the owner's call
   whether to use it.)
3. Copy the folder to a place on the machine that runs the import, leaving out
   what is not needed:

   ```sh
   mkdir -p ~/old-task-copy/<slug>
   ssh starcommand kubectl -n task exec deploy/task-server -- \
     tar -C /data/orgs/<slug> -cf - vault projects | tar -C ~/old-task-copy/<slug> -xf -
   ssh starcommand kubectl -n task cp task/<pod>:/tmp/timer.sqlite /tmp/timer.sqlite
   scp starcommand:/tmp/timer.sqlite ~/old-task-copy/<slug>/timer.sqlite
   ```

   (`kubectl cp` needs the pod name: `kubectl -n task get pods`.)
4. Make it read-only: `chmod -R a-w ~/old-task-copy/<slug>`.
5. Run a dry run first, read the report, then run it for real:

   ```sh
   task import old-task ~/old-task-copy/<slug> --dry-run
   task import old-task ~/old-task-copy/<slug>
   ```

   Run it again to see it say "already there" for everything.

Nothing here needs a secret. Do not copy `.env` files or tokens along with the
folder.

## What the report says

`Report` has, per kind (project, to-do, capture, event, timer session, inline
time entry), the counts read, imported, already there and skipped (with the file
or row, and the reason). Besides that:

- `losses`: a field with a value that the new contracts have no place for.
- `caveats`: a guess the importer made (a person it could not name, a day with a
  time of day dropped, a to-do the new list rules changed).
- `unread_pages`: pages whose frontmatter is not YAML. `other_pages`: notes in the
  vault that are not Task's.
- `missing`: a part of the folder that was looked for and is not there.

## Mapping, old to new

| Old | New |
|---|---|
| to-do page (`type: task` or tag `task`, anywhere in the vault) | `TodoAction::Add` |
| `id` (or v5 UUID of the vault path) | `Todo.id` |
| `title`, body | `title`, `notes` |
| `status` (`in-progress` becomes open; `waiting`; `done`...) | `Status` |
| `Waiting on X.` first line of body | `Waiting { person: X, asked_on: dateCreated }` |
| `priority`, `due`, `scheduled`, `timeEstimate` (minutes) | `priority`, `due`, `scheduled`, `estimate` |
| `tags` (minus `task`, minus `#`), `contexts` (`@`) | `tags`, `contexts` |
| `recurrence`, `recurrence_anchor`, `complete_instances` | `repeat`, `completed` |
| `completedDate` | `completed_on` |
| `workflow.parent` | `parent` (parents first) |
| `projectId` (or the first `projects:` link that names one, by unique title) | `project` |
| `createdBy`, `createdByName`, `dateCreated` | `creator`, `created` |
| `timeEntries` (inline) | timer entry `inline:<todo>:<start>` for the to-do |
| capture `Records/inbox/<id>.md` | `CaptureAction::Add` (waiting) or `Put` (processed, archived) |
| `processed_into`, `created_by*`, `sr-*`, `resurface_on` | `Became`, `creator`, review state, `resurface_on` |
| event `Records/events/*.md` | `EventAction::Add` |
| `start`, `end`, `all_day` | `When::Timed` (owner's zone) or `When::AllDay` |
| `recurrence`, `external_ref`, `tombstone`, `color`, `location`, `description` | `Recurrence`, `Outside` (partial), `tombstone`, `Color`, `location`, `notes` |
| wikilink properties | `Link { target, label, relation }` |
| `projects/**/project.md` | `ProjectAction::Create`, `SetState` (`planned` stays planned), `SetDates` |
| `timer_work_sessions` row | `TimerAction::Log` (finished) or `Start` (the last one still running) |
| row's `task_note_path`, else `project_id` | `For::Todo`, `For::Project` |

## What cannot be imported

These are in the report as losses, per record.

- Project: details body, priority, tags, parent (nesting), progress, parts,
  deliverables, lead, billing fields, agent fields. The new project has no place
  for them.
- To-do: a second project (named in the caveats), `milestoneId`, agent and dispatch fields, on-behalf-of, `workflow.*`
  other than `parent`, and any key the importer does not know. Time of day in
  `due` and `scheduled`.
- Capture: on-behalf-of.
- Event: link-less unknown properties, and the calendar and address of an outside
  identity (old Task kept only `system:id`).
- Timer: billable flag, rate, currency, invoice, tags, and who tracked it (the
  new timer has one person).
- Legacy `vault/Projects/*.md` pages (old Task no longer listed them): reported,
  not imported.
- An open inline time entry on a finished to-do (old Task closed those).
- The project of a session whose to-do is in another project, or none: the time counts
  where the to-do is (named in the caveats).
- A clock left running for more than 16 hours, and minutes another stretch has too.
