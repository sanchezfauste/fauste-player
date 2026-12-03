//! What changed between two snapshots, as resource events (remote control
//! spec §5.1). Each event carries the whole resource, not a patch. Pure: the
//! publisher in `server` runs it.

use std::collections::HashSet;

use fp_model::{AppState, EntryId, PlayerId, PlaylistId, TrackId, Transport};
use serde::Serialize;

use crate::automation::{self, AsRunDto, AutomationDto, LogRowDto};
use crate::control::Playback;
use crate::dto::{self, CartwallDto, PlayerDto, PlayingCartDto, PlaylistDto, StateDto, TrackDto};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlayerTimesDto {
    pub id: PlayerId,
    pub elapsed_secs: Option<f64>,
    pub remaining_secs: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PositionDto {
    pub players: Vec<PlayerTimesDto>,
    pub carts: Vec<PlayingCartDto>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RemovedDto {
    pub id: PlaylistId,
}

/// The `log` event: the Log's rows changed; the client reads
/// `/automation/log` again (automation remote spec RA11).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LogHintDto {
    pub revision: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    State(Box<StateDto>),
    Player(Box<PlayerDto>),
    Playlist(Box<PlaylistDto>),
    PlaylistRemoved(RemovedDto),
    Cartwall(Box<CartwallDto>),
    Track(Box<TrackDto>),
    Position(PositionDto),
    Automation(Box<AutomationDto>),
    Log(LogHintDto),
    AsRun(Box<AsRunDto>),
}

/// An event with the revision it belongs to, as the publisher sends it.
/// The JSON is made once here, not once per client.
#[derive(Debug, Clone, PartialEq)]
pub struct Envelope {
    pub revision: u64,
    pub event: Event,
    pub json: String,
}

impl Envelope {
    pub fn new(revision: u64, event: Event) -> Self {
        let json = event.json();
        Self {
            revision,
            event,
            json,
        }
    }
}

impl Event {
    pub fn name(&self) -> &'static str {
        match self {
            Self::State(_) => "state",
            Self::Player(_) => "player",
            Self::Playlist(_) => "playlist",
            Self::PlaylistRemoved(_) => "playlist-removed",
            Self::Cartwall(_) => "cartwall",
            Self::Track(_) => "track",
            Self::Position(_) => "position",
            Self::Automation(_) => "automation",
            Self::Log(_) => "log",
            Self::AsRun(_) => "as_run",
        }
    }

    pub fn json(&self) -> String {
        let value = match self {
            Self::State(d) => serde_json::to_string(d),
            Self::Player(d) => serde_json::to_string(d),
            Self::Playlist(d) => serde_json::to_string(d),
            Self::PlaylistRemoved(d) => serde_json::to_string(d),
            Self::Cartwall(d) => serde_json::to_string(d),
            Self::Track(d) => serde_json::to_string(d),
            Self::Position(d) => serde_json::to_string(d),
            Self::Automation(d) => serde_json::to_string(d),
            Self::Log(d) => serde_json::to_string(d),
            Self::AsRun(d) => serde_json::to_string(d),
        };
        value.unwrap_or_default()
    }
}

/// The events that take a client from `old` to `new`. Positions are left
/// out (they move all the time; `position` reports them). Only what changed
/// in the model is turned into DTOs, so the cost follows the change, not the
/// size of the playlists.
pub fn diff(old: &AppState, new: &AppState, playback: &Playback) -> Vec<Event> {
    let still = Playback::default();
    let ids = |s: &AppState| s.players.iter().map(|p| p.id).collect::<Vec<_>>();
    if ids(old) != ids(new) {
        return vec![Event::State(Box::new(dto::state(new, playback)))];
    }
    let mut out = Vec::new();
    // Entries whose on-air, next or cue marks may have moved.
    let mut marked: HashSet<EntryId> = HashSet::new();
    for (before, after) in old.players.iter().zip(&new.players) {
        let marks = |p: &fp_model::PlayerState| (p.current, p.next, p.cue, p.transport);
        if marks(before) != marks(after) {
            for p in [before, after] {
                marked.extend(
                    p.current
                        .into_iter()
                        .chain(p.next)
                        .chain(p.cue.map(|c| c.entry)),
                );
            }
        }
        if dto::player(old, &still, after.id) != dto::player(new, &still, after.id)
            && let Some(d) = dto::player(new, playback, after.id)
        {
            out.push(Event::Player(Box::new(d)));
        }
    }
    // Only the tracks that differ: nothing is walked while the snapshots
    // share their library.
    let changed_tracks: HashSet<TrackId> = new
        .library
        .changes_since(&old.library)
        .upserted
        .into_iter()
        .map(|t| t.id)
        .collect();
    for list in new.playlists.iter() {
        let touched = old.playlists.get(list.id) != Some(list)
            || list
                .entries
                .iter()
                .any(|e| marked.contains(&e.id) || changed_tracks.contains(&e.track));
        if touched && let Some(d) = dto::playlist(new, list.id) {
            out.push(Event::Playlist(Box::new(d)));
        }
    }
    for list in old.playlists.iter() {
        if new.playlists.get(list.id).is_none() {
            out.push(Event::PlaylistRemoved(RemovedDto { id: list.id }));
        }
    }
    if dto::cartwall(old, &still) != dto::cartwall(new, &still) {
        out.push(Event::Cartwall(Box::new(dto::cartwall(new, playback))));
    }
    if !changed_tracks.is_empty() {
        let used: HashSet<TrackId> = new
            .playlists
            .iter()
            .flat_map(|l| l.entries.iter().map(|e| e.track))
            .chain(
                new.cartwall
                    .pages
                    .iter()
                    .flat_map(|p| p.carts.iter().filter_map(|c| c.track)),
            )
            .collect();
        for id in changed_tracks.intersection(&used) {
            if let Some(d) = dto::track(new, *id) {
                out.push(Event::Track(Box::new(d)));
            }
        }
    }
    out
}

/// Elapsed and remaining times of every playing player and cart; `None`
/// when nothing plays.
pub fn position(model: &AppState, playback: &Playback) -> Option<PositionDto> {
    let players: Vec<PlayerTimesDto> = model
        .players
        .iter()
        // The Log plays while the music fill plays for it, its own
        // transport stopped (automation remote spec RA3, RA11).
        .filter(|p| {
            p.transport == Transport::Playing
                || (model.is_schedule(p.id)
                    && fp_model::automation::log_fill_player(model).is_some())
        })
        .filter_map(|p| dto::player(model, playback, p.id))
        .filter(|d| d.transport == "playing")
        .map(|d| PlayerTimesDto {
            id: d.id,
            elapsed_secs: d.elapsed_secs,
            remaining_secs: d.remaining_secs,
        })
        .collect();
    let carts = dto::cartwall(model, playback).playing;
    (!players.is_empty() || !carts.is_empty()).then_some(PositionDto { players, carts })
}

/// What the publisher last told about automation (RA11, RA12). Unlike the
/// other resources it is looked at on every cycle, not only when the model
/// changed: the clock alone moves a row's status, a `late` flag, the window
/// at midnight. The first look is a baseline and tells nothing.
#[derive(Debug, Default)]
pub struct AutomationWatch {
    seen: bool,
    automation: Option<AutomationDto>,
    rows: Vec<LogRowDto>,
    /// The next as-run sequence number not told yet.
    as_run_next: u64,
}

impl AutomationWatch {
    /// The events that take a client from the last look to `model`.
    pub fn changes(&mut self, model: &AppState, revision: u64) -> Vec<Event> {
        // Compared without the revision, which moves with every change.
        let now = automation::automation(model, 0);
        let rows = automation::log(model, 0)
            .map(|l| l.rows)
            .unwrap_or_default();
        let as_run_next = model.as_run.entries().last().map_or(0, |e| e.seq + 1);
        let mut out = Vec::new();
        if self.seen {
            if now != self.automation
                && let Some(mut dto) = now.clone()
            {
                dto.revision = revision;
                out.push(Event::Automation(Box::new(dto)));
            }
            if rows != self.rows {
                out.push(Event::Log(LogHintDto { revision }));
            }
            out.extend(
                model
                    .as_run
                    .since(self.as_run_next)
                    .map(|e| Event::AsRun(Box::new(automation::as_run_entry(e)))),
            );
        }
        self.seen = true;
        self.automation = now;
        self.rows = rows;
        self.as_run_next = self.as_run_next.max(as_run_next);
        out
    }
}
