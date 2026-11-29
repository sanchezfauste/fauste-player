# Music fill and Automation windows — implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Move rotations, templates, the week plan, the dates and the music fill's rules out of Settings into two floating windows (Music fill, Automation) built on a frame shared with the library window.

**Architecture:** The model gets a saved `WindowView` per window (`AppState::windows`) and two small rules (`SetWindowView`, `DuplicateRotation`). The UI extracts the library window's frame (move, resize, minimise, maximise, close, clamp) into `ui/window_frame.rs`; the library, the Music fill window (`ui/music_fill_window.rs`) and the Automation window (`ui/automation_window.rs`) draw through it. The Settings → Automation code moves into the windows; the template popup (`ui/plan_window.rs`) is removed.

**Tech Stack:** Rust, egui 0.37 / eframe, egui_kittest, fp-model reducer, fp-store SQLite key-value records, Fluent.

**Spec:** `docs/superpowers/specs/2026-11-28-music-fill-and-automation-windows-design.md` (sections WF, OW, MW, AW, ST, PS cited below).

## Global Constraints

- CLAUDE.md rules: no `unwrap`/`expect`/`panic` outside tests; the UI never blocks; behaviour lives in `fp-model` (one test per rule); nothing goes on air by itself (OW6).
- Desktop only: every new entry point is absent when `view_state.phone_active`, and the windows are `#[cfg(not(target_os = "android"))]` where the Settings automation code is today.
- Default sizes (WF3): Music fill 900 × 600, Automation 1100 × 680, centred in the area between the top bar and the status bar (`view_state.middle`), clamped to it.
- Strings: every new key in `crates/fp-app/locales/en-US/main.ftl` and `es-ES/main.ftl` written, the nine others translated; plural `[one]` variants show `{ $count }` (the `i18n` test checks it).
- The library window's existing tests (`library_window.rs`, `library_*`) pass unchanged (WF4).
- Integration tests go in `crates/<crate>/tests/it/` with a `mod` line in `main.rs`.

## Review Focus

- A saved window rect from a larger screen (or a negative/NaN one in the database) opens the window inside the current area at a usable size — `windows_store` lenient test + a kittest that opens with a rect off-screen (Task 1, Task 4).
- A search that hides the selected rotation or template keeps its editor shown and does not change the selection; clearing the search shows it again (Task 4, Task 5).
- The selected template or rotation deleted while its window is open (from another path, e.g. the remote API or a second window action) selects a neighbour or shows the empty state instead of a stale editor (Task 4, Task 5).
- The library window's state keeps round-tripping: a drag of the library window still sends exactly one `SetLibraryView` when it ends (existing test `dragging_the_title_bar_moves_the_window_and_sends_one_view`, Task 3).
- A shortcut press while Settings or another modal is open does nothing to the windows (Task 6).

---

### Task 1: Saved window state in the model and the store

**Files:**
- Create: `crates/fp-model/src/windows.rs`
- Modify: `crates/fp-model/src/lib.rs` (module + re-exports), `crates/fp-model/src/state.rs` (`AppState::windows`), `crates/fp-model/src/command.rs`, `crates/fp-model/src/reducer.rs`, `crates/fp-model/src/session.rs` (`RestoreParts::windows`), `crates/fp-model/src/library_view.rs` (make `good_rect` `pub(crate)` if it is not)
- Modify: `crates/fp-store/src/db/snapshot.rs` (`KV_WINDOWS = "windows"`, read and write like `KV_LIBRARY_VIEW`), `crates/fp-store/src/store.rs` (`restore` passes it), `crates/fp-store/src/import.rs`, `crates/fp-store/src/legacy.rs` (default)
- Test: `crates/fp-model/tests/it/windows.rs`, `crates/fp-store/tests/it/windows_store.rs`

**Interfaces:**
- Produces:
  - `pub struct WindowView { pub open: bool, pub rect: Option<[f32; 4]>, pub minimised: bool, pub maximised: bool }` (`Default`: closed, `None`, false, false; serde `default` with the library view's lenient field loading)
  - `impl WindowView { pub fn repaired(self) -> WindowView }` (a rect that is not usable becomes `None`, as `LibraryView::repaired`)
  - `pub enum WindowId { MusicFill, Automation }` (`Copy`, `Eq`, `Hash`, serde)
  - `pub struct Windows { pub music_fill: WindowView, pub automation: WindowView }` with `pub fn get(&self, id: WindowId) -> &WindowView` and `pub fn get_mut(&mut self, id: WindowId) -> &mut WindowView`
  - `pub fn lenient_windows(value: serde_json::Value) -> Option<Windows>`
  - `AppState::windows: Windows`
  - `Command::SetWindowView { window: WindowId, view: WindowView }` — stores `view.repaired()`.

- [ ] **Step 1: Write the failing model tests** in `windows.rs`: `set_window_view_stores_it` (open Music fill with rect `[10, 20, 900, 600]`, read it back); `a_rect_that_is_not_usable_is_dropped` (`[f32::NAN, 0, 900, 600]` and width `-5` both become `None`); `windows_default_closed` (`AppState::new` has both closed, no rect).
- [ ] **Step 2:** `cargo test -p fp-model --test it windows::` — FAIL (module missing).
- [ ] **Step 3:** Implement `windows.rs`, the field, the command and its reducer arm.
- [ ] **Step 4:** `cargo test -p fp-model --test it windows::` — PASS.
- [ ] **Step 5: Write the failing store tests** in `windows_store.rs`: `windows_round_trip` (save a state with Automation open at a rect, load it, equal); `an_unreadable_windows_record_loads_closed` (write `{"music_fill": 7}` under `windows`, load: default, a warning); `a_database_without_windows_loads_closed`.
- [ ] **Step 6:** `cargo test -p fp-store --test it windows_store::` — FAIL.
- [ ] **Step 7:** Implement `KV_WINDOWS` reading (lenient, warning as `read_library_view` does) and writing in both write paths (`write_kv` beside `KV_LIBRARY_VIEW` at the full save and at the incremental save when `windows` changed).
- [ ] **Step 8:** `cargo test -p fp-store --test it windows_store::` and `cargo test -p fp-model --test it` — PASS.
- [ ] **Step 9: Commit** `feat(model): save the floating windows' place with the session`.

### Task 2: Duplicate rotation

**Files:**
- Modify: `crates/fp-model/src/command.rs`, `crates/fp-model/src/reducer.rs`, `crates/fp-model/src/rotation.rs`
- Test: `crates/fp-model/tests/it/rotations.rs`

**Interfaces:**
- Produces: `Command::DuplicateRotation { rotation: RotationId, name: String }` — a copy of the rotation's steps under `name` (trimmed, refused empty as `create`), with a new id, inserted right after the source; the default does not change. Refused with `UnknownRotation` for an unknown id. (Mirrors `DuplicateTemplate`; the UI builds the name from `rotation-copy-name = { $name } (copy)`. Ruling: no numbering on a repeated name, as templates.)

- [ ] **Step 1: Failing tests** `duplicate_rotation_copies_its_steps_after_it` (list `[A, B]`, duplicate A as "A (copy)": names `["A", "A (copy)", "B"]`, same steps, new id, default unchanged) and `duplicating_an_unknown_rotation_is_refused`.
- [ ] **Step 2:** `cargo test -p fp-model --test it rotations::duplicat` — FAIL.
- [ ] **Step 3:** Implement `rotation::duplicate(state, id, name) -> Result<(), ModelError>`.
- [ ] **Step 4:** Same command — PASS.
- [ ] **Step 5: Commit** `feat(model): duplicate a rotation`.

### Task 3: The shared window frame; the library window on it

**Files:**
- Create: `crates/fp-app/src/ui/window_frame.rs`
- Modify: `crates/fp-app/src/ui/library/mod.rs` (draws through the frame; keeps its splitter, preview bar, tree and table), `crates/fp-app/src/ui/library/state.rs` (`Grip`, `LiveRect` move to the frame), `crates/fp-app/src/ui/mod.rs`
- Test: unit tests in `window_frame.rs` (moved from `library` for `clamp_rect`, `dragged_rect`), existing `crates/fp-app/tests/it/library_window.rs` unchanged

**Interfaces:**
- Produces (in `ui::window_frame`):
  - `pub(crate) struct FrameSpec<'a> { pub id: &'a str, pub title: &'a str, pub min_size: Vec2, pub default_size: Option<Vec2> /* None: 70 % of the area, the library's */, pub keys: FrameKeys }` where `FrameKeys { close, maximise, restore, minimise, expand: &'static str }` are Fluent keys (the library passes its `library-window-*` keys).
  - `pub(crate) struct FrameState { live: Option<LiveRect>, pending: Option<(Rect, WindowView)> }` (`Default`), kept by each window in `ViewState`.
  - `pub(crate) struct FrameOutput { pub send: Option<WindowView>, pub rect: Option<Rect>, pub layer: Option<egui::LayerId> }`
  - `pub(crate) fn show(ctx: &egui::Context, scene: &Scene<'_>, state: &mut FrameState, saved: &WindowView, area: Rect, spec: &FrameSpec<'_>, body: impl FnOnce(&mut Ui, Rect)) -> FrameOutput` — draws the title bar (drag moves, buttons as the library's today), the edge and corner grips, clamps to `area`, calls `body` with the body rect unless minimised, and returns at most one view to send (a finished drag, a button). The caller sends it (`SetLibraryView` for the library, `SetWindowView` for the others).
  - `pub(crate) fn bring_to_front(ctx: &egui::Context, id: &str)` — moves the window's layer to the top (egui `memory_mut(|m| m.areas_mut().move_to_top(layer))`).
  - `LibraryView` gets `pub fn window(&self) -> WindowView` and `pub fn with_window(self, w: WindowView) -> LibraryView` in `fp-model` (four fields copied).

- [ ] **Step 1:** Move `clamp_rect`, `dragged_rect`, `default_rect` and their unit tests to `window_frame.rs` (parameterised by `min_size`); run `cargo test -p fp-app --lib window_frame` — PASS (pure move).
- [ ] **Step 2:** Implement `show` from `library::draw`, `title_bar`, `edges` and `grip_drag`; make the library call it. The library's `pending_rect` becomes the frame's `pending`; its `pending_tree` stays in `LibraryUi`.
- [ ] **Step 3:** `cargo test -p fp-app --test it library_` — every existing test PASSES unchanged.
- [ ] **Step 4: Commit** `refactor(ui): draw the library window through a shared window frame`.

### Task 4: Music fill window

**Files:**
- Create: `crates/fp-app/src/ui/music_fill_window.rs`
- Modify: `crates/fp-app/src/ui/app.rs` (`ViewState::music_fill_window: MusicFillUi`, drawn after the library window, before dialogs), `crates/fp-app/src/ui/settings/automation.rs` (rotations and rules code moves out; only what Task 7 removes is left)
- Test: `crates/fp-app/tests/it/music_fill_window.rs` (new); `rotation_editor_ui.rs` moved onto the window

**Interfaces:**
- Consumes: Task 1 (`WindowId::MusicFill`, `SetWindowView`), Task 2 (`DuplicateRotation`), Task 3 (`window_frame::show`).
- Produces:
  - `pub(crate) struct MusicFillUi { frame: FrameState, tab: MusicFillTab, search: String, selected: Option<RotationId>, name: Option<(RotationId, String)> }`, `enum MusicFillTab { Rotations, Rules }`
  - `pub(crate) fn open(scene: &Scene<'_>, view_state: &mut ViewState)` — sends `SetWindowView` open and un-minimised, and brings it to the front.
  - `pub(crate) fn draw(ctx: &egui::Context, scene: &Scene<'_>, view_state: &mut ViewState)`
  - Test hook `AppUi::open_music_fill_window()` (behind `test-hooks`, as `open_plan_window` was).
- MW2 list: rows filtered by `fp_model::library_search::fold(name).contains(fold(search))`; default marked with a star glyph and the label suffix from `music-fill-default`; the playing rotation (`state.filler.rotation` or the default) with `music-fill-playing`. Buttons: `music-fill-new`, `music-fill-duplicate`, `music-fill-make-default`, `music-fill-delete`. Editor: the existing `name_row` and `steps` bodies, moved.
- MW4 Rules tab: the existing `rules` body, plus Restore defaults sending `Command::RestoreDefaults(SettingsSection::Automation)` after the same confirmation Settings uses (`settings-restore-*` keys).

- [ ] **Step 1: Failing kittests** in `music_fill_window.rs`:
  - `opens_on_the_default_rotation` (hook opens it: the default's name is in the Name field).
  - `search_filters_the_list_and_keeps_the_selection` (rotations "Hits", "Gold", "Night"; select Gold, type "hi": Hits listed, Gold not listed, Gold's editor still shown; clear: Gold listed).
  - `duplicate_sends_the_copy_name` (select Hits, click Duplicate: `DuplicateRotation { rotation: hits, name: "Hits (copy)" }`).
  - `the_selected_rotation_deleted_elsewhere_selects_the_default` (apply `DeleteRotation(gold)` on the fake state while Gold is selected: the default's editor is shown).
  - `rules_restore_defaults_asks_then_sends`.
  - `dragging_the_title_bar_sends_one_window_view` (one `SetWindowView { window: MusicFill, .. }` with the moved rect).
  - `a_saved_rect_off_screen_opens_inside` (saved `[5000, 5000, 900, 600]` on a 1400×900 harness: the Close button is on screen).
  - `an_open_window_in_the_saved_state_is_drawn_at_start` (PS2: a state with `windows.music_fill.open` shows the window on the first frame, and nothing is sent).
- [ ] **Step 2:** `cargo test -p fp-app --test it music_fill_window::` — FAIL.
- [ ] **Step 3:** Implement the window; move `rotation_editor_ui.rs`'s opening helper onto the hook (its assertions stay).
- [ ] **Step 4:** `cargo test -p fp-app --test it music_fill_window:: rotation_editor_ui::` (two runs) — PASS.
- [ ] **Step 5: Commit** `feat(ui): a Music fill window with the rotations and the rules`.

### Task 5: Automation window

**Files:**
- Create: `crates/fp-app/src/ui/automation_window.rs`
- Delete: `crates/fp-app/src/ui/plan_window.rs`, `crates/fp-app/src/ui/settings/plans.rs` (its pieces move)
- Modify: `crates/fp-app/src/ui/app.rs` (`ViewState::automation_window: AutomationUi`; `plan_window`, `plan_requested` and `open_plan_window` go), `crates/fp-app/src/ui/schedule.rs` (the plan table and footer are reused as they are: `log_table(.., template, false)`, `plan_footer(..)`; `log_selection.log == false` now means "the Automation window's plan")
- Test: `crates/fp-app/tests/it/automation_window.rs` (new); `plan_window_ui.rs` and `settings_plans_ui.rs` move into it (same assertions, opened through the new hook)

**Interfaces:**
- Consumes: Tasks 1 and 3.
- Produces:
  - `pub(crate) struct AutomationUi { frame: FrameState, tab: AutomationTab, search: String, template: Option<TemplateId>, name_draft: Option<(TemplateId, String)>, date: Option<NaiveDate>, month: Option<NaiveDate> }`, `enum AutomationTab { Templates, WeekAndDays }`
  - `pub(crate) fn open(scene: &Scene<'_>, view_state: &mut ViewState)` and `pub(crate) fn open_template(scene: &Scene<'_>, view_state: &mut ViewState, template: TemplateId)` (Templates tab, search cleared, template selected — AW4)
  - `pub(crate) fn draw(ctx: &egui::Context, scene: &Scene<'_>, view_state: &mut ViewState)`
  - Test hooks `AppUi::open_automation_window()` and `AppUi::open_automation_template(TemplateId)`.
- AW3: today and past dates draw the plan with editing off (the same `log_table` with the row menus, drag and drop and the footer disabled) and, for today, the note `automation-today-in-log`; the date's template combo is disabled for them.
- AW5: a selected template that no longer exists selects the next one in list order (else the previous, else none: the empty state `automation-no-templates` with New template).

- [ ] **Step 1: Failing kittests** in `automation_window.rs`:
  - `selecting_a_template_shows_its_plan_beside_the_list` (Base and Weekend; click Weekend: Weekend's block times listed, Base's not).
  - `adding_a_track_edits_the_selected_template` (the footer's + Track… on Weekend sends `EditPlan { target: Template(weekend), .. }`).
  - `search_filters_the_templates_and_keeps_the_selection`.
  - `today_is_read_only_with_the_note` (Week and days, today chosen: the note "Today is edited in the Log." shown, + Track… disabled).
  - `a_future_date_is_edited_in_place` (tomorrow: + Track… sends `EditPlan { target: Date(tomorrow), .. }`).
  - `the_selected_template_deleted_elsewhere_selects_the_next`.
  - `open_template_selects_it_and_clears_the_search`.
- [ ] **Step 2:** `cargo test -p fp-app --test it automation_window::` — FAIL.
- [ ] **Step 3:** Implement; move the template popup's and Settings plans' tests here, opened through the hooks.
- [ ] **Step 4:** `cargo test -p fp-app --test it automation_window:: schedule_ui::` — PASS.
- [ ] **Step 5: Commit** `feat(ui): an Automation window with the templates edited in place`.

### Task 6: Shortcut actions

**Files:**
- Modify: `crates/fp-model/src/shortcuts.rs` (`ShortcutAction::MusicFillWindow`, `ShortcutAction::AutomationWindow`; `position()` → `None`; not in `default_shortcuts`), `crates/fp-app/src/ui/settings/keys.rs` (listed, labels `shortcut-music-fill-window`, `shortcut-automation-window`), `crates/fp-app/src/ui/app.rs` (handled in the UI, not through `shortcut_command`, which returns `None` for them)
- Test: `crates/fp-model/tests/it/shortcuts.rs`, `crates/fp-app/tests/it/automation_window.rs`, `music_fill_window.rs`

**Interfaces:**
- Consumes: `music_fill_window::open`, `automation_window::open`, `window_frame::bring_to_front`.
- Produces: `pub(crate) fn toggle_window(scene: &Scene<'_>, view_state: &mut ViewState, window: WindowId)` in `app.rs`: when the window is open, not minimised and its layer is on top, closes it; otherwise opens it, un-minimises it and brings it to the front (OW5). Ignored while a modal (Settings, a dialog) is open.

- [ ] **Step 1: Failing tests:** model `window_actions_have_no_default_key`; kittests `the_shortcut_opens_then_closes_the_music_fill_window` (bind Ctrl+M in the state's config; press twice: one `SetWindowView` open, then one closed) and `the_shortcut_does_nothing_while_settings_is_open`.
- [ ] **Step 2:** Run them — FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run them — PASS.
- [ ] **Step 5: Commit** `feat(ui): shortcuts that open the Music fill and Automation windows`.

### Task 7: Entry points; Settings → Automation removed

**Files:**
- Modify: `crates/fp-app/src/ui/panels.rs` (`header_buttons` gets the gear for the Log and Music fill columns; `header_menu` gets the entry; a new `tile_menu` on the Log and Music fill tiles), `crates/fp-app/src/ui/player.rs` (passes whether the column is the schedule or the filler), `crates/fp-app/src/ui/schedule.rs` (`block_actions`: *Edit template…* when `origin != BlockOrigin::DateOnly`, opening `automation_window::open_template` with `state.schedule.template_for(date)`), `crates/fp-app/src/ui/settings.rs` (`Section::Automation`, its nav entry and `restorable` arm removed; `settings/automation.rs` deleted), `scripts/site/screenshots.sh` (the Settings loop loses `automation`; the Automation and Music fill windows are captured instead of `settings-automation.png`, `settings-plans.png` and `template-popup.png`)
- Test: `crates/fp-app/tests/it/automation_window.rs`, `music_fill_window.rs`, `settings_layout.rs` (`SECTIONS` loses "Automation")

**Interfaces:**
- Consumes: Tasks 4–6.
- Produces: header gear `widgets::tile` with label and tooltip `music-fill-settings` ("Music fill settings…") / `automation-settings` ("Automation settings…"), `icon::GEAR_SIX`, left of Hide and Maximize, absent on a phone; the same labels in the header menu (above Maximize) and in the tile's context menu; block header menu item `log-edit-template` ("Edit template…").

- [ ] **Step 1: Failing kittests:**
  - `the_gear_in_the_music_fill_header_opens_its_window` and the same for the Log.
  - `the_panel_menu_opens_the_window`.
  - `the_tile_menu_opens_the_window_while_the_panel_is_hidden`.
  - `edit_template_on_a_block_header_opens_its_template` (block from Base: the window opens with Base selected).
  - `a_date_only_block_has_no_edit_template`.
  - `settings_has_no_automation_section` (and `settings_layout::SECTIONS` updated).
- [ ] **Step 2:** Run them — FAIL.
- [ ] **Step 3:** Implement; remove the Settings section and the files it leaves unused.
- [ ] **Step 4:** `cargo fmt --all && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` — PASS.
- [ ] **Step 5:** Run `scripts/site/screenshots.sh --out <scratch>`; check the new window captures and that every other capture is unchanged in position; copy the new images into `docs/images/guide`.
- [ ] **Step 6: Commit** `feat(ui): open the windows from their panels; drop Settings → Automation`.

### Task 8: Documentation and strings

**Files:**
- Modify: `docs/user/automation.md`, `docs/user/settings.md`, `docs/user/layout.md`, `docs/user/keyboard.md`, `docs/technical/ui.md`, `docs/technical/persistence.md`, `docs/superpowers/specs/2026-11-11-automation-design.md` and `2026-11-13-automation-rework-design.md` (a line pointing to the new spec where they name Settings → Automation or the popup), every `crates/fp-app/locales/*/main.ftl` (keys added in Tasks 4–7, removed keys of Settings → Automation and `plan-window-*` deleted everywhere)
- Test: `cargo test -p fp-app --test it i18n::`, `scripts/site/check-links.sh` after `scripts/site/build.sh`

- [ ] **Step 1:** Update the docs to the spec's behaviour (each window, the entry points, today read-only, the shortcuts).
- [ ] **Step 2:** Run the `docs-sync-checker` agent on the branch; fix what it reports.
- [ ] **Step 3:** `cargo test -p fp-app --test it i18n::` and the site link check — PASS.
- [ ] **Step 4: Commit** `docs: the Music fill and Automation windows`.
