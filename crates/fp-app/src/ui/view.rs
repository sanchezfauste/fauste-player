//! What each part of the screen shows, derived from the model snapshot and
//! the engine telemetry. Pure functions: everything here is unit-tested.

use fp_model::{
    AppState, EntryId, FileState, PlayMode, PlayerId, PlaylistEntry, PlaylistId, TableColumn,
    Track, TrackId, Transport,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerStatus {
    OnAir,
    Paused,
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowStatus {
    /// This player's current entry.
    Current,
    /// This player's next.
    Next,
    /// On air on another player (1-based player number); players are
    /// independent, so it is only marked (spec §3 rule 22).
    OnAirElsewhere(usize),
    Unavailable,
    Played,
    Normal,
}

/// Cue points as fractions (0..1) of the track length, for the waveform.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MarkerFractions {
    pub position: Option<f32>,
    pub cue_in: Option<f32>,
    pub intro_end: Option<f32>,
    pub outro_start: Option<f32>,
    pub segue_start: Option<f32>,
    pub cue_out: Option<f32>,
    /// Players ignore cue-in and cue-out: the marks are drawn dimmed and
    /// the head and tail are not shaded.
    pub ignored: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlayerView {
    pub status: PlayerStatus,
    pub title: Option<String>,
    pub artist: Option<String>,
    /// "Title – Artist" of the next entry.
    pub next_line: Option<String>,
    pub elapsed: f64,
    /// Track length, when known.
    pub total: Option<f64>,
    /// Seconds to cue-out.
    pub remaining: f64,
    /// The countdown turns red (spec §3 rule 17).
    pub end_warning: bool,
    /// Seconds left of a marked intro (rule 18).
    pub intro: Option<f64>,
    /// `Some(visible)` during the intro's last 3 s (blinking).
    pub intro_blink: Option<bool>,
    /// Seconds from the outro to cue-out (rule 19).
    pub outro: Option<f64>,
    pub markers: MarkerFractions,
    pub mode: PlayMode,
    pub stop_after_current: bool,
    /// The current entry repeats or stops after itself (spec O8).
    pub entry_notice: Option<fp_model::EntryNotice>,
    pub fading: bool,
    /// Length in milliseconds of the running fade (a crossfade or fade stop:
    /// the configured fade; a segue overlap: the overlap).
    pub fade_ms: u32,
    /// Numbers the player's fades: a new value is a new fade.
    pub fade_seq: u64,
    /// What started the running fade (the button that drains its countdown).
    pub fade_origin: fp_model::FadeOrigin,
    pub cueing: bool,
    /// The current source reaches its device unchanged (the BP badge).
    pub bit_perfect: bool,
    /// The current source goes out as DSD, unchanged (the DSD badge).
    pub dsd: bool,
    /// DSD holds the other sources off its output: they are muted.
    pub dsd_holds_others: bool,
    /// The gain badge of the source on air, while the player is not
    /// stopped (loudness normalization spec N18). It shows what the model
    /// asked the engine for when the source started.
    pub gain: Option<GainBadge>,
    /// The Log's header while the music fill plays for it (rework AR16):
    /// the fill's name, the transport and nothing of the song (no cover,
    /// waveform or times; the filler's column shows them).
    pub fill: bool,
}

fn fraction(value: Option<f64>, total: f64) -> Option<f32> {
    value
        .filter(|_| total > 0.0)
        .map(|v| (v / total).clamp(0.0, 1.0) as f32)
}

/// Seconds rounded to a tenth, as the intro badge shows them.
fn tenths(secs: f64) -> f64 {
    (secs * 10.0).round() / 10.0
}

/// Where the markers of `track` and `position` fall on its waveform, as
/// fractions of `total` (operator feedback 4, Q7); all `None` without a
/// length. `ignored` draws cue-in and cue-out as dimmed marks without
/// shading: a player that does not use them, and every CUE, which plays the
/// whole file.
pub fn marker_fractions(
    track: &Track,
    total: f64,
    position: f64,
    ignored: bool,
) -> MarkerFractions {
    MarkerFractions {
        position: fraction(Some(position), total),
        cue_in: fraction(track.markers.cue_in.map(|m| m.secs), total),
        intro_end: fraction(track.intro_end_secs(), total),
        outro_start: fraction(track.outro_start_secs(), total),
        segue_start: fraction(track.segue_start_secs(), total),
        cue_out: fraction(track.markers.cue_out.map(|m| m.secs), total),
        ignored,
    }
}

/// Seconds left of a marked intro at `position` (spec §3 rule 18); `None`
/// without an intro or once it is over.
pub fn intro_left(track: &Track, position: f64) -> Option<f64> {
    track
        .intro_end_secs()
        .filter(|end| position < *end)
        .map(|end| end - position)
}

/// Seconds from `position` to `end` once the outro has started (rule 19);
/// `None` before it or without one.
pub fn outro_left(track: &Track, position: f64, end: f64) -> Option<f64> {
    track
        .outro_start_secs()
        .filter(|outro| position >= *outro)
        .map(|_| (end - position).max(0.0))
}

fn line(title: &str, artist: &str) -> String {
    if artist.is_empty() {
        title.to_owned()
    } else {
        format!("{title} – {artist}")
    }
}

/// The entry a player shows: its current one, or, when stopped, its next
/// (the one Play starts), ready at its cue-in.
pub fn shown_entry(state: &AppState, player: PlayerId) -> Option<EntryId> {
    let p = state.player(player).ok()?;
    p.current.or(p.next)
}

/// Whether `player`'s MIX marker is drawn solid: in Continuous mode, on a
/// player that mixes. A bit-perfect player never does (bit-perfect rate
/// and fader spec BR15): its marker is drawn dim, as in Single mode.
pub fn mix_active(state: &AppState, player: PlayerId) -> bool {
    state
        .player(player)
        .is_ok_and(|p| p.mode == PlayMode::Continuous)
        && !fp_model::bit_perfect_player(state, player)
}

/// What a CUE window shows (feedback 2 spec O12; operator feedback 4, Q7).
/// A CUE plays the whole file, so its times, markers and badges run to the
/// end of the file, not to the cue-out.
#[derive(Debug, Clone, PartialEq)]
pub struct CueWindowView {
    pub player: PlayerId,
    pub entry: EntryId,
    pub title: String,
    pub artist: Option<String>,
    pub elapsed: f64,
    /// File length, when known.
    pub total: Option<f64>,
    /// Seconds to the end of the file; 0 while the length is unknown.
    pub remaining: f64,
    pub paused: bool,
    /// The position as a fraction of the file, for the waveform.
    pub position: Option<f32>,
    /// The markers and the position on the whole file. Cue-in and cue-out
    /// are dimmed marks without shading: a CUE plays the whole file
    /// (operator feedback 4, Q7.5).
    pub markers: MarkerFractions,
    /// Seconds left of a marked intro (spec §3 rule 18); it never blinks,
    /// since a CUE is not on air.
    pub intro: Option<f64>,
    /// Seconds from the outro to the end of the file (Q7.5).
    pub outro: Option<f64>,
    /// The MIX marker looks as on the player (`mix_active`).
    pub mix_active: bool,
    /// "Set as next" has something to do: the cued entry is not
    /// already the explicit next (the entry on air can be, O37).
    pub can_load_next: bool,
}

/// The CUE window of `player`, or `None` while it has no CUE. `position`
/// is the engine's CUE position; without one (or a broken one) the CUE
/// shows the start of its play range, where it begins.
pub fn cue_window_view(
    state: &AppState,
    player: PlayerId,
    position: Option<f64>,
) -> Option<CueWindowView> {
    let p = state.player(player).ok()?;
    let cue = p.cue?;
    let track = state.track_for_entry(cue.entry)?;
    let total = (track.duration_secs > 0.0).then_some(track.duration_secs);
    let start = track
        .play_range(state.config.players.use_cue_markers)
        .cue_in;
    let mut elapsed = position.filter(|v| v.is_finite()).unwrap_or(start).max(0.0);
    if let Some(total) = total {
        elapsed = elapsed.min(total);
    }
    Some(CueWindowView {
        player,
        entry: cue.entry,
        title: track.title.clone(),
        artist: Some(track.artist.clone()).filter(|a| !a.is_empty()),
        elapsed,
        total,
        remaining: total.map_or(0.0, |t| (t - elapsed).max(0.0)),
        paused: cue.paused,
        position: fraction(Some(elapsed), total.unwrap_or(0.0)),
        markers: marker_fractions(track, total.unwrap_or(0.0), elapsed, true),
        intro: intro_left(track, elapsed).map(tenths),
        outro: total.and_then(|end| outro_left(track, elapsed, end)),
        mix_active: mix_active(state, player),
        can_load_next: !(p.next == Some(cue.entry) && p.next_explicit),
    })
}

/// What the library window's preview bar shows (library plan 4, LB34): the
/// bar's track and its pre-listen, always on the whole file.
#[derive(Debug, Clone, PartialEq)]
pub struct LibraryCueView {
    pub track: TrackId,
    pub title: String,
    pub artist: Option<String>,
    /// The name of the track's category; `None`: uncategorised.
    pub category: Option<String>,
    pub transport: Transport,
    pub elapsed: f64,
    /// File length, when known.
    pub total: Option<f64>,
    /// Seconds to the end of the file; `None` while the length is unknown.
    pub remaining: Option<f64>,
    /// The markers and the position on the whole file, `ignored: true`
    /// as on a CUE.
    pub markers: MarkerFractions,
    /// Seconds left of a marked intro.
    pub intro: Option<f64>,
    /// Seconds from the outro to the end of the file.
    pub outro: Option<f64>,
    /// The file can play (not missing or unreadable).
    pub playable: bool,
    /// The library has a Cue output to hear the preview on.
    pub has_route: bool,
}

/// The preview bar's view, or `None` without a track. `position` is the
/// telemetry's, and only when its track is the bar's; while stopped, or
/// without a usable position, the elapsed time is the start point, else
/// the cue-in.
pub fn library_cue_view(state: &AppState, position: Option<f64>) -> Option<LibraryCueView> {
    let cue = &state.library_cue;
    let track = state.library.get(cue.track?)?;
    let total = (track.duration_secs.is_finite() && track.duration_secs > 0.0)
        .then_some(track.duration_secs);
    let start = cue.start_at.filter(|s| s.is_finite()).unwrap_or_else(|| {
        track
            .play_range(state.config.players.use_cue_markers)
            .cue_in
    });
    let live = position.filter(|p| p.is_finite() && cue.transport != Transport::Stopped);
    let mut elapsed = live.unwrap_or(start).max(0.0);
    if let Some(total) = total {
        elapsed = elapsed.min(total);
    }
    Some(LibraryCueView {
        track: track.id,
        title: track.title.clone(),
        artist: Some(track.artist.clone()).filter(|a| !a.is_empty()),
        category: track
            .category
            .and_then(|c| state.categories.get(c))
            .map(|c| c.name.clone()),
        transport: cue.transport,
        elapsed,
        total,
        remaining: total.map(|t| (t - elapsed).max(0.0)),
        markers: marker_fractions(track, total.unwrap_or(0.0), elapsed, true),
        intro: intro_left(track, elapsed).map(tenths),
        outro: total.and_then(|end| outro_left(track, elapsed, end)),
        playable: track.file_state.is_playable(),
        has_route: state.config.outputs.library_has_cue(),
    })
}

/// Feedback 2 spec O17: while `player`'s CUE runs, a single click on a row
/// moves it to that entry. `Some(entry)` when the CUE is on another entry
/// and `clicked` can be played; `None` for no CUE, the entry already cued,
/// a file that is missing or unreadable, or a player without a usable Cue
/// output (spec §4.6). Selection is UI state, so this decision is
/// here and the move itself is the model's `CueEntry`.
pub fn cue_follow_target(state: &AppState, player: PlayerId, clicked: EntryId) -> Option<EntryId> {
    let cue = state.player(player).ok()?.cue?;
    (cue.entry != clicked
        && state.config.outputs.player_has_cue(player)
        && state
            .playable_request(clicked, fp_model::Holder::PlayerCue(player))
            .is_some())
    .then_some(clicked)
}

/// The `elapsed / total` line under the waveform. `unknown` stands for a
/// total that is not known (operator feedback 4, Q1.4: a track played
/// before its analysis whose header gave no length).
pub fn time_text(elapsed: f64, total: Option<f64>, unknown: &str) -> String {
    let total = total
        .filter(|t| t.is_finite() && *t > 0.0)
        .map_or_else(|| unknown.to_owned(), super::format::clock);
    format!("{} / {}", super::format::clock(elapsed), total)
}

/// Everything a player column shows. `position` comes from the engine;
/// `blink_phase` is a clock in seconds for blinking elements.
pub fn player_view(
    state: &AppState,
    player: PlayerId,
    position: Option<f64>,
    blink_phase: f64,
) -> Option<PlayerView> {
    let p = state.player(player).ok()?;
    let status = match p.transport {
        Transport::Playing => PlayerStatus::OnAir,
        Transport::Paused => PlayerStatus::Paused,
        Transport::Stopped => PlayerStatus::Stopped,
    };
    let next_line = p
        .next
        .and_then(|e| state.track_for_entry(e))
        .map(|t| line(&t.title, &t.artist));
    let current = shown_entry(state, player).and_then(|e| state.track_for_entry(e));
    // A track waiting to be played has no position yet: one reported now
    // is left over from the last track.
    let position = position.filter(|_| p.current.is_some());
    let mut view = PlayerView {
        status,
        title: None,
        artist: None,
        next_line,
        elapsed: 0.0,
        total: None,
        remaining: 0.0,
        end_warning: false,
        intro: None,
        intro_blink: None,
        outro: None,
        markers: MarkerFractions::default(),
        mode: p.mode,
        stop_after_current: p.stop_after_current,
        entry_notice: fp_model::entry_notice(state, player),
        fading: p.fading,
        fade_ms: p.fade_ms,
        fade_seq: p.fade_seq,
        fade_origin: p.fade_origin,
        cueing: p.cue.is_some(),
        bit_perfect: false,
        dsd: false,
        dsd_holds_others: fp_model::dsd_holds_others(state, player),
        gain: None,
        fill: false,
    };
    if p.transport != Transport::Stopped
        && let (Some(n), Some(on_air)) =
            (p.on_air, p.current.and_then(|e| state.track_for_entry(e)))
    {
        view.gain = gain_badge(&n, &state.config.loudness, on_air);
    }
    let Some(track) = current else {
        return Some(view);
    };
    let range = track.play_range(state.config.players.use_cue_markers);
    // Rule 3a (operator feedback 4, Q8.6): a stopped player shows where
    // Play will start its next.
    let pending = p
        .pending_start
        .filter(|(e, _)| p.transport == Transport::Stopped && p.next == Some(*e))
        .map(|(_, secs)| secs);
    let pos = position
        .filter(|v| v.is_finite())
        .or(pending)
        .unwrap_or(range.cue_in);
    let cue_out = range.cue_out;
    let total = (track.duration_secs > 0.0).then_some(track.duration_secs);
    view.title = Some(track.title.clone());
    view.artist = Some(track.artist.clone()).filter(|a| !a.is_empty());
    view.elapsed = pos;
    view.total = total;
    view.remaining = (cue_out - pos).max(0.0);
    view.end_warning = status == PlayerStatus::OnAir
        && total.is_some()
        && view.remaining <= state.config.players.end_warning_secs;
    if let Some(left) = intro_left(track, pos) {
        view.intro = Some(tenths(left));
        // The talk-over warning blinks only for a track on its way.
        view.intro_blink =
            (left <= 3.0 && p.current.is_some()).then(|| blink_phase.rem_euclid(1.0) < 0.5);
    }
    view.outro = outro_left(track, pos, cue_out);
    if let Some(total) = total {
        view.markers = marker_fractions(track, total, pos, !state.config.players.use_cue_markers);
    }
    Some(view)
}

/// Why a track cannot be played, as the Fluent key of its tooltip (which
/// takes the file's `$path`); `None` when it can.
pub fn file_problem(track: &Track) -> Option<&'static str> {
    match track.file_state {
        FileState::Ok => None,
        FileState::Missing => Some("file-missing-tip"),
        FileState::Unreadable => Some("file-unreadable-tip"),
    }
}

/// The icon of a track that cannot be played: a file with a cross when it
/// is not found, a warning sign when it cannot be read.
pub fn file_icon(track: &Track) -> &'static str {
    match track.file_state {
        FileState::Missing => egui_phosphor::regular::FILE_X,
        FileState::Ok | FileState::Unreadable => egui_phosphor::regular::WARNING,
    }
}

/// Q2: the track waits for its analysis and its file can be played, so the
/// table says why it has no waveform yet. A missing or unreadable file has
/// its own icon; an analysed one (outdated or not) has nothing pending.
pub fn analysis_pending(track: &Track) -> bool {
    !track.analyzed && track.file_state.is_playable()
}

/// Main spec §6.1: the analysis flag of a row, as its glyph and the key of
/// its tooltip. A running track has its own glyph; a queued one, or one not
/// analysed yet that is not queued, the hourglass ("waiting for analysis").
pub fn analysis_flag(
    track: &Track,
    activity: &crate::activity::AnalysisActivity,
) -> Option<(&'static str, &'static str)> {
    use crate::activity::TrackActivity;
    match activity.of(track.id) {
        Some(TrackActivity::Running) => {
            Some((egui_phosphor::regular::WAVEFORM, "flag-analysis-running"))
        }
        Some(TrackActivity::Queued) => {
            Some((egui_phosphor::regular::HOURGLASS, "flag-analysis-queued"))
        }
        None if analysis_pending(track) => {
            Some((egui_phosphor::regular::HOURGLASS, "flag-analysis-pending"))
        }
        None => None,
    }
}

/// O37: the row of `entry` is the player's next, whatever else it is: the
/// entry on air can be its own next (it plays once more).
pub fn row_is_next(state: &AppState, player: PlayerId, entry: EntryId) -> bool {
    state.player(player).is_ok_and(|p| p.next == Some(entry))
}

/// How a track-table row is drawn (spec §3 rule 1). Takes the row's entry
/// directly: the table already has it, so nothing is searched per row.
pub fn row_status(state: &AppState, player: PlayerId, entry: &PlaylistEntry) -> RowStatus {
    let me = state.player(player).ok();
    if me.is_some_and(|p| p.current == Some(entry.id)) {
        return RowStatus::Current;
    }
    if me.is_some_and(|p| p.next == Some(entry.id)) {
        return RowStatus::Next;
    }
    if let Some(n) = state
        .players
        .iter()
        .position(|p| p.id != player && p.current == Some(entry.id))
    {
        return RowStatus::OnAirElsewhere(n + 1);
    }
    if !state.library.is_playable(entry.track) {
        return RowStatus::Unavailable;
    }
    if entry.is_played_by(player) {
        RowStatus::Played
    } else {
        RowStatus::Normal
    }
}

/// O7: the entry a player's table scrolls to when the application starts:
/// its next entry, when that is in the playlist the table shows. A next in
/// another playlist is left alone (the tab is not switched for it).
pub fn start_scroll_target(state: &AppState, player: PlayerId) -> Option<EntryId> {
    let p = state.player(player).ok()?;
    let next = p.next?;
    let (playlist, _) = state.playlists.find(next)?;
    (playlist == p.playlist).then_some(next)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaylistTimes {
    pub total: f64,
    pub elapsed: f64,
    pub remaining: f64,
}

/// Whole-playlist times (spec §3 rule 20): played entries count in full,
/// on-air entries up to their position.
pub fn playlist_times(
    state: &AppState,
    player: PlayerId,
    playlist: PlaylistId,
    positions: &[(PlayerId, f64)],
) -> PlaylistTimes {
    let use_markers = state.config.players.use_cue_markers;
    let mut total = 0.0;
    let mut elapsed = 0.0;
    for e in state
        .playlists
        .get(playlist)
        .map(|p| p.entries.as_slice())
        .unwrap_or_default()
    {
        let Some(track) = state.library.get(e.track) else {
            continue;
        };
        let range = track.play_range(use_markers);
        let len = range.length();
        total += len;
        // This player's own progress only: players are independent.
        let on_air = state
            .players
            .iter()
            .find(|p| p.id == player && p.current == Some(e.id));
        if let Some(p) = on_air {
            let pos = positions
                .iter()
                .find(|(id, _)| *id == p.id)
                .map_or(range.cue_in, |(_, s)| *s);
            elapsed += (pos - range.cue_in).clamp(0.0, len);
        } else if e.is_played_by(player) {
            elapsed += len;
        }
    }
    PlaylistTimes {
        total,
        elapsed,
        remaining: (total - elapsed).max(0.0),
    }
}

/// The fader curve lives in the model, so MIDI faders share it.
pub use fp_model::volume::{fader_from_gain, gain_from_fader};

/// Gain in dB; `None` for silence (shown as −∞ by the UI).
pub fn volume_db(gain: f32) -> Option<f32> {
    (gain > 0.0 && !gain.is_nan()).then(|| 20.0 * gain.log10())
}

/// How much of a fade is left, from 1 (just started) to 0 (done): the line
/// the Fade stop button drains, as the carts drain theirs. `started` and
/// `now` are UI clock seconds, `fade_ms` the running fade's length. The
/// engine does not report a fade's progress, so the UI times it from the
/// frame that first showed the fade.
pub fn fade_remaining_fraction(started: f64, now: f64, fade_ms: u32) -> f32 {
    if fade_ms == 0 || !started.is_finite() || !now.is_finite() {
        return 0.0;
    }
    let elapsed_ms = (now - started) * 1000.0;
    (1.0 - elapsed_ms / f64::from(fade_ms)).clamp(0.0, 1.0) as f32
}

/// The level shown under the volume fader: dB with one decimal ("0.0",
/// "-6.5"), whole dB from -100 dB down ("-114"); `None` for silence, which
/// the UI shows as −∞.
pub fn volume_readout(gain: f32) -> Option<String> {
    let tenths = (volume_db(gain)? * 10.0).round();
    Some(if tenths == 0.0 {
        "0.0".to_owned()
    } else if tenths <= -1000.0 {
        // No tenths from -100 dB down: the readout stays as narrow as "-60.0".
        format!("{:.0}", tenths / 10.0)
    } else {
        format!("{:.1}", tenths / 10.0)
    })
}

/// How soon to draw the next frame of something that moves on its own, at
/// `max_fps` (`ui.max_fps`; 0: the next frame the display shows).
pub fn animation_period(max_fps: u32) -> std::time::Duration {
    if max_fps == 0 {
        std::time::Duration::ZERO
    } else {
        std::time::Duration::from_secs(1) / max_fps
    }
}

/// Names (lower case) that a software rasterizer's `GL_RENDERER` contains
/// (adaptive frame rate spec AF2).
const SOFTWARE_RENDERERS: [&str; 8] = [
    "llvmpipe",
    "softpipe",
    "swrast",
    "swiftshader",
    "software rasterizer",
    "apple software renderer",
    "gdi generic",
    "microsoft basic render",
];

/// Whether `renderer` (`GL_RENDERER`) draws in software (AF2).
pub fn is_software_renderer(renderer: &str) -> bool {
    let renderer = renderer.to_lowercase();
    SOFTWARE_RENDERERS
        .iter()
        .any(|name| renderer.contains(name))
}

/// What a frame cost in seconds (AF1): eframe's CPU time, plus the swap when
/// the renderer draws in software (with a GPU the swap only waits). `None`
/// without eframe's measure.
pub fn frame_cost(cpu: Option<f32>, swap: Option<f32>, software: bool) -> Option<f32> {
    let swap = if software { swap.unwrap_or(0.0) } else { 0.0 };
    cpu.map(|cpu| cpu + swap)
}

/// The weight of each new frame in the average cost (AF3).
const COST_WEIGHT: f32 = 0.1;
/// How fast a limited rate climbs back, in frames a second per second (AF5).
const CLIMB_PER_SEC: f32 = 5.0;
/// The frames that start a movement and do not count (AF3): the first
/// layout of a track that starts, its waveform, its cover.
const WARMUP_FRAMES: u32 = 10;
/// A frame counts for at most this many times the average (AF3), so one
/// slow frame barely moves it while a sustained cost still shows within a
/// few frames.
const SPIKE_FACTOR: f32 = 3.0;
/// How far the rate moves before a new log line, and how far below the
/// top it must be for the first (AF7).
const NOTE_STEP: f32 = 5.0;

/// With `ui.max_fps` 0 (every display frame) the rate is limited only below
/// this, the common display rate (AF4).
const UNCAPPED_REFERENCE_FPS: f32 = 60.0;

/// The highest rate: `ui.max_fps`, or none (infinity) with 0.
fn ceiling_fps(ui: &fp_model::UiConfig) -> f32 {
    if ui.max_fps == 0 {
        f32::INFINITY
    } else {
        ui.max_fps as f32
    }
}

/// The rate a frame cost of `cost_secs` allows (AF4): the budget's share of
/// a second over the cost, held between `ui.min_fps` (never above the
/// ceiling) and the ceiling. A cost that is not a positive number allows
/// the ceiling; with no ceiling (`max_fps` 0), so does a target at or above
/// `UNCAPPED_REFERENCE_FPS`.
pub fn target_fps(cost_secs: f32, ui: &fp_model::UiConfig) -> f32 {
    let ceiling = ceiling_fps(ui);
    if !(cost_secs.is_finite() && cost_secs > 0.0) {
        return ceiling;
    }
    let floor = (ui.min_fps as f32).min(ceiling);
    let target = (ui.frame_budget_percent as f32 / 100.0 / cost_secs).clamp(floor, ceiling);
    if ceiling.is_infinite() && target >= UNCAPPED_REFERENCE_FPS {
        ceiling
    } else {
        target
    }
}

/// What the adaptive rate has to say to the log (AF7).
#[derive(Debug, Clone, PartialEq)]
pub enum RateNote {
    /// The rate went below the ceiling.
    Limited { fps: f32, cost_ms: f32, budget: u32 },
    /// A limited rate moved by `NOTE_STEP` or more since the last note.
    Changed { fps: f32, cost_ms: f32, budget: u32 },
    /// The rate is back at the ceiling.
    Restored { fps: f32 },
}

/// The frame rate in use while something moves (AF3–AF5).
#[derive(Debug, Clone, Default)]
pub struct AdaptiveRate {
    /// The average frame cost in seconds.
    average: Option<f32>,
    /// The rate below the ceiling; `None` at the ceiling.
    limited: Option<f32>,
    /// When the last counted frame was observed (seconds).
    last: Option<f64>,
    /// The rate the last note gave while limited.
    noted: Option<f32>,
    /// Frames drawn moving since the interface last stood still.
    streak: u32,
}

impl AdaptiveRate {
    /// Takes the cost of the previous frame, drawn `moving` (at the
    /// animation rate) or not, at `now` seconds.
    pub fn observe(
        &mut self,
        cost: Option<f32>,
        moving: bool,
        now: f64,
        ui: &fp_model::UiConfig,
    ) -> Option<RateNote> {
        if !moving {
            self.streak = 0;
            self.last = None;
            return None;
        }
        self.streak = self.streak.saturating_add(1);
        let cost = cost.filter(|c| c.is_finite() && *c > 0.0);
        let Some(cost) = cost.filter(|_| self.streak > WARMUP_FRAMES) else {
            self.last = None;
            return None;
        };
        let average = self
            .average
            .map_or(cost, |a| a + COST_WEIGHT * (cost.min(a * SPIKE_FACTOR) - a));
        self.average = Some(average);
        let dt = self
            .last
            .map_or(0.0, |last| (now - last).clamp(0.0, 1.0) as f32);
        self.last = Some(now);
        let ceiling = ceiling_fps(ui);
        let target = target_fps(average, ui);
        let current = self.limited.unwrap_or(ceiling).min(ceiling);
        let next = if target < current {
            target
        } else {
            target.min(current + CLIMB_PER_SEC * dt)
        };
        // With no ceiling, a rate at the display's is no limit (AF4).
        let uncapped = ceiling.is_infinite() && next >= UNCAPPED_REFERENCE_FPS;
        self.limited = (next < ceiling && !uncapped).then_some(next);
        let cost_ms = average * 1000.0;
        let budget = ui.frame_budget_percent;
        // A rate less than `NOTE_STEP` below the top (the ceiling, or the
        // display's rate with none) is not worth a note: a cost that hovers
        // at the budget moves it there and back all the time (AF7). A range
        // narrower than that notes its floor.
        let top = if ceiling.is_infinite() {
            UNCAPPED_REFERENCE_FPS
        } else {
            ceiling
        };
        let floor = (ui.min_fps as f32).min(ceiling);
        let margin = NOTE_STEP.min(top - floor).max(0.0);
        let noteworthy = self.limited.filter(|fps| top - fps >= margin);
        match (self.noted, noteworthy) {
            (Some(_), _) if self.limited.is_none() => {
                self.noted = None;
                Some(RateNote::Restored { fps: ceiling })
            }
            (None, Some(fps)) => {
                self.noted = Some(fps);
                Some(RateNote::Limited {
                    fps,
                    cost_ms,
                    budget,
                })
            }
            (Some(noted), Some(fps)) if (fps - noted).abs() >= NOTE_STEP => {
                self.noted = Some(fps);
                Some(RateNote::Changed {
                    fps,
                    cost_ms,
                    budget,
                })
            }
            _ => None,
        }
    }

    /// The rate in use, frames a second (infinity: every display frame).
    pub fn fps(&self, ui: &fp_model::UiConfig) -> f32 {
        let ceiling = ceiling_fps(ui);
        self.limited.map_or(ceiling, |fps| fps.min(ceiling))
    }

    /// How soon to draw the next frame of something that moves: at the
    /// ceiling `animation_period(ui.max_fps)`, else one frame of the rate in
    /// use.
    pub fn period(&self, ui: &fp_model::UiConfig) -> std::time::Duration {
        match self.limited {
            Some(fps) if fps.is_finite() && fps > 0.0 && fps < ceiling_fps(ui) => {
                std::time::Duration::from_secs_f64(1.0 / f64::from(fps))
            }
            _ => animation_period(ui.max_fps),
        }
    }
}

/// Whether `reading` still shows on meter `c`'s scale: a level, a peak hold
/// or an average above its bottom. A stopped player's meter falls for a
/// while; the interface draws it falling (phone layout spec PL31).
pub fn meter_moving(reading: &fp_engine::meter::MeterReading, c: &fp_model::MeterConfig) -> bool {
    let shows = |db: &f32| super::widgets::meter_position(*db, c) > 0.0;
    reading.level_db.iter().any(shows)
        || reading.rms_db.iter().any(shows)
        || (c.peak_hold_in_use() && reading.hold_db.iter().any(shows))
}

/// How long an idle interface waits for its next frame, `millis` into the
/// clock's second: until just after the next second, when the clock has
/// changed (PL32). A frame a hair early would ask for another at once.
pub fn idle_wait(millis: u32) -> std::time::Duration {
    std::time::Duration::from_millis(u64::from(IDLE_PAST_SECOND_MS + 1000 - millis.min(999)))
}

/// How often a paused player's blink is drawn: twice per phase of its
/// 2 Hz blink.
const BLINK_FRAME: std::time::Duration = std::time::Duration::from_millis(250);

/// How soon the next frame is due: `moving_period` (the adaptive rate,
/// at most `ui.max_fps`) while something moves (`moving`), four times a second while a paused player or a held library
/// preview blinks, and otherwise just after the clock's next second (PL32;
/// `millis` into the current second), on a phone and on a desktop alike. What changes elsewhere wakes
/// the interface itself (`Controller::set_waker`, the helper threads).
pub fn next_frame(
    state: &AppState,
    telemetry: &fp_engine::conductor::Telemetry,
    millis: u32,
    moving_period: std::time::Duration,
) -> std::time::Duration {
    if moving(state, telemetry) {
        moving_period
    } else if state
        .players
        .iter()
        .any(|p| p.transport == Transport::Paused)
        || (state.library_cue.track.is_some() && state.library_cue.transport == Transport::Paused)
    {
        BLINK_FRAME
    } else {
        idle_wait(millis)
    }
}

/// Whether something on screen moves on its own: `animating`, or a
/// player's or the library CUE's meter still falling (PL31).
pub fn moving(state: &AppState, telemetry: &fp_engine::conductor::Telemetry) -> bool {
    let c = &state.config.meter;
    animating(state)
        || telemetry
            .players
            .iter()
            .any(|(_, t)| meter_moving(&t.meter, c))
        || telemetry
            .library_cue
            .as_ref()
            .is_some_and(|t| meter_moving(&t.meter, c))
}

/// How far past the second an idle frame lands.
const IDLE_PAST_SECOND_MS: u32 = 10;

/// Something on screen moves on its own (a meter, a countdown, a blinking
/// Pause button, the library CUE's position): the interface repaints every
/// frame instead of at the idle rate. A paused CUE still has its `cue`, so
/// its window keeps blinking.
pub fn animating(state: &AppState) -> bool {
    state
        .players
        .iter()
        .any(|p| p.transport == Transport::Playing || p.fading || p.cue.is_some())
        || (state.library_cue.track.is_some() && state.library_cue.transport == Transport::Playing)
}

/// The text a table cell shows for `column` (feedback 2 spec O24). The `#`
/// column draws its own icon and number, so it has none here. A column the
/// track has no value for is empty; the times follow the play range
/// (`use_markers` is `players.use_cue_markers`).
pub fn cell_text(track: &Track, column: TableColumn, use_markers: bool) -> String {
    match column {
        TableColumn::Number => String::new(),
        TableColumn::Title => track.title.clone(),
        TableColumn::Artist => track.artist.clone(),
        TableColumn::Album => track.album.clone(),
        TableColumn::Date => track.date.clone().unwrap_or_default(),
        TableColumn::Genre => track.genre.clone(),
        TableColumn::Duration => {
            if track.duration_secs > 0.0 {
                super::format::clock(track.play_range(use_markers).length())
            } else {
                String::new()
            }
        }
        TableColumn::Intro => track
            .intro_secs(use_markers)
            .map(super::format::clock)
            .unwrap_or_default(),
        TableColumn::FileName => track
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        // A comment may span lines; a cell has one.
        TableColumn::Comment => track
            .comment
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" "),
    }
}

/// A line of the row tooltip (feedback 2 spec O23).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TipField {
    /// The reason the file cannot be played (Q9.1).
    Problem,
    Title,
    Artist,
    Album,
    Date,
    Genre,
    Duration,
    Format,
    Path,
}

/// What the row tooltip shows for `track`: the reason the file cannot be
/// played first (`problem`, when there is one and it is not blank), then the
/// fields it has, in this order. Album artist, composer and comment are left
/// to the editor.
pub fn track_tooltip(track: &Track, problem: Option<&str>) -> Vec<(TipField, String)> {
    let mut lines = Vec::new();
    if let Some(reason) = problem.filter(|r| !r.trim().is_empty()) {
        lines.push((TipField::Problem, reason.to_owned()));
    }
    let mut text = |field, value: &str| {
        if !value.is_empty() {
            lines.push((field, value.to_owned()));
        }
    };
    text(TipField::Title, &track.title);
    text(TipField::Artist, &track.artist);
    text(TipField::Album, &track.album);
    text(TipField::Date, track.date.as_deref().unwrap_or_default());
    text(TipField::Genre, &track.genre);
    if track.duration_secs.is_finite() && track.duration_secs > 0.0 {
        text(
            TipField::Duration,
            &super::format::clock(track.duration_secs),
        );
    }
    text(TipField::Format, &format_line(track));
    text(TipField::Path, &track.path.display().to_string());
    lines
}

/// A Fluent message and its arguments, already formatted; translated where
/// it is painted, so the view stays a pure function.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub key: &'static str,
    pub args: Vec<(&'static str, String)>,
}

impl Message {
    fn new(key: &'static str, args: &[(&'static str, String)]) -> Self {
        Self {
            key,
            args: args.to_vec(),
        }
    }
}

/// How the gain badge is coloured (loudness normalization spec N18).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadgeTone {
    Normal,
    Amber,
}

/// The gain badge of a player header and its tooltip lines (N18).
#[derive(Debug, Clone, PartialEq)]
pub struct GainBadge {
    pub text: Message,
    pub tone: BadgeTone,
    pub tip: Vec<InfoLine>,
}

/// One decimal with the true minus sign; `−0.0` is shown as `0.0` and a
/// value that is not a number as `—`.
fn decimal(value: f32) -> String {
    if !value.is_finite() {
        return "—".to_owned();
    }
    let text = format!("{:.1}", value.abs());
    if value < 0.0 && text != "0.0" {
        format!("−{text}")
    } else {
        text
    }
}

/// A gain in dB as the badge shows it: signed, one decimal, "0.0" under
/// 0.05 dB (and for a value that is not a number).
pub fn signed_db(db: f32) -> String {
    if !db.is_finite() || db.abs() < 0.05 {
        "0.0".to_owned()
    } else if db > 0.0 {
        format!("+{}", decimal(db))
    } else {
        decimal(db)
    }
}

/// N18: the badge for the normalization of the source on air. Every source
/// that plays unchanged reads "0.0 dB" in amber and says why only in the
/// tooltip. A bit-perfect player always plays at unity gain; it says so only
/// while normalization is on (with it off nothing is normalized anywhere).
pub fn gain_badge(
    n: &fp_model::Normalization,
    config: &fp_model::LoudnessConfig,
    track: &Track,
) -> Option<GainBadge> {
    use fp_model::NormalizationStatus as S;
    // Every badge explains the gain the source started with, against what
    // the current settings give (N11).
    let badge = |tone: BadgeTone, bit_perfect: bool| GainBadge {
        text: Message::new("badge-gain", &[("gain", signed_db(n.gain_db))]),
        tone,
        tip: gain_info(track, config, bit_perfect, Some(n)),
    };
    match n.status {
        S::Off | S::Silent => None,
        S::BitPerfect if !config.normalize => None,
        S::BitPerfect => Some(badge(BadgeTone::Amber, true)),
        S::NotMeasured | S::Excluded => Some(badge(BadgeTone::Amber, false)),
        S::Applied { .. } => Some(badge(BadgeTone::Normal, false)),
    }
}

/// What a line of the gain information is, in the order they come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InfoKind {
    /// Integrated loudness measured for the track.
    Measured,
    /// Its true peak.
    TruePeak,
    /// The loudness every track is brought to.
    Target,
    /// The gain normalization gives with trim 0, or why it gives none.
    AutoGain,
    /// The operator's trim in use.
    Trim,
    /// The gain wanted when a limit held it back.
    Wanted,
    /// The limit that held the gain back.
    Limit,
    /// A sentence that spans both columns.
    Note,
    /// The gain the track plays with; always the last line.
    Result,
}

/// The right-hand side of an [`InfoLine`].
#[derive(Debug, Clone, PartialEq)]
pub enum InfoValue {
    /// A figure with its unit (`−14.2 LUFS`), the same in every language.
    Text(String),
    /// A translated phrase.
    Message(Message),
}

/// One labelled line of the gain information.
#[derive(Debug, Clone, PartialEq)]
pub struct InfoLine {
    pub kind: InfoKind,
    /// The label (for a [`InfoKind::Note`], the whole sentence).
    pub label: Message,
    pub value: InfoValue,
}

impl InfoLine {
    fn text(kind: InfoKind, key: &'static str, value: String) -> Self {
        Self {
            kind,
            label: Message::new(key, &[]),
            value: InfoValue::Text(value),
        }
    }

    fn message(kind: InfoKind, key: &'static str, value: Message) -> Self {
        Self {
            kind,
            label: Message::new(key, &[]),
            value: InfoValue::Message(value),
        }
    }
}

/// A gain with its unit: `+4.0 dB`, `0.0 dB`.
fn gain_text(db: f32) -> String {
    format!("{} dB", signed_db(db))
}

/// N19, N20: everything that explains a track's gain, one labelled line
/// each, in this order: integrated loudness and true peak (as measured), the
/// target, the automatic gain (or why there is none), the trim, the gain
/// wanted and the limit that held it back, notes, and last the resulting
/// gain. The gain badge tooltip, the loudness editors and the playlist row
/// tooltip all draw these lines, so they cannot drift apart.
///
/// `bit_perfect` is whether the player the track plays on is. `actual` is
/// the normalization of a source already on air: when the current settings
/// would not give that gain (N11), the lines only say so and show it.
/// Every figure comes from the model (`fp_model::normalization`).
pub fn gain_info(
    track: &Track,
    config: &fp_model::LoudnessConfig,
    bit_perfect: bool,
    actual: Option<&fp_model::Normalization>,
) -> Vec<InfoLine> {
    use fp_model::NormalizationStatus as S;
    let result = |db: f32| InfoLine::text(InfoKind::Result, "info-result", gain_text(db));
    let full = fp_model::normalization(config, track, bit_perfect);
    if let Some(n) = actual
        && *n != full
    {
        return vec![
            InfoLine {
                kind: InfoKind::Note,
                label: Message::new("tip-gain-earlier-settings", &[]),
                value: InfoValue::Text(String::new()),
            },
            result(n.gain_db),
        ];
    }
    let mut lines = Vec::new();
    match track.loudness {
        Some(m) => {
            lines.push(InfoLine::text(
                InfoKind::Measured,
                "info-measured",
                m.integrated_lufs
                    .map_or_else(|| "—".to_owned(), |l| format!("{} LUFS", decimal(l))),
            ));
            lines.push(InfoLine::text(
                InfoKind::TruePeak,
                "info-true-peak",
                format!("{} dBTP", decimal(m.true_peak_dbtp)),
            ));
        }
        None => lines.push(InfoLine::message(
            InfoKind::Measured,
            "info-measured",
            Message::new("info-not-measured", &[]),
        )),
    }
    lines.push(InfoLine::text(
        InfoKind::Target,
        "info-target",
        format!("{} LUFS", decimal(config.target_lufs)),
    ));
    // The automatic gain is the plain difference to the target; the trim and
    // the limits come after it, so the lines add up to the result.
    let measured = track.loudness.and_then(|m| m.integrated_lufs);
    let edit = track.loudness_edit;
    let none = if edit.excluded {
        Some("info-none-excluded")
    } else if bit_perfect {
        Some("info-none-bit-perfect")
    } else if !config.normalize {
        Some("info-none-off")
    } else if track.loudness.is_none() {
        Some("info-none-unmeasured")
    } else if measured.is_none() {
        Some("info-none-silent")
    } else {
        None
    };
    lines.push(match (none, measured) {
        (None, Some(lufs)) => InfoLine::text(
            InfoKind::AutoGain,
            "info-auto-gain",
            gain_text(fp_model::wanted_gain_db(config, lufs, 0.0)),
        ),
        (key, _) => InfoLine::message(
            InfoKind::AutoGain,
            "info-auto-gain",
            Message::new(key.unwrap_or("info-none-silent"), &[]),
        ),
    });
    let trim = fp_model::trim_in_use(config, &edit);
    let has_trim = !edit.excluded && edit.trim_db.is_finite() && edit.trim_db != 0.0;
    if has_trim {
        let in_use = signed_db(trim);
        let saved = signed_db(edit.trim_db);
        // Compared as shown: a limit below the precision shown is no limit
        // the operator could read.
        lines.push(if in_use == saved {
            InfoLine::text(InfoKind::Trim, "info-trim", format!("{in_use} dB"))
        } else {
            InfoLine::message(
                InfoKind::Trim,
                "info-trim",
                Message::new(
                    "info-trim-limited",
                    &[
                        ("trim", in_use),
                        ("saved", saved),
                        ("max", decimal(fp_model::max_trim_in_use(config))),
                    ],
                ),
            )
        });
    }
    if let S::Applied {
        limited: Some(limit),
    } = full.status
        && let Some(lufs) = measured
    {
        use fp_model::GainLimit;
        if has_trim {
            lines.push(InfoLine::text(
                InfoKind::Wanted,
                "info-wanted",
                gain_text(fp_model::wanted_gain_db(config, lufs, trim)),
            ));
        }
        lines.push(InfoLine::message(
            InfoKind::Limit,
            "info-limit",
            match limit {
                GainLimit::TruePeak => Message::new(
                    "info-limit-peak",
                    &[("ceiling", decimal(config.true_peak_ceiling_dbtp))],
                ),
                GainLimit::MaxBoost => {
                    Message::new("info-limit-boost", &[("max", decimal(config.max_boost_db))])
                }
            },
        ));
    }
    if !config.normalize {
        lines.push(InfoLine {
            kind: InfoKind::Note,
            label: Message::new("loudness-off-note", &[]),
            value: InfoValue::Text(String::new()),
        });
    }
    lines.push(result(match full.status {
        S::Applied { .. } => full.gain_db,
        _ => 0.0,
    }));
    lines
}

/// `FLAC · 44.1 kHz · 16 bit`, `MP3 · 44.1 kHz · 320 kbps`: the codec is the file extension, in capitals.
fn format_line(track: &Track) -> String {
    let mut parts = Vec::new();
    if let Some(ext) = track.path.extension().and_then(|e| e.to_str()) {
        parts.push(ext.to_uppercase());
    }
    if let Some(f) = track.format {
        if f.sample_rate > 0 {
            let khz = f64::from(f.sample_rate) / 1000.0;
            let text = if khz.fract().abs() < 1e-9 {
                format!("{khz:.0}")
            } else {
                format!("{khz:.1}")
            };
            parts.push(format!("{text} kHz"));
        }
        if let Some(bits) = f.bits {
            parts.push(format!("{bits} bit"));
        }
        if let Some(bitrate) = f.bitrate.filter(|b| *b > 0) {
            parts.push(format!("{} kbps", (f64::from(bitrate) / 1000.0).round()));
        }
    }
    parts.join(" · ")
}

/// Why the tags of `track` cannot be edited now, if they cannot: the model's
/// rule plus the format's writability, judged from the path's extension (no
/// I/O on the interface thread).
pub fn tag_edit_availability(
    state: &AppState,
    track: fp_model::TrackId,
) -> Option<fp_model::TagEditBlock> {
    let writable = state
        .library
        .get(track)
        .is_some_and(|t| fp_analysis::tags::can_write_tags(&t.path));
    fp_model::tag_edit_block(state, track, writable)
}
