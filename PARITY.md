# Task rewrite: parity inventory

Read-only research of old Task (`/run/media/Development/task/main`, a4093211) and Drive's spine
(`/run/media/Development/fasttrackstudio/drive`, `cdce1634`) for the rewrite brief
(`/run/media/Development/task/BRIEF.md`). Nothing was run, no server was contacted, nothing was changed
except this file.

Paths are relative to old Task unless they start with `drive:` (Drive repo) or `studio:` (Studio's rewrite).
`F` = `features/`, `UI` = `crates/ui/src`, `TU` = `features/task/task-ui/src/views`,
`VC` = `features/view/view-calendar/src`.

How to read the tables: columns are `id | behaviour | old code | old tests | check in the new code`.
Check names are proposals, written as `contract: test_name`; the contracts are `capture`, `process`, `todo`,
`event`, `timer`, `project`, `today`. A row with "(new)" has no old code: it is required by
`drive/docs/stack.md` and has nothing to port. "Decision" means the brief does not settle it; the
decision I took is written in the row, so a worker need not ask.

Decisions that apply to many rows (made here, reasons given):

- **Single person.** No orgs, slugs, assignees, "mine", bots-on-behalf-of. A to-do has no assignee; the person
  it waits on is a separate field. Reason: stack.md "one person's real life".
- **Day-plan blocks (templates, "maintenance hour", modes, `BlockCategory`) are left behind.** The Planner
  keeps events, to-dos placed in time, free gaps and the now line. A block-with-a-task becomes a to-do with
  `scheduled_start` + `estimate`. Reason: stack.md names three jobs and no blocks; the mode feature needs
  blocks and is the largest piece of old code that nothing in the plan asks for.
- **Note and reference outcomes become a `drive:links` entry** (a Drive page or a link), not a vault note.
- **Process outcomes** are: to-do, waiting on someone, do it now (to-do + timer), event (new), project, later,
  done, delete (stack.md Inbox). Keep, Undo as in old.
- **Capture, to-do, event, time entry, project are separate records** (stack.md "A capture is not a to-do").

---

## 1. Kept behaviour

### 1.1 Inbox: capture, process, outcomes

| id | behaviour | old code | old tests | check in new code |
|---|---|---|---|---|
| `process.capture.single-path` | Every capture (button, quick-add, CLI, assistant) lands in the inbox as a capture first; quick-add captures then opens processing on that one item | UI/process.rs:155-271; UI/stores.rs:765-815 | integration `tests/integration/tests/it/process.rs:101` `a_capture_processed_into_a_task_links_back_to_it` | capture: `every_entry_point_writes_one_capture` (no API creates a to-do without a capture first) |
| `process.capture.process-now` | A capture surface offers Process now: the card opens on an unstored capture; the first decision writes it once; closing undecided files it open ("In your inbox" toast) | UI/process.rs:154-271 | `TU/composer.rs:1168` `process_now_is_offered_while_it_is_still_a_capture`; playwright `apps/tests/playwright/capture-process-now.spec.js:39,:82` | process: `closing_an_unstored_capture_files_it_open`; `first_decision_writes_once`; UI check same as playwright |
| `process.capture.as` | One capture surface; a capture becomes a to-do only when given something a to-do has (date, priority, project, context, repeat, subtask); `project:`/`new project` picks Project | TU/composer.rs:1-45; UI/new_issue.rs | composer.rs:1168,1207,1215,1225,1284 | process: `giving_a_capture_a_date_makes_a_todo`; `plain_text_stays_a_capture` |
| `process.capture.verbatim` | `body` is the capture verbatim; no decision rewrites it; a processed item names what it became in `processed_into` | F/inbox/inbox-proto/src/decision.rs:70-100 | decision.rs:269 `every_decision_keeps_the_words`; integration process.rs:94-149; `apps/server/tests/it/capture_peers_e2e.rs:115` | process: `every_decision_keeps_the_words` (all outcomes); capture: `processed_into_walks_back` |
| `process.due` | Due = open and (no `resurface_on` or one that has come), or `suggested`; processed/archived never due; list, tab badge and Today count use this one rule; oldest capture first (ties by id) | F/inbox/inbox-proto/src/inbox_item.rs:204-245 (`in_review_queue`, `is_due`, `due_queue`) | inbox_item.rs:282 `review_queue_rule`; integration process.rs:55; UI/pages/inbox.rs:596 `the_deck_holds_due_open_items_and_suggestions` | capture: `due_is_open_and_resurfaced_or_suggested`; today: `badge_count_equals_deck_length` |
| `process.suggestion` | A suggested capture (from an assistant) shows with its source, is out of the trusted queue until kept (to open) or dismissed (deleted); any other decision accepts it in passing | decision.rs `Keep` (:60-65, :85); UI/process.rs:437-445 | decision.rs:294 `later_puts_it_off_and_accepts_a_suggestion`; integration process.rs:825 | process: `keep_opens_a_suggestion`; `dismiss_removes_it`; `any_decision_accepts_it` |
| `process.outcome.task` | "Make a task" parses the first line like quick-add (`@context #tag [[Project]] date !priority recurrence`) into an editable title/project/contexts/due/estimate; the rest becomes details; creates the to-do then writes the capture `processed` into it | F/task/task-proto/src/capture.rs:43; UI/process.rs:894-1143, 965; UI/stores.rs:848-870; decision.rs:35 | UI/process.rs:1181 `a_capture_drafts_the_task_quick_add_would_make`; :1197 `a_bare_capture_keeps_its_words`; :1204 `context_chips_lead_with_...`; integration process.rs:101 | process: `task_outcome_creates_todo_then_closes_capture`; todo: parser tests in 1.2 |
| `process.outcome.order` | The capture's own status change is the LAST write, so a failed create leaves the capture open | decision.rs:15-20 (module doc), `Decision::apply` | integration process.rs:599 (note clash leaves capture open) | process: `failed_create_leaves_capture_open` (fake that fails the todo write) |
| `process.outcome.mine` | Processed work lands on the maker's list (assignee = maker) | F/task/task-proto/src/action.rs:46 `is_mine` | action.rs:122 `assignment_decides_mine_and_shape_is_the_signed_out_fallback` | Reduced: single person, so every to-do is mine. Check: todo: `processed_todo_appears_on_the_list` |
| `process.outcome.waiting` | Waiting on someone: same shape, status `waiting`, details gain "Waiting on X." | UI/process.rs:965-990 | integration process.rs:519 `waiting_on_someone_is_a_waiting_task_the_capture_names` | process: `waiting_outcome_sets_person_and_asked_date` (structured `waiting_on` + `asked_on` fields are new; old stored a text line) |
| `process.outcome.now` | Do it now: creates the to-do in progress with one running time entry; card shows "Doing: ..." with elapsed; Done closes the entry and completes; Pause closes and sets back to todo | UI/process.rs:328-345, 410-424, 575-608, 673-690 | integration process.rs:558 `do_it_now_starts_the_clock_on_the_task_the_capture_became` | process: `do_it_now_creates_todo_and_starts_timer`; `pause_stops_timer_and_reopens`; `done_stops_timer_and_completes` (the timer is a `timer` entry now, not an inline `timeEntries`) |
| `process.outcome.project` | "It's a project" creates a project titled from the first line; capture `processed_into = project:<id>` | decision.rs:115 `project_ref`; UI/process.rs:425-430; UI/stores.rs:874-897 | integration process.rs:697 `a_project_capture_links_back_to_its_project` | process: `project_outcome_links_back` |
| `process.outcome.event` | (new) Decide a capture is an event (date, time, place) | none; stack.md Inbox | none | process: `event_outcome_creates_event_and_closes_capture` |
| `process.outcome.later` | Snooze by spaced repetition: Soon/Maybe/Someday = Hard/Good/Easy; item stays open with new `resurface_on`, interval, ease, reviews; labels "Back in 3 days" | F/inbox/inbox-proto/src/schedule.rs:23-125 (`schedule`, `review`); UI/process.rs:619-636, 1160-1175 | schedule.rs:131,139,148,157,163,169,177 (`new_item_good_grows_by_base_ease`, `easy_raises_ease_and_applies_bonus`, `hard_lowers_ease_floored_and_halves_interval`, `hard_floors_ease_at_min`, `interval_capped_at_max`, `delay_folds_into_good`, `review_sets_due_and_bumps_reviews`); integration process.rs:725 | process: port all 7 schedule tests verbatim; `later_is_not_due_until_resurface_on` |
| `process.outcome.done` | Already handled: `processed`, `processed_into` empty; recorded, not deleted | decision.rs:75-79 | decision.rs:281 `into_links_back_and_done_links_nothing`; integration process.rs:765 | process: `done_is_recorded_not_deleted` |
| `process.outcome.delete` | Delete removes the capture; an unstored quick-add capture writes nothing | decision.rs:86; UI/process.rs:401 | integration process.rs:791 | process: `delete_removes`; `deleting_unstored_writes_nothing` |
| `process.undo` | Later, Done and Delete offer Undo that writes the item back exactly (recreated if deleted); task/project outcomes do not offer Undo | decision.rs:101-111 (`undoable`, `undo`); UI/pages/inbox.rs:348-392; UI/process.rs:240 | decision.rs:305 `delete_removes_and_undo_restores_exactly`; integration process.rs:725,765,791 | process: `undo_restores_exactly` for each of the three; `task_outcome_is_not_undoable` |
| `process.card` | One card, no modes: Do it now (d), Add to a project (p/t), Write a note (n), Snooze (s/l); smaller: Keep as reference (r), It's a project, Already done, Delete (x), Skip (space) in the deck; each step can go back | UI/process.rs:299, 450-470, 523-573 | playwright capture-process-now.spec.js:39 (all 8 labels) | UI check on the same spec; process: `card_offers_the_listed_outcomes` (note/reference keys replaced, see Left behind) |
| `process.capture.marks` | A row reads `#tag` as a badge (colour fixed by tag) and `@context` as a chip without changing words; bare numbers (`#12`) and emails are not marks | UI/people.rs:23-245 (`marks`), UI/pages/inbox.rs:221 | `people.rs` unit tests (4: marks, handle/name first/full); integration process.rs:69 | capture: `marks_read_tags_and_contexts_not_numbers_or_emails` |
| `process.capture.people` | A person named by `@handle` or capitalised name is drawn where named (avatar + first/full name), tapping opens their profile | UI/people.rs:304-320 | people.rs unit tests | Reduced: names show as text; a Drive contact link is a `drive:links` entry. Check: capture: `named_person_is_a_mark` |
| `inbox.source` | `source` names the surface (`ui`,`cli`,`watch`,`mcp`,`email`); an assistant says `mcp`, never `agent` | F/inbox/inbox-proto/src/inbox_item.rs:46-50; spec `attribution.created-by` | vault_inbox.rs `created_by_is_write_once` | capture: `source_is_kept` |
| `attribution.created-by` / `.immutable` | Creator ref + display name stamped by the server side, never from the payload, written once (not changed by update, stale copy, upsert, merge) | inbox_item.rs:52-91; F/task/task/src/backend.rs:229-236; spec capture-and-process.md "Who made it" | vault_inbox.rs `created_by_is_write_once`; backend.rs:795 `created_by_is_write_once_and_filters`; `vault_doc` `a_creator_survives_every_later_text` | Reduced (decision): keep `created_by` + `created_by_name` write-once so an assistant's capture shows as its own (stack.md "what they do shows as theirs"); drop `on_behalf_of` and every filter. Check: capture: `creator_is_write_once_across_merge` (a CRDT merge test with lost messages) |

### 1.2 To-dos: fields, states, waiting on, today/overdue, sorting

| id | behaviour | old code | old tests | check in new code |
|---|---|---|---|---|
| `todo.fields` | Fields listed in section 4.2 are the model | F/task/task-proto/src/model.rs:102-345 | doc.rs round-trip tests | todo: `new_todo_covers_every_kept_field` (section 4.2 list) |
| `todo.status.set` | Statuses `open`, `in-progress`, `done`, `cancelled`, `waiting`; parse accepts synonyms (`todo`,`none`, `doing`, `completed`, `canceled`, `blocked`) | model.rs:438-470 | model.rs:896 `terminal_set_covers_synonyms_and_is_case_insensitive` | todo: `status_parses_synonyms` (import needs them; the vault is hand-edited) |
| `todo.status.terminal` | One terminal set (`done complete completed shipped cancelled canceled abandoned archived`); every surface asks the one function | model.rs:496-545 | model.rs:896 | todo: `terminal_set_is_one_function` |
| `todo.status.track` | Entering in-progress starts a time entry (unless one runs); leaving closes it; a task not in progress never keeps a running clock | model.rs:514-535; backend.rs:231-238 | backend.rs:554 `status_transitions_track_time_and_cascade_stops_the_parent_clock` | todo+timer: `in_progress_iff_timer_running` (the invariant, now across to-do and `timer` documents; offline merge case included) |
| `todo.click` | Checkbox completes; on a finished one reopens; nothing else (no in-progress step) | F/task/task-proto/src/relations.rs:468-488 | relations.rs:493 `the_checkbox_completes_and_reopens`; :504 `tracking_starts_and_stops_work` | todo: `click_completes_and_reopens`; `track_toggles_in_progress` |
| `todo.subtasks` | Subtask = to-do whose parent is X; completing a parent completes open children; last child done completes the parent; reopening a child reopens a done parent, not vice versa | relations.rs:359-402 (`cascade_status`); backend.rs:240-258 | relations.rs:409,426,442 (`last_child_done_completes_parent`, `parent_done_completes_open_children_only`, `reopening_child_reopens_done_parent_but_not_vice_versa`); backend.rs:587 `update_cascades_across_the_family`; TU/subtasks.rs:105,111 | todo: port 3 cascade tests + `cascade_converges_after_concurrent_edits` (new: two devices) |
| `todo.subtasks.arrange` | Children follow their parent in lists; orphans stay roots | relations.rs:285 `arrange_families` | relations.rs:316 `children_follow_their_parent_and_orphans_stay_roots` | todo: same name |
| `todo.priority` | Priorities none/low/normal/high/critical (+ aliases medium/med/urgent); default normal; sort rank critical<high<normal<low<none | model.rs:558-596; F/task/task-proto/src/due.rs:107-117; UI/task_sort.rs:16 (also accepts p0..p3) | none direct | todo: `priority_parses_aliases`; `priority_rank_order` |
| `todo.due.rule` | Due on a day = due date on/before that day (YYYY-MM-DD prefix; `scheduled` counts only where asked) | model.rs:551 `is_due_on_or_before` | model.rs:917 `due_counts_due_or_scheduled_by_date_prefix` | todo: same name |
| `todo.today.rule` | A to-do is Today work when in progress OR due on/before today; Today queue = open + that | F/task/task-proto/src/due.rs:95-125 `is_due_now`, `is_today_work` | due.rs:195 `due_is_open_and_in_hand_or_dated_today_or_before`; :255 `no_date_no_queue` | today: `today_is_in_progress_or_due_by_today` |
| `todo.today.order` | Order: relevance rank (in-progress 0, focus 1, timer's project 2, due 3, rest 4), then oldest due (undated after dated), then priority, then title (case-insens), then id | due.rs:129-160 `due_order`, `due_queue`; relevance.rs:162 | due.rs:219 `the_queue_leads_with_work_in_hand_then_oldest_due`; :232; :246; :261; :268 | today: port the 6 due tests; drop focus rank (modes left behind) |
| `todo.overdue` | Overdue = due before today; counted by `overdue_count`; loudest thing on Today; overdue band offers Move all to Today / Tomorrow | due.rs:162; TU/list.rs:172-190, 326 | TU/list.rs:463 `today_holds_overdue_due_today_and_in_progress`; :528 `the_overdue_band_holds_only_past_due_work` | today: `overdue_count`; UI: band reschedules all in one action |
| `todo.sections` | List sections: Today (overdue + due today + in progress), Upcoming (dated), Anytime (undated, grouped by project, unfiled last), Done (collapsed) | TU/list.rs:68-125, 208-232 | list.rs:463,496,509,528,543 (`the_oldest_date_leads_and_undated_work_follows`, `today_is_the_due_queue_order_and_follows_the_page`, `anytime_groups_by_project_with_the_unfiled_last`) | today: port all 5 |
| `todo.sort.bucket` | Within a section: dated first, oldest first, in-progress before idle, priority, title | list.rs:156-170 | list.rs:496 | todo: `bucket_sort_order` |
| `todo.relevance` | "Relevant" filter: a to-do with gate contexts (`@morning` 5-10h, `@mealprep` 11-13 & 17-19, `@evening` 20-24, `@<location>`, `@<device>`) shows only when a gate holds; ungated always; hard `due` today/overdue trumps gates, `scheduled` does not; in progress trumps gates | F/task/task-proto/src/relevance.rs:24-190 (windows :64-71, `is_relevant` :116) | relevance.rs:238-400 (`ungated_tasks_are_always_relevant`, `routine_contexts_gate_by_time_window`, `mealprep_has_two_windows`, `location_and_device_gates_match_case_insensitively`, `work_in_hand_trumps_gates`, `deadline_trumps_gates`, `soft_scheduled_does_not_override_gates`, `pipeline_filters_done_and_ranks_active_project_first`) | todo: port those 8 (drop `a_maintenance_hour_opens_its_gates...` :278 with modes) |
| `process.context.device` | Client fills in its device (`phone`,`computer`) so `@phone` tasks are relevant on that device | due.rs:59-83 `RelevanceContext::now`; UI/task_board.rs:18 | relevance.rs:317 `the_device_the_client_fills_in_opens_its_gate`; integration process.rs:274 | todo: `device_opens_its_gate` |
| `todo.filing` | A to-do with no project/parent, no @context and no meaningful tag is unfiled: excluded from Relevant, listed in a triage strip with a per-row project picker | F/task/task-proto/src/filing.rs:85-165; relevance.rs:189-220 `partition_triage`; TU/triage.rs | filing.rs:178-276 (8 tests); relevance.rs:370 `unfiled_tasks_are_not_relevant_they_are_triage`; :384 `partition_triage_routes_rather_than_drops` | todo: port. Drop workstream/milestone anchors, keep project and parent |
| `todo.condense` | The Relevant view shows one next action per project (in progress beats sooner due; subtasks condense to their parent's next) | relevance.rs:420-495 | relevance.rs:513,528,540,564 | todo: port 4 |
| `todo.next-action` | Next action = has context, due, scheduled or already moving | action.rs:57 `is_next_action` | action.rs:97,109,149 | todo: `where_or_when_makes_a_next_action` |
| `todo.capture-parse` | Quick-add grammar: `#tag`, `@context`, `[[Project]]`, `!low/normal/high/critical`, `today`, `tomorrow`, `next monday`, weekday, `YYYY-MM-DD`; date-introducing words (`by`,`on`,`for`,`due`,`until`,`before`) leave with the date; literal `#task` auto-added; empty input gets a placeholder title | capture.rs:1-60, 43-300 | capture.rs:441,452,459,477,484,498 (`extracts_tags_contexts_projects`, `extracts_priority`, `extracts_today_tomorrow`, `extracts_next_weekday`, `the_word_that_introduced_a_date_leaves_with_it`, `empty_input_gets_placeholder_title`) | todo: port; `#task` marker is vault-only so drop it |
| `todo.capture-parse.recur` | Recurrence phrases (`daily`, `every week`, `every 2 weeks`, `every other monday`, `every weekday`) become an RRULE plus anchor (`scheduled` for named weekday, `completion` for bare interval); recurrence consumed BEFORE dates so `every monday` never becomes a one-off | capture.rs:312 `consume_recurrence_phrase` | capture.rs:504,517,528,539,548,558,568,576,584,593,600 (11 tests) | todo: port all 11 (the ordering is the bug-magnet) |
| `todo.project.infer` | A `[[Project]]` link resolves to a project id | capture.rs:614 `infer_project_id` | capture.rs:637 `wikilink_capture_resolves_to_project_id`; UI/task_board.rs:363 `a_wikilink_to_a_real_project_files_a_task` | todo: same name |
| `todo.recurrence.fields` | A to-do carries `recurrence` (RRULE, no prefix), `recurrence_anchor` (scheduled/completion), `complete_instances` (dates) and the detail view shows "N done, last X" | model.rs `recurrence*`; TU/time.rs:105-185 | none | todo: `recurring_todo_round_trips`. NOTE old code NEVER advances a recurring task (see Surprises); the new behaviour needs a decision, proposed: completing an occurrence appends to `complete_instances` and the next occurrence shows; check `recurring_todo_next_occurrence_after_complete` (new) |
| `todo.waiting.fields` | (new) waiting on = person (a Drive contact link or just a name) + date asked; chasing happens outside Task | none (old: text "Waiting on X." in details, UI/process.rs:979-990) | none | todo: `waiting_has_person_and_asked_date`; today shows "waiting N days" |
| `todo.placed-in-time` | (new) A to-do may be given a start time + length and shows in the calendar | none (old: `BlockAssignment.ref_id`, F/scheduling/scheduling-proto/src/day_plan.rs:19) | none | todo: `placed_todo_appears_in_calendar_range`; event/today: `planner_shows_placed_todo` |
| `todo.links` | (new) A to-do links, never holds, a Drive file/chart (`drive:links`) | none | none | todo: `link_round_trips` |
| `todo.suggested` | One suggestion for now, first that applies: planned task, mode, work in progress, oldest overdue, captures to process, due today; what is running is not suggested; "Not now" sets aside for the day | F/task/task-proto/src/suggest.rs:264-346 (`candidates`, `suggest`) | suggest.rs:373 `the_slot_walks_its_order_and_skips_what_was_set_aside`; :426 `what_is_already_running_is_not_suggested_again`; :487 `the_card_words_each_kind`; integration `watch_suggested_e2e.rs:83` | today: port without mode and planned-block steps (planned = placed to-do running now); 2 tests + `declined_keys_hide_for_the_day` |
| `todo.query` | Server filters: project, status (case-insens.), open_only, due_on_or_before (due or scheduled), relevance, due_now (due queue), limit/offset over path order | backend.rs:339-412; F/task/task-proto/src/service.rs:60-170 (`TaskListFilter`) | backend.rs:632 `query_open_only_and_due_filter`; :673 `query_filters_and_paginates_stably` | todo: `filter_by_project_status_open_due`; drop creator/assignee/workstream filters |
| `todo.title-required` | Create with empty title fails; ids and dates stamped on create; `date_created` write-once, `date_modified` on update | backend.rs:189-228 | backend.rs:482 `tasks_with_the_same_title_are_both_created` | todo: `empty_title_is_refused`; `same_title_makes_two_todos` |

### 1.3 Calendar: events, recurrence, exceptions, overrides, ranges, placement, outside identity

Old Task events have NO exceptions and NO overrides (view-calendar edits "the whole series",
`VC/recurrence.rs:15-19`). Those exist only in Drive's spine and are the spec for the new `event`.

| id | behaviour | old code | old tests | check in new code |
|---|---|---|---|---|
| `cal.fields` | Event fields per section 4.3 (old) and 4.5 (Drive spine) | F/scheduling/scheduling-proto/src/cal_event.rs:174-217; drive:crates/drive-spine/src/lib.rs:51-72 | cal_event.rs tests (below) | event: `new_event_covers_old_and_spine_fields` |
| `cal.time` | `start` inclusive, `end` exclusive, RFC 3339; `all_day` flag; one-off events show if they overlap the range | cal_event.rs:177-184; VC/recurrence.rs:30-60 | VC/recurrence.rs:89 `no_recurrence_returns_master_when_in_range` | event: `range_is_start_inclusive_end_exclusive` (new real instants and a time zone; spine's free-text `time` is NOT enough) |
| `cal.rrule.expand` | Full RFC 5545 RRULE (FREQ/INTERVAL/BYDAY lists/BYMONTHDAY/COUNT/UNTIL...) via the `rrule` crate, anchored at the event start in LOCAL time (so `BYDAY=SU` is the user's Sunday); max 1024 instances per expansion | F/scheduling/scheduling-proto/src/recurrence.rs:23-55 | recurrence.rs:84 `weekly_expands_on_bydays`; :96 `biweekly_skips_the_off_week`; :109 `monthly_repeats_on_the_anchor_day`; :119 `bad_rules_return_none`; VC/recurrence.rs:98,109 | event: port 4; plus `rule_in_event_timezone_across_dst` (new) |
| `cal.rrule.bad-rule` | A rule that fails to parse degrades to the single master occurrence (a typo never hides an event) | recurrence.rs:23-30; VC/recurrence.rs:60 | recurrence.rs:119; VC/recurrence.rs:119 `invalid_rrule_falls_back_to_master` | event: `bad_rule_shows_master`. WARNING: Drive's spine also falls back silently (drive:lib.rs:287-298), so an imported Google rule with BYSETPOS collapses to one date; the new code must KEEP the raw rule for CalDAV round trip |
| `cal.rrule.describe` | Label of a rule: weekly, biweekly, monthly, daily, yearly, `every N <unit>s`; None for sub-daily | recurrence.rs:62-95 | recurrence.rs:128 `describes_common_cadences` | event: same name (editor repeat presets) |
| `cal.exdate` | A date can be left out of a series without touching it; skip is merge-safe (a map of dates, not a replaced list); toggling on/off | drive:crates/drive-spine/src/lib.rs:194-196, 238-270 `skip_occurrence` | drive lib.rs:398 `a_recurring_event_shows_every_meeting_in_a_range` | event: `skip_on_two_devices_merges`; `skip_off_restores` |
| `cal.override` | One meeting of a series can be overridden (moved/edited): an event carrying `series` + `occurrence` replaces that occurrence; the override's id is `series@occurrence` when generated; matched by (series, occurrence) regardless of its own date | drive lib.rs:79-85, 279-283, 300 | drive lib.rs:398 (the 29th moved an hour; the 22nd moved to the 21st) | event: `override_replaces_occurrence`; add the untested case `override_outside_range_but_original_inside` (spine suppresses the occurrence and shows nothing) |
| `cal.series.remove` | Removing a series removes its overrides too; removing one event removes only it | drive lib.rs:318-332 | drive lib.rs:492 `removing_a_series_removes_every_meeting_and_keeps_the_rest` | event: same name |
| `cal.range` | `calendar(from, to)` returns one-offs in range, recurring expanded (occurrence ids `series@date`, repeat/except cleared), sorted by (date, time) | drive lib.rs:188-215, 277-316 | drive lib.rs:352 `tasks_and_events_round_trip`; :398 | event: `calendar_range_expands_and_sorts` (sort by instant, not string: spine sorts `10:30 AM` before `7:30 PM` and mis-sorts `12:00 PM`) |
| `cal.rrule.spine` | Spine's own grammar: FREQ D/W/M/Y, INTERVAL, BYDAY with ordinals (monthly only), BYMONTHDAY incl. -1, UNTIL date, COUNT counted from start even before the range, Feb 29 only in leap years, day a month lacks is skipped; unsupported keys are a hard parse error | drive:crates/drive-spine/src/recur.rs:56-306 | recur.rs: `calendar_arithmetic`, `every_sunday_and_every_other_tuesday`, `monthly_by_weekday_or_day`, `until_count_daily_and_yearly`, `rules_read_and_write` | event: pick ONE engine. Decision: old Task's `rrule`-crate path (full grammar, local tz) for the new `event` implementation, and port ALL FIVE spine tests as the conformance suite so spine behaviour (COUNT before range, leap years, skipped 31st) is preserved |
| `cal.events.crud` | list / upsert / delete events; every write streams the full post-write record (idempotent fold) | F/scheduling/scheduling-proto/src/service/calendar_events.rs; service/events.rs:1-83 | integration mcp_calendar_e2e.rs | event: fake + conformance suite for `Events` |
| `scheduling.event.links` | An event links to notes by relation (`for`, `venue`, ...), lowercase slug not in the reserved keys; targets normalise to wikilinks | cal_event.rs:35-143, 219-236; write/cal_event.rs:11 | cal_event.rs `link_targets_normalize_to_wikilinks`; parse/cal_event.rs:74 `wikilink_properties_are_links_and_other_properties_are_not`; mcp_calendar_e2e.rs:67 | event: replaced by `drive:links` entries; check `event_links_round_trip` (stack.md: an app's event links to the app's document) |
| `scheduling.event.external-ref` | An event carries `{system, id}` (`pco:plan_time:123`; system before first `:`); a lookup by it finds the event even when tombstoned | cal_event.rs:145-172 | cal_event.rs:`external_ref_round_trips_through_its_string`; mcp_calendar_e2e.rs:69 | event: evolves into CalDAV identity, see `cal.caldav.identity` |
| `scheduling.event.external-ref.idempotent` | Creating with an external ref already present writes nothing and returns the existing event (a re-sync never duplicates) | apps/server/src/mcp.rs:3509 | mcp_calendar_e2e.rs:70 | event: `second_sync_creates_no_duplicate` |
| `scheduling.event.update` | Update changes what, not when: title, description, location, links, tombstone only; `''` clears; nothing to change is an error | mcp.rs:3544; spec/scheduling.md:104-116 | mcp_calendar_e2e.rs:71 | event: `update_does_not_move` |
| `scheduling.event.tombstone` | Removed upstream = marked (RFC 3339 stamp), not deleted; lists, calendar, brief hide it; `include_tombstoned` and external-ref lookup still return it; `false` clears | mcp.rs:3545; spec/scheduling.md:132-146 | mcp_calendar_e2e.rs:72 | event: `tombstoned_hidden_unless_asked`; maps to CalDAV deletion |
| `scheduling.event.rewrite-keeps` | Rewriting an event keeps what is not the event's: body, existing `type`, unknown frontmatter, foreign props | write/cal_event.rs:65-91 | write/cal_event.rs:134 `a_rewrite_keeps_the_body_the_type_and_foreign_properties`; mcp_calendar_e2e.rs:73 | event: `unknown_ical_properties_survive_a_caldav_round_trip` (the new equivalent) |
| `cal.caldav.identity` | (new) Each synced event keeps its outside identity (account, href, etag, UID) beside its Task fields; an event and its overridden meetings map one-to-one to VEVENT + RECURRENCE-ID | none (old `external_ref` only) | none | event: `identity_round_trips`; `override_maps_to_recurrence_id`; `exdate_maps_to_except`. Spine gaps to close: no UID/DTSTAMP/SEQUENCE/STATUS/DESCRIPTION, `except` and `occurrence` are dates not date-times, two occurrences on one date are indistinguishable |
| `cal.caldav.conflict` | (new) Conflict resolves toward the newer edit and is recorded in the event's history | none | none | event: `stale_etag_takes_outside_change_and_records_it` |
| `cal.todo.visible` | (new) To-dos placed in time appear in the calendar range and in the Planner | planner.rs:119-261 handles tasks (planner.rs:549 test) but the page passes `tasks=&[]` (planner.rs:343) | planner.rs:549 `the_work_the_day_owes_and_whether_it_fits` | today: same test over `todo` |
| `cal.season` | (new) Season's scheduled meals show as read-only events; tapping deep-links to Season; Task never edits them | none | none | event/today: `season_items_are_read_only` |
| `cal.layout` | Overlapping events split into columns; back-to-back share one; multi-day spans in month view and wraps at week edge | VC/layout.rs | layout.rs:220,230,242,256 | event UI: port 4 |
| `cal.timegrid` | Block label compact; phone reads hours at fixed height, desk fits the day | VC/components/time_grid.rs | time_grid.rs:1079,1092 | UI: port 2 |
| `cal.weekstrip` | Title says the day the way people do | VC/components/week_strip.rs:99 | week_strip.rs:99 | UI: port |
| `cal.id-nonuuid` | Events whose id is not a UUID are DROPPED by the view (`from_proto` returns None) | UI/pages/schedule.rs:856-858 | none | event: `every_event_shows_whatever_its_id` (importer: keep old ids as strings; Spine ids are `studio:set:cya_...` and contain `:`/`@`) |

### 1.4 Time: timer, entries, reports

| id | behaviour | old code | old tests | check in new code |
|---|---|---|---|---|
| `time.one-running` | One running timer per person; a second start fails `AlreadyRunning`; enforced by a unique index on open sessions | F/timer/timer/src/store.rs:269-296; migrations.rs:354 (`ux_timer_work_sessions_user_active`); F/timer/timer-proto/src/service.rs:79 | timer/tests/start_stop_cascade.rs:64 `second_start_conflicts_with_already_running` | timer: `second_start_conflicts` AND (new) `two_devices_start_offline_converge_to_one` (a unique index cannot exist in a CRDT; decide: the later start closes the earlier at its start time) |
| `time.start-stop` | Start, stop (closes the open one; stop with none errors), switch (stop + start in one call; with nothing running just starts) | store.rs:376-420; service.rs:79-110 | start_stop_cascade.rs:48,74,82,98 (`start_then_stop_round_trip`, `stop_without_active_timer_errors`, `switch_closes_then_opens_in_one_call`, `switch_with_no_existing_session_just_opens`) | timer: port 4 |
| `time.sources` | Started from a to-do, an event or a project, or bare and filed later | `StartTimerRequest` (service.rs:237-247): project_id, project_path, task_note_path, description | none | timer: `start_from_todo_event_project_or_bare`; entry has `for: Todo\|Event\|Project\|None` |
| `time.log-past` | Log past time (start, end) skips the one-running rule | store.rs:427; service.rs:106 | start_stop_cascade.rs:199 `log_session_skips_active_invariant` | timer: `log_past_does_not_need_idle` |
| `time.edit-delete` | Edit an entry (description, project, task, start, end) and delete it | service.rs:132-136; `UpdateSessionRequest` | none | timer: `edit_and_delete_entry`; entries are separate records so two offline devices both survive (stack.md) |
| `time.list-filter` | List entries filtered by user, project, since/until, billable, open | session.rs:`WorkSessionFilter` | none | timer: `list_by_range_and_project` (billable dropped) |
| `time.running-derived` | "Is a timer running" = an entry with no end; the stream carries entries only | service.rs:50-70 | none | timer: `running_is_derived_from_open_entry` |
| `time.tracked-seconds` | Tracked time on a to-do = sum of entries, a running one counted to now, negative spans clamp to 0 | model.rs:397-425 | backend.rs:554 | timer: `tracked_seconds_clamps_negative_spans` |
| `time.paused` | Pause stores a resume hint (stops the session); the paused card offers Resume/Discard; top-bar shares the hint | UI/pages/timer.rs:186-207, 307-340; UI/chrome.rs:149-170 | none | UI/timer: `pause_then_resume_restarts_same_description` |
| `time.report.today` | Today total shown on the timer page and focus page; per-day strips of actual vs plan on the Planner | UI/pages/timer.rs:612-760; UI/pages/schedule.rs:197-205, 909-952 | UI/pages/schedule.rs:1052 `tracked_time_is_drawn_per_day_and_open_sessions_run_to_now` | timer: `total_by_day_clips_across_midnight` |
| `time.report.where` | (new) Where the time went: by day, by project, by person/client; computed on the device, never stored | none (old only has CLI list and finance reports) | none | timer: `totals_by_day_project_person_are_projections` |

### 1.5 Projects (as work)

Old `ProjectInfo` is a vault-file concept with files, billing, agents and capabilities. Only the work
side is kept, and it moves into the shared `project` contract's `work` section (stack.md "Projects").

| id | behaviour | old code | old tests | check in new code |
|---|---|---|---|---|
| `proj.work.fields` | Work fields: `status`, `priority`, `lead` (drop), `tags`, `parent_id`, `target_date`, `progress_percent`, `details`, `archived`, `date_created/modified`, `states` | F/project/project-proto/src/model.rs:100-380 | model.rs:476,484,490,498 | project: `work_section_holds_state_and_dates_only` (stack.md: nothing else) |
| `proj.status` | `active` (default), `on_hold`, `done`, `cancelled`, `stale`; aliases (`open`,`in_progress`,`paused`,`waiting`, ...); stale and on_hold are not closed; outcomes are closed and not current; on_hold is current | model.rs:399-470 | model.rs:476 `stale_is_neither_closed_nor_current`; :484 `on_hold_is_current_because_pausing_was_a_decision`; :490 `outcomes_are_closed_and_not_current`; :498 `stale_round_trips_and_accepts_the_words_people_actually_write` | project: port 4 |
| `proj.states` | Per-project state registry; every status resolves to a group (backlog/unstarted/started/completed/cancelled); unknown names fall to unstarted; `waiting` is started | F/project/project-proto/src/states.rs | states.rs:250,263,286,308,321,347 | project: port 6 (progress percentages depend on it) |
| `proj.nesting` | One project entity nests without limit; a subproject differs only in having a parent; parentage is declared, not filesystem | spec/project.md:38-46, 82-92 (`project.nesting.uniform`, `project.nesting.explicit`); model.rs `parent_id` | none | project: `nesting_is_declared_parent_id` |
| `proj.identity` | Identity (id) survives rename, move, merge (`sameAs`); links, to-dos and time keep pointing at the id | spec/project.md:60-70, 271-295 | `project/src/write.rs:156..` (round trips) | project: `rename_keeps_id`; the document id is the identity |
| `proj.todos` | To-dos belong to a project by id (and `[[Title]]` link on import); `task_sort::belongs` accepts either | UI/task_sort.rs:60-67; model.rs `project_id`, `projects` | none | todo: `belongs_to_project_by_id` |
| `proj.pick` | Project picker in the composer, triage and task properties | TU/picker.rs; TU/triage.rs | none | UI: picker lists open projects |
| `proj.today-cards` | Home "Active work" cards (done/total bar, first next action) | UI/pages/home.rs:371-565 | none | Decision: LEFT behind (no projects page is kept); the project's to-dos list is a filter on the Tasks page |
| `proj.drive-split` | Drive keeps parts, availability, lending, shares; Task keeps work; each app writes only its section | drive:crates/drive-files/src/projects.rs:34-63; docs/stack.md:139-176 | drive projects.rs:637 `a_project_whose_parts_are_on_different_computers` (not read) | project: `each_app_writes_only_its_section`; `drive_works_without_task` |

### 1.6 Capture and today surfaces (cross-cutting)

| id | behaviour | old code | old tests | check in new code |
|---|---|---|---|---|
| `today.screen` | Today is the first screen: due queue (cap 8 on Home), overdue loudest, "N captures to process" link, running timer | UI/pages/home.rs:85-95, 197, 312-344 | none (due order covered by list.rs tests) | today: `today_projection` (capture count + overdue + due + running timer + events today) |
| `today.badge` | Tab badge, Today count and deck length are one number | UI/process.rs:138-144 `use_to_process_count` | integration process.rs:274 `every_surface_gives_one_due_answer...` | today: `count_equals_queue_length` |
| `today.suggested.card` | One card: eyebrow, title, one pill action (Start/Process/Done); "Not now" hides it for the day on this device | UI/suggested.rs:25-196 | suggest.rs tests | UI check |

### 1.7 UI screens (per page, each row = one gesture or state)

Ids come from the UI study. `K` kept, `K*` kept but mechanism changes. Tests listed per row are the old
ones; where none exist, the check is a new UI test (Dioxus VirtualDom render + event, or playwright).

**Inbox** (`UI/pages/inbox.rs`, route `/inbox`)

| id | behaviour | old code | old tests | check in new code |
|---|---|---|---|---|
| ui.inbox.1 | Due captures oldest first; row = kind tile, title, first body line with marks, age, "from ..." | inbox.rs:162-300 | inbox.rs:578 `ages_read_like_a_list`; :560 `a_capture_shows_where_it_came_from` | port both tests |
| ui.inbox.2 | Due rule | inbox.rs:33-35 | inbox.rs:596 | port |
| ui.inbox.3 | Queue frozen when the list first loads; later captures append, order never moves | inbox.rs:59-95 | none | UI: `deck_order_does_not_shift_under_a_live_change` (matters more now: changes arrive live over CRDT) |
| ui.inbox.4 | Header "Inbox"; primary action "Process N" (play) or "Capture" when empty; overflow "Capture" | inbox.rs:189-212 | none | UI check |
| ui.inbox.5 | Tap a row opens the deck at that row | inbox.rs:253 | none | UI check |
| ui.inbox.6 | Empty "Inbox clear" with Capture and Go to tasks; inside list "Inbox zero. Everything you captured has a place." | inbox.rs:114-141, 213-217 | none | UI check |
| ui.inbox.7 | Loading; error "Couldn't reach the inbox" with Retry; offline keeps the persisted list | inbox.rs:97-108; UI/stores.rs:194 | none | UI: offline render shows last list (now always local-first: the "error" state becomes "syncing", decision) |
| ui.inbox.8 | Deck is full screen "Process", Esc leaves, progress bar and "i of N" | inbox.rs:144-157, 394-427 (widget `crates/widgets/src/fullscreen.rs:22`) | none | UI check |
| ui.inbox.9 | Every outcome advances; after the last "Inbox processed" + Done | inbox.rs:325-342, 390 | none | UI check |
| ui.inbox.10 | Toasts Filed, Noted, Later, Done, Deleted; Later/Done/Deleted carry Undo that steps the deck back | inbox.rs:348-392 | integration process.rs:725,765 | UI: undo steps back |
| ui.inbox.11 | Kind tile icons: Suggested, Agent, Thought kept; Email, Watch, Literature, Lecture left (no mail/SMS in Task) | inbox.rs:434-515 | inbox.rs:560 | port, trimmed |
| ui.inbox.12 | `#tag` tint hash; relative `ago()` | inbox.rs:518-553 | inbox.rs:578 | port |
| ui.process.1-4,10-13 | Card content, 4 big choices, keys, snooze step with intervals, project outcome, done/delete, process-now overlay (full screen on phone, centred card on desk), badge count | UI/process.rs:154-271, 299-345, 438-573, 619-636 | playwright :39,:82 | see 1.1 |
| ui.process.5 | Do it now card: pulsing "Doing: title" with ElapsedClock, Done / Pause | process.rs:575-608, 673-690 | integration process.rs:558 | process + timer |
| ui.process.6 | Make-a-task form: editable title, project select, context chips, due chips (Today, Tomorrow, Weekend, Next week, date), estimate chips (5m to 2h), notes | process.rs:894-1143 | process.rs:1181,1197,1204 | port 3 UI tests |
| ui.process.7 | Waiting form "Who or what are you waiting on?" (old: reachable only from the dead Clarify layout) | process.rs:979-990 | integration process.rs:519 | Decision: reachable from the card as a 5th quiet option |

**Schedule / Planner** (`UI/pages/schedule.rs`, `/schedule`; the Planner is its default view, not its own page: schedule.rs:119, 587)

| id | behaviour | old code | old tests | check in new code |
|---|---|---|---|---|
| ui.schedule.1 | Default view Planner; device-remembered view (`task.schedule.view` planner/day/week/month/blocks); phone defaults to Day | schedule.rs:112-120, 954-980 | none | UI: remembered view; drop `blocks` |
| ui.schedule.2 | Phone header: title = day or month; week strip (tap a day, swipe next week, busy dots); New event; overflow Go to today, Planner, Day, Week, Month, New event | schedule.rs:369-418, 465-540 | week_strip.rs:99 | UI port; Bookings and Reset day left |
| ui.schedule.3 | Desk toolbar: prev, Today, next, day title, Planner/Day/Week/Month switch | schedule.rs:545-585 | none | UI check |
| ui.schedule.4 | Calendar views (month/week/day) with sweep-to-create, drag-move, resize, all-day strip, now line, event editor (title, all-day, start/end, repeat with 6 presets, colour, notes, Delete event) | `view_calendar::Calendar` VC/components/*.rs (4,866 lines) | layout.rs, time_grid.rs, recurrence.rs tests | port the crate; add "this one / all" choice for repeat edits (new, exceptions/overrides) |
| ui.schedule.5 | Events load; a mutation applies locally then upserts or deletes one event; fields the view does not model (location, links, ref, tombstone) ride along | schedule.rs:144-193, 839-871 | none | UI: `edit_keeps_unmodelled_fields` |
| ui.schedule.8 | Actual-vs-plan strips from timer entries, an open one runs to now | schedule.rs:197-205, 909-952 | schedule.rs:1052 | port |
| ui.schedule.12 | States: inline errors; plan error; no templates hint | schedule.rs:438-464 | none | UI check |
| ui.schedule.6,7,9,10 | Day-plan blocks: templates, saved plans, block sheet (name, times, category, assign, delete, Start/End mode), drag/resize blocks, allocatable hours, mode start/stop from a running block | schedule.rs:50-103, 252-367, 640-665, 768-822; pages/block_sheet.rs | schedule.rs:1008 `a_block_over_midnight_ends_this_day_and_starts_the_next`; block_sheet.rs:254 | LEFT behind (decision above); the midnight-split test is still worth keeping for events that span midnight |
| ui.schedule.11 | Meal overlay, meal sheet, tap routes to a plugin app | schedule.rs:134-141, 206-232, 689-766; pages/meal_sheet.rs | none | LEFT; replaced by Season read-only items (`cal.season`) |
| ui.planner.1 | `plan_day` pure: merges blocks, events, free gaps >= 15 min (`MIN_FREE`), now into one timeline; all-day chips; planned/tracked/free/estimate minutes; overdue/due/doing/done to-dos; now line | planner.rs:23, 119-261 | planner.rs:506 `the_day_reads_in_time_order_with_free_time_and_now`; :527 `another_day_has_no_now_line...`; :549 `the_work_the_day_owes_and_whether_it_fits`; :602 `now_inside_a_block_is_drawn_through_it...` | today: port as `plan_day` over events + placed to-dos (blocks removed); 4 tests adapted |
| ui.planner.2 | Renderer: all-day chips, free rows ("1h free", dim when past), event rows (not tappable), block rows (tappable), now line (re-ticks each second); empty "Nothing planned. Tap + to add a block." | planner.rs:326-450 | none | UI: placed to-do rows tappable; empty text says "event" |
| ui.planner.4 | 12-hour `clock`; short `dur` | planner.rs:265-288 | planner.rs:618 `the_clock_reads_twelve_hour`; :627 `durations_read_short` | port |

**Tasks** (`UI/pages/tasks.rs`, `/tasks`)

| id | behaviour | old code | old tests | check in new code |
|---|---|---|---|---|
| ui.tasks.1 | Board assembled in one memo: scope, filter, Active, Relevant, triage, anchors, today order, running session | tasks.rs:351-570 | task_board.rs:286,302,324,345,363 | port tests; drop mode one (:345) |
| ui.tasks.2 | Header chips Active, Relevant, "I'm at" (home/studio/out) persisted per device (`tasks_active`, `tasks_relevant`, `location`) | tasks.rs:42, 608-650; UI/prefs.rs:23-54 | none | UI + local store |
| ui.tasks.3 | Phone header: title, New task, overflow Filter (badge), Display options | tasks.rs:655-700 | none | Project work switch LEFT |
| ui.tasks.4 | Filter sheet: facets Context, Project, Priority (OR within, AND across), Clear filters | tasks.rs:91-250, 781-847 | tasks.rs:1106 (assignee/creator/on-behalf: LEFT) | UI: facets 3 of 6 |
| ui.tasks.5 | Display options: List/Board, Show completed, Only what's relevant now, I'm at; "N tasks hidden" note | tasks.rs:848-897 | task_board.rs:286 | UI check |
| ui.tasks.6 | Now bar: pulsing strip with running title, clock, Pause (resume hint), Stop, Complete (when linked to a to-do) | tasks.rs:698-709, 945-1030 | none | UI check |
| ui.tasks.7 | Suggested slot above the list | tasks.rs:711-731 | suggest.rs tests | ModeBand LEFT |
| ui.tasks.8,9 | Quick-add line leads to the capture composer (one path); add-task bottom sheet on phone; detail sheet; "open full view" navigates | tasks.rs:733-777, 900-922 | quick_add.rs:187,202 | UI check |
| ui.tasks.10 | Every mutation through `apply_with_undo`: complete / won't-do / delete raise Undo toast restoring the whole row | tasks.rs:593; UI/task_board.rs:215-266 | none | UI: `undo_restores_row` |
| ui.tasks.11 | List/Kanban choice persisted (`task.tasks.view`) | tasks.rs:1080-1098 | none | UI check |
| ui.tasks.12 | Loading; error "Couldn't reach the task service" + Retry | tasks.rs:924-933 | playwright smoke.spec.js:66 | adapt |
| ui.tasks.13 | Keyboard board: j/k or arrows, x complete/reopen, s start/stop clock, e open sheet, t due today, Shift+T tomorrow, 1-4 priority, Shift+arrows move kanban card, n focus quick-add, ? help; stands down in dialogs | TU/tasks_app.rs:523-593, 140-203 | none | UI: key map test |
| ui.list.1, ui.row.1 | Grouped list; row: 3-state checkbox click cycle (now complete/reopen), title, how-late chip, anchor chip, due, start/stop, menu (Start/Stop, Complete/Reopen, Won't do, Delete with confirm) | TU/list.rs:68-325; TU/row.rs:111-420 | list.rs tests; row.rs:525,533,540 | port |
| ui.kanban.1 | Board with one column per status; pointer-event drag (arm, lift past a few px, drop on a column); Shift+arrows move | TU/kanban.rs:1-20, 105-262 | none | UI check |
| ui.quickadd.1 | Live preview of what capture found (date, tags, contexts, project, priority) | TU/quick_add.rs | quick_add.rs:187,202 | port 2 |
| ui.composer.1 | Composer: `@`/`#` triggers, `[[Project]]`, `!high`, Process now, Start timer, Create more, Cmd+Enter | TU/composer.rs:1-45 (1,309 lines) | composer.rs:1168,1207,1215,1225,1284; playwright :82 | port 5 |
| ui.triage.1 | Collapsed strip of unfiled to-dos with per-row project picker | TU/triage.rs | none | UI check |

**Task detail** (`UI/pages/task_detail.rs`, `/tasks/:id`)

| id | behaviour | old code | old tests | check in new code |
|---|---|---|---|---|
| ui.detail.1 | Top bar "Tasks > id", n / total, up/down (k/j) stepping open to-dos | task_detail.rs:128-139, 195-237 | none | star button LEFT |
| ui.detail.2 | Editable title, description, sub-issues with progress and inline add, properties column (Status, Priority, Due, Labels, Project); hotkeys S/P/R/L open pickers (assignee A left) | TU/issue_view.rs:1-20, 283-295 | issue_view.rs:481 `labels_hide_the_kind_markers...`; picker/properties tests | port |
| ui.detail.3 | Description edits commit 1.5 s after typing stops, on blur and on leave, against the current row | task_detail.rs:24, 44-55, 165-181 | none | UI: `description_commits_on_blur_and_leave` (CRDT text merge decision: a Loro text field, not a replaced string) |
| ui.detail.4 | Subtasks have a parent; "Add sub-issue" creates one under the same project | task_detail.rs:121-127, 144-160 | subtasks.rs:105,111 | port |
| ui.detail.7 | Phone swipe left opens properties drawer | task_detail.rs:255-262 | none | UI or plain sheet |
| ui.detail.8 | Not-found text; loading; complete/delete raise Undo | task_detail.rs:62-71, 141-143 | none | UI check |
| ui.detailsheet.1 | Quick-edit sheet and Time section (`time.rs`: estimate, recurrence, instances) | TU/detail.rs, time.rs | detail.rs:470; time.rs:208-250 | port detail and time; workflow.rs, session_history, detail_full LEFT |

**Timer** (`UI/pages/timer.rs` `/timer`; `timer_focus.rs` `/timer/now`) and top bar

| id | behaviour | old code | old tests | check in new code |
|---|---|---|---|---|
| ui.timer.1 | Running card: H:MM:SS, description, Pause, Stop | timer.rs:267-305 | none | UI check |
| ui.timer.2 | Pause stores resume hint; Paused card has Resume, Discard | timer.rs:186-207, 307-340 | none | UI |
| ui.timer.3 | Start form; description is a fuzzy to-do picker (top 8 open, `#project` chip); pick links the to-do, plain text starts unlinked | timer.rs:88-130, 517-610; UI/fuzzy.rs | fuzzy.rs 5 tests | port fuzzy tests |
| ui.timer.4 | Log past time: description, date, hours, project (billable LEFT); synthesised 09:00 start | timer.rs:343-505 | none | UI |
| ui.timer.5 | Recent 50 entries with today total, inline Edit, Delete; optimistic rows dimmed | timer.rs:612-760 | none | UI |
| ui.timer.6 | States: loading, error, empty "No sessions yet" (org select text LEFT) | timer.rs:207-245 | none | UI |
| ui.timer.7,8 | Focus page: "Running since HH:MM", "What are you working on?" saved on blur/Enter, 72px clock, "N today", Pause/Done; idle: big Play, "All time entries" | timer_focus.rs:111-216 | none (testids `timer-focus*`) | UI |
| ui.timer.9 | `use_start_timer_now`: starts bare or switches if named, opens focus page; called by capture button swipe-up, composer "Start timer", deep link | timer_focus.rs:34-52; UI/deep_link.rs:72 | deep_link.rs `links_name_their_place` | port |
| ui.timer.10 | Top-bar TimerWidget: running pill (Switch picker, Pause, Stop), paused pill (Resume), idle input + Start | UI/chrome.rs:668-1060 | none | UI |
| ui.timer.11 | Lock-screen / Live Activity feed | UI/live.rs:17-61 | live.rs `the_block_now_and_the_next` | LEFT for the first TestFlight (needs the Swift widget target) |

**Home / Today** (`UI/pages/home.rs`): a dashboard (search field, New note, ModeBand, Today rail, Active work cards), not a pure Today screen.
Keep: Today rail (`due_queue`, `TodayRow`, `parse_due`, home.rs:85-95, 312-344), the captures-to-process link
(:197), loading/error (:291, :346). Leave: project cards, notes search, New note, ModeBand.

Other tests worth carrying: `UI/stores.rs` `a_created_task_keeps_what_it_was_given...`, `UI/toasts.rs`
`toast_with_action_snapshot` (snapshot `UI/snapshots/toast_with_action.html`), `UI/deep_link.rs`, `UI/people.rs` (4).

---

## 2. Left behind on purpose

Each line says what old Task does and why it is not in the new Task. Nobody re-adds these.

| Area | What old code does | Where | Why not |
|---|---|---|---|
| Agent issue workflow | Issue-tracker model on a task: cycle, workstream, estimate (T-shirt/points), blockers, relations (`blocks`, `relates`), session, `verifyCommand`, capabilities, model; `workflow:` frontmatter block | F/task/task-proto/src/model.rs:770-890, relations.rs:1-140, agent_lane.rs, wayfinder.rs; TU/workflow.rs, session_history.rs, issue_view hotkey A | Agents use GitHub issues (BRIEF). Keep ONLY `workflow.parent` as the subtask link and `workflow.assignees` is dropped |
| Claims | `try_claim(id, agent, force)`, atomic claim, `claim_task` MCP tool, `dispatchedAgentTasks`, `agentProfile` | task-proto service.rs:192; backend.rs:263; model.rs `agent_profile` | agent dispatch |
| Numbering | Issue numbers / short ids ("Tasks > short id") | task_detail.rs:128 | no tracker; the id is a CRDT id |
| Forge sync | GitHub/forge issue mirroring, forge views | UI/forge_views.rs, F/git, F/workflows | agents use GitHub directly |
| Wiki | Wiki pages, wikis, word study, scripture, `write_note`, Process "Write a note" and "Keep as reference" (`Wiki/Atomic/...`), note-parent picker | UI/pages/wiki*.rs, process.rs:697-820, decision.rs:132-245 | notes/references are a Drive page or a `drive:links` entry |
| Files | File roots, WebDAV, file browser, deliverable posters | UI/pages/files.rs, F/files | Drive's |
| Email | Mail ingestion, `draft_email`, "email" capture kind, email-to-task | F/email, inbox.rs kind Email | no mail/SMS in Task (BRIEF) |
| Meals | Meal plans, meal sheet, schedule meal overlay, `mealplan`, cookbook, fitness | UI/pages/meal_sheet.rs, schedule.rs:134-232, F/mealplan | Season's; Task shows a Season-provided list and deep-links |
| Day-plan blocks and modes | Day templates, per-date plans, block categories, steering block, "It's your maintenance hour", ModeBand, mode sessions named for a kind, `process.focus.*` (steering, surfaces, mode, ranks; `opens` partly) | F/scheduling/scheduling-proto/src/{time_block,day_plan,focus,resolve}.rs; UI/now_block.rs; spec capture-and-process.md "Time-block focus" | decision above. Kept as to-do data: `process.context.device` and location gates |
| Bookings | cal.com-style event types, availability schedules, bookings, slots | F/scheduling/scheduling-proto/src/{booking,event_type,schedule}.rs; F/scheduling/bookings-ui | not in the three jobs |
| Orgs, members, sharing | Org switcher, members, invites, guest share, roles, permissions | UI/orgs.rs, sharing, `members.rs` | one person; Drive owns sharing |
| Auth, devices | Central login, device pairing | UI/auth.rs (2,774 lines), central_login.rs, device_pairing.rs | the Auth issuer + Drive peer |
| Creator filters, on-behalf-of | `created_by`/`on_behalf_of`/assignee filters, bots, personal bots, assignee membership | spec `attribution.on-behalf-of*`, `attribution.assignee.*`, `attribution.bot-kind`, `attribution.seed`; UI tasks.rs:91-250 | single person; keep only write-once creator |
| Billing | Rates, rate cascade, billable flag, invoices, clients, currency, finance reports, `billed_cents` | F/timer/timer/src/rate_cascade.rs; F/timer/timer-proto/src/{rate,client,tag}.rs; F/finance | not tracked in Task (rate cascade tests at rate_cascade.rs:102-130 and start_stop_cascade.rs:108-227 are not ported) |
| Project work board | "Project work" scope, `ProjectWorkView`, project pages, gantt, milestones, project sidebar, capabilities/forms/parts/deliverables/setlists/locations | UI/pages/{projects,project_detail,gantt,milestones,setlists}.rs; F/project/project-proto/src/parts.rs; spec/project.md:94-420 | files side is Drive's; work side is state and dates only |
| Goals, cycles, fitness, finance, inventory, locations, recall, spaced-repetition (as a deck), study | Other feature crates | F/{goal,cycle,fitness,finance,inventory,locations,recall,spaced-repetition,scripture} | not in scope |
| Shell extras | Command palette, omni-search, tabs, sidebars, explorer, right/agent panels, presence, collab, favorites (star), activity feed and comment thread, notes search, source dock, recent projects, reading mode (Literata fonts), bots UI, media session, watch bridge, app docs, plugin gate, notification bell | UI/{palette,search,tabs,presence,collab,favorites,activity,notes_search,source_dock,reading,bots,media_session,watch_sync,app_docs,plugin_gate}.rs | none is a kept page |
| Clarify mode | Dead code: `Mode::{Fast,Clarify}` stored per device but `ProcessCard` ignores it | UI/process.rs:47-67, 325 | never worked; do not port the mode switch |
| Editor | `doc_editor.rs` (1,164 lines) rich editor behind task description | UI/doc_editor.rs | port a plain markdown textarea |
| Inline timeEntries on a task | `timeEntries` list in the task file | model.rs:191-199 | one time system: `timer` entries |
| Multi-vault, markdown-on-disk | Vault files, wikilinks as the project link, `type: task` discriminators, path-based ids | F/vault/*, F/task/task/src/parse.rs | Loro documents; importer reads these once |
| Widgets, watch, Live Activity | WidgetKit, watchOS companion, App Intents | apps/ios-widgets, apps/watchos, apps/mobile/ios/TaskLive | not for the first iPhone build (section 6) |

---

## 3. The UI port map

Old data layer: one optimistic `architect::Store` per entity (`UI/stores.rs:48-163`), lists via `feeds`
(`UI/feeds.rs`), live fold of `*StreamClient` events, connections via `task_ui_core::vox_clients::establish_for::<Client>(slug)` per org.
New: no org, no vox RPC, no stream; every call is a Loro document read/write through drive-client. Keep the hook names
(`use_*_list`, `use_*_mutations`) and the `AtomResult` shape, implement them over the new contracts.

| Page | Old call (file:line) | New contract |
|---|---|---|
| Inbox | `stores::use_inbox_list` -> `feeds::fetch_inbox` -> `InboxClient::list_inbox` (stores.rs:194; feeds.rs:120-134); live `InboxStreamClient` -> `fold_inbox_event` (stores.rs:105, 262) | **capture** (list, change feed) |
| Inbox / card | `use_inbox_mutations().capture/save/carry/delete` -> `upsert_inbox_item`, `delete_inbox_item` (stores.rs:765-815) | **capture** + **process** (`Decision::{Into,Done,Later,Keep,Delete}.apply` -> `Write::{Save,Remove}`, `undo`, `review`, `due_queue`, `is_due`) |
| Card, task shape | `use_inbox_mutations().process_into_task` -> `feeds::create_task_info` -> `TaskServiceClient::create` (stores.rs:849-870; feeds.rs:373-380); `stores::use_task_store`, `use_project_store` (process.rs:910-911); `task_proto::capture`, `infer_project_id`; `task_ui::with_assignee`; `AuthCtx.active` | **process** -> **todo** (parser); **project** list. Drop assignee, attribution beyond creator |
| Card, do it now | `task_muts.apply(TaskMutation::Update)` (process.rs:341) + `process_into_task` with an open `TimeEntry` | **todo** + **timer** (start entry) |
| Card, project | `process_into_project` -> `feeds::create_project` (stores.rs:874-897), `stores::draft_project` | **process** -> **project** |
| Card, note/reference | `promote_to_note` -> `feeds::create_wiki_note`; `pages::vault::rpc::fetch_folder_index` (process.rs:709) | LEFT. Replace by a `drive:links` entry |
| Process-now | `ProcessNow` context, `ProcessNowOverlay` (process.rs:154-271), toast | **capture** + **process** (local state until first decision) |
| Schedule | `feeds::list_events`, `upsert_event`, `delete_event` (`CalendarEventsClient`, feeds.rs:99-115; schedule.rs:151,178,187); `to_proto`/`from_proto` (schedule.rs:839-871) | **event** (RRULE, except, override, CalDAV identity) |
| Schedule | `feeds::fetch_day_templates` (schedule.rs:50), `use_dayplan_list/store/mutations` (stores.rs:1030-1250: save/add/remove/assign/move block, reset_day), `DayPlansClient` | LEFT (blocks). Decision above |
| Schedule | `use_session_list/store` for actual strips (schedule.rs:105-106, 197-205) | **timer** (read entries) |
| Schedule | `feeds::fetch_tasks_tagged`, `fetch_projects` for block pickers (schedule.rs:58-76) | LEFT with blocks; the event editor can link a to-do |
| Schedule | `feeds::fetch_meal_plans` (`MealplanServiceClient`) (schedule.rs:136-141); `MealSheet` | Season API crate: read-only list + deep link |
| Schedule | `nav::use_active_plugins`, `task_plugin_ui::claim_file`, `href("bookings")` (schedule.rs:226-227, 532-540, 613-619) | LEFT |
| Schedule | `use_focus_mode`, `use_timer_mutations`, `chrome::use_active_timer`, `resolve_org`, `owner_id`, `StartTimerRequest` (schedule.rs:254-304) | **timer** for start/stop; mode part LEFT |
| Planner | `plan_day` over `TemplateBlock`, `CalendarEvent`, `ActualSpan`, `OrgTask`; `chrome::use_second_tick` | **today** (pure; re-type over `event`, placed `todo`, `timer`) |
| Tasks | `stores::use_task_list` -> `feeds::fetch_tasks_tagged` -> `TaskServiceClient::list` (stores.rs:341; feeds.rs:53-60); stream `TaskServiceStreamClient` -> `fold_task_event` | **todo** |
| Tasks | `use_task_mutations().apply(TaskMutation::{Create,Update,SetStatus,SetPriority,Delete})`, `row`, `restore` (stores.rs:406-585) | **todo** |
| Tasks | `use_project_list/store` -> `ProjectServiceClient::list` + stream (stores.rs:601) | **project** |
| Tasks | `use_session_list/store`; `use_timer_mutations().stop` in NowBar (tasks.rs:952); `chrome::{PausedTimer, use_resume_hint, req_from_session, fmt_hms, use_second_tick}` | **timer** |
| Tasks | `now_block::{use_now_hint, use_focus_mode, use_now_ctx}`; `task_board::*`; `task_proto::{relevance, due_queue, is_mine, anchor, click_transition, track_transition, status_is_open, status_is_terminal}` | **today** / **todo** (pure); `use_now_hint` and `use_focus_mode` LEFT; `use_now_ctx` reduced to device + location |
| Tasks | `PrefsCtx` (`tasks_active`, `tasks_relevant`, `location`; prefs.rs:23-54, `prefs_proto`) | per-device local store (`local_store.rs`), no document. Keep the 3 fields |
| Tasks | `wiki_access::use_member_names`, `orgs::create_target`, `new_issue.open`, `workflows_proto::AgentRef`, `creator` | LEFT; composer stays |
| Task detail | `use_task_list`, `use_task_store`, `unique_tasks`, `use_task_mutations().row/apply`, `use_project_store` (task_detail.rs:34-61) | **todo**, **project** |
| Task detail | `doc_editor::use_debounced_commit` + `DocBody` (task_detail.rs:45, 171) | UI-only: minimal debounce + textarea |
| Task detail | `activity::EntityActivity`, `favorites::StarButton`, `inbox_proto::creator::attribution_label`, `PhoneDrawer` | LEFT (`PhoneDrawer` is shell: replace with a sheet or port) |
| Timer | `use_session_list` -> `feeds::fetch_org_sessions` -> `TimerServiceClient::list_sessions` (stores.rs:1267; feeds.rs:456); stream `TimerServiceStreamClient` -> `fold_timer_event` | **timer** |
| Timer | `use_timer_mutations().start/stop/switch/log/update/delete` -> `start_timer`, `stop_timer`, `switch_timer`, `log_session`, `update_session`, `delete_session` (stores.rs:1300-1485; feeds.rs:490-540); `fetch_active_timer` (derived from the open row) | **timer** |
| Timer | `use_task_list`, `use_project_list`, `fuzzy::fuzzy_match` | **todo**, **project** |
| Timer | `set_org_member_rate`, `resolve_rate`, `billable`, `invoice_id`, `finance_proto` | LEFT |
| Timer focus | `use_timer_mutations().update(UpdateSessionRequest{description..})`, `use_active_timer`, `use_session_list`, `bare_start`, `use_start_timer_now` | **timer** |
| Today (home) | `use_task_list`, `use_project_list`, `use_task_mutations`, `use_project_mutations().create`, `task_board::due_queue`, `process::use_to_process_count`, `now_block::*`, `files_ui::review::deliverable_poster`, `shortcuts::spawn_new_note`, `SearchOpen` | **today** (due queue), **capture** (count), **todo**; poster, notes, search LEFT |
| All pages | `OrgSelection`/`OrgMeta` (`orgs::{selected_slugs, create_target, active_slug}`), `AuthCtx.active`, `server_registry`, `offline::provide_offline`, `use_persisted_first_org_list` / `use_persisted_multi_org_list` (`crates/stores/src/lib.rs:365,400`) | single-person context + a Drive/Loro document handle; local per-device store |

**Dioxus.** Old Task: not 0.7. It is the git "0.8 line", rev `430cfb563f1b70602ef387f0c80f171d84527b41`, all
`dioxus*` entries in lockstep (`Cargo.toml:550-554`), with `[patch]` to FTS `vendor` tag `v0.7.1` for
`dioxus-native`, `dioxus-native-dom`, `dioxus-vdom` (`Cargo.toml:800-803`). `dioxus-primitives` is git
`FastTrackStudios/dioxus-components` tag `fts-upstream-2026-11` (`Cargo.toml:498`); icons `dioxus-icons` tag
`v0.1.0` (`:569`); calendar needs `dioxus-sdk-time` (git `FastTrackStudios/sdk`, same tag). **Studio's rewrite pins the
same Dioxus rev** (`studio:Cargo.toml:570`). **architect pin differs**: old Task builds at `5e43e353...`
(`Cargo.toml:486-510`), the brief pins `8067eba4...`; `architect-ui` supplies `THEME_CSS`, `UTILITIES_CSS`, lucide icons,
`Button`, `Heading`, `Text`, `Select`, so check the UI API at the new pin before copying.

**CSS and theme files the pages need**

| Path | What | Needed |
|---|---|---|
| `apps/tailwind.css` (132 lines) | The one Tailwind v4 input: `@import "tailwindcss" source(none)`, `@import "./fts-theme.css"`, `@source` lines (`./*/src/**`, `../crates/*/src/**`, `../features/*/*-ui/src/**`, `../features/view/view-*/src/**`, `./.architect-ui/src/**`), `@theme { --font-sans: Inter... }`, toast-region placement rule, thin scrollbars, `html{color-scheme:dark}` | yes; rewrite the `@source` list to the new layout |
| `apps/fts-theme.css` (43 lines) | Imports `./.architect-ui/assets/fts-theme.css` then 9 dark tokens (`--background:#1e1e1e`, `--foreground:#dadada`, `--card:#161616`, `--popover:#1e1e1e`, `--primary:#7f6df2`, `--sidebar:#161616`, ...) in `prefers-color-scheme: dark` | yes (look must stay) |
| `apps/.architect-ui` | gitignored symlink made by `scripts/architect-ui-link.sh` to the architect-ui checkout at the `Cargo.lock` pin; holds canonical tokens and the scanned class source | yes: copy the script and Justfile rule (`Justfile:95-99`, `:417 ci-architect-css`) |
| `apps/{web,desktop,mobile}/tailwind.css` | one-line shim `@import "../tailwind.css";` so `dx` finds it; output `apps/<app>/assets/tailwind.css` | one per kept app |
| `features/task/task-ui/tailwind.css` + `assets/utilities.css` | precompiled sheet (`task_ui::UTILITIES_CSS`) for hosts that cannot scan sources (Blitz) | only for a Blitz host |
| `crates/ui/assets/fonts/literata-*.woff2` | reading mode | LEFT. No other font files: only `Inter` named, system fallback |
| Icons | `architect_ui::lucide_dioxus`; no SVG assets for these pages | via architect-ui |
| `UI/theming.rs` (314 lines), `UI/appearance.rs` (598 lines) | org/project theme scopes; Light/Dark/System, density, text size | port only a single theme state (`ThemeProvider` + `OBSIDIAN_DARK` kept in step with `fts-theme.css`); the rest later |

Stylesheet loading: each app has `const TAILWIND_CSS: Asset = asset!("/assets/tailwind.css")` rendered by
`document::Stylesheet` (`apps/web/src/main.rs:4,77`; `apps/desktop/src/main.rs:14,224`; `apps/mobile/src/main.rs:10,124`);
`just css` runs `tailwindcss -i apps/tailwind.css -o apps/<app>/assets/tailwind.css`. `ThemeProvider` from
`architect_ui` wraps the app (`UI/app.rs:454`) then `ToastProvider` (`app.rs:459`, `toasts.rs`).

**Shell pieces required for the kept pages** (everything else LEFT): router with 7 routes (`/`,`/inbox`,`/tasks`,`/tasks/:id`,
`/schedule`,`/timer`,`/timer/now`; `routes.rs:63-146`, `shell/app_shell.rs:10-100`); `ThemeProvider`, `ToastProvider`
(Undo toasts: `dioxus_primitives::toast`); capture surface (`new_issue.rs` composer host, `FleetingModal`, `FleetingButton`,
`ProcessNow*`: chrome.rs:592-660, process.rs:154-271); top-bar `TimerWidget` (chrome.rs:668-1060); phone `BottomTabBar` (badge
from `use_to_process_count`; capture button with swipe-up to a timer, `shell/mobile.rs:409-520`); `BottomSheet`,
`SectionHeader`, `LoadingState/ErrorState/InlineError/EmptyState` (`crates/ui-core/src/{sheet,section_header,states}.rs`, ~640
lines, no vox code); `local_store.rs` (localStorage / JSON file); chrome contexts `FleetingOpen`, `TimerResumeHint`;
`use_second_tick`, `fmt_hms`; `people.rs` `marks`/`MarkedLine`; `fuzzy.rs`; `deep_link.rs`. Optional: trimmed keymap
(`shortcuts.rs:174-316`), phone gestures (`shell/phone_gestures.rs`). Playwright specs worth keeping:
`capture-process-now.spec.js`, `smoke.spec.js:57,66`.

---

## 4. Fields

### 4.1 Inbox item (`F/inbox/inbox-proto/src/inbox_item.rs:23-123`, frontmatter keys in `F/inbox/inbox/src/write.rs:13-48`)

| field | type | default / notes |
|---|---|---|
| `id` | String (uuid) | file `Records/inbox/<id>.md` |
| `body` | String | verbatim markdown (the file body) |
| `kind` | String | `fleeting` (default), `literature`, `lecture` |
| `status` | String | `open` (default), `processed`, `archived`, `suggested` |
| `source` | String | `cli`, `ui`, `mcp`, `watch`, `email`, ... |
| `created_by`, `created_by_name` | Option<String> | `user:<uuid>` / `bot:<uuid>`; write-once |
| `on_behalf_of`, `on_behalf_of_name` | Option<String> | write-once; LEFT |
| `created` | String RFC 3339 | |
| `resurface_on` | Option<String> `YYYY-MM-DD` | snooze date |
| `processed_into` | Option<String> | task path, `project:<id>`, or note path |
| `ease` | i64 | key `sr-ease`, x100, default 250, min 130 |
| `interval` | i64 days | key `sr-interval`, 0 = new, max 36525 |
| `reviews` | i64 | key `sr-reviews` |

### 4.2 To-do / old task (`F/task/task-proto/src/model.rs:102-345`; YAML spellings in `doc.rs`/`write.rs`)

| field | type | YAML key | notes |
|---|---|---|---|
| `id` | Uuid | `id` | |
| `path` | String | (file location) | not serialized; vault-relative |
| `title` | String | `title` | required |
| `status` | String | `status` | free string; `open` default |
| `priority` | String | `priority` | `normal` default |
| `due`, `scheduled` | Option<String> | `due`, `scheduled` | `YYYY-MM-DD` or full ISO, kept verbatim |
| `tags`, `contexts`, `projects` | StringList | same | contexts `"@studio"`; projects `"[[Name]]"` |
| `project_id`, `milestone_id` | Option<Uuid> | `projectId`, `milestoneId` | `projectId` authoritative |
| `time_estimate` | Option<u32> minutes | `timeEstimate` | |
| `time_entries` | Vec<{start_time, end_time?}> UTC | `timeEntries` (`startTime`, `endTime`) | at most one open |
| `recurrence` | Option<String> | `recurrence` | RRULE, no prefix |
| `recurrence_anchor` | Option<String> | `recurrence_anchor` | `scheduled` / `completion` |
| `complete_instances` | StringList | `complete_instances` | `YYYY-MM-DD` |
| `completed_date` | Option<NaiveDate> | `completedDate` | |
| `agent_profile`, `dispatched_agent_tasks` | String, StringList | `agentProfile`, `dispatchedAgentTasks` | LEFT |
| `date_created`, `date_modified` | Option<DateTime<Utc>> | `dateCreated`, `dateModified` | |
| `created_by`, `created_by_name`, `on_behalf_of`, `on_behalf_of_name` | Option<String> | `createdBy`, `createdByName`, `onBehalfOf`, `onBehalfOfName` | |
| `details` | String | (file body) | |
| `workflow` | Option<WorkflowAttrs> | `workflow:` | keep `parent` (Uuid) only; others LEFT: cycle, workstream, estimate (XS..XL or points), assignees, blockers, relates_to, relations, session, verify_command, capabilities, model (model.rs:770-890) |

**New to-do additions required by stack.md** (no old equivalent): `waiting_on` (person ref or name), `asked_on` (date), `scheduled_start` + length (placed in time), `links` (`drive:links`).

### 4.3 Calendar event, old (`F/scheduling/scheduling-proto/src/cal_event.rs:174-217`)

| field | type | notes |
|---|---|---|
| `id` | String | not necessarily a UUID |
| `title` | String | |
| `start`, `end` | String RFC 3339 | start inclusive, end exclusive; offsets not normalised |
| `all_day` | bool | |
| `color` | String | `ColorTag` name (`neutral primary success warning danger info`); default `primary` |
| `description` | Option<String> | |
| `recurrence` | Option<String> | bare RRULE |
| `location` | Option<String> | |
| `links` | Vec<{relation, target}> | on disk: frontmatter key per relation, value list of wikilinks |
| `external_ref` | Option<{system, id}> | string `system:id` |
| `tombstone` | Option<String> | RFC 3339 |

The view type is narrower (`VC/types.rs`): `CalendarEvent {id: Uuid, title, start/end: DateTime<Utc>, all_day, color, description, recurrence}`.

### 4.4 Timer entry, old (`F/timer/timer-proto/src/session.rs:26-80`, table `timer_work_sessions`)

| field | type | notes |
|---|---|---|
| `id` | Uuid | |
| `org_id`, `user_id` | Uuid | LEFT |
| `project_id` | Option<Uuid> | frontmatter id of the project |
| `project_path` | String | cache |
| `description` | String | |
| `start_time` | DateTime<Utc> | |
| `end_time` | Option<DateTime<Utc>> | None while running |
| `billable`, `rate_cents`, `currency`, `invoice_id` | bool, i64, String, Option<Uuid> | LEFT |
| `task_note_path` | String | link to the to-do by path (breaks when moved; new: to-do id) |
| `created_at`, `updated_at` | DateTime<Utc> | |

Plus the inline `TimeEntry {start_time, end_time?}` on a task (4.2). New entry: `id`, `start`, `end?`, `description`, `for` (todo / event / project id or none).

### 4.5 Project as work, old (`F/project/project-proto/src/model.rs:100-380`)

Kept: `id` Uuid, `title`, `status` (`active` default), `priority` (`normal`), `tags`, `parent_id` Option<Uuid>, `target_date` Option<NaiveDate>, `progress_percent` i16 (-1 unset), `details`, `archived` bool, `date_created/modified`, `states` Option<StatesConfig>.
Left: `path`, `project_type`/`form`, `lead`, `same_as` (kept in the importer only), `client_id`, `billable_default`, `currency`, `default_rate_cents`, `estimated_seconds`, `agent_profile`, `verify_command`, `color`, `image`, `parts`, `capabilities`, `deliverables`.

### 4.6 Drive spine `Task` and `Event` (`drive:crates/drive-spine/src/lib.rs`)

`Task` (:38-48): `id` String (`t...` from `new_id`), `title` String, `done` bool, `app` String, `link` String, `by` String. Nothing optional; no date, time, priority, notes, project, parent, person, recurrence. Stored as maps in a movable list `inbox` of the doc `drive:spine`; `add_task` inserts at index 0.

`Event` (:51-72): all `String` except `except`: `id` (map key, e.g. `studio:set:cya_2026-11-19`), `title`, `app`, `link`, `date` (`YYYY-MM-DD`, a recurring event's first date), `time` (free text `7:30 PM` / `all day`), `place`, `repeat` (RRULE text), `except` Vec<String> (dates; a mergeable map date -> true), `series` (override: the series id), `occurrence` (override: the original date). `is_generated()` = `series` set and `id == "{series}@{occurrence}"` (:79-81). Stored in the `events` map. No end, no duration, no time zone, no UID/etag/href.

`recur::Rule` (`recur.rs:28-42`): `freq` (Daily/Weekly/Monthly/Yearly), `interval` u32, `by_day` Vec<(i8 ordinal, u8 weekday 0=Mon)>, `by_month_day` Vec<i8>, `until` Option<String>, `count` Option<u32>.

---

## 5. Old data

**Where.** `<TASK_DATA_ROOT>/orgs/<slug>/`. `TASK_DATA_ROOT` defaults to `$HOME/.task` (`F/org/org-proto/src/root.rs:116-135`); the NixOS module sets `/var/lib/task-server` (`nix/nixos/task-server.nix:89-96`); the container and chart `/data` (`deploy/README.md:137-141`). The owner's production root and org slug are NOT in this repo (the deploy lives in the infra repo, per memory note). Layout is documented at `root.rs:1-25`: `vault/` (markdown; override `TASK_SERVER_VAULT_ROOT`, `apps/server/src/config.rs:84`), `projects/` (`root.rs:577`), `timer.sqlite` (`root.rs:344`), `crdt/` (per-file Loro history, `apps/server/src/lib.rs:1150-1154`), plus `auth.sqlite`, `finance.sqlite`, `files/`, `wiki/`.
The server snapshots itself into detached git repos under `/data/.gitstate/` (one per org plus a full-state repo; sqlite is checkpointed first; `deploy/README.md:163-230`; `task admin snapshot|log`). Whether the owner has it on is unknown.

The markdown files are the truth the services read today (`F/task/task/src/backend.rs:128-150`, `F/inbox/inbox/src/vault_inbox.rs:93-125`); `docs/spec/offline.md` (2026-10-13) says Loro is the truth with markdown as a mirror: check `crdt/` is not ahead of the files in the deployed build.

**Format.** Every file is YAML frontmatter between `---\n` and `\n---\n` (exact: must start `---\n`; CRLF files do not parse; `F/vault/vault-entity/src/frontmatter.rs:17-21`), then the markdown body. One blank line after the fence is stripped.

| Kind | Path | Id | Keys (exact spelling) | Body |
|---|---|---|---|---|
| To-do | `vault/Task/<slug>.md` (`-2`, `-3` on clash; any folder qualifies if `type: task` or tag `task`; `task-proto/src/doc.rs:60-70, 324-346`) | `id:` uuid; if missing, v5 UUID of the vault-relative path (`task/src/parse.rs:119-125`: changes if moved) | `type: task`, `id`, `title`, `status`, `priority`, `due`, `scheduled`, `tags`, `contexts`, `projects`, `projectId`, `milestoneId`, `timeEstimate`, `timeEntries[{startTime,endTime}]`, `recurrence`, `recurrence_anchor`, `complete_instances`, `completedDate`, `agentProfile`, `dispatchedAgentTasks`, `dateCreated`, `dateModified`, `createdBy`, `createdByName`, `onBehalfOf`, `onBehalfOfName`, `workflow{parent, assignees, ...}`; empty values omitted except id/title/status/priority | details |
| Capture | `vault/Records/inbox/<id>.md`, id sanitised to `[A-Za-z0-9-_.]`, non-recursive (`vault_inbox.rs:11-16`) | `id:` or file stem | `type: inbox-item`, `id`, `kind`, `status`, `source`, `created`, `sr-ease`, `sr-interval`, `sr-reviews` always; `created_by`, `created_by_name`, `on_behalf_of`, `on_behalf_of_name`, `resurface_on`, `processed_into` when set (snake_case) | the verbatim capture |
| Event | `vault/Records/events/<id>.md`, non-recursive, existing file name kept (seeded ones are named by title with spaces) (`vault_scheduler.rs:41, 140-195, 310-336`) | `id:` or file stem (a string) | `type: scheduling-cal-event` (seeded: `type: event`), `id`, `title`, `start`, `end`, `all_day`, `color`; `description`, `recurrence`, `location`, `external_ref` (`system:id`), `tombstone` when set; every other key whose value is a wikilink or list of wikilinks is a link relation; unknown keys preserved | free markdown (setlist, notes) |
| Timer entry (billable) | SQLite `<org>/timer.sqlite` table `timer_work_sessions` (SeaORM; `F/timer/timer/src/migrations.rs`) | `id` uuid | columns in 4.4, snake_case, UTC | n/a |
| Timer entry (inline) | inside the to-do file `timeEntries` | none | `startTime`, `endTime` (UTC RFC 3339) | n/a |
| Project | `<org>/projects/<slug>/project.md`, sub-projects `<parent>/<child>/project.md`, depth <= 8, OUTSIDE `vault/` (`F/project/project/src/backend.rs:1-25`, `root.rs:577-603`); legacy `vault/Projects/<slug>.md` and `<org>/files/Projects/` may still hold data (`root.rs:605-612`) | `id:` uuid (v5 of path if missing: `entity.rs:114-148`; tasks, timer rows and finance rows point at this uuid) | `type: project` (existing vaults: `Project`), `id`, `title`, `status`, `priority`, `projectType`, `lead`, `tags`, `parentId`, `sameAs`, `targetDate`, `progressPercent`, `clientId`, ..., `archived`, `parts`, `capabilities`, `form`, `deliverables`, `states`, `dateCreated`, `dateModified` | details |

Day plans (`Records/dayplans/YYYY-MM-DD.md`), templates (`Projects/Scheduling/templates/`), bookings (`Records/bookings/`) exist but are LEFT.

**Cleanest read-only export (ranked).**
1. **A copy of the org folder**, read with the file rules above. Copy `vault/` (or just `vault/Task/`, `vault/Records/inbox/`, `vault/Records/events/`), every `projects/**/project.md` (the `projects/` tier also holds large session files; read only the pages), and a CHECKPOINTED copy of `timer.sqlite` (use the server's git snapshot, which checkpoints WAL first, or `sqlite3 .backup` / `VACUUM INTO`; never open the live file read-write). Copy while the server is quiet: it writes via temp-and-rename, but a copy across many files can mix two instants. The importer takes `--from <folder>`.
2. The server's git snapshot repos (same content with history; `task admin log`).
3. CLI with `--json` against the live server (needs contact, so not for the importer): `task task list|get --json` (`apps/cli/src/task_cmd.rs:43-108`), `task inbox list --all --json` (`inbox.rs:83-92`), `task timer list --json --since --until` (`timer.rs:164-187`), `task project list --json` (`project.rs:16-28`). There is NO CLI command for events (`plan event add` makes day-plan blocks, not events).
4. MCP `list_events` (returns `{id, title, start, end, all_day, description, location, links, external_ref, tombstone}`, `include_tombstoned`; `apps/server/src/mcp.rs:6212-6231`). This session's `task` MCP server failed to load its tools, so I could not confirm the live tool list.
5. No export command exists (`t[offline.export]` in `docs/spec/offline.md` is a spec item only).

**Pitfalls for the importer.**
- Ids: tasks and projects are UUIDs; events and captures are strings. Preserve explicit ids; the path-derived v5 fallback changes when a file moves, so mark derived ids.
- Dates come in four shapes: `due`/`scheduled` bare date OR full ISO (bare = the owner's local day, the server's local zone); `dateCreated`/`startTime` UTC RFC 3339; `completedDate`/`targetDate`/`resurface_on`/`complete_instances` bare dates; event `start`/`end` RFC 3339 as typed (accept `+hh:mm` offsets). The all-day timestamp convention is NOT stated in code: check real files.
- Recurrence: events expand in the SERVER's local zone (`recurrence.rs:1-55`); record the owner's zone at import or weekly rules shift a day. There are no event exceptions or overrides to migrate. Tasks use `recurrence` + `recurrence_anchor` + `complete_instances`; `completion` anchor has no iCalendar equivalent.
- Two timer stores: `timeEntries` in to-do files and `timer_work_sessions`; the Timer UI uses sqlite, "Do it now" uses inline entries. Import both; sqlite `task_note_path` ties a session to a to-do by path.
- Links: `[[Path/Note]]`, optional `|alias`, as event relation keys (not a `links:` list); `projects: ["[[Name]]"]` is secondary to `projectId`. No `drive:` links exist in these files.
- Keep raw frontmatter next to typed fields (unknown keys are dropped by the model-level parse, `parse.rs:1-7`).
- Skip or flag: `tombstone`d events, `sameAs` projects, `suggested` captures (decide), seeded demo data.
- The vault walker skips some files (`F/vault/vault-live/src/walker.rs:40` `is_skip`, not read): check before assuming `find` sees what the server sees.

---

## 6. The iOS build

Old Task's iPhone app is a **Dioxus mobile app**, not Tauri and not an Xcode project: crate `task-app-mobile` in
`apps/mobile` (`apps/mobile/Cargo.toml:26,69-70`; `dioxus` with `router`; webview from tao/wry). `dx build --platform ios --device --release`
produces the `.app`; shell scripts patch, sign, package and upload it. No xcodeproj for the main app, no fastlane, no cargo-xcode.
Dioxus rev `430cfb56...` (same as Studio rewrite); `dx` = dioxus-cli `0.8.0-alpha.3` (`studio:scripts/bundle/lib.sh:8-10`).

**Pipeline** (`.github/workflows/task-ios.yml`, 229 lines)
1. Trigger: push of tag `v[0-9]*.[0-9]*.[0-9]*`, or `workflow_dispatch` with `dry_run` (:32-40; the dispatch ref must be the tag). One run at a time, queued not cancelled (:65-66). Runner `[self-hosted, macos, task-release-mac]`, 90 min (:70, 81): three runners on the airlock Mac mini (`airlock-task-release`, `-2`, `-3`, :54-56). Perms `contents: write`, `checks: read`.
2. Preflight: `/Volumes/build-disk` mounted (work dir, `~/fts`, `~/.cargo`, `~/task-macos-deploy` live there; :88-97); `/opt/homebrew/bin` and nix bins on PATH, `gh` present (:104-110).
3. `actions/checkout@v4` `clean: false`, `fetch-depth: 0` (so `target/` persists) (:112-115).
4. `scripts/release.sh stamp "$GITHUB_REF_NAME"` writes the tag version into `[workspace.package]` (:119-121); `scripts/release.sh tag-guard` (tag is `vX.Y.Z`, on `main` or `release/v*`, `CI passed` green) (:127-130).
5. `scripts/apple-release.sh version` and `build-number` -> `MARKETING_VER`, `BUILD_NO` (:136-141). Build number is `date -u +%s`, floor `1767225600` (`apple-release.sh:46,58-63`). Dry run stops here (:144-146).
6. Build+upload: `python3 scripts/target-sweep.py run ios -- bash apps/mobile/ios/deploy-testflight.sh` (:148-204); then `apple-release.sh note "iOS + watchOS (TestFlight)"` to the GitHub Release (:206-213); sweep + summary.

Env passed (:150-194): `KEYCHAIN=fts-build.keychain`, `KEYCHAIN_PW=fts-build` (plain in the workflow, not a secret), `ACTOOL_DEVELOPER_DIR=/Applications/Xcode-beta.app/Contents/Developer`, `DX_PACKAGE=task-app-mobile`, `DX_APP_DIR=apps/mobile`, `DX_FEATURES=""`, `DX_BUNDLE_ID=app.fasttrackstudio.task`, `APP_DISPLAY_NAME=Task`, `DX_TAILWIND=../tailwind.css`, `ICONS_DIR=<workspace>/apps/mobile/ios/Assets.xcassets`, `WATCH_APP=apps/watchos`, `WATCH_SCHEME=TaskWatch`, `WATCH_PRODUCT=Task`, `WATCH_BUNDLE_ID=app.fasttrackstudio.task.watch`.

**`apps/mobile/ios/deploy-testflight.sh` (454 lines)**: resolve ROOT and scratch dir (:19-36); env defaults, `TEAM_ID=28C2G63DA7` hard-coded (:65); find nix, link `/usr/bin/xcrun` into `~/bin-ios`, source `~/.appstoreconnect/config.env` (:67-79); unlock `fts-build.keychain` (:85-90); if no "Apple Distribution" identity, mint one with `mint-dist-cert.rb` (CSR+cert through the App Store Connect API, writes `~/.appstoreconnect/dist.key|dist.cer`, `.p12` via openssl, `security import`) (:94-107); mint an `IOS_APP_STORE` provisioning profile for the bundle id EVERY run (`mint-dev-profile.rb`: creates the bundle id if missing, deletes any same-named profile, writes to `~/Library/Developer/Xcode/UserData/Provisioning Profiles`; default name "FTS App Store") (:113-116); build inside `devenv shell` (optional `architect-ui-link.sh`, tailwind, `dx build ...`; dx exit code ignored, failure = "finished with errors" or no `.app`; output `target/dx/$DX_PACKAGE/release/ios/*.app`) (:118-171); patch `Info.plist` via `app-plist.sh` (UIScene manifest, `CFBundlePackageType`, `UILaunchScreen`, orientations, URL scheme = bundle id, `NSSupportsLiveActivities`, `MinimumOSVersion 15.0`, `NSLocalNetworkUsageDescription` + `NSBonjourServices _fts._tcp`, file-sharing keys), force `CFBundleSupportedPlatforms=[iPhoneOS]` (error 91177), versions, `ITSAppUsesNonExemptEncryption=false`, the `DT*` SDK keys (error 90534) (:174-237); `actool` icon compile from `ICONS_DIR` (`AppIcon`, deployment 15.0) and `CFBundleIconName` (:239-278); watch app (xcodegen via `nix run nixpkgs#xcodegen`, `xcodebuild` watchOS, copy to `<app>/Watch/Task.app`, own profile, sign inside-out) (:286-354); widgets `apps/ios-widgets` -> `PlugIns/TaskWidgets.appex` unless the folder is absent (:356-395); copy `Metadata.appintents` (fatal only when `DX_PACKAGE = task-app-mobile`, :397-407); check all embedded bundles carry the host version/build (:409-420); sign (entitlements from `security cms -D` on the profile, dylibs/frameworks first, `--timestamp`, `--deep --strict` verify) (:422-431); IPA with `ditto -c -k --norsrc --noextattr --keepParent`, named `FastTrackStudio.ipa` (:433-445); upload `xcrun altool --upload-app -t ios --apiKey $ASC_KEY_ID --apiIssuer $ASC_ISSUER_ID` under `env -i` (:447-453).

**Bundle ids, groups, extensions.** Team `28C2G63DA7` (`deploy-testflight.sh:65`, `apps/ios-widgets/project.yml:38`, `apps/watchos/project.yml:32`). App `app.fasttrackstudio.task` (`apps/mobile/Dioxus.toml:9`; the same App Store Connect record also holds the macOS app, `docs/macos-testflight.md`). App group `group.app.fasttrackstudio.task` (must be registered by hand in the developer portal; the API has no resource; `setup-extensions.rb:10-13, 94-98` enables `APP_GROUPS` on the app and widgets). Widgets `app.fasttrackstudio.task.widgets` (WidgetKit extension, iOS 17, xcodegen from `apps/ios-widgets/project.yml`, shares `apps/mobile/ios/Shared`; widgets, Capture control, timer Live Activity). Watch `app.fasttrackstudio.task.watch` (`WKCompanionAppBundleIdentifier app.fasttrackstudio.task`, watchOS 11, `apps/watchos/project.yml`, embedded at `Watch/Task.app` not `PlugIns`, no-alpha icon). Swift in the Rust app: `apps/mobile/build.rs` compiles `ios/TaskLive` and `ios/Shared` with `xcrun swiftc -emit-library -static`, links whole-archive, weak-links ActivityKit/WidgetKit/AppIntents, runs `appintentsmetadataprocessor` for `Metadata.appintents`.

**Secrets/config (names only).** Repo: secrets `TASK_SENTRY_DSN`, `TASK_OTLP_TOKEN`; variables `TASK_OTLP_ENDPOINT`, `TASK_VOX_URL_NATIVE` (default `wss://task.fasttrackstudio.app/vox`); built-in `github.token`. On the Mac only (NOT in GitHub): `~/.appstoreconnect/config.env` (`ASC_KEY_ID`, `ASC_ISSUER_ID`, `ASC_KEY_PATH`), the `.p8`, `dist.key`, `dist.cer`, keychain `fts-build.keychain`.

**What the Mac runner needs.** `gh`, `nix` (xcodegen), `devenv` (supplies `dx`, rust 1.99.1, tailwind, iOS targets), `ruby`, `python3`, `openssl`, `ditto`, `PlistBuddy`, `codesign`, `security`, `xcrun`/`altool`, `actool`, `xcodebuild`; Rust target `aarch64-apple-ios` (not found in `rust-toolchain.toml`/`devenv.nix` on grep: confirm how it is installed); default Xcode 26.6 GM plus `/Applications/Xcode-beta.app` only for `actool` on macOS 27; WWDR G3/G6 intermediates and key partition list (`setup-keychain.sh`); `/Volumes/build-disk`.

**Minimum for a new Dioxus iPhone app (no watch, no widgets) to reuse the pipeline.**
- Keep verbatim: `task-ios.yml` (runner labels, preflights, tag guard, version, note, sweep), `scripts/apple-release.sh`, `scripts/release.sh` (`stamp`, `tag-guard`, `version`), `scripts/target-sweep.py`, `deploy-testflight.sh`, `mint-dev-profile.rb`, `mint-dist-cert.rb`, `setup-keychain.sh`. The runners and Apple credentials already exist on airlock for the same repo.
- Neutralise: `WATCH_APP=""` and drop `WATCH_*` (else the script fails looking for the watch app); `WIDGETS_APP=""` (the script defaults to `apps/ios-widgets` and skips only if the folder is absent, :360-362); a package name other than `task-app-mobile` avoids the fatal `Metadata.appintents` check (:404); drop `NSSupportsLiveActivities` and `build.rs` Swift build without a Live Activity.
- Change: `DX_PACKAGE`, `DX_APP_DIR`, `DX_FEATURES`, `DX_BUNDLE_ID` and `[bundle] identifier` in `Dioxus.toml` (the bundle id must have an App Store Connect app record, created once by a human; the mint script makes only the bundle id and profile; `mint-dev-profile.rb:111` hard-codes the name "FastTrackStudio" for new ids), `APP_DISPLAY_NAME`, `[application] name`, `ICONS_DIR` (an `Assets.xcassets` with `AppIcon.appiconset` 1024 px and `LaunchBackground.colorset`), `DX_TAILWIND`, `app-plist.sh` (URL scheme, usage strings, Bonjour type, "your studio" text), the IPA name (`FastTrackStudio.ipa`, :438), `TEAM_ID` stays `28C2G63DA7`. Reusing the SAME bundle id `app.fasttrackstudio.task` keeps the same App Store Connect app and its TestFlight testers (decision: reuse it; the rewrite replaces the old app).
- Copy from Studio's rewrite: `apps/studio-ios` `Dioxus.toml` with `[ios.plist]` and a UIScene manifest (dx 0.8.0-alpha.3 writes plist keys itself) and `scripts/bundle/{ios.sh,lib.sh}` (fake-xcrun workaround, per-SDK clang wrapper, `CARGO_TARGET_*_LINKER`/`CC_*`, `dx bundle --platform ios --package-types ios`, `find_dx`, `BUILD_NO`/`MARKETING_VER`). Studio's rewrite has NO TestFlight, workflow, signing or upload: `just bundle-ios device` gives an unsigned `.app`. Old Studio has the TestFlight job (`/run/media/Development/studio/main/.github/workflows/desktop.yml:358-430`, label `studio-release-mac`).
- Fragile: `app-plist.sh` hard-deletes and re-adds keys, overwriting dx's `[ios.plist]` output (scene manifest, launch screen): pick one source of truth; profile names are shared across products ("FTS App Store") so two apps with the default name delete each other's profile (set a distinct profile name for the new app); `KEYCHAIN_PW`, `.p12` password are plain; a clock below `1767225600` fails the build number; a tag pushed with `GITHUB_TOKEN` starts no workflow (`release.sh:97-99`); `nix run nixpkgs#xcodegen` can fail after a store GC (only for watch/widgets); the app-store distribution cert is capped by Apple (a lost `dist.key` mints another).
- Rewrite worktree state: `/run/media/Development/task/rewrite` has `Cargo.toml`, `devenv.*`, `docs`, `features`, `foundation`, `justfile`, `xtask` and `apps/task` (only `Cargo.toml` and `src`); there is no iOS app crate, no `Dioxus.toml`, no workflow and no `scripts/` yet.

---

## 7. Surprises and the riskiest behaviours

Surprises:
1. There is no Planner page: `planner.rs` is the default view inside `/schedule`. `scheduling-ui` is not used by any kept page.
2. Old Task events have no exceptions and no overrides; only Drive's spine has them. The brief's "exceptions, overrides" are a port from Drive, not from old Task.
3. Recurring to-dos are stored (`recurrence`, `recurrence_anchor`, `complete_instances`) but nothing in the repo rolls a to-do forward or fills `complete_instances` (grep finds readers and the capture parser only). There is no behaviour to port; one must be designed.
4. Time lives in two stores: `timeEntries` in the to-do file ("Do it now", status changes) and `timer_work_sessions` in SQLite (the Timer page).
5. `from_proto` silently drops events whose id is not a UUID (`UI/pages/schedule.rs:856`), while seeded event ids are file stems with spaces.
6. Drive spine `Event` has no end, duration or time zone, `time` is free text sorted as a string (`10:30 AM` before `7:30 PM`), recurrence is date-only, an unparsable RRULE silently shows one date. A CalDAV round trip cannot work on it as is.
7. Drive spine `Task` is `{id,title,done,app,link,by}`; nothing else a to-do needs.
8. Drive's `Project` has no work state or dates today; stack.md's `work` section is new.
9. "Clarify" process mode is dead code; Waiting-on is reachable only from it.
10. Dioxus is the git 0.8 line (rev `430cfb56`, same as Studio rewrite), not 0.7; architect pin differs from the brief (`5e43e353` vs `8067eba4`).
11. Home is a dashboard, not Today; `view-calendar` depends on `cycle`.
12. The iOS pipeline needs only env changes and removing the watch/widget settings; its signing is entirely hand-rolled shell. The old Task and macOS app share one App Store Connect record.
13. The old `task` MCP server did not load in this session, so `list_events` output was read from code only.

Ten riskiest behaviours to port (most risky first):
1. `todo.status.track` + `process.outcome.now` + `time.one-running`: "in progress iff a timer runs" across to-do and timer documents, with offline devices (old: a unique SQL index and a synchronous write order).
2. `cal.rrule.*` + `cal.exdate` + `cal.override` + `cal.caldav.identity`: one recurrence engine with time zones, exceptions, overrides and a round trip through RFC 5545 without losing rules the engine cannot expand.
3. `cal.time`: real instants and zones instead of spine's `date` + text `time`; all-day convention is unwritten in old code.
4. `todo.today.order` + `todo.today.rule` + `today.badge`: one function for the list, the Today screen and the badge; ties broken by id so surfaces never disagree.
5. `process.outcome.order` + `process.undo` + `process.capture.process-now`: write the capture's status last, undo restores exactly, an unstored capture lives only in memory; now with CRDT merges.
6. `ui.inbox.3`: the deck order must stay frozen while live changes arrive from other devices.
7. `process.outcome.later` (SM-2 numbers) and `process.due`: exact interval/ease arithmetic and the suggested/resurface rule.
8. `todo.subtasks` cascade across devices (two devices complete different children).
9. `ui.schedule.4`: the 4.9k-line pointer-driven calendar (sweep, drag, resize, overlap layout) plus a new "this one / all" choice.
10. `todo.capture-parse.recur`: recurrence must be consumed before dates; local-date parsing.

Row counts (rows in the tables above): inbox 22, to-dos 29, calendar 25, time 11, projects 9, capture/today 3,
UI screens 62, left behind 23, port map 42, fields 57 (field rows), old data 7.
