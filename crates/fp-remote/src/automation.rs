//! The automation resources of `/api/v1` (automation remote spec RA6–RA10):
//! the automation's state, the Log's rows, the rotations and the as-run
//! log, built from the model's own views. Times are local, as the desktop
//! shows them: ISO 8601 without an offset.

use chrono::{NaiveDate, NaiveDateTime};
use fp_model::as_run::{AsRunEntry, AsRunOutcome, AsRunSource};
use fp_model::automation::{ItemRef, RowStatus, ScheduleRow};
use fp_model::log_edit::EditTarget;
use fp_model::schedule::{BlockOrigin, Item};
use fp_model::{AppState, BlockId, CategoryId, PlayerId, RotationId, TrackId};
use serde::Serialize;

use crate::dto::{self, TrackDto};

/// A local time as the API writes it.
pub fn time(t: NaiveDateTime) -> String {
    t.format("%Y-%m-%dT%H:%M:%S").to_string()
}

/// A date as the API writes it.
pub fn date(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

/// A date as a client writes it (`YYYY-MM-DD`).
pub fn parse_date(raw: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(raw, "%Y-%m-%d").ok()
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ItemDto {
    pub date: String,
    pub block: BlockId,
    pub index: usize,
}

impl From<ItemRef> for ItemDto {
    fn from(i: ItemRef) -> Self {
        Self {
            date: date(i.date),
            block: i.block,
            index: i.index,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NextDto {
    pub date: String,
    pub block: BlockId,
    pub index: usize,
    /// Chosen by hand (AU16), not by the clock.
    pub by_hand: bool,
    pub starts_at: String,
    pub kind: &'static str,
    pub track: Option<TrackDto>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BlockAtDto {
    pub date: String,
    pub block: BlockId,
    pub start: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RotationRefDto {
    pub id: RotationId,
    pub name: String,
}

/// RA6.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AutomationDto {
    pub revision: u64,
    pub log_player: PlayerId,
    pub music_fill_player: Option<PlayerId>,
    pub running: bool,
    pub stop_at_end: bool,
    pub mode: &'static str,
    pub on_air: Option<ItemDto>,
    pub fill_current: bool,
    pub next: Option<NextDto>,
    pub next_block: Option<BlockAtDto>,
    /// The rotation the Music fill plays (the default when none was chosen).
    pub fill_rotation: Option<RotationRefDto>,
    pub starved: bool,
}

/// RA8: one row of a Log.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LogRowDto {
    Block {
        date: String,
        block: BlockId,
        start: String,
        origin: &'static str,
        status: &'static str,
        total_secs: f64,
        overrun_secs: Option<f64>,
        count: usize,
    },
    Item {
        date: String,
        block: BlockId,
        index: usize,
        kind: &'static str,
        track: Option<Box<TrackDto>>,
        category: Option<CategoryId>,
        rotation: Option<RotationId>,
        length_secs: Option<f64>,
        time_critical: bool,
        status: &'static str,
        starts_at: String,
        late: bool,
        nothing_to_play: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LogDto {
    pub revision: u64,
    pub rows: Vec<LogRowDto>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RotationDto {
    pub id: RotationId,
    pub name: String,
    pub default: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AsRunDto {
    pub seq: u64,
    pub date: String,
    pub scheduled: Option<String>,
    pub started: Option<String>,
    pub track: Option<TrackId>,
    pub item: Option<ItemDto>,
    pub source: &'static str,
    pub outcome: &'static str,
}

fn status_name(s: RowStatus) -> &'static str {
    match s {
        RowStatus::Aired => "aired",
        RowStatus::OnAir => "on_air",
        RowStatus::Next => "next",
        RowStatus::Missed => "missed",
        RowStatus::Coming => "coming",
    }
}

fn origin_name(o: BlockOrigin) -> &'static str {
    match o {
        BlockOrigin::Template => "template",
        BlockOrigin::Changed => "changed",
        BlockOrigin::DateOnly => "date_only",
    }
}

/// What an item is: `track`, `category` or `music_fill`.
pub fn kind_name(item: &Item) -> &'static str {
    match item {
        Item::Track { .. } => "track",
        Item::Category { .. } => "category",
        Item::Rotation { .. } => "music_fill",
    }
}

fn track(model: &AppState, id: Option<TrackId>) -> Option<TrackDto> {
    id.and_then(|t| dto::track(model, t))
}

/// RA8: the model's Log rows as the API shows them.
pub fn log_rows(rows: &[ScheduleRow], model: &AppState) -> Vec<LogRowDto> {
    rows.iter()
        .map(|row| match row {
            ScheduleRow::Block {
                date: d,
                block,
                start,
                origin,
                status,
                total_secs,
                overrun_secs,
                count,
            } => LogRowDto::Block {
                date: date(*d),
                block: *block,
                start: time(*start),
                origin: origin_name(*origin),
                status: status_name(*status),
                total_secs: *total_secs,
                overrun_secs: *overrun_secs,
                count: *count,
            },
            ScheduleRow::Item {
                item,
                what,
                length_secs,
                time_critical,
                status,
                starts_at,
                track: t,
                late,
                nothing_to_play,
            } => LogRowDto::Item {
                date: date(item.date),
                block: item.block,
                index: item.index,
                kind: kind_name(what),
                track: track(model, *t).map(Box::new),
                category: match what {
                    Item::Category { category, .. } => Some(*category),
                    _ => None,
                },
                rotation: match what {
                    Item::Rotation { rotation } => Some(*rotation),
                    _ => None,
                },
                length_secs: *length_secs,
                time_critical: *time_critical,
                status: status_name(*status),
                starts_at: time(*starts_at),
                late: *late,
                nothing_to_play: *nothing_to_play,
            },
        })
        .collect()
}

/// RA8: the Log column's rows; `None` without automation.
pub fn log(model: &AppState, revision: u64) -> Option<LogDto> {
    model.automation.as_ref()?;
    let rows = fp_model::automation::schedule_view(model);
    Some(LogDto {
        revision,
        rows: log_rows(&rows, model),
    })
}

/// RA8: one date's Log, as the Automation window builds it.
pub fn log_on(model: &AppState, on: NaiveDate, revision: u64) -> Option<LogDto> {
    model.automation.as_ref()?;
    let rows = fp_model::automation::plan_view(model, EditTarget::Date(on));
    Some(LogDto {
        revision,
        rows: log_rows(&rows, model),
    })
}

/// The Log row of `item` in its date's Log, if it exists (RA7, RA15).
pub fn item_row(model: &AppState, item: ItemRef) -> Option<ScheduleRow> {
    let in_rows = |rows: Vec<ScheduleRow>| {
        rows.into_iter()
            .find(|r| matches!(r, ScheduleRow::Item { item: i, .. } if *i == item))
    };
    in_rows(fp_model::automation::schedule_view(model)).or_else(|| {
        in_rows(fp_model::automation::plan_view(
            model,
            EditTarget::Date(item.date),
        ))
    })
}

/// RA6: the automation's state; `None` without automation.
pub fn automation(model: &AppState, revision: u64) -> Option<AutomationDto> {
    let a = model.automation.as_ref()?;
    let log_player = model.player(a.player).ok()?;
    let next = a.next.and_then(|item| match item_row(model, item)? {
        ScheduleRow::Item {
            what,
            starts_at,
            track: t,
            ..
        } => Some(NextDto {
            date: date(item.date),
            block: item.block,
            index: item.index,
            by_hand: a.next_by_hand,
            starts_at: time(starts_at),
            kind: kind_name(&what),
            track: track(model, t),
        }),
        ScheduleRow::Block { .. } => None,
    });
    let next_block = a.next.and_then(|item| {
        fp_model::automation::block_start(model, item.date, item.block).map(|start| BlockAtDto {
            date: date(item.date),
            block: item.block,
            start: time(start),
        })
    });
    Some(AutomationDto {
        revision,
        log_player: a.player,
        music_fill_player: model.filler.as_ref().map(|f| f.player),
        running: a.running,
        stop_at_end: a.stop_at_end,
        mode: dto::mode_name(log_player.mode),
        on_air: a.on_air.and_then(|_| {
            log_player
                .current
                .and_then(|e| a.rows.get(&e).copied())
                .map(ItemDto::from)
        }),
        fill_current: fp_model::automation::fill_is_current(model),
        next,
        next_block,
        fill_rotation: fp_model::automation::fill_rotation(model).map(|r| RotationRefDto {
            id: r.id,
            name: r.name.clone(),
        }),
        starved: model.filler.as_ref().is_some_and(|f| f.starved),
    })
}

/// RA9.
pub fn rotations(model: &AppState) -> Vec<RotationDto> {
    let default = model.rotations.default_id();
    model
        .rotations
        .iter()
        .map(|r| RotationDto {
            id: r.id,
            name: r.name.clone(),
            default: Some(r.id) == default,
        })
        .collect()
}

pub fn as_run_entry(e: &AsRunEntry) -> AsRunDto {
    AsRunDto {
        seq: e.seq,
        date: date(e.date),
        scheduled: e.scheduled.map(time),
        started: e.started.map(time),
        track: e.track,
        item: e.item.map(ItemDto::from),
        source: match e.source {
            AsRunSource::Schedule => "schedule",
            AsRunSource::Filler => "filler",
        },
        outcome: match e.outcome {
            AsRunOutcome::Aired => "aired",
            AsRunOutcome::Missed => "missed",
        },
    }
}

/// RA10: the as-run entries the model keeps, from `since` on.
pub fn as_run(model: &AppState, since: Option<u64>) -> Vec<AsRunDto> {
    model
        .as_run
        .since(since.unwrap_or(0))
        .map(as_run_entry)
        .collect()
}
