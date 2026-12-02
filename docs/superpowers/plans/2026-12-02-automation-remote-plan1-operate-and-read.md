# Automation remote control, plan 1: operate and read — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The Log and Music fill players on the remote API's player endpoints, the automation resources (`/automation`, its Log, next, rotation, as-run), their SSE events and OSC addresses (spec RA1–RA14).

**Architecture:** `fp-remote` stops hiding the automation players: the DTOs gain a `role`, the operations map to the same model commands the desktop sends (the model already gives Play/Stop on the Log their automation meaning). A new `fp-remote::automation` module builds the automation DTOs from `fp_model::automation` views; the publisher diffs them like the other resources. One model helper gives the Log's effective transport to both the desktop header and the API.

**Tech Stack:** Rust, axum (HTTP), rosc (OSC), serde, `tower::ServiceExt::oneshot` tests with `FakeControl`.

**Spec:** `docs/superpowers/specs/2026-12-02-automation-remote-control-design.md` (RA1–RA14; RA15–RA17 are plan 2, except RA17's `revision` on `PUT /automation/next`, which is here).

## Global Constraints

- Breaking `/api/v1` changes are allowed (maintainer, 2026-12-02); the commits that make them are `feat(remote)!:`. The path stays `/api/v1`.
- Every request maps to the model command the desktop sends; refusals are the model's (`available`, `dry_run`).
- New refusal codes: `use_automation_next`, `filler_playlist`, `stale` (409); `UnknownBlock`/`UnknownItem` → 404 on the new endpoints. Existing endpoints' codes for P1–P4 do not change. Malformed bodies stay 400 `bad_request`.
- OSC numbered addresses `/fauste/player/{n}/…` only for role `player`; automation players under `/fauste/log/…` and `/fauste/music/…`.
- Times local, ISO 8601 without offset (`2026-12-02T21:00:00`); dates `YYYY-MM-DD`; OSC times `HH:MM:SS`.
- No `unwrap`/`expect`/`panic` outside tests; prefer `get`.
- Docs in the same PR: `docs/technical/remote-api.md`, `docs/user/remote-control.md`, pointers in the remote, automation and rework specs.

## Review Focus

- A model with no automation (`state.automation`/`state.filler` `None`): `/players` lists only P1–P4, `/automation` answers 404, OSC `log`/`music` addresses answer an error, no panic.
- The Log while the music fill is current or paused (AR16): `transport` and `current` follow the filler; `stop_after_current` is `automation.stop_at_end`.
- `PUT /automation/next` with a date outside the window or an index past the block: 404, nothing sent.
- The SSE `log` hint fires when only the clock changed a row's status (no command), and not again while nothing changes.
- `GET /automation/as-run?since=` beyond the last seq: an empty list, not an error.

---

### Task 1: The Log's effective view in the model

**Files:**
- Modify: `crates/fp-model/src/automation.rs` (add the helper next to `fill_is_current`)
- Modify: `crates/fp-app/src/ui/player.rs:163-171` (`log_shows_fill` uses it)
- Test: `crates/fp-model/tests/it/automation_log_view.rs` (new; `mod` line in `tests/it/main.rs`)

**Interfaces:**
- Produces: `pub fn log_fill_player(state: &AppState) -> Option<PlayerId>` — the filler's player when the Log shows the music fill (a fill row current, or the fill paused by the Log); `None` otherwise.

- [ ] **Step 1: Failing tests** `the_log_shows_the_fill_while_it_is_current` (start automation with no block due → `Some(filler)`), `the_log_shows_the_fill_paused_by_the_log` (then `Pause(log)` → still `Some(filler)`), `the_log_shows_its_own_row_otherwise` (stopped → `None`). Build the state with `automation::ensure`, `filler::ensure`, a library with music and a block an hour ahead (as `automation_rig` does; reuse it if reachable from the new file).
- [ ] **Step 2:** `cargo test -p fp-model --test it automation_log_view::` → fails (function missing).
- [ ] **Step 3:** Implement `log_fill_player` (body of the UI's `log_shows_fill` without the `is_schedule(id)` check); make `log_shows_fill` call it.
- [ ] **Step 4:** Tests pass; `cargo test -p fp-app --test it player` still passes.
- [ ] **Step 5:** Commit `refactor(model): the Log's music fill view as a model helper`.

### Task 2: Player and playlist DTOs with roles

**Files:**
- Modify: `crates/fp-remote/src/dto.rs` (`PlayerDto`, `EntryRefDto`, `PlaylistSummaryDto`, `PlaylistDto`, `players`, `player`, `playlists`, `playlist`, `player_dto`)
- Modify: `crates/fp-remote/src/osc.rs` (`values`: numbered addresses only for role `player`; `position` is now `Option`)
- Test: `crates/fp-remote/tests/it/dto.rs`, `crates/fp-remote/tests/it/support/mod.rs` (a helper `automation_state() -> AppState` with Log, filler, rotation, one block)

**Interfaces:**
- Produces: `PlayerDto { role: &'static str /* "player" | "log" | "music_fill" */, position: Option<usize>, playlist: Option<PlaylistId>, … }`; `EntryRefDto { entry: Option<EntryId>, track }`; `PlaylistSummaryDto`/`PlaylistDto` gain `role: &'static str` (`"playlist"` | `"music_fill"`); `dto::players` lists `model.player_ids()` order; `pub fn role_of(model: &AppState, id: PlayerId) -> &'static str`.

- [ ] **Step 1: Failing tests:**
  - `players_lists_the_automation_players_first_with_their_roles`: roles `["log","music_fill","player",…]`, positions `[None, None, Some(1), …]`.
  - `the_log_follows_the_music_fill_while_it_is_current`: after `StartAutomation` with no block due, the Log DTO's `transport == "playing"`, `current` is the filler's song, `playlist == None`.
  - `the_log_next_is_the_next_items_track_without_an_entry`: next item is a track in an unloaded block → `next.entry == None`, `next.track.id == that track`.
  - `the_music_fill_list_is_listed_with_its_role` and `the_logs_list_is_never_listed`.
  - `a_model_without_automation_lists_only_the_players`.
- [ ] **Step 2:** `cargo test -p fp-remote --test it dto::` → fail.
- [ ] **Step 3:** Implement. The Log DTO: when `automation::log_fill_player` is `Some(f)`, take `transport`, `fading`, `current`, `elapsed`, `remaining`, `normalization` from `f`'s DTO; `stop_after_current` from `automation.stop_at_end`; `next` from `automation.next` via the item's track (`schedule_view` row `track`), `entry` = the Log row's entry when the block is loaded (`automation.rows` reverse lookup), else `None`. OSC `values` skips non-`player` roles (Task 6 adds theirs).
- [ ] **Step 4:** `cargo test -p fp-remote` passes (update existing tests for `position: Some(n)` and `entry: Some(e)`).
- [ ] **Step 5:** Commit `feat(remote)!: list the Log and Music fill players with their roles`.

### Task 3: Player and playlist operations on the automation players

**Files:**
- Modify: `crates/fp-remote/src/api.rs` (`commands_for`: drop the `is_automation` refusal; `visible_list`/`visible_entry` admit the filler list; `ApiError::Conflict { code: &'static str, message: String }` → 409 with that code)
- Modify: `crates/fp-remote/src/http/handlers.rs` (rename/delete of the filler list → `Conflict("filler_playlist")`)
- Test: `crates/fp-remote/tests/it/api.rs`, `crates/fp-remote/tests/it/http.rs`

**Interfaces:**
- Produces: `ApiError::Conflict { code, message }`; `ApiError::from_model` maps `ModelError::FillerPlaylist` → `Conflict("filler_playlist")`, `UnknownBlock`/`UnknownItem` → `NotFound`.

- [ ] **Step 1: Failing tests:**
  - `play_on_the_log_starts_automation`: `plan(state, Play(log)) == [Command::Play(log)]` and a dry run sets `automation.running`.
  - `stop_after_current_on_the_log_sets_stop_at_end`: `SetStopAfterCurrent(log, true)` → `[SetStopAfterCurrent(log, true)]`.
  - `previous_on_the_log_is_unavailable` → `Unavailable`.
  - `set_next_on_the_log_points_to_automation_next` → `Conflict { code: "use_automation_next", .. }`.
  - `show_playlist_on_an_automation_player_is_refused` → status 409.
  - `the_music_fill_takes_a_next_entry_from_its_list` → `[SetNext(filler, e)]`.
  - HTTP: `POST /api/v1/players/{log}/play` → 200 and `FakeControl.sent == [Play(log)]`; `DELETE /api/v1/playlists/{filler_list}` → 409 `filler_playlist`.
- [ ] **Step 2:** `cargo test -p fp-remote --test it api:: http::` → fail.
- [ ] **Step 3:** Implement; `SetNext(p, _)` with `state.is_schedule(p)` → `Conflict("use_automation_next", "the Log's next is an item: PUT /automation/next")`.
- [ ] **Step 4:** Pass; all `fp-remote` tests pass.
- [ ] **Step 5:** Commit `feat(remote): operate the Log and Music fill players`.

### Task 4: Automation resources

**Files:**
- Create: `crates/fp-remote/src/automation.rs` (DTOs and builders; `pub mod automation;` in `lib.rs`)
- Modify: `crates/fp-remote/src/api.rs` (`Operation::SetAutomationNext { item: ItemRef, revision: Option<u64> }`, `ClearAutomationNext`, `SetFillRotation(Option<RotationId>)`)
- Modify: `crates/fp-remote/src/http/mod.rs`, `http/handlers.rs` (routes below)
- Test: `crates/fp-remote/tests/it/automation.rs` (new; `mod` in `main.rs`)

**Interfaces:**
- Produces:
  - `pub fn automation(model: &AppState, revision: u64) -> Option<AutomationDto>` (RA6 fields: `log_player`, `music_fill_player`, `running`, `stop_at_end`, `mode`, `on_air: Option<ItemRef>`, `fill_current`, `next: Option<NextDto { date, block, index, by_hand, starts_at, kind, track: Option<TrackDto> }>`, `next_block: Option<{date, block, start}>`, `fill_rotation: Option<{id, name}>`, `starved`, `revision`).
  - `pub fn log_rows(rows: &[ScheduleRow], model: &AppState) -> Vec<LogRowDto>` (tagged `"type": "block" | "item"`, fields per RA8, `kind` `"track" | "category" | "music_fill"`, status `"aired" | "on_air" | "next" | "missed" | "coming"`).
  - `pub fn log(model, revision) -> Option<LogDto { revision, rows }>` (from `schedule_view`), `pub fn log_on(model, date, revision) -> Option<LogDto>` (from `plan_view(EditTarget::Date(date))`).
  - `pub fn rotations(model) -> Vec<RotationDto { id, name, default }>`, `pub fn as_run(model, since: Option<u64>) -> Vec<AsRunDto>`.
- Routes: `GET /automation`, `PUT /automation/next` (`{"date","block","index","revision"?}`), `DELETE /automation/next`, `GET /automation/log`, `GET /automation/log/{date}`, `GET /rotations`, `PUT /automation/rotation` (`{"rotation": id | null}`), `GET /automation/as-run?since=n`.

- [ ] **Step 1: Failing tests:**
  - `automation_reports_running_after_play_on_the_log` (set the state after a `Play(log)`; `GET /automation` → `running: true`, `fill_current: true`, `next_block.start == "…T21:00:00"`).
  - `no_automation_answers_404` for `GET /automation`, `GET /automation/log`.
  - `the_log_lists_blocks_then_items` (block row then its items, statuses `coming`/`next`).
  - `the_log_of_a_later_date_uses_its_template`.
  - `next_set_sends_set_schedule_next` → `[SetScheduleNext(ItemRef{…})]`; `next_to_an_unknown_item_is_404` (index past the block, and a date outside the window); `next_with_a_stale_revision_is_409_stale` (revision 1 while playback revision is 2); `delete_next_sends_clear`.
  - `rotation_set_sends_set_filler_rotation` and `rotation_null_sends_none`; `an_unknown_rotation_is_404`.
  - `as_run_since_filters_by_seq` and `as_run_since_past_the_end_is_empty`.
- [ ] **Step 2:** `cargo test -p fp-remote --test it automation::` → fail.
- [ ] **Step 3:** Implement. The stale check compares the body's `revision` with `ctx.control.playback().revision` before planning. An item exists when `automation::schedule_view` (window) or `plan_view` of its date has an item row with that `(block, index)`.
- [ ] **Step 4:** Pass; all `fp-remote` tests pass.
- [ ] **Step 5:** Commit `feat(remote): automation state, Log, next, rotation and as-run endpoints`.

### Task 5: SSE events for automation

**Files:**
- Modify: `crates/fp-remote/src/events.rs` (`Event::Automation(Box<AutomationDto>)`, `Event::Log(LogHintDto { revision })`, `Event::AsRun(Box<AsRunDto>)`; names `automation`, `log`, `as_run`; `position` includes the automation players)
- Modify: `crates/fp-remote/src/server.rs` (`publish`: keep the last `AutomationDto`, the last Log rows and the last as-run seq; each cycle with listeners, rebuild them and send what differs — RA12; the model `Arc` unchanged still rebuilds, because the clock moves rows)
- Test: `crates/fp-remote/tests/it/events.rs`, `crates/fp-remote/tests/it/sse.rs`

**Interfaces:**
- Produces: `pub struct AutomationWatch { last: Option<AutomationDto>, rows: Vec<LogRowDto>, as_run_seq: u64 }` with `pub fn changes(&mut self, model: &AppState, revision: u64) -> Vec<Event>` in `events.rs` (pure, testable without a server).

- [ ] **Step 1: Failing tests:**
  - `a_command_that_starts_automation_emits_automation_and_log`.
  - `the_clock_alone_moves_a_row_and_emits_log_once` (advance `local_now` past a block start without a command; second call with the same model emits nothing).
  - `each_new_as_run_entry_is_emitted_once`.
  - `nothing_changes_nothing_is_emitted`.
  - SSE: a client sees `event: automation` after `POST /players/{log}/play`.
- [ ] **Step 2:** `cargo test -p fp-remote --test it events:: sse::` → fail.
- [ ] **Step 3:** Implement `AutomationWatch`; the publisher calls it each cycle while there are listeners.
- [ ] **Step 4:** Pass.
- [ ] **Step 5:** Commit `feat(remote): automation, log and as-run events`.

### Task 6: OSC for the Log and Music fill

**Files:**
- Modify: `crates/fp-remote/src/osc.rs` (parse `["log" | "music", action]` and `["log" | "music", "stop-after-current"]`; `values` adds the RA14 addresses)
- Test: `crates/fp-remote/tests/it/osc.rs`

**Interfaces:**
- Consumes: Task 2's `role` and Task 4's `automation()`.

- [ ] **Step 1: Failing tests:** `log_play_parses_to_play_on_the_log`, `music_stop_after_current_with_one_sets_it`, `log_address_without_automation_is_an_error`, `values_include_log_and_music_addresses` (`/fauste/log/transport`, `/fauste/log/running` = 1 after start, `/fauste/log/next/start` `"21:00:00"`, `/fauste/log/next-block/start`, `/fauste/music/title`), `numbered_addresses_skip_the_automation_players` (`/fauste/player/1/…` is P1).
- [ ] **Step 2:** `cargo test -p fp-remote --test it osc::` → fail.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Pass.
- [ ] **Step 5:** Commit `feat(remote): OSC for the Log and Music fill`.

### Task 7: Documentation and an end-to-end check

**Files:**
- Modify: `docs/technical/remote-api.md` (roles, changed fields, the automation endpoints, events, OSC; a "Changes" note listing the breaking ones), `docs/user/remote-control.md` (what an operator can do remotely with automation), `docs/superpowers/specs/2026-10-01-remote-control-design.md` (pointer), `docs/superpowers/specs/2026-11-11-automation-design.md:64,418` and `2026-11-13-automation-rework-design.md:71,185` (non-goal lines point to the new spec), `README.md` (remote control feature line, if it lists what is controllable)

- [ ] **Step 1:** Write the docs.
- [ ] **Step 2:** End-to-end with the running app (`FAUSTE_HOME` scratch, remote on): `POST /api/v1/players/{log}/play` then `GET /api/v1/automation` shows `running: true`; `GET /api/v1/automation/log` lists today's blocks.
- [ ] **Step 3:** `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.
- [ ] **Step 4:** Commit `docs: automation on the remote API and OSC`.
