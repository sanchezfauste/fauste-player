# Automation remote control, plan 2: live edits of a date's Log — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `POST /automation/log/{date}/edits` applies one edit of a date's Log, the same edits the desktop Log offers (spec RA15–RA17).

**Architecture:** A new `Edit::Log { date, edit: LogEditBody, revision }` path in `fp-remote::api`: the JSON body maps to `fp_model::log_edit::LogEdit`, sent as `Command::EditPlan { target: EditTarget::Date(date), edit }` through the usual `plan_edit` → `dry_run`. Model refusals keep their meaning with their own codes.

**Tech Stack:** Rust, axum, serde (externally tagged enum body).

**Spec:** `docs/superpowers/specs/2026-12-02-automation-remote-control-design.md` (RA15, RA16, RA17).

## Global Constraints

- One edit per request; the model's rules apply (AR17, AR19).
- Codes: `ModelError::LogRowLocked` → 409 `row_locked`; `ModelError::PastDate` → 409 `past_date`; unknown block or item → 404; a stale `revision` → 409 `stale`; a malformed body or time → 400 `bad_request`.
- Times `HH:MM:SS` (local); dates `YYYY-MM-DD`; a malformed date in the path → 400.
- No `InsertPaths` (files cannot be added remotely).

## Review Focus

- An edit of the block on air at or before the row on air: 409 `row_locked`, nothing sent.
- Yesterday's date: 409 `past_date`.
- An `insert` with an empty `items` list, or an unknown track/category/rotation: 400 or 404, nothing sent.
- A `move` to another block of the same date.
- A request with a `revision` that is current applies.

---

### Task 1: The edits route

**Files:**
- Modify: `crates/fp-remote/src/api.rs` (`Edit::Log { date: NaiveDate, edit: LogEdit, revision: Option<u64> }` is not needed in `Edit` — the handler checks `revision`; add `Edit::LogEdit { date: NaiveDate, edit: LogEdit }` mapped to `Command::EditPlan`; `from_model`: `LogRowLocked` → `Conflict("row_locked")`, `PastDate` → `Conflict("past_date")`)
- Modify: `crates/fp-remote/src/http/handlers.rs` (`LogEditBody`: externally tagged `insert {block, index, items: [{track, time_critical?} | {category, time_critical?} | {music_fill}]}`, `remove {block, index}`, `move {from: {block, index}, to: {block, index}}`, `hard_start {block, index, on}`, `set_start {block, start}`, `add_block {start}`, `remove_block {block}`, `revert {block}`; plus optional top-level `revision`), `crates/fp-remote/src/http/mod.rs` (route `POST /automation/log/{date}/edits`)
- Test: `crates/fp-remote/tests/it/automation.rs`

**Interfaces:**
- Consumes: plan 1's `fresh(ctx, revision)`, `automation::parse_date`, `ApiError::Conflict`.
- Produces: `Edit::LogEdit { date, edit }`.

- [ ] **Step 1: Failing tests:** `an_insert_sends_edit_plan_for_the_date` (`[EditPlan { target: Date(today), edit: Insert { block, index: 1, items: [Track{…}] } }]`), `remove_move_hard_start_and_blocks_map_to_their_edits` (each body → its `LogEdit`), `a_move_to_another_block`, `an_edit_of_a_past_date_is_409_past_date`, `an_edit_at_the_row_on_air_is_409_row_locked`, `an_unknown_track_is_404`, `an_empty_insert_is_400`, `a_bad_time_or_date_is_400`, `a_stale_revision_is_409_stale`.
- [ ] **Step 2:** `cargo test -p fp-remote --test it automation::` → fail.
- [ ] **Step 3:** Implement; an insert checks its tracks (`library`), categories and rotations exist (404 otherwise) and that `items` is not empty (400).
- [ ] **Step 4:** Pass; whole `fp-remote` suite passes.
- [ ] **Step 5:** Commit `feat(remote): live edits of a date's Log`.

### Task 2: Documentation

**Files:** `docs/technical/remote-api.md` (the route, bodies, codes), `docs/user/remote-control.md` (one line: the day's Log can be edited remotely, from today on, never the row on air or before).

- [ ] **Step 1:** Write the docs.
- [ ] **Step 2:** `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.
- [ ] **Step 3:** Commit `docs: live edits of the Log on the remote API`.
