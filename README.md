# Task

A central inbox, calendar and time tracker for one person's real life and the
real people around them.

- **Inbox**: captures and to-dos, in one place.
- **Calendar**: events, with recurrence, shown with CalDAV calendars and with
  what Season has scheduled.
- **Time**: timers and entries.
- **Projects** are one shared document; Task **links instead of holding**, so a
  to-do about a chart carries a `drive:links` entry to it.

Task's data is Loro documents synced through [Drive](https://github.com/FastTrackStudios/drive),
never rows in a Task database, so every device edits offline and changes
appear live on the others. The design is in [docs/plan.md](docs/plan.md).

This is the `rewrite` branch: Task rebuilt on the FastTrackStudios Rust style
guide. [AGENTS.md](AGENTS.md) says how to work here.

## Build and test

The toolchain comes from the devenv shell (direnv loads it from `.envrc`;
otherwise prefix commands with `devenv shell --`).

```sh
just ci      # fmt, clippy -D warnings, crate layout check, every test
just test    # every test
just new contract <name> [<area>/<feature>]   # a new crate in the right folder
```
