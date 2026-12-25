# Testing

Run everything with `cargo test --workspace`. It takes about a minute on a
laptop and needs no sound card and no display.

The tests of the `fc-…` crates are in
[Fauste Core](https://github.com/sanchezfauste/fauste-core), and run there.

| Layer | Where | How |
|---|---|---|
| Player rules (spec §3) | `fp-model/tests/it/*.rs` | Tests named after the rules they cover (`ruleN_…`); the display rules (1, 16–20) are tested in `fp-app` (view model and UI tests); plus proptest properties for playlist operations (nothing lost or duplicated, the current entry never removed) |
| Store | `fp-store/tests`, unit tests in `fp-store/src` | Round trips, migrations, corrupt-file fallback, atomic-write crash simulation, lenient config |
| Decoding | `fc-decode/tests`, `fp-engine/tests/it/decode.rs`, `worker.rs` | Formats, mono/multichannel downmix, seeks, truncated files, resampling in the worker |
| Backends | `fc-backends/tests` | Null and Offline behaviour; cpal format conversion |
| Mixer | `fp-engine/tests/it/mixer.rs` | Sample-exact fades and starts, underruns, and `assert_no_alloc` around `render` |
| Engine | `fp-engine/tests/it/engine.rs`, `review_fixes.rs` | The `Offline` backend renders on demand; tests drive time and check exact frames, events and slot bookkeeping (`used_slots`, `unsettled_sources`) |
| Buses | `fp-engine/tests/it/bus.rs` | Watchdog, virtual clock takeover, reconnect (Offline devices can be unplugged and replugged) |
| DSD | `fp-model/tests/it/dsd_*.rs`, `fp-engine/tests/it/dsd_mixer.rs`, `fp-engine/tests/it/dsd_output.rs`, `fc-decode/tests/it/dsd.rs`, `fp-app/tests/it/dsd_ui.rs` | The decision and the reducer rules (one test per rule); the mixer's DSD mode under `assert_no_alloc`; the engine on Offline devices, comparing the rendered words and DoP samples byte for byte (starts, fallbacks, the two mix policies, tails, seeks, device loss); the raw reader; the badge, the Settings choices and the notice |
| Audio path audit | `fp-engine/tests/it/audio_path_audit.rs`, `fc-backends/tests/it/audio_path_audit.rs` | Probes behind `docs/technical/audio-path-audit.md`: steps in level on constant sources, resampler passband and aliasing, overs, conversion; a probe of a confirmed defect is `#[ignore]`d with its finding id until the fix |
| Reporting | `fp-engine/tests/it/reporting.rs`, unit tests in `fp-engine/src/reporting.rs` | The conductor logs each counter increase once per window (log lines captured per test thread); an unclassified stream error is not an xrun; the status bar alerts are in `fp-app/tests/it/main_screen.rs` |
| Conductor | `fp-engine/tests/it/conductor.rs` | End to end through the model; a stress test runs 8 players with random commands over 10 simulated minutes and several seeds, checking invariants |
| Soak | `fp-engine/tests/it/conductor.rs` (`#[ignore]`) | 6 simulated hours: `cargo test --release -p fp-engine --test it -- --ignored conductor::six_simulated_hours` |
| Analysis | `fp-analysis/tests`, unit tests in `signal.rs` and `cache.rs` | Markers on generated signals, tags and covers (including hostile inputs), the loudness measurement and the cache's loudness tail (`analyze.rs`), the pool (cancellation, duplicates, panics) and its loudness-only lane (`loudness_pass.rs`) |
| Simulated air | `fp-engine/tests/it/automation_day.rs` (`#[ignore]`) | A station on the real engine (Offline backend at 8 kHz) driven by `Conductor::tick_at` on a simulated clock: a library of hits, gold, jingles, spots (one with a damaged file) and hourly IDs, rotations, two templates and a week plan. `a_simulated_night_on_air` (22:40–01:20, about 10 s) adds an operator: Stop at end, a live show on P1, Back to the clock, a block added live, Pause, Stop. `a_simulated_day_unattended` runs 24 hours with one Play (about 80 s). Both check dead air, blocks and hourly IDs off their time, artist repeats, fragments before a block (AU25) and that every airing is in the as-run log; `SIM_SEED=<n>` gives another station and other choices. `cargo test --release -p fp-engine --test it automation_day:: -- --ignored --nocapture` |
| Real music | `fp-analysis/tests/it/real_music.rs` (`#[ignore]`), `fp-analysis/examples/marker_report.rs` | On the local corpus in `test-music/` (git-ignored; `FAUSTE_TEST_MUSIC` overrides it): trimming never cuts a bucket whose stereo peak reaches `trim_threshold_db`, and no overlap exceeds `segue_max_secs`. `marker_report` prints every file's markers and the overlap percentiles, with `--set key=value` to try other settings. Never in CI; an empty folder passes with a note |
| Real DSD | `fp-engine/tests/it/dsd_real_music.rs` (`#[ignore]`) | On the `.dsf` and `.dff` files of the real-music folder: each is analysed and played through the engine on an Offline device as DoP, native DSD and PCM, and the words that reach the device are compared with the raw bytes read from the file. `cargo test --release -p fp-engine --test it dsd_real_music:: -- --ignored --nocapture`. Never in CI; with no DSD file it passes with a note |
| On-device DSD | `fc-backends/tests/it/conformance.rs` (`#[ignore]`) | `native_dsd_on_a_real_device`: with `FAUSTE_NATIVE_DSD_DEVICE=alsa:hw:CARD=<card>,DEV=0` set to a DSD-capable ALSA device, it opens a native DSD stream at DSD64 and plays one second of DSD silence. `cargo test -p fc-backends --test it -- --ignored conformance::native_dsd_on_a_real_device`. Linux only; without the variable it passes with a note. Native DSD and DoP on a real converter have not been checked on hardware yet |
| Rate-cut play-out on a device | `fp-engine/examples/rate_cut_tail.rs` | Runs the engine on a real ALSA `hw:` device (card id `AUDIO` by default) through the project's backend and plays a few rate cuts (BR6 mid-file and at the file's end, BR8) between quiet 44.1 and 96 kHz tones (−36 dBFS), then a quiet native DSD64 tone ending with the default DSD silence and with none. At every stream close it reads the kernel's `delay` (`/proc/asound/<card>/pcm0p/sub0/status`) and the silence rendered after the last sound: a `delay` larger than that silence is sound the close discarded. `cargo run -p fp-engine --example rate_cut_tail -- [card] [buffer]` (`ROUNDS=n`). Linux only, never in CI. In a virtual machine with the converter passed through (QEMU's USB host), the guest's stream runs many times faster than real time, so its timings say nothing about real hardware |
| App | `fp-app/tests` | bootstrap, the locale registry and the message and variable parity of every locale, the view model, services (real analyzer and Offline engine), and the UI with `egui_kittest` (clicks, keys, context menu, drag targets, Settings, panic isolation) |

## Disk space

Dev builds keep only line tables (`debug = "line-tables-only"` for the
workspace crates, no debug info for dependencies, in `Cargo.toml`): file and
line stay in backtraces, and a test binary is about 7 MB instead of 540 MB.
Even so, Cargo never deletes what it built before, and `target/` grows by
gigabytes a day. `scripts/prune_target.py` deletes the executables and
incremental caches that no build has written for an hour, and all that belongs to crates that no
build has used for two days. It touches nothing else, and what is missing is
built again when it is needed. `--minutes` and `--days` change the times.

With the git hooks on, `pre-push` runs it when `target/` is over 10 GB.

Each crate's integration tests are one binary: `tests/it/main.rs` declares
every test file as a module, and the shared helpers live in
`tests/it/support` (`tests/it/common` in `fp-model`). A crate's tests link
once instead of once per file, so a full test build writes a few hundred
megabytes of executables, not tens of gigabytes. Run one file's tests with
`cargo test -p <crate> --test it <file>::`. A test that installs
process-wide state keeps its own binary next to `tests/it`: the panic hook
(`fp-app/tests/bootstrap.rs`, `crash_cap.rs`, `crash_cap_live.rs`) and a
global tracing subscriber (`fp-app/tests/remote.rs`,
`fp-remote/tests/bind_log.rs`, `osc_refusal_log.rs`,
`fp-engine/tests/decoder_priority.rs`), and a test that reads the log
through a scoped subscriber (`fp-control/tests/service_log.rs`: tracing
caches a callsite's interest when first hit, so another test logging the
same line first, with no subscriber, hides it). A new test file goes into
`tests/it` with a `mod` line in `main.rs`, unless it needs a process of its
own. In `fp-engine` the binary installs the `assert_no_alloc` allocator
once for the allocation audits; it only acts inside `assert_no_alloc` blocks.

## Conventions

- **TDD.** Write the test, watch it fail for the expected reason, then write
  the code. Bug fixes start with a failing test that reproduces the bug.
- Tests may use `unwrap`, `expect` and `panic` (`clippy.toml`); production
  code may not.
- Time is always passed in (`now: Instant`) so tests control it; no test
  sleeps to wait for audio.
- UI tests use `Harness::builder().with_step_dt(0.02)` so that two clicks
  fall within the double-click delay.
- kittest draws the interface inside an 8-point margin, so the shared
  harnesses' screen is 16 points narrower and shorter than their size.
  A test that measures a phone layout against a real width uses
  `support::harness_device`, which draws over the whole screen as eframe
  does on a device.
- The `test-hooks` feature of `fp-app` is enabled for its own tests through
  a self dev-dependency.
- A test never depends on the wall clock. An interface test that checks
  how soon a frame asks for the next one pins the clock with
  `AppUi::pin_clock_millis`: an idle interface waits until just after the
  clock's next second (`view::idle_wait`), so near the end of a second
  that wait is shorter than a frame. A test that counts the writes of the
  autosave first waits until every follow-up pass of the analysis (tags,
  bit rate, loudness) has answered, or a late answer writes a track's row.

## Fuzzing

`fuzz/` holds [cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz) targets
for every parser of untrusted input. It is a separate crate, excluded from
the workspace, and needs the nightly toolchain:

| Target | Input |
|---|---|
| `m3u`, `pls` | playlist files (`fp_store::playlist_io::parse_playlist`) |
| `cart_page` | cart page files, parsed and then imported into the model |
| `store_documents` | the same bytes as `config.json` and as the documents the import reads (`playlists.json`, `session.json`, `carts.json`), then the restore (the parsers of the one-time import, `fp_store::fuzz_documents`) |

```sh
rustup toolchain install nightly --profile minimal
cargo install cargo-fuzz --locked
cd fuzz && mkdir -p corpus/m3u && cargo +nightly fuzz run m3u corpus/m3u seeds/m3u -- -max_total_time=60
```

`fuzz/seeds/<target>/` holds a small versioned seed corpus: valid files of
each format (extended M3U with quoted attributes, `file:` URLs in UTF-8 and
Latin-1, Windows and relative paths, PLS, a cart page, and the four state
documents of a demo session). The working corpus (`fuzz/corpus/`) is not
versioned. The `fuzz` workflow starts from the seeds, runs each target for
five minutes every night and uploads any crash as an artefact.

The Windows GUI attribute (no console window) is not covered by tests: the
Windows packaging verifies it with the PE subsystem check
`scripts/check-windows-gui.sh` (CI runs its `--self-test` on Linux and Windows).

## Checks run in CI

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo llvm-cov --no-report --workspace --locked   # the tests, measuring coverage
cargo deny check          # licences, advisories, sources
```

fmt, clippy and tests run on Linux, Windows and macOS for pushes to `master`
and for every pull request; `cargo deny` and the release-bump check run on
Linux. A pull request that changes only documentation (`docs/`, `site/`,
`scripts/site/`, the Google Play listing in `packaging/android/play`, and
Markdown files outside `vendor/`) skips the Rust work. The `changes` job
decides; the Rust jobs other than the test matrix are skipped, and the test
matrix runs with its steps skipped (a matrix job skipped as a whole reports
one check under its unexpanded name, never the three required ones).
`deny` and the commit checks run as always. Skipped jobs count as passed
for the required checks, and the pages workflow still checks the guide and
the site. Pushes to `master` run everything, and so does a pull request
when the filter fails or lists more than 2900 files.

Every job has a timeout (`timeout-minutes`, about three times its usual
length), so a stalled mirror, emulator or server fails it in minutes. The
Ubuntu packages come through `.github/actions/apt-install`, which keeps the
downloaded archives in the Actions cache: the runners' Ubuntu mirror is
sometimes very slow (49 MB in 42 minutes once). The archives are saved as
soon as the install ends, even if a later step fails. The first run on a
new package list has none yet: on a slow day the site build (60 min) or the
screenshot retake (45 min) can then hit its timeout during the install;
re-run it.

The tests run once, instrumented by `cargo-llvm-cov`. Each system writes an
LCOV report with paths relative to the repository root and hit counts capped
at 2147483647 (SonarQube reads them as 32-bit integers, and the true-peak
loop runs billions of times), and the `sonarqube` job hands the three to SonarQube Cloud (`sonar-project.properties`), which
merges them, so code built only on Windows or macOS counts too. The analysis
is informative: it never blocks a pull request, and pull requests from forks
and Dependabot, which get no `SONAR_TOKEN`, skip it. Locally:

```sh
rustup component add llvm-tools-preview && cargo install cargo-llvm-cov --locked
cargo llvm-cov --workspace --html   # target/llvm-cov/html/index.html
```
