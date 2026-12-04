//! The conductor thread (spec §2.2, §4.4): the single owner of the model
//! state. It applies UI commands and engine events through the pure model
//! reducer, executes the resulting actions on the engine, and publishes
//! immutable snapshots. The UI never locks anything the audio path waits on.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use arc_swap::ArcSwap;
use crossbeam_channel::{Receiver, Sender, TrySendError};
use fp_model::{
    AppState, CartId, Command, EngineAction, EngineEvent, EntryId, ModelError, PlayerId, Route,
    SplitMix64, TrackId, WallTime, apply, on_event,
};

use crate::bus::BusKey;
use crate::engine::{BusCounters, BusStatus, CartTelemetry, Engine, PlayerTelemetry};
use crate::meter::MeterState;
pub use crate::reporting::REPORT_WINDOW;
use crate::reporting::{Increase, Watch};

/// The counters of one bus that the conductor watches (audit A8).
#[derive(Debug, Clone, Copy)]
enum BusCounter {
    Xruns,
    StreamErrors,
    LockMisses,
    Leaked,
    DroppedEvents,
    Misrouted,
}

const BUS_COUNTERS: [BusCounter; 6] = [
    BusCounter::Xruns,
    BusCounter::StreamErrors,
    BusCounter::LockMisses,
    BusCounter::Leaked,
    BusCounter::DroppedEvents,
    BusCounter::Misrouted,
];

impl BusCounter {
    fn value(self, c: &BusCounters) -> u64 {
        match self {
            Self::Xruns => c.xruns,
            Self::StreamErrors => c.stream_errors,
            Self::LockMisses => c.lock_misses,
            Self::Leaked => c.leaked,
            Self::DroppedEvents => c.dropped_events,
            Self::Misrouted => c.misrouted,
        }
    }

    fn log(self, bus: &BusKey, Increase { new, total }: Increase) {
        match self {
            Self::Xruns => {
                tracing::warn!(
                    ?bus,
                    new,
                    total,
                    "output xruns: the device missed a deadline"
                );
            }
            Self::StreamErrors => {
                tracing::warn!(
                    ?bus,
                    new,
                    total,
                    "unclassified stream errors reported by the backend"
                );
            }
            Self::LockMisses => {
                tracing::warn!(
                    ?bus,
                    new,
                    total,
                    "blocks output as silence: the mixer was busy"
                );
            }
            Self::Leaked => {
                tracing::error!(?bus, new, total, "items leaked by the real-time thread");
            }
            Self::DroppedEvents => {
                tracing::warn!(?bus, new, total, "events dropped by the real-time thread");
            }
            Self::Misrouted => {
                tracing::warn!(
                    ?bus,
                    new,
                    total,
                    "blocks misrouted: the channels did not fit the stream"
                );
            }
        }
    }
}

/// Live values for the UI, refreshed every tick.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Telemetry {
    pub players: Vec<(PlayerId, PlayerTelemetry)>,
    pub buses: Vec<BusStatus>,
    /// Increases every time the model snapshot changes (drives saving).
    pub model_version: u64,
    pub dropped_commands: u64,
    /// Sources refused for lack of a mixer slot (should always be zero).
    pub slot_exhaustions: u64,
    /// Carts on air, in firing order.
    pub carts: Vec<(CartId, CartTelemetry)>,
    /// The cart pre-listening and its position.
    pub cart_cue: Option<(CartId, f64)>,
    /// The library CUE's preview, its position and its own meter (library
    /// plan 4, LB33).
    pub library_cue: Option<LibraryCueTelemetry>,
}

/// The track the library CUE pre-listens, where it is in its file and what
/// its own meter reads (never a player's).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LibraryCueTelemetry {
    pub track: TrackId,
    pub position_secs: f64,
    pub meter: crate::meter::MeterReading,
}

/// Test tone parameters (spec §8.4): 1.5 s at −18 dBFS.
const TEST_TONE_SECS: f32 = 1.5;
const TEST_TONE_DB: f32 = -18.0;

/// Requests for the engine that are not model commands.
#[derive(Debug, Clone, PartialEq)]
pub enum EngineRequest {
    TestTone {
        route: Route,
        frequency_hz: f32,
    },
    /// Restarts the maximum of a player's meter (meters spec M2).
    ResetMeterMax(PlayerId),
    /// Restarts the maximum of the library CUE's meter.
    ResetLibraryCueMeterMax,
}

pub struct Conductor {
    state: AppState,
    engine: Engine,
    /// The operator's commands: the interface, the remote API, MIDI.
    commands: Receiver<Command>,
    /// Background work (the analysis, the folder watch): a queue of its
    /// own, so a burst of it never refuses an operator's command.
    background: Receiver<Command>,
    requests: Receiver<EngineRequest>,
    rejected: Sender<ModelError>,
    model: Arc<ArcSwap<AppState>>,
    telemetry: Arc<ArcSwap<Telemetry>>,
    version: u64,
    /// One meter per player (meters spec M2), and when they last moved.
    meters: HashMap<PlayerId, MeterState>,
    metered_at: Option<Instant>,
    /// The entry each player's meter maximum belongs to.
    metered_entries: HashMap<PlayerId, EntryId>,
    /// Players that started an entry since the last metering: each start
    /// restarts the maximum, even of the same entry.
    started: Vec<PlayerId>,
    /// The library CUE's own meter, and the track its maximum belongs to.
    library_meter: MeterState,
    library_metered: Option<TrackId>,
    /// The counters of the real-time side, for the log (audit A8).
    bus_watches: HashMap<BusKey, [Watch; 6]>,
    underrun_watches: HashMap<PlayerId, Watch>,
    /// Called when a new model is published (phone layout spec PL32).
    waker: WakerSlot,
    /// The filler's fallback picks already logged (automation spec AU25).
    unfitted_logged: u64,
}

/// What the conductor calls when it publishes a new model: the interface's
/// "draw a frame", so an idle interface need not poll.
pub type Waker = Box<dyn Fn() + Send + Sync>;

/// The waker, shared between the conductor and its handle.
type WakerSlot = Arc<Mutex<Option<Waker>>>;

/// The UI's side of the conductor.
pub struct ConductorHandle {
    commands: Sender<Command>,
    background: Sender<Command>,
    requests: Sender<EngineRequest>,
    pub model: Arc<ArcSwap<AppState>>,
    pub telemetry: Arc<ArcSwap<Telemetry>>,
    /// Commands the model refused, with the reason (for a UI notice).
    pub rejected: Receiver<ModelError>,
    stop: Option<Arc<AtomicBool>>,
    thread: Option<JoinHandle<()>>,
    waker: WakerSlot,
}

/// Characters of a command kept in a log line.
const LOGGED_COMMAND_CHARS: usize = 120;

/// The start of `command`'s debug form, so a dropped command with a huge
/// payload (thousands of paths, a whole configuration) logs one short line.
fn command_summary(command: &Command) -> String {
    let full = format!("{command:?}");
    match full.char_indices().nth(LOGGED_COMMAND_CHARS) {
        Some((cut, _)) => format!("{}…", full.get(..cut).unwrap_or_default()),
        None => full,
    }
}

impl ConductorHandle {
    /// Queues a command; never blocks. `false` if the queue is full.
    pub fn send(&self, command: Command) -> bool {
        self.offer(command).is_ok()
    }

    /// Queues a command; never blocks. A command the queue cannot take
    /// (full, or the conductor gone) comes back, so the sender can keep it
    /// for later without cloning it first.
    pub fn offer(&self, command: Command) -> Result<(), Command> {
        match self.commands.try_send(command) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(c)) => {
                tracing::warn!(
                    command = %command_summary(&c),
                    "command queue full; command refused"
                );
                Err(c)
            }
            Err(TrySendError::Disconnected(c)) => Err(c),
        }
    }

    /// Queues background work (the analysis, the folder watch) on its own
    /// queue; never blocks. `false` if that queue is full: the operator's
    /// queue is never touched.
    pub fn send_background(&self, command: Command) -> bool {
        self.offer_background(command).is_ok()
    }

    /// As [`Self::offer`], on the background queue. A full queue is the
    /// expected back-pressure of a large pass, so it is not logged; the
    /// sender keeps the command for later.
    pub fn offer_background(&self, command: Command) -> Result<(), Command> {
        self.background.try_send(command).map_err(|e| match e {
            TrySendError::Full(c) | TrySendError::Disconnected(c) => c,
        })
    }

    /// Plays a test tone on `route`; never blocks. `false` if the queue is full.
    pub fn test_tone(&self, route: Route, frequency_hz: f32) -> bool {
        self.requests
            .try_send(EngineRequest::TestTone {
                route,
                frequency_hz,
            })
            .is_ok()
    }
}

impl ConductorHandle {
    /// Sets what the conductor calls each time it publishes a new model.
    pub fn set_waker(&self, waker: Waker) {
        let mut slot = self.waker.lock().unwrap_or_else(PoisonError::into_inner);
        *slot = Some(waker);
    }

    /// Restarts the maximum of `player`'s meter; never blocks. `false` if
    /// the queue is full.
    pub fn reset_meter_max(&self, player: PlayerId) -> bool {
        self.requests
            .try_send(EngineRequest::ResetMeterMax(player))
            .is_ok()
    }

    /// Restarts the maximum of the library CUE's meter; never blocks.
    /// `false` if the queue is full.
    pub fn reset_library_cue_meter_max(&self) -> bool {
        self.requests
            .try_send(EngineRequest::ResetLibraryCueMeterMax)
            .is_ok()
    }
}

impl Drop for ConductorHandle {
    fn drop(&mut self) {
        if let Some(stop) = &self.stop {
            stop.store(true, Ordering::Release);
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// A seed for automation's random generator: the clock's nanoseconds,
/// never 0.
fn random_seed() -> u64 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    nanos | 1
}

/// Brings air times after the clock back to it (the clock went back, or
/// was ahead when they were stored), so no track or artist is held back
/// for as long as the clock was wrong.
fn settle_air_times(state: &mut AppState) {
    let now = state.wall_now;
    let changed = state.air_times.clamp_future(now);
    if changed > 0 {
        tracing::warn!(
            tracks = changed,
            "air times were ahead of the clock; brought back to now"
        );
    }
}

impl Conductor {
    /// AU25: a line when the filler had to take a song that does not fit
    /// before a block (the one that cuts least).
    fn log_unfitted(&mut self) {
        let unfitted = self.state.filler.as_ref().map_or(0, |f| f.unfitted);
        if unfitted > self.unfitted_logged {
            tracing::info!(
                picks = unfitted - self.unfitted_logged,
                "filler: no song fits before the block; the one that cuts least plays"
            );
        }
        self.unfitted_logged = unfitted;
    }

    /// AU25: a line when the automation's fade of the filler, about to
    /// run, cuts the song beyond `automation.max_fade_cut_secs`, measured
    /// from where the engine really is in it: information when the song
    /// was taken because none fitted, else a warning (the music ran late
    /// after the queue was fitted).
    fn log_hand_over_cut(&self, action: &EngineAction) {
        let EngineAction::FadeOutAndStop { player, fade_ms } = action else {
            return;
        };
        let filler = self.state.filler.as_ref().map(|f| f.player);
        let handing_over = self
            .state
            .automation
            .as_ref()
            .is_some_and(|a| a.handing_over.is_some());
        if !handing_over || filler != Some(*player) {
            return;
        }
        let Some(position) = self.engine.telemetry(*player).position_secs else {
            return;
        };
        let Some(cut) = fp_model::filler::hand_over_cut(&self.state, position, *fade_ms) else {
            return;
        };
        let max_secs = self.state.config.automation.max_fade_cut_secs;
        let cut_secs = format_args!("{:.0}", cut.secs);
        if cut.planned {
            tracing::info!(
                %cut_secs,
                max_secs,
                "filler: the hand-over cuts the song on air beyond the maximum, as planned: no song fitted"
            );
        } else {
            tracing::warn!(
                %cut_secs,
                max_secs,
                "filler: the hand-over cuts the song on air beyond the maximum; the music ran late (a stalling output, a seek, a wrong length)"
            );
        }
    }

    /// Takes over `state` (typically restored from disk) and runs the
    /// `initial` actions that came with it (e.g. `LoadPaused`).
    pub fn new(
        mut state: AppState,
        initial: Vec<EngineAction>,
        mut engine: Engine,
        now: Instant,
    ) -> (Conductor, ConductorHandle) {
        // Automation's choices differ from one run to the next.
        state.wall_now = WallTime::now();
        state.rng = SplitMix64(random_seed());
        settle_air_times(&mut state);
        for player in &state.players {
            engine.execute(EngineAction::AddPlayer { player: player.id }, now);
        }
        for action in initial {
            engine.execute(action, now);
        }
        let (tx, rx) = crossbeam_channel::bounded(1024);
        let (background_tx, background_rx) = crossbeam_channel::bounded(1024);
        let (req_tx, req_rx) = crossbeam_channel::bounded(16);
        let (rejected_tx, rejected_rx) = crossbeam_channel::bounded(64);
        let model = Arc::new(ArcSwap::from_pointee(state.clone()));
        let telemetry = Arc::new(ArcSwap::from_pointee(Telemetry::default()));
        let waker: WakerSlot = Arc::new(Mutex::new(None));
        let conductor = Conductor {
            state,
            engine,
            commands: rx,
            background: background_rx,
            requests: req_rx,
            rejected: rejected_tx,
            model: model.clone(),
            telemetry: telemetry.clone(),
            version: 0,
            meters: HashMap::new(),
            metered_at: None,
            metered_entries: HashMap::new(),
            started: Vec::new(),
            library_meter: MeterState::default(),
            library_metered: None,
            bus_watches: HashMap::new(),
            underrun_watches: HashMap::new(),
            waker: waker.clone(),
            unfitted_logged: 0,
        };
        let handle = ConductorHandle {
            commands: tx,
            background: background_tx,
            requests: req_tx,
            model,
            telemetry,
            rejected: rejected_rx,
            stop: None,
            thread: None,
            waker,
        };
        (conductor, handle)
    }

    pub fn state(&self) -> &AppState {
        &self.state
    }

    /// Seeds automation's random choices, so that a simulation (tests,
    /// tools) repeats exactly.
    pub fn reseed(&mut self, seed: u64) {
        self.state.rng = SplitMix64(seed | 1);
    }

    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    /// Runs `action` on the engine, noting the players it starts. The
    /// model's actions take this path; tests and tools may drive the
    /// engine through it too.
    pub fn execute(&mut self, action: EngineAction, now: Instant) {
        if let EngineAction::StartCurrent { player, .. } | EngineAction::Crossfade { player, .. } =
            action
        {
            self.started.push(player);
        }
        self.engine.execute(action, now);
    }

    /// One iteration: commands, engine, events, snapshots.
    pub fn tick(&mut self, now: Instant) {
        // The model never reads the clock: it is told the time here.
        self.tick_at(now, WallTime::now(), chrono::Local::now().naive_local());
    }

    /// `tick` with the wall and local clocks given instead of read: a
    /// simulation (tests, tools) runs the schedule on its own time.
    pub fn tick_at(&mut self, now: Instant, wall: WallTime, local: chrono::NaiveDateTime) {
        let before = self.state.wall_now;
        self.state.wall_now = wall;
        self.state.local_now = local;
        if self.state.wall_now < before {
            settle_air_times(&mut self.state);
        }
        let mut changed = false;
        let mut refused = false;
        // The operator's commands first, then the background work waiting.
        let commands: Vec<Command> = self
            .commands
            .try_iter()
            .chain(self.background.try_iter())
            .collect();
        for command in commands {
            match apply(&mut self.state, command) {
                Ok(actions) => {
                    changed = true;
                    for action in actions {
                        self.execute(action, now);
                    }
                }
                Err(e) => {
                    let _ = self.rejected.try_send(e);
                    refused = true;
                }
            }
        }
        // Automation (spec AU15–AU24): the schedule's rules at this time.
        let (actions, moved) = fp_model::automation::tick(&mut self.state);
        changed |= moved;
        for action in actions {
            self.log_hand_over_cut(&action);
            self.execute(action, now);
        }
        self.log_unfitted();
        // One request per tick keeps the tick short; the rest wait their turn.
        if let Ok(request) = self.requests.try_recv() {
            match request {
                EngineRequest::TestTone {
                    route,
                    frequency_hz,
                } => {
                    self.engine.play_test_tone(
                        &route,
                        frequency_hz,
                        TEST_TONE_SECS,
                        TEST_TONE_DB,
                        now,
                    );
                }
                EngineRequest::ResetMeterMax(player) => {
                    if let Some(meter) = self.meters.get_mut(&player) {
                        meter.reset_max();
                    }
                }
                EngineRequest::ResetLibraryCueMeterMax => self.library_meter.reset_max(),
            }
        }
        for event in self.engine.tick(now) {
            changed = true;
            if let EngineEvent::TransitionStarted { player, .. } = event {
                self.started.push(player);
            }
            for action in on_event(&mut self.state, event) {
                self.execute(action, now);
            }
        }
        if changed {
            self.version += 1;
            self.model.store(Arc::new(self.state.clone()));
        }
        // The interface shows a new model, or why a command was refused.
        if changed || refused {
            let waker = self.waker.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(wake) = waker.as_ref() {
                wake();
            }
        }
        let true_peak = self.state.config.meter.true_peak_in_use();
        if self.engine.true_peak() != true_peak {
            self.engine.set_true_peak(true_peak);
        }
        let integration = crate::meter::mixer_integration(&self.state.config.meter);
        if self.engine.meter_integration() != integration {
            self.engine.set_meter_integration(integration);
        }
        let dt = self
            .metered_at
            .map_or(0.0, |at| now.saturating_duration_since(at).as_secs_f64());
        self.metered_at = Some(now);
        let ids: Vec<PlayerId> = self.state.players.iter().map(|p| p.id).collect();
        self.meters.retain(|id, _| ids.contains(id));
        self.metered_entries.retain(|id, _| ids.contains(id));
        // A new entry, or any start of one (the same entry played again,
        // or segued into itself), restarts the maximum; a stop keeps it on
        // show until then.
        let started = std::mem::take(&mut self.started);
        for player in &self.state.players {
            let Some(entry) = player.current else {
                self.metered_entries.remove(&player.id);
                continue;
            };
            let new_entry = self.metered_entries.insert(player.id, entry) != Some(entry);
            if (new_entry || started.contains(&player.id))
                && let Some(meter) = self.meters.get_mut(&player.id)
            {
                meter.reset_max();
            }
        }
        let players: Vec<(PlayerId, PlayerTelemetry)> = ids
            .into_iter()
            .map(|id| {
                let mut t = self.engine.telemetry(id);
                let input = self.engine.take_meter_input(id);
                t.meter =
                    self.meters
                        .entry(id)
                        .or_default()
                        .update(input, dt, &self.state.config.meter);
                (id, t)
            })
            .collect();
        let buses = self.engine.bus_status();
        self.report_counters(&buses, &players, now);
        let (carts, cart_cue) = self.engine.cart_telemetry();
        let library_cue = self.library_telemetry(dt);
        self.telemetry.store(Arc::new(Telemetry {
            carts,
            cart_cue,
            library_cue,
            players,
            buses,
            model_version: self.version,
            dropped_commands: self.engine.dropped_commands(),
            slot_exhaustions: self.engine.slot_exhaustions(),
        }));
    }

    /// The library CUE's telemetry, its meter moved by `dt` seconds. Its
    /// maximum restarts when another track is pre-listened; a stop keeps it
    /// on show until then.
    fn library_telemetry(&mut self, dt: f64) -> Option<LibraryCueTelemetry> {
        let input = self.engine.take_library_cue_meter_input();
        let position = self.engine.library_cue_position();
        if let Some((track, _)) = position
            && self.library_metered.replace(track) != Some(track)
        {
            self.library_meter.reset_max();
        }
        let meter = self
            .library_meter
            .update(input, dt, &self.state.config.meter);
        position.map(|(track, position_secs)| LibraryCueTelemetry {
            track,
            position_secs,
            meter,
        })
    }

    /// Logs the counters that grew since the last tick, at most once per
    /// window each (audit A8).
    fn report_counters(
        &mut self,
        buses: &[BusStatus],
        players: &[(PlayerId, PlayerTelemetry)],
        now: Instant,
    ) {
        self.bus_watches
            .retain(|key, _| buses.iter().any(|b| b.key == *key));
        for b in buses {
            if !self.bus_watches.contains_key(&b.key) {
                self.bus_watches
                    .insert(b.key.clone(), std::array::from_fn(|_| Watch::default()));
            }
            let Some(watches) = self.bus_watches.get_mut(&b.key) else {
                continue;
            };
            for (counter, watch) in BUS_COUNTERS.iter().zip(watches.iter_mut()) {
                if let Some(increase) = watch.observe(counter.value(&b.counters), now) {
                    counter.log(&b.key, increase);
                }
            }
        }
        self.underrun_watches
            .retain(|id, _| players.iter().any(|(p, _)| p == id));
        for (id, t) in players {
            let watch = self.underrun_watches.entry(*id).or_default();
            if let Some(Increase { new, total }) = watch.observe(t.underruns, now) {
                tracing::warn!(player = ?id, new, total, "source underruns: decoding did not keep up");
            }
        }
    }

    /// How long the conductor sleeps between ticks: `tuning.conductor_tick_ms`,
    /// read again before every sleep (live settings spec §7).
    pub fn tick_period(&self) -> Duration {
        Duration::from_secs_f64(self.state.config.tuning.conductor_tick_ms.max(1.0) / 1000.0)
    }

    /// Runs the conductor on its own thread, ticking every `tick_period`.
    pub fn spawn(mut self, mut handle: ConductorHandle) -> std::io::Result<ConductorHandle> {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = std::thread::Builder::new()
            .name("fp-conductor".to_owned())
            .spawn(move || {
                while !flag.load(Ordering::Acquire) {
                    let started = Instant::now();
                    self.tick(started);
                    if let Some(rest) = self.tick_period().checked_sub(started.elapsed()) {
                        std::thread::sleep(rest);
                    }
                }
            })?;
        handle.stop = Some(stop);
        handle.thread = Some(thread);
        Ok(handle)
    }
}

#[cfg(test)]
mod tests {
    use super::command_summary;
    use fp_model::Command;
    use std::path::PathBuf;

    #[test]
    fn a_dropped_command_is_logged_briefly() {
        let paths = (0..10_000)
            .map(|n| PathBuf::from(format!("/m/{n}.flac")))
            .collect();
        let command = Command::InsertPaths {
            playlist: fp_model::PlaylistId(1),
            index: 0,
            paths,
        };
        let summary = command_summary(&command);
        assert!(summary.starts_with("InsertPaths"), "{summary}");
        assert!(summary.chars().count() <= 121, "{} chars", summary.len());
    }
}
