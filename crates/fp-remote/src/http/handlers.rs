//! One handler per route of remote control spec §3.2–3.3.

use axum::Json;
use axum::extract::{Path, RawQuery, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use fp_model::{
    CartColor, CartEdit, CartId, CartKind, CartPageId, EntryId, MarkerKind, PlayMode, PlayerId,
    PlaylistId, TrackId,
};
use serde::Deserialize;
use serde_json::json;

use super::Ctx;
use super::json::JsonBody;
use crate::api::{self, ApiError, Edit, Operation};
use crate::dto;

type Reply = Result<Response, ApiError>;

/// A path id; anything that is not a `u64` names nothing.
fn id(raw: &str) -> Result<u64, ApiError> {
    raw.parse().map_err(|_| ApiError::NotFound)
}

fn ok<T: serde::Serialize>(value: T) -> Reply {
    Ok(Json(value).into_response())
}

/// Queues `commands` and answers `202` with the revision.
fn queue(ctx: &Ctx, commands: Vec<fp_model::Command>) -> Reply {
    for command in commands {
        if !ctx.control.send(command) {
            return Err(ApiError::Busy);
        }
    }
    let revision = ctx.control.playback().revision;
    Ok((StatusCode::ACCEPTED, Json(json!({ "revision": revision }))).into_response())
}

fn run(ctx: &Ctx, op: Operation) -> Reply {
    queue(ctx, api::plan(&ctx.control.model(), op)?)
}

fn run_edit(ctx: &Ctx, edit: Edit) -> Reply {
    queue(ctx, api::plan_edit(&ctx.control.model(), edit)?)
}

pub async fn state(State(ctx): State<Ctx>) -> Reply {
    ok(dto::state(&ctx.control.model(), &ctx.control.playback()))
}

pub async fn players(State(ctx): State<Ctx>) -> Reply {
    ok(dto::players(&ctx.control.model(), &ctx.control.playback()))
}

pub async fn player(State(ctx): State<Ctx>, Path(raw): Path<String>) -> Reply {
    let p = dto::player(
        &ctx.control.model(),
        &ctx.control.playback(),
        PlayerId(id(&raw)?),
    );
    ok(p.ok_or(ApiError::NotFound)?)
}

pub async fn playlists(State(ctx): State<Ctx>) -> Reply {
    ok(dto::playlists(&ctx.control.model()))
}

pub async fn playlist(State(ctx): State<Ctx>, Path(raw): Path<String>) -> Reply {
    let list = dto::playlist(&ctx.control.model(), PlaylistId(id(&raw)?));
    ok(list.ok_or(ApiError::NotFound)?)
}

pub async fn track(State(ctx): State<Ctx>, Path(raw): Path<String>) -> Reply {
    let t = dto::track(&ctx.control.model(), TrackId(id(&raw)?));
    ok(t.ok_or(ApiError::NotFound)?)
}

pub async fn cartwall(State(ctx): State<Ctx>) -> Reply {
    ok(dto::cartwall(&ctx.control.model(), &ctx.control.playback()))
}

/// The track, known to be analysed: cover and peaks exist only after that.
fn analysed(ctx: &Ctx, raw: &str) -> Result<TrackId, ApiError> {
    let t = TrackId(id(raw)?);
    let model = ctx.control.model();
    let track = model.library.get(t).ok_or(ApiError::NotFound)?;
    if track.analyzed {
        Ok(t)
    } else {
        Err(ApiError::NotAnalyzed)
    }
}

pub async fn cover(State(ctx): State<Ctx>, Path(raw): Path<String>) -> Reply {
    let t = analysed(&ctx, &raw)?;
    let control = ctx.control.clone();
    let png = tokio::task::spawn_blocking(move || control.cover(t))
        .await
        .ok()
        .flatten()
        .ok_or(ApiError::NotFound)?;
    Ok(([(header::CONTENT_TYPE, "image/png")], png).into_response())
}

/// The waveform as sent: serialised straight from the buckets, never as a
/// `serde_json::Value` tree (a 4 h recording has 1.44 million of them).
#[derive(serde::Serialize)]
struct PeaksDto {
    bucket_secs: f64,
    full_scale: i16,
    peaks: Vec<[i16; 3]>,
}

pub async fn peaks(
    State(ctx): State<Ctx>,
    Path(raw): Path<String>,
    RawQuery(query): RawQuery,
) -> Reply {
    let t = analysed(&ctx, &raw)?;
    let max = match query.as_deref().and_then(|q| super::param(q, "buckets")) {
        Some(n) => n
            .parse::<usize>()
            .map_err(|_| ApiError::BadRequest("buckets must be a whole number".to_owned()))?,
        None => 0,
    };
    let control = ctx.control.clone();
    let w = tokio::task::spawn_blocking(move || control.peaks(t).map(|w| w.reduced(max)))
        .await
        .ok()
        .flatten()
        .ok_or(ApiError::NotFound)?;
    ok(PeaksDto {
        bucket_secs: w.bucket_secs,
        full_scale: i16::MAX,
        peaks: w.peaks,
    })
}

pub async fn player_action(
    State(ctx): State<Ctx>,
    Path((raw, action)): Path<(String, String)>,
) -> Reply {
    let p = PlayerId(id(&raw)?);
    let op = match action.as_str() {
        "play" => Operation::Play(p),
        "pause" => Operation::Pause(p),
        "stop" => Operation::Stop(p),
        "fade-stop" => Operation::FadeStop(p),
        "restart" => Operation::Restart(p),
        "previous" => Operation::Previous(p),
        _ => return Err(ApiError::NotFound),
    };
    run(&ctx, op)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct On {
    on: bool,
}

/// `{"on": bool}` with an optional `"force": bool` (on-air pre-listen spec
/// CA4).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CueOn {
    on: bool,
    #[serde(default)]
    force: bool,
}

/// `{"entry": id}` with an optional `"force": bool`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CueEntryBody {
    entry: u64,
    #[serde(default)]
    force: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    entry: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Seek {
    secs: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fader {
    fader: f32,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModeName {
    Single,
    Continuous,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mode {
    mode: ModeName,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlaylistRef {
    playlist: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PageRef {
    page: u64,
}

pub async fn set_cue(
    State(ctx): State<Ctx>,
    Path(raw): Path<String>,
    JsonBody(b): JsonBody<CueOn>,
) -> Reply {
    run(
        &ctx,
        Operation::SetCue {
            player: PlayerId(id(&raw)?),
            on: b.on,
            force: b.force,
        },
    )
}

pub async fn set_next(
    State(ctx): State<Ctx>,
    Path(raw): Path<String>,
    JsonBody(b): JsonBody<Entry>,
) -> Reply {
    run(
        &ctx,
        Operation::SetNext(PlayerId(id(&raw)?), EntryId(b.entry)),
    )
}

pub async fn cue_entry(
    State(ctx): State<Ctx>,
    Path(raw): Path<String>,
    JsonBody(b): JsonBody<CueEntryBody>,
) -> Reply {
    run(
        &ctx,
        Operation::CueEntry {
            player: PlayerId(id(&raw)?),
            entry: EntryId(b.entry),
            force: b.force,
        },
    )
}

pub async fn seek(
    State(ctx): State<Ctx>,
    Path(raw): Path<String>,
    JsonBody(b): JsonBody<Seek>,
) -> Reply {
    run(&ctx, Operation::Seek(PlayerId(id(&raw)?), b.secs))
}

pub async fn volume(
    State(ctx): State<Ctx>,
    Path(raw): Path<String>,
    JsonBody(b): JsonBody<Fader>,
) -> Reply {
    run(&ctx, Operation::SetFader(PlayerId(id(&raw)?), b.fader))
}

pub async fn mode(
    State(ctx): State<Ctx>,
    Path(raw): Path<String>,
    JsonBody(b): JsonBody<Mode>,
) -> Reply {
    let mode = match b.mode {
        ModeName::Single => PlayMode::Single,
        ModeName::Continuous => PlayMode::Continuous,
    };
    run(&ctx, Operation::SetMode(PlayerId(id(&raw)?), mode))
}

pub async fn stop_after_current(
    State(ctx): State<Ctx>,
    Path(raw): Path<String>,
    JsonBody(b): JsonBody<On>,
) -> Reply {
    run(
        &ctx,
        Operation::SetStopAfterCurrent(PlayerId(id(&raw)?), b.on),
    )
}

pub async fn show_playlist(
    State(ctx): State<Ctx>,
    Path(raw): Path<String>,
    JsonBody(b): JsonBody<PlaylistRef>,
) -> Reply {
    run(
        &ctx,
        Operation::ShowPlaylist(PlayerId(id(&raw)?), PlaylistId(b.playlist)),
    )
}

pub async fn entry_repeat(
    State(ctx): State<Ctx>,
    Path(raw): Path<String>,
    JsonBody(b): JsonBody<On>,
) -> Reply {
    run(&ctx, Operation::SetEntryRepeat(EntryId(id(&raw)?), b.on))
}

pub async fn entry_stop_after(
    State(ctx): State<Ctx>,
    Path(raw): Path<String>,
    JsonBody(b): JsonBody<On>,
) -> Reply {
    run(&ctx, Operation::SetEntryStopAfter(EntryId(id(&raw)?), b.on))
}

pub async fn fire_cart(State(ctx): State<Ctx>, Path(raw): Path<String>) -> Reply {
    run(&ctx, Operation::FireCart(CartId(id(&raw)?)))
}

pub async fn stop_cart(State(ctx): State<Ctx>, Path(raw): Path<String>) -> Reply {
    run(&ctx, Operation::StopCart(CartId(id(&raw)?)))
}

pub async fn cart_cue(
    State(ctx): State<Ctx>,
    Path(raw): Path<String>,
    JsonBody(b): JsonBody<CueOn>,
) -> Reply {
    run(
        &ctx,
        Operation::SetCartCue {
            cart: CartId(id(&raw)?),
            on: b.on,
            force: b.force,
        },
    )
}

pub async fn stop_all_carts(State(ctx): State<Ctx>) -> Reply {
    run(&ctx, Operation::StopAllCarts)
}

pub async fn show_cart_page(State(ctx): State<Ctx>, JsonBody(b): JsonBody<PageRef>) -> Reply {
    run(&ctx, Operation::ShowCartPage(CartPageId(b.page)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Name {
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InsertBody {
    track: u64,
    index: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MoveBody {
    playlist: u64,
    index: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PageEdit {
    name: Option<String>,
    rows: Option<u16>,
    cols: Option<u16>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CartKindName {
    Jingle,
    Effect,
    Spot,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CartBody {
    name: String,
    kind: CartKindName,
    looped: bool,
    exclusive: bool,
    track: Option<u64>,
    /// CC9: absent keeps the colour, `null` clears it, a lower-case name
    /// sets it; anything else is `400`.
    #[serde(default, deserialize_with = "present")]
    color: Option<Option<CartColor>>,
}

/// A field that may be absent (`None`, through `default`), `null`
/// (`Some(None)`) or a value (`Some(Some(v))`).
fn present<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(d).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkerBody {
    secs: Option<f64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoudnessBody {
    excluded: bool,
    trim_db: f32,
}

pub async fn create_playlist(State(ctx): State<Ctx>, JsonBody(b): JsonBody<Name>) -> Reply {
    run_edit(&ctx, Edit::CreatePlaylist(b.name))
}
pub async fn rename_playlist(
    State(ctx): State<Ctx>,
    Path(raw): Path<String>,
    JsonBody(b): JsonBody<Name>,
) -> Reply {
    run_edit(&ctx, Edit::RenamePlaylist(PlaylistId(id(&raw)?), b.name))
}
pub async fn delete_playlist(State(ctx): State<Ctx>, Path(raw): Path<String>) -> Reply {
    run_edit(&ctx, Edit::DeletePlaylist(PlaylistId(id(&raw)?)))
}
pub async fn insert_entry(
    State(ctx): State<Ctx>,
    Path(raw): Path<String>,
    JsonBody(b): JsonBody<InsertBody>,
) -> Reply {
    run_edit(
        &ctx,
        Edit::InsertTrack {
            playlist: PlaylistId(id(&raw)?),
            index: b.index,
            track: TrackId(b.track),
        },
    )
}
pub async fn remove_entry(State(ctx): State<Ctx>, Path(raw): Path<String>) -> Reply {
    run_edit(&ctx, Edit::RemoveEntry(EntryId(id(&raw)?)))
}
pub async fn move_entry(
    State(ctx): State<Ctx>,
    Path(raw): Path<String>,
    JsonBody(b): JsonBody<MoveBody>,
) -> Reply {
    run_edit(
        &ctx,
        Edit::MoveEntry {
            entry: EntryId(id(&raw)?),
            playlist: PlaylistId(b.playlist),
            index: b.index,
        },
    )
}
pub async fn duplicate_entry(State(ctx): State<Ctx>, Path(raw): Path<String>) -> Reply {
    run_edit(&ctx, Edit::DuplicateEntry(EntryId(id(&raw)?)))
}
pub async fn create_cart_page(State(ctx): State<Ctx>, JsonBody(b): JsonBody<Name>) -> Reply {
    run_edit(&ctx, Edit::CreateCartPage(b.name))
}
pub async fn edit_cart_page(
    State(ctx): State<Ctx>,
    Path(raw): Path<String>,
    JsonBody(b): JsonBody<PageEdit>,
) -> Reply {
    run_edit(
        &ctx,
        Edit::EditCartPage {
            page: CartPageId(id(&raw)?),
            name: b.name,
            rows: b.rows,
            cols: b.cols,
        },
    )
}
pub async fn delete_cart_page(State(ctx): State<Ctx>, Path(raw): Path<String>) -> Reply {
    run_edit(&ctx, Edit::DeleteCartPage(CartPageId(id(&raw)?)))
}
pub async fn set_cart(
    State(ctx): State<Ctx>,
    Path((raw, index)): Path<(String, String)>,
    JsonBody(b): JsonBody<CartBody>,
) -> Reply {
    let index: usize = index.parse().map_err(|_| ApiError::NotFound)?;
    let kind = match b.kind {
        CartKindName::Jingle => CartKind::Jingle,
        CartKindName::Effect => CartKind::Effect,
        CartKindName::Spot => CartKind::Spot,
    };
    let edit = CartEdit {
        name: b.name,
        kind,
        looped: b.looped,
        exclusive: b.exclusive,
        color: None,
    };
    run_edit(
        &ctx,
        Edit::SetCart {
            page: CartPageId(id(&raw)?),
            index,
            edit,
            track: b.track.map(TrackId),
            color: b.color,
        },
    )
}
pub async fn set_marker(
    State(ctx): State<Ctx>,
    Path((raw, kind)): Path<(String, String)>,
    JsonBody(b): JsonBody<MarkerBody>,
) -> Reply {
    let kind = match kind.as_str() {
        "cue-in" => MarkerKind::CueIn,
        "intro-end" => MarkerKind::IntroEnd,
        "outro-start" => MarkerKind::OutroStart,
        "segue-start" => MarkerKind::SegueStart,
        "cue-out" => MarkerKind::CueOut,
        _ => return Err(ApiError::NotFound),
    };
    run_edit(
        &ctx,
        Edit::SetMarker {
            track: TrackId(id(&raw)?),
            kind,
            secs: b.secs,
        },
    )
}
pub async fn set_loudness(
    State(ctx): State<Ctx>,
    Path(raw): Path<String>,
    JsonBody(b): JsonBody<LoudnessBody>,
) -> Reply {
    run_edit(
        &ctx,
        Edit::SetTrackLoudness {
            track: TrackId(id(&raw)?),
            excluded: b.excluded,
            trim_db: b.trim_db,
        },
    )
}
pub async fn reset_markers(State(ctx): State<Ctx>, Path(raw): Path<String>) -> Reply {
    run_edit(&ctx, Edit::ResetMarkers(TrackId(id(&raw)?)))
}

pub async fn method_not_allowed() -> ApiError {
    ApiError::MethodNotAllowed
}

pub async fn not_found() -> ApiError {
    ApiError::NotFound
}

// Automation (automation remote spec RA6–RA10, RA17).

pub async fn automation(State(ctx): State<Ctx>) -> Reply {
    let revision = ctx.control.playback().revision;
    ok(crate::automation::automation(&ctx.control.model(), revision).ok_or(ApiError::NotFound)?)
}

pub async fn automation_log(State(ctx): State<Ctx>) -> Reply {
    let revision = ctx.control.playback().revision;
    ok(crate::automation::log(&ctx.control.model(), revision).ok_or(ApiError::NotFound)?)
}

pub async fn automation_log_on(State(ctx): State<Ctx>, Path(raw): Path<String>) -> Reply {
    let on = crate::automation::parse_date(&raw).ok_or(ApiError::NotFound)?;
    let revision = ctx.control.playback().revision;
    ok(crate::automation::log_on(&ctx.control.model(), on, revision).ok_or(ApiError::NotFound)?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NextBody {
    date: String,
    block: u64,
    index: usize,
    /// RA17: the model revision the client read.
    #[serde(default)]
    revision: Option<u64>,
}

/// RA17: a request planned from an older read changes nothing.
fn fresh(ctx: &Ctx, revision: Option<u64>) -> Result<(), ApiError> {
    match revision {
        Some(r) if r != ctx.control.playback().revision => Err(ApiError::conflict(
            "stale",
            "the model changed since that revision: read it again",
        )),
        _ => Ok(()),
    }
}

pub async fn set_automation_next(State(ctx): State<Ctx>, JsonBody(b): JsonBody<NextBody>) -> Reply {
    fresh(&ctx, b.revision)?;
    let date = crate::automation::parse_date(&b.date)
        .ok_or_else(|| ApiError::BadRequest("date must be YYYY-MM-DD".to_owned()))?;
    let item = fp_model::automation::ItemRef {
        date,
        block: fp_model::BlockId(b.block),
        index: b.index,
    };
    run(&ctx, Operation::SetAutomationNext(item))
}

pub async fn clear_automation_next(State(ctx): State<Ctx>) -> Reply {
    run(&ctx, Operation::ClearAutomationNext)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RotationBody {
    rotation: Option<u64>,
}

pub async fn set_fill_rotation(
    State(ctx): State<Ctx>,
    JsonBody(b): JsonBody<RotationBody>,
) -> Reply {
    run(
        &ctx,
        Operation::SetFillRotation(b.rotation.map(fp_model::RotationId)),
    )
}

pub async fn rotations(State(ctx): State<Ctx>) -> Reply {
    ok(crate::automation::rotations(&ctx.control.model()))
}

pub async fn as_run(State(ctx): State<Ctx>, RawQuery(query): RawQuery) -> Reply {
    let since = match query.as_deref().and_then(|q| super::param(q, "since")) {
        Some(n) => Some(
            n.parse::<u64>()
                .map_err(|_| ApiError::BadRequest("since must be a whole number".to_owned()))?,
        ),
        None => None,
    };
    ok(crate::automation::as_run(&ctx.control.model(), since))
}

// Live edits of a date's Log (automation remote spec RA15–RA17).

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct At {
    block: u64,
    index: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrackItem {
    track: u64,
    #[serde(default)]
    time_critical: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CategoryItem {
    category: u64,
    #[serde(default)]
    time_critical: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MusicFillItem {
    music_fill: u64,
}

/// One item of an insert; each shape takes only its own fields, so a
/// misplaced or misspelt one is refused instead of dropped.
#[derive(Deserialize)]
#[serde(untagged)]
pub enum ItemBody {
    Track(TrackItem),
    Category(CategoryItem),
    MusicFill(MusicFillItem),
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum LogEditBody {
    Insert {
        block: u64,
        index: usize,
        items: Vec<ItemBody>,
    },
    Remove {
        block: u64,
        index: usize,
    },
    Move {
        from: At,
        to: At,
    },
    HardStart {
        block: u64,
        index: usize,
        on: bool,
    },
    SetStart {
        block: u64,
        start: String,
    },
    AddBlock {
        start: String,
    },
    RemoveBlock {
        block: u64,
    },
    Revert {
        block: u64,
    },
}

/// `{<edit>: {...}, "revision"?: n}`, strict: exactly one edit and no
/// other key (serde's `flatten` cannot deny unknown fields).
fn edit_log_body(
    mut body: serde_json::Map<String, serde_json::Value>,
) -> Result<(LogEditBody, Option<u64>), ApiError> {
    let bad = |m: &str| ApiError::BadRequest(m.to_owned());
    let revision = match body.remove("revision") {
        None | Some(serde_json::Value::Null) => None,
        Some(v) => Some(
            v.as_u64()
                .ok_or_else(|| bad("revision must be a whole number"))?,
        ),
    };
    if body.len() != 1 {
        return Err(bad("the body takes exactly one edit"));
    }
    let edit = serde_json::from_value(serde_json::Value::Object(body))
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;
    Ok((edit, revision))
}

/// A local time of day as a client writes it (`HH:MM:SS`).
fn time_of_day(raw: &str) -> Result<fp_model::local_time::TimeOfDay, ApiError> {
    let bad = || ApiError::BadRequest("start must be HH:MM:SS".to_owned());
    let mut parts = raw.split(':').map(|p| p.parse::<u32>().map_err(|_| bad()));
    let (Some(h), Some(m), Some(s), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(bad());
    };
    fp_model::local_time::TimeOfDay::hms(h?, m?, s?).ok_or_else(bad)
}

fn log_edit(body: LogEditBody) -> Result<fp_model::log_edit::LogEdit, ApiError> {
    use fp_model::log_edit::LogEdit as E;
    use fp_model::schedule::Item;
    use fp_model::{BlockId, CategoryId, RotationId};
    Ok(match body {
        LogEditBody::Insert {
            block,
            index,
            items,
        } => E::Insert {
            block: BlockId(block),
            index,
            items: items
                .into_iter()
                .map(|i| match i {
                    ItemBody::Track(t) => Item::Track {
                        track: TrackId(t.track),
                        time_critical: t.time_critical,
                    },
                    ItemBody::Category(c) => Item::Category {
                        category: CategoryId(c.category),
                        time_critical: c.time_critical,
                    },
                    ItemBody::MusicFill(m) => Item::Rotation {
                        rotation: RotationId(m.music_fill),
                    },
                })
                .collect(),
        },
        LogEditBody::Remove { block, index } => E::Remove {
            block: BlockId(block),
            index,
        },
        LogEditBody::Move { from, to } => E::Move {
            from: (BlockId(from.block), from.index),
            to: (BlockId(to.block), to.index),
        },
        LogEditBody::HardStart { block, index, on } => E::SetHardStart {
            block: BlockId(block),
            index,
            on,
        },
        LogEditBody::SetStart { block, start } => E::MoveBlock {
            block: BlockId(block),
            start: time_of_day(&start)?,
        },
        LogEditBody::AddBlock { start } => E::AddBlock {
            start: time_of_day(&start)?,
        },
        LogEditBody::RemoveBlock { block } => E::RemoveBlock {
            block: BlockId(block),
        },
        LogEditBody::Revert { block } => E::Revert {
            block: BlockId(block),
        },
    })
}

pub async fn edit_log(
    State(ctx): State<Ctx>,
    Path(raw): Path<String>,
    JsonBody(body): JsonBody<serde_json::Map<String, serde_json::Value>>,
) -> Reply {
    let date = crate::automation::parse_date(&raw)
        .ok_or_else(|| ApiError::BadRequest("the date must be YYYY-MM-DD".to_owned()))?;
    let (edit, revision) = edit_log_body(body)?;
    fresh(&ctx, revision)?;
    let edit = log_edit(edit)?;
    run_edit(&ctx, Edit::LogEdit { date, edit })
}
