# Fauste Player — Design Spec

- **Date:** 2026-09-25
- **Status:** Draft for review
- **Design source:** Claude Design project `ab44062f-ab67-4424-ae98-ed3e39f38ff8`, file `Reproductor v3.dc.html` (Nocturne design system), plus its design chat.
- **Scope of this document:** the global architecture for every phase, and the full detail of **Phase 1**. Later phases get their own spec → plan → implementation cycle and only their boundaries are fixed here.

---

## 1. Purpose

Fauste Player is a desktop **radio-automation playout application**: several independent players with playlists, a cartwall of instant-fire buttons, and per-player Main/Cue audio outputs. It is meant for **live on-air use**, where an audio dropout or a frozen player is a serious failure.

### Goals

- Linux, Windows and macOS from one Rust codebase.
- **Audio never stops or glitches because of the UI.** The UI can stall, repaint slowly or even panic without affecting playback.
- Every player has its own decoding thread; audio output runs on real-time threads that never allocate, block, perform I/O or panic.
- Support every relevant audio backend on each OS (delivered across phases, see §13).
- Faithful translation of the v3 design (layout, colours, density, behaviour) into a native Rust UI.

### Non-goals

- Android and iOS (not viable for this product; revisit later if ever).
- Network features, streaming, telemetry. (Local MIDI control surfaces are in scope: feedback spec §6. Remote control over the network is in scope: [remote control spec](2026-10-01-remote-control-design.md).)
- A music library browser or database (the design has none; files are added by drag & drop or a file dialog).
- Scheduling / clock-based automation (log import, time-fixed events) — not in the design.

### Language rule

All code, identifiers, comments, specs and plans are in **English**.

End-user UI strings are **English** by default and fully translatable:

- Every visible string lives in Fluent (`.ftl`) resources: `locales/en-US/` (source of truth), `locales/es-ES/` (hand-written translation) and one folder per AI-generated translation, all listed in the locale registry (`i18n::LOCALES`).
- The language follows the OS locale (`sys-locale`) when a translation exists (same tag, else same language), can be overridden in Settings, and falls back per key to `en-US`. While an AI-generated translation is in use, About says it may contain errors.
- A test fails if any locale is missing a key that `en-US` defines, or uses an unknown one.
- Numbers, times and plurals go through Fluent, not string concatenation.

This spec quotes UI labels in English (the `en-US` values). The design's original Spanish labels ("Sonando", "SIG.", "Cartuchera", …) become the `es-ES` translation.

### Naming rule

Use the established terms of radio broadcasting and pro audio (broadcast practice, the Rust audio ecosystem) instead of inventing names.

### Glossary (design term → code term)

| Design (ES) | Code (EN) | Convention source |
|---|---|---|
| Player / reproductor | `Player` | broadcast playout practice; "deck" is DJ jargon |
| — (decoded stream feeding a mixer) | `Source` | `rodio::Source`, OpenAL source, Web Audio source node |
| Pista sonando (rojo) | current entry | |
| Siguiente (verde) | next entry | |
| Stop con fundido | fade stop | |
| Stop al final | stop after current (`stop_after_current`) | |
| Modo SINGLE / CONT | `PlayMode::Single` / `PlayMode::Continuous` | |
| Punto de mezcla (MIX) | `segue_start` marker (UI label "MIX") | broadcast "segue" cue point |
| Preescucha (CUE / PFL) | cue (pre-fade listen) | broadcast consoles |
| Cartuchera | `Cartwall`; one tab = `CartPage`; one button = `Cart` | broadcast "cart wall"; "cart" from broadcast tape cartridges |
| Salida Main / Cue | `Bus::Main` / `Bus::Cue` output route | mixing consoles |
| Bit perfect | bit-perfect mode | |
| Marcadores | `cue_in`, `intro_end`, `outro_start`, `segue_start`, `cue_out` | broadcast cue points |

---

## 2. Architecture overview

### 2.1 Cargo workspace

| Crate | Responsibility | `unsafe` |
|---|---|---|
| `fp-model` | Domain types and pure logic: tracks, playlists, player state machine, cart pages, config. No I/O, no threads. | `forbid` |
| `fp-engine` | Audio engine: decoding, resampling, sources, bus mixers, fades, the **conductor** (control thread), telemetry. | `forbid` |
| `fp-backends` | `AudioBackend` trait and one module per backend, plus `Null` and `Offline` backends. | allowed, isolated here only |
| `fp-analysis` | Tags, cover art, waveform peaks, automatic markers, analysis cache. | `forbid` |
| `fp-store` | Persistence (atomic JSON), schema migrations, M3U/M3U8/PLS, cart-page import/export. | `forbid` |
| `fp-app` | egui UI; produces the `fauste-player` binary. | `forbid` |

> **Amended 2026-12-25.** `fp-backends`, and the later `fp-decode` and
> `fp-dsp`, moved to [Fauste Core](https://github.com/sanchezfauste/fauste-core),
> shared with the other Fauste applications, as `fc-backends`, `fc-decode`
> and `fc-dsp`, with the ramps and the resampler of `fp-engine`. Behaviour
> does not change. §5 still says what a backend must do; the code and its
> tests live there.

Dependency direction: `fp-app → fp-engine → {fp-backends, fp-model}`, `fp-app → {fp-store, fp-analysis} → fp-model`. `fp-model` depends on nothing internal. Rust stable, edition 2024.

### 2.2 Threads

In priority order:

1. **Bus output threads** (one per open device stream). Created by the backend with real-time priority (SCHED_FIFO/rtkit on Linux, MMCSS "Pro Audio" on Windows, time-constraint policy on macOS). Where the audio system calls back on a thread of its own at normal priority (cpal's PulseAudio host), the callback names its thread once and a helper thread asks rtkit to promote it, off the real-time path; a refusal is reported like any other (`RealtimeDenied`). They run the bus **mixer**: sum the sources routed to the bus, apply per-sample gain ramps, update atomic telemetry. They must never allocate, free, block, do I/O, log or panic.
2. **Player decoder threads** (one per player; later one for the cartwall). Each decodes all sources of its player (current, incoming, cue) with `symphonia`, resamples with `rubato` when the file rate ≠ bus rate, and fills each source's lock-free SPSC ring buffer (`rtrb`). Above-normal (non-RT) priority, set by the thread itself with `thread-priority`.
3. **Conductor thread.** Single owner of the authoritative application state (`fp-model` state + engine source bookkeeping). It consumes UI commands, reacts to engine events, applies player logic, schedules sample-accurate actions on buses, publishes snapshots to the UI and requests persistence.
4. **Background worker pool** (low priority, 2 threads). Analysis jobs. Persistence writes run on the services thread at normal priority.

A priority change the system refuses is logged once and ignored: the thread keeps running at normal priority.
5. **UI thread** (egui main thread). Reads snapshots, sends commands. Holds no lock that any other thread waits on.

### 2.3 Communication rules

- UI → conductor: bounded `crossbeam-channel` of `Command`. On a full channel the UI drops the command and logs it (never blocks the UI).
- Conductor → UI:
  - **Model snapshot:** an immutable `Arc<AppSnapshot>` replaced via `arc-swap` whenever state changes.
  - **Live telemetry:** positions, VU levels, bus health, read directly from `Arc<…Telemetry>` structs made of atomics.
- Conductor ↔ bus mixer: an `rtrb` SPSC queue of `BusCommand` towards the mixer and an `rtrb` queue of `BusEvent` back. Retired sources go back through a **garbage queue** so they are dropped (freed) on the conductor thread, never on the RT thread.
- Conductor ↔ decoder threads: `crossbeam-channel` (non-RT on both sides).
- **The only lock touched by an RT thread** is the bus-mixer handoff mutex (§4.7), and the RT thread only ever calls `try_lock` on it. On contention it outputs silence for that block and increments a counter. It never waits.

### 2.4 Configuration, limits and extensibility

**No hardcoded product limits.** Anything a user or operator might reasonably want to change is configuration. Values are grouped by audience:

| Group (in `config.json`) | Audience | Examples | Where edited |
|---|---|---|---|
| `players`, `analysis`, `outputs`, `ui` | operator | player count, `crossfade_ms`, `fade_stop_ms`, auto-segue, trim threshold and margin, segue drop, routes, wave colour | Settings UI |
| `limits` | resource guards | `max_players` (16), `max_cover_bytes`, `max_state_file_bytes`, `backup_count` | config file only |
| `tuning` | engine internals | `declick_ms`, `pause_ramp_ms`, `prebuffer_secs`, `ready_threshold_ms`, `mixer_headroom`, `max_commands_per_block`, `schedule_lead_ms`, `conductor_tick_ms`, `watchdog_timeout_ms`, `watchdog_startup_grace_ms`, `reconnect_interval_ms`, `device_busy_retries`, `device_busy_retry_ms`, `play_out_max_ms`, `gain_smoothing_ms`, `save_debounce_ms`, `missing_recheck_ms`, `restart_handoff_ms` | config file only (an "advanced" section) |

- Every group is a typed struct with `Default` values documented in code. They are validated on load: out-of-range values are clamped to the valid range with a logged warning, never rejected with a crash.
- Engine capacities (mixer slots, scratch buffers) are **derived** from the configuration at the moment a mixer is built (§4.3), never fixed constants.
- The only true constants are physical or format facts (e.g. the number of channels in a stereo frame).

**Designed for growth:**

- Players, playlists, cart pages and routes are identified by opaque ids (`PlayerId`, `PlaylistId`, …) in growable collections. Nothing indexes a fixed-size array by player number.
- The mixer mixes `Source`s without knowing their origin (player, cue, cart, test tone). A future origin (line input, network stream, voice-track recorder) only needs a new producer that feeds a `Source`.
- `Command`, `EngineAction` and `BusCommand` are enums in one place each. A feature adds variants and handlers, and the compiler's exhaustiveness checks show every place that must react.
- Persisted formats carry `schema_version` with migrations (§7), so new fields never break old files.

---

## 3. Player behaviour (normative)

These rules come from the design chat. Each one becomes an `fp-model` unit test.

### 3.1 State

A player has:

- `playlist`: the playlist shown in the player's tab strip.
- `current: Option<EntryId>`.
- `next: Option<EntryId>`.
- `transport ∈ {Stopped, Playing, Paused}` and a `fading` flag.
- `mode ∈ {Single, Continuous}`.
- `stop_after_current: bool`.
- `cue: Option<CueState>`.
- `pending_start: Option<(EntryId, f64)>`: where Play starts the `next` entry from Stopped, when the operator chose it (rule 3a).
- `volume` (linear 0.0–1.0, **default 1.0**; values outside are clamped, and a NaN is ignored so it never silences what is on air).

### 3.2 Rules

1. **Entry colours.** In each player's table, that player's current entry is shown red and its next green; an entry on air on another player is marked with that player's number ("P2"), not highlighted. Entries that player has played are dimmed. "Played" is kept per entry and per player, and persists.
2. **Double-click** on an entry sets `next` to that entry. This includes the player's own current entry (feedback spec O37, and the maintainer's later decision that a double-click acts on it too): it plays once more (rule 27a). Set as next from the context menu, the CUE window's Set as next and the remote API accept it as well. It is allowed while `stop_after_current` is on, and it does **not** clear that flag.
3. **Play while Stopped.** If `next` exists, it becomes `current` and starts, at its cue-in or at its pending start (rule 3a); `next` becomes the entry after it. If there is no `next`, nothing happens.
3a. **Pending start** (operator feedback 4, Q8): a seek while Stopped, with a `next` entry, stores `pending_start = (next, secs)` and sends nothing to the engine; with no `next` it does nothing. A `secs` before the entry's cue-in is raised to the cue-in. A `secs` at or past the end of its play range, or a `next` whose file is missing or unreadable, stores nothing and clears an earlier pending start (Play would end the track at once). Play while Stopped starts that entry there instead of at its cue-in, once. The pending start is cleared when `next` changes, when its entry is removed or moved, on Stop, when it is used, and by every other start. Restart, the automatic advance, the segue and Previous keep the cue-in. The preload of the next entry starts at the pending start. Nothing goes on air by itself.
4. **Play while Paused** resumes.
5. **Play while Playing.** If `next` exists and no fade is running:
   - the current source fades out over `players.crossfade_ms` (default 1000 ms, configurable);
   - the next source starts immediately at full level (overlap);
   - the Play button shows the fast-forward icon and "SIG." while playing.
   If there is no `next`, nothing happens.
   Except on a bit-perfect player: a hard transition ([bit-perfect rate and fader spec](2026-10-08-bit-perfect-rate-and-fader-design.md), D8).
6. **Pause** toggles Playing ⇄ Paused. Pausing applies an anti-click ramp (`tuning.pause_ramp_ms`, default 10 ms) and keeps the position. While paused, the Pause button blinks amber every 500 ms, and the Play button blinks in phase with it, between its green and a dim green (`PLAY_FILL_PAUSED_DIM`).
7. **Stop:**
   - applies an anti-click ramp (`tuning.declick_ms`, default 5 ms) and stops;
   - marks the current entry played and sets `current = None`;
   - `next` keeps any explicitly set value, otherwise becomes the entry after the stopped one;
   - clears `stop_after_current`.
8. **Fade stop** ramps to 0 over `players.fade_stop_ms` (default 2000 ms, configurable apart from the crossfade so a stop can fade out more gently), then applies Stop (rule 7).
9. **Stop after current:**
   - only available in `Continuous`; disabled (dimmed, with an explanatory tooltip) in `Single`;
   - switching to `Single` clears it;
   - when the current track reaches its end, apply Stop (rule 7);
   - the green `next` stays marked.
10. **Single mode.** At the end of the current track, apply Stop (rule 7). There is no automatic mix.
11. **Continuous mode.** Let `cur` be the current track:
    - If auto-segue is enabled, `cur` has a segue start, `next` exists and `stop_after_current` is off: at `cur.segue_start` the next source starts (sample-accurate) and `cur` fades from its segue start to its `cue_out` (overlap).
    - Otherwise, at `cur.cue_out` the next starts immediately (no gap) if `next` exists, else Stop.
    Except on a bit-perfect player: a hard transition ([bit-perfect rate and fader spec](2026-10-08-bit-perfect-rate-and-fader-design.md), D8).
12. **Advance** happens whenever the next becomes current:
    - the old current is marked played by this player;
    - `current = next`;
    - `next` = the entry after the new current in its playlist, skipping entries whose file state is `Missing` or `Unreadable`.
13. **Entry removal.** An entry that is current on any player cannot be removed. If the removed entry was a player's `next`, that player's `next` becomes the entry after it.
14. **Next across tabs.** Switching the displayed playlist tab does not change `current` or `next`. Advancing follows the playlist that contains the new current entry.
15. **Cue:**
    - toggling CUE pre-listens the player's `next` (or a specific entry chosen from the context menu) on the player's Cue output, from its `cue_in`;
    - it stops at the end of the track or on toggle;
    - it shows elapsed cue time in blue;
    - it never affects the Main output.
16. **Keyboard.** Keys `1`–`9` press Play on players 1–9 (shortcuts become remappable in Phase 2). `Delete`/`Backspace` removes the selected entry, subject to rule 13. `Esc` closes menus and dialogs. `Up`/`Down` move the selection of the active player's playlist and `Enter` sets the selected entry as next; a second `Enter` on the same entry within egui's double-click delay plays it (the Play action). Another key, a click or a change of selection between the presses, or a longer wait, makes it a first `Enter` again; text fields, modals and user shortcuts on those keys win.
17. **Countdown** shows `-remaining` to `cue_out`, with tenths, and `elapsed / total` on the row under the waveform. During the last `end_warning_secs` (default 10) the countdown turns red.
18. **Intro indicator.**
    - Shown only if the track has a manual `intro_end`.
    - While `position < intro_end`, a blue "INTRO nn.n" badge counts down, and it blinks during the last 3 s.
    - The waveform shades the intro region blue.
19. **Outro indicator.** When `position ≥ outro_start`, an amber badge counts down to `cue_out`. The waveform shades the outro region warm.
20. **Playlist footer:** `-remaining | elapsed / total` for the whole playlist, in the same format as the current track, from this player's point of view (its played entries and its current position).
21. **Player count** is configurable at runtime (default 4, minimum 1). There is no architectural maximum: players are identified by `PlayerId` and stored in growable collections. Config validation caps the count at `limits.max_players` (default 16) only as a resource guard. Reducing the count is refused while a player that would be removed is playing. A configuration update is validated like a loaded one; a lower `limits.max_players` removes the idle players above it, and is refused while one of them is busy.
22. **Players are independent.** A player's `current`, `next` and played marks change only through that player's own transport commands and engine events. Several players may show the same playlist, each at its own position, and the same entry may be on air on several players at once. Two things still look across players: an entry on air on any player cannot be removed (rule 13), and edits to a playlist (insert, move, remove) or a file becoming unreadable re-derive the next of every player that shows it (rules 12 and 13). (This replaces the Phase 1 rule "no duplicate on air by default", which moved every other player's next whenever one player started an entry.)
23. **Restart** (feedback spec R23): with a current entry, not Stopped and no fade stop running, seek to its `cue_in` through the anti-click seek path; a paused player stays paused. Otherwise nothing happens.
24. **Previous** (R24): only while Playing and not fading. Entries are popped from the player's `history` until one still exists, is playable (not Missing or Unreadable) and is not the current entry (the others are discarded); if none is left, nothing happens. The popped entry starts at full level while the current one fades out over `crossfade_ms`, exactly as Play-while-Playing (rule 5). The entry left is marked played but not recorded in the history, and becomes the explicit `next`. Except on a bit-perfect player: a hard transition ([bit-perfect rate and fader spec](2026-10-08-bit-perfect-rate-and-fader-design.md), D8).
25. **History** (R25): every advance (a transition, Play-while-Playing) and every stop records the entry left in the player's `history`, dropping the oldest beyond `players.history_len` (default 50, 0–1000; 0 disables Previous). It is saved in `session.json`; one that does not parse loads empty, and entries that no longer exist are dropped on restore. Removing an entry does not edit histories; stale entries are skipped by Previous.
26. **Availability** (R28): `fp_model::availability` says which transport actions make sense now — Play/Next: paused with a current entry, or a next exists and no fade runs; Pause: playing and not fading, or paused; Stop: a current entry; Fade stop: playing and no fade stop running; Restart: a current entry, not Stopped and no fade stop running; Previous: playing, not fading, and a playable history entry; Stop after current: continuous mode, or Single mode while the current entry repeats (O38); Cue: a cue runs, or a next exists and the player has a Cue route (§4.6 as amended by the on-air pre-listen spec CA1). The UI dims the others, and shortcuts ignore them; `apply` keeps its own guards: without a Cue route `ToggleCue`, `SetCue(true)` and `CueEntry` start nothing (a running CUE can still be stopped), and the dimmed CUE button's tooltip says to choose a Cue output.
27. **Repeat this entry** (feedback spec R26): while the current entry has `repeat` (and not `stop_after`), and no stop-after-current or fade stop applies, the player preloads that same entry at its cue-in and plans a hard transition into it at cue-out (`StartNextAt { at_secs: cue_out, fade_current_until_secs: None }`): a gapless, sample-accurate restart, in Single and Continuous mode. Each pass reports `TransitionStarted` for the same entry; it stays current, is not marked played and is not recorded in the history. Pause keeps the repeat; Play (next), Previous, Stop, Fade stop and stop-after-current end it; toggling it while it plays re-plans.
27a. **Replay: the entry on air as next** (feedback spec O37): `SetNext` accepts the current entry (`next == current`, `next_explicit`). The plan is `StartNextAt { at_secs: cue_out, fade_current_until_secs: None }` (a hard transition into itself, never a segue), and the preload is the entry at its cue-in. Single mode, stop-after-current, an entry stop-after and a fade stop win as usual. The second pass reports `TransitionStarted` for the same entry and runs the ordinary play bookkeeping (played mark, history, `next` derived from the playlist), so the entry does not replay again. While the entry repeats (rule 27) the repeat goes on and the self-next waits. A self-next whose file can no longer be opened (a failed preload or source, or `SetFileState` marking it missing or unreadable) gives way to the next playable entry after it, so the player goes on at cue-out; `plan_for` keeps `StopAt` only as a fallback.
28. **Stop after this entry** (R27): while the current entry has `stop_after`, the plan is `StopAt { cue_out }` in any mode; at the end Stop (rule 7) applies. The flag belongs to the entry, is saved with the playlist, acts every time the entry plays, and wins over `repeat`. Stop-after-current (the player's flag) is refused in Single mode except while the current entry repeats (feedback spec O38): then it is available, ends the repeat at the cue-out of the pass that is playing, and is cleared whenever the repeat stops applying (`Single && stop_after_current ⇒` the entry repeats).
29. **New playlist in a player** (`CreatePlaylistIn { name, player }`): creates an empty playlist and makes `player` show it in the same `apply`. An unknown player is refused with `UnknownPlayer`, as `ShowPlaylist` does, and nothing is created. The player's transport, `current`, `next` and the other players are untouched.

---

## 4. Audio engine (`fp-engine`)

### 4.1 Source

A `Source` is one decoded stream of one file. It has two halves:

- a **producer half** owned by the player decoder thread;
- an **RT half** owned by a bus mixer slot, containing:
  - the `rtrb::Consumer<f32>` of an interleaved stereo ring at the bus rate;
  - a preallocated gain ramp state;
  - a `SourceShared` telemetry block of atomics: state, position in source frames, peak L/R, underrun count.

Source states: `Prebuffering → Ready → Playing ⇄ Paused → Finished`, plus `Failed` for decode errors.

The ring capacity is `tuning.prebuffer_secs` (default 5 s) of audio. The decoder keeps the ring full, and a source becomes `Ready` once it holds `tuning.ready_threshold_ms` (default 500 ms).

**Seek** is implemented as *replace source*. A new source is prepared at the target position, the mixer crossfades old → new over `tuning.declick_ms`, and the old source is retired. This avoids stale-sample problems in the ring.

### 4.2 Mono and multichannel sources

Mono files are duplicated to L/R. Files with more than 2 channels are downmixed to stereo with standard ITU-R BS.775 coefficients. In Phase 1 all buses are stereo. The bus channel count is a field of the bus config, not a constant, so multichannel buses can be added later without changing the mixer interface.

### 4.3 Bus mixer

One `Mixer` per open output stream:

- a slot array preallocated when the mixer is built, with **capacity derived from the routing** rather than a constant. The capacity is the sum, over everything routed to the bus, of the sources it can hold at once (2 per player on Main, 1 per player on Cue, the cart count of each routed cart page, plus test tones), multiplied by `tuning.mixer_headroom` (default 2×);
- a preallocated scratch buffer sized for the backend's maximum block, as reported when the stream opens;
- a `BusShared` telemetry block: heartbeat counter, frames rendered, xruns, peak.

When a configuration change needs more capacity (more players, a bigger cart page, a new route), the conductor builds a new, larger `Mixer` off the RT thread, moves the live sources into it, and swaps it in through the handoff (§4.7). No allocation ever happens on the RT thread. If a source cannot be attached because every slot is busy, which should be impossible with the derived capacity, the attach is refused, logged and surfaced in the UI. It is never silently dropped.

For each block the mixer:

1. Drains `BusCommand`s, up to `tuning.max_commands_per_block` (default 256) so a flood cannot overrun a block; the rest wait for the next block.
2. For each active slot:
   - pops samples;
   - applies the per-sample gain as a linear ramp in dB-space for fades (equal-power curves for crossfades), multiplied by the player volume (smoothed over `tuning.gain_smoothing_ms`, default 20 ms);
   - multiplies by the source's fixed normalization gain from its request ([loudness normalization spec](2026-10-08-loudness-normalization-design.md) N14), multiplied with the volume; it never changes while the source exists;
   - accumulates into the output.
3. On ring underrun, outputs silence for the missing samples and increments the source's underrun counter.
4. Writes the output to the route's channel pair, adds the heartbeat and emits `BusEvent`s.

`BusCommand` variants (all timestamps in bus frames):

- `Attach { slot, source, gain }`
- `Start { slot, at_frame }`
- `Ramp { slot, to_gain, over_frames, at_frame }`
- `StopAt { slot, at_frame }`
- `Pause { slot }`
- `Resume { slot }`
- `Detach { slot }`

`BusEvent` variants:

- `Started { slot, frame }`
- `Finished { slot, frame }` — ring drained after the decoder signalled EOF
- `Detached { slot, source }` — the source is returned for dropping

**Sample-accurate scheduling.** The conductor tracks each bus's `frames_rendered`. It schedules the segue start (`Start { at_frame }`) and fades ahead of time, at least `tuning.schedule_lead_ms` (default 200 ms) before they are due. The result does not depend on when the conductor thread happens to wake.

### 4.4 Conductor

- Event loop: `crossbeam::select!` over the UI command channel and decoder events, with a `tuning.conductor_tick_ms` (default 5 ms) tick that drains `BusEvent` queues and updates deadlines.
- It owns an `fp-model::AppState` and applies §3 through pure functions of `fp-model` that return the new state plus a list of `EngineAction`s (prepare source, start at, ramp, stop, cue…). This keeps all behaviour testable without audio.
- **Preload.** Whenever a player's `next` changes, the conductor asks the player decoder to prepare a source for it, positioned at `cue_in`. Play therefore starts within one block.
- It publishes an `AppSnapshot` after each state change and requests a debounced save (§7).

### 4.5 Player decoder thread

- It owns the producer halves of every source of its player, currently current, incoming (overlap or next-preload) and cue. It holds them in a growable collection, not fixed fields, so future per-player sources (e.g. a second pre-listen or a jingle overlay) need no restructuring.
- It fills rings round-robin, prioritising the source with the least buffered audio.
- It is supervised: its loop runs inside `catch_unwind`. After a panic or a decode error, the affected source goes to `Failed` and the conductor is notified. The conductor marks the entry `Unreadable`, skips to the following entry per §3 (rule 12), and restarts the thread if it died.
- File I/O errors, including a file that disappears mid-play, map to `Failed` the same way. Audio already buffered in the ring keeps playing.

### 4.6 Output routes

A route is `(backend_id, device_id, channel_pair)`. Every player has a Main route and a Cue route; the cartwall has its own Main and Cue routes (Phase 2).

A pre-listen never goes on air. A missing Main route plays on the default output, but a Cue route never falls back: a missing Cue route, one to a backend this machine does not have, or one equal to the Main route (same backend, device and first channel) means no CUE. The configuration alone decides the first and the last case (`fp_model::config::cue_is_usable`, `OutputsConfig::player_has_cue`, `OutputsConfig::cartwall_has_cue`): there the CUE is unavailable (rule 26), cart pre-listen is refused (C9) and Settings › Audio outputs warns under a Cue route equal to Main. A Cue route equal to the default output that a missing Main route resolves to, or to a backend that is missing, is only known to the engine, which drops it with a log line.

**Amended (2026-10-15, [on-air pre-listen spec](2026-10-15-cue-on-air-output-design.md)):**
a Cue route that overlaps a Main route is usable (CA1). A pre-listen on an
on-air output plays at once while that output is quiet, asks the operator
while something sounds there, and stops by itself when something starts
there unless the operator confirmed it (CA2-CA5).

A multichannel device is opened **once**. All routes to it share one stream and one mixer, and each source slot writes to its route's channel pair. Routes that share a device and channel pair are summed.

### 4.7 Device loss and the virtual clock

- A backend stream error, or no block asked for by the device for `tuning.watchdog_timeout_ms` (default 500 ms, watchdog in the conductor; `tuning.watchdog_startup_grace_ms`, default 5 s, before a new stream's first block), marks the bus `Lost`. The watchdog counts the device's callbacks (`BusShared::device_blocks`), which the virtual clock never moves.
- The mixer lives in `Arc<Mutex<Mixer>>`. The RT callback only `try_lock`s it (§2.3). On loss, a **virtual-clock thread** takes over: it calls the same `Mixer::render` into a discard buffer at real-time pace, on an absolute schedule that renders the blocks a late wake-up owes (made up as fast as it can, in chunks of at most 100 ms of audio; more than 1 s behind, or one block if longer, the schedule restarts from now), like the Null output. A loss found by the watchdog starts the schedule where the device's last block ended, not at the loss, so the timeout's wait is made up too, whatever `tuning.watchdog_timeout_ms` is (a new stream's startup grace is not): a device that stalls again and again (a failing USB card) never puts the timeline behind real time *(found on a long automation run, 2026-12-01: 48 losses in 14 minutes left the music 27 s late and cut a song before an hourly ID)*. Player timelines (countdowns, segue points, chaining) therefore keep progressing, and the automation never stalls.
- The conductor retries opening the device every `tuning.reconnect_interval_ms` (default 2000 ms). A stream that opens is not yet "back": it starts in standby, playing silence without touching the mixer, while the virtual clock keeps rendering and the bus stays `Lost`. Only its **first block** brings the device back: the conductor stops the virtual clock, then lets the stream render the mixer, so the two never render together. The sources continue from their current positions and the bus returns to `Ok`.
- A reopened stream that asks for no block within `tuning.watchdog_startup_grace_ms` (or fails) is closed and retried after the reconnect interval, and the bus stays `Lost` throughout, so the UI does not flicker between lost and back. The first such stream of a loss is logged once ("opened but never started"); later ones are not. The usual cause is a sound-server output whose card is held by another output of the app through a direct `hw:` device.
- The UI shows a red alert on affected players and in the status bar while a bus is `Lost`.

### 4.8 Sample rate

In Phase 1 (shared mode) each device stream runs at the configured rate (default 48 kHz; Settings offers the rates the device reports as supported) and every source is resampled to it with `rubato` (sinc, high quality). The buffer size (default 512 frames; Settings offers the range the device reports) is requested from the backend. The reported latency is shown in Settings.

A **shared output** (a sound server such as PulseAudio or PipeWire, an ALSA device that is not the hardware such as `default`, `sysdefault` or `dmix`, WASAPI's shared mode) asks for at least `outputs.shared_buffer_ms` (default 50 ms, 0–500, 0 is no floor; config file only), or `buffer_frames` when that is longer, and no more than the largest buffer the device reports (a PipeWire quantum stops at 2048 frames; WASAPI's shared mode usually reports only its engine period, so it keeps that period, on a thread that MMCSS runs in real time). The callback only feeds the system mixer's queue, which plays on its own clock, and a queue of a few milliseconds runs dry whenever a busy machine (two cores and a package upgrade) holds the callback back: the operator hears clicks that no xrun counter reports. A device's own buffer (operator feedback 4, Q12; one that differs from `buffer_frames`) is used as it is. Direct hardware (`hw:`, `plughw:`), Core Audio, JACK and ASIO keep the buffer asked for: their callback is the device's (or the JACK server's) own cycle. Settings shows the floor next to the latency of a shared output and of the global buffer when the audio system has one.

Bit-perfect mode (no resampling, no processing, file rate) is Phase 4.

---

## 5. Audio backends (`fp-backends`)

### 5.1 Trait

```rust
pub trait AudioBackend: Send + Sync {
    fn id(&self) -> BackendId;
    fn availability(&self) -> Availability; // Available | Unavailable(reason)
    fn enumerate_devices(&self) -> Result<Vec<DeviceInfo>, BackendError>;
    fn open_output(
        &self,
        device: &DeviceId,
        config: StreamConfig,          // sample rate, buffer frames, channels, share mode
        renderer: Box<dyn Renderer>,   // called on the RT thread
    ) -> Result<Box<dyn OutputStream>, BackendError>;
    fn subscribe_device_changes(&self, tx: Sender<DeviceChange>) -> Result<(), BackendError>;
}

pub trait Renderer: Send + 'static {
    /// Interleaved f32; the backend converts to the device format.
    fn render(&mut self, out: &mut [f32], channels: usize);
    fn on_error(&mut self, err: StreamErrorKind); // must be RT-safe: sets an atomic flag
}
```

`DeviceInfo` carries the name, channel count, supported rates and sample formats, `exclusive_capable` and `rate_switching` flags.

### 5.2 Backend matrix

| OS | Backend | Phase | Implementation |
|---|---|---|---|
| all | `Null` (real-time pacing, discards) | 1 | own |
| all | `Offline` (renders to memory on a simulated clock; tests) | 1 | own |
| Linux | ALSA | 1 | `cpal` |
| Linux | PipeWire | 3 | `cpal` `pipewire` host (pipewire-rs) |
| Linux | PulseAudio | 3 | `cpal` `pulseaudio` host (pure-Rust client) |
| Linux, macOS, Windows | JACK | 3 | `cpal` `jack` host (dynamically loaded on macOS and Windows) |
| Windows | WASAPI shared | 1 | `cpal` |
| Windows | WASAPI exclusive | 4 | with bit-perfect output (exclusive access only matters there) |
| Windows | ASIO | 3 | `cpal` `asio` host (needs the Steinberg SDK at build time via `CPAL_ASIO_DIR`) |
| macOS | Core Audio | 1 | `cpal` |
| macOS | Core Audio hog mode (exclusive) | 4 | with bit-perfect output |

DirectSound is not supported. Microsoft deprecated it, WASAPI supersedes it,
and it would need unsafe FFI for no benefit (ruling taken when Phase 3 was
planned). Every Phase 3 backend comes through cpal's safe API, so the
workspace keeps `forbid(unsafe_code)`.

### 5.3 Availability and linking

Each backend is behind a Cargo feature and is registered at startup. A backend whose system library is missing reports `Unavailable(reason)`. Settings shows it as unavailable, and the app still starts.

- JACK is loaded with `dlopen`.
- ALSA is always linked on Linux.
- PipeWire and PulseAudio are linked, and the Linux packages declare them as dependencies (Phase 5).
- If the ASIO SDK is absent at build time, the Windows binary is built without ASIO. This is logged at build time and visible in Settings.

---

## 6. Analysis (`fp-analysis`)

Jobs run on the background pool at low priority, one file at a time per worker, and can be cancelled.

- **Tags** via `lofty`: title, artist, album, duration. Fallback: parse `Artist - Title` from the file name; otherwise the artist is empty and the UI shows the localised "Unknown artist".
- **Cover art** via `lofty` + `image`:
  - rejects images larger than `limits.max_cover_bytes` (default 20 MB) or `limits.max_cover_pixels` (default 8000×8000);
  - decodes with explicit `image::Limits`;
  - stores a thumbnail (default 128×128, `analysis.cover_thumb_px`) in the cache.
- **Peaks:** full decode, mono sum; per bucket (`analysis.peak_bucket_ms`, default 10 ms) the minimum, the maximum and the RMS level, stored as `i16` (full scale = `i16::MAX`).
- **Loudness envelope:** RMS over `analysis.rms_window_ms` windows (default 50 ms; in-memory only during analysis).
- **Automatic markers** (seconds, `f64`). Every threshold below is a field of `AnalysisSettings` (in `config.json`, editable in Settings), not a constant:
  - `cue_in`: the start of the first `peak_bucket_ms` bucket whose **stereo peak** (the largest absolute sample of either channel) is ≥ `trim_threshold_db` (default −60 dBFS), moved back by `trim_margin_ms` (default 20 ms, clamped at 0); 0 when nothing reaches it. Trimming never removes audio: no bucket at or above the threshold lies outside `[cue_in, cue_out]` (feedback spec §4.2).
  - `cue_out`: the end of the last such bucket plus `trim_margin_ms` (clamped at the duration), or the duration.
  - `segue_start`: the end of the last RMS window of the body (the windows between `cue_in` and `cue_out`) at or above the body's median RMS − `segue_drop_db` (default 15 dB), clamped to `[cue_out − segue_max_secs, cue_out]` (default `segue_max_secs` = 4) and to `≥ cue_in`. Relative to the track, so loud and quiet masters with the same fade get the same overlap. Tracks shorter than `markers_min_duration_secs` (default 60 s, as in the design) get no segue start.
  - `outro_start`: scanning backwards from `cue_out`, the end of the first window whose RMS ≥ (median track RMS − `outro_drop_db`, default 6 dB), clamped to `≥ cue_out − outro_max_secs` (default 30 s). Tracks shorter than `markers_min_duration_secs` get no outro.
  - `intro_end`: **never automatic.** It is manual only (Phase 2 marker editing, plus the Phase 2 tag convention `INTRO=<seconds>` as TXXX/Vorbis comment). If unset, no intro is shown.
- **Loudness:** analysis also measures the integrated loudness and true peak of the file (loudness normalization spec N4–N6); tracks without a measurement get a background loudness-only pass below every analysis (N6b).
- **Marker provenance:** every marker is `Auto` or `Manual`. Manual markers are never overwritten by re-analysis.
- **Cache:**
  - `postcard`-encoded file per track in the OS cache dir;
  - the key is a hash of (canonical path, size, mtime) plus the analysis version;
  - a corrupt cache entry is discarded and recomputed;
  - entries of older analysis versions are removed by the analysis pool, off the start-up path;
  - tracks an earlier version analysed (an older `analysis_version`, or no format) keep that analysis until the operator asks: at start a notice gives their number with **Analyse now** and **Later**, and Settings → Analysis offers the same. Only tracks on screen, which need their waveform, are analysed at once, ahead of any analysis queued for the library (the pool has an urgent queue). Re-analysing a library costs the processor for a while on an on-air machine.
- **Missing files come back by themselves.** A track whose file was not found (`Missing`: a drive not mounted yet, a share offline) is looked for again every `tuning.missing_recheck_ms` (default 30 s): a probe thread looks for it (each folder once, from the root down, so a drive that is not mounted costs one look), and only the files found go to the analysis pool, which answers from the cache. Neither the services thread nor the pool waits on a share that is offline, and one look runs at a time. When the file is found the track is playable again, with its markers. A file still missing changes nothing in the model (no autosave). `Unreadable` files are not decoded again by themselves: on the same timer the probe compares their size and modification time with those seen at the failure, and a change sends the file to the analysis pool again. The row menu's **Re-analyse** and *Re-analyse all* check them at once (operator feedback 4, Q10).
- **Playability before analysis.** A track can be played before its analysis finishes. Until then it has no waveform or segue start, and `cue_in = 0`, `cue_out = duration`, where the duration is read from the file's header off the UI thread when the container gives it (operator feedback 4, Q1); without it, the total is unknown and the track cannot be seeked. If analysis finishes while the track is current or next, its markers apply to scheduling that has not happened yet.

Supported formats: WAV, AIFF, CAF, FLAC, MP1/2/3, AAC/M4A, ALAC, Ogg Vorbis, Opus, Matroska/WebM audio, WavPack, Monkey's Audio and DSD (DSF, DSDIFF). The extensions and decoders are in the [audio formats spec](2026-09-27-audio-formats-design.md) F1 (Phase 1 had symphonia's formats only).

### 6.1 Analysis activity and explicit re-analysis (itr06 I8, I11)

- **Activity.** The services thread publishes an `AnalysisActivity` snapshot (an `ArcSwap` the UI only loads, never waits on), rebuilt every step and stored only when it changes: the tracks queued (the pool's pending jobs plus the services' tracks still to submit), the tracks running, the number of loudness-only jobs (N6b), and the library pass's progress (done of total). Reads of an analysed track only for its waveform (a player's or a cart's) are not activity. The snapshot is rebuilt only when the pool's bookkeeping version, the forced tracks or the pass changed. `Analyzer::activity()` reads the pool's bookkeeping; a job cancelled while it runs is not counted as running.
- **Library pass.** *Re-analyse all* and a change of the analysis settings start a pass over every track of the library; the pass ends when every track of it has an answer or left the library, or when nothing is queued or waiting to be queued any more. While it runs, a second *Re-analyse all* is ignored: nothing is cancelled or restarted. A change of the settings still cancels and restarts the pass, so no track keeps markers of the old settings; a restarted *Re-analyse all* stays fresh. Settings → Analysis disables **Re-analyse all tracks** while a pass runs and shows its progress ("Analysing… 120 of 340").
- **Re-analyse of one track** does nothing while that track is queued or running; the row menu disables the item and says why. A track read only for its waveform is re-analysed as before.
- **Stale jobs.** Cancelled jobs left in the pool's normal queue are dropped from it once they outnumber the live jobs, so repeated restarts never grow the queue without bound.
- **Status bar.** While analyses are queued or running, the right of the status bar shows "Analysing N tracks" (or, with only loudness-only jobs, "Measuring the loudness of N tracks"), left of the legend; its tooltip lists the files being analysed, the number waiting, the pass's progress and the loudness-only jobs. The room left of the backend label goes first to an alert or notice on the left (the shortcut hints may be cut), then to this item, then to the legend, whose items give way from the inside out (at any time, busy or not).
- **Row icons.** In the title cell's flag slot (left of the outdated flag, right of the title): a running track shows a waveform icon ("Analysing now"); a queued one, or one not analysed yet that is not queued, shows the hourglass ("Waiting for analysis" or "Analysis pending").
- **Explicit re-analysis reads the file (I11).** *Re-analyse* (a track) and *Re-analyse all* submit `fresh` jobs: the worker skips the cache lookup, analyses the file and stores the result under the file's key. A file edited in place that keeps its size and modification time gets its loudness and markers measured again. Other submissions (new tracks, settings changes, files that come back) still answer from the cache.

---

## 7. Persistence (`fp-store`)

- **Location:** from `directories::ProjectDirs` (XDG on Linux, `%APPDATA%` on Windows, `~/Library/Application Support` on macOS).
- **Files:**
  - `config.json`: settings and routes;
  - `playlists.json`: playlists, entries, played flags, track references and manual markers;
  - `session.json`: per-player playlist, current, next, mode, stop-after, position and column widths;
  - `carts.json`: Phase 2.
- **Format:** `serde_json` with a top-level `schema_version`. Migrations are explicit functions `vN → vN+1`, each with tests.
- **Atomic write:**
  1. write to `file.tmp`;
  2. `fsync` it;
  3. rotate `file.json → file.json.bak1 → … → .bakN` (`limits.backup_count`, default 3);
  4. `rename(tmp, file.json)`;
  5. `fsync` the directory (Unix).
- **Load:** on parse error or failed validation, try `.bak1`…`.bakN` in order, show a non-blocking warning and log it. If everything fails, start with defaults and keep the corrupt files renamed `*.corrupt-<timestamp>`. **Never crash on bad data.**
- **Autosave:** the conductor marks state dirty; saves are debounced by `tuning.save_debounce_ms` (default 1000 ms) and run on the background pool. `session.json` is refreshed at the same interval while any player plays.
- **Crash recovery.** On startup, players restore their playlist, current, next and position, but always come up **Stopped/Paused**. Nothing goes on air by itself. A saved position at or past the track's cue-out (known from analysis) is restored at its cue-in: resumed there, the track would end at once (Stop in Single mode, the next track in Continuous).
- **Limits:** input files larger than `limits.max_state_file_bytes` (default 50 MB, JSON) or `limits.max_playlist_file_bytes` (default 10 MB, M3U/PLS) are rejected with a clear error.
- **M3U/M3U8 and PLS:** Phase 2. A tolerant parser that ignores unknown lines, handles relative paths (resolved against the playlist's directory), non-UTF-8 paths and `#EXTINF`. It is fuzzed.

---

## 8. UI (`fp-app`)

### 8.1 Framework and theme

- `eframe`/`egui` with the `wgpu` renderer (falling back to `glow` if wgpu initialisation fails).
- **Native window decorations.** The in-app top bar keeps the app name with the version (a click opens the About window: author attribution and project link, copyright, licence, disclaimer, bundled licence notices, third-party notices file), an "About" button (info icon, left of "Settings", opens the same window), the "Settings" button and the clock. On Linux winit's Adwaita-style frame gives Wayland compositors without server-side decorations the standard window buttons.
- **Window system (Linux).** `ui.window_system` (`Auto` by default, lenient loading, read at start) picks X11 or Wayland. `Auto` takes X11 when it is there (natively or through XWayland), because files dragged from a file manager reach the window only through X11 with the windowing library in use; `Wayland` keeps a native Wayland window without file drops. A choice that is not available leaves it to the windowing library.
- **Closing while on air.** A close request while any player is playing or paused, or any cart is playing (a CUE does not count), is cancelled: the window is restored and focused and an "Audio is on air" modal lists what is sounding, with Cancel and "Stop and close". Confirming stops every player on air and all carts, then closes (the session is saved as usual). The modal takes precedence over Settings and About; `Esc` cancels. The check runs from the frame's `logic` step, so it works while minimised. In degraded mode (after a UI panic) the close is not guarded.
- `theme` module: Nocturne tokens as constants. The design's `oklch` values are converted once to sRGB and stored as precomputed constants, with a unit test that checks the conversion. Rounding is 0 and spacing follows the design.
- **Fonts:** Inter embedded (OFL); Phosphor icons via `egui-phosphor`.
- **Player-specific icons** (fade stop, stop after current) are drawn as vector shapes, as in the design.
- **Waveform colours:** Violet, Amber, Cyan, White, Orange, Magenta, Ice, Sand, Slate (default **Slate**). They are a named palette in the theme, so more can be added without code changes elsewhere.
- **Repaint policy:** while anything plays or a fade runs, at most `ui.max_fps` frames a second (default 30, 0–240, 0 is the display rate; config file only), fewer when frames cost more than `ui.frame_budget_percent` of one core (adaptive frame rate spec); the same while a meter still falls or the library CUE plays; four frames a second while a paused player or a held library preview blinks; otherwise once a second, just after the clock's second (phone layout spec PL32, on the desktop too): what changes elsewhere (a command from the remote API or MIDI, a helper thread delivering) wakes the interface, and the rest (output status, dropouts, analysis progress) shows within a second. A fixed idle redraw cost an old two-core computer drawing in software a large share of its CPU with nothing playing. Input is answered at once whatever the limit. The meters' ballistics are computed by the engine (§4), so the limit only draws them less often; on an old two-core computer an uncapped interface took a core that the audio needed.

### 8.2 Data flow

Each frame the UI loads `Arc<AppSnapshot>` (via `arc-swap`) and reads telemetry atomics. User actions become `Command`s. The UI keeps only view state locally: hover, drag in progress, open menu, selection and scroll.

### 8.3 Main screen (matches v3)

- **Player column**, one per configured player (min width 380 px; any number of players is laid out in a horizontally scrollable row):
  - **Header:** `P1`…`Pn`, state dot and label ("On air", "Stopped", "Paused"), fade and stop-after badges (the header collapses the least important items first when narrow, so no two overlap), BP badge (drawn only on a player whose Main device runs bit-perfect), the loudness normalization gain badge left of it (loudness normalization spec N18), SINGLE|CONT segmented control (one border, the active mode filled), CUE button.
  - **Info row:** 64 px cover (placeholder vinyl icon if none), title, artist, and the next line with the green square (plus cue time in blue when cueing). With no current entry (stopped), the cover, title, artist, countdown and waveform show the `next` entry, the one Play starts, at its cue-in (`view::shown_entry`); a position the engine still reports is ignored; a click on the waveform sets where Play starts (rule 3a) and the playhead and countdown show it, a zoom on it does not follow the pinned position, and the intro badge does not blink. The next line keeps naming it.
  - **Meter column** at the right, spanning the info row and the transport: stereo meter between two labelled rulers, with peak hold and nothing drawn over the bars (meters spec M4, operator feedback 4, Q11), vertical volume fader (drag + wheel, dB tooltip; mixing-desk law, see the amendment note below) with its level in dB written under it (one decimal, −∞ for silence, a dimmed 0.0 when locked), on the row of the meter's loudness line.
    - *Amendment 2026-10-20: the volume fader's law.* The fader is a mixing-desk fader: `dB = 192 × (travel^(1/8) − 1)` for a travel in (0, 1], 0 dB at the top and silence at 0 (before: linear in dB over 60 dB). The inverse is `travel = (1 + dB/192)^8`. 90 % of the travel is about −2.5 dB, 80 % −5.3 dB, 50 % −15.9 dB, 30 % −26.8 dB, 10 % −48 dB. The session stores the gain, so no migration is needed. The same law serves the MIDI faders and the remote API's `fader`. A drag moves the fader relative to where it is (no jump on grab; a click alone changes nothing), Ctrl or Shift make drag and wheel ten times finer, a wheel notch is 0.025 of travel (0.6 dB near 0 dB), a drag pulled past the top or bottom keeps its overshoot (the knob stays at the end until the pointer is back where it reached it), a double click on the knob returns to 0 dB (not on a locked fader), and the marks 0, −2, −4, −6, −8, −10, −12, −15, −20, −25, −30, −40, −50 and −∞ dB are notches across the track with the level on their right, away from the meter's scale, dimmed when locked. The fader is 30 px wide (was 22), so `COUNTDOWN_MIN_SCALE` goes from 13/38 to 11/38: a ten-hour countdown still fits at the minimum player width beside EBU's meter.
  - **Transport:**
    - Play/NEXT button spanning 2 rows, flat green with a white icon and no outline (itr07 J4, amended 2026-10-24): idle and on air (it is Next; the caption tells the two apart) `PLAY_FILL`, the green of the playlist's next row (`NEXT_ROW`), hover `PLAY_FILL_HOVER`, pressed `PLAY_FILL_PRESSED`, disabled `PLAY_FILL_DISABLED` with the icon at half strength, keyboard focus a `FOCUS_RING` outline (every tile has it); the icon keeps WCAG contrast >= 3:1 on each fill;
    - while the player is fading, the button that started the fade drains a bar from full to empty, its leading edge sweeping from left to right like a cart's, in the tone of the button it is drawn on (a lighter green on Play/Next, `theme::sweep_tone` of the button's content on the neutral ones) over the running fade's length: the Play/Next button for a crossfade started by Next or a segue overlap (its caption reads MIXING; it keeps reading MIXING during a crossfade started by Previous too, since it describes the player's state), the Previous button for a crossfade started by Previous (`PlayerState::fade_origin`: `FadeOrigin::{Next, Previous, Segue, FadeStop}`, set by the reducer where a fade starts, runtime only), the Fade stop button for a fade stop (a fade stop pressed during a crossfade moves the bar to Fade stop, restarted); the length is (`crossfade_ms` for a crossfade, `fade_stop_ms` for a fade stop, the overlap for a segue; `PlayerState::fade_ms`, numbered by `fade_seq` so a new fade restarts the bar); the UI times it from the first frame that shows the fade (`view::fade_remaining_fraction`), since the engine reports no progress;
    - a hairline divider (`theme::DIVIDER`) in the gap between the level meter and the volume fader, in the colour of the waveform's border, so the column reads as one piece;
    - every neutral tile (`TileStyle::plain`) shows the pointer clearly: a `NEUTRAL_800` fill and a lighter `NEUTRAL_500` border on hover, `NEUTRAL_700` pressed;
    - a 3×2 grid, 6 px gaps, all equal size: Previous, Stop, Pause on top; Restart, Fade stop, Stop-after-current below. Buttons whose action is unavailable (rule 26) are dimmed and inert, the Play button and the header's CUE included;
    - big countdown with tenths.
  - **Waveform:**
    - played/unplayed colours, intro/outro shading, dashed MIX marker (violet, ACCENT like the MIXING badge, when active; dim grey otherwise), playhead;
    - drawn continuously, one column per pixel, as audio editors draw it: the peak envelope in the colour dimmed, and the RMS level of the same span as a solid body inside it. On a loud master the peaks fill the height but the body still shows the track's dynamics. Both are linear in amplitude and symmetric about the centre line; a column's peak is the largest of its buckets, its RMS the root of their mean square;
    - the trimmed head and tail (before `cue_in`, after `cue_out`) dimmed, with 1 px lines at the cue points;
    - hover time tooltip, click to seek; press-and-drag previews and seeks on release inside (outside or Esc cancels; Alt-drag edits markers) (operator feedback 2, O10, replaced this: a click seeks and a drag pans a zoomed view, with no preview);
    - wheel zoom around the pointer down to one bucket per pixel, Shift or sideways wheel pans, a "Full view" button while zoomed; the view follows the playhead unless moved within `ui.follow_current_grace_secs`, and resets on a new entry (feedback spec §3.3);
    - intro and outro badges per §3 (rules 18 and 19);
    - the CUE window uses the same waveform panel (operator feedback 4, Q7).
  - `elapsed / total` on a row under the waveform, right-aligned.
  - **Playlist tabs:** reordering and dropping entries on a tab appends them. A "+" at the right end opens a popup (name, Create, Enter; Escape or a click outside cancels) that sends `CreatePlaylistIn` (rule 29).
  - **Track table:**
    - `egui_extras::TableBuilder` with resizable `#`, Title, Artist and Duration columns (resize handles padded away from labels); widths are stored per player as fractions of the table and laid out every frame, so the columns fill the table and keep their proportions on resize (`#` and Duration have content minimums, Title:Artist default 60:40);
    - follows the current entry: when it changes and the table and tabs were not used within `ui.follow_current_grace_secs` (0 = never), the tab of its playlist is shown and its row scrolled to the top; a drag or open row menu makes it wait (feedback spec F18);
    - virtualised rows;
    - `#` zero-padded to the digit count of the playlist length (3 digits for ≥ 100 entries);
    - this player's current row red with a speaker icon, its next row green with an arrow icon, the selected row outlined in `theme::SELECTION_OUTLINE` (2 px, whatever the row's fill, so a selected current or next row still shows it; amended 2026-10-24), entries on air on another player marked "P<n>", rows this player has played dimmed, missing rows with a file-with-a-cross icon and unreadable rows with a warning icon; the row's track info popup starts with the reason, in amber (operator feedback 4, Q9; the cartwall's carts show the same icons and tooltip); tracks an earlier analysis version analysed show reload arrows at the right of the title, with a tooltip pointing to Settings → Analysis; tracks not analysed yet show a muted hourglass there, with the tooltip "Analysis pending" (operator feedback 4, Q2), and tracks queued or being analysed show the hourglass or a waveform icon (§6.1); entries marked to repeat or to stop after show a repeat icon or the stop-after icon at the right of the title, in the row's text colour, and the row menu has checkable "Repeat this track" and "Stop after this track".
  - **Footer:** "+ Add" (native file dialog via `rfd`, defaulting to the music folder), entry count, playlist times (§3, rule 20).
- **Interactions:**
  - single click selects, double click sets next;
  - context menu: Play now, Set as next, Pre-listen on CUE, Re-analyse (operator feedback 4, Q10), Edit tags…, Loudness…, Add tracks below…, Duplicate, Move to ▸, Remove from playlist;
  - drag & drop within a list, to another player's list and onto tabs, with a violet drop indicator line at the row boundary under the pointer, drawn only in the table under the pointer (operator feedback 4, Q4);
  - OS file drops onto a list insert at the drop position.
- **Status bar:** shortcut hints, the analysis activity while busy (§6.1), legend (On air, Next, Intro, Outro, Mix), backend/OS label, bus alerts.
- **Cartwall:** Phase 2 (hidden in Phase 1).

### 8.4 Settings (Phase 1 subset)

A modal window, closed with `Esc` or "Close", with these sections:

- **Audio outputs:**
  - backend (Phase 1: the single real backend of the OS, plus Null);
  - sample rate and buffer size, with the computed latency; a Basic | Advanced selector, where Advanced adds a rate and buffer per device, bit-perfect, the DSD mode and the DSD settings (operator feedback 4, Q12);
  - per player, Main and Cue device and channel pair;
  - "Test Main" / "Test Cue" buttons that play a test tone (defaults: 1 kHz / 440 Hz, 1.5 s, −18 dBFS) through the real engine route.
- **Players:** player count, default mode, `crossfade_ms` (Crossfade time), `fade_stop_ms` (Fade stop time), auto-segue on/off, `end_warning_secs` (`history_len` is set in `config.json`).
- **Analysis:** every `AnalysisSettings` field (trim threshold and margin, segue drop and max seconds, outro drop and max seconds, minimum duration for markers), with a "Re-analyse all" action, disabled with its progress while a library pass runs (§6.1). Manual markers are kept.
- **Loudness** (loudness normalization spec N22): normalization on or off, target, true-peak ceiling, maximum boost and maximum trim, and the count of tracks waiting for a measurement.
- **Playlists:** music folder, and create/rename/delete playlists. The last playlist cannot be deleted, nor a playlist containing a current entry.

Settings has one fixed size (900 × 640, clamped to the window) and its section body scrolls. The Players, Meters, Analysis, Loudness and Shortcuts sections have **Restore defaults** (with confirmation; Players keeps the player count and the language). Settings that only a restart applies (audio system, sample rate, buffer size, routes, bit-perfect, limits, tuning) show a notice and **Restart now** in the footer, and a "Restart pending" pill in the top bar; the restart goes through the on-air guard when something is on air. *(Replaced by the live settings spec, 2026-10-07: these settings apply while running; a "Settings pending" pill and Apply now replace the restart.)*

The Cartwall and Shortcuts sections, plus M3U import/export and the language selector, come in Phase 2. In Phase 1 the language follows the OS locale.

### 8.5 Panic isolation

Each `App::update` body runs inside `catch_unwind(AssertUnwindSafe(...))`. On panic:

- it logs the panic;
- it sets a `ui_degraded` flag that renders a minimal error banner with a "Restart interface" button, which rebuilds the UI view state from the current snapshot;
- it continues.

The engine and conductor are unaffected. `panic = "unwind"` is required in all profiles.

---

## 9. Errors and logging

- Libraries use `thiserror` enums; the binary uses `anyhow` at the edges.
- No `unwrap`/`expect` in production paths. Clippy enforces `unwrap_used`, `expect_used`, `panic`, `indexing_slicing` in `fp-engine` and `fp-backends`.
- `tracing` with `tracing-appender` (non-blocking, daily rotation) in the OS log dir, plus stderr in debug builds. The default filter is `info,pulseaudio=warn` (`RUST_LOG` overrides). Identical consecutive lines are written once and followed by `previous message repeated N times` (also every `limits.log_repeat_summary_secs`, default 60, during a long run). Disk use is bounded: a daily file stops at `limits.max_log_file_mb` (default 10; one closing line says so) and `limits.max_log_files` files (default 14, range 2 to 365) are kept, both config-file only and read at start.
- RT threads never log. They increment atomic counters, and the conductor turns counter deltas into log lines and UI alerts.
- A global panic hook writes a crash report (message, backtrace, version, OS) to the log dir.

---

## 10. Security

- No network access and no telemetry.
- `#![forbid(unsafe_code)]` in every crate except `fp-backends`. All FFI there is wrapped in safe types, documented with `// SAFETY:` comments and covered by tests.
- `cargo deny` checks licences (allow-list: MIT, Apache-2.0, BSD, ISC, Zlib, OFL for fonts, MPL-2.0), advisories and duplicate sources. It runs in CI.
- Size limits on every parsed input (§6, §7).
- Fuzz targets (`cargo-fuzz`, Linux CI nightly job): the M3U/PLS parser (Phase 2), the store loader, and the cart-page import (Phase 2).
- File paths from playlists are only ever opened for reading. Nothing is executed and nothing is written outside the app's own data, cache and log dirs, or paths the user explicitly picks in a save dialog.

---

## 11. Testing strategy

- **`fp-model`:** a unit test per rule in §3, plus `proptest` properties for playlist operations (move within/between lists, remove, duplicate, insert): entries are never lost or duplicated unintentionally, and `current` is never removed.
- **`fp-engine` with the `Offline` backend:**
  - fade curve shape and duration exact to the sample;
  - overlap starts exactly at `segue_start`;
  - no discontinuity above a threshold at pause, resume and seek (a click detector over the rendered buffer);
  - events are emitted at the right frame;
  - underrun accounting;
  - the virtual-clock takeover keeps the timeline continuous.
- **RT hygiene:** `assert_no_alloc` wraps `Mixer::render` in tests. Any allocation or free fails the test.
- **Stress:** 8 players (above the default, to prove there is no fixed limit) in continuous mode with random commands, plus cue, for 6 simulated hours on `Offline`. Invariants: no panics, no stuck player, bounded queues.
- **Soak (manual/CI optional):** 1 real-time hour on `Null`.
- **`fp-store`:** round-trip, migration, corrupt-file fallback, and atomic-write crash simulation (a truncated temp file must not replace a good file).
- **`fp-analysis`:** markers on generated fixtures (sine with silent head/tail, fade-out tails of known dB slope).
- **i18n:** every registered locale has exactly the `en-US` keys, each with the same variables; every locale file is registered.
- **Config:** defaults validate; out-of-range values clamp with a warning; derived mixer capacity grows with player count.
- **UI:** snapshot-level logic tests (view-model functions: formatting, row colouring, footer maths). Rendering is checked manually.
- **CI:** GitHub Actions on `ubuntu-latest`, `windows-latest` and `macos-latest`, running `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test` and `cargo deny check`.

---

## 12. Dependencies (initial set)

`symphonia` (all pure-Rust codecs), `rubato`, `rtrb`, `crossbeam-channel`, `arc-swap`, `cpal`, `lofty`, `image`, `postcard`, `serde`/`serde_json`, `directories`, `eframe`/`egui`/`egui_extras`, `egui-phosphor`, `rfd`, `fluent-bundle`, `unic-langid`, `sys-locale`, `tracing`/`tracing-subscriber`/`tracing-appender`, `thiserror`, `anyhow`, `audio_thread_priority`, `thread-priority`. Dev: `proptest`, `assert_no_alloc`.

Exact versions are pinned in the Phase 1 plan after checking crates.io at implementation time.

---

## 13. Phases

| Phase | Content | Exit criteria |
|---|---|---|
| **1. Usable core** | Workspace, `fp-model` (§3), engine (§4) with Null/Offline and cpal ALSA / WASAPI shared / Core Audio, analysis (§6 without intro tags), store (§7 without M3U/carts), UI main screen (§8.3 without the cartwall), Settings subset (§8.4), logging, CI. | On each OS: the default 4 players (and a configured 8) play real files through selectable Main/Cue devices; every rule in §3 works; auto-segue overlaps at detected segue points; state survives restart; unplugging the output device does not stop the timeline and it recovers on replug; all tests green in CI. |
| **2. Cartwall and full Settings** | Cart pages (configurable grid, default 2×8 = 16 carts as in the design; overlap by default, loop, exclusive; per-page tabs with the playing dot; collapsible), cart bus routing, Cartwall and Shortcuts settings (remappable shortcuts), language selector, M3U/M3U8/PLS import and M3U export, cart-page import/export, manual marker editing on the waveform (intro/outro/mix, modifier + drag), `INTRO` tag convention. | Parity with the v3 design feature set. |
| **3. Native backends** | PipeWire, PulseAudio, JACK, ASIO (all through cpal hosts). | Each backend passes the backend conformance test suite and a manual on-device check. |
| **4. Bit-perfect** | WASAPI exclusive and Core Audio hog mode; exclusive mode at the file's rate and format, no resampling or processing when volume = 100 % and no fade; real BP indicator; device reopen between tracks of different rates. | Bit-exact loopback verification on at least one device per OS. |
| **5. Packaging** | deb, rpm, Flatpak, AppImage; signed MSI; signed and notarised dmg. | Installable artefacts produced by CI. |

---

## 14. Open risks

- **`cpal` device-loss behaviour differs per OS.** The watchdog (§4.7) covers silent failures, and the Phase 1 exit criteria require a manual unplug test on each OS.
- **egui table and drag-and-drop polish** may need custom widgets to match the design's density. This is budgeted inside Phase 1.
- **Real-time priority on Linux** needs rtkit or `CAP_SYS_NICE`. If both are unavailable, the app runs at normal priority, logs a warning and shows it in Settings.
