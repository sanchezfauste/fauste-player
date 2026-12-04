# Automation

The design is the [automation spec](../superpowers/specs/2026-11-11-automation-design.md)
(rules `AU<n>`). This page describes what is implemented so far: the music
filler's selection rules and player, the schedule's data model, running
the schedule and its as-run log, pure functions in `fp-model`. The
Log column and the Music fill and Automation windows are described in
[ui](ui.md).

## Time and randomness (`wall_time.rs`)

The model never reads the clock. `AppState::wall_now` (a `WallTime`: UTC
Unix milliseconds) is set by the conductor at the start of every tick, and
by tests directly, so every rule that depends on the time is a pure
function of the state. `AppState::rng` is a `SplitMix64` the conductor seeds
from the clock when it starts; tests seed it with a fixed value. Both are
runtime only.

## Rotations (`rotation.rs`)

A `Rotation` has a name and an ordered list of `RotationStep`s. A step
names its `StepSource` and a count range `min..=max` (`min` in
`STEP_MIN_RANGE`, 0–99; `max` in `STEP_MAX_RANGE`, 1–99; `min <= max`;
the database loader clamps into them with a warning); a rotation needs at least one
step (a damaged database may still hold one without, and the walk then
falls back on the default):

- `StepSource::Category(id)`: the category with all its subcategories;
- `StepSource::Kind(kind)`: every track of that kind.

`Rotations` keeps them in display order with the default rotation (AU4).
The first rotation created becomes the default; deleting the default makes
the first remaining one the default; the last rotation cannot be deleted.
At every start the app calls `rotation::ensure_default`, which creates
"Music" (one step, all music, 1–1) when there is no rotation at all. A step
on a deleted category stays stored; in its turn selection plays a
stand-in (`rotation_cursor::stand_in`, below).

The walk (`rotation_cursor.rs`) draws a step's count each time it comes
up; a draw of 0 passes the step over. `walk` goes over the steps at most
twice from the cursor: in the second pass every draw is at least 1, so a
pass where all steps drew 0 still plays the rotation instead of falling
back on the default.

Commands: `CreateRotation`, `UpdateRotation`, `DeleteRotation`,
`SetDefaultRotation`.

## Air times (`air_times.rs`)

`AppState::air_times` holds, per track, when it last started on air
(AU35): `advance_to` (any player's Main) and `cart_rules::fire` (the
cartwall's Main) record `wall_now`. Pre-listen never does. A record replaces the stored
time: the latest airing is the truth, even when the clock went back. The
conductor brings every time after the clock back to it when it starts and
whenever the clock goes back (`AirTimes::clamp_future`, with a log line),
so a stamp left by a clock that was ahead never holds a track or an artist
back for as long as the clock was wrong. Loading keeps the later of two
times for a track. A track removed from the
library loses its time; a duplicate merged into another hands its time to
the survivor. There is one time per track, so the map never outgrows the
library.

## Selection (`selection.rs`)

`pick(state, source, at, planned, rng)` chooses the next track of a step
(AU31–AU34). `pool` is the source's playable tracks. `planned` lists tracks
already queued but not yet aired, with their expected start: they count as
aired then, so a look-ahead never queues two tracks that break the rules
between themselves. `last(t)` is the later of the air time and any planned
time.

- **Track separation (AU31).** A track that never aired is eligible.
  Otherwise it is eligible when `track_separation_mins` have passed since
  `last(t)`, **or** when at least `ceil(track_separation_percent × (pool − 1)
  / 100)` other tracks of the pool aired after it. A criterion set to 0 is
  off; with both off every track is eligible. A time in the future (the
  clock went back) has not "passed". With no other track in the pool, the
  percentage is met trivially.
- **Artist separation (AU32).** No track of the library whose artist
  (trimmed, lower-cased) equals the candidate's aired within
  `artist_separation_mins` before `at`. An empty artist is exempt.
- **Fair choice (AU33).** The eligible tracks are ordered by `last`
  (never aired first, then by id), and the pick is uniform among the first
  `PICK_SPREAD` (5).
- **Relaxing (AU34).** With no track meeting both rules, artist separation
  is dropped (`Relaxed::Artist`); with none meeting track separation
  either, the whole pool is used (`Relaxed::Track`), least recently aired
  first. An empty pool gives `None`.

The counts behind the percentage come from the pool's sorted air times
(a binary search), so one choice is O(n log n) in the pool's size.
`eligible` returns the tracks that meet both rules, in that order, for
tests.

## Walking a rotation (`rotation_cursor.rs`)

A `RotationCursor` (rotation, step, `left`, `fresh`) is where the filler
stands in its rotation; it is plain data, saved with the filler.
`next_track` moves it on and returns a `CursorPick`:

- a fresh cursor starts at step 0; when a step has played its count, the
  next step comes up (after the last, the first again), with a count drawn
  afresh in its `min..=max` (AU2);
- a step whose source yields nothing (a deleted or empty category, every
  file missing) is listed in `skipped_steps` for the caller's log and
  plays a stand-in in its turn (`stand_in`): the default rotation's next
  track on a cursor of its own (`used_default`), or any music for a step
  of the default rotation itself; only when that yields nothing too is the
  step skipped, so the other steps never play back to back in its place
  (a music step left empty would otherwise queue a station ID over and
  over); one call tries every step at most once;
- an unknown rotation, one without steps, or one whose steps all came up
  empty falls back on the default rotation through a cursor of its own, so
  the caller's cursor keeps its place (`used_default`, AU34). With nothing
  playable anywhere the result is `None`.

## The music fill (`filler.rs`)

The filler (AU27–AU29) is an ordinary `PlayerState`, kept **last** in
`AppState::players`, with a playlist of its own; `AppState::filler`
(`FillerState`) names both. Fades, segues, routes, preloading and the engine
are the players' own. `AppState::aux_players()` is every player but the
automation players (the filler and the schedule's): the player count, the numbered shortcuts and MIDI controls, the
saved player sessions, the remote API's and OSC's numbers and the phone
count and number only those (the remote API also lists the two automation
players, by role and without a number; see [remote API](remote-api.md)). Rules about sound (on air, playout, pre-listen) see the filler too.

`filler::settle` runs at the end of every command and engine event, before
`reconcile`:

- **trim:** the rows before the current one (or before the next, when
  stopped) beyond `automation.filler_played_kept` leave the list, through
  `take_out_entries`, so the list never grows;
- **ahead:** the rows from the player's next on, when next is after the
  row on air (the rows between will not play, and are not history
  either: they stay in the list); else the rows after the row on air
  (rework spec AR13). A filler with no next, playing or stopped, takes
  the first row the top-up adds as next;
- **top up:** while the rows ahead play for less than
  `automation.filler_lookahead_mins`, it asks the rotation cursor for the
  next track (`next_track`, with every row ahead passed as `planned` at its
  expected start) and appends it. The tracks the blocks of the window
  will play (track items, and the tracks chosen for category items;
  `automation::scheduled_until`) are passed as `planned` too, at their
  block's start, so the filler does not play a song or an artist a block
  plays soon after (only while automation runs, and not for a block
  passed over). A planned time after the pick counts within each rule's
  own separation: the track's time (the share of the pool has no meaning
  ahead) and the artist's. The list is built once per top-up, and only
  when a row is to be added. A row whose track has no known length
  counts `UNKNOWN_LENGTH_SECS` (180 s), and one settle adds at most
  `MAX_ADDED_PER_SETTLE` (50) rows. When nothing can be added and nothing is
  ahead, `starved` is set for the column's alert.

`FillerState::generated` holds the rows the filler added. A row the
operator inserts or moves is not in it, and `SetFillerRotation` replaces
only generated rows after the current one (keeping the next of a playing
filler, already loaded for the hand-over). A removed row was never aired,
so it does not count for separation. A stopped filler left with no next
takes the first row after the last one it aired (`filler::first_ahead`,
used by `reducer::fill_empty_next`): its aired rows are history and never
play again by order, even when a new rotation replaced every row queued
after them.

The filler's list is not an operator playlist. The reducer refuses with
`ModelError::FillerPlaylist`:
- renaming or deleting it;
- showing it on another player, or another list on the filler;
- a next for the filler from another list (top-up and trim count from
  where its next stands in its own list).

Deleting a playlist never leaves the operator without one of their own
(`LastPlaylist`) and never falls back to the filler's list. A lower
`limits.max_players` in `UpdateConfig` counts only the numbered players.
After `DeleteRotation` or `SetDefaultRotation`, `filler::retarget` moves a
filler whose rotation was deleted, or that follows the default, to the
default as `SetFillerRotation(None)` would. Settings → Playlists lists
the playlists without the filler's.

## The schedule model (`schedule.rs`, `local_time.rs`)

The schedule's data (AU5–AU14) lives in `AppState::schedule`, a `Schedule`
of three parts:

- **day templates** (`DayTemplate`): a name and `blocks`, kept in start
  order with no two at one start (`BlockTimeTaken`). A `Block` has a stable
  `BlockId`, a `TimeOfDay` (seconds after local midnight, `0..86 400`) and
  `items`;
- **the week plan** (`WeekPlan`): a template per weekday, Monday first. A
  template the week plan uses cannot be deleted (`TemplateInUse`), nor the
  last one (`LastTemplate`);
- **date plans** (`DatePlan`, one per `NaiveDate`): another template for the
  date (AU10) and `changes`, each a `DateChange`:
  - `Changed { block, own_time }`: a template block's content for that date.
    `own_time` is set when the date moved it; otherwise it follows the
    template block's start.
  - `Removed(id)`: the template block does not play that date.
  - `Added(block)`: a block of the date alone.

  A plan that no longer changes anything is removed.

An `Item` is a track, one track of a category, or a rotation, which must be
the block's last item (`check_items`, `RotationNotLast`).
`Item::is_time_critical` is AU7: an Hourly ID track, a category of Hourly ID
kind, or an item the operator marked.

The commands are:

- for templates: `CreateTemplate`, `DuplicateTemplate` (fresh block ids),
  `RenameTemplate`, `DeleteTemplate`, `AddBlock`, `UpdateBlock`,
  `RemoveBlock` and `SetWeekTemplate`;
- for dates: `SetDateTemplate`, `ChangeBlockOnDate`, `AddBlockOnDate`,
  `RemoveBlockOnDate` and `RevertBlockOnDate` ("back to the template").

The date commands name blocks of the date's computed day.

`Schedule::day(date)` computes a date (AU13) as a list of `DayBlock`s
(`origin`: `Template`, `Changed` or `DateOnly`):

1. It takes the template's blocks (`template_for`: the date's template if it
   still exists, else its weekday's).
2. It applies the changes. A `Changed` whose template block is gone (deleted,
   or the date switched template) becomes a `DateOnly` block at its own
   start.
3. It sorts by start. When two blocks share a start, the date's block wins
   over the template's; between two blocks of the same kind, the lower id
   wins.

Local time is passed in: `block_start(zone, date, start)` turns a block's
start into a `WallTime` through the `LocalZone` trait (implemented for
`chrono::Local` and `FixedOffset`; tests use their own zone). A time that
does not exist on the date (the spring change) gives `None`, and the block
is missed. A time that occurs twice (the autumn change) gives the first
occurrence (AU14).

`prune_dates(state, today)` deletes the date plans older than
`automation.overrides_keep_days` (AU38). The app calls it at start-up. The
store saves the schedule in schema 4 ([persistence](persistence.md)).

## Running the schedule (`automation.rs`)

`AppState::automation` (an `AutomationState`) runs the schedule (AU15–AU24,
AU40). The schedule plays through its own player and list, made by
`automation::ensure` like the filler's:

- **The players:** `players` holds the schedule's player just before the
  filler's, both last. `player_ids` shows the schedule first, then the
  Music fill column, then P1…. `is_automation` and `is_automation_playlist` keep
  both players and their lists out of the operator's lists and the player
  count (the remote API serves both players and the Music fill's list, not
  the Log's own list), and the reducer refuses edits to them with
  `FillerPlaylist`.
- **Local time:** the model never reads the clock. The conductor sets
  `local_now` (local date and time) next to `wall_now` on every tick, then
  calls `automation::tick`. Block starts are local date-times (a date and a
  `TimeOfDay`), compared with `local_now`. A block in the spring gap is
  never reached, so it is missed. In the autumn overlap a block plays once
  (AU14), because `started` keeps it from playing again.
- **Next** (`ItemRef`: a date, a block and an item index) follows the clock
  (`clock_next`): the first block of yesterday, today or tomorrow that has
  not started and starts after `local_now − automation.late_tolerance_secs`.
  The operator may set it by hand (`SetScheduleNext`), and every stop
  pins it on the row below (`pin_next_after_stop`, rework AR10); a pinned
  next stays until Start or `ClearScheduleNext` (a pause's pin of the
  clock's next also ends with the Play that resumes, `paused_next`). `settle_next` runs after
  every step.
- **Missed blocks:** a block whose start passes since the last look (`seen`)
  is marked missed in `missed` when automation is stopped (or paused),
  between blocks,
  or while a block chosen away from its time plays. A start that passes
  while a block plays in order waits for it (AU21).
- **Start** (`StartAutomation`): a next set by hand plays at once, with the
  filler fading out. A next from the clock plays at its block's start, with
  the filler until then.
- **Loading a block:** `load_block` puts the block's items into the
  schedule's list:
  - a track item becomes its track;
  - a category item becomes a track picked by the §6 rules;
  - a rotation item ends the rows, and the filler plays it after the block;
  - an item with nothing playable, or a hard-start item already past
    the late tolerance, is missed.

  The rows play in order with the player's crossfades and segues (AU18).
- **Each tick** (`drive`):
  - **A block ends** when its player is idle. The filler takes the block's
    rotation or the default (AU20). If the block played in order, the
    earliest block that came due meanwhile plays now (AU21). Otherwise next
    from the clock plays at its time. A row of the block that never aired
    because its file could not be read (a failed preload marks the track
    unreadable and the player skips it) is missed (AU23), so the as-run
    log records it.
  - **The hand-over (AU24):** `automation.block_fade_ms` before a block, the
    filler fades out (`reducer::fade_stop_over`), and `handing_over` keeps
    it from restarting. At the start the block plays. The fit makes the
    last song last until the block's start, so the fade ends it; if a
    song still reaches its own end during the fade (a length that was
    wrong), the block starts then, at most `block_fade_ms` early, rather
    than leave silence until its start.
    Before automation starts a stopped filler (`play_filler`), the rows it
    generated while no block was coming are chosen again for the gap
    (`filler::requeue`), so the first songs fit too.
  - **A late hard-start item (AU22):** a next row that is hard-start
    and would start beyond the block's start plus the tolerance is taken
    out and missed. When it would start is estimated from when the row on
    air started (`row_since`) and its length.
  - **A next set by hand between blocks** follows the filler song on air.
    Nothing is cut.
- **Clock jumps (AU40):** a step of `local_now` back, or forward by more
  than `CLOCK_JUMP_SECS` (60), recomputes next before anything plays.
  Blocks jumped over are missed, and blocks already started never play
  again.
- **The filler's look-ahead (AU27):** while automation runs between blocks,
  `coming_start` limits it to the start of the filler's fade before the
  coming block, and generated rows that would start after the fade leave
  the list.
- **No fragments (AU25):** see "Fitting the last songs" below.
- **Stop after current** (`StopAutomationAfterCurrent`) turns on the
  Log's Stop at end (`stop_at_end`, see "The Log's transport"): what is
  on air ends, then automation stops. Nothing then plays by itself.

The hand-over is exact to one conductor tick (`tuning.conductor_tick_ms`),
not to the sample, as the spec's AU24 accepts. `AutomationSession` (the `kv`
value `automation`) keeps the schedule's player and list ids across a
restart. Automation always comes back stopped; a filler song restored
paused goes on with the `start` that Play on the Log runs.

### The Log's transport (rework spec §4–§5)

The reducer sends the player commands aimed at the Log
(`AppState::is_schedule`) to `automation.rs` instead of the plain player
handling: `Play` → `log_play` (resume a paused Log row, or the filler's
song the Log paused, `paused_fill`; a row on air goes to next as on a
player; a Log in SINGLE plays next at once with `single_play`, a music
fill row starting the filler alone; else `start`), `Pause` → `log_pause`,
`Stop` / `FadeStop` → `log_stop`, `Previous` → nothing;
`ToggleStopAfterCurrent` / `SetStopAfterCurrent` → `toggle_stop_at_end`.
`log_play` does nothing while the Log's player fades out (`fade_stopping`)
with automation stopped, as on a player. `log_pause` and `filler_pause`
pin next (`next_by_hand`, AR10); a next the clock had chosen is noted in
`paused_next`, and the `log_play` that resumes gives it back to the clock
if it is still next (AR9), so the next block keeps its time. `Play` on the filler goes to
`filler_play` (it clears `paused_fill` while automation is stopped: the
song plays on its own), `Pause` to `filler_pause`. `availability` has its own
rules for the Log (`log_availability`).

- `stop_at_end` (the Log's Stop at end) puts `stop_after_current` on the
  Log's row on air, or on the filler's song while the fill is current
  (`fill_is_current`); `play_schedule` moves it to a block's first row
  when the block comes first. When the Log's row or the filler's song
  ends under it, `halt` stops automation. `StopAutomationAfterCurrent`
  turns it on.
- `halt` (and `log_stop`) pin next with `pin_next_after_stop`: the Log's
  loaded next row, else `row_below(last_on_air)`, else the next it had,
  with `next_by_hand` set, so `settle_next` keeps it while stopped (AR10).
  Stopped during the music fill (no block on air) with a next the clock
  chose, next is not pinned: it follows the clock as at start-up, so Play
  plays music again and the coming block keeps its time (AR4).
  At start-up next comes from the clock (AR12).
- `fill_on_air`, kept by `note_fill` after each tick and start, tells the
  operator's stop of the filler (it stops with no `handing_over` or
  `filler_held` pending) from a hand-over: `drive` then halts (AR7).
- A Log in `PlayMode::Single` halts when its row ends (`drive`); `restore`
  keeps the saved mode.

## Editing the Log, a template or a date (`log_edit.rs`)

`Command::EditPlan { target: EditTarget, edit: LogEdit }` (rework
AR17–AR22). `EditTarget::Date(date)` is the Log (live) or a date's plan in the Automation window;
`EditTarget::Template(id)` is a template's plan in the Automation window: its edits go through
`update_block`, `add_block` and `remove_block`, are never locked and never
reload the Log (a template reaches a date through `Schedule::day`, AU12).
An edit to the template's block on air, while its date follows the
template for it, first stores that block as it is as a change of the date
(`keep_on_air_as_loaded`), so the Log's rows, read by index, still match
what plays; `Revert` has no meaning there
(`UnknownBlock`). The edits: `Insert`
(before an index; past a final rotation item it goes before it; a
rotation item replaces the block's), `Remove`, `Move`, `SetHardStart`,
`AddBlock`, `MoveBlock`, `RemoveBlock`, `Revert`. Every edit is a date
change through `change_block_on_date` and its siblings. `is_locked` (dates):
a past date (`PastDate`), a block that already played, or, in the block
on air, the row on air and those before it (`LogRowLocked`). An edit to
the block on air calls `automation::reload_after`, which loads the
block again from the row after the one on air, by hand (so no hard-start
item turns late), keeping next, a hand-over or hold, the missed marks and
how the block was reached. `AutomationState::chosen` keeps the track
chosen for each category item (yesterday on): reused when the block is
loaded (again) while `still_fits` (playable and still in the category's
subtree), and shown after it played. `choose_ahead`, run by
`reducer::settle_all` after `settle_next`, chooses it as soon as the item
is next or after next in a block not yet loaded, so the Log shows what
will play; the items whose category has nothing to play go into
`nothing_to_play`, and a next set by hand that would load nothing
(`plays_nothing`) does not hold the filler. After a date edit `log_edit::keep_chosen` moves each
chosen track of the touched blocks with its own item (`log_edit::moved_to`
maps each old position to the new one for the edit: an insert shifts the
items after it, a remove drops its item, a move takes the item out and
puts it back, a revert drops the block's); a removed item's track leaves
with it.

`schedule_view` gives each item row its planned start (`starts_at`: the
block's start plus the known lengths before it), the track it plays
(`track`: a category item's chosen track, from `chosen` and `rows`),
`nothing_to_play`, `late` (AR11) and each block row its `total_secs` and
`overrun_secs` (known lengths only; the library-wide category lengths are
too costly per frame). `fill_item` is the rotation item whose music is
on air, shown `OnAir` while `fill_is_current`.

`automation::plan_view(state, target)` gives the same rows for one
template (its blocks by start, dated today, origin `Template`) or one date
(`day_starts`). Today's rows are `schedule_view`'s for today, statuses
included; a template's and any other date's are all `Coming`, with
nothing next or late (the Automation window's plan never plays).

`log_edit::apply` restores the schedule when an edit is refused
(`Command` contract: on `Err` the state is unchanged), since a move
between blocks or a template edit with AR22b's `keep_on_air_as_loaded`
stores more than one block. `LogEdit::InsertPaths` (files dropped from
the system, AR17) is checked against the block and its lock first, then
each path becomes a library track (`library_rules::track_for_path`) and
the edit goes on as an `Insert`, so a refused drop adds nothing to the
library.

`log_edit::landing(items, index, adding)` says where the last of the
inserted items lands (as `Insert` places them), so the interface selects
the row it just added (AR19c). In `fp-app`, `ViewState::log_selection`
is the row selected on the Log or in the Automation window (`schedule::LogSelection`:
the list, the target, the block and the item, or `None` for the
header); `schedule::selected_place` turns it into where the footer's Add
goes (below the row, a header's block at its start) when that place is
not locked, else Add goes to the end of next's block (the Automation window's plan: its last
block not played). `schedule::insert_at` sends the `Insert` (Add and a
library drop) and selects the landing row; `ViewState::log_reveal`
scrolls it into view once the list shows it.

## Editing helpers (`schedule.rs`)

`schedule::overrun_secs(state, items, start, next_start)` is AU37's figure:
the items' known lengths (a track's play range, a category's shortest
playable track, a rotation nothing) against the time to `next_start`
(midnight when `None`, the next day's when not after `start`); `Some` only
when positive. `schedule::with_tracks(items, tracks)` adds track items
before a final rotation item, else at the end.

## The Log column's rows (`schedule_view`)

`automation::schedule_view(state)` lists what the Log column draws
(§8.1): yesterday's last block, today's blocks and tomorrow's first, in
time order, widened to keep a block on air from yesterday (an overrun past
midnight) and the next item's block, with every block between. Each is a
`ScheduleRow::Block` (date, start, `BlockOrigin`, status, `total_secs`,
`overrun_secs`, `count`) followed by its `ScheduleRow::Item`s (`ItemRef`,
the item, its length when known, hard-start, status, `starts_at`, `track`,
`late`; see "Editing the Log live"). The next shown is `AutomationState::next`, except
while a block plays in order: then the block that came due meanwhile
(`overdue_after`), which is what will play (AU21). A `RowStatus` is
`OnAir` for the item of the schedule player's current row (or the music
fill row, `fill_item` or the last started block's rotation item, while
`fill_is_current`), `Next`, then
`Missed` when in `missed`, `Aired` for the items before the one on air and
for a started block no longer on air, else `Coming`. A block is `OnAir`,
`Next` (next is in it), `Missed` (all its items), `Aired` (started) or
`Coming`.

`load_block` keeps `missed` true to AU23: the rows of the block on air
that a next set by hand drops, and the items before the first of a block
played from its middle that never started, are missed; an item it queues
is no longer missed (a missed item played by hand).

## Fitting the last songs (AU25)

Before a block, the filler chooses its last songs by length so that the
song faded at the hand-over is still on air at the block's start and
loses at most `automation.max_fade_cut_secs` after it, and no song starts
that would play less than `automation.min_song_play_secs` before the
block. It is a greedy fit of
known lengths, a classic method.

- **The timeline** (`filler::starts_ahead`): `FillerState::current_since`
  notes when the model first saw the filler's row on air. Each row's lead
  (`filler::lead_secs`, from `selection::timing`) runs to its segue point
  when `players.auto_segue` is on and the track has one inside its play
  range, as the player's own plan; otherwise to its end. The first row
  ahead starts when the row on air reaches its lead, and each next one a
  lead later. While a block is coming, the top-up and the drop of rows
  beyond the block both use this timeline: no row starts after the start
  of the fade (`block_fade_ms` before the block). A row still audible at
  the block's start is the last: nothing is queued after it (even a
  loaded next leaves when the row on air is that row), so the player
  plays it through the fade instead of segueing into a song that would be
  cut at once. A song that ended inside the fade would leave the block to
  start early, so it does not count as the last.
- **The choice** (`selection::pick_fitted` with a `Fit`: the gap from the
  row's start to the block's start, the cut, the minimum). Each track of known
  length falls in a class, best first:
  - *ends*: it is at least as long as the gap, the cut is within the
    limit, and the gap is at least the minimum (a track as long as the
    gap that fails this has no class);
  - *room*: it is shorter than the gap, its lead leaves at least the
    minimum, and
    some track of the pool could close what is left (or enough is left
    for more);
  - *loose room*: it is shorter than the gap and its lead leaves at least
    the minimum.

  The fit and the separation rules both, whenever possible: *ends* and
  *room* with both separation rules, then with the track rule alone; then
  *loose room* the same way; then every class with the separation
  relaxed. The minimum a song leaves before the block is never below the
  fade (`fit_for`), or the next song could not start before the fade and
  the block would start early. When no track
  fits, the one that cuts least wins (then the one that leaves least, then
  the least recently aired) among the tracks of known length both
  separation rules allow, else the track rule alone, else any; then the
  same among tracks of unknown length; `Picked::unfitted` says so, and
  `FillerState::unfitted` counts it; the conductor logs a line when that
  count grows. A queue that fitted can still be cut more at the
  hand-over when the music ran late (the timeline expects each song to
  last its length; a stalling output, a seek or a wrong length makes it
  longer): as the conductor runs the automation's fade of the filler, it
  passes the engine's real position in the song to
  `filler::hand_over_cut`, which returns what is left after the fade when
  that is beyond `max_fade_cut_secs` (a `HandOverCut`), and logs it: a
  warning, or an information line when the row on air was taken because
  none fitted (`FillerState::unfitted_rows`, runtime only, kept to the
  generated rows), since that cut was planned. Far
  from the block (a gap of at least twice the pool's longest track plus
  the minimum) every known track leaves room, and the
  choice is the ordinary `pick`, so tracks of unknown length still play
  then.
- **Pauses** move the timeline: `FillerState::paused_since` notes when the
  song on air was paused, and when it plays on, `current_since` moves on
  by the pause's length, so every row ahead starts that much later.
- **The refit** (`filler::refit`): segues, pauses and edits make the queue
  drift. Once per song on air (`FillerState::fitted_for`), and again as
  soon as a paused song plays on, the generated rows from the loaded next
  on are checked against the timeline; the first that no longer fits
  (`selection::fits`) leaves with every generated row after it and the
  generated row just before it (that one often left the gap nothing
  closes), and the top-up chooses again. The current row and the
  operator's rows are never touched, nor a next the operator set or one
  that starts in less than `NEXT_REFIT_LEAD_SECS` (20 s, so the engine
  prepares the new one in time).

## The as-run log (`as_run.rs`)

`AppState::as_run` (an `AsRunLog`) records what aired and what was missed
(AU36). `reducer::settle_all` ends with `as_run::record`, which compares
what the two automation players have on air (playing or paused: a pause
and its resume are one airing) and the
`missed` set with what it saw last:

- a new row on air on the schedule's player that maps to an `ItemRef`
  is an `Aired` entry from the `Schedule`, with the block's start and the
  local time it started;
- a new row on air on the filler's player is an `Aired` entry from the
  `Filler`, with no scheduled time;
- each item newly in `missed` is a `Missed` entry, with no start.

What a restart restores paused aired before it: `AppState::restore` ends
with `as_run::prime`, which takes the two players' restored rows as
already seen, so the first look records nothing for them. Then the
start-up hands the saved entries of yesterday and today to
`as_run::restore` (`Store::restore_as_run`): they are served again, and
they rebuild `started` (a block with an item that aired) and `missed`
(an item missed and not aired after), so the Log shows what aired and
what was missed before the restart. `seen_missed` takes the rebuilt
`missed`, so nothing is recorded twice.

A missed item played by hand later has both entries. Each entry takes the
next sequence number, which only grows (`resume_at` never goes back), so
the store appends exactly what it has not saved, whatever the clock did.
The model keeps only yesterday's and today's entries; the store keeps
`automation.as_run_keep_days` (AU38; see [persistence](persistence.md)).
Viewing the log beyond the Log column and exporting it are non-goals.

AU39's long-run test (`fp-store/tests/it/automation_long_run.rs`) runs
thirty simulated days with a week plan, a date override, the filler and a
save every hour, through the model and the store with a small fake engine,
and checks that the lists, marks, in-memory log and `as_run` table stay
bounded and that every block started on time. It also restarts the store
half way, checks that the database holds exactly the logged entries since
the cutoff (each sequence once), that the filler played every day, and
that the `entries` and `air_times` tables stay bounded.

