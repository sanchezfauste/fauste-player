# Automation on the remote API and OSC — Design Spec

Status: draft for the maintainer's approval, 2026-12-02. Extends the [remote control spec](2026-10-01-remote-control-design.md)
(rules R*, §3–§5) and lifts the non-goal "remote API and MIDI commands for
automation" of the [automation spec](2026-11-11-automation-design.md) and
the [automation rework spec](2026-11-13-automation-rework-design.md) (AR*).
Rules here are numbered **RA1…**.

## 1. Intent

The maintainer wants to run automation from a distance the same way the
players are run today: a person operating the station remotely (a web
panel, a button box), and an agent driving and checking a long on-air run
without the screen. Today the API hides the Log and Music fill players,
their lists and their rows (`is_automation` answers 404), so automation can
only be started and watched on the desktop.

The rework's principle carries over: **the Log and Music fill columns are
players**. Whatever has a player equivalent is reached exactly as a
player's; only what has none (blocks and their times, the Log's next item,
the fill rotation, the as-run log, live edits of the day's Log) gets its
own resources.

### Goals

- Plan 1 (operate and read): the Log and Music fill players on the
  player endpoints; the automation state, the day's Log, the Log's next,
  the fill rotation and the as-run log on new endpoints; SSE events for
  them; OSC input and output for both players.
- Plan 2 (live edits): edits of a date's Log (insert, remove, move items;
  a block's start; add, remove or revert a block on that date), the same
  edits the Log offers on the desktop (AR17, AR20–AR22).

### Non-goals

- Editing templates, the week, date-template assignments and rotations
  (the schedule's configuration stays on the desktop).
- MIDI control of automation, Android screens.
- Numbering the automation players: P1–P4 keep their numbers (AR, §4).

### Anti-goals

- A second way to do what a player endpoint already does (no
  `/automation/start`): Play on the Log *is* starting automation (AR3–AR4).
- Anything on air by itself: the API only sends the operator's commands
  (rule 10 holds; starting the app never starts automation).
- Behaviour that differs between the API and the desktop: every request
  maps to the same model command the UI sends, and is refused when the
  model would refuse it.

## 2. Approaches

1. **The Log and Music fill as two more players** (chosen). They appear
   in `/players` with a role and no number, take the player endpoints,
   and the extra resources live under `/automation`. Follows the rework's
   principle; little new surface.
2. A separate `/automation` resource with its own verbs (start, stop,
   stop-at-end). Rejected: a second way to do what the players already
   do, the rework's anti-goal.
3. A generic `POST /commands` taking any model command as JSON. Rejected:
   no request validation, ties the API to the model's internal format,
   and gives nothing to OSC.

The maintainer picked the scope: operate and read now, live edits of the
day's Log next, templates out *(maintainer, 2026-12-02)*.

**Compatibility.** No client uses the API yet, so `/api/v1` may change
where that gives the cleaner result *(maintainer, 2026-12-02: "no lo usa
nadie, puedes romper la api")*. It does, in three places (RA1, RA3): the
player list gains the two automation players, `position` becomes
optional, and an entry reference may have no entry. The commits that
change it are marked breaking (`feat(remote)!:`), and the remote
documentation lists the changes. The path stays `/api/v1`.

## 3. Players (plan 1)

- **RA1. Visible.** `GET /players` lists every player in display order
  (`AppState::player_ids`: the Log and Music fill columns first, then
  P1–P4), as the desktop shows them. A new field **`role`** says what a
  player is: `"player"`, `"log"` or `"music_fill"`. `position` stays the
  1-based number of P1–P4 (counted over the `player` role only) and is
  `null` for the two automation players (they are not numbered, AR §4).
  `GET /players/{id}` works for them. A model with no automation (no Log
  yet) lists none. A hidden column (the desktop's layout) is still listed.
- **RA2. Transport.** `POST /players/{id}/play | pause | stop | fade-stop |
  restart | previous` and `PUT /players/{id}/stop-after-current` and
  `PUT /players/{id}/mode` send the same command as on P1–P4; the model
  already gives the Log's its automation meaning (AR3–AR6b) and the Music
  fill's its own (AR7). Refusals are the model's: an action
  `availability` marks off answers 409 `unavailable`, as for any player
  (e.g. `previous` on the Log).
- **RA3. The Log's state.** The Log's `transport` in the DTO is the
  automation's state as the desktop header shows it: `playing` while a
  Log row is on air *or* a music fill row is current (AR3), `paused` while
  the Log paused (its own row or the fill, AR5), `stopped` otherwise. Its
  `current` is the Log row on air, or the filler's song while a fill row
  is current (the API gives data; the desktop header shows the fill's
  name instead, AR16); `next` is, while a block plays, its next row (as
  the desktop header shows it), else the Log's next item's track when it has
  one (a track item, or a category item with a chosen track), else
  `null`; the next item itself is on `/automation` (RA6). For that,
  `EntryRefDto.entry` becomes optional: `null` for a Log item whose block
  is not loaded (it has no row yet). The Log's `playlist` is `null` (its
  internal list is not served; the day's Log is `/automation/log`), so
  `PlayerDto.playlist` becomes optional too. The Log's effective transport
  comes from one model helper that the desktop header uses as well, so
  the two never differ.
- **RA4. Endpoints that do not fit.** For the Log, `PUT /players/{id}/next`
  answers 409 `use_automation_next` (its next is an item, RA7) and
  `PUT /players/{id}/playlist` answers 409 (an automation player shows only
  its own list; the model refuses it). For both automation players,
  `cue`, `cue-entry`, `seek` and `volume` work as on any player, subject
  to the model's rules.
- **RA5. The Music fill list.** The filler's playlist is listed in
  `GET /playlists` and readable with `GET /playlists/{id}`, with a `role`
  field (`"playlist"` or `"music_fill"`). Entry operations on it (insert,
  move, remove, duplicate, repeat, stop-after, `PUT /players/{id}/next`)
  are sent like any playlist's; the model keeps its rules (AU28: generated
  rows may be replaced; `ModelError::FillerPlaylist` refusals map to 409).
  It cannot be renamed or deleted (409). The Log's own internal playlist is
  never listed: the day's Log is read through `/automation/log` (RA6).

## 4. Automation resources (plan 1)

- **RA6. `GET /automation`** — the automation state:
  - `log_player`, `music_fill_player`: their player ids;
  - `running` (AR3), `stop_at_end` (AR6), `mode` (`single`/`continuous`);
  - `on_air`: the item on air for the Log (`{date, block, index}`), or
    `null`; `fill_current`: whether a music fill row is current;
  - `next`: the Log's next item with `date`, `block`, `index`,
    `by_hand` (AU16), its planned start (`starts_at`), what it is (RA8)
    and its track when known;
  - `next_block`: the coming block's `{date, block, start}`;
  - `fill_rotation`: the rotation the Music fill plays (id and name; the
    default one when none was chosen, so a client always has the name it
    hears; `null` only without rotations);
  - `starved`: the filler found nothing to play (AU34).
- **RA7. The Log's next.** `PUT /automation/next` with
  `{"date": "YYYY-MM-DD", "block": id, "index": n}` sends
  `SetScheduleNext` (any item of yesterday, today or tomorrow, AU16);
  `DELETE /automation/next` sends `ClearScheduleNext` (next follows the
  clock). An item that does not exist answers 404.
- **RA8. `GET /automation/log`** — the rows the Log column shows
  (`automation::schedule_view`), in order: a block row (`date`, `block`,
  `start`, `origin`, `status`, `total_secs`, `overrun_secs`, `count`) or an
  item row (`date`, `block`, `index`, `kind` — `track`, `category` or
  `music_fill` — with its track, category or rotation, `length_secs`,
  `time_critical`, `status`, `starts_at`, `late`, `nothing_to_play`).
  Statuses as the column's: `aired`, `on_air`, `next`, `missed`,
  `coming`. Times are local, ISO 8601 without offset, as the desktop
  shows them. `GET /automation/log/{date}` gives one date's Log as the
  Automation window's Days tab builds it (`plan_view` of
  `EditTarget::Date`), for any date, so plan 2's edits can address items
  beyond the window.
- **RA9. The fill rotation.** `GET /rotations` lists the rotations (id,
  name, default flag); `PUT /automation/rotation` with
  `{"rotation": id | null}` sends `SetFillerRotation`.
- **RA10. `GET /automation/as-run?since=<seq>`** — the as-run log the model
  keeps (`AsRunLog`), oldest first, from `seq` on (all kept when omitted):
  `seq`, `date`, `scheduled`, `started`, `track`, `item`, `source`
  (`schedule`/`filler`), `outcome`. The model keeps yesterday's and
  today's entries, read back from the database after a restart; older
  history is not served.

## 5. Events (plan 1)

- **RA11. SSE.** The two automation players' changes come as `player`
  events, the Music fill list's as `playlist` events, as for any player
  and list. New events: `automation` (the RA6 document, when it changes),
  `log` (a hint that `/automation/log` changed, with nothing else: the
  rows can be many, the client reads them again) and `as_run` (each new
  entry). `position` includes the two players while they play.
- **RA12. When.** `automation` and `log` are sent whenever their content
  would differ: not only after commands, but also when the clock moves a
  row's status or `late` flag, at midnight (the window moves), when an
  analysis changes a length in the Log, when the configuration it reads
  changes (cue markers, late tolerance), and when the filler's state
  (`starved`, the rotation) changes. The builder may compute the RA6
  document and the Log rows on each publisher cycle and compare, provided
  that costs nothing noticeable (the rows are tens, not thousands); the
  whole library is never walked per cycle.

## 6. OSC (plan 1)

- **RA13. Input.** `/fauste/log/{action}` and `/fauste/music/{action}`
  with the player actions of remote spec §4.1 (`play`, `pause`, `stop`,
  `fade-stop`, `restart`, `previous`, `cue`, `volume`), the same argument
  rules (no argument or a number > 0 fires), plus
  `/fauste/log/stop-after-current` and `/fauste/music/stop-after-current`
  (`i`/`f`/`T`/`F`, on or off).
- **RA14. Output.** Subscribers get, for `log` and `music` in place of
  `player/{n}`, every address of remote spec §4.2 (`transport`, `fading`,
  `stop-after-current`, `volume`, `title`, `artist`, `elapsed`,
  `remaining`, `next/…`), plus `/fauste/log/running` (`i`),
  `/fauste/log/next/start` (`s`, local time `HH:MM:SS`) and
  `/fauste/log/next-block/start` (`s`).

## 7. Live edits of a date's Log (plan 2)

- **RA15.** `POST /automation/log/{date}/edits` with one edit, mapped to
  `Command::EditPlan { target: Date(date), edit }`:
  - `{"insert": {"block": id, "index": n, "items": [...]}}` with items
    `{"track": id, "time_critical": bool}`, `{"category": id,
    "time_critical": bool}` or `{"music_fill": rotation_id}`;
  - `{"remove": {"block": id, "index": n}}`;
  - `{"move": {"from": {"block": id, "index": n}, "to": {"block": id,
    "index": n}}}` (within a block or to another, as on the desktop);
  - `{"hard_start": {"block": id, "index": n, "on": bool}}` (the row
    menu's Hard start toggle, AR17);
  - `{"set_start": {"block": id, "start": "HH:MM:SS"}}`;
  - `{"add_block": {"start": "HH:MM:SS"}}`, `{"remove_block": {"block":
    id}}`, `{"revert": {"block": id}}`.
  The model's rules and refusals apply as on the desktop: an edit of the
  block on air reloads it (AR17); the row on air and the rows before it
  cannot be edited (`LogRowLocked`, 409 `row_locked`).
  Dropping files (`InsertPaths`) is not offered: the API inserts library
  tracks.
- **RA16.** Today and later dates are editable; earlier dates (yesterday
  included, AR19) answer 409 `past_date`, as the model refuses them.
- **RA17. Stale requests.** Requests that address an item by
  `(date, block, index)` (RA7, RA15) accept an optional `"revision"`: the
  model revision the client read (`Playback::revision`, shown on
  `/automation` and `/automation/log`). When given and the model has
  changed since, the request answers 409 `stale` and changes nothing.
  Without it, the request applies to the current Log.

## 8. Security, limits, errors

- Same guard, token and limits as every route (remote spec §6).
- Error codes on the new endpoints and the automation players: 404
  `not_found` for unknown ids, blocks or items (`UnknownBlock`,
  `UnknownItem`); 409 `unavailable` for an action the model marks off;
  409 with a specific code for the refusals named here (`filler_playlist`,
  `use_automation_next`, `row_locked`, `past_date`, `stale`); 400
  `bad_request` for a body that does not parse, as today. The codes the
  existing endpoints return for P1–P4 do not change.
- OSC output's numbered addresses (`/fauste/player/{n}/…`) stay for the
  `player` role only; the automation players publish under `log` and
  `music` (RA14).

## 9. Testing

- Router tests (`tower::ServiceExt::oneshot`, `FakeControl`) per endpoint:
  the automation players listed with their role, each transport action
  maps to the model command, refusals map to their status, `/automation`
  and `/automation/log` shapes, next set and cleared, rotation set,
  as-run `since`.
- Events: `automation`, `log` and `as_run` are emitted once per change
  and not on unrelated ticks.
- OSC: parse and output for `log` and `music`.
- An end-to-end check with the running app: `POST /players/{log}/play`
  starts automation and `GET /automation` reports `running`.

## 10. Documentation

- `docs/technical/remote.md` (or its remote section) and the user guide's
  remote control page: the new endpoints, events and OSC addresses.
- The remote control spec gains a pointer to this spec; the automation
  and rework specs' non-goal lines point here.

## 11. Left to the builder

- DTO field names beyond those above; `role` also appears on the
  playlist summaries (RA5).
- How the SSE `automation` and `log` diffs detect a change, within RA12.
