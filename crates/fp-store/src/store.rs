use std::path::Path;
use std::time::{Duration, Instant};

use serde::Serialize;

use fp_model::{AppState, Categories, EngineAction, Limits, PlayerId, RestoreParts};

use crate::atomic::{ParseError, load_with_fallback, write_atomic};
use crate::db::snapshot::{self, Snapshot};
use crate::db::{Db, open_with_fallback, reopen_after_unreadable};
use crate::docs::{CONFIG_MIGRATIONS, CONFIG_SCHEMA, ConfigDoc};
use crate::error::StoreError;
use crate::import::Imported;
use crate::lenient::config_from_value;
use crate::migrate::upgrade;
use crate::paths::AppPaths;

/// Result of loading everything at startup. Loading never fails: problems
/// become `warnings` and defaults are used instead.
#[derive(Debug)]
pub struct LoadedState {
    pub state: AppState,
    pub actions: Vec<EngineAction>,
    pub warnings: Vec<String>,
}

/// Whether this session may use the database file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DiskState {
    /// Not opened yet: the first `save_state` opens it.
    Unopened,
    Open,
    /// The file or its backups were judged unusable (or could not be set
    /// aside): nothing in this session writes to them. Saves go to an
    /// in-memory database.
    Disabled,
}

pub struct Store {
    paths: AppPaths,
    /// Limits used to read `config.json` itself; the loaded config's limits apply afterwards.
    limits: Limits,
    /// The open database; none until `load` or the first `save_state` opens it.
    db: Option<Db>,
    /// What the database holds, as far as this store knows. None means
    /// unknown: the next save writes everything.
    saved: Option<Snapshot>,
    disk: DiskState,
    /// When the last backup of the database was made.
    last_backup: Option<Instant>,
    /// The as-run cutoff (a day number) of this session's first save, and
    /// when it was made: later cutoffs move no faster than real time, so a
    /// clock that jumps ahead does not delete the log (AU38, AU40).
    as_run_base: Option<(i32, Instant)>,
    /// Test hook: makes the step of the JSON import that renames the files
    /// fail, like an interrupted import.
    #[doc(hidden)]
    pub fail_import_rename: bool,
}

/// `wanted`, held to the session's first cutoff (`base`) plus the whole
/// days that really passed since, and one more so midnight is not late.
fn bound_as_run_cutoff(
    base: &mut Option<(i32, Instant)>,
    wanted: Option<i32>,
    now: Instant,
) -> Option<i32> {
    let wanted = wanted?;
    let Some((first, since)) = *base else {
        *base = Some((wanted, now));
        return Some(wanted);
    };
    let days = now.saturating_duration_since(since).as_secs() / 86_400;
    let most = first.saturating_add(i32::try_from(days).unwrap_or(i32::MAX).saturating_add(1));
    Some(wanted.min(most))
}

pub(crate) fn parse_config(bytes: &[u8]) -> Result<(fp_model::Config, Vec<String>), ParseError> {
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|e| ParseError::Corrupt(e.to_string()))?;
    let value = upgrade(value, CONFIG_SCHEMA, CONFIG_MIGRATIONS)?;
    let mut notes = Vec::new();
    let config = config_from_value(
        value.get("config").unwrap_or(&serde_json::Value::Null),
        &mut notes,
    );
    Ok((config, notes))
}

impl Store {
    pub fn new(paths: AppPaths, limits: Limits) -> Self {
        Self {
            paths,
            limits,
            db: None,
            saved: None,
            disk: DiskState::Unopened,
            last_backup: None,
            as_run_base: None,
            fail_import_rename: false,
        }
    }

    pub fn paths(&self) -> &AppPaths {
        &self.paths
    }

    /// After `load`: the as-run entries of `today`'s yesterday and of
    /// today go back into the model (AU36), which rebuilds what the Log
    /// shows as aired and as missed. Returns the rows it could not read.
    pub fn restore_as_run(&self, state: &mut AppState, today: chrono::NaiveDate) -> Vec<String> {
        let Some(db) = self.db.as_ref() else {
            return Vec::new();
        };
        let from = today.pred_opt().unwrap_or(today);
        let (entries, warnings) = crate::read_as_run(db, from);
        fp_model::as_run::restore(state, entries);
        warnings
    }

    /// The open database (tests).
    #[doc(hidden)]
    pub fn db_for_tests(&mut self) -> Option<&mut Db> {
        self.db.as_mut()
    }

    pub fn load(&mut self, default_playlist_name: &str) -> LoadedState {
        let mut warnings = Vec::new();
        self.db = None;
        self.saved = None;
        self.as_run_base = None;
        self.disk = DiskState::Unopened;

        // Read leniently: a hand-edited value of the wrong type falls back to its
        // default (with a warning) instead of discarding the whole file.
        let config_doc = load_with_fallback(
            &self.paths.config_file(),
            self.limits.backup_count,
            self.limits.max_state_file_bytes,
            parse_config,
        );
        warnings.extend(config_doc.warnings);
        let mut config = match config_doc.value {
            Some((config, notes)) => {
                warnings.extend(notes);
                config
            }
            None => Default::default(),
        };
        warnings.extend(config.validate().into_iter().map(|w| w.to_string()));

        let imported = crate::import::import_legacy(
            &self.paths,
            &config.limits,
            self.fail_import_rename,
            &mut warnings,
        );
        let snap = if let Imported::Failed(snap) = imported {
            // Nothing is written this session; the next start imports again.
            let path = self.paths.database_file();
            self.disable_disk(&path, &mut warnings);
            *snap
        } else {
            self.load_database(&config, &mut warnings)
        };
        // Without player rows the players' ids are not known.
        let players_known = !snap.players.is_empty();
        restore(config, snap, players_known, warnings, default_playlist_name)
    }

    /// Opens the database and reads its snapshot.
    fn load_database(&mut self, config: &fp_model::Config, warnings: &mut Vec<String>) -> Snapshot {
        match self.open_db(config.limits.backup_count) {
            Ok(opened_warnings) => {
                warnings.extend(opened_warnings);
                self.read_baseline(config.limits.backup_count, warnings)
            }
            Err(e) => {
                warnings.push(format!("database: {e}; starting with the defaults"));
                // Never reopen it later: a save would write the defaults
                // over whatever is at the main path.
                self.disk = DiskState::Disabled;
                Snapshot::default()
            }
        }
    }

    /// Opens the database file (creating `data_dir`) and keeps it. Returns
    /// the warnings of the opening.
    fn open_db(&mut self, backups: usize) -> Result<Vec<String>, StoreError> {
        std::fs::create_dir_all(&self.paths.data_dir)?;
        let opened = open_with_fallback(&self.paths.database_file(), backups)
            .map_err(|e| StoreError::Io(std::io::Error::other(e.to_string())))?;
        self.disk = if opened.db.is_in_memory() {
            DiskState::Disabled
        } else {
            DiskState::Open
        };
        self.db = Some(opened.db);
        Ok(opened.warnings)
    }

    /// Reads the snapshot of the open database and makes it the baseline
    /// for the next save. When the read repaired or dropped rows, the
    /// repaired snapshot is written first so disk and baseline agree; if
    /// that fails there is no baseline and the next save writes everything.
    /// When a table could not be read at all, the database is never
    /// written: the file is set aside and the backups are tried instead.
    fn read_baseline(&mut self, backups: usize, warnings: &mut Vec<String>) -> Snapshot {
        let Some(mut db) = self.db.take() else {
            return Snapshot::default();
        };
        let mut read = snapshot::read_checked(&db);
        if !read.complete {
            warnings.append(&mut read.warnings);
            let path = self.paths.database_file();
            drop(db);
            let reopened = reopen_after_unreadable(
                &path,
                backups,
                vec![format!(
                    "{}: a table could not be read; the file is set aside",
                    path.display()
                )],
            );
            match reopened {
                Ok(opened) => {
                    warnings.extend(opened.warnings);
                    db = opened.db;
                    read = snapshot::read_checked(&db);
                    if !read.complete {
                        // Even the replacement cannot be read.
                        warnings.append(&mut read.warnings);
                        self.disable_disk(path.as_path(), warnings);
                        return Snapshot::default();
                    }
                    if db.is_in_memory() {
                        self.disable_disk(path.as_path(), warnings);
                        return Snapshot::default();
                    }
                }
                Err(e) => {
                    warnings.push(format!("database: {e}; starting with the defaults"));
                    self.disable_disk(path.as_path(), warnings);
                    return Snapshot::default();
                }
            }
        }
        let repaired = !read.warnings.is_empty();
        let snap = read.snapshot;
        warnings.extend(read.warnings);
        self.saved = if repaired {
            match snapshot::write_full(&mut db, &snap) {
                Ok(()) => Some(snap.clone()),
                Err(e) => {
                    tracing::warn!("could not write back the repaired library: {e}");
                    warnings.push(format!(
                        "database: could not write back the repaired library: {e}"
                    ));
                    None
                }
            }
        } else {
            Some(snap.clone())
        };
        self.db = Some(db);
        snap
    }

    /// From now on this session never touches the database file or its
    /// backups; saves go to an in-memory stand-in.
    fn disable_disk(&mut self, path: &Path, warnings: &mut Vec<String>) {
        self.disk = DiskState::Disabled;
        self.saved = None;
        self.db = Db::in_memory(path).ok();
        warnings.push(format!(
            "{}: changes are not saved this session",
            path.display()
        ));
    }

    pub fn save_config(&self, state: &AppState) -> Result<(), StoreError> {
        let doc = ConfigDoc {
            schema_version: CONFIG_SCHEMA,
            config: state.config.clone(),
        };
        write_doc(
            &self.paths.config_file(),
            &doc,
            state.config.limits.backup_count,
        )
    }

    /// Saves the playlists, library, carts, players and layout to the
    /// database: only the rows that changed since the last save. A backup
    /// follows when none was made yet or `tuning.backup_interval_secs` have
    /// passed since the last one; a failed backup is logged, not an error.
    pub fn save_state(
        &mut self,
        state: &AppState,
        position_of: impl Fn(PlayerId) -> f64,
        now: Instant,
    ) -> Result<(), StoreError> {
        let backups = state.config.limits.backup_count;
        if self.disk == DiskState::Disabled {
            // Load already warned that changes are not saved this session.
            return Ok(());
        }
        if self.disk == DiskState::Unopened {
            for w in self.open_db(backups)? {
                tracing::warn!("{w}");
            }
            self.saved = None;
        }
        let Some(db) = self.db.as_mut() else {
            return Err(StoreError::Io(std::io::Error::other(
                "the database is not open",
            )));
        };
        let mut new = Snapshot::of(state, position_of);
        new.as_run_before = bound_as_run_cutoff(&mut self.as_run_base, new.as_run_before, now);
        match &self.saved {
            Some(old) => snapshot::write_changes(db, old, &new)?,
            None => snapshot::write_full(db, &new)?,
        }
        self.saved = Some(new);

        let interval = Duration::from_secs(state.config.tuning.backup_interval_secs);
        let due = self
            .last_backup
            .is_none_or(|last| now.saturating_duration_since(last) >= interval);
        if due {
            match db.backup_rotating(backups) {
                Ok(()) => self.last_backup = Some(now),
                Err(e) => tracing::warn!("could not back up the database: {e}"),
            }
        }
        Ok(())
    }
}

/// Builds the state from the saved parts, repairing what a hand edit or an
/// older version left inconsistent; each repair adds a warning.
fn restore(
    config: fp_model::Config,
    snap: Snapshot,
    players_known: bool,
    mut warnings: Vec<String>,
    default_playlist_name: &str,
) -> LoadedState {
    let Snapshot {
        library,
        categories,
        playlists,
        ids,
        players: sessions,
        cartwall: cartwall_session,
        layout,
        library_view,
        windows,
        cart_pages,
        rotations,
        default_rotation,
        air_times,
        filler,
        templates,
        week_plan,
        date_plans,
        automation,
        as_run: _,
        as_run_next,
        as_run_before: _,
    } = snap;
    let (schedule, notes) =
        fp_model::schedule::Schedule::from_parts(templates, week_plan, date_plans);
    warnings.extend(notes);
    // RL19: the restore repairs the layout; a copy says what it repaired.
    let saved_layout = layout.clone();
    // Report what the restore will repair in the cart pages (the restore
    // itself applies the same normalisation).
    {
        let mut probe = fp_model::Cartwall {
            pages: cart_pages.clone(),
            ..fp_model::Cartwall::default()
        };
        let mut probe_ids = ids.clone();
        probe_ids.observe(probe.max_raw_id());
        warnings.extend(probe.normalize(&config.limits, &mut probe_ids, &library));
        // And in the playlists: ids a hand edit repeated get new ones.
        let mut lists = playlists.clone();
        probe_ids.observe(lists.max_raw_id());
        for s in &sessions {
            probe_ids.observe(s.id.0);
        }
        warnings.extend(lists.normalize(&mut probe_ids));
    }
    let (mut state, actions) = AppState::restore(
        RestoreParts {
            config,
            library,
            categories: Categories::from(categories),
            playlists,
            cart_pages,
            cartwall_session,
            layout,
            library_view,
            windows,
            ids,
            rotations: fp_model::Rotations::from_parts(rotations, default_rotation),
            air_times,
            schedule,
            automation,
            filler,
        },
        &sessions,
        default_playlist_name,
    );
    state.as_run.resume_at(as_run_next);
    // The restore ran the same repair for the same players.
    let mut probe = saved_layout;
    warnings.extend(
        fp_model::settle_layout(&mut probe, &state.player_ids())
            .into_iter()
            .map(|note| format!("session: {note}")),
    );
    // Operator feedback 4, Q12: a removed player's routes and the
    // settings of a device no route names (kept until now, so a
    // route edit in Settings loses nothing) are forgotten.
    let outputs = &mut state.config.outputs;
    if players_known {
        let players: Vec<PlayerId> = state.players.iter().map(|p| p.id).collect();
        outputs.forget_routes_of_other_players(&players);
    }
    outputs.forget_unrouted_devices();
    LoadedState {
        state,
        actions,
        warnings,
    }
}

fn write_doc<T: Serialize>(path: &Path, doc: &T, backups: usize) -> Result<(), StoreError> {
    let bytes = serde_json::to_vec_pretty(doc).map_err(|e| StoreError::Serialize(e.to_string()))?;
    write_atomic(path, &bytes, backups)?;
    Ok(())
}

/// The log limits of the saved configuration, read before logging starts
/// (the full load reports problems through the log, so it comes after).
/// Read-only and silent: a missing, oversized or unreadable file gives the
/// defaults, and values are clamped like `Config::validate` does.
pub fn peek_log_limits(paths: &AppPaths) -> (u64, usize, u64) {
    let defaults = Limits::default();
    let file = paths.config_file();
    let read = std::fs::metadata(&file)
        .ok()
        .filter(|m| m.len() <= defaults.max_state_file_bytes)
        .and_then(|_| std::fs::read(&file).ok());
    let mut config = read
        .and_then(|bytes| parse_config(&bytes).ok())
        .map(|(config, _)| config)
        .unwrap_or_default();
    let _ = config.validate();
    (
        config.limits.max_log_file_mb,
        config.limits.max_log_files,
        config.limits.log_repeat_summary_secs,
    )
}

#[cfg(test)]
mod peek_tests {
    use super::*;

    #[test]
    fn log_limits_come_from_the_saved_config_clamped_or_default() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::under(dir.path());
        assert_eq!(peek_log_limits(&paths), (10, 14, 60), "no file");
        std::fs::create_dir_all(paths.config_file().parent().unwrap()).unwrap();
        std::fs::write(
            paths.config_file(),
            r#"{"schema_version":1,"config":{"limits":{"max_log_file_mb":50,"max_log_files":9999,"log_repeat_summary_secs":5}}}"#,
        )
        .unwrap();
        assert_eq!(peek_log_limits(&paths), (50, 365, 5));
        std::fs::write(paths.config_file(), "not json").unwrap();
        assert_eq!(peek_log_limits(&paths), (10, 14, 60), "corrupt file");
    }
}
