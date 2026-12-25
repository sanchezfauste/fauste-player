# The shared audio libraries from Fauste Core — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Fauste Player uses `fc-backends`, `fc-decode` and `fc-dsp` of Fauste Core 0.3.0 in place of its own copies, with no change of behaviour.

**Architecture:** Fauste Core was extracted from this repository with its history. The three crates change origin: from paths to a release tag. The ramps and the resampler of `fp-engine` are there too, and `fp-engine` re-exports them.

**Tech Stack:** Cargo git dependencies by tag.

**Spec:** [the design of Fauste Core](https://github.com/sanchezfauste/fauste-core/blob/master/docs/superpowers/specs/2026-12-24-fauste-core-design.md), §5 and §6 step 3.

## Global Constraints

- No change of behaviour: only crate names and the names of four threads (`fp-…` to `fc-…`).
- Every line that names Fauste Core has the same tag, the `symphonia-format-mkv` patch included.
- No other dependency changes its version in `Cargo.lock`.
- Every test that leaves this repository is in Fauste Core.
- `deny.toml` allows that one git source.

## Review Focus

- The Flatpak builds with no network: its sources must include the git dependency and both patched copies.
- A Matroska file seeks to the right place: the patch must be the one in use, not the published crate.
- The release bump: `release-please-config.json` must not name crates that are gone.
- The notices still list `opus-decoder` and `symphonia-format-mkv`.
- Android and Windows compile code that Linux does not.

---

### Task 1: The code

- [x] Record the names of every test before the change.
- [x] Compare the three crates, the two vendored ones, `ramp.rs` and `resample.rs` with Fauste Core line by line.
- [x] Remove them, change the manifests, the CI features (`fp-app/jack` in place of `fp-backends/jack`), `deny.toml`, Dependabot and the release bump.
- [x] Run the whole suite, and compare the test names with those of before and those of Fauste Core.

### Task 2: The packages

- [x] Generate the Flatpak sources and build with no network.
- [x] Generate the notices; run the package script tests and the release bump check.
- [x] Lint for Linux, Windows and Android.

### Task 3: The documents

- [x] README, `CLAUDE.md`, the technical documentation, the user guide's native DSD check, the note in the main spec.

## Rulings during the work

- **The ramps and the resampler move in the same change.** Fauste Core's copies are the same files; leaving them would keep two copies of the code. Cost if wrong: one line in `fp-engine/src/lib.rs`.
- **`decoding.md` and `dsp.md` leave, `backends.md` keeps what is of Fauste Player** (the default audio system, the routes, the builds). Two copies of a page drift apart. Cost if wrong: restore them from the history.
- **Dependabot ignores `fc-*`.** It would change one line at a time, and every line must name the same release. Cost if wrong: updates are noticed later.
- **One Monkey's Audio fixture moves to `fp-analysis`**, whose tag test read it from `fp-decode`.
