# Architecture

## Crates

| Crate | Responsibility | Depends on |
|---|---|---|
| `fp-model` | Domain types and the **pure** state machine: player rules (spec §3, with the bit-perfect players' hard transitions and locked fader in `bit_perfect`, pre-listen on an on-air output in `cue_on_air`: what sounds there, the confirmation request, the notice), the main window's layout in `layout`: the players' shares, hidden panels, the cartwall's dock and size, the lock (resizable layout spec), cartwall rules (Phase 2 spec P2.3), markers, shortcuts, the track library: `AppState` holds the `library` (one track per file, with a path index; tracks stay when nothing uses them) and `categories` (the category tree in `category`, a flat list in display order), and `library_rules` holds the pure rules for adding, moving, re-kinding and removing tracks and categories (refused whole while something is on air). Commands in, new state and `EngineAction`s out. No I/O, no threads. | — |
| `fp-store` | Crash-safe persistence: atomic writes, rotating backups, the SQLite database of the library, playlists, carts and session (saved by changed rows, rotating backups, quarantine of corrupt files, numbered migrations) with the one-time import of the JSON documents of earlier versions, versioned and lenient `config.json`; M3U/M3U8/PLS and cart page files | `fp-model` |
| `fp-engine` | Real-time mixer, buses with watchdog and virtual clock, per-player decode workers, resampling, the `Engine` and the `Conductor` thread | `fp-model`, Fauste Core |
| `fp-analysis` | Tags and covers (lofty, image), waveform peaks, automatic markers, the loudness measurement, the analysis cache and the background pool | `fp-model`, Fauste Core |
| `fp-control` | Control surfaces: MIDI parsing, bindings to commands (edge detection, soft takeover, availability), LED feedback, learn, reconnect on request, the diagnostics log, and the MIDI service thread over `midir` (ALSA, CoreMIDI, WinMM) | `fp-model` |
| `fp-remote` | Remote control over the network: the HTTP/JSON API with SSE events (axum on a tokio current-thread runtime), OSC over UDP (rosc), the security guard and the remote thread; reaches the application through the `RemoteControl` trait ([Remote control API](remote-api.md)) | `fp-model` |
| `fp-app` | The egui application and the `fauste-player` binary: bootstrap, logging, crash reports, the shared session start-up (`AppSession`), the platform seam (`Platform`), services thread, the `watch` module (watched folders, desktop only: `notify` is not built on Android), UI. On Android it builds without `fp-control`, `fp-remote` and the desktop dialogs | all of the above |
| `fp-mobile` | The Android library: `android_main`, the IME bridge, the safe area, the Android platform and the JNI calls of the Kotlin shell in `mobile/android` ([Mobile](mobile.md)). Never a dependency of the desktop build | `fp-app`, `fp-model`, `fp-store`, `fc-backends` |

Three more crates come from [Fauste Core](https://github.com/sanchezfauste/fauste-core),
the libraries that the Fauste applications share, by release tag:
[`fc-backends`](https://github.com/sanchezfauste/fauste-core/blob/master/docs/technical/backends.md) (audio output),
[`fc-decode`](https://github.com/sanchezfauste/fauste-core/blob/master/docs/technical/decoding.md) (files to stereo
`f32`) and [`fc-dsp`](https://github.com/sanchezfauste/fauste-core/blob/master/docs/technical/dsp.md) (ramps,
resampling, K-weighting, true peak and loudness). They know nothing of
players, carts or sessions. A fix in one of them is made there (see
[Release process](release-process.md#fauste-core)).

```
fp-mobile (Android only) ──► fp-app
fp-app ──► fp-engine ──► fc-backends
   │            │  ├────► fc-decode
   │            │  └────► fc-dsp
   │            └───────► fp-model
   ├──► fp-analysis ──► fc-decode, fc-dsp, fp-model
   ├──► fp-control ───► fp-model
   ├──► fp-remote ────► fp-model
   └──► fp-store ─────► fp-model
```

All crates forbid `unsafe_code` through the workspace lints, except
`fp-mobile`, which denies it and allows it only at its Android entry
points (mobile spec §8; checked by `scripts/check-mobile-isolation.sh`). `fp-engine`
and `fp-analysis` also deny `clippy::indexing_slicing`, as the crates of
Fauste Core do. No crate may `unwrap`, `expect`
or `panic` outside tests.

## Data flow

```
 UI (egui) ──Command──► Conductor ──apply()──► fp-model reducer
    ▲                      │  ▲                     │
    │  Arc<AppState>       │  │ EngineEvent         │ EngineAction
    │  Arc<Telemetry>      ▼  │                     ▼
    └────── arc-swap ◄── Engine ──BusCommand──► Mixer (RT thread per device)
                           │  ◄──BusEvent───
                           └──► Worker threads (decode + resample per player)

 Services thread: Analyzer results ──► Command::ApplyAnalysis / SetFileState
                  model_version changes ──► Store (debounced saves)

 MIDI thread (fp-midi): port callbacks ──bytes──► Router ──Command──► Conductor
                        Arc<AppState> ──► LED diffs ──► output ports
```

1. The UI sends a `Command` over a bounded channel and never waits.
2. The conductor applies it with `fp_model::apply`. That gives the new state
   and a list of `EngineAction`s, which the `Engine` turns into bus commands
   and worker requests.
3. Buses report `BusEvent`s (started, finished). The engine turns them into
   model `EngineEvent`s, which go through `fp_model::on_event`.
4. After each change, the conductor publishes an immutable `Arc<AppState>`
   through `arc-swap`, plus a `Telemetry` snapshot (positions, peaks, bus
   health, model version). The UI and the services thread read them.
5. Output settings apply while running (live settings spec): the engine
   reports where each holder plays and what each device runs with
   (`Placed`, `AudioSystemInUse`); `fp_model::live::pending` compares that
   with the configuration; the reducer sends each change once nothing it
   affects is playing, and the engine applies it once its buses are quiet
   and answers with `Applied`.
   The holders are a player's Main and Cue, the cartwall's Main and Cue
   and the library's Cue (`Holder::LibraryCue`, with its worker
   `fp-library-cue`).

6. Loudness normalization (loudness normalization spec §6): every
   `SourceRequest` and `CartRequest` carries its `Normalization`, decided
   by `fp_model::loudness::normalization` (N7) for the holder that plays
   it: `holder_bit_perfect` (N8) is the running settings of its placement
   once the engine reported them, else its configured route, so a
   bit-perfect player gets exactly 0 dB. Unlike output settings, loudness
   settings never wait: the gain of a sounding source is fixed
   (`PlayerState::on_air`, `cue_normalization`, `PlayingCart::normalization`,
   `Cartwall::cue_normalization`, runtime only; N11), and `reconcile`
   preloads the next again when its normalization changes (N12). The
   engine attaches each source with that gain as a fixed linear factor in
   its mixer slot, keeps it on every reopen and replaces a preload whose
   gain no longer matches (N14, N15; see [audio engine](audio-engine.md)).

## Shutdown

When the window closes, `run` stops everything that can send commands first
(the remote server and the MIDI service, `MidiService::shutdown`), then the
services thread makes the final save, and `run` releases the last
`Arc<ConductorHandle>`, which stops the conductor and the engine and closes
the output streams (a warning is logged if another holder remains). Nothing
goes on air by itself at the next start.

## Design principles

- **Behaviour lives in a pure reducer.** Every rule in spec §3 is a
  function of `(state, command | event) → (state, actions)`. It is unit-tested
  without audio, and property-tested for playlist operations.
- **Sample-accurate timing.** Transitions are dispatched to the mixer ahead of
  time (`tuning.schedule_lead_ms`) with an exact frame number. They do not
  depend on when the conductor thread wakes.
- **The audio thread is sacred.** It does not allocate, free, lock, log or
  panic. See [Threading and real time](threading-and-realtime.md).
- **No hardcoded product limits.** Counts and thresholds live in `Config`,
  and engine capacities are derived from it. Players, playlists and routes
  are addressed by opaque ids in growable collections.
- **Never crash on bad data.** Corrupt files fall back to backups, hostile
  covers are rejected by size, a broken track is marked and skipped, and a
  panicking UI frame shows a banner.
- **Growth by enum variants.** `Command`, `EngineAction` and `BusCommand` are
  single enums. A feature adds variants, and the exhaustiveness checks show
  every place that must react.

## Differences from the spec (Phase 1)

| Spec | Implemented | Why |
|---|---|---|
| wgpu renderer with glow fallback | glow only | smaller dependency set; enough for the UI; revisit if a platform needs wgpu |
| Fuzzing of the store loader | property and corruption tests; fuzz targets arrive with the Phase 2 parsers | see the roadmap |
| `anyhow` at the binary edge | plain `Box<dyn Error>` in `main` | a single call site |
