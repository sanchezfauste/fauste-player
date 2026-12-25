# Audio engine (`fp-engine`)

## Sources

A `Source` (`source.rs`) is one decoded stream of one file, split in two
halves:

- the **producer**, owned by the player's worker thread. It decodes with
  `fc-decode`, resamples to the bus rate with rubato (windowed sinc, filter
  delay removed so timelines stay exact), and pushes interleaved stereo `f32`
  into an `rtrb` ring;
- the **consumer**, attached to a mixer slot.

They share a `SourceShared` block of atomics: position, peaks, underruns,
`ready`, `eof` and `failed`. The ring holds `tuning.prebuffer_secs` (5 s).
The source is *ready* once `tuning.ready_threshold_ms` (500 ms) is buffered,
measured at the rate the source plays at (the worker scales the threshold).

A **seek** replaces the source: a new one is prepared at the target and the
old one is retired.

## Mixer

`Mixer` (`mixer.rs`) is a slot array. It is built off the RT thread with a
capacity derived from the routing and `tuning.mixer_headroom`, and grown
with `BusCommand::Grow` (the new storage is built by the conductor). For each
block it:

1. drains up to `tuning.max_commands_per_block` commands: `Attach`, `Start
   { at_frame }`, `Ramp { to, frames, curve, at_frame }`, `StopAt`, `Pause`,
   `RampOutBeforeCut`, `Resume`, `Cancel`, `Detach`, `Grow`;
2. mixes every active slot into its route's channel pair. Gain ramps are
   per-sample. Fades use an equal-power curve (`ramp.rs`), and de-click and
   pause ramps are linear. A source that starts inside the audio (`from_secs > 0`:
   a cue-in, a position, the next source of a transition, a CUE, a cart) ramps in
   over `tuning.declick_ms`; one that starts at the file's first frame stays
   hard. A hard cut, and a planned stop without a next source, fade the
   outgoing source out over `declick_ms` (`RampOutBeforeCut`, sent after its
   `StopAt`), except when the source's end of stream falls at the stop frame
   (a gapless join, or a stop at the file's end): the mixer skips the ramp
   when `eof` is set and the frames still buffered are at most the frames left
   to the stop frame plus 2 (`END_TOLERANCE_FRAMES`, for a frame of error in
   the analysed duration and resampling rounding), so the level stays
   constant. A failed source (decoder error) plays out its buffer; when what
   is left is at most `declick_ms` the mixer ramps it to zero over exactly
   those frames, so the end is not a step. A paused slot that has a stop
   frame (a stop while paused) finishes at that frame. The player volume is
   smoothed over `tuning.gain_smoothing_ms` and clamped to 0–1. Each slot
   also keeps the fixed normalization gain its `Attach` carried
   (`gain`, linear; [loudness normalization spec](../superpowers/specs/2026-10-08-loudness-normalization-design.md)
   N14), so the per-sample gain is `fade × pause × volume × gain`. The
   normalization gain is not clamped (a boost is above 1) and never
   changes while the slot lives; DSD words get no gain at all;
3. counts underruns (silence is output for missing samples);
4. emits `Started`, `Finished` and `Failed` events and updates `BusShared`
   (heartbeat, frames rendered, peaks). A `render_seq` seqlock lets readers
   take a consistent snapshot.

A slot whose channel pair does not fit the device is consumed silently and
counted (`misrouted`), so it can never leak onto other channels.

After each block the mixer sets `SourceShared::unaltered` for every slot:
every gain it got in the block (the product above, normalization gain
included) was exactly 1.0, and no other slot wrote a
non-zero sample into an overlapping channel pair. In `f32`, `x * 1.0` and
`x + 0.0` are exact, so such a source reached the output bit for bit with no
special path. The check compares slots pairwise and allocates nothing.

## Level meters

Metering is split across the threads (spec [`2026-09-27-meters-design.md`](../superpowers/specs/2026-09-27-meters-design.md), whose section M0 lists the documents each part is verified against).

- **The mixer measures** each slot after its gain (the normalization gain
  included, so the meter shows the normalized level), on the real-time
  thread, without allocating.
  - The peak: the sample peak, or with `BusShared::true_peak` the largest
    of the four phases of the ITU-R BS.1770-5 Annex 2 interpolator
    (`truepeak.rs` in [`fc-dsp`](https://github.com/sanchezfauste/fauste-core/blob/master/docs/technical/dsp.md), the published coefficients).
  - For programme meters, the peak goes through a two-stage rectifier
    integrator (`BusShared::ppm_tau1_ms`/`ppm_tau2_ms`, fall
    `fall_db_per_sec`), fitted so that 5 kHz bursts meet EBU Tech 3205
    table 2.
  - Sums of squares, rectified sums (for the VU), and K-weighted sums of
    squares (`kweight.rs` in [`fc-dsp`](https://github.com/sanchezfauste/fauste-core/blob/master/docs/technical/dsp.md), the ITU-R BS.1770
    filters derived for the bus rate, `BusShared::sample_rate`). Filter
    states are flushed below 1e-20, so silence never runs on subnormal
    numbers.
  - All of it accumulates in `SourceShared` atomics.
- **The conductor meters.**
  - Every tick, `Engine::take_meter_input` takes a player's measurement
    (current plus fading sources; the pre-listen's is dropped, and so is
    that of a CUE source ramping down after a CUE seek, replacement or
    stop, which `PlayerRuntime::cue_outgoing` keeps apart from the
    player's fading sources). The sums are
    taken one by one, inside `BusShared::whole_blocks`: a block rendered
    meanwhile is taken whole in the same reading, never split across ticks.
  - `meter::MeterState` applies the fall of each preset: 20 dB / 1.7 s,
    24 dB / 2.8 s, 20 dB / 1.5 s, or 26 dB / 3 s (K-System peak).
    Non-finite measurements read as silence.
  - The VU is a second-order needle (99 % in 300 ms, 1.25 % overshoot) on
    the rectified average, calibrated so a sine reads its peak level.
  - It keeps the peak hold; the K-System average, two equal first-order
    stages on the mean square (τ = 102.7 ms, so a step reads 99 % of its
    RMS value in 600 ms) solved exactly per tick and read by the AES17
    convention (a sine reads its peak level); and the maximum, counted
    only from what each tick measured (for the VU, its calibrated
    average), which restarts on every start of an entry (a `StartCurrent`, a
    `Crossfade` or a `TransitionStarted`, so the same entry played again
    counts too) and on `EngineRequest::ResetMeterMax` (a click
    on the readout). It also computes momentary (400 ms) and short-term
    (3 s) loudness from 5 ms blocks: L = −0.691 + 10·log10(z_L + z_R).
  - A tick without a device block within 50 ms leaves the level standing,
    and the next block moves it for the whole span. Longer, the meter
    counts silence (the bar falls, and loudness counts silent frames).
  - `meter::mixer_integration` gives the buses their integrator for the
    configured preset. Settings apply at the next tick: the integrator
    constants and the true-peak flag reach every bus, and a preset change
    starts the needles and integrators from rest. The reading goes into
    `PlayerTelemetry::meter`.
  - The programme-meter stages and the K-weighting flush values below
    1e-20, so silence never runs on subnormal numbers. The VU's work per
    tick is bounded (at most one second of needle movement).
- **The interface only draws** the reading: continuous bars on the scale
  of the chosen standard (`widgets::meter_position`, marks from
  `widgets::scale_marks`), coloured by `widgets::zone_of`, with
  `widgets::max_readout` and `widgets::loudness_line`.
  The layout is pure (`widgets::meter_layout`): both ends of the scale are
  always labelled (`scale_marks` includes the digital floor; the alignment
  label gives way to an end label), each label is centred on its line or, at
  the rect's edge, rests on or hangs from it (`MeterLine::label_align`), and
  the scale is a ruler on each side of the bars (`MeterLayout::rulers`): a
  major tick for every label, minor ticks and a thicker white alignment
  tick (`MeterLayout::ticks`, painted with `widgets::tick_colour`). Each
  segment between two ticks of the scale's marks is ruled at the finest
  step of a 0.5/1/2/2.5/5/10 dB ladder that is not finer than the scale's
  own spacing (`widgets::minor_marks`) and keeps the ticks 3 px apart, on
  the multiples of that step in the scale's units. On the digital and
  custom scales only, the layout then labels each segment between two
  adjacent labels more densely (`add_intermediate_labels`): every dBFS
  multiple of the finest step of a 1/2/5 dB ladder that is not finer than
  `minor_step_db`, splits the segment evenly (both of its labels are
  multiples of the step, `on_step`) and keeps every label of the segment 10 px
  (`LABEL_ROW`) apart, or none; a level that is the alignment level labels
  the alignment line. Those labels get major ticks. The label columns are
  as wide as the scale's widest label (`widgets::label_column`, so the
  meter's width, `widgets::meter_width`, follows the meter type), with a
  3 px gap to the ticks. Nothing is drawn over the bars or between them.
  The tick colours are the
  `METER_TICK*` and `METER_ALIGNMENT_TICK` constants in `ui/theme.rs`.
- **Tests** (`tests/it/metering.rs`, `tests/it/mixer.rs`, and
  `filters.rs` of `fc-dsp` for the filters):
  - the BS.1770 coefficients and the 1 kHz gain at every rate;
  - EBU Tech 3341 cases 1, 2, 9, 11, 12 and 14 (loudness) and 15–23
    (true peak);
  - Tech 3205 table 2 (EBU PPM);
  - the DIN integration time;
  - the VU's 99 % time, overshoot and average response;
  - every fall rate, and the hold.

## Buses and device loss

A `Bus` (`bus.rs`) is one open device, keyed by `(backend, device)`, with one
mixer shared by every route to that device. It has a watchdog. A backend
error, or no block asked for by the device for `tuning.watchdog_timeout_ms`
(500 ms; startup grace `tuning.watchdog_startup_grace_ms`, 5 s), marks it
**Lost**. The watchdog counts `BusShared::device_blocks`, which
`MixerRenderer` bumps on every device callback (rendered or not) and the
virtual clock never moves. A virtual-clock thread then renders the same
mixer into a discard buffer at real-time pace, so countdowns, segues and
chaining continue. It keeps the same absolute schedule as the Null output
(`fc_backends::Pacer`, see [backends](https://github.com/sanchezfauste/fauste-core/blob/master/docs/technical/backends.md)): a late wake-up renders
the blocks it owes, so the lost device's timeline does not fall behind the
wall clock. A loss the watchdog finds starts that schedule at the end of
the device's last block, not at the loss: the timeout it waited is made
up at once, whatever `watchdog_timeout_ms` is (`Pacer::with_resync_after`
lets that schedule start up to the timeout plus 1 s in the past; a new
stream's startup grace, longer than that, is not made up). The offset is
measured on the conductor's clock and applied to the real one, so tests
that drive the watchdog ahead of real time do not stall it; and a device that keeps stalling for a moment never puts
the players, and the automation, behind real time. The device is reopened every
`tuning.reconnect_interval_ms` (2 s). A reopened stream starts in standby
(`BusShared::standby`): its callback plays idle fill (DSD silence in DSD
mode, so DoP stays valid) without touching the mixer, and the bus stays
`Lost`. A stream reopened at another rate or buffer (the PCM fallback of a
device back without the DSD stream it carried) restarts the virtual clock
at the new pace, so the timeline keeps real time while it waits. At its
first block `Bus::supervise` stops (joins) the virtual clock
and only then clears `standby`, so the two never render the mixer
together. A reopened stream with no block within the startup grace, or one
that fails, is closed and retried, still `Lost`; the first one of a loss
logs "opened but never started" once. That is what a sound-server output
does when its card is held by another output through a direct `hw:` device:
the server cannot open the card, so its sink never runs. The first open of a
bus and a rate change reopen (no virtual clock running) render at once. A
reader that waits for a block to finish (`BusShared::consistent`,
`whole_blocks`) gives up after 50 ms, so a render thread gone mid-block
cannot hang the conductor.

### Rates and bit-perfect buses

- **Each bus has its own rate.** It starts at its device's own rate
  (`outputs.device_overrides`, `EngineSettings::rate_for`) or
  `outputs.sample_rate`, and asks for the device's own buffer or
  `outputs.buffer_frames` (`buffer_for`). `EngineSettings::from_config` keeps
  only the overrides of devices a route names (`routed_devices`), so the
  system-default output opens at the global values; the store removes
  the overrides, bit-perfect and DSD entries of a device no route names on
  load (`forget_unrouted_devices`). A bus with its own rate or buffer
  keeps the global rate and buffer as its `pcm_fallback`: when the device
  refuses its own values (`BackendError::Unsupported`), the watchdog
  reopens it with the global ones (warn log); a device missing or busy for
  a moment is asked for its own values again at the next retry. After a
  bit-perfect bus follows a file's rate, a device with its own buffer keeps
  a fallback at the new rate with the global buffer. A rate change opens the sources on it again
  (`follow_forced_rate`); a buffer change alone leaves them as they are. The mixer's smoothing and declick
  lengths are in that rate's frames, and the one-block margins use the bus's
  own buffer as the stream runs it (`Engine::buffer_of`, `Bus::buffer_frames`:
  a device may choose its own when it does not take the one asked for). A
  bus opens with its own buffer exactly (`StreamConfig::exact_buffer`), so a
  device that does not take it falls back to the global buffer, not to its
  default; the global buffer and DSD streams are not asked for exactly. Every
  seconds↔frames conversion for a source uses the rate of that source's bus:
  fades, declicks, pause ramps, planned transitions, positions, cart loop
  points and test tones (`Engine::rate_of`, `frames_on`). Workers open each
  source at the rate the engine passes in `LoadOptions::rate`.
- **Bit-perfect buses** are named in `outputs.bit_perfect` and opened with
  `StreamConfig::exclusive`. If exclusive access is refused (`Unsupported` or `Busy`),
  the bus reopens shared and `exclusive_granted` stays false.
- **The rate follows the file.** When a source starts on a bit-perfect bus
  (`prepare_start`), the bus is reopened at the file's rate
  (`Bus::reopen_at`) if all of these hold:
  - the file's format is known (`SourceRequest::format`, from analysis);
  - the rate differs;
  - nothing on the bus sounds (`bus_sounding`: a source that is started,
    requested or waiting to be ready, or a test tone).

  Sources start in `start_current`, in `resume` of a track loaded paused, in
  `start_cue`, and when carts are fired or pre-listened.
- **What survives a reopen:** the mixer, its frame counter and its slots.
  Only the stream is replaced, and `reopen_waiting` re-creates the idle
  sources on the bus (preloads, tracks loaded paused) at the new rate.
- **Refusals:** a refused rate restores the previous one and is remembered
  (`Bus::refused_rates`), so later starts do not reopen the device to ask
  again; the list is cleared when the device comes back after a loss. On an
  exclusive stream the new rate is tried exclusive only (a refusal there is of
  the rate, not of exclusive access); a bus already shared may change rate
  shared. A double failure leaves the bus `Lost`, for the watchdog. The mixer's
  volume smoothing keeps its duration at the new rate (`Mixer::follow_rate`).
- **A busy device is not a refusal.** Backends report a device another client
  holds as `BackendError::Busy` (cpal's `DeviceBusy`: ALSA's `EBUSY` or
  `EAGAIN`, WASAPI's device in use; native DSD's own ALSA open; macOS hog mode
  held by another process). On Linux the sound server can grab a `hw:` device
  in the gap between closing the stream and opening it at the new rate.
  `Bus::reopen_with` tries a busy open again (`open_retrying_busy`),
  `tuning.device_busy_retry_ms` apart, sleeping on the conductor thread,
  while its `BusyBudget` has retries left. The caller takes one budget per
  operation (`Bus::busy_budget`) and passes it to every reopen of that
  operation: the open at the new configuration, the restore of the previous
  one, and the reopens the engine chains (`open_dsd_stream` and its way
  back; the candidates of `reopen_native_as_pcm`). So one operation waits at
  most `device_busy_retries × device_busy_retry_ms`: 60 ms by default, 200 ms
  at the maximum. That wait delays every output's planned events by as much,
  so keep it below `schedule_lead_ms`. Only an idle bus gets retries
  (`prepare_start`, `open_dsd_stream`); a sounding bus gets none
  (`BusyBudget::NONE`), since its stream is closed and no virtual clock
  runs during the wait, so its timeline would stall. Each try passes the
  caller's `now` moved on by the time spent waiting. A device still busy
  restores the previous configuration with a warning and is not added to
  `refused_rates` or `refused_dsd`, so the next start asks again.
- While anything on the bus sounds, the rate never changes, since every
  timeline on the bus is in its frames. Preloads never decide the rate.
  The two rate cuts below are not exceptions: at their reopen nothing on
  the bus sounds (bit-perfect rate and fader spec BR11).
- **Stream rates reach the model (BR1).** At the end of every tick
  `report_stream_rates` compares each bus's rate and refused rates
  (`Bus::refused`, ascending, compared in place) with what it last
  reported (`Engine::reported_rates`) and emits `EngineEvent::StreamRate {
  device, rate, refused }` for each difference. One comparison covers every
  cause: a bus opened, a B3.2 reopen, a rate cut, a refusal, a
  live-settings reopen and the watchdog. A bus opened by an action is
  reported after its `Placed`; a holder that left the bus in the same tick
  is reported `Unplaced` first, so the model drops a rate for a device no
  holder uses. Every `Placed` (`report_placement`) forgets what was last
  reported for its bus, so the rate is reported again: the model forgets a
  device's rate when its last holder leaves, and a holder may come back to
  the bus before it closes.
- **Every source knows its rate.** `Playing::rate` is the rate its worker
  decodes to (`open_source_at`): its bus's rate, or the rate of a planned
  cut. A source never starts at a rate other than its bus's: `take_or_open`
  takes a preload only at the rate the start runs at, `fit_preload` opens a
  preload again when its plan gains or drops a cut (on `Schedule`, and
  before a dispatch without a cut), `reopen_waiting` keeps a waiting source
  that already decodes at the new rate, and `fit_current` opens a waiting
  current again at its bus's rate when a rate change it was prepared for
  did not happen.
- **A scheduled rate cut (BR6).** A bit-perfect player's plan is always
  hard, and `TransitionPlan::StartNextAt::rate_cut` carries the rate the
  device reopens at between the two tracks (decided by the model,
  `fp_model::bit_perfect::rate_cut`). The preload is prepared at that rate
  in advance (`preload_rate`), so the cut does not wait for it to buffer.
  `dispatch` sends only the stop of the current (`StopAt` and
  `RampOutBeforeCut`, the usual declick) and leaves the preload waiting;
  when the mixer reports the current finished, `current_finished` calls
  `end_of_current`. That waits until the device has played the end of the
  track (`played_out`, below; meanwhile the end is held in
  `PlayerRuntime::held_end` and `run_held_ends` looks again every tick),
  then calls `cut_to`, which reopens the bus through `prepare_start` (when
  nothing else sounds there), and starts the next as at any end of stream.
  A start meanwhile takes the player over and a stop drops the held end.
  A pause meanwhile keeps the end held: once it has played, the bus
  reopens (`cut_while_paused`, which takes the cut out of the plan) and
  the next starts on resume; from the cut on, the paused player is quiet
  for L11 (`player_quiet`). If
  something sounds after all (a cart fired since the plan) or the device
  refuses the rate (B3.4), the bus keeps its rate and `cut_to` opens the
  next again at it: it plays resampled, after a longer gap. Without a cut
  the plan is the existing hard join.
- **A rate cut under a hard start (BR8).** `StartCurrent` without a
  crossfade, on a bit-perfect bus not carrying DSD, of a PCM file at
  another rate that was not refused, replacing a track of the same player
  (playing or paused) with nothing else sounding there (`hard_start_cut`,
  `sounding_besides`): the new current is opened at the file's rate and
  waits idle (`PlayerRuntime::rate_cut`). Once per tick, `run_rate_cuts`
  waits until the player's outgoing sources on the bus (the declick tail)
  have ended and the device has played them (`played_out`), reopens the
  bus through `prepare_start` and starts the
  current; if the bus kept its rate (a cart fired in the gap, or the
  device refused the rate, B3.4), `fit_current` opens the current again
  at the stream rate first, so it never plays at the wrong speed. A pause
  or a stop drops the waiting cut, and a resume then follows B3.2. A seek
  keeps it: `seek` replaces the waiting current with a source from the
  seek point at the rate the cut waits for (even when the current was
  opened at the old rate: a track loaded paused and resumed, BR17, or a
  device change in the gap), still idle, so `run_rate_cuts`
  reopens the bus and starts it bit-perfect from there (with the declick
  ramp in of a start inside the audio); if the bus keeps its rate,
  `fit_current` opens it again at the stream rate, still from the seek
  point. Another start replaces the
  waiting current and is decided afresh (`start_current` sets `rate_cut`
  from `hard_start_cut`): at the stream rate it starts at once, at another
  rate it waits for a cut of its own. A start from silence at
  another rate while the device has not yet played the end of what last
  sounded there (a stop's declick, a track's end) waits the same way
  (`hard_start_cut`, BR17), and so does the resume of a track loaded
  paused (`resume`; `PlayerRuntime::rate_cut_fade_in` keeps its fade-in).
  At the same rate, with a crossfade, or from silence that has played
  out, the start is unchanged.
- **Play-out before a rate change.** Closing a stream discards what the
  driver and the device still hold (on ALSA the PCM is dropped, not
  drained), and the mixer renders that far ahead of what is heard. So a
  rate cut never closes the stream as soon as the mixer has rendered the
  last sound: each bus keeps the frame where the last source that
  finished on it ended (`Bus::note_sound_end`, from `BusEvent::Finished`;
  for a paused source that `fade_out` releases at once with a cancel, which
  has no `Finished`, the end of its pause ramp, `pause_ramp_ends`), on its
  own frame clock. `Bus::reopen_with` keeps the clock and forgets the end
  once the new stream is open (what the old one held is gone); only a bus
  removed and created again starts its clock, and its end, over.
  `Bus::played_out` is true once the bus has rendered
  `Bus::play_out_frames` more (the stream's `latency_frames`, else two
  blocks, at most `tuning.play_out_max_ms` at the bus's rate:
  `BusTiming::play_out_max`; a bound that applies is logged once per bus
  and maximum, `set_timing` resetting it, and a zero maximum, which turns
  the wait off, is not logged; a bogus measurement cannot hold the output
  silent). BR6
  (`run_held_ends`), BR8 and the starts from silence above
  (`run_rate_cuts`), carts (`run_waiting_carts`) and the close of a native
  DSD stream (`end_dsd_streams`) wait for it without blocking: they look
  again on the next tick. A cart fired on the cartwall's Main bus when
  `reopen_waits_for_play_out` holds (the start would reopen the bus at
  another rate and its device has not played the last end) is queued in
  `CartwallRuntime::waiting`, with every cart fired after it, and started
  in order once the bus has played out; the waiting carts count as
  sounding there, and `StopCart` removes one. Not covered (BR17's known
  gaps): CUE starts of players and carts (`start_cue`, `start_cart_cue`
  call `prepare_start` at once: only the headphones can lose an end), the
  PCM stream closed by `open_dsd_stream`, and crossfaded starts. Sources
  released with a cancel are not a gap: a paused one ends at its pause
  ramp (above), the others never sounded on the stream. The gap of a rate cut is that much longer
  (about 25–35 ms with 512-frame blocks at 44.1 kHz on a USB converter).
  Measured on hardware with `examples/rate_cut_tail.rs` (see
  [testing](testing.md)). A rate cut reopens with the settings
  the device runs with and never applies a kept change (BR12).
- **`PlayerTelemetry::bit_perfect`** is set when all of these hold:
  - the current source is on its Main bus, which is bit-perfect, `Ok`, and
    exclusive;
  - the file rate equals the bus rate;
  - the file's bits are known and `SampleFormat::holds_bits` accepts them
    for the stream's format;
  - the mixer reports the source unaltered (a normalization gain other
    than 1 alters it like the fader does; the model gives a source on a
    bit-perfect device 0 dB, a factor of exactly 1).

  This drives the BP badge.
- **Tests:** `tests/it/bit_perfect.rs` plays WAV files through `file_opener` on
  an Offline device. It covers the rate changes and refusals, a bit-exact
  comparison of every rendered sample with the file, the `StreamRate`
  reports (`br1_…`), the scheduled and manual rate cuts with their
  fallbacks (`br6_…`, `br8_…`), the quiet guard (`br13_…`) and bit-perfect
  turned off (`br14_…`).

### DSD buses

A bit-perfect bus whose device has a DSD mode (`outputs.dsd_output`: `Dop` or
`Native`) can carry a DSD track unchanged (O25). The code is
`engine/dsd.rs` (the decision and the bookkeeping, on the conductor thread),
plus the mixer's DSD mode.

- **The word stream.** DSD travels as 16-bit words (two bytes per channel, the
  first byte first in time), one word per `f32` sample, at the word rate
  (DSD rate ÷ 16), which is also the bus rate. `source_pair_dsd` makes a
  source with two rings of the same length: the words, and the PCM conversion
  of the same file, resampled to the bus rate like any source. They fill and
  drain in lockstep
  (`push_pair`, `pop_pair`), so a seek or an underrun cannot misalign them.
  Each ring holds `tuning.prebuffer_secs` at the word rate, about 14 MB per
  DSD64 source and 56 MB per DSD256 source. The worker reads the raw bytes
  with `DsdRawReader` (`dsd_file_opener`) and converts the same file to PCM
  with `file_opener`.
- **The mixer's DSD mode** (`BusCommand::DsdMode { on, at_frame }`, up to four
  pending switches ordered by frame). In DSD mode:
  - a DSD source's words are copied to the output as they are (no gain, no
    ramp, no resampling); a fade, ramp or volume that falls due settles at
    its target without being applied, and a ramp in progress freezes and
    resumes when the mode ends;
  - every other slot is consumed without being written (muted);
  - the idle fill is the DSD silence word (`0x69 0x69`) instead of `0.0`, also
    when the device lock is missed;
  - the meters read the PCM ring at unity gain;
  - `mark_unaltered` is false, so BP is not lit.
  `BusCommand::HoldAll { from_frame, until_frame }` holds every slot (no
  consume, start or stop) for the blocks overlapping the range; with equal
  frames only the block straddling it. It lines a PCM start up with a mode
  switch, and holds the mixer while a native stream is reopened as PCM.
- **The DoP stage.** `MixerRenderer` (the device-side renderer) runs a
  `DopEncoder` over the block after the mixer, only in DoP streams, keeping
  the marker alternation across blocks; native streams pack the words in the
  backend. On a native stream, `MixerRenderer` turns every block the mixer
  renders out of DSD mode into the DSD silence word: the stream starts before
  `DsdMode` on reaches the mixer, and its first periods must not carry packed
  PCM (`0.0` packs as `0x00` bytes, which the converter would play as a DC
  step).
- **The decision.** `try_start_dsd` runs in `start_current` and `resume` (a
  track loaded paused), the two places that open the source on air. It builds
  `DsdFacts` (the device's mode, the track's format, the player's volume, the
  request's normalization gain as a linear factor, and whether the device is
  idle) and asks `fp_model::dsd_decision`, which
  returns a `DsdTarget` or a `DsdFallback`: `ModeIsPcm`, `NotDsd`,
  `Multichannel`, `VolumeNotUnity`, `NormalizationGain` (a gain other than
  exactly 1.0: a track that keeps a gain decided before its device became
  bit-perfect, loudness normalization spec N17), `DeviceBusy`, `RateRefused`,
  `FormatTooNarrow` or `StreamRefused`. Every fallback but the first two is
  logged ("DSD converted to PCM"). A track that falls back plays through the
  PCM path. A preload is never turned into a DSD source (it is PCM); a DSD
  start releases a PCM preload of the same entry.
  - `open_dsd_stream` reopens the bus at the word rate with `dsd` set
    (`Bus::reopen_with`, exclusive only) and checks `Bus::dsd_fits`. A refusal
    restores the previous configuration and is remembered per
    `(word rate, kind)` (`refused_dsd`, cleared when the device comes back).
    The refusal is classified as `RateRefused` when the device's listed rates
    lack the word rate, else `StreamRefused`; `FormatTooNarrow` is the
    engine's own DoP format check.
  - Pre-listen and carts never go out as DSD.
- **Silence and tails** (`DsdState`, per bus: `Playing`, `Tail`,
  `Switching`). The DSD silence (`outputs.dsd_silence_ms`) goes out before a
  DSD source starts (`Playing::not_before`), after it ends (`Tail`) and across
  a switch to PCM. A DSD start on a bus in `Tail` at the same kind and word
  rate takes the stream over with no extra silence (the converter is still
  locked); `DsdEnded` is reported for the old entry. At the end of a tail
  (`end_dsd_streams`, from `tick`) a DoP bus leaves DSD mode and a native bus
  is reopened as PCM (`reopen_native_as_pcm`; its stream closes first, so no
  PCM block reaches it). A native stream closes only once the device has
  played its silence too (the tail's end plus `Bus::play_out_frames`), so
  the whole DSD silence reaches the converter, even when it is set to 0. A device that takes native DSD at a word rate need
  not take that rate as PCM (DSD512 never: 1.4112 MHz), so the rate is
  chosen: an idle bus goes back to the PCM configuration it had before the
  DSD (`DsdBus::pcm`, kept by `open_dsd_stream`); a bus with sources on it
  (a native switch) tries the word rate first, so their timelines stay,
  then the PCM configuration before the DSD, then the device's own rate
  or `outputs.sample_rate` (`rate_for`). When the rate changes under
  sources, `follow_forced_rate` opens every player and cart source on the
  bus again at its position at the new rate, as a seek does (a looped
  cart from its cue-in); sources fading out and test tones are cut, a cut
  fade sending what its end would (`ReachedEnd` for a fade stop,
  `FadeCompleted` for the last one of a crossfade). If nothing opens, the
  bus is `Lost` and the watchdog falls back as below. A PCM start over a tail or a switch waits until it ends
  (`before_start_on`).
- **The two mix policies** (`outputs.dsd_mix`), applied by `before_start_on`
  to any start on a bus carrying DSD (the starts loop, `current_finished`,
  `dispatch`, carts, test tones):
  - `ConvertToPcm`: `switch_to_pcm` holds the bus for the DSD silence, then
    leaves DSD mode, and the DSD source goes on from its PCM ring where it
    held. `dispatch` moves the whole transition (the next start, the
    current's stop or fade, the `Dispatched` frame) by that delay. The
    player's own next track comes from a PCM preload, so it always plays
    converted: only the first DSD track after an idle device, or one the
    operator starts (a new start goes through the decision again, and takes a
    tail over), goes out as DSD.
  - `HoldOthers`: nothing interrupts the stream, and the other sources are
    muted by the mixer's DSD mode. The model does not plan an overlapping
    start for a held player (`dsd_holds`: a crossfade becomes a hard start,
    and `StartNextAt` is replaced by a start from `ReachedEnd`, in
    `dsd_hold_continue`), so each track starts after the previous one's tail.
- **Leaving DSD.** The model sends `EngineAction::LeaveDsd` when the volume
  leaves exactly 1.0 (`SetVolume`); `leave_dsd` is `switch_to_pcm`. A fade
  stop of a DSD player is a `Stop` in the reducer (`fade_stop`), and
  `Engine::fade_out` cuts a DSD source with a `Cancel` and a release (no
  fade, no de-click), which also serves `Stop`, `StopNow`, a crossfade out
  of it and a seek (the new source takes its place). Pause and resume use no
  ramp.
- **Telemetry and events.** `PlayerTelemetry::dsd` is true while the current
  source is the `Playing` slot of a DSD bus, and `is_bit_perfect` is false then.
  `EngineEvent::DsdStarted { player, entry, hold_others }` is sent when the
  mixer starts the source (after a re-check of the volume, which switches to
  PCM instead if it left unity meanwhile), and `DsdEnded` when the stream
  ends, switches to PCM or is taken over. The model keeps it in
  `PlayerState::dsd`; `bp_badge` and `dsd_holds_others` drive the badge and the
  notice.
- **Device loss.** The watchdog reconnects through `Bus::reconnect`. A DSD
  configuration comes back only with exclusive access and a stream that fits
  (`dsd_fits`); otherwise the present device is reopened as PCM at the same
  rate, `dsd_lost` is set, and `dsd_stream_lost` drops the record and reports
  `DsdEnded`: the DSD track goes on from its PCM ring. A PCM rate the
  device refuses (`Unsupported`), there or on a PCM bus, falls back to the
  PCM configuration the bus had before the DSD (`Bus::set_pcm_fallback`,
  forgotten once the bus changes PCM rate by itself, except a device's own
  buffer's fallback, kept at the new rate); `Bus::take_rate_change` then tells `tick`,
  which runs `follow_forced_rate`. So no retry is ever stuck on a rate the
  device cannot take. If no PCM open works either, the DSD configuration is
  restored for the next retry.
- **Tests:** `tests/it/dsd_mixer.rs` (the mixer's modes, under `assert_no_alloc`)
  and `tests/it/dsd_output.rs` (the engine on Offline devices, byte for byte);
  `tests/it/dsd_real_music.rs` is opt-in (see [Testing](testing.md)).

## Engine

`Engine` (`engine.rs`) executes model `EngineAction`s:

| Action | Effect |
|---|---|
| `Preload` | ask the worker for a source of the next entry at its cue-in, or at its pending start instead while the player is stopped and the operator chose one (rule 3a, operator feedback 4 Q8.7); `StartCurrent` then asks for the same entry and start, so `take_or_open` uses that preload and Play starts without a gap; attach it idle. A preload is reused, and a repeated `Preload` ignored, only when the entry, the start and the normalization gain all match (`Playing::serves`): the model preloads the same entry again when its gain changes (loudness normalization N12), and the new request replaces the preload. A preload kept for a request with the same gain takes that request's normalization status (normalization off, not measured, excluded, silent, bit-perfect and an applied gain of 0.00 dB all play at 0 dB), so `TransitionStarted` reports the status the model asked for last. Every source is attached with its request's gain, and every reopen (a seek, a forced rate change, a route move, a reconnect) reuses the source's own request, so it keeps the gain (N15); the test tone plays at 1.0. While an entry repeats (R26) the model preloads that same entry, and its `StartNextAt` at cue-out restarts it gaplessly (the old pass gets the usual de-click ramp at the cut). The same pair serves O37: a self-next (the entry on air set as next) is preloaded and restarted in the same way, once; the model tells the pass apart from a repeat pass in `on_event` |
| `StartCurrent` | start the preloaded source, or open one, once ready |
| `Crossfade` | start the next source now and ramp the current one down over `fade_ms` (the model passes `players.crossfade_ms`; `FadeOutAndStop` carries `players.fade_stop_ms`) |
| `Schedule(plan)` | dispatch a `TransitionPlan` (`StopAt` or `StartNextAt { at_secs, fade_current_until_secs, rate_cut }`) to the mixer as exact frames once it is within `schedule_lead_ms`; a `rate_cut` prepares the preload at that rate and reopens a bit-perfect device between the two tracks (see "Rates and bit-perfect buses") |
| `FadeOutAndStop`, `StopNow`, `Pause`, `Resume`, `Seek`, `SetVolume` | ramps and commands on the current source. A stop or seek ramps out a source whose start was sent (`Requested`) or whose pause ramp may still run (`pause_ramp_ends`, plus a block of margin); a source that is silent (never started, held, or paused with the ramp over) is released at once |
| `StartCue`, `StopCue` | a separate source on the player's Cue route. The model sends `StartCue` only for a player with a Cue route (`OutputsConfig::player_has_cue`); a Cue route on the Main output is placed there like any holder (on-air pre-listen spec CA8), and the model decides when such a pre-listen may sound (CA3–CA5). A Cue route to a backend this machine does not have (`cue_target`) ends the CUE at once with `CueEnded`. A pre-listen that shares a channel with a Main (`Engine::cue_on_air`) never reopens a bit-perfect bus at its file's rate (CA7). Its meters never reach a player's or the cartwall's readings (CA9), and over a DSD stream it follows the device's DSD mix policy like a cart (CA10) |
| `SeekCue` | replace the CUE source by one at the target (the CUE plays whole files); it starts idle when the CUE is held, so a held CUE stays held |
| `SetCuePaused` | `BusCommand::Pause`/`Resume` with the pause ramp for an audible source; a source that has not started yet is held idle and started on release. `PlayerRuntime::cue_paused` remembers the state and a new CUE clears it |
| `StartLibraryCue`, `StopLibraryCue`, `SeekLibraryCue`, `SetLibraryCuePaused`, `SetLibraryCueVolume` | the library window's pre-listen, and the phone's Library tab's (see "Library CUE"). The model sends `StartLibraryCue` only when the library has a Cue output (`OutputsConfig::library_has_cue`: a usable route, or no route with `outputs.library.default_output`); a route to a missing backend ends it at once with `LibraryCueEnded { track }` |
| `AddPlayer`, `RemovePlayer` | create or retire a worker and its bookkeeping |
| `LoadPaused` | restore a session: load the source at a position, paused |
| `UpdateSettings` | take a new configuration for new buses and holders, and the tuning (see "Live settings") |
| `ApplyDevice`, `ApplyRoute`, `ApplyAudioSystem` | apply an output change when what it touches is quiet, or at once when forced (see "Live settings") |

The CUE position is `PlayerTelemetry::cue_position_secs`; a held CUE reports a
constant one. A held CUE is released when it is replaced or stopped. An
audible CUE source that is sought, replaced or stopped gets the de-click ramp
in `PlayerRuntime::cue_outgoing`, never in the player's `outgoing`: it is not
on air, so it is not metered, paused, faded or awaited with the player, and it
is released when the mixer reports it finished.

The effective play range is `Track::play_range(use_markers)` in `fp-model`
(`players.use_cue_markers`; off gives 0 to the end of the file, or the source
end while the duration is unknown). `request_from_cue_in`, `request_at`,
`plan_for`, the session restore and `set_marker` (MIX, intro, outro) use it.
Toggling the setting re-preloads the next entry and re-schedules the plan but
never moves a source already sounding. Carts use `cue_in_secs` and
`known_cue_out_secs` and are unaffected.

A known limit: a transition already dispatched to the mixer (within
`schedule_lead_ms` of its frame) still starts the entry it was given, even if
the next changed meanwhile. The model follows the engine
(`TransitionStarted`). A transition counts as executed only once the bus has
rendered past its frame (`now_frame > at_frame`): at exactly that frame it
is still pending, so a fade stop or pause arriving then takes it back
instead of fading a source that never started. A next that is not buffered
yet when its transition is dispatched (or when the current source ends)
starts as soon as it is ready, never before the dispatched frame, rather than
on the frame as silence counted as underruns. It starts only while that
transition stands: a stop, pause, seek or new start takes the transition
back and the waiting next goes back to idle, and a transition counts as
executed only once the next was sent its `Start`.

It turns bus events back into model events: `TransitionStarted` (with the
normalization the started source was opened with, so the model's `on_air`
follows the engine even when a re-preload of the same entry with another
gain raced the transition, loudness normalization spec N11),
`ReachedEnd`, `FadeCompleted`, `SourceFailed`, `PreloadFailed` and
`CueEnded { entry }`. Stale events (for an entry that is no longer current,
or no longer the cue) are ignored by the model. A preload that cannot be
opened is `PreloadFailed`, never `SourceFailed`: the source on air plays on
even when it is the same entry (a repeat). When a command such as Next
arrives in the tick where the mixer has just started a scheduled transition
into something else (a repeating entry's next pass), `start_current`
replaces that start at once and drops its `TransitionStarted`, so the model
stays on the entry it chose. A self-next replay (O37) runs through this same path.

**Routing:** `route_target` maps a configured route to a bus and a channel
pair. A route to a backend this machine does not have falls back to the
default output, so a config copied from another OS still plays.

**Test tones** (`play_test_tone`) render a short sine directly into a source
and attach it to any route. The slot is only taken when both commands fit the
queue, and it is released on `Finished`. The synthesis (1.5 s, a few
milliseconds even at 768 kHz) runs on the conductor, well within
`schedule_lead_ms`.

## Cartwall

Carts play as ordinary sources (`engine/carts.rs`). No real-time code is
added.

- A dedicated worker (`fp-cartwall`) decodes them.
- **Routes:** they play on the cartwall routes (`config.outputs.cartwall`).
  Main falls back to the default output. The model starts no cart
  pre-listen without a Cue route (`OutputsConfig::cartwall_has_cue`); a Cue
  route on the Main output plays there (CA8), and one the engine cannot
  route (a missing backend) ends at once (`CartCueEnded { cart }`; the
  model ignores the end of a pre-listen that is no longer the current one).
- **Exact ends and loops:** each load carries `until_secs` (the cue-out) and
  `looped`. The worker cuts the frames past the end, so a cart finishes
  exactly at its cue-out, and fades the last `declick_ms` before it to zero
  (`LoadOptions::fade_out_frames`) so the cut is not a step. A looped cart reopens at its cue-in and keeps
  filling the same ring, so the loop point has no gap (no fade).
- **Stopping:** a started cart, or one whose start was sent (`Requested`), gets
  a de-click ramp; one that never started is released at once. Neither is reported as ended.
- **Events:** mixer `Finished` becomes `CartEnded` (or `CartCueEnded`). A
  worker failure becomes `CartFailed` once any buffered audio has played.
- **Mixer capacity:** it counts the carts on air, plus room for more.
- **Telemetry:** `Telemetry.carts` and `cart_cue` carry the positions
  (wrapped within the loop for looped carts).
- **Known limit:** a marker change on a cart's track applies from the next
  fire. A cart already playing keeps the end it started with.

## Library CUE

The library window (and on a phone the Library tab, track library spec
§11.1) pre-listens one track at a time on `Holder::LibraryCue`
(`engine/library.rs`, track library spec §8), on the cartwall's pattern. No
real-time code is added.

- **Worker and route:** a worker of its own (`fp-library-cue`), created on
  the first `StartLibraryCue`, decodes it. It plays on the route
  `outputs.library.cue`, or on the default output when it has no route and
  `outputs.library.default_output` is set (LB46, `library_target`), placed
  there as a route-less Main is (L16) and moved with it when the default
  output changes (`apply_audio_system`, L17); a route
  on a Main output plays there (CA8), and
  `Engine::cue_on_air` applies (CA7: it never reopens a bit-perfect bus).
- **Placement before first use:** the engine reports the holder's `Placed`
  (or `Unplaced`) from its start and after each settings update until the
  worker exists, as for the cartwall, so Settings never shows a pending
  change for a route that needs no apply (L3, L13).
- **Playing:** the source plays from the request's `from_secs` (the cue-in,
  or where a stopped click set) to the end of the file, with the request's
  fixed normalization gain. `SeekLibraryCue` replaces the source by one at
  the target, and a held preview stays held; `SetLibraryCuePaused` pauses
  with the pause ramp, or holds a source that has not started yet.
- **Listening level:** the slot's volume (`LibraryCueRuntime::volume`) is
  the operator's listening level (LB59, LB60). `SetLibraryCueVolume`
  stores it (smoothed by the mixer like a fader), also before the worker
  exists (`Engine::library_volume`), and every `StartLibraryCue` sets it
  from `request.volume`. The meter reads after it.
- **De-click:** every tail (a stop, a seek, a replacement) ramps down over `declick_ms` and is released when the mixer
  finishes it, because the preview may share a channel with a Main.
- **Forced rate change:** a source on a bus whose rate is forced is opened
  again at its position measured at the old rate (held if it was held);
  tails ramping down there are cut (`follow_forced_rate_library`).
- **Events:** mixer `Finished` becomes `LibraryCueEnded { track }`, also
  for a worker failure once its buffered audio has played; the model ignores
  the end of a track that is no longer the bar's.
- **Telemetry:** `Telemetry.library_cue` (`LibraryCueTelemetry`) carries the
  track, its position and the preview's own `MeterReading`, from a
  `MeterState` of its own in the conductor. It never reaches a player's or
  the cartwall's reading (CA9); its maximum restarts when another track is
  pre-listened, and `reset_library_cue_meter_max` restarts it.

## Live settings

The engine tells the model what it runs with (live settings spec, L3). At
start, `Engine::new` reports `AudioSystemInUse { configured, in_use }`: the
configured `outputs.backend` and the backend it chose for the default output
(`choose_default_backend`, the same OS preference and availability list
`main` used before), and where the cartwall's Main and Cue would play
(`Placed`, or `Unplaced` for a Cue without a usable route) although it has
no bus before the first cart: the model needs it to ask before the very
first cart pre-listen on a sounding on-air output, and to stop an
unconfirmed pre-listen when the first cart fires (on-air pre-listen spec
CA3, CA5). Adding a player reports `Placed` for its Main and `Placed` or
`Unplaced` for its Cue; the cartwall's first cart reports its two holders
again; removing a player reports `Gone` for both. `Placed` carries the
route the engine holds, the device and the device's running settings
(`DeviceSettings`).

Each open bus keeps the settings it was opened with in `Engine::running`
(`running_settings` for a device). Whatever decides something for an open
bus reads them: bit-perfect rate following (`prepare_start`, the BP badge),
the DSD mode, mix and silence, and the configured PCM rate a native DSD bus
returns to. `EngineSettings::device_settings` gives what a bus would open
with now and equals `fp_model::device_settings` for the same configuration.

`EngineAction::UpdateSettings(config)` replaces `EngineSettings`: new buses,
new players and the cartwall's first cart use it (L13); no open bus changes.
The tuning is read live (§7): fades, pauses, prebuffer, schedule lead and
ready threshold are read where they are used (the ready threshold travels
with each `LoadOptions`, so a source keeps the one it was opened with);
`mixer_headroom` grows each bus's capacity at once; every bus gets
`Bus::set_timing` and a `BusCommand::Tune` with the mixer lengths at its
running rate (a full command queue is tried again next tick); the conductor
reads `conductor_tick_ms` before every sleep. While the cartwall has no bus
yet, a changed cartwall route is reported at once for both its holders
(`Placed` where the route resolves, without opening it; `Unplaced` for a
Cue without a usable route), and so is a moved default output for a Main
without a route, so the model never shows a pending route change for a
holder that has nothing to move.

`Tune` names the rate its lengths were sized for (`at_rate`). The mixer
remembers the rate it last followed (`Mixer::follow_rate`, called when a bus
reopens at another rate), so a `Tune` that was still in the command queue
when the bus reopened (a tuning update and a bit-perfect rate change in the
same tick) is scaled to the rate the mixer runs at.

### Applying a change

The model sends `ApplyAudioSystem`, `ApplyRoute` and `ApplyDevice` when
what they affect is idle in its view, and forced ones for **Apply now**.
The engine keeps each in `Engine::kept` (one per `Target`; a newer one
replaces it) and runs it, at once or on a later tick, when what it touches
is quiet (L11): for a device, its bus; for a route, the holder's own
sources; for the audio system, every bus. Quiet means no started, unpaused
source (current, outgoing, CUE), no cart, no test tone and no DSD silence
running; paused and waiting sources are quiet, except a current waiting
for a rate cut under a hard start (`PlayerRuntime::rate_cut`, bit-perfect
rate and fader spec BR13) and a next waiting behind a held BR6 end
(`PlayerRuntime::held_end`; paused, only until the cut is done), so a kept
change never runs in the cut's gap.
A forced action runs at once.
Each one ends with `EngineEvent::Applied { target, wanted, outcome }`.

- `ApplyDevice` (L12): one `Bus::apply_config` on the open bus with the
  new rate (kept on a bit-perfect device, where the next file sets it),
  buffer and exclusive access; a bus carrying DSD goes back to PCM first.
  The DSD mix and silence are only stored. A new rate, or DSD left, opens
  every source on the bus again at its position (`reopen_on_bus`, also used
  when the watchdog had to change rate): playing sources resume when ready,
  paused and waiting ones stay so, fades and test tones are cut and end as
  they would have. A refusal reopens the running configuration and reports
  `Err` (L14); a forced change first forgets the device's remembered
  refusals. A device that is not there keeps the new configuration and the
  watchdog opens it when it returns (L15). `pcm_fallback` is set again as
  for a new bus. A change for a device every holder has just left (the
  audio system switch ran first, L9) is answered as applied without
  reopening it.
- `ApplyRoute` (L16): the holder's sources are opened again on the new bus
  at their position (`reopen_player_sources`, `reopen_carts`); a device
  open with too few channels for the new pair is reopened with more when it
  is quiet; the cartwall before its first cart only takes the route; a Cue
  route removed while that CUE is open (forced) ends it with `CueEnded` or
  `CartCueEnded`. Reports `Placed` or `Unplaced`.
- `ApplyAudioSystem` (L17): see `backends.md`.

A bus a holder left is closed once nothing uses it, it is quiet and the
mixer has handed every slot back (`close_orphans`, L13), so its device is
released. Removing a player does the same for the buses it used.

## Conductor

`Conductor` (`conductor.rs`) owns `AppState` and the `Engine`. Each tick
(`tuning.conductor_tick_ms`, read again before every sleep:
`Conductor::tick_period`) it:

1. applies queued `Command`s with `fp_model::apply`. Refusals go back to the
   UI on the `rejected` channel;
2. handles at most one engine request (test tone);
3. ticks the engine: it drains bus events, runs watchdogs, dispatches due
   plans and routes events through `fp_model::on_event`;
4. reconciles (preloads and schedules derived from the state) and publishes
   the new `AppState` and `Telemetry`. `model_version` increases on every
   change, which drives autosave.

`Conductor::tick(now)` can be driven by hand. The engine tests and the stress
tests run it on simulated time with the `Offline` backend.
