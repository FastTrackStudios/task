# The Task peer

`task-peer` is Task running on a machine that is always on. Phones and laptops
sleep; the peer doesn't, so it is the one place that can:

- answer **CalDAV** for a phone's calendar app (iOS Calendar, DAVx5), which
  shows Task's events and writes new ones back;
- answer **MCP** over HTTP for agents that can't run `task mcp` locally;
- **sync outside calendars** (Fastmail, iCloud, Nextcloud, Google): one peer
  talks to each account, so two devices never fight over one ETag;
- **raise reminders** by writing them into Task's documents (a "later" capture
  whose day has come, an event or a to-do placed in the calendar about to
  start, a timer left running), and take back one nobody has seen when its
  capture is processed, its timer stops, or a day after its start: no screen
  shows it from the moment what it is about moves, is deleted or is done.
  Nothing outside Task is notified: the app works out the same reminders
  itself when no peer runs. All-day events are not reminded.

It is a peer, not a server in the old sense: it holds the same Loro documents
every device holds, synced through a Drive node, and nothing is stored only
here. Lose its disk and it re-syncs.

## Running it on a server

The crate is `apps/task-peer` (its assembly is `task_assembly::peer`, behind the `peer` feature of `apps/task-assembly`). Build it
with `cargo build --release -p task-peer` and copy `target/release/task-peer`
to `/usr/local/bin`.

1. A user and folders:

   ```sh
   useradd --system --home /var/lib/task-peer --shell /usr/sbin/nologin task-peer
   install -d -m 0755 /etc/task-peer
   ```

2. Settings in `/etc/task-peer/config.toml` (start from
   `deploy/config.example.toml`).
3. A Drive node to sync through, and a token for it if it asks for one: one
   line in `drive.token_file` (mode 0600, owned by `task-peer`).
4. Install `deploy/task-peer.service` as
   `/etc/systemd/system/task-peer.service`, then
   `systemctl enable --now task-peer`.
5. Put a reverse proxy with TLS in front of `bind` (Caddy, nginx). The peer
   speaks plain HTTP and Basic credentials cross it; never expose `bind`
   directly. Point `https://<host>/.well-known/caldav` at it.

`deploy/Containerfile` is the same thing as a container image. Nothing in the
repo deploys anything.

**Released binary.** A `v*` tag also builds `task-peer` (`release-peer.yml`,
`just peer-bundle <tag>`) and puts `task-peer-<tag>-x86_64-unknown-linux-gnu.tar.gz`
and its `.sha256` on the tag's Release: one folder holding the stripped binary,
`config.example.toml` and `task-peer.service`. It is linked against the build
host's glibc; a Nix host relinks it (infra's `packages/task-peer-release`).

**Sharing a host with Drive.** Drive's node treats a connection from the
computer itself (loopback, not proxied, no token) as that computer, with every
permission, and checks every other connection's access token. The peer reads one
token, once, at start, and an access token lives 15 minutes, so a peer on a host
that runs its own Drive node runs where that node's loopback is its own: the same
machine, or the same container, with `drive.node = "ws://127.0.0.1:<port>/sync"`
and no token. A peer on another machine needs a token that outlives its start
(not built yet).

## Settings

A TOML file (`--config <file>`, else `$TASK_PEER_CONFIG`, else
`/etc/task-peer/config.toml`; a missing default file means the defaults), with
`TASK_PEER_*` environment variables laid over it. Unknown keys are refused.

| Key | Variable | Default | Is |
|---|---|---|---|
| `org` | `TASK_PEER_ORG` | `personal` | whose documents (`<org>/task:event`) |
| `owner` | `TASK_PEER_OWNER` | `me` | the name calendar apps see (what is made over MCP says it was made by `Assistant`, not by the owner) |
| `zone` | `TASK_PEER_ZONE` | `UTC` | the owner's IANA zone: which day it is, what a time with no zone means, and the zone of an event an older app stamped only `local` |
| `bind` | `TASK_PEER_BIND` | `127.0.0.1:8780` | where it listens |
| `data_dir` | `TASK_PEER_DATA_DIR` | `/var/lib/task-peer` | its copies of the documents, the issuer's keys |
| `issuer` | `TASK_PEER_ISSUER` | `https://auth.fasttrackstudio.app` | whose published keys check bearer tokens |
| `credentials_file` | `TASK_PEER_CREDENTIALS_FILE` | `<data_dir>/credentials.toml` | the secrets file |
| `drive.node` | `TASK_PEER_DRIVE_NODE` | this computer's node | Drive's websocket |
| `drive.token_file` | `TASK_PEER_DRIVE_TOKEN_FILE` | none | a file with Drive's token |
| | `TASK_PEER_DRIVE_TOKEN` | none | the token itself (environment only, never the file) |
| `sync.every_seconds` | `TASK_PEER_SYNC_SECONDS` | 300 | outside calendars |
| `reminders.check_every_seconds` | | 30 | how often the clock looks |
| `reminders.event_lead_minutes` | | 10 | an event or a placed to-do is raised this long before it starts |
| `reminders.event_grace_minutes` | | 15 | and up to this long after, for a peer that was down |
| `reminders.timer_limit_hours` | | 8 | a timer running this long is raised |
| `web.dir` | `TASK_PEER_WEB_DIR` | none | the web build to serve (needs an `index.html`) |

## Where credentials live

| What | Where | Notes |
|---|---|---|
| App passwords (one per device) | `credentials_file`, as SHA-256 hashes | shown once, when made |
| Outside calendar credentials | `credentials_file`, under `caldav/<id>` | the only copy; never in a Task document |
| Drive token | `drive.token_file` or `TASK_PEER_DRIVE_TOKEN` | |
| Issuer keys | `<data_dir>/issuer-keys.json` | public keys, a cache |

`credentials_file` is written with mode 0600 and replaced atomically; the peer
re-reads it when it changes, so a new app password works without a restart.
No secret is logged or printed, except an app password by `app-password add`,
once. The synced document `task:caldav` holds only each account's id, name,
server, user name, the calendars chosen and their sync tokens.

## Devices and agents

Each device gets its own app password, because iOS Calendar sends only Basic:

```sh
sudo -u task-peer task-peer app-password add iphone     # prints the password once
task-peer app-password list                             # names only
task-peer app-password remove iphone                    # signs that device out
```

On the phone: Settings, Calendar, Accounts, Add Account, Other, Add CalDAV
Account. Server: the peer's host name. User name: anything. Password: the app
password. DAVx5 and other apps work the same way.

Agents and Task's own apps can instead send `Authorization: Bearer <token>`
with an access token from the central issuer. The peer checks its signature
against the issuer's published keys (the way Drive does: EdDSA, `aud`
`architect-auth`, `token_use` `access`, not expired, `alg none` and device
statements refused) and that the token's `orgs` include this peer's org.

## Outside calendars

```sh
echo "$APP_PASSWORD" | task-peer caldav add church --server https://cloud.example.org/ --user ana
task-peer caldav sync church            # finds the account's calendars
task-peer caldav calendars church       # [ ] /calendars/ana/work/  Work
task-peer caldav enable church /calendars/ana/work/
task-peer caldav sync                   # every account, now
```

The password is read from standard input (`--bearer` for an OAuth token),
never from an argument. Adding an account again changes its credential and
keeps its name, its `--integration` and the calendars chosen. `caldav remove`
forgets the account and its credential; the events it brought in stay. The
peer syncs every enabled calendar every `sync.every_seconds`.

An event is removed from an outside calendar only when it was deleted in Task:
one that is merely missing here stays there. Nothing is synced until Task's
documents have loaded. More than five deletions at once (or more than half of a
calendar) are not sent at all. `task-peer caldav sync` says in words what it
left alone and why.

An event edited in both places keeps both edits when they are of different
parts of it (a new time here, a guest's answer there). When both changed the
same part, the outside calendar's stays, and what was dropped is written in the
event's history.

## Routes

| Route | Is | Needs |
|---|---|---|
| `GET /health` | `{"status":"ok", "drive":"online", ...}` (`offline` when the node isn't connected) | nothing |
| `/dav/...` | Task's events as a CalDAV calendar | app password (Basic) or issuer token (Bearer) |
| `/.well-known/caldav`, `PROPFIND /` | discovery (the same answers as `/dav`) | the same |
| `POST /mcp` | the same tools as `task mcp`, over HTTP | the same |
| everything else | the web build, if `web.dir` is set (`index.html` for a path with no file) | nothing: its data comes through Drive's own sign-in |

## What it doesn't do

It sends no notifications (no push, no email), and it runs no import: the
old-Task import is `task import old-task <folder>`, run from any device.
