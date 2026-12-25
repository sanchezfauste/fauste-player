# Audio systems

The backends are the crate `fc-backends` of
[Fauste Core](https://github.com/sanchezfauste/fauste-core). Its page
[Audio backends](https://github.com/sanchezfauste/fauste-core/blob/master/docs/technical/backends.md)
describes the trait, each system, exclusive access, DSD output, the
conformance suite and how to add a backend. This page says what Fauste
Player does with them.

- **Default backend:** `choose_default_backend` keeps the configured
  backend when it is available, otherwise `preferred_backend` picks the
  first available one in the OS order (Linux: PipeWire, PulseAudio, JACK,
  ALSA; Windows: WASAPI, ASIO, JACK; macOS: Core Audio, JACK), with a
  warning. The engine makes the choice (`Engine::new`, `choose_backend`)
  and reports it to the model (`EngineEvent::AudioSystemInUse { configured,
  in_use }`); the status bar shows `in_use`. Changing **Audio system** in
  Settings applies while the application runs (live settings spec L17)
  once nothing plays on any device: the engine chooses again with the same
  rule, re-places every holder on the default output (no route, or a route
  to a backend this machine lacks), closes the buses nothing uses any
  more, and reports the new choice. Routes that name a backend keep it.
  A device change kept for the device the switch leaves is answered as
  applied without reopening it.
- **Routes:** the engine notes which backends were unavailable when it
  started. A Main route to one plays on the default output, and a Cue route
  to one means no cue, as for a backend this build does not have. A Cue route on the Main output is placed there (on-air pre-listen spec CA8). A backend
  that was available and is lost later keeps its routes, and the watchdog
  retries it.

## Builds

The features are those of `fc-backends`; `fp-app` forwards the last three.

| Cargo feature | System | Build needs |
|---|---|---|
| `pulseaudio` (default) | PulseAudio (a pure-Rust client, also works with PipeWire's PulseAudio server) | nothing |
| `pipewire` | PipeWire, linked (the binary needs libpipewire 0.3.53 or later to start) | `libpipewire-0.3-dev`, `libspa-0.2-dev`, clang |
| `jack` | JACK, loaded at run time (the binary starts without it) | Linux: `libjack-jackd2-dev`; Windows, macOS: nothing |
| `asio` | ASIO (Windows) | the Steinberg ASIO SDK (`CPAL_ASIO_DIR`) |

CI builds and tests with `pipewire,jack` on Linux and `jack` elsewhere. The
release archives use `jack` only: `pipewire` would make libpipewire a
start-up dependency, and the release image (Ubuntu 22.04, chosen for its
older glibc) has a libpipewire older than the bindings need. Distribution
packages can enable it. CI's `release-baseline` job builds on that image,
and `scripts/check-runtime-deps.sh` fails any Linux binary that links a
library beyond ALSA, D-Bus and the C runtime.

Before a release, run the conformance suite on a machine with each real
system, from a copy of Fauste Core at the version in `Cargo.toml` (see its
page).
