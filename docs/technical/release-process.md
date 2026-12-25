# Release process

## Conventions

- **Versions:** [Semantic Versioning 2.0.0](https://semver.org/spec/v2.0.0.html).
  Before 1.0.0, a breaking change or a feature bumps the minor version
  (`bump-minor-pre-major`), and a fix bumps the patch. The first release
  after the 0.1.0 baseline is 0.2.0 (`bootstrap-sha` marks where its
  changelog starts).
- **Commits:** [Conventional Commits 1.0.0](https://www.conventionalcommits.org/en/v1.0.0/).
  The subject is `type(scope)!: summary`:

| Type | Use | In the changelog |
|---|---|---|
| `feat` | a new capability | Features |
| `fix` | a bug fix | Bug Fixes |
| `perf` | a performance change | Performance |
| `refactor` | a code change without a behaviour change | Code Refactoring |
| `docs` | documentation | Documentation |
| `build` | build system, dependencies | Build System |
| `revert` | reverts a commit | Reverts |
| `test`, `ci`, `style`, `chore` | tests, CI, formatting, maintenance | hidden |

Scopes are crate or area names: `model`, `store`, `engine`, `backends`,
`decode`, `dsp`, `analysis`, `app`, `ui`, `ci`, `docs`, and `deps` for dependency updates. A breaking change adds `!`
after the type or scope, or a `BREAKING CHANGE:` footer.

Enable the local hook once per clone:

```sh
git config core.hooksPath .githooks
```

CI checks the PR title (`amannn/action-semantic-pull-request`) and every
commit subject (`scripts/check-commits.sh`). Reword git's default
`Revert "…"` subject to `revert: …`. The local hook lets `fixup!` and
`squash!` commits through so they can be autosquashed, but CI rejects them,
so squash before pushing.

## Repository setup (once)

- **Settings → Actions → General:** enable *Allow GitHub Actions to create
  and approve pull requests*, or release-please cannot open its PR.
- Optionally add a secret **`RELEASE_PLEASE_TOKEN`** (a fine-grained PAT or a
  GitHub App token with *contents* and *pull requests* write access). PRs
  opened with the default `GITHUB_TOKEN` do not trigger other workflows, so
  without it CI does not run on the release PR. In that case, close and
  reopen the PR, or push an empty commit to it, to run CI.
- CI also runs `scripts/check-release-bump.sh` on every push: it applies
  release-please's own updater to a scratch copy and checks that `Cargo.lock`
  stays consistent for `--locked` builds.

## Dependency updates

Dependabot (`.github/dependabot.yml`) opens weekly pull requests for the Cargo
dependencies and for the GitHub Actions. Their titles are `build(deps): bump …`
and `ci(deps): bump …`, which the commit checks and release-please accept.

- The egui crates (`egui*`, `epaint`, `emath`, `ecolor`) get their patch
  releases together in one pull request; a new minor version is moved by
  hand with `eframe` (below).
- Patch updates of every other crate arrive in one pull request.
- Every minor and major update of every other crate has its own pull request,
  because before 1.0 a minor release may break the API.
- The GitHub Actions update in one pull request.

Like any pull request they merge once CI is green on every OS. The crates
of Fauste Core (`fc-*`) and `symphonia-format-mkv`, which comes from it, are
ignored: they move together, by hand (see [Fauste Core](#fauste-core)). Ignored crates get no Dependabot security pull requests either; `cargo deny
check` in CI still reports their advisories.

`eframe` is ignored because `vendor/eframe`, a patched copy, replaces it, and so are the
minor and major updates of the other egui crates (`egui*`, `epaint`,
`emath`, `ecolor`, which includes `egui_extras`, `egui_kittest` and
`egui-phosphor`): a new egui minor version needs the matching eframe, which
Dependabot cannot bring, so its pull requests would leave two egui versions
in the build. Move them by hand: carry the eframe patch over to the new
release (see its `VENDORED.md`), raise every egui crate in the workspace
`Cargo.toml` together, and check the release notes for changes in the look
(egui 0.38, for example, started to pad and stripe tables, which the theme
turns off). Their patch releases still arrive in the egui group.

### Fauste Core

The audio output, the decoding and the signal processing come from
[Fauste Core](https://github.com/sanchezfauste/fauste-core) by release tag, so
nothing there reaches Fauste Player until its tag is changed here. To
update:

1. change the tag in **every** line of the workspace `Cargo.toml` that names
   that repository, the one in `[patch.crates-io]` included;
2. run `cargo update -p fc-decode` and check that `Cargo.lock` names one
   version of Fauste Core;
3. read its changelog, and run the whole suite here.

A bug in those crates is fixed there first, with its test and a release, and
reaches Fauste Player with the new tag. The commit here says what the
operator notices (`fix(decode): …`), since Fauste Core's changelog is not in
these release notes.

To work on both at once, point Cargo to a local copy in
`.cargo/config.toml`, and do not commit it:

```toml
[patch."https://github.com/sanchezfauste/fauste-core"]
fc-decode = { path = "../fauste-core/crates/fc-decode" }
```

## How a release happens

1. Commits land on `master`.
2. The `release-please` workflow keeps a **release PR** open, titled
   `chore: release X.Y.Z`. It bumps:
   - `workspace.package.version` in `Cargo.toml`;
   - the version of every workspace crate in `Cargo.lock` (so `--locked`
     builds keep working);
   - `.release-please-manifest.json`;
   - `CHANGELOG.md`, generated from the commits.
3. Merging the release PR tags `vX.Y.Z` and publishes a GitHub release with
   those notes.
4. In the same workflow run, `release-build.yml` builds and uploads one
   archive per target, each with a `.sha256`:

| Target | Runner | Archive |
|---|---|---|
| `x86_64-unknown-linux-gnu` | ubuntu-22.04 (glibc 2.35) | `.tar.gz` |
| `aarch64-unknown-linux-gnu` | ubuntu-22.04-arm | `.tar.gz` |
| `x86_64-pc-windows-msvc` | windows-latest | `.zip` |
| `x86_64-apple-darwin` | macos-latest (cross-compiled) | `.tar.gz` |
| `aarch64-apple-darwin` | macos-latest | `.tar.gz` |

Each archive holds `fauste-player[.exe]`, `README.md`, `CHANGELOG.md`,
`licenses/Inter-OFL.txt`, `licenses/Phosphor-MIT.txt` and
`licenses/THIRD-PARTY.html` (generated by
`cargo-about` from `about.toml` and `about.hbs`).

Releases created with `GITHUB_TOKEN` do not trigger other workflows, so the
build runs as a job of the release-please workflow, not on a
`release: published` event.

## The website

`pages.yml` builds the website, the landing page and privacy policy in
`site/` plus the user guide (`docs/user`, an mdBook, and its translations
in `docs/i18n`), and deploys it to GitHub Pages at
<https://sanchezfauste.com/fauste-player/>: the landing page and privacy
policy at the root and each translation under `/<lang>/`, the guide under
`/guide/` and each translation under `/guide/<lang>/`. The landing page's
download links are filled, in every language, from the latest release by
`scripts/site/build.sh`, so the site is rebuilt on every release: the
release-please workflow calls `pages.yml` in a `site` job after
`binaries`. It also runs when `master` changes the guide, the site or the
scripts, and by hand. Pull requests touching those paths build the site and
run `scripts/site/check-links.sh` and `scripts/site/check-translations.sh`
without deploying. Every run first tests the site scripts:
`python3 -m unittest discover -s scripts/site/tests -p 'test_*.py'` and
`node --test 'scripts/site/tests/*.test.js'`.

### The landing page in other languages

The landing page and the privacy policy are published in English and in
every language of the guide, and unlike the guide they never lag behind
English.

- **Files:** `site/index.html` and `site/privacy.html` are templates. Their
  texts live in `site/locales/<lang>.toml`, one table per page (`[index]`,
  `[privacy]`) plus `[common]`. `en.toml` is the only source; values may
  hold inline HTML but no placeholders, and a link inside a sentence is
  split into `-before`, `-link` and `-after` so a translation can reorder
  it. A translation also holds `language`, `name` and `label` (as in the
  guide's `translation.toml`), the AI notice of each page (`notice`,
  `privacy-notice`, which says the English version prevails),
  `english-link`, and `[source-hash]`: per table, the SHA-256 of the English
  texts it was made from (`python3 scripts/site/landing.py hash` prints the
  current ones).
- **The rule:** a pull request that changes `en.toml` updates every
  translation in the same pull request, generated with AI, with the new
  hashes. A change to the templates alone needs no translation. A new
  guide language needs its `site/locales/<lang>.toml` in the same pull
  request.
- **Rendering:** `scripts/site/landing.py build`, called by `build.sh`,
  fills `{{ table.key }}` with a text (`{{ attr:… }}` escapes it for an
  attribute) and build values such as `{{ root }}`, `{{ guide }}`,
  `{{ menu }}` and `{{ notice }}`, and fails on an unknown or missing name.
  A translated page links to the guide in its language, shows its own main
  screen when the build has it (else the English one), the Snap Store and
  Microsoft Store badges in its language when the store draws one
  (`SNAP_BADGES` and `MSSTORE_BADGES` in `landing.py`; else the English
  one), and carries the AI
  notice in its HTML. Every page lists the others with
  `<link rel="alternate" hreflang>` under the published address
  (`FAUSTE_SITE_URL` overrides it).
- **The language menu:** a `<details>` list of plain links in the header,
  so it works without JavaScript. `site/landing-language.js` stores a
  choice made in it and, on an English page, opens the visitor's language
  through `docs/book-assets/site-language.js`, the same decision and stored
  choice as the guide (see "The visitor's language" below).
- **The check:** `scripts/site/check-translations.sh` fails when
  `site/locales` and `docs/i18n` hold different languages, when a
  translation lacks its metadata, has other keys than `en.toml`, contains a
  placeholder, differs from `translation.toml` in `name` or `label`, or was
  made from older English texts (the message prints the expected hash);
  given a built site, also when a translated page lacks its `lang`, notice
  or menu.

### The screenshots

`docs/images` holds the English screenshots; they are the default and what
a plain local build shows. On every publish `pages.yml` runs
`scripts/site/localized-screenshots.sh`, which calls
`scripts/site/screenshots.sh --lang <locale> --out <dir>` for English and
each translation, mapping a guide language to the interface locale of
`crates/fp-app/locales` that starts with its code (`es` to `es-ES`, `pt` to
`pt-PT`; a language with no locale keeps the English images). The images are
never committed. `build.sh` receives them through `FAUSTE_SHOTS_DIR`
(`<lang>/main-screen.png`, `<lang>/guide/*.png`): the English ones replace
`images/` in the site, the others go to `images/<lang>/`, and
`guide.py images` points each translated page at its own copy, or leaves the
English link when that screenshot is missing. Pull requests take only the
Spanish set, as a smoke test of the pipeline; the workflow caches the Rust
build, which is done once for all languages.

`docs/images` itself is kept up to date by `.github/workflows/screenshots.yml`.
On a push to `master` that touches `crates/fp-app/src/ui`, the locales,
`crates/fp-app/examples/demo_session.rs` or the screenshot scripts (and on
`workflow_dispatch`), it runs `scripts/site/screenshots.sh --out`, then
`scripts/site/compare-screenshots.sh --apply --prune`, which compares each
PNG with ImageMagick (`compare -metric AE -fuzz 5%`, tolerating 50 pixels:
both are options) so that font antialiasing noise is ignored, and copies
only the images that changed. Regions that change on every run (the
top-bar clock, remaining and elapsed times, meters, the playhead and the
playing cart's sweep) are painted black on both images first, from the
rectangles in `scripts/site/screenshot-masks.txt` (`<image> x,y,w,h`;
update it after a layout change, checking that two runs of
`screenshots.sh --out` compare equal). `--prune` removes only
`main-screen.png` and `guide/*.png`, never other images. If any did, the workflow force-pushes the
branch `docs/retake-screenshots` and opens or updates one pull request,
"docs: retake screenshots", listing them; when nothing differs any more it
closes that pull request with a comment. The work is split in two jobs: `shots` (read-only, no
stored credentials) builds, takes and compares the screenshots and uploads
them as an artifact; `publish` (`contents: write`, `pull-requests: write`,
no build) downloads it and does the commit, the push and the PR. Two runs
never overlap (concurrency group `screenshots`). With the default
`GITHUB_TOKEN`, the repository setting Settings, Actions, General, "Allow
GitHub Actions to create and approve pull requests" must be on, and pull
requests it opens trigger no workflows, so CI does not start by itself:
close and reopen the PR. Alternatively add a repository secret
`SCREENSHOTS_TOKEN` (a fine-grained token with contents and pull requests
write access), which the workflow uses when present and which needs
neither the setting nor the reopening. Look at the images before merging. `docs/i18n` is never
touched. Locally: `scripts/site/screenshots.sh --out /tmp/new` and
`scripts/site/compare-screenshots.sh /tmp/new` list the differences;
`--apply` copies them into `docs/images`.

### The guide in other languages

The English guide in `docs/user` is the only source: pull requests change
English only. The translations are generated with AI and regenerated before
each release, never edited by hand in between. The one mechanical exception:
a pull request that moves, renames or deletes an image in `docs/images` also
updates the image links in `docs/i18n`, so the translated guides keep
building.

- **Languages:** the folders of `docs/i18n`: `es`, `ca`, `de`, `eu`, `fr`,
  `gl`, `it`, `nl`, `pl` and `pt` (European Portuguese), the languages of
  the interface. `docs/i18n/<lang>/` mirrors `docs/user`: the same file
  names, the same `SUMMARY.md` entries (targets, order and nesting), the
  English heading ids (`{#id}` after each translated heading), and
  image links one level deeper (`../../images/…`); the committed images are
  English, and the published site replaces them (see "The screenshots";
  the Android page's `<img src="../../images/android/…">` keeps that form,
  so `guide.py android-images` finds it).
- **Metadata:** `docs/i18n/<lang>/translation.toml` holds the language tag,
  its name in the language menu, the book title, the menu label,
  `source-commit` (the full hash of the `master` commit whose `docs/user`
  was translated) and `source-version` (its `git describe --tags`), and the
  notice text (`{version}` and `{commit}` placeholders) with the label of
  the link to the English page.
- **The notice:** every translated page says, in its language, that it was
  translated with AI from the English guide, may contain errors, names the
  version and commit, and links to the same page in English.
  `docs/book-assets/language-menu.js` adds it at the top of each page; the
  start page (`README.md`) also has it in its source, as
  `<div class="ai-notice" role="note">…</div>` linking to `../index.html`,
  so it shows without JavaScript. That link targets the built site (the
  English start page next to the translation's folder); on GitHub's file view
  it is dead.
- **The language menu:** the same script adds a globe button to the top bar
  of every book, English included. It links to the same page in each
  language, or to that language's start page when the page does not exist
  there yet (an English page added after the last regeneration).
- **The visitor's language:** an English page sends the visitor to the
  same page in their language (the start page when it has no such page).
  `docs/book-assets/site-language.js`, shared with the landing page,
  decides: `?lang=en` stores English and stays; a stored choice
  (`localStorage`, `fauste-player-guide-language`) wins, English staying
  and a translation being opened, and an unknown stored code counts as no
  choice; with nothing stored, the first tag of `navigator.languages` that
  is English (stay) or has a translation (`pt-BR` and `pt-PT` match `pt`)
  decides. Choosing a language in the menu, or the notice's link to
  English, stores the choice, so it is kept on every page of the guide and
  the landing page; links to English carry `?lang=en`, so the page they open
  stays in English even where storage is blocked (there, the next English
  page reached by a plain link may redirect again, since nothing could be
  stored). Translated pages never redirect, and
  nothing moves without JavaScript, so crawlers see the English page. The
  decision is unit-tested with `node --test 'scripts/site/tests/*.test.js'`.
- **The build:** `scripts/site/build.sh` calls `scripts/site/guide.py build`,
  which copies `docs/` to a staging folder, writes
  `book-assets/languages.js` (the languages, each one's pages, the notice)
  for each book, and runs mdBook with `src`, `language` and `title`
  overridden (`MDBOOK_BOOK__…` variables). `docs/book-assets/languages.js` in
  the source tree is an English-only stub, so a plain `mdbook build docs`
  or `mdbook serve docs` works (without the menu); the script overwrites it
  in the staging copy. The edit link of a translated
  page points at `docs/i18n/<lang>/`.
- **The check:** `scripts/site/check-translations.sh [<site>]` fails when a
  translation's files or `SUMMARY.md` entries differ from `docs/user` at its
  `source-commit` (not at `HEAD`, so English-only pull requests stay
  green), when the metadata is incomplete or `source-commit` is not an
  ancestor of `HEAD`, when the start page lacks the notice with the right
  version and commit, or, given a built site, when a translated page is not
  marked with its language or lacks the menu and notice script. It needs the
  git history (`pages.yml` checks out with `fetch-depth: 0`).

### Regenerating the translations before a release

Do it on a `docs/…` branch from an up-to-date `master`, before merging the
release PR, so the release ships a current guide in every language.

1. List what changed since each translation:
   `python3 scripts/site/guide.py changed [<lang>…]` prints the English pages
   added, modified or deleted since its `source-commit`
   (`git diff --name-status <source-commit> HEAD -- docs/user`).
2. For each language, translate the changed pages with AI from `docs/user`
   at the branch's base commit (`git merge-base HEAD origin/master`):
   - keep code, keys, file paths, commands and links unchanged; image links
     become `../../images/…`;
   - use, for every interface label, the exact text of the app's locale file
     (`crates/fp-app/locales/<locale>/main.ftl`), so the guide matches the
     screen;
   - translate headings, and give every heading below the title the id of
     its English heading (`## Ajustes {#settings}`), so links to anchors stay
     unchanged and the language menu keeps the anchor;
   - copy new pages and `SUMMARY.md` entries, delete removed ones.
3. Set `source-commit` to that base commit (a `master` commit, so rebasing
   the branch does not invalidate it) and `source-version` to
   `git describe --tags <source-commit>`, and update the version and commit
   in the notice of `README.md`.
4. Build and check:
   `scripts/site/build.sh target/site && scripts/site/check-links.sh target/site && scripts/site/check-translations.sh target/site`.
5. Commit as `docs(user): regenerate the <language> guide` (one commit per
   language or one for all) and open the pull request.

To add a language, create `docs/i18n/<lang>/` with a `translation.toml`
(copy one and translate its strings) and a full translation made as in
step 2, then add the language to the list above.

One-time step for the maintainer: **Settings → Pages → Source: GitHub
Actions**.

## Rebuilding the assets of a release

Run **Actions → release-build → Run workflow** with the tag (for example
`v0.2.0`). The assets are uploaded again with `--clobber`. The website's
download links do not change by themselves: run **Actions → pages → Run
workflow** afterwards if the asset names changed.

## Building an archive locally

```sh
cargo install cargo-about --locked --features cli   # optional outside CI
scripts/package-release.sh x86_64-unknown-linux-gnu  # → dist/fauste-player-<v>-<target>.tar.gz
```

The Windows release build is a GUI program (`windows_subsystem = "windows"`
in `main.rs`, active only for `windows` without `debug_assertions`), so it
opens no console window. `scripts/package/windows.sh` runs
`scripts/check-windows-gui.sh` on `fauste-player.exe` and fails the job when
the PE Subsystem field is not 2 (GUI); CI runs that script's `--self-test`
(a synthetic header) on Linux and Windows. Debug builds keep their console, so
`cargo run` still prints logs and `--version`. In a release build,
`--version`, `--help` and start-up errors appear in a message box
(`cli::emit`).

## Before merging a release PR

- CI is green on all three OSes, and `cargo deny check` passes.
- The changelog reads well; edit the release PR if needed.
- A manual smoke test on at least one OS: the four players play, a segue
  overlaps, CUE works, and a restart restores paused positions.

## Packaging (Phase 5)

`release-build.yml` attaches these packages to every release, each with a
`.sha256`:

| Job | Produces | Script |
|---|---|---|
| `build` (Linux matrix entries, ubuntu-22.04 and 22.04-arm) | archive, `.deb` (cargo-deb), `.rpm` (cargo-generate-rpm), AppImage (appimagetool) | `scripts/package-release.sh`, `scripts/package/linux.sh` |
| `build` (Windows) | archive, `.msi` (cargo-wix, WiX Toolset v3) | `scripts/package/windows.sh` |
| `build` (macOS entries) | archives per architecture; each also keeps its binary as a one-day artefact | `scripts/package-release.sh` |
| `macos-dmg` | universal `.app` (lipo of the two `build` binaries, `PREBUILT_DIR`) in a `.dmg`; it compiles an architecture only when its build failed | `scripts/package/macos.sh` |
| `flatpak-sources`, `flatpak`, `flatpak-release` | `cargo-sources.json` (flatpak-cargo-generator), then the bundle built offline with flatpak-builder | `packaging/flatpak/com.sanchezfauste.FaustePlayer.yml` |
| `android` | `fauste-player-<version>-android.apk` and `.aab` (cargo-ndk, Gradle), uploaded only with the Android release key; tags made before the job are skipped | `scripts/package/android.sh release` |
| `stores` (separate workflow, `stores.yml`) | the Microsoft Store MSIX, the snaps, the Flathub update, WinGet and the AUR (see "Stores") | `scripts/package/msix.sh`, `snap/snapcraft.yaml`, `scripts/package/snap-build.sh`, `scripts/package/flathub-manifest.py`, `scripts/package/aur.sh` |
| `unsigned-note` | a section in the release notes listing the installers built without their signing secrets, with a link to the user guide's instructions (added once) | `release-build.yml` |

**Shared metadata** lives in `packaging/`, with one application id,
`com.sanchezfauste.FaustePlayer`:
- the icons (SVG, PNG sizes, `.ico`). `fauste-player.svg` is the source: after
  changing it, run `scripts/package/icons.sh` (inkscape and ImageMagick) and
  commit the regenerated PNGs and `.ico` (and the MSIX logos and the Google
  Play icon and feature graphic it also writes). The window icon, the
  packages, the `.icns` and the website favicon all read these files;
- the Google Play listing (`packaging/android/play`, see "Stores");
- the desktop entry;
- the AppStream metainfo. It carries no version: `scripts/package/metainfo.sh`
  adds the one being packaged;
- `Info.plist` and the WiX source.

**Build rules:**
- Every Linux package ships the archive's binary (built with `jack`; see
  [backends](backends.md)), so the packages and the archive never differ.
- The deb's dependencies are read from the binary. The build therefore runs on
  the oldest supported image, ubuntu-22.04, and CI's `release-baseline` job
  builds all three Linux packages on every push.
- Tools fetched while packaging are pinned and checked before they run:
  appimagetool is release 1.9.1 (SHA-256 per architecture in
  `scripts/package/linux.sh`), flatpak-cargo-generator a fixed commit of
  flatpak-builder-tools (SHA-256 in `scripts/package/flatpak-cargo-sources.sh`),
  cargo-about for the builds outside `package-release.sh` release 0.9.2
  (SHA-256 per architecture in `scripts/package/notices.sh`), and the snap's
  rustup-init release 1.29.2 (SHA-256 per architecture in
  `snap/snapcraft.yaml`). Bump each together with its checksums.

**Local builds:**
- Linux: `scripts/package/linux.sh x86_64-unknown-linux-gnu [version] [deb,rpm,appimage]`.
- Windows: `scripts/package/windows.sh x86_64-pc-windows-msvc`, in Git Bash
  with cargo-wix and WiX v3.
- macOS: `scripts/package/macos.sh`.

**Dry run:** a pull request that touches `packaging/`, `scripts/package*`
or `release-build.yml` runs `release-build` as a dry run: it builds every
package, including the MSI, the dmg and the Flatpak, and uploads nothing.
The store-only files (the MSIX, the AUR recipe, the Flathub manifest
script) and the Google Play listing (`packaging/android/play`) do not
start it.
The same run can be started by hand with `dry_run` checked and any ref as
`tag`.

**Superseded runs:** a new push to a pull request cancels the CI run,
the commit check and the dry run it replaces. Runs on `master` and release
builds are never cancelled. Editing only the PR description runs no check,
and editing the title re-checks only the title.

### Signing (optional secrets)

| Secret | Used for |
|---|---|
| `WINDOWS_CERT_PFX` (base64 of a `.pfx`), `WINDOWS_CERT_PASSWORD` | signtool signs `fauste-player.exe` inside the MSI and the MSI itself, with an RFC 3161 timestamp |
| `APPLE_CERT_P12` (base64 of a *Developer ID Application* `.p12`), `APPLE_CERT_PASSWORD` | codesign with the hardened runtime, for the app and the dmg (without it the app gets an ad-hoc signature, so Gatekeeper offers *Open Anyway* instead of reporting it damaged) |
| `APPLE_ID`, `APPLE_TEAM_ID`, `APPLE_APP_PASSWORD` (app-specific password) | notarytool notarisation, then stapling the ticket to the dmg |
| `ANDROID_KEYSTORE` (base64 of a `.jks`), `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD` | the Android release key: the `android` job signs the APK and AAB with it and uploads them |

- **Android:** without `ANDROID_KEYSTORE` the APK is built (signed with
  the debug key) but never uploaded: Android refuses to update an app
  signed with another key, so a debug-signed APK would strand its users.
  Make the key once and keep it safe (losing it means users must
  uninstall to update):
  `keytool -genkeypair -keystore fauste-release.jks -alias fauste -keyalg RSA -keysize 4096 -validity 36500`,
  then `base64 -w0 fauste-release.jks` is the secret. The `versionCode` is
  major × 1 000 000 + minor × 1 000 + patch (`android.sh --self-test`;
  a minor or patch of 1000 or more is refused). A pre-release shares its
  release's code, so never upload a pre-release AAB to a store. Some of
  the four secrets without the others fail the job (a misspelt secret
  never publishes a debug-signed APK), and the job checks the APK's signer
  before uploading it. Pull request dry runs never see the key.
- **Without these secrets** the packages are built unsigned. The getting
  started guide explains the SmartScreen and Gatekeeper prompts users then
  see.
- **Portable archives** are never signed.
- **Passing the secrets:** release-please passes them to `release-build`
  with `secrets: inherit`.

## Stores

`stores.yml` publishes every release to the app stores and package
repositories. release-please calls it in a `stores` job after `binaries`,
because WinGet and the AUR read the release's assets (the MSI, the Linux
archives). It can be run by hand (**Actions → stores → Run workflow**) with
an existing release tag, with `dry_run` to build and check without
publishing, and with `only` (for example `msstore`, or `snap,aur`) to
build and publish to those stores alone, to re-run one store after a
failure without publishing the others again. Every job builds from the tag, so the tag must carry the store
packaging: the workflow refuses other tags, and tags made before it
(v0.10.0 and earlier).

| Job | Store | What it does | Publishes when |
|---|---|---|---|
| `msstore` | Microsoft Store | builds an unsigned MSIX (`scripts/package/msix.sh`; the Store signs it) and submits it with the Microsoft Store CLI (`msstore publish`); when the secrets are missing or the submission fails, the job stays green with a warning, and the run's summary links the `msix` artefact to upload by hand | the `MSSTORE_*` secrets and variables are set |
| `snap` | Snap Store | builds `snap/snapcraft.yaml` on amd64 and arm64 in LXD (`scripts/package/snap-build.sh`, see "Snap Store outages" below), uploads and releases it (`snapcore/action-publish`), and on a release (not a pre-release) sends the amd64 snap's summary, description, title, licence and icon to the store listing (`snapcraft upload-metadata --force`) | `SNAPCRAFT_STORE_CREDENTIALS` is set |
| `google-play` | Google Play | checks the listing in `packaging/android/play` (`scripts/package/play-listing.py check` and its tests), downloads the release's signed `fauste-player-<version>-android.aab` (checking its `.sha256`) and uploads it to one track with the release notes of `changelogs/default.txt` (`r0adkll/upload-google-play`), then updates the store listing from the same folder: texts, icon, feature graphic and phone screenshots (fastlane's `supply`, pinned with every gem it runs by `packaging/android/fastlane/Gemfile.lock` and installed without the key; it is given the release's track and `versionCode`, from `android.sh --version-code`, and sends only the images that changed) | `GOOGLE_PLAY_SERVICE_ACCOUNT_JSON` is set |
| `flathub` | Flathub | writes the Flathub manifest (`scripts/package/flathub-manifest.py`: the in-tree manifest with the release's git tag and commit as its source) and `cargo-sources.json`, lints both with `flatpak-builder-lint`, and opens a pull request on `flathub/com.sanchezfauste.FaustePlayer` | `FLATHUB_TOKEN` is set |
| `winget` | WinGet | opens a pull request on `microsoft/winget-pkgs` with the release's MSI (`vedantmgoyal9/winget-releaser`) | `WINGET_TOKEN` is set |
| `aur` | AUR | writes the `fauste-player-bin` PKGBUILD from `packaging/aur/PKGBUILD.in` (`scripts/package/aur.sh`, with the checksums of the release archives), checks it with `makepkg --printsrcinfo` and `namcap`, and pushes it | `AUR_SSH_PRIVATE_KEY` is set |

- **Pre-releases** (a version with `-`) go only to the Snap Store's `beta`
  channel; the other stores skip them.
- **Dry run:** a pull request that touches `snap/`, `packaging/`, the store
  scripts or `stores.yml` builds the MSIX, lints the Flathub manifest,
  checks the Google Play listing (and installs the fastlane that uploads
  it) and the PKGBUILD, and publishes nothing. It builds the snaps only when
  it changes what goes into them: `snap/`, `packaging/linux`,
  `packaging/icons`, `metainfo.sh`, `notices.sh`, `snap-build.sh` or
  `stores.yml` (the `plan` job lists the pull request's files); a change to
  the locales or the Play listing alone skips them.
- **Snap Store outages:** snapd, LXD, snapcraft and the build's base and SDK
  snaps all come from the Snap Store, which is often unreachable.
  `scripts/package/snap-build.sh setup` retries each install with a growing
  wait (6 attempts, about 15 minutes; `SNAP_STORE_ATTEMPTS`,
  `SNAP_STORE_DELAY`, `SNAP_STORE_TIMEOUT`), uses LXD and snapcraft as they
  are when installed (a refresh needs the store too), and exits 75 when the
  store stays down; `build` exits 75 when snapcraft fails with a store
  error at the end of its log. On a pull request that is a warning and a
  "not checked" note in the run's summary, and the job passes: the outage
  says nothing about the change. Any other failure stays red. On a release
  the job fails: re-run it with `only: snap` when the store is back.
- **Timeout:** a snap job stops after 60 minutes (a build takes about 10,
  plus the waits for the store): when the snap servers stall, snapcraft
  otherwise waits silently for hours. Re-run the job.
- **Google Play** takes the bundle `release-build.yml` built and signed (the
  `binaries` job runs before `stores`), never a rebuild: a release made
  without the Android release key has no bundle, and the job fails. A
  pre-release shares its release's `versionCode`, so it never goes to Play.
- **Shared metadata:** the snap, the Flathub build and the stores' listings
  read the AppStream metainfo (`packaging/linux/com.sanchezfauste.FaustePlayer.metainfo.xml`),
  whose screenshots point at `docs/images` on `master` (the Snap Store takes
  only its texts: the icon comes with `snapcraft upload-metadata`, the
  screenshots are uploaded by hand; see "Snap Store" below). The MSIX logos in
  `packaging/windows/msix/Assets` are rendered by `scripts/package/icons.sh`.
- **Toolchain:** the snap's `rust-deps` part installs the version
  `rust-toolchain.toml` pins, with rustup. The Flatpak and Flathub builds use
  the SDK's `rust-stable`.
- **Notices:** the snap, the Flatpak and Flathub ship `THIRD-PARTY.html`
  from `scripts/package/notices.sh` (cargo-about) where the About window
  looks for it. The Flatpak and Flathub builds are offline, so CI writes it
  next to `cargo-sources.json` and the manifest lists it as a file source.
- **Builds without a store:** on a release the MSIX, the snaps, the Flathub
  manifest and the PKGBUILD are built and checked even for stores not set up
  yet, so a packaging break shows on the release run before it matters.

### Secrets and variables

Set under **Settings → Secrets and variables → Actions**. Secrets hold
credentials; variables hold public identifiers.

| Name | Kind | Value |
|---|---|---|
| `MSSTORE_TENANT_ID`, `MSSTORE_CLIENT_ID`, `MSSTORE_CLIENT_SECRET` | secrets (optional) | the Microsoft Entra application linked to Partner Center (see below); without them the release is uploaded by hand |
| `MSSTORE_SELLER_ID` | secret (optional) | Partner Center → Account settings → Legal info → Seller ID |
| `MSSTORE_PRODUCT_ID` | variable | the Store ID of the app (`9N…`), Partner Center → Product identity |
| `MSSTORE_IDENTITY_NAME`, `MSSTORE_PUBLISHER`, `MSSTORE_PUBLISHER_DISPLAY_NAME` | variables | Package/Identity/Name, Package/Identity/Publisher (`CN=…`) and Package/Properties/PublisherDisplayName from Product identity |
| `SNAPCRAFT_STORE_CREDENTIALS` | secret | the output of `snapcraft export-login --snaps=fauste-player --acls=package_access,package_push,package_update,package_release -` (`package_update` also covers the listing update) |
| `SNAP_CHANNEL` | variable (optional) | the channel releases go to; default `stable` |
| `GOOGLE_PLAY_SERVICE_ACCOUNT_JSON` | secret | the JSON key of the Google Cloud service account invited to Play Console (see below) |
| `GOOGLE_PLAY_TRACK` | variable (optional) | the track every release goes to: `internal` (default), `alpha` (closed testing), `beta` (open testing) or `production` |
| `GOOGLE_PLAY_STATUS` | variable (optional) | the release status: `completed` (default; it goes out after Play's review) or `draft` (it waits in Play Console). Play accepts only `draft` until the app has been reviewed once |
| `FLATHUB_TOKEN` | secret | a token of a maintainer of `flathub/com.sanchezfauste.FaustePlayer` that can push branches and open pull requests there: fine-grained (*contents* and *pull requests* write) if the flathub organisation accepts fine-grained tokens, otherwise classic with `public_repo` |
| `WINGET_TOKEN` | secret | a classic token with the `public_repo` scope, of the account that owns the fork of `microsoft/winget-pkgs`; best a separate bot account (`WINGET_FORK_USER`), since `public_repo` on the maintainer's account can also push to this repository |
| `WINGET_IDENTIFIER`, `WINGET_FORK_USER` | variables (optional) | the package identifier (default `SanchezFauste.FaustePlayer`) and the fork's owner (default the repository owner) |
| `AUR_SSH_PRIVATE_KEY` | secret | a private SSH key whose public key is in the AUR account |
| `AUR_USERNAME`, `AUR_EMAIL` | variables (optional) | the author of the AUR commits |

### One-time setup per store

**Microsoft Store**
1. Register as an individual developer in
   [Partner Center](https://partner.microsoft.com/dashboard) (free for
   individuals) and create a new app, reserving the name *Fauste Player*.
2. Copy the Product identity values into the `MSSTORE_*` variables.
3. Under Account settings → User management → Microsoft Entra applications,
   create (or add) an application with the *Manager* role and a key; its
   tenant ID, client ID and key go into the `MSSTORE_*` secrets. An
   Individual account shows only the *Users* tab there, so it cannot add
   one. The secrets stay set: the workflow tries the submission anyway and,
   when it fails, falls back to a manual upload (step 6).
4. Make the first submission by hand: once the variables are set, run the
   workflow with `dry_run` for the latest release (one that carries the
   store packaging), download the `msix` artefact, and upload it in Partner
   Center together
   with the listing (description, screenshots, privacy policy URL
   `https://sanchezfauste.com/fauste-player/privacy.html`, from
   `site/privacy.html`, and age rating). The `runFullTrust` capability needs a short justification (a
   desktop program that opens audio devices and music files).
5. Once it is certified, later releases are submitted by the workflow; each
   still goes through certification. The workflow's `msstore publish`
   replaces any pending draft with a new submission made from the last
   published one, so listing edits are made in Partner Center after a
   release's submission, not left in a draft before it.
6. When the submission fails (the project's Individual account today) or
   the secrets are unset, the job warns and the `stores` run's summary
   links the `msix` artefact:
   download and unzip it, then in Partner Center open the app → **Update**
   → **Packages**, replace the package with the new `.msix` and **Submit
   for certification**. The listing stays as it is.

**Snap Store**
1. Create an account on [snapcraft.io](https://snapcraft.io) and register
   the name: `snapcraft register fauste-player`.
2. Export the credentials (see the table) into `SNAPCRAFT_STORE_CREDENTIALS`.
3. The first release passes an automatic review. Ask in the Snapcraft forum
   (store-requests) for the `alsa` and `removable-media` interfaces to be
   connected automatically; until then users run
   `snap connect fauste-player:alsa` for direct ALSA (bit-perfect) devices
   and MIDI, and `snap connect fauste-player:removable-media` for music
   under `/media`, `/run/media` and `/mnt` (the user guide says so). PulseAudio and PipeWire output work
   without it (`audio-playback`).
4. The listing's screenshots and featured banner are uploaded by hand on
   snapcraft.io (*Listing*): snapcraft sends only the icon, and the store
   reads neither from the metainfo. Screenshots: PNG, JPEG or GIF, 480×480
   to 3840×2160, aspect ratio between 1:2 and 2:1, at most 2 MB (the ones
   in `docs/images` that fit: `main-screen.png`, `guide/tag-editor.png`,
   `guide/settings-*.png`). Banner: PNG or JPEG, 3:1, 720×240 to
   4320×1440, at most 2 MB. Re-upload them after a visible UI change. The
   icon (40×40 to 512×512, 1:1) comes from the snap on every release; the
   store's "Update metadata on release" refreshes the texts only.

**Google Play**

The listing lives in `packaging/android/play`, in fastlane's layout: per
language (one per interface language of `crates/fp-app/locales`, named
with Play's code: the locale's tag, or its language alone for `ca`)
`title.txt` (at most 30 characters),
`short_description.txt` (80), `full_description.txt` (4000) and
`changelogs/default.txt` (500, the release notes of every upload), and in
`en-US/images` the 512 × 512 `icon.png` and the 1024 × 500
`featureGraphic.png`, rendered by `scripts/package/icons.sh`, and in each
language's `images/phoneScreenshots/` the phone screenshots taken in that
language (at least two, at most 2:1; every language has the same files).
`scripts/package/play-listing.py check` checks the limits and sizes, that
every interface language has a listing with the English listing's
screenshot files (Play would show the English ones otherwise) and that the user guide's copy of
the English screenshots (`docs/images/android`) is the same. The stores
workflow uploads the whole listing to Play with every release (`en-US` is
the default language; Play shows its icon and feature graphic for the
others). `en-US` and `es-ES` are written with each change; the other
languages are translated with AI, as the interface is. The Android page of
each translated guide shows the screenshots of its language
(`guide.py android-images`, run by `scripts/site/build.sh`; a translation
without them shows the English ones).

Nobody retakes the screenshots by hand:
`scripts/package/play-screenshots.sh [--apk <file>] [--out <dir>] [--lang
<locale>]...` takes them on a running emulator, in every interface
language (or the `--lang` ones), into the listing (or
`<dir>/<language>/images/phoneScreenshots`). It installs the release APK of
`android.sh release`, generates the screenshot songs and carts
(`scripts/site/tones.sh`), writes the demo state with
`examples/demo_session` (players paused mid-track, so two runs give the
same images), rewrites its paths to the device's `Music/Demo` and
`Music/Carts` and pushes it into the app's files folder. That needs root:
an emulator image without the Play Store (`google_apis`), where `adb root`
works; the script refuses a real phone, replaces the emulator's `Music`
folder and stops when there is audio anywhere else on it (Device music
would list it). It fixes the screen at 1080 × 2160 (Play refuses a taller
ratio) and 420 dpi, puts the status bar in demo mode (9:00, full battery
and signal, no notifications), opens each screen with a tap on its
top-bar button and saves 24-bit PNGs (Play refuses an alpha channel) once
two captures in a row are the same with the app in front (a slow
emulator may show another app's "not responding" dialog: the script stops
that app) and the status bar shows no alert (the emulator, without audio,
stutters now and then, and a dropout alert lasts 5 s: the script waits up
to 90 s for it to go), after checking the screen's size. A capture that
never settles stops the script, which says why and keeps the last screen
as `<name>.failed.png` (the workflow uploads it as the
`play-screenshots-failed` artefact). The songs are analysed once;
then the app starts again in each language (`ui.language` in its
`config.json`). The
taps are pixels of that fixed screen: after a change to the top bar, the
Library tab's categories or Device music, check them (the music screenshot
taps the Library tab, then its *Device music* row). The app's clock and a paused player's blinking
Play and Pause buttons change all the time:
`packaging/android/play/screenshot-masks.txt` lists them (patterns
shared by every language), for `scripts/site/compare-screenshots.sh` and
for that wait.

The `play-screenshots` workflow (`.github/workflows/play-screenshots.yml`)
runs it on a push to `master` that touches the UI, its strings, the
Android app, `demo_session.rs` or the scripts (and on `workflow_dispatch`):
it builds the release APK (signed with the debug key), starts an API 34
`google_apis` emulator with the `pixel_6` profile
(`reactivecircus/android-emulator-runner`), takes the screenshots,
compares them with the committed ones and opens or updates one pull
request from `docs/retake-play-screenshots` with the images that changed
and the guide's copy of the English ones (closing it when nothing
differs any more), as the `screenshots` workflow does for `docs/images`,
with the same one-time setup. A pull request that touches the script, the masks or the
workflow only takes and compares them; the images are in its
`play-screenshots` artefact.

1. Create a [Play Console](https://play.google.com/console) developer
   account (a one-time fee) and verify the identity it asks for. A new
   personal account must run a closed test with at least 12 testers who
   stay opted in for 14 days in a row before it may apply for production
   access: start it early.
2. Create the app: name *Fauste Player*, default language English (United
   States), app, free.
3. **App signing.** Choose to sign with your own key (Play Console offers to
   export and upload it with Google's `pepk` tool): the release key behind
   `ANDROID_KEYSTORE`. The APK on the releases page and the app from Play
   then share one signature, so users can move between them without
   uninstalling. Letting Google generate the key instead makes the two
   incompatible, and the choice cannot be undone.
4. **Store listing:** the app category (*Music & Audio*), a contact
   email and the website `https://sanchezfauste.com/fauste-player/`. The
   texts and images come from `packaging/android/play` (above), uploaded by
   the workflow with each release; until the first one, copy them in by
   hand.
5. **App content** (Policy → App content):
   - *Privacy policy:* `https://sanchezfauste.com/fauste-player/privacy.html`
     (`site/privacy.html`; it covers the Android app).
   - *Ads:* no ads. *App access:* everything works without an account or
     special access.
   - *Content rating:* the IARC questionnaire, category "Utility,
     productivity, communication or other"; answer no to every content
     question (the app plays the user's
     own files and has no user interaction or sharing between people).
   - *Target audience:* 18 and over (a tool for radio presenters and
     stations); not designed for children.
   - *Data safety:* the app collects and shares no user data (it has no
     `INTERNET` permission), so the answer is "No" to both and the rest of
     the form is skipped.
   - *Foreground service permissions:* `FOREGROUND_SERVICE_MEDIA_PLAYBACK`,
     task *Media playback*. Description: "Fauste Player is a radio playout
     app. The foreground service runs while playout is active: a player
     playing or holding a track ready to go on air (including one restored
     when the app is reopened, which never starts playing by itself), or a
     cart playing. It keeps the audio going with the screen off or another
     app in front, so a live broadcast is never cut, and it stops when no
     player holds a track and no cart plays. The app takes audio focus only
     while something actually sounds." Play asks for a link to a short
     video (unlisted on YouTube is enough): start a track, show the
     notification, go home and turn the screen off and on with the track
     still going, then come back and stop it.
   - Government app, financial features, health, news: no.
6. **First upload by hand.** Play's API refuses the first bundle of an app:
   upload `fauste-player-<version>-android.aab` from the latest release to
   the internal testing track in Play Console, then the closed test of
   step 1 (track *Closed testing*, Play's API name `alpha`, with the
   testers' email list or a Google Group).
7. **API access.** In Google Cloud, in a project of your own, enable the
   *Google Play Android Developer API* and create a service account with a
   JSON key. In Play Console → Users and permissions, invite the service
   account's email with the app's permissions *Release to production,
   exclude devices, and use Play App Signing* and *Release apps to testing
   tracks* (and *View app information*). The key goes into
   `GOOGLE_PLAY_SERVICE_ACCOUNT_JSON`.
8. Set `GOOGLE_PLAY_TRACK` to the track releases should go to (`alpha`
   during the closed test, then `production`) and `GOOGLE_PLAY_STATUS` to
   `draft` until Play has reviewed the app once; remove it afterwards. From
   then on every release is uploaded by the workflow, and each update still
   goes through Play's review.

**Flathub**
1. The application ID must belong to a domain or code host the developer
   controls: `com.sanchezfauste.FaustePlayer` is under `sanchezfauste.com`,
   where Flathub's verification later asks for a token at
   `https://sanchezfauste.com/.well-known/org.flathub.VerifiedApps.txt`. That
   site is the Jekyll repository `sanchezfauste/sanchezfauste.github.io`,
   which publishes a dot-directory only when its `_config.yml` lists it
   (`include: [.well-known]`).
2. Fork [flathub/flathub](https://github.com/flathub/flathub), branch from
   `new-pr`, add the `com.sanchezfauste.FaustePlayer.yml` and `cargo-sources.json`
   (and `THIRD-PARTY.html`) of the `flathub` artefact of the latest
   release's stores run, and open a
   pull request against `new-pr`. Reviewers ask about the permissions:
   `--device=all` (ALSA hw: devices and MIDI), `--filesystem=home:ro`
   (music libraries read in place), `--share=network` (the remote API).
3. After the merge Flathub creates `flathub/com.sanchezfauste.FaustePlayer` and
   gives the submitter write access. Create `FLATHUB_TOKEN` for it; from
   then on every release opens an update pull request there, which
   Flathub's CI builds and which is merged by hand.
4. Verify the app in the Flathub developer portal.

**WinGet**
1. Fork [microsoft/winget-pkgs](https://github.com/microsoft/winget-pkgs)
   under the repository owner's account.
2. Submit the first version by hand:
   `wingetcreate new <MSI URL of the latest release>` (identifier
   `SanchezFauste.FaustePlayer`). The action only updates packages that
   already exist.
3. Create `WINGET_TOKEN`.

**AUR**
1. Create an [AUR](https://aur.archlinux.org) account and add an SSH public
   key to it; the private key goes into `AUR_SSH_PRIVATE_KEY`.
2. The first push creates `fauste-player-bin`; nothing else is needed.
