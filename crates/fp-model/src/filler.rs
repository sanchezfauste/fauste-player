//! The music filler (automation spec AU27–AU29): a player of its own,
//! kept last in `AppState::players`, that fills its own playlist from a
//! rotation and trims what it played. The playlist is never listed with
//! the operator's playlists.

use std::collections::{HashMap, HashSet};

use crate::command::EngineAction;
use crate::ids::{EntryId, PlayerId, PlaylistId, RotationId};
use crate::player::{PlayMode, PlayerState};
use crate::playlist::Playlist;
use crate::rotation_cursor::RotationCursor;
use crate::state::AppState;
use chrono::NaiveDateTime;

#[derive(Debug, Clone, PartialEq)]
pub struct FillerState {
    pub player: PlayerId,
    pub playlist: PlaylistId,
    /// The rotation it plays; `None` plays the default (AU4).
    pub rotation: Option<RotationId>,
    pub cursor: RotationCursor,
    /// Rows the filler added and may replace (AU28); every other row of
    /// the playlist was added or moved by the operator.
    pub generated: HashSet<EntryId>,
    /// The last top-up found nothing to play (AU34 alert); runtime only.
    pub starved: bool,
    /// The row on air and when the model first saw it there (AU25: when
    /// the rows ahead will start); runtime only.
    pub current_since: Option<(EntryId, NaiveDateTime)>,
    /// How many picks before a block found no track that fits and took
    /// the one that cuts least (AU25); runtime only.
    pub unfitted: u64,
    /// The generated rows taken that way, so a hand-over cut of one is
    /// known to be planned (AU25); runtime only.
    pub unfitted_rows: HashSet<EntryId>,
    /// The row on air the queue was last fitted for (AU25); runtime only.
    pub fitted_for: Option<EntryId>,
    /// When the song on air was paused (runtime only): a pause moves
    /// `current_since` on by its length when the song plays on, so the
    /// rows ahead start later.
    pub paused_since: Option<NaiveDateTime>,
    /// For each generated row not yet played, the cursor as it stood
    /// before the row was chosen (runtime only): rows that leave the
    /// queue unplayed give their rotation turns back, so the rotation goes
    /// on from the last row kept (a station ID step of 1 never plays twice
    /// in a row because the songs between were chosen again).
    pub rewind: HashMap<EntryId, RotationCursor>,
}

/// Creates the filler (a stopped player last in `players` and an empty
/// playlist named `playlist_name`) when there is none; returns the engine
/// actions.
pub fn ensure(state: &mut AppState, playlist_name: &str) -> Vec<EngineAction> {
    if state.filler.is_some() {
        return Vec::new();
    }
    let playlist = state.ids.playlist();
    state.playlists.add(Playlist::new(playlist, playlist_name));
    let player = state.ids.player();
    state
        .players
        .push(PlayerState::new(player, playlist, PlayMode::Continuous));
    let cursor = RotationCursor::new(state.rotations.default_id().unwrap_or(RotationId(0)));
    // A station that never automates never sees the Music column.
    if !state.layout.hidden_players.contains(&player) {
        state.layout.hidden_players.push(player);
    }
    state.filler = Some(FillerState {
        player,
        playlist,
        rotation: None,
        cursor,
        generated: HashSet::new(),
        starved: false,
        current_since: None,
        unfitted: 0,
        unfitted_rows: HashSet::new(),
        fitted_for: None,
        paused_since: None,
        rewind: HashMap::new(),
    });
    vec![EngineAction::AddPlayer { player }]
}

/// The fallback length of a row whose track has no known duration.
pub const UNKNOWN_LENGTH_SECS: f64 = 180.0;
/// At most this many rows are added by one `settle`, whatever the lengths:
/// a bound on the work of one step, not an operator limit.
pub const MAX_ADDED_PER_SETTLE: usize = 50;

/// How long a row plays, for the look-ahead.
fn row_secs(state: &AppState, entry: EntryId) -> f64 {
    let length = state
        .track_for_entry(entry)
        .map(|t| {
            let range = t.play_range(state.config.players.use_cue_markers);
            range.cue_out - range.cue_in
        })
        .unwrap_or(0.0);
    if length.is_finite() && length > 0.0 {
        length
    } else {
        UNKNOWN_LENGTH_SECS
    }
}

/// Where the filler's list stands: the rows before `anchor` are history,
/// the rows from `anchor` on are ahead. A next after the row on air wins
/// (AR13): the rows between them will not play.
fn anchor(state: &AppState, f: &FillerState) -> usize {
    let Some(list) = state.playlists.get(f.playlist) else {
        return 0;
    };
    let Some(player) = state.players.iter().find(|p| p.id == f.player) else {
        return list.entries.len();
    };
    let current = player.current.and_then(|c| list.position(c));
    let next = player.next.and_then(|n| list.position(n));
    match (current, next) {
        // A next back before the row on air: the rows after the row on air
        // stay ahead, so the row on air is never among them.
        (Some(c), Some(n)) if n <= c => c + 1,
        (_, Some(n)) => n,
        (Some(c), None) => c + 1,
        (None, None) => list.entries.len(),
    }
}

/// The rows before `played_end` have played: those before the row on air,
/// or before `anchor` when nothing is on air. Rows skipped by a next
/// further down are not history.
fn played_end(state: &AppState, f: &FillerState) -> usize {
    let current = state
        .players
        .iter()
        .find(|p| p.id == f.player)
        .and_then(|p| p.current)
        .and_then(|c| state.playlists.get(f.playlist)?.position(c));
    current.unwrap_or_else(|| anchor(state, f))
}

/// The first playable row after the last one `filler` aired: the rows it
/// aired are history (AU27) and never play again by order, even when the
/// rows queued after them were replaced (a new rotation) while it was
/// stopped.
pub(crate) fn first_ahead(state: &AppState, filler: PlayerId) -> Option<EntryId> {
    let playlist = state.filler.as_ref()?.playlist;
    let entries = &state.playlists.get(playlist)?.entries;
    let from = entries
        .iter()
        .rposition(|e| e.is_played_by(filler))
        .map_or(0, |i| i + 1);
    entries
        .iter()
        .skip(from)
        .find(|e| state.library.is_playable(e.track))
        .map(|e| e.id)
}

/// AU27, AU28: trims the played rows beyond `filler_played_kept` and tops
/// the list up to `filler_lookahead_mins` from the filler's rotation.
pub(crate) fn settle(state: &mut AppState, out: &mut Vec<EngineAction>) {
    let Some(f) = state.filler.clone() else {
        return;
    };
    note_current(state, &f);
    // Rows the operator removed give nothing back.
    if let Some(filler) = state.filler.as_mut() {
        let generated = &filler.generated;
        filler.rewind.retain(|e, _| generated.contains(e));
        filler.unfitted_rows.retain(|e| generated.contains(e));
    }
    trim(state, &f, out);
    drop_beyond(state, &f, out);
    refit(state, out);
    top_up(state);
}

/// Keeps `current_since` on the filler's row on air.
fn note_current(state: &mut AppState, f: &FillerState) {
    let player = state
        .players
        .iter()
        .find(|p| p.id == f.player)
        .filter(|p| p.transport != crate::player::Transport::Stopped);
    let current = player.and_then(|p| p.current);
    let paused = player.is_some_and(|p| p.transport == crate::player::Transport::Paused);
    let now = state.local_now;
    let mut paused_since = f.paused_since;
    let since = match current {
        Some(entry) if f.current_since.is_some_and(|(e, _)| e == entry) => {
            f.current_since.map(|(e, at)| match paused_since {
                // The song stood still while paused: it started that much
                // later, as far as the rows ahead are concerned.
                Some(p) if !paused => {
                    paused_since = None;
                    (e, at + (now - p).max(chrono::TimeDelta::zero()))
                }
                _ => (e, at),
            })
        }
        Some(entry) => {
            paused_since = None;
            Some((entry, now))
        }
        None => {
            paused_since = None;
            None
        }
    };
    if paused && paused_since.is_none() {
        paused_since = Some(now);
    }
    if let Some(filler) = state.filler.as_mut() {
        filler.current_since = since;
        filler.paused_since = paused_since;
    }
}

/// How long after a row starts the row after it starts (AU25): to the
/// segue point when `players.auto_segue` is on and the track has one
/// strictly inside its play range (as the player's own plan), else to the
/// end; an unknown length counts as `UNKNOWN_LENGTH_SECS`.
pub(crate) fn lead_secs(state: &AppState, entry: EntryId) -> f64 {
    state
        .track_for_entry(entry)
        .and_then(|t| crate::selection::timing(state, t.id))
        .map_or(UNKNOWN_LENGTH_SECS, |(_, lead)| lead)
}

/// When each row of the filler's list from its anchor on is expected to
/// start (AU25): the first when the row on air reaches its lead (never
/// before now), or now when nothing plays; each next one a lead later.
pub fn starts_ahead(state: &AppState) -> Vec<(EntryId, NaiveDateTime)> {
    match state.filler.as_ref() {
        Some(f) => timeline(state, f).0,
        None => Vec::new(),
    }
}

/// `starts_ahead`, and when a row added after the last would start.
fn timeline(state: &AppState, f: &FillerState) -> (Vec<(EntryId, NaiveDateTime)>, NaiveDateTime) {
    let now = state.local_now;
    let mut at = match f.current_since {
        Some((entry, since)) => (since + millis(lead_secs(state, entry))).max(now),
        None => now,
    };
    let mut out = Vec::new();
    if let Some(list) = state.playlists.get(f.playlist) {
        for e in list.entries.iter().skip(anchor(state, f)) {
            out.push((e.id, at));
            at += millis(lead_secs(state, e.id));
        }
    }
    (out, at)
}

fn millis(secs: f64) -> chrono::TimeDelta {
    chrono::TimeDelta::milliseconds((secs * 1000.0).round() as i64)
}

fn secs_between(from: NaiveDateTime, to: NaiveDateTime) -> f64 {
    (to - from).num_milliseconds() as f64 / 1000.0
}

/// AU25: the row starting at `start` is still audible at the block's
/// start, so it is the last before the block (unknown length: no).
fn covers(state: &AppState, entry: EntryId, start: NaiveDateTime, block: NaiveDateTime) -> bool {
    start < block
        && state
            .track_for_entry(entry)
            .and_then(|t| crate::selection::timing(state, t.id))
            .is_some_and(|(length, _)| start + millis(length) >= block)
}

/// AU25: the cut of a hand-over fade of `fade_ms` that starts with the
/// filler's song at `position_secs` (the engine's position, in track
/// seconds): what is left of the song after the fade, when that is more
/// than `automation.max_fade_cut_secs`. It is planned when the song was
/// taken because none fitted; otherwise the music ran late after the
/// queue was fitted (a stalling output, a seek, a wrong length).
pub fn hand_over_cut(state: &AppState, position_secs: f64, fade_ms: u32) -> Option<HandOverCut> {
    let f = state.filler.as_ref()?;
    let entry = state
        .players
        .iter()
        .find(|p| p.id == f.player)
        .filter(|p| p.transport != crate::player::Transport::Stopped)
        .and_then(|p| p.current)?;
    let end = state
        .track_for_entry(entry)?
        .play_range(state.config.players.use_cue_markers)
        .known_end()
        .filter(|e| e.is_finite())?;
    let secs = end - position_secs - f64::from(fade_ms) / 1000.0;
    (secs > f64::from(state.config.automation.max_fade_cut_secs)).then(|| HandOverCut {
        secs,
        planned: f.unfitted_rows.contains(&entry),
    })
}

/// AU25: a cut beyond the maximum at the filler's hand-over.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HandOverCut {
    /// What is left of the song after the fade, in seconds.
    pub secs: f64,
    /// The song was taken because no song fitted (the one that cuts
    /// least): the cut was known when it was chosen.
    pub planned: bool,
}

/// AU24, AU25: what the filler's last song must reach, the coming
/// block's start. The fade before it ends there, so a song that ends
/// inside the fade would leave the block to start early.
fn block_at(state: &AppState) -> Option<NaiveDateTime> {
    crate::automation::coming_start(state)
}

/// AU24: when the filler's fade before the coming block starts; no row
/// starts after it.
fn fade_from(block: NaiveDateTime, state: &AppState) -> NaiveDateTime {
    block - chrono::TimeDelta::milliseconds(i64::from(state.config.automation.block_fade_ms))
}

/// AU25: what a row starting `gap_secs` before the block must fit.
fn fit_for(state: &AppState, gap_secs: f64) -> crate::selection::Fit {
    let a = &state.config.automation;
    // A song must leave more than the fade before the block, or the next
    // could not start before the fade and the block would start early.
    let fade_secs = f64::from(a.block_fade_ms) / 1000.0;
    crate::selection::Fit {
        gap_secs,
        max_cut_secs: f64::from(a.max_fade_cut_secs),
        min_play_secs: f64::from(a.min_song_play_secs).max(fade_secs + 0.001),
    }
}

/// The loaded next of a playing filler is chosen again (AU25) only while
/// it starts at least this many seconds away, so the engine prepares the
/// new one in time. It tunes the algorithm; it is not an operator limit.
pub const NEXT_REFIT_LEAD_SECS: f64 = 20.0;

/// AU25: once per song on air while a block is coming (and again after a
/// pause), the generated rows
/// from the loaded next on are checked against the timeline (the queue
/// drifts with segues, pauses and edits); the first that no longer fits
/// leaves with every generated row after it, and the top-up chooses
/// again. The current row, the operator's rows and a next that starts
/// soon (or that the operator set) stay.
fn refit(state: &mut AppState, out: &mut Vec<EngineAction>) {
    let Some(f) = state.filler.clone() else {
        return;
    };
    let player = state.players.iter().find(|p| p.id == f.player);
    // A pause moves every row after it: the queue is fitted again as soon
    // as the song plays on.
    if player.is_some_and(|p| p.transport == crate::player::Transport::Paused) {
        if let Some(filler) = state.filler.as_mut() {
            filler.fitted_for = None;
        }
        return;
    }
    let Some(block) = block_at(state) else {
        return;
    };
    let current = player
        .filter(|p| p.transport != crate::player::Transport::Stopped)
        .and_then(|p| p.current);
    if current.is_none() || f.fitted_for == current {
        return;
    }
    let rows = timeline(state, &f).0;
    // The loaded next stays when the operator chose it, or when it starts
    // too soon to be prepared again; otherwise it is checked like the rest
    // (a pause or an edit moved the timeline it was chosen for).
    let keep_next = player.and_then(|p| p.next).filter(|n| {
        player.is_some_and(|p| p.next_explicit)
            || rows.iter().find(|(e, _)| e == n).is_none_or(|(_, start)| {
                secs_between(state.local_now, *start) < NEXT_REFIT_LEAD_SECS
            })
    });
    let mut drop = HashSet::new();
    // The generated row before, which may change too: a row that does not
    // fit often only shows that the one before left a gap nothing closes.
    let mut before: Option<EntryId> = None;
    for (entry, start) in rows {
        if Some(entry) == keep_next || !f.generated.contains(&entry) {
            before = None;
            continue;
        }
        let gap = secs_between(start, block);
        let fits = || {
            state
                .track_for_entry(entry)
                .is_none_or(|t| crate::selection::fits(state, t.id, &fit_for(state, gap)))
        };
        // The first row that does not fit leaves (with the one before),
        // and every generated row after it.
        if !drop.is_empty() || (gap > 0.0 && !fits()) {
            drop.extend(before.take());
            drop.insert(entry);
        }
        before = Some(entry);
    }
    if let Some(filler) = state.filler.as_mut() {
        filler.fitted_for = current;
    }
    take_back(state, &drop, out);
}

/// AU25: before automation starts the stopped filler for a coming block,
/// the rows it generated while nothing was coming (no fit) are chosen
/// again to fit the time left. The operator's rows and a next they set
/// stay.
pub(crate) fn requeue(state: &mut AppState, out: &mut Vec<EngineAction>) {
    let Some(f) = state.filler.clone() else {
        return;
    };
    let Some(p) = state.players.iter().find(|p| p.id == f.player) else {
        return;
    };
    if p.transport != crate::player::Transport::Stopped || block_at(state).is_none() {
        return;
    }
    let keep = p.next.filter(|_| p.next_explicit);
    let from = anchor(state, &f);
    let drop: HashSet<EntryId> = state
        .playlists
        .get(f.playlist)
        .map(|l| {
            l.entries
                .iter()
                .skip(from)
                .map(|e| e.id)
                .filter(|e| f.generated.contains(e) && Some(*e) != keep)
                .collect()
        })
        .unwrap_or_default();
    if drop.is_empty() {
        return;
    }
    take_back(state, &drop, out);
    top_up(state);
}

/// How far ahead the filler queues: `filler_lookahead_mins`, or up to the
/// coming block while automation runs (AU27), whichever comes first.
fn look_ahead_secs(state: &AppState) -> f64 {
    let own = f64::from(state.config.automation.filler_lookahead_mins) * 60.0;
    match crate::automation::coming_start(state) {
        Some(start) => {
            let secs = (start - state.local_now).num_milliseconds() as f64 / 1000.0;
            own.min(secs.max(0.0))
        }
        None => own,
    }
}

/// AU27, AU28: the generated rows that would start at or after the coming
/// block leave the list (the operator's stay; the next of a playing filler
/// is already loaded and stays).
fn drop_beyond(state: &mut AppState, f: &FillerState, out: &mut Vec<EngineAction>) {
    let Some(block) = block_at(state) else {
        return;
    };
    let player = state.players.iter().find(|p| p.id == f.player);
    // A row on air still audible at the block's start is the last: even
    // the loaded next would start just before the block (AU25).
    let current_covers = f
        .current_since
        .is_some_and(|(e, since)| covers(state, e, since, block));
    let keep_next = player
        .filter(|p| p.transport != crate::player::Transport::Stopped)
        .and_then(|p| p.next)
        .filter(|_| !current_covers);
    let mut covered = current_covers;
    let mut drop = HashSet::new();
    for (e, start) in timeline(state, f).0 {
        if (covered || start >= fade_from(block, state))
            && f.generated.contains(&e)
            && Some(e) != keep_next
        {
            drop.insert(e);
        }
        covered |= covers(state, e, start, block);
    }
    take_back(state, &drop, out);
}

/// Takes generated rows that will not play out of the list, and moves the
/// cursor back to where it stood before the first of them (in list order)
/// was chosen: their rotation turns are chosen again.
fn take_back(state: &mut AppState, drop: &HashSet<EntryId>, out: &mut Vec<EngineAction>) {
    if drop.is_empty() {
        return;
    }
    let first = state.filler.as_ref().and_then(|f| {
        let list = state.playlists.get(f.playlist)?;
        list.entries
            .iter()
            .filter(|e| drop.contains(&e.id))
            .find_map(|e| f.rewind.get(&e.id).cloned())
    });
    crate::reducer::take_out_entries(state, drop, out);
    if let Some(filler) = state.filler.as_mut() {
        filler.generated.retain(|e| !drop.contains(e));
        filler.rewind.retain(|e, _| !drop.contains(e));
        if let Some(cursor) = first {
            filler.cursor = cursor;
        }
    }
}

fn trim(state: &mut AppState, f: &FillerState, out: &mut Vec<EngineAction>) {
    let Some(list) = state.playlists.get(f.playlist) else {
        return;
    };
    let current = state
        .players
        .iter()
        .find(|p| p.id == f.player)
        .and_then(|p| p.current);
    let history = played_end(state, f);
    let kept = state.config.automation.filler_played_kept as usize;
    let drop: HashSet<EntryId> = list
        .entries
        .iter()
        .take(history.saturating_sub(kept))
        .map(|e| e.id)
        .filter(|e| Some(*e) != current)
        .collect();
    if drop.is_empty() {
        return;
    }
    crate::reducer::take_out_entries(state, &drop, out);
    if let Some(filler) = state.filler.as_mut() {
        filler.generated.retain(|e| !drop.contains(e));
        filler.rewind.retain(|e, _| !drop.contains(e));
    }
}

fn top_up(state: &mut AppState) {
    let Some(f) = state.filler.clone() else {
        return;
    };
    let Some(list) = state.playlists.get(f.playlist) else {
        return;
    };
    let ahead: Vec<EntryId> = list
        .entries
        .iter()
        .skip(anchor(state, &f))
        .map(|e| e.id)
        .collect();
    let now = state.wall_now;
    let mut remaining: f64 = ahead.iter().map(|e| row_secs(state, *e)).sum();
    // AU25: with a block coming, the rows are timed on the timeline and
    // each is chosen to fit the time left before the block.
    let block = block_at(state);
    let (rows, mut end) = timeline(state, &f);
    // AU31, AU32: each row counts as aired when the timeline starts it
    // (segues and the song on air included), so the separation is measured
    // between the times the songs really start.
    let wall_at = |local: NaiveDateTime| {
        crate::WallTime(
            now.0
                .saturating_add((local - state.local_now).num_milliseconds()),
        )
    };
    let mut planned: Vec<(crate::TrackId, crate::WallTime)> = rows
        .iter()
        .filter_map(|(e, start)| state.track_for_entry(*e).map(|t| (t.id, wall_at(*start))))
        .collect();
    let target = look_ahead_secs(state);
    // A row still audible at the block's start is the last before it.
    let mut covered = block.is_some_and(|b| {
        f.current_since
            .is_some_and(|(e, since)| covers(state, e, since, b))
            || rows.iter().any(|(e, start)| covers(state, *e, *start, b))
    });
    let horizon = block.map(|b| {
        let own = i64::from(state.config.automation.filler_lookahead_mins) * 60_000;
        fade_from(b, state).min(state.local_now + chrono::TimeDelta::milliseconds(own))
    });
    // AU31, AU32: the songs the blocks play soon count as aired at their
    // block's start; each rule holds a track back within its own
    // separation. Listed once, when a row is to be added.
    let cfg = &state.config.automation;
    let separation = i64::from(cfg.track_separation_mins.max(cfg.artist_separation_mins));
    let reach = chrono::TimeDelta::minutes(i64::from(cfg.filler_lookahead_mins) + separation);
    let mut scheduled: Option<Vec<(crate::TrackId, crate::WallTime)>> = None;
    let mut cursor = f.cursor.clone();
    let mut rng = state.rng.clone();
    let mut added = Vec::new();
    let mut starved = false;
    let mut unfitted = 0;
    let mut unfitted_rows = Vec::new();
    while added.len() < MAX_ADDED_PER_SETTLE
        && match horizon {
            Some(h) => end < h && !covered,
            None => remaining < target,
        }
    {
        let at = wall_at(end);
        let fit = block.map(|b| fit_for(state, secs_between(end, b)));
        let ahead = scheduled.get_or_insert_with(|| {
            if separation > 0 {
                crate::automation::scheduled_until(state, state.local_now + reach)
            } else {
                Vec::new()
            }
        });
        let mut seen = planned.clone();
        seen.extend(ahead.iter().copied());
        let before = cursor.clone();
        let found = crate::rotation_cursor::next_track_fitted(
            state,
            &mut cursor,
            at,
            &seen,
            &mut rng,
            fit.as_ref(),
        );
        let Some(picked) = found.picked else {
            starved = true;
            break;
        };
        unfitted += u64::from(picked.unfitted);
        let entry = state.ids.entry();
        if picked.unfitted {
            unfitted_rows.push(entry);
        }
        if let Some(list) = state.playlists.get_mut(f.playlist) {
            list.entries
                .push(crate::playlist::PlaylistEntry::new(entry, picked.track));
        }
        planned.push((picked.track, at));
        remaining += row_secs(state, entry);
        if let Some(b) = block {
            covered = covers(state, entry, end, b);
        }
        end += millis(lead_secs(state, entry));
        added.push((entry, before));
    }
    state.rng = rng;
    // AR13: whether stopped or with its last row on air, a filler with no
    // next takes the first new row.
    let player_next_empty = state
        .players
        .iter()
        .find(|p| p.id == f.player)
        .is_some_and(|p| p.next.is_none());
    if let Some(filler) = state.filler.as_mut() {
        filler.cursor = cursor;
        filler.generated.extend(added.iter().map(|(e, _)| *e));
        filler.rewind.extend(added.iter().cloned());
        filler.starved = starved && ahead.is_empty() && added.is_empty();
        filler.unfitted += unfitted;
        filler.unfitted_rows.extend(unfitted_rows);
    }
    if player_next_empty
        && let Some(first) = added.first().map(|(e, _)| *e)
        && let Some(p) = state.players.iter_mut().find(|p| p.id == f.player)
    {
        p.next = Some(first);
        p.next_explicit = false;
    }
}

/// AU28: plays `rotation` (`None`: the default) from now on: the generated
/// rows not yet played are replaced, the operator's stay.
pub(crate) fn set_rotation(
    state: &mut AppState,
    rotation: Option<RotationId>,
    out: &mut Vec<EngineAction>,
) -> Result<(), crate::error::ModelError> {
    if let Some(id) = rotation
        && state.rotations.get(id).is_none()
    {
        return Err(crate::error::ModelError::UnknownRotation(id));
    }
    let Some(f) = state.filler.clone() else {
        return Ok(());
    };
    let player = state.players.iter().find(|p| p.id == f.player);
    // The next of a playing filler is already loaded for the hand-over.
    let keep_next = player
        .filter(|p| p.transport != crate::player::Transport::Stopped)
        .and_then(|p| p.next);
    let current = player.and_then(|p| p.current);
    let from = anchor(state, &f);
    let drop: HashSet<EntryId> = state
        .playlists
        .get(f.playlist)
        .map(|l| {
            l.entries
                .iter()
                .skip(from)
                .map(|e| e.id)
                .filter(|e| f.generated.contains(e))
                .filter(|e| Some(*e) != keep_next && Some(*e) != current)
                .collect()
        })
        .unwrap_or_default();
    crate::reducer::take_out_entries(state, &drop, out);
    let start = rotation
        .or(state.rotations.default_id())
        .unwrap_or(RotationId(0));
    if let Some(filler) = state.filler.as_mut() {
        filler.rotation = rotation;
        filler.cursor = RotationCursor::new(start);
        filler.generated.retain(|e| !drop.contains(e));
        filler.rewind.clear();
    }
    Ok(())
}

/// AU4, AU28: after a rotation is deleted or another becomes the default,
/// a filler on a deleted rotation falls back to the default, and one on
/// the default follows the new default; its queued rows are replaced as
/// when the operator picks a rotation.
pub(crate) fn retarget(
    state: &mut AppState,
    out: &mut Vec<EngineAction>,
) -> Result<(), crate::error::ModelError> {
    let Some(f) = state.filler.as_ref() else {
        return Ok(());
    };
    let gone = f.rotation.is_some_and(|r| state.rotations.get(r).is_none());
    let stale = f.rotation.is_none() && Some(f.cursor.rotation) != state.rotations.default_id();
    if gone || stale {
        set_rotation(state, None, out)
    } else {
        Ok(())
    }
}

/// AU28: a row the operator moved becomes theirs.
pub(crate) fn claim(state: &mut AppState, entry: EntryId) {
    if let Some(f) = state.filler.as_mut() {
        f.generated.remove(&entry);
    }
}

/// What is saved of the filler (`kv` value `filler`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FillerSession {
    pub player: crate::session::PlayerSession,
    pub playlist: PlaylistId,
    #[serde(default)]
    pub rotation: Option<RotationId>,
    pub cursor: RotationCursor,
    #[serde(default)]
    pub generated: Vec<EntryId>,
}

impl AppState {
    /// The filler as saved; `position_of` gives its playback position.
    pub fn filler_session(&self, position_of: impl Fn(PlayerId) -> f64) -> Option<FillerSession> {
        let f = self.filler.as_ref()?;
        let player = self.players.iter().find(|p| p.id == f.player)?;
        let mut generated: Vec<EntryId> = f.generated.iter().copied().collect();
        generated.sort();
        Some(FillerSession {
            player: crate::session::session_of(player, &position_of),
            playlist: f.playlist,
            rotation: f.rotation,
            cursor: f.cursor.clone(),
            generated,
        })
    }
}
