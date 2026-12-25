# Analysis (`fp-analysis`)

## Pipeline

`analyze_file_cancellable(path, settings, limits, cancelled)` decodes the
file once and returns an `Analysis`. Cancellation is checked between decode
blocks. The result holds:

- `TrackAnalysis`: title, artist, album, duration, the automatic markers
  (`cue_in`, `cue_out`, `segue_start`, `outro_start`), and the file's
  `format`: its sample rate, its bits per sample for lossless codecs (`None`
  for lossy ones), and its channel count. The track keeps the format, and source and cart
  requests carry it, so bit-perfect buses can follow the file rate without
  reading the file; and the loudness measurement (`loudness`,
  `loudness_pass`, see [Loudness](#loudness));
- `peaks`: one `WavePeak { min, max, rms }` (`i16`, full scale =
  `i16::MAX`) per `analysis.peak_bucket_ms` (10 ms) of the mono sum. The
  waveform draws the peaks dimmed and the RMS level as a solid body, one
  mesh of 1 px columns whose reduction is kept per player, track, span and
  width, and dropped when the player unloads;
- `cover_png`: a PNG thumbnail of the embedded cover (`analysis.cover_thumb_px`,
  128 px).

A truncated file is analysed up to where its data ends. A decode error mid-way
keeps what was decoded.

## Tags and covers (`metadata.rs`)

- lofty reads the tags. Its allocation limit is set per thread from
  `limits.max_cover_bytes`. If tags with artwork fail to parse, the read is
  retried without artwork, so a broken picture never hides the title.
- If there is no title, `Artist - Title` is parsed from the file name.
- Covers larger than `limits.max_cover_bytes` or
  `limits.max_cover_pixels` are rejected, and decoding uses explicit
  `image::Limits`. Every failure degrades to "no cover".
- `Tags` also carries the recording date (ISO 8601 text, as the standards
  store it: ID3v2.4 `TDRC`, Vorbis `DATE`, MP4 `©day`, APE `Year`), the
  genre, the album artist, the composer and the comment.
- `display_picture` is the one rule for which picture stands for a file: the
  front cover, else the first picture. The library's thumbnail and the tag
  editor share it.

## Track tags (`tags.rs`)

Reading degrades to "nothing"; writing never touches the original until the
new file is complete.

### The summary API

- `read_track_tags(path, limits)` gives the `TrackTags` the library keeps
  (title, artist, album, album artist, date, genre, composer, comment). The
  file name stands in for a missing title (and its `Artist - ` for a missing
  artist). Every text is trimmed and cut to `limits.max_tag_chars`. A panic in
  the parser costs only the tags.
- `can_write_tags(path)` judges the format from the extension alone, from
  lofty's `FileType::tag_support` (no I/O, so the interface can ask).
- `write_tags(path, before, after, limits)` writes only the fields that
  differ; an empty one removes the tag. The editor does not use it: it is
  the summary-level write, used by `TagJob::Write` and its tests.

### The tag sheet

- `TagField` (in `fp-model`) has 36 fields in the shown order; the first 10
  are always shown. `TagField::slug` names the field's locale key
  (`tag-field-<slug>`).
- `storable_fields(tag_type)` lists what a format can store: for each field,
  the first `ItemKey` of its candidate list that `ItemKey::supported_keys`
  lists for that tag type. A track or disc number also needs the total's key
  to store a total.
- `read_tag_sheet(path, limits)` reads the tag that `read_tags` reads (the
  primary one, else the first). A field's values are the items of its key
  with an empty description. A number and total pair splits a `3/12` written
  into one key. The sheet is clamped to `limits.max_tag_chars` and
  `limits.max_tag_values`; a field that lost text or values is marked
  (`TagSheet::is_cut`) and is never written. `other_kept` counts the other
  items and the pictures that are not the front cover; `other_kept_more` says
  the format also holds frames lofty cannot count. The sheet is `None` for a
  format with no writable tags or a file that does not parse.
- `write_tag_sheet(path, before, after, limits)` clamps `after` to the limits
  and refuses, before it touches the disk, a field that
  `fp_model::invalid_fields` reports (`field_problem`: `InvalidValue`,
  `NotStorable`, or `TooLongToEdit` for a cut field), a cover change in a
  format with no pictures and a new cover that is not usable. It replaces each
  changed field with `retain` and `push`, one item per value, and never
  touches an item it does not own (other keys, items with a description,
  custom frames, other pictures).

### The cover

- `can_store_pictures(tag_type)`: ID3v2, Vorbis comments, MP4 and APE. RIFF
  INFO, AIFF text and ID3v1 have no place for one, and lofty would drop it
  silently.
- `load_cover_file` and `check_cover`: the image must be JPEG or PNG by its
  content, at most `limits.max_cover_bytes`, and decode through the same
  `thumbnail_png` as the library's thumbnails under `limits.max_cover_pixels`
  (bounded decode, panics contained). The file must be a regular file. The
  result is a `CoverArt` with a thumbnail of at most `analysis.cover_thumb_px`.
- `with_cover_thumbnail` decodes the thumbnail of an existing cover. One that
  does not decode (or a GIF, BMP or WebP, since the decoder is built with JPEG
  and PNG only) keeps no thumbnail: the editor says it cannot be shown and the
  picture stays as it is.
- `change_cover` removes every `CoverFront` picture and adds the new one with
  its MIME type; other pictures are untouched. The sheet's cover is the front
  cover, or the first picture when there is none (`display_picture`);
  `CoverArt::is_front` tells which, and a picture that is only displayed is
  never removed or counted as the cover that was kept.

### The safe write

`safe_edit` is the one helper behind both writes:

1. canonicalise the path, so a symlink is written through and not replaced;
2. check the extension (`can_write_tags`);
3. copy the file to `name.fptag-<pid>.ext` in the same folder;
4. parse the copy with its covers, or fail (saving a tag read without them
   would drop them);
5. `urls_as_text`, then the edit;
6. `save_to_path`, fsync, rename over the original.

The copy is removed on any error, so a failure leaves the original and no
stray file. `TagWriteError` maps what can go wrong: `Unsupported`,
`NotFound` and `Denied` (from the I/O kind), `InvalidDate`,
`InvalidField(field)`, `CoverNotStorable`, `InvalidCover(CoverError)` and
`Other` (with the system's or lofty's description).

Two lofty 0.25.4 defects shape it:

- ID3v2 URL frames come out of a parsed file as locators, and lofty drops a
  locator when it builds the frames of a saved tag. `urls_as_text` re-adds
  them as text so they are written back as URL frames. Guarded by
  `a_summary_write_keeps_the_url_frames_too` and
  `custom_items_and_pictures_survive_an_edit_untouched`.
- `Tag::take_filter` (and `Tag::take`) swap items around and reorder the ones
  they leave, so items are removed with `retain` or `remove_key` and pushed
  again. Guarded by `a_save_keeps_the_order_of_the_values_it_did_not_change`.

## Markers (`signal.rs`)

The envelope holds an RMS level per `analysis.rms_window_ms` window and,
per `peak_bucket_ms` bucket, the mono waveform peaks and the **stereo peak**
(`peak_db`: the largest absolute sample of either channel, so one-sided or
antiphase audio is not missed). They give:

| Marker | Rule |
|---|---|
| `cue_in` | start of the first bucket with `peak_db` ≥ `trim_threshold_db`, minus `trim_margin_ms` (≥ 0); else 0 |
| `cue_out` | end of the last such bucket, plus `trim_margin_ms` (≤ the duration); else the duration |
| `segue_start` | the end of the last body window (RMS windows overlapping `[cue_in, cue_out]`) ≥ median body RMS − `segue_drop_db`, clamped to `[cue_out − segue_max_secs, cue_out]` and `≥ cue_in` |
| `outro_start` | scanning back from `cue_out`: the end of the first window ≥ median RMS − `outro_drop_db`, clamped to `≥ cue_out − outro_max_secs`, and `< cue_out` |

Tracks shorter than `markers_min_duration_secs` get neither `segue_start`
nor `outro_start`. `intro_end` is never detected from audio. It comes from
an `INTRO` tag (`read_intro`), clamped to the cue range and stored as an
automatic marker so a manual one wins. The tag can be:

- an ID3v2 `TXXX:INTRO` (MP3, WAV, AIFF, FLAC, Monkey's Audio, DSF);
- a Vorbis, Opus or FLAC comment `INTRO`;
- an APE item `INTRO` (WavPack, Monkey's Audio, MP3);
- an MP4 freeform `----:com.apple.iTunes:INTRO`.

lofty reads the tags of every format, DSF and DFF included. When it cannot
parse a DSF file, `read_tags` reads the ID3v2 chunk the DSF header points to
(at most the cover limit), wraps it in an in-memory WAV and hands that to
lofty. DFF has no standard tags: lofty reads the ID3v2 or text chunks some
tools add, and otherwise the file name is used. DSD tags are never written:
`tags::can_write_tags` refuses DSF and DFF although lofty can write them.

Its value is seconds (`12.5`) or `m:ss(.f)`. The model's
`Track::apply_analysis` stores automatic markers without touching manual ones.

## Loudness

The analysis also measures the file's loudness (loudness normalization spec
N4–N6), in the same decode as the envelope: every decoded block goes to
`fc_dsp::loudness::LoudnessMeter` too. What is measured is what the players
play: the stereo downmix `FileDecoder` gives, at the file's own rate, both
channels weighted 1.0 (ITU-R BS.1770 gated integrated loudness and the true
peak of both channels). A damaged stretch that ends decoding early is
measured up to that point. The result is a `LoudnessMeasurement
{ integrated_lufs, true_peak_dbtp }` (`fp-model/src/loudness.rs`):

- measured: both values;
- silent (no 400 ms block above the absolute gate): no `integrated_lufs`,
  the true peak still recorded;
- under 400 ms: no measurement, without a warning (short effects are
  expected);
- a value that is not finite, a true peak above +60 dBTP (a corrupt file),
  or a panic inside the meter: no measurement and a warning with the path;
  the rest of the analysis is kept.

Every outcome sets `loudness_pass = Some(LOUDNESS_VERSION)`: the file was
tried, and is not tried again until the measurement changes.
`LOUDNESS_VERSION` (1) lives in `fp-model`, because the model decides which
tracks still need a measurement (`Track::needs_loudness_pass`) and counts
them (`loudness_unmeasured`); `fp_analysis::cache` re-exports it. It is
independent of `ANALYSIS_VERSION`, which this feature did not bump (it
stays 8): no cache entry is outdated because of loudness, and nothing is
analysed again in full for it.

`Track::apply_analysis` stores the measurement when the result carries a
`loudness_pass`. A result loaded from an entry cached before loudness was
measured carries none: it clears the track's `loudness` and `loudness_pass`
(the measurement the track held may belong to other content), so the
loudness-only pass measures the file again. `apply_analysis` and
`Track::apply_loudness` drop a measurement that is not finite (a corrupt
entry): JSON writes NaN and infinity as `null`, which would make the
playlists file fail to load.

`measure_loudness_cancellable(path, cancelled)` decodes a file for its
loudness alone (no envelope, markers, tags or cover): the loudness-only job
below.

## Cache (`cache.rs`)

There is one postcard file per track in `<cache>/analysis/`. The key is an
FNV-1a hash of the canonical path, size, mtime, `ANALYSIS_VERSION`, the
analysis settings and the cover limits. `ANALYSIS_VERSION` is bumped when the
analysis output changes. Version 4 added the format: the services thread
analyses again, once, every track that is analysed but has no format. Version 8
measures VBR MPEG streams without a length frame to their end. The key is taken
*before* analysing, and the result is only stored if the file did not change
meanwhile. Writes use unique temporary files. Corrupt entries are ignored and
recomputed. File names are `v<ANALYSIS_VERSION>-<hash>.bin`. Before its first
job, one pool worker sweeps entries of any other version (they can never match
a key again) and leftover temporary files (`AnalysisCache::sweep`), so start-up
never waits on the cache directory.

Each file holds the entry (`CachedAnalysis`) and, after it, an optional
`LoudnessTail { loudness, pass }`, a second postcard value. Postcard is not
self-describing: a field added to the entry would make every entry written
before unreadable, and the whole library would be analysed again. The two
loudness fields of `TrackAnalysis` are therefore `#[serde(skip)]` (the
entry's own bytes do not change), `load_key` reads the entry with
`postcard::take_from_bytes` and the tail from what is left, and
`store_key` appends the tail when the analysis has a `loudness_pass`. An
entry with no tail (written before) loads with no measurement; a tail that
cannot be read, or whose numbers are not finite, is ignored and the entry
kept. An older build reading a new
entry ignores the trailing bytes. `update_loudness(key, loudness, limits)`
rewrites an existing entry with a new tail, with the same atomic replace
(`Ok(false)` when there is no entry). Keep the tail last if
`CachedAnalysis` ever changes.

### Audio fingerprint and analysis version 11

`TrackAnalysis::audio_hash` is an FNV-1a 64 hash over the decoded samples of
the downmixed stereo stream the analysis decodes, so tags and covers do not
change it. `ANALYSIS_VERSION` 11 added it. Tracks analysed at 10 stay current
(`analysis_is_current`): no library-wide re-analysis follows the update, and
such a track gets its fingerprint at its next analysis. The model stores it
with the version that computed it (`AudioHash`); `fp_model::audio_change`
compares two only when both come from the same version, so a decoder upgrade
or the first pass after updating never raises a flag.

## Pool (`analyzer.rs`)

`Analyzer::spawn(threads, settings, limits, cache)` starts the workers.
Every `submit(track, path)` gets a generation number. A job only runs, and
its result is only delivered, while it is the latest submission of its
track. That single rule covers:

- duplicates;
- `cancel(track)`, which also stops a running job through its cancel flag;
- resubmission.

`submit_urgent` queues a job on a second queue that workers always take
from first; `promote` moves a normal job still waiting there. A track a
player shows gets its waveform ahead of a library being analysed. An
urgent job already waiting or running is never duplicated, and a job
whose result was already sent is not promoted again: `promote` looks at
the job and books the urgent one in one step under the pool's lock, so a
job that ends while it is promoted is not started a second time.

Loudness-only jobs (loudness normalization spec N6b) have a third queue,
which workers take last (`submit_loudness`, `cancel_loudness`,
`loudness_results`), with their own generations, so a loudness job and an
analysis of the same track are independent. A job first reads the file's
cache entry: one that already holds this pass's answer is returned without
decoding. Otherwise it runs `measure_loudness_cancellable` and records a
measurement (or a file too short or too quiet to have one) in the entry in
place (`update_loudness`). A failure is never written: it may be transient
(a share that dropped mid-read), and a cached failure would survive a
Re-analyse; only the model records it. With no entry nothing is written,
and the file's next full analysis writes it. `loudness_share()` is how many may
run at once: all workers but one, at least one. `Analyzer::with_fns` takes
both the analysis and the loudness function (tests inject them).

`submit_fresh` and `submit_urgent_fresh` queue a **fresh** job (an
explicit re-analysis, main spec §6.1): it skips the cache lookup, analyses
the file and stores the result under the file's key as any job does. A file
edited in place that kept its size and modification time would otherwise be
answered from its old entry. The mark lives in the bookkeeping
(`Bookkeeping::fresh`), not in the queued job: a fresh job moved ahead by
`promote` stays fresh, `cancel` clears the mark and the worker that takes
the job uses it up.

`activity()` reads the bookkeeping: the tracks whose job waits (`queued`),
the tracks whose latest job a worker runs (`running`; a job cancelled while
it runs is not counted) and the number of loudness-only jobs queued or
running. Each list is sorted, after the lock is released.
`activity_version()` moves on every change of either bookkeeping (a job
queued, started, ended or cancelled), so a reader rebuilds its view only
when it moved.

`cancel` only clears the bookkeeping: the job stays in its queue until a
worker takes and skips it. So that restarts of the whole library in a row
never grow the normal queue without bound, a submission first drops the
stale jobs from it (`drop_stale`) once the queue holds more than twice the
live jobs plus a small slack; the live ones are queued again in order.

Dropping the analyzer does not wait for queued jobs. A panicking job is
reported as `Unreadable`.

## Changed files (external editor spec)

A track stores the `FileStamp` (size and mtime) its analysis read. The
`fp-app::changes` thread (`ChangeCheck`) stats a batch of tracks off the
services and UI threads and answers which changed and which had no stamp yet
(they get the current stamp, taken as unchanged). There is no periodic
polling. Batches are sent at start, for events of watched folders on known
tracks (`watch`), for the non-recursive watch of the folder of each file
opened in the editor (kept until the end of the run), at the point of use
(`ServiceRequest::CheckTrack`: loading into a player, cart or pre-listen,
opening the marker menu or dragging a marker), and for *Look for changed
files* (`AnalysisActivity.looking`). An event-driven removal becomes Missing
after a second look; a doubt ends when any scan finds the file again, and is
dropped for a track that left the library or is missing. The urgent queue
holds each track once (`UniqueQueue`). A pass skips a track whose analysis is
queued or running and is applied to the model (that analysis reads the file
as it is now); a check asked for by an event or a use, or a track read only
for its waveform, waits for that read to end.

The pool stats the file again after each analysis (`analysis_job`): a stamp
that moved, or a file that is gone, turns the result into
`AnalysisError::Changed` (the file may have been read half-written), and
nothing is cached or applied. The services re-queue that track once after
`library.watch_debounce_ms` (`changed_retry`); a second `Changed` puts it in
`unsettled`: neither analysed nor read for the screen until a real trigger (a
watch event or `CheckTrack` for it, or its coming into use, which analyse it
at once even if it was never analysed, *Look for changed files*, a change found by a check,
Re-analyse or Re-analyse all) takes it up.

A changed track goes through `reanalyse_track` once `!track_sounding`; until
then it waits (`changed_waiting`), and a result that arrives while it sounds is
held and applied when it stops. `fp_model::track_sounding` is the one rule for
this and for the menu (`external_edit_block`): a player's current, pending or
CUE entry, the outgoing track of a fade, a playing or CUE cart, and the
library pre-listen only while it plays or is paused. *Re-analyse all* is
explicit and may analyse a sounding track. When the analysis is applied,
`audio_change` decides: a different fingerprint on a track with manual markers
sets `markers_review` (manual markers past the new end are dropped, and the
flag lists them); without a comparable fingerprint, markers past a known new
end are still dropped and flagged, and the same fingerprint drops nothing. A
dropped cue point clamps the manual inner markers into the new cue range. A
result held while its track sounds does not replace a waveform already in the
media cache. A marker change or `Command::MarkReviewed` clears the flag.

The editor is launched through `Platform::launch_editor` (a helper thread,
with null standard streams; on macOS a `.app` goes through `open -a`, whose
exit status is waited for and reported; a program run directly reports its
start and is reaped when it ends); `can_launch_programs` is false on Android
and in Flatpak (`/.flatpak-info`) and snap (`SNAP` holding `current_exe`)
builds, which hide the setting and the menu entry. It is computed once per
run. `library.external_editor` is an optional absolute
path in `Config`.

## How the app uses it (`fp-app/src/services.rs`)

The services thread submits tracks when either:

- they are not analysed yet (or were forced by *Re-analyse all* or by a
  settings change, which also cancels running jobs, see *Library pass*
  below); or
- an earlier version analysed them (no format recorded, or an older
  `analysis_version`, and a readable file: `services::outdated`) **and**
  the operator asked for it (`ServiceRequest::AnalyseOutdated`, from the
  start-up notice or
  Settings → Analysis). Until then they keep that analysis, which still
  works; re-analysing a library costs the processor for a while. The
  exception is a track on a cart that has no format recorded: the cart bus
  opens bit-perfect only for a known format, so it is analysed at once
  (`Services::cart_tracks`); or
- they are **shown** (current, next or cue on any player, or a playable cart of
  the cart page shown on an expanded cartwall) and their peaks are
  not in memory. Shown tracks go on the urgent queue, the players' ahead of
  the carts', and one already queued with the library is promoted. A cart's
  track that is already analysed is read only for its peaks
  (`Services::peaks_only`): the result fills the media cache and is not
  applied to the model again, so a page of carts does not re-read tags or
  save the library. Cart peaks are kept for every page once read, so going
  back to a page reads nothing; the players' are kept only while shown.
- their file was not found (`Missing`) and the probe thread
  (`fp-file-probe`, `Services::recheck_missing`) found it again. It looks
  every `tuning.missing_recheck_ms` (30 s), one look at a time, each
  folder once from the root down (a drive not mounted costs one look), so
  a share that is offline never holds up the services thread or the pool.
  A drive mounted after the start brings its tracks back by themselves,
  from the cache when they were analysed before. A file still missing
  sends nothing to the model, so nothing is saved every interval.
  `Unreadable` files are not decoded again by themselves (operator
  feedback 4, Q10). The same probe thread `stat`s them (it never opens
  them) and answers with what it saw; `Services::stamps` records each file's
  size and modification time (`Seen`). For a failed analysis it is the stat
  the worker took just before decoding (`AnalysisResult::stamp`), so a file
  that changed while it was analysed (a copy that completed) is analysed
  again at the next look. For a playback failure, or when that stat failed,
  the first look at the newly unreadable file is not waited for the timer
  and its stat is recorded. A changed size or time clears the failure and queues
  an analysis; an unchanged file does nothing (no analysis, no save); a
  file that is gone becomes `Missing` (sent once: until a snapshot shows it, the track is neither looked at nor reported again); any other `stat` error is ignored. A
  change seen while the track is already being analysed is dropped and
  reported again at the next look. `ServiceRequest::ReanalyseTrack` (the row
  menu's **Re-analyse**) clears the failure and queues the track on the
  urgent queue as a fresh job, so the file is read again even when it did
  not change. A track already queued or running (not just for its
  waveform) is left alone.

**Library pass and explicit re-analysis** (main spec §6.1, itr06 I8, I11).
*Re-analyse all* and a change of the analysis settings (`restart_analysis`)
start a pass: `Services::library_pass` holds the tracks still without an
answer and `pass_total` the size it started with. A routed result removes
its track (a command that cannot be queued puts it back); a track removed
from the library leaves it; when nothing is in flight and nothing is forced
the pass ends whatever happened. While it runs, `ReanalyseAll` is ignored:
nothing is cancelled and nothing restarts. A settings change still cancels
and restarts it, fresh again when it came from *Re-analyse all*
(`Services::pass_fresh`). The two explicit requests fill
`Services::fresh`, which `consider` uses up by submitting a fresh job
(`submit_fresh`, `submit_urgent_fresh`); a read only for a waveform keeps
the mark.

**Activity.** At the end of every analysis step `publish_activity` builds
an `AnalysisActivity` (`fp-app/src/activity.rs`) from `Analyzer::activity`
without the reads of an analysed track for its waveform
(`Services::shown_only`: a player's or a cart's; unlike `peaks_only` it
only affects the activity and the Re-analyse guard, not how the result is
applied), plus the forced tracks not submitted yet, the loudness-only jobs
and the pass's progress, and stores it in an `ActivityCell`
(`Arc<ArcSwap<…>>`) only when it changed. It is rebuilt only when
`Analyzer::activity_version`, the forced and shown-only counts or the pass
moved, so an idle large library costs two short locks per round. `main` hands
`Services::activity()` to the interface, which only loads it.

The **header reader** (`fp-header-reader`, `fp-app/src/header.rs`, driven
by `Services::header_pass`) gives a track a length before its analysis
(operator feedback 4, Q1.1). Each track with no length, no analysis and a
playable file (`Track::needs_header_duration`) is read once: the file's
header only (`FileDecoder::duration_hint_secs`), the tracks on a player
first, at most eight reads waiting at a time. A length goes to the model as
`Command::SetDuration`; when the conductor's queue is full it is kept and
sent on a later round, without reading the file again. A length that comes
back once the track no longer needs one (its analysis landed first, or its
file was found missing or unreadable) is dropped: the model would ignore it,
but the command would still make a new model version, a new snapshot and a
save for nothing. A file that has none
(or cannot be opened) gets nothing and waits for its analysis. A panic while reading is caught and
logged.

A **tag-only pass** reads the tags of tracks that were analysed but not read
since: `Track::needs_tag_read` (analysed, readable, `tags_read` false) selects
them and `Services::tag_pass` sends a `TagJob::Read` for each to the `fp-tags`
worker (`fp-app/src/tags.rs`, one thread). The worker has six jobs: `Read`,
`ReadBitrate`, `Write`, `ReadSheet`, `WriteSheet` and `LoadCover`. A panic inside a job is
contained and answered as a failure. At shutdown queued reads are skipped,
while the job in progress and queued writes finish. The answer becomes
`Command::ApplyTags`, which sets `tags_read`. Every `ApplyAnalysis` resets
`tags_read`, so a re-analysed track is read again. The pass changes no
analysis version and no cache key: tracks from an earlier version get their
date, genre and other tags without a re-analysis.

A **bit-rate-only pass** rides on the same worker and the same
`Services::tag_pass`: `Track::needs_bitrate_read` (analysed into a PCM
format that has no bit rate, playable, `bitrate_read` false) selects tracks
whose analysis predates the format's bit rate, or whose cached analysis
lacks it, and a `TagJob::ReadBitrate` reads it from the header
(`fp_analysis::metadata::read_bitrate`, no decoding). The answer becomes
`Command::ApplyBitrate`, which stores it (`None` or 0: the file reports
none) and sets `bitrate_read`, so a file without one is not asked again.
`ApplyAnalysis` sets `bitrate_read` only when its format carries a bit rate.
DSD files have none by design and are never asked. The editor's own jobs
(`ReadSheet`, `WriteSheet`, `LoadCover`) come from the UI; see
[User interface](ui.md).

A **loudness-only pass** (`Services::loudness_pass`, loudness normalization
spec N6b) measures the tracks analysed before loudness was measured, or by
an older `LOUDNESS_VERSION` (`Track::needs_loudness_pass`: analysed,
playable, `loudness_pass` not the current version). It queues jobs only
while no normal analysis is in flight (a full analysis measures its track
anyway) and never more than `Analyzer::loudness_share()` at once. Normal
and urgent jobs are queued ahead of every loudness job, and one worker is
kept free when the pool has more than one, so a new file or a track a
player shows does not wait behind the pass; a loudness job already running
is not preempted. Each answer
becomes `Command::ApplyLoudness`, which changes the measurement and nothing
else (no marker, no tag). Files too short to measure and files that cannot
be decoded are recorded too, so they are not retried; a file gone since its
analysis is marked `Missing` instead, and measured when it comes back. A
job whose track is removed, or whose track no longer needs the pass, is
cancelled. Queuing or applying a full analysis of a track (a new file,
Re-analyse, Re-analyse all) cancels that track's loudness job, and an
answer for a track no longer in flight is dropped, so a stale answer never
overwrites the analysis's newer measurement. A failure is recorded only in
the model (`loudness_pass` set, no measurement), never in the cache, so a
Re-analyse measures the file again. The pass runs whether loudness normalization is on or off.

Results go to the model as `ApplyAnalysis` or `SetFileState`. Peaks and covers
are kept in the `MediaCache` only for shown tracks (`Services::wanted`). The disk cache brings
them back cheaply when a track is shown again.

Before its analysis a track has no length. `Command::SetDuration` stores
the length its file's header declares while the track is not analysed
(operator feedback 4, Q1.2): a finite, positive value only, ignored once
the track is analysed. The analysis replaces it when it finds a length.
With it the track has a countdown, a position and click-to-seek, and its
play range is `0..duration` (Q1.5).
