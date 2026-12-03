//! Requests that act (remote control spec §3.3), turned into the model's
//! commands. They are checked as the console checks its buttons
//! (availability, R28), then applied to a copy of the snapshot, so a refusal
//! is answered at once instead of being queued. The player rules stay in
//! `fp-model`.

use fp_model::volume::gain_from_fader;
use fp_model::{
    AppState, CartColor, CartEdit, CartFileChange, CartId, CartPageId, Command, EntryId,
    MarkerKind, ModelError, PlayMode, PlayerId, PlaylistId, TrackId, Transport, command_available,
};

/// One action of a remote client.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Operation {
    Play(PlayerId),
    Pause(PlayerId),
    Stop(PlayerId),
    FadeStop(PlayerId),
    Restart(PlayerId),
    Previous(PlayerId),
    /// Pre-listen the next entry, or stop. `force` starts it even on a
    /// sounding on-air output (on-air pre-listen spec CA4).
    SetCue {
        player: PlayerId,
        on: bool,
        force: bool,
    },
    SetNext(PlayerId, EntryId),
    /// Pre-listen an entry; `force` as for `SetCue`.
    CueEntry {
        player: PlayerId,
        entry: EntryId,
        force: bool,
    },
    Seek(PlayerId, f64),
    /// Fader travel 0–1.
    SetFader(PlayerId, f32),
    SetMode(PlayerId, PlayMode),
    SetStopAfterCurrent(PlayerId, bool),
    ShowPlaylist(PlayerId, PlaylistId),
    SetEntryRepeat(EntryId, bool),
    SetEntryStopAfter(EntryId, bool),
    FireCart(CartId),
    StopCart(CartId),
    /// Pre-listen a cart, or stop; `force` as for `SetCue`.
    SetCartCue {
        cart: CartId,
        on: bool,
        force: bool,
    },
    StopAllCarts,
    ShowCartPage(CartPageId),
    /// Automation remote spec RA7: the Log's next item, by hand.
    SetAutomationNext(fp_model::automation::ItemRef),
    /// RA7: the Log's next follows the clock again.
    ClearAutomationNext,
    /// RA9: the rotation the Music fill plays (`None`: the default).
    SetFillRotation(Option<fp_model::RotationId>),
}

/// Why a request was refused (remote control spec §3.5).
#[derive(Debug, Clone, PartialEq)]
pub enum ApiError {
    BadRequest(String),
    Unauthorized,
    ForbiddenOrigin,
    NotFound,
    NotAnalyzed,
    Unavailable(String),
    /// A pre-listen that would be heard on air while something plays there
    /// (on-air pre-listen spec CA6).
    CueOnAir,
    PayloadTooLarge,
    UnsupportedMediaType,
    MethodNotAllowed,
    Busy,
    /// A refusal with its own code (automation remote spec §8): 409.
    Conflict {
        code: &'static str,
        message: String,
    },
}

impl ApiError {
    /// `Conflict` with `code` and `message`.
    pub fn conflict(code: &'static str, message: &str) -> Self {
        Self::Conflict {
            code,
            message: message.to_owned(),
        }
    }

    pub fn status(&self) -> u16 {
        match self {
            Self::BadRequest(_) => 400,
            Self::Unauthorized => 401,
            Self::ForbiddenOrigin => 403,
            Self::NotFound | Self::NotAnalyzed => 404,
            Self::MethodNotAllowed => 405,
            Self::Unavailable(_) | Self::CueOnAir | Self::Conflict { .. } => 409,
            Self::PayloadTooLarge => 413,
            Self::UnsupportedMediaType => 415,
            Self::Busy => 503,
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::BadRequest(_) => "bad_request",
            Self::Unauthorized => "unauthorized",
            Self::ForbiddenOrigin => "forbidden_origin",
            Self::NotFound => "not_found",
            Self::NotAnalyzed => "not_analyzed",
            Self::Unavailable(_) => "unavailable",
            Self::CueOnAir => "cue_on_air",
            Self::PayloadTooLarge => "payload_too_large",
            Self::UnsupportedMediaType => "unsupported_media_type",
            Self::MethodNotAllowed => "method_not_allowed",
            Self::Busy => "busy",
            Self::Conflict { code, .. } => code,
        }
    }

    pub fn message(&self) -> String {
        match self {
            Self::BadRequest(m) | Self::Unavailable(m) | Self::Conflict { message: m, .. } => {
                m.clone()
            }
            Self::CueOnAir => "the pre-listen would be heard on air, where something plays now; send \"force\": true to pre-listen anyway".to_owned(),
            Self::Unauthorized => "a valid token is required".to_owned(),
            Self::ForbiddenOrigin => "this origin or host is not allowed".to_owned(),
            Self::NotFound => "no such resource".to_owned(),
            Self::NotAnalyzed => "the track has not been analysed yet".to_owned(),
            Self::PayloadTooLarge => "the request body is too large".to_owned(),
            Self::UnsupportedMediaType => "the body must be application/json".to_owned(),
            Self::MethodNotAllowed => "this resource does not take that method".to_owned(),
            Self::Busy => "the player is busy; try again".to_owned(),
        }
    }

    /// An unknown id is `NotFound`; any other refusal is a conflict that
    /// carries the model's reason.
    pub fn from_model(e: ModelError) -> Self {
        match e {
            ModelError::UnknownPlayer(_)
            | ModelError::UnknownPlaylist(_)
            | ModelError::UnknownEntry(_)
            | ModelError::UnknownTrack(_)
            | ModelError::UnknownCart(_)
            | ModelError::UnknownCartPage(_)
            | ModelError::UnknownCartPosition(_)
            | ModelError::UnknownBlock(_)
            | ModelError::UnknownItem
            | ModelError::UnknownRotation(_) => Self::NotFound,
            e @ ModelError::FillerPlaylist(_) => Self::Conflict {
                code: "filler_playlist",
                message: e.to_string(),
            },
            e @ ModelError::LogRowLocked => Self::Conflict {
                code: "row_locked",
                message: e.to_string(),
            },
            e @ ModelError::PastDate => Self::Conflict {
                code: "past_date",
                message: e.to_string(),
            },
            other => Self::Unavailable(other.to_string()),
        }
    }
}

/// The commands for `op` in `state`, already known to be accepted by it.
pub fn plan(state: &AppState, op: Operation) -> Result<Vec<Command>, ApiError> {
    let commands = commands_for(state, op)?;
    dry_run(state, &commands)?;
    Ok(commands)
}

/// The Log's own list: never served (automation remote spec RA5).
fn is_log_list(state: &AppState, id: PlaylistId) -> bool {
    state.automation.as_ref().is_some_and(|a| a.playlist == id)
}

/// A playlist the API shows: any but the Log's own list (RA5).
fn visible_list(state: &AppState, id: PlaylistId) -> Result<&fp_model::Playlist, ApiError> {
    if is_log_list(state, id) {
        return Err(ApiError::NotFound);
    }
    state.playlists.get(id).ok_or(ApiError::NotFound)
}

/// An entry the API shows: not a row of the Log's own list.
fn visible_entry(state: &AppState, id: EntryId) -> Result<&fp_model::PlaylistEntry, ApiError> {
    match state.playlists.find(id) {
        Some((list, _)) if !is_log_list(state, list) => {
            state.playlists.entry(id).ok_or(ApiError::NotFound)
        }
        _ => Err(ApiError::NotFound),
    }
}

/// RA5: the Music fill's list keeps its name and is never deleted.
fn not_the_fill_list(state: &AppState, id: PlaylistId) -> Result<(), ApiError> {
    if state.is_filler_playlist(id) {
        Err(ApiError::conflict(
            "filler_playlist",
            "the Music fill's list cannot be renamed or deleted",
        ))
    } else {
        Ok(())
    }
}

fn commands_for(state: &AppState, op: Operation) -> Result<Vec<Command>, ApiError> {
    use Operation as O;
    // The Log and the Music fill are players too (automation remote spec
    // RA2); the model gives their commands their automation meaning.
    let player = |id: PlayerId| state.player(id).map_err(|_| ApiError::NotFound);
    let entry = |id: EntryId| visible_entry(state, id);
    let cart = |id: CartId| state.cartwall.cart(id).ok_or(ApiError::NotFound);
    // A value already in place sends nothing. Otherwise the toggle's
    // availability decides, and the idempotent `Set…` command is sent, so
    // two requests planned from one snapshot cannot cancel each other.
    let toggle = |current: bool, wanted: bool, toggle: Command, set: Command| {
        if current == wanted {
            Ok(Vec::new())
        } else {
            available(state, toggle).map(|_| vec![set])
        }
    };
    match op {
        O::Play(p) => player(p).and_then(|_| available(state, Command::Play(p))),
        O::Pause(p) => player(p).and_then(|_| available(state, Command::Pause(p))),
        O::Stop(p) => player(p).and_then(|_| available(state, Command::Stop(p))),
        O::FadeStop(p) => player(p).and_then(|_| available(state, Command::FadeStop(p))),
        O::Restart(p) => player(p).and_then(|_| available(state, Command::Restart(p))),
        O::Previous(p) => player(p).and_then(|_| available(state, Command::Previous(p))),
        O::SetCue {
            player: p,
            on,
            force,
        } => {
            if player(p)?.cue.is_some() == on {
                return Ok(Vec::new());
            }
            available(state, Command::ToggleCue(p))?;
            cue_on(state, Command::SetCue(p, on), force)
        }
        O::SetStopAfterCurrent(p, on) => toggle(
            // The Log's Stop at end is automation's (rework AR6): the Log
            // player's own flag follows it only while a block is on air.
            match state.automation.as_ref().filter(|a| a.player == p) {
                Some(a) => a.stop_at_end,
                None => player(p)?.stop_after_current,
            },
            on,
            Command::ToggleStopAfterCurrent(p),
            Command::SetStopAfterCurrent(p, on),
        ),
        O::SetNext(p, e) => {
            player(p)?;
            if state.is_schedule(p) {
                return Err(ApiError::conflict(
                    "use_automation_next",
                    "the Log's next is an item: PUT /automation/next",
                ));
            }
            entry(e)?;
            Ok(vec![Command::SetNext(p, e)])
        }
        O::CueEntry {
            player: p,
            entry: e,
            force,
        } => {
            player(p)?;
            entry(e)?;
            available(state, Command::CueEntry(p, e))?;
            cue_on(state, Command::CueEntry(p, e), force)
        }
        O::Seek(p, secs) => {
            let pl = player(p)?;
            // Operator feedback 4, Q8 (rule 3a): a stopped player's seek
            // sets where Play starts its next.
            let stopped = pl.transport == Transport::Stopped;
            let entry = if stopped { pl.next } else { pl.current };
            let track = entry
                .and_then(|e| state.track_for_entry(e))
                .ok_or_else(|| ApiError::Unavailable("nothing to seek".to_owned()))?;
            // Rule 3a stores no start for a next that cannot be played...
            if stopped && !track.file_state.is_playable() {
                return Err(ApiError::Unavailable(
                    "the next track cannot be played".to_owned(),
                ));
            }
            let range = track.play_range(state.config.players.use_cue_markers);
            let (from, to) = (range.cue_in, range.cue_out);
            // ...nor one at its end, where Play would end it at once. A
            // start before the cue-in is raised to it by the reducer, as
            // for a click on the local wave, so it is accepted.
            if stopped {
                // The reducer's rule (pending_start_at): finite, and before the
                // end when the end is known.
                let end = range.known_end();
                if !(secs.is_finite() && end.is_none_or(|end| secs.max(from) < end)) {
                    return Err(ApiError::BadRequest(match end {
                        Some(end) => format!("secs must be before {end}"),
                        None => "secs must be a finite number".to_owned(),
                    }));
                }
            } else if !(secs >= from && secs <= to) {
                return Err(ApiError::BadRequest(format!(
                    "secs must be within {from}..={to}"
                )));
            }
            Ok(vec![Command::Seek(p, secs)])
        }
        O::SetFader(p, fader) => {
            player(p)?;
            if !(0.0..=1.0).contains(&fader) {
                return Err(ApiError::BadRequest(
                    "fader must be within 0..=1".to_owned(),
                ));
            }
            Ok(vec![Command::SetVolume(p, gain_from_fader(fader))])
        }
        O::SetMode(p, mode) => {
            player(p)?;
            Ok(vec![Command::SetMode(p, mode)])
        }
        O::ShowPlaylist(p, list) => {
            player(p)?;
            if state.is_automation(p) {
                return Err(ApiError::Unavailable(
                    "an automation player shows only its own list".to_owned(),
                ));
            }
            visible_list(state, list)?;
            Ok(vec![Command::ShowPlaylist(p, list)])
        }
        O::SetEntryRepeat(e, on) => toggle(
            entry(e)?.repeat,
            on,
            Command::ToggleEntryRepeat(e),
            Command::SetEntryRepeat(e, on),
        ),
        O::SetEntryStopAfter(e, on) => toggle(
            entry(e)?.stop_after,
            on,
            Command::ToggleEntryStopAfter(e),
            Command::SetEntryStopAfter(e, on),
        ),
        O::FireCart(c) => cart(c).map(|_| vec![Command::FireCart(c)]),
        O::StopCart(c) => cart(c).map(|_| vec![Command::StopCart(c)]),
        O::SetCartCue { cart: c, on, force } => {
            cart(c)?;
            if (state.cartwall.cue == Some(c)) == on {
                return Ok(Vec::new());
            }
            available(state, Command::CueCart(c))?;
            cue_on(state, Command::SetCartCue(c, on), force)
        }
        O::StopAllCarts => Ok(vec![Command::StopAllCarts]),
        O::ShowCartPage(page) => {
            state.cartwall.page(page).ok_or(ApiError::NotFound)?;
            Ok(vec![Command::ShowCartPage(page)])
        }
        O::SetAutomationNext(item) => {
            state.automation.as_ref().ok_or(ApiError::NotFound)?;
            crate::automation::item_row(state, item).ok_or(ApiError::NotFound)?;
            Ok(vec![Command::SetScheduleNext(item)])
        }
        O::ClearAutomationNext => {
            state.automation.as_ref().ok_or(ApiError::NotFound)?;
            Ok(vec![Command::ClearScheduleNext])
        }
        O::SetFillRotation(rotation) => {
            state.filler.as_ref().ok_or(ApiError::NotFound)?;
            if let Some(r) = rotation {
                state.rotations.get(r).ok_or(ApiError::NotFound)?;
            }
            Ok(vec![Command::SetFillerRotation(rotation)])
        }
    }
}

/// `command` alone, unless the console would grey its button out (R28).
fn available(state: &AppState, command: Command) -> Result<Vec<Command>, ApiError> {
    if command_available(state, &command) {
        Ok(vec![command])
    } else {
        Err(ApiError::Unavailable("not available now".to_owned()))
    }
}

/// On-air pre-listen spec CA4, CA6: `command` as is, unless it starts a
/// pre-listen. With `force` it becomes `ForceCue` (confirmed); without, a
/// start the console would ask about (its on-air output sounds) is
/// refused, since a remote client cannot answer the question.
fn cue_on(state: &AppState, command: Command, force: bool) -> Result<Vec<Command>, ApiError> {
    match fp_model::cue_on_air::cue_start(state, &command) {
        Some(start) if force => Ok(vec![Command::ForceCue(start)]),
        _ if fp_model::cue_on_air::needs_confirmation(state, &command) => Err(ApiError::CueOnAir),
        _ => Ok(vec![command]),
    }
}

/// Applies `commands` to a copy of `state`; the first refusal is the answer.
fn dry_run(state: &AppState, commands: &[Command]) -> Result<(), ApiError> {
    if commands.is_empty() {
        return Ok(());
    }
    let mut copy = state.clone();
    for command in commands {
        fp_model::apply(&mut copy, command.clone()).map_err(ApiError::from_model)?;
    }
    Ok(())
}

/// One editing action of a remote client (remote control spec §3.4).
#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    /// Automation remote spec RA15: one edit of a date's Log.
    LogEdit {
        date: chrono::NaiveDate,
        edit: fp_model::log_edit::LogEdit,
    },
    CreatePlaylist(String),
    RenamePlaylist(PlaylistId, String),
    DeletePlaylist(PlaylistId),
    InsertTrack {
        playlist: PlaylistId,
        index: usize,
        track: TrackId,
    },
    RemoveEntry(EntryId),
    MoveEntry {
        entry: EntryId,
        playlist: PlaylistId,
        index: usize,
    },
    DuplicateEntry(EntryId),
    CreateCartPage(String),
    EditCartPage {
        page: CartPageId,
        name: Option<String>,
        rows: Option<u16>,
        cols: Option<u16>,
    },
    DeleteCartPage(CartPageId),
    SetCart {
        page: CartPageId,
        index: usize,
        edit: CartEdit,
        track: Option<TrackId>,
        /// CC9: `None` keeps the cart's colour; `Some` sets it (`Some(None)`
        /// clears it). It replaces `edit.color`.
        color: Option<Option<CartColor>>,
    },
    SetMarker {
        track: TrackId,
        kind: MarkerKind,
        secs: Option<f64>,
    },
    ResetMarkers(TrackId),
    /// Loudness normalization spec N24: exclude the track or trim it.
    SetTrackLoudness {
        track: TrackId,
        excluded: bool,
        trim_db: f32,
    },
}

/// The commands for `edit` in `state`, already known to be accepted by it.
pub fn plan_edit(state: &AppState, edit: Edit) -> Result<Vec<Command>, ApiError> {
    let commands = edit_commands(state, edit)?;
    dry_run(state, &commands)?;
    Ok(commands)
}

fn name(raw: &str) -> Result<String, ApiError> {
    let name = raw.trim();
    if name.is_empty() {
        Err(ApiError::BadRequest(
            "the name must not be empty".to_owned(),
        ))
    } else {
        Ok(name.to_owned())
    }
}

fn edit_commands(state: &AppState, edit: Edit) -> Result<Vec<Command>, ApiError> {
    let list_len = |id: PlaylistId| visible_list(state, id).map(|l| l.entries.len());
    let track = |id: TrackId| state.library.get(id).ok_or(ApiError::NotFound);
    let page = |id: CartPageId| state.cartwall.page(id).ok_or(ApiError::NotFound);
    Ok(match edit {
        Edit::LogEdit { date, edit } => {
            state.automation.as_ref().ok_or(ApiError::NotFound)?;
            if let fp_model::log_edit::LogEdit::Insert { items, .. } = &edit {
                if items.is_empty() {
                    return Err(ApiError::BadRequest("items must not be empty".to_owned()));
                }
                for item in items {
                    let known = match item {
                        fp_model::schedule::Item::Track { track: t, .. } => {
                            state.library.get(*t).is_some()
                        }
                        fp_model::schedule::Item::Category { category, .. } => {
                            state.categories.get(*category).is_some()
                        }
                        fp_model::schedule::Item::Rotation { rotation } => {
                            state.rotations.get(*rotation).is_some()
                        }
                    };
                    if !known {
                        return Err(ApiError::NotFound);
                    }
                }
            }
            vec![Command::EditPlan {
                target: fp_model::log_edit::EditTarget::Date(date),
                edit,
            }]
        }
        Edit::CreatePlaylist(n) => vec![Command::CreatePlaylist { name: name(&n)? }],
        Edit::RenamePlaylist(playlist, n) => {
            list_len(playlist)?;
            not_the_fill_list(state, playlist)?;
            vec![Command::RenamePlaylist {
                playlist,
                name: name(&n)?,
            }]
        }
        Edit::DeletePlaylist(playlist) => {
            list_len(playlist)?;
            not_the_fill_list(state, playlist)?;
            vec![Command::DeletePlaylist(playlist)]
        }
        Edit::InsertTrack {
            playlist,
            index,
            track: t,
        } => {
            let len = list_len(playlist)?;
            track(t)?;
            vec![Command::InsertTracks {
                playlist,
                index: index.min(len),
                tracks: vec![t],
            }]
        }
        Edit::RemoveEntry(entry) => {
            visible_entry(state, entry)?;
            vec![Command::RemoveEntry(entry)]
        }
        Edit::MoveEntry {
            entry,
            playlist,
            index,
        } => {
            visible_entry(state, entry)?;
            let len = list_len(playlist)?;
            vec![Command::MoveEntry {
                entry,
                to: playlist,
                index: index.min(len),
            }]
        }
        Edit::DuplicateEntry(entry) => {
            visible_entry(state, entry)?;
            vec![Command::DuplicateEntry(entry)]
        }
        Edit::CreateCartPage(n) => vec![Command::CreateCartPage { name: name(&n)? }],
        Edit::EditCartPage {
            page: id,
            name: new_name,
            rows,
            cols,
        } => {
            let p = page(id)?;
            if new_name.is_none() && rows.is_none() && cols.is_none() {
                return Err(ApiError::BadRequest("nothing to change".to_owned()));
            }
            let new_name = new_name.map(|n| name(&n)).transpose()?;
            let mut grid = None;
            if rows.is_some() || cols.is_some() {
                let limits = &state.config.limits;
                let rows = rows.unwrap_or(p.rows);
                let cols = cols.unwrap_or(p.cols);
                if !(1..=limits.max_cart_rows).contains(&rows)
                    || !(1..=limits.max_cart_cols).contains(&cols)
                {
                    return Err(ApiError::BadRequest(format!(
                        "rows must be within 1..={} and cols within 1..={}",
                        limits.max_cart_rows, limits.max_cart_cols
                    )));
                }
                grid = Some((rows, cols));
            }
            // One command, so a full queue cannot leave the page half edited.
            vec![Command::EditCartPage {
                page: id,
                name: new_name,
                grid,
            }]
        }
        Edit::DeleteCartPage(id) => {
            page(id)?;
            vec![Command::DeleteCartPage(id)]
        }
        Edit::SetCart {
            page: id,
            index,
            edit,
            track: wanted,
            color,
        } => {
            let cart = page(id)?.carts.get(index).ok_or(ApiError::NotFound)?;
            let edit = CartEdit {
                color: color.unwrap_or(cart.color),
                ..edit
            };
            let file = match wanted {
                Some(t) if cart.track != Some(t) => {
                    track(t)?;
                    CartFileChange::Track(t)
                }
                None if cart.track.is_some() => CartFileChange::Clear,
                _ => CartFileChange::Keep,
            };
            // One command: the cart and its file change together (C11).
            vec![Command::EditCart {
                page: id,
                index,
                edit,
                file,
            }]
        }
        Edit::SetMarker {
            track: t,
            kind,
            secs,
        } => {
            track(t)?;
            if let Some(s) = secs
                && !(s.is_finite() && s >= 0.0)
            {
                return Err(ApiError::BadRequest(
                    "secs must be a position in the track".to_owned(),
                ));
            }
            vec![Command::SetMarker {
                track: t,
                kind,
                secs,
            }]
        }
        Edit::ResetMarkers(t) => {
            track(t)?;
            vec![Command::ResetMarkers { track: t }]
        }
        Edit::SetTrackLoudness {
            track: t,
            excluded,
            trim_db,
        } => {
            track(t)?;
            // The model refuses a trim out of range with its reason (N24).
            vec![Command::SetTrackLoudness {
                track: t,
                excluded,
                trim_db,
            }]
        }
    })
}
