//! The running session: saved state, audio engine, conductor, analysis and
//! services. The desktop binary and the mobile shell start it the same way
//! (mobile spec §4); each adds its own window around it.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::Instant;

use crossbeam_channel::Sender;
use fp_analysis::analyzer::Analyzer;
use fp_analysis::cache::AnalysisCache;
use fp_backends::{AudioBackend, Availability, NullBackend};
use fp_engine::conductor::{Conductor, ConductorHandle};
use fp_engine::engine::{Engine, EngineSettings};
use fp_engine::worker::file_opener;
use fp_store::{AppPaths, Store};

use crate::activity::ActivityCell;
use crate::crash::ReportCap;
use crate::i18n::I18n;
use crate::services::{MediaCache, ServiceRequest, Services, ServicesHandle};
use crate::ui::app::AppUi;

/// Background analysis threads: enough to keep up with imports without
/// competing with the audio threads.
const ANALYSIS_THREADS: usize = 2;

pub struct AppSession {
    pub handle: Arc<ConductorHandle>,
    pub requests: Sender<ServiceRequest>,
    pub activity: ActivityCell,
    /// The watched folders in trouble (empty where nothing is watched).
    pub watch: crate::watch::WatchCell,
    pub faults: Arc<AtomicU64>,
    pub media: MediaCache,
    /// The audio systems in use, Null last.
    pub backends: Vec<Arc<dyn AudioBackend>>,
    /// The configured interface language (`None` follows the OS).
    pub language: Option<String>,
    services: ServicesHandle,
    analysis_dir: PathBuf,
}

impl AppSession {
    /// Loads the saved state and starts the engine on `backends` (Null is
    /// added as the last resort), the conductor, the analysis and the
    /// services thread. Nothing plays (rule 10).
    pub fn start(
        paths: AppPaths,
        backends: Vec<Arc<dyn AudioBackend>>,
        report_cap: Option<ReportCap>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let mut store = Store::new(paths.clone(), fp_model::Limits::default());
        let default_name = I18n::new(None).tr("default-playlist-name");
        let mut loaded = store.load(&default_name);
        // What automation creates on a first start is named in the
        // interface language chosen in Settings (the system's when none).
        let named = I18n::new(loaded.state.config.ui.language.as_deref());
        // AU4: there is always a rotation for the music filler to fall back on.
        fp_model::rotation::ensure_default(&mut loaded.state, &named.tr("rotation-default-name"));
        // AU9: there is always a day template for every weekday; AU38: date
        // overrides past `automation.overrides_keep_days` are deleted.
        fp_model::schedule::ensure_default(
            &mut loaded.state,
            &named.tr("schedule-template-default-name"),
        );
        let today = chrono::Local::now().date_naive();
        fp_model::schedule::prune_dates(&mut loaded.state, today);
        // §8.1: the schedule's player, added to the engine with the others
        // by `Conductor::new`.
        let _ =
            fp_model::automation::ensure(&mut loaded.state, &named.tr("schedule-playlist-name"));
        // AU27: the music filler's player, added to the engine with the
        // others by `Conductor::new`.
        let _ = fp_model::filler::ensure(&mut loaded.state, &named.tr("filler-playlist-name"));
        // AU36: yesterday's and today's as-run entries, so the Log shows
        // what aired and what was missed before the restart.
        let notes = store.restore_as_run(&mut loaded.state, today);
        loaded.warnings.extend(notes);
        for warning in &loaded.warnings {
            tracing::warn!(%warning, "while loading the saved state");
        }
        let config = loaded.state.config.clone();
        if let Some(cap) = &report_cap {
            cap.set(config.limits.max_crash_reports);
        }

        let mut backends = backends;
        backends.push(Arc::new(NullBackend) as Arc<dyn AudioBackend>);
        let availability: Vec<(String, bool)> = backends
            .iter()
            .map(|b| (b.id().0, b.availability() == Availability::Available))
            .collect();
        let settings = EngineSettings::from_config(&config);
        let engine = Engine::new(backends.clone(), settings, file_opener());
        let in_use = engine.backend_in_use().to_owned();
        tracing::info!(backend = %in_use, ?availability, "audio systems");
        let (conductor, handle) =
            Conductor::new(loaded.state, loaded.actions, engine, Instant::now());
        let handle = Arc::new(conductor.spawn(handle)?);

        let analysis_dir = paths.cache_dir.join("analysis");
        let cache = AnalysisCache::new(analysis_dir.clone());
        let analyzer = Analyzer::spawn(
            ANALYSIS_THREADS,
            config.analysis.clone(),
            config.limits.clone(),
            Some(cache),
        )?;
        let media = MediaCache::default();
        let mut services = Services::new(handle.clone(), store, analyzer, media.clone());
        if let Some(cap) = report_cap {
            services = services.with_report_cap(cap);
        }
        // File-system watching is desktop only (track library spec §11).
        #[cfg(not(target_os = "android"))]
        match crate::watch::notify_watcher::NotifyWatcher::new() {
            Ok(watcher) => services.set_watcher(Box::new(watcher)),
            Err(why) => {
                tracing::warn!(%why, "cannot watch folders; watched folders are not followed")
            }
        }
        let requests = services.requests();
        let faults = services.faults();
        let activity = services.activity();
        let watch = services.watch_status();
        let services = services.spawn()?;
        Ok(Self {
            handle,
            requests,
            activity,
            watch,
            faults,
            media,
            backends,
            language: config.ui.language,
            services,
            analysis_dir,
        })
    }

    /// A new interface on this session; a mobile shell builds one per
    /// activity.
    pub fn app_ui(&self) -> AppUi {
        AppUi::new(
            self.handle.clone(),
            I18n::new(self.language.as_deref()),
            self.media.clone(),
        )
        .with_services(self.requests.clone())
        .with_analysis_activity(self.activity.clone())
        .with_watch_status(self.watch.clone())
        .with_service_faults(self.faults.clone())
        .with_backends(self.backends.clone())
    }

    /// Where the analysis cache lives.
    pub fn analysis_dir(&self) -> PathBuf {
        self.analysis_dir.clone()
    }

    /// Stops the services after their final save, leaving the engine
    /// running: the Android app ends its process next (phone layout spec
    /// PL23), and its session is shared, so it cannot be consumed. Once
    /// stopped, returns at once.
    pub fn stop_services(&self) {
        self.services.stop();
    }

    /// Stops the services after their final save, then the engine. Every
    /// other part that can send commands must have stopped already.
    pub fn shutdown(self) {
        self.services.shutdown();
        stop_engine(self.handle);
    }
}

/// Stops the conductor and the engine, closing the output streams, now.
/// Every other holder of the handle must have stopped already.
fn stop_engine(handle: Arc<ConductorHandle>) {
    match Arc::try_unwrap(handle) {
        Ok(conductor) => {
            drop(conductor);
            tracing::info!("the audio engine is stopped");
        }
        Err(handle) => tracing::warn!(
            holders = Arc::strong_count(&handle) - 1,
            "the audio engine is still held by another part of the application; \
             it stops when the process ends"
        ),
    }
}
