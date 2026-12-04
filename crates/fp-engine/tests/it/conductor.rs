#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! The conductor wires the model rules to the engine end to end.

use crate::support;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use fp_backends::{AudioBackend, NullBackend, OfflineBackend, OfflineDevice};
use fp_engine::conductor::{Conductor, ConductorHandle};
use fp_engine::engine::{Engine, EngineSettings};
use fp_model::{
    AppState, Command, Config, EntryId, FileState, Holder, ModelError, PlayMode, PlayerId,
    Transport,
};
use support::tagged_opener;

const BLOCK: usize = 480;
const TRACK_FRAMES: u64 = 48_000;

fn model(players: usize, tracks: u64) -> AppState {
    let mut config = Config::default();
    config.players.count = players;
    config.outputs.backend = Some("offline".into());
    config.outputs.buffer_frames = BLOCK as u32;
    // The tests render far faster than real time, and a worker may get
    // little CPU (parallel tests): a source is ready only once its whole
    // track is decoded, so a render never outruns it into an underrun.
    config.tuning.ready_threshold_ms = TRACK_FRAMES as f64 / 48.0;
    let mut state = AppState::new(config, "Main");
    let playlist = state.playlists.first_id().unwrap();
    let paths = (1..=tracks)
        .map(|n| PathBuf::from(format!("track{n}")))
        .collect();
    fp_model::apply(
        &mut state,
        Command::InsertPaths {
            playlist,
            index: 0,
            paths,
        },
    )
    .unwrap();
    for track_id in state.library.ids() {
        let t = state.library.get_mut(track_id).unwrap();
        t.duration_secs = TRACK_FRAMES as f64 / 48_000.0;
    }
    state
}

/// Ticks until every source has been filled by its worker, instead of
/// sleeping a fixed time.
fn settle(conductor: &mut Conductor, now: Instant) {
    conductor.tick(now);
    keep_up(conductor, now);
}

/// Before a block is rendered: waits, ticking, until no source waits for its
/// worker, so the render (far faster than real time) never reaches a source
/// the worker has not filled yet. The deadline only bounds a hang: going on
/// unsettled would test something else, so it fails. The tests that use it
/// check gapless continuity, not how early a preload is asked for: a preload
/// asked for too late would still pass here.
fn keep_up(conductor: &mut Conductor, now: Instant) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while conductor.engine().unsettled_sources() > 0 {
        assert!(Instant::now() < deadline, "the sources never settled");
        std::thread::sleep(Duration::from_millis(1));
        conductor.tick(now);
    }
}

fn offline_conductor(state: AppState) -> (Conductor, ConductorHandle, OfflineDevice, Instant) {
    let backend = OfflineBackend::new();
    let device = backend.add_device("main", 2);
    let settings = EngineSettings::from_config(&state.config);
    let backends: Vec<Arc<dyn AudioBackend>> = vec![Arc::new(backend)];
    let engine = Engine::new(backends, settings, tagged_opener(TRACK_FRAMES));
    let now = Instant::now();
    let (conductor, handle) = Conductor::new(state, Vec::new(), engine, now);
    (conductor, handle, device, now)
}

fn entries(state: &AppState) -> Vec<EntryId> {
    let p = state.playlists.first_id().unwrap();
    state
        .playlists
        .get(p)
        .unwrap()
        .entries
        .iter()
        .map(|e| e.id)
        .collect()
}

#[test]
fn continuous_playback_chains_tracks_in_the_model_and_on_air() {
    let (mut conductor, handle, device, mut now) = offline_conductor(model(1, 3));
    let e = entries(conductor.state());
    let p = conductor.state().players[0].id;
    assert!(handle.send(Command::Play(p)));
    settle(&mut conductor, now);
    let mut heard = Vec::new();
    for _ in 0..150 {
        conductor.tick(now);
        keep_up(&mut conductor, now);
        heard.extend(device.render(BLOCK).unwrap().chunks(2).map(|f| f[0]));
        now += Duration::from_millis(10);
    }
    let model = handle.model.load();
    let player = model.player(p).unwrap();
    assert_eq!(
        player.current,
        Some(e[1]),
        "the second track is on air after the first ended"
    );
    assert!(model.playlists.entry(e[0]).unwrap().is_played_by(p));
    assert!(heard.iter().any(|v| (*v as u64) / 100_000 == 2));
    assert!(handle.telemetry.load().model_version > 0);
}

#[test]
fn refused_commands_are_reported_to_the_ui() {
    let (mut conductor, handle, _device, now) = offline_conductor(model(1, 2));
    let p = conductor.state().players[0].id;
    handle.send(Command::SetMode(p, PlayMode::Single));
    handle.send(Command::ToggleStopAfterCurrent(p));
    conductor.tick(now);
    assert_eq!(
        handle.rejected.try_recv(),
        Ok(ModelError::StopAfterInSingle)
    );
}

#[test]
fn the_spawned_conductor_runs_in_real_time_on_the_null_backend() {
    let mut state = model(1, 2);
    state.config.outputs.backend = Some("null".into());
    let settings = EngineSettings::from_config(&state.config);
    let engine = Engine::new(
        vec![Arc::new(NullBackend)],
        settings,
        tagged_opener(TRACK_FRAMES),
    );
    let (conductor, handle) = Conductor::new(state, Vec::new(), engine, Instant::now());
    let p = conductor.state().players[0].id;
    let handle = conductor.spawn(handle).unwrap();
    handle.send(Command::Play(p));
    // Poll with a generous deadline instead of a fixed sleep (slow CI runners).
    let deadline = Instant::now() + Duration::from_secs(10);
    let position = loop {
        let t = handle.telemetry.load();
        let position = t
            .players
            .iter()
            .find(|(id, _)| *id == p)
            .and_then(|(_, t)| t.position_secs);
        if position.is_some_and(|pos| pos > 0.1) || Instant::now() > deadline {
            break position;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(
        position.is_some_and(|pos| pos > 0.1),
        "position {position:?}"
    );
    drop(handle);
}

#[test]
fn a_flooded_command_queue_refuses_instead_of_blocking() {
    let (conductor, handle, _device, _now) = offline_conductor(model(1, 2));
    let p = conductor.state().players[0].id;
    let started = Instant::now();
    let accepted = (0..5_000)
        .filter(|_| handle.send(Command::SetVolume(p, 0.5)))
        .count();
    assert!(accepted < 5_000, "the queue is bounded");
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "sending never blocks the UI"
    );
}

/// A refused command comes back whole, so its sender can queue it again
/// without having cloned it first.
#[test]
fn a_full_queue_gives_the_command_back() {
    let (conductor, handle, _device, _now) = offline_conductor(model(1, 2));
    let p = conductor.state().players[0].id;
    while handle.send(Command::SetVolume(p, 0.5)) {}
    let paths = vec![std::path::PathBuf::from("/m/a.wav"); 3];
    let command = Command::AddToLibrary {
        paths: paths.clone(),
        category: None,
    };
    match handle.offer(command) {
        Err(Command::AddToLibrary { paths: back, .. }) => assert_eq!(back, paths),
        other => panic!("expected the command back, got {other:?}"),
    }
}

#[test]
fn test_tones_requested_through_the_handle_play_on_their_route() {
    let (mut conductor, handle, device, now) = offline_conductor(model(1, 1));
    let route = fp_model::Route {
        backend: "offline".into(),
        device: "main".into(),
        first_channel: 0,
    };
    assert!(handle.test_tone(route, 1_000.0));
    conductor.tick(now);
    let out = device.render(BLOCK).unwrap();
    assert!(out.iter().any(|v| *v != 0.0));
}

/// xorshift, deterministic across runs.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn stress(simulated_secs: u64) {
    // Sources start half-decoded here, as in the product, so a slow worker's
    // underruns mix with the random commands (the other tests start them
    // whole).
    let mut state = model(8, 30);
    state.config.tuning.ready_threshold_ms = fp_model::Config::default().tuning.ready_threshold_ms;
    let (mut conductor, handle, device, mut now) = offline_conductor(state);
    let players: Vec<PlayerId> = conductor.state().players.iter().map(|p| p.id).collect();
    let e = entries(conductor.state());
    let mut rng = Rng(0x5eed);
    let mut last_move: HashMap<PlayerId, (f64, u64, Instant)> = HashMap::new();
    let mut history: HashMap<PlayerId, Vec<(u64, String)>> = HashMap::new();
    let mut fading_since: HashMap<PlayerId, (u64, Instant)> = HashMap::new();
    let blocks = simulated_secs * 100;
    for block in 0..blocks {
        if block % 25 == 0 {
            let p = players[rng.below(players.len())];
            let command = match rng.below(10) {
                0..=2 => Command::Play(p),
                3 => Command::Pause(p),
                4 => Command::Stop(p),
                5 => Command::FadeStop(p),
                6 => Command::SetNext(p, e[rng.below(e.len())]),
                7 => Command::SetMode(
                    p,
                    if rng.below(2) == 0 {
                        PlayMode::Single
                    } else {
                        PlayMode::Continuous
                    },
                ),
                8 => Command::Seek(p, rng.below(900) as f64 / 1000.0),
                _ => Command::SetVolume(p, rng.below(100) as f32 / 100.0),
            };
            history
                .entry(p)
                .or_default()
                .push((block, format!("{command:?}")));
            handle.send(command);
        }
        conductor.tick(now);
        device.render(BLOCK).unwrap();
        now += Duration::from_millis(10);
        if block % 4 == 0 {
            std::thread::yield_now();
        }
        // A playing (not paused) player must never stand still for long, a
        // fade must never outlive a whole track, and sources must not pile up.
        let model = handle.model.load();
        let telemetry = handle.telemetry.load();
        for pl in &model.players {
            let since = fading_since.entry(pl.id).or_insert((block, Instant::now()));
            if !pl.fading {
                *since = (block, Instant::now());
            }
            assert!(
                block - since.0 < 1_000 || since.1.elapsed() < Duration::from_secs(2),
                "player {:?} has been fading for 10 simulated seconds",
                pl.id
            );
        }
        assert!(
            conductor.engine().attached_sources() <= players.len() * 8,
            "sources are piling up: {}",
            conductor.engine().attached_sources()
        );
        for (id, t) in &telemetry.players {
            let playing = model
                .player(*id)
                .is_ok_and(|p| p.transport == Transport::Playing);
            match (playing, t.position_secs) {
                (true, Some(pos)) => {
                    let entry = last_move.entry(*id).or_insert((pos, block, Instant::now()));
                    if (pos - entry.0).abs() > f64::EPSILON {
                        *entry = (pos, block, Instant::now());
                    }
                    // Simulated time runs far faster than the (real-time)
                    // worker threads, so "stuck" also requires real time to pass.
                    let stuck =
                        block - entry.1 >= 500 && entry.2.elapsed() > Duration::from_secs(2);
                    if stuck {
                        let h = history
                            .get(id)
                            .map(|v| v[v.len().saturating_sub(8)..].to_vec());
                        let pl = model.player(*id).unwrap();
                        panic!(
                            "ENGINE {} || player {id:?} stuck at {pos} since block {}; now {block}; state {:?} cur {:?} next {:?} fading {}; history {h:#?}",
                            conductor.engine().describe_player(*id),
                            entry.1,
                            pl.transport,
                            pl.current,
                            pl.next,
                            pl.fading
                        );
                    }
                }
                _ => {
                    last_move.remove(id);
                }
            }
        }
    }
    let telemetry = handle.telemetry.load();
    assert_eq!(telemetry.dropped_commands, 0);
    assert_eq!(
        telemetry.slot_exhaustions, 0,
        "mixer slots must never run out"
    );
    let model = handle.model.load();
    assert!(
        model.library.iter().all(|t| t.file_state == FileState::Ok),
        "every test file is valid: none may end up marked unreadable"
    );
}

#[test]
fn eight_players_survive_ten_simulated_minutes_of_random_commands() {
    stress(600);
}

/// The spec's long soak (spec §11): run with `cargo test -- --ignored`.
#[test]
#[ignore = "long soak: 6 simulated hours"]
fn eight_players_survive_six_simulated_hours_of_random_commands() {
    stress(6 * 3600);
}

#[test]
fn firing_an_exclusive_cart_stops_the_others_on_air() {
    let mut state = model(1, 0);
    let page = state.cartwall.pages[0].id;
    for index in 0..2 {
        fp_model::apply(
            &mut state,
            Command::AssignCartFile {
                page,
                index,
                path: PathBuf::from(format!("track{}", index + 1)),
            },
        )
        .unwrap();
    }
    let edit = fp_model::CartEdit {
        name: "Exclusive".into(),
        kind: fp_model::CartKind::Jingle,
        looped: false,
        exclusive: true,
        color: None,
    };
    fp_model::apply(
        &mut state,
        Command::SetCart {
            page,
            index: 1,
            edit,
        },
    )
    .unwrap();
    let (a, b) = (
        state.cartwall.pages[0].carts[0].id,
        state.cartwall.pages[0].carts[1].id,
    );
    let (mut conductor, handle, device, mut now) = offline_conductor(state);
    let mut run = |conductor: &mut Conductor, blocks: usize| {
        for _ in 0..blocks {
            conductor.tick(now);
            device.render(BLOCK).unwrap();
            now += Duration::from_millis(10);
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    handle.send(Command::FireCart(a));
    run(&mut conductor, 20);
    let on_air: Vec<_> = handle
        .telemetry
        .load()
        .carts
        .iter()
        .map(|(c, _)| *c)
        .collect();
    assert_eq!(on_air, vec![a]);
    handle.send(Command::FireCart(b));
    run(&mut conductor, 20);
    let on_air: Vec<_> = handle
        .telemetry
        .load()
        .carts
        .iter()
        .map(|(c, _)| *c)
        .collect();
    assert_eq!(on_air, vec![b]);
    assert_eq!(conductor.state().cartwall.playing.len(), 1);
}

#[test]
fn the_meter_follows_a_playing_source_and_falls_after_stop() {
    let (mut conductor, handle, device, mut now) = offline_conductor(model(1, 3));
    let p = conductor.state().players[0].id;
    let reading = |handle: &ConductorHandle| {
        handle
            .telemetry
            .load()
            .players
            .iter()
            .find(|(id, _)| *id == p)
            .map(|(_, t)| t.meter)
            .unwrap()
    };
    assert!(handle.send(Command::Play(p)));
    settle(&mut conductor, now);
    for _ in 0..20 {
        conductor.tick(now);
        device.render(BLOCK);
        now += Duration::from_millis(10);
    }
    let playing = reading(&handle);
    assert!(playing.level_db[0] > -60.0, "{playing:?}");
    assert!(handle.send(Command::Stop(p)));
    for _ in 0..30 {
        conductor.tick(now);
        device.render(BLOCK);
        now += Duration::from_millis(10);
    }
    let stopped = reading(&handle);
    assert!(
        stopped.level_db[0] < playing.level_db[0] - 3.0,
        "falls at the ballistics' rate: {stopped:?}"
    );
    assert!(stopped.level_db[0] > -120.0, "not cut to silence at once");
}

/// A VU reads the sampled signal: true peak stays off under it (meters
/// spec M3).
#[test]
fn true_peak_is_off_for_a_meter_type_that_does_not_read_peaks() {
    let (mut conductor, handle, _device, now) = offline_conductor(model(1, 1));
    let mut config = conductor.state().config.clone();
    config.meter.true_peak = true;
    config.meter.ballistics = fp_model::MeterBallistics::Vu;
    assert!(handle.send(Command::UpdateConfig(Box::new(config))));
    conductor.tick(now);
    assert!(!conductor.engine().true_peak());
}

#[test]
fn true_peak_can_be_switched_while_playing() {
    let (mut conductor, handle, _device, now) = offline_conductor(model(1, 1));
    let p = conductor.state().players[0].id;
    assert!(handle.send(Command::Play(p)));
    conductor.tick(now);
    assert!(!conductor.engine().true_peak());
    let mut config = conductor.state().config.clone();
    config.meter.true_peak = true;
    assert!(handle.send(Command::UpdateConfig(Box::new(config))));
    conductor.tick(now);
    assert!(conductor.engine().true_peak());
}

#[test]
fn a_programme_meter_preset_reaches_the_buses_while_playing() {
    let (mut conductor, handle, _device, now) = offline_conductor(model(1, 1));
    let p = conductor.state().players[0].id;
    assert!(handle.send(Command::Play(p)));
    conductor.tick(now);
    let mut config = conductor.state().config.clone();
    config.meter.ballistics = fp_model::MeterBallistics::EbuPpm;
    assert!(handle.send(Command::UpdateConfig(Box::new(config.clone()))));
    conductor.tick(now);
    assert_eq!(
        conductor.engine().meter_integration(),
        fp_engine::meter::mixer_integration(&config.meter)
    );
    assert!(conductor.engine().meter_integration().0 > 0.0);
}

/// Plays the first entry of player 0 for 200 ms, stops it and lets the bar
/// fall for 500 ms. Returns the meter while playing and after the fall.
fn play_then_stop(
    conductor: &mut Conductor,
    handle: &ConductorHandle,
    device: &OfflineDevice,
    now: &mut Instant,
) -> (
    fp_engine::meter::MeterReading,
    fp_engine::meter::MeterReading,
) {
    let p = conductor.state().players[0].id;
    let reading = |handle: &ConductorHandle| {
        handle
            .telemetry
            .load()
            .players
            .iter()
            .find(|(id, _)| *id == p)
            .map(|(_, t)| t.meter)
            .unwrap()
    };
    assert!(handle.send(Command::Play(p)));
    settle(conductor, *now);
    for _ in 0..20 {
        conductor.tick(*now);
        device.render(BLOCK);
        *now += Duration::from_millis(10);
    }
    let playing = reading(handle);
    assert!(handle.send(Command::Stop(p)));
    for _ in 0..50 {
        conductor.tick(*now);
        *now += Duration::from_millis(10);
    }
    (playing, reading(handle))
}

fn meter_of(handle: &ConductorHandle, p: PlayerId) -> fp_engine::meter::MeterReading {
    handle
        .telemetry
        .load()
        .players
        .iter()
        .find(|(id, _)| *id == p)
        .map(|(_, t)| t.meter)
        .unwrap()
}

#[test]
fn the_meter_maximum_outlasts_a_stop_and_restarts_with_the_next_entry() {
    let (mut conductor, handle, device, mut now) = offline_conductor(model(1, 3));
    let p = conductor.state().players[0].id;
    let (playing, stopped) = play_then_stop(&mut conductor, &handle, &device, &mut now);
    assert!(playing.max_db > -60.0, "{playing:?}");
    // The last block still counts after the stop; nothing clears it.
    assert!(stopped.max_db >= playing.max_db, "kept after the stop");
    assert!(stopped.level_db[0] < stopped.max_db - 3.0, "{stopped:?}");
    assert!(handle.send(Command::Play(p)));
    conductor.tick(now);
    let restarted = meter_of(&handle, p);
    assert!(
        restarted.max_db < stopped.max_db - 3.0,
        "a new entry restarts it: {restarted:?}"
    );
}

#[test]
fn the_meter_maximum_restarts_when_the_same_entry_plays_again() {
    let (mut conductor, handle, device, mut now) = offline_conductor(model(1, 1));
    let p = conductor.state().players[0].id;
    let (_, stopped) = play_then_stop(&mut conductor, &handle, &device, &mut now);
    let first = conductor.state().playlists.iter().next().unwrap().entries[0].id;
    assert!(handle.send(Command::Play(p)));
    conductor.tick(now);
    assert_eq!(
        conductor.state().players[0].current,
        Some(first),
        "the same entry"
    );
    let restarted = meter_of(&handle, p);
    assert!(
        restarted.max_db < stopped.max_db - 3.0,
        "playing it again restarts it: {restarted:?}"
    );
}

#[test]
fn the_meter_maximum_restarts_when_the_entry_restarts_within_one_tick() {
    let (mut conductor, handle, device, mut now) = offline_conductor(model(1, 1));
    let p = conductor.state().players[0].id;
    let (_, stopped) = play_then_stop(&mut conductor, &handle, &device, &mut now);
    // Play, then Stop and Play again before the conductor meters once more.
    assert!(handle.send(Command::Play(p)));
    settle(&mut conductor, now);
    for _ in 0..20 {
        conductor.tick(now);
        device.render(BLOCK);
        now += Duration::from_millis(10);
    }
    conductor.tick(now); // meters the last block
    let playing = meter_of(&handle, p);
    assert!(handle.send(Command::Stop(p)));
    assert!(handle.send(Command::Play(p)));
    conductor.tick(now);
    let restarted = meter_of(&handle, p);
    assert!(playing.max_db > -60.0 && stopped.max_db > -60.0);
    assert!(
        restarted.max_db < playing.max_db - 3.0,
        "a new start restarts it: {restarted:?}"
    );
}

#[test]
fn the_meter_maximum_restarts_on_request() {
    let (mut conductor, handle, device, mut now) = offline_conductor(model(1, 3));
    let p = conductor.state().players[0].id;
    let (_, stopped) = play_then_stop(&mut conductor, &handle, &device, &mut now);
    assert!(handle.reset_meter_max(p));
    conductor.tick(now);
    let restarted = meter_of(&handle, p);
    assert!(restarted.max_db < stopped.max_db - 3.0, "{restarted:?}");
}

#[test]
fn a_repeating_entry_restarts_gaplessly_until_repeat_is_turned_off() {
    let (mut conductor, handle, device, mut now) = offline_conductor(model(1, 3));
    let e = entries(conductor.state());
    let p = conductor.state().players[0].id;
    assert!(handle.send(Command::ToggleEntryRepeat(e[0])));
    assert!(handle.send(Command::Play(p)));
    settle(&mut conductor, now);
    let mut heard: Vec<f32> = Vec::new();
    let run = |conductor: &mut Conductor, heard: &mut Vec<f32>, now: &mut Instant, ticks| {
        for _ in 0..ticks {
            conductor.tick(*now);
            keep_up(conductor, *now);
            heard.extend(device.render(BLOCK).unwrap().chunks(2).map(|f| f[0]));
            *now += Duration::from_millis(10);
        }
    };
    run(&mut conductor, &mut heard, &mut now, 350);
    // Every pass starts exactly one track length after the one before (no
    // gap, sample-accurate). In between, every sample continues the one
    // before it, except for the engine's short de-click ramp at the end of
    // each pass (as at any hard cut at cue-out).
    let first = heard.iter().position(|v| *v == 100_000.0).unwrap();
    let len = TRACK_FRAMES as usize;
    let ramp = 480;
    let passes = (heard.len() - first) / len;
    assert!(passes >= 3, "{passes} passes");
    for k in 0..passes {
        let start = first + k * len;
        assert_eq!(heard[start], 100_000.0, "pass {k} starts on its boundary");
        for i in start + 1..start + len - ramp {
            assert_eq!(heard[i] as u64, heard[i - 1] as u64 + 1, "a jump at {i}");
        }
    }
    let model = handle.model.load();
    let player = model.player(p).unwrap();
    assert_eq!(player.current, Some(e[0]));
    assert!(!model.playlists.entry(e[0]).unwrap().is_played_by(p));
    // Repeat off: the next boundary moves on.
    assert!(handle.send(Command::ToggleEntryRepeat(e[0])));
    heard.clear();
    run(&mut conductor, &mut heard, &mut now, 150);
    assert!(heard.iter().any(|v| (*v as u64) / 100_000 == 2));
    assert_eq!(handle.model.load().player(p).unwrap().current, Some(e[1]));
}

#[test]
fn next_pressed_just_after_a_repeat_boundary_keeps_the_model_on_the_next_track() {
    let (mut conductor, handle, device, mut now) = offline_conductor(model(1, 3));
    let e = entries(conductor.state());
    let p = conductor.state().players[0].id;
    assert!(handle.send(Command::ToggleEntryRepeat(e[0])));
    assert!(handle.send(Command::Play(p)));
    settle(&mut conductor, now);
    // Play almost to the end of the first pass.
    let mut heard = 0usize;
    while heard + BLOCK < TRACK_FRAMES as usize - BLOCK {
        conductor.tick(now);
        keep_up(&mut conductor, now);
        device.render(BLOCK).unwrap();
        heard += BLOCK;
        now += Duration::from_millis(10);
    }
    conductor.tick(now);
    // The mixer crosses the boundary before the conductor looks again...
    for _ in 0..3 {
        device.render(BLOCK).unwrap();
    }
    // ...and Next arrives in the same tick as the restart.
    assert!(handle.send(Command::Play(p)));
    now += Duration::from_millis(30);
    for _ in 0..20 {
        conductor.tick(now);
        keep_up(&mut conductor, now);
        device.render(BLOCK).unwrap();
        now += Duration::from_millis(10);
    }
    let model = handle.model.load();
    let player = model.player(p).unwrap();
    assert_eq!(
        player.current,
        Some(e[1]),
        "the model stays on the track Next chose"
    );
    assert_eq!(player.history, vec![e[0]]);
}

#[test]
fn the_entry_on_air_set_as_next_plays_once_more_gaplessly_and_then_moves_on() {
    let (mut conductor, handle, device, mut now) = offline_conductor(model(1, 3));
    let e = entries(conductor.state());
    let p = conductor.state().players[0].id;
    assert!(handle.send(Command::Play(p)));
    settle(&mut conductor, now);
    assert!(handle.send(Command::SetNext(p, e[0])));
    let mut heard: Vec<f32> = Vec::new();
    for _ in 0..299 {
        conductor.tick(now);
        keep_up(&mut conductor, now);
        heard.extend(device.render(BLOCK).unwrap().chunks(2).map(|f| f[0]));
        now += Duration::from_millis(10);
    }
    // Pass 1 and pass 2 of track 1 are back to back, then track 2 follows,
    // and track 1 never returns.
    let first = heard.iter().position(|v| *v == 100_000.0).unwrap();
    let len = TRACK_FRAMES as usize;
    assert_eq!(
        heard[first + len],
        100_000.0,
        "the second pass starts on the boundary"
    );
    let after = first + 2 * len;
    assert!(
        heard
            .get(after + 100)
            .is_some_and(|v| (*v as u64) / 100_000 == 2),
        "then track 2"
    );
    // Track 2 plays on up to its closing de-click ramp, whose scaled samples
    // can fall under 200_000.
    assert!(
        !heard[after..after + len - 480]
            .iter()
            .any(|v| (*v as u64) / 100_000 == 1),
        "it acted once"
    );
    let model = handle.model.load();
    let player = model.player(p).unwrap();
    assert_eq!(player.current, Some(e[1]));
    assert!(model.playlists.entry(e[0]).unwrap().is_played_by(p));
    // One record for the replay, one when the entry is left for track 2.
    assert_eq!(player.history, vec![e[0], e[0]]);
}

#[test]
fn in_single_mode_the_self_next_stops_the_player_and_play_starts_the_entry_again() {
    let (mut conductor, handle, device, mut now) = offline_conductor(model(1, 3));
    let e = entries(conductor.state());
    let p = conductor.state().players[0].id;
    assert!(handle.send(Command::SetMode(p, PlayMode::Single)));
    assert!(handle.send(Command::Play(p)));
    settle(&mut conductor, now);
    assert!(handle.send(Command::SetNext(p, e[0])));
    for _ in 0..250 {
        conductor.tick(now);
        keep_up(&mut conductor, now);
        device.render(BLOCK).unwrap();
        now += Duration::from_millis(10);
    }
    let player = handle.model.load().player(p).unwrap().clone();
    assert_eq!(
        (player.transport, player.next),
        (Transport::Stopped, Some(e[0]))
    );
    assert!(handle.send(Command::Play(p)));
    settle(&mut conductor, now);
    assert_eq!(handle.model.load().player(p).unwrap().current, Some(e[0]));
}

#[test]
fn in_single_mode_stop_after_current_ends_a_repeat_at_the_end_of_the_pass() {
    let (mut conductor, handle, device, mut now) = offline_conductor(model(1, 3));
    let e = entries(conductor.state());
    let p = conductor.state().players[0].id;
    assert!(handle.send(Command::SetMode(p, PlayMode::Single)));
    assert!(handle.send(Command::ToggleEntryRepeat(e[0])));
    assert!(handle.send(Command::Play(p)));
    settle(&mut conductor, now);
    assert!(handle.send(Command::ToggleStopAfterCurrent(p)));
    for _ in 0..250 {
        conductor.tick(now);
        keep_up(&mut conductor, now);
        device.render(BLOCK).unwrap();
        now += Duration::from_millis(10);
    }
    let player = handle.model.load().player(p).unwrap().clone();
    assert_eq!(player.transport, Transport::Stopped);
    assert!(!player.stop_after_current);
}

#[test]
fn play_just_after_a_replay_boundary_keeps_the_model_consistent() {
    // Same shape as the repeat variant, with a self-next: the Play that
    // arrives in the tick of the restart wins, and the entry is not recorded
    // twice.
    let (mut conductor, handle, device, mut now) = offline_conductor(model(1, 3));
    let e = entries(conductor.state());
    let p = conductor.state().players[0].id;
    assert!(handle.send(Command::Play(p)));
    settle(&mut conductor, now);
    assert!(handle.send(Command::SetNext(p, e[0])));
    let mut heard = 0usize;
    while heard + BLOCK < TRACK_FRAMES as usize - BLOCK {
        conductor.tick(now);
        keep_up(&mut conductor, now);
        device.render(BLOCK).unwrap();
        heard += BLOCK;
        now += Duration::from_millis(10);
    }
    conductor.tick(now);
    for _ in 0..3 {
        device.render(BLOCK).unwrap();
    }
    assert!(handle.send(Command::Play(p)));
    now += Duration::from_millis(30);
    for _ in 0..20 {
        conductor.tick(now);
        keep_up(&mut conductor, now);
        device.render(BLOCK).unwrap();
        now += Duration::from_millis(10);
    }
    let model = handle.model.load();
    let player = model.player(p).unwrap();
    assert!(
        matches!(player.current, Some(c) if c == e[0] || c == e[1]),
        "{player:?}"
    );
    assert!(
        player.history.iter().filter(|h| **h == e[0]).count() <= 1,
        "{player:?}"
    );
}

#[test]
fn the_model_learns_where_each_holder_plays() {
    let (mut conductor, _handle, _device, now) = offline_conductor(model(1, 1));
    let p = conductor.state().players[0].id;
    conductor.tick(now);
    let live = &conductor.state().live;
    assert_eq!(live.audio_system_in_use.as_deref(), Some("offline"));
    assert_eq!(
        live.placement
            .get(&Holder::PlayerMain(p))
            .map(|d| d.device.as_str()),
        Some("main")
    );
    assert!(fp_model::pending(conductor.state()).is_empty());
}

#[test]
fn the_conductor_follows_a_new_tick_period() {
    let (mut conductor, handle, _device, now) = offline_conductor(model(1, 1));
    assert_eq!(conductor.tick_period(), Duration::from_millis(5));
    let mut config = conductor.state().config.clone();
    config.tuning.conductor_tick_ms = 20.0;
    handle.send(Command::UpdateConfig(Box::new(config)));
    conductor.tick(now);
    assert_eq!(conductor.tick_period(), Duration::from_millis(20));
}

#[test]
fn a_rate_change_waits_for_the_playing_player_and_applies_after_its_stop() {
    let (mut conductor, handle, device, mut now) = offline_conductor(model(1, 3));
    let p = conductor.state().players[0].id;
    conductor.tick(now);
    assert!(handle.send(Command::Play(p)));
    settle(&mut conductor, now);
    let mut config = conductor.state().config.clone();
    config.outputs.sample_rate = 44_100;
    assert!(handle.send(Command::UpdateConfig(Box::new(config))));
    for _ in 0..5 {
        conductor.tick(now);
        let _ = device.render(BLOCK);
        now += Duration::from_millis(10);
    }
    assert_eq!(device.config().unwrap().sample_rate, 48_000, "P1 is on air");
    assert!(!fp_model::pending(conductor.state()).is_empty());
    assert!(handle.send(Command::Stop(p)));
    for _ in 0..10 {
        conductor.tick(now);
        let _ = device.render(BLOCK);
        now += Duration::from_millis(10);
    }
    assert_eq!(device.config().unwrap().sample_rate, 44_100);
    assert!(fp_model::pending(conductor.state()).is_empty());
}

/// PL32: the conductor wakes the interface when it publishes a new model
/// (a command from anywhere: the remote API, MIDI), and only then, so an
/// idle interface need not poll.
#[test]
fn a_new_model_wakes_the_interface() {
    let (mut conductor, handle, _device, now) = offline_conductor(model(1, 3));
    let woken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = woken.clone();
    handle.set_waker(Box::new(move || {
        count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }));
    conductor.tick(now);
    let idle = woken.load(std::sync::atomic::Ordering::Relaxed);
    conductor.tick(now);
    assert_eq!(
        woken.load(std::sync::atomic::Ordering::Relaxed),
        idle,
        "no change, no wake"
    );
    let p = conductor.state().players[0].id;
    assert!(handle.send(Command::SetVolume(p, 0.5)));
    conductor.tick(now);
    assert!(woken.load(std::sync::atomic::Ordering::Relaxed) > idle);
}

/// PL32: a refused command wakes the interface too: it shows the reason.
#[test]
fn a_refused_command_wakes_the_interface() {
    let (mut conductor, handle, _device, now) = offline_conductor(model(1, 3));
    conductor.tick(now);
    let woken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = woken.clone();
    handle.set_waker(Box::new(move || {
        count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }));
    assert!(handle.send(Command::Play(fp_model::PlayerId(9999))));
    conductor.tick(now);
    assert!(handle.rejected.try_recv().is_ok(), "refused");
    assert_eq!(woken.load(std::sync::atomic::Ordering::Relaxed), 1);
}

/// Library plan 4: a conductor whose library CUE plays on `main`.
fn library_conductor() -> (Conductor, ConductorHandle, OfflineDevice, Instant) {
    let mut state = model(1, 1);
    state.config.outputs.library.cue = Some(fp_model::Route {
        backend: "offline".into(),
        device: "main".into(),
        first_channel: 0,
    });
    offline_conductor(state)
}

fn library_preview(n: u64, from_secs: f64) -> fp_model::EngineAction {
    fp_model::EngineAction::StartLibraryCue {
        request: fp_model::LibraryCueRequest {
            track: fp_model::TrackId(n),
            path: PathBuf::from(format!("track{n}")),
            from_secs,
            format: None,
            normalization: fp_model::Normalization::default(),
            volume: 1.0,
        },
        paused: false,
    }
}

fn library_telemetry(
    handle: &ConductorHandle,
) -> Option<fp_engine::conductor::LibraryCueTelemetry> {
    handle.telemetry.load().library_cue
}

/// Plays `blocks` blocks, ticking before each.
fn play_blocks(
    conductor: &mut Conductor,
    device: &OfflineDevice,
    now: &mut Instant,
    blocks: usize,
) {
    for _ in 0..blocks {
        conductor.tick(*now);
        device.render(BLOCK);
        *now += Duration::from_millis(10);
    }
}

#[test]
fn the_telemetry_carries_the_library_preview_and_its_meter() {
    let (mut conductor, handle, device, mut now) = library_conductor();
    assert_eq!(library_telemetry(&handle), None);
    conductor.execute(library_preview(1, 0.2), now);
    settle(&mut conductor, now);
    play_blocks(&mut conductor, &device, &mut now, 20);
    let t = library_telemetry(&handle).unwrap();
    assert_eq!(t.track, fp_model::TrackId(1));
    assert!(t.position_secs >= 0.2, "{t:?}");
    assert!(
        t.meter.level_db[0] > -60.0 && t.meter.level_db[1] > -60.0,
        "{t:?}"
    );
    conductor.execute(fp_model::EngineAction::StopLibraryCue, now);
    play_blocks(&mut conductor, &device, &mut now, 10);
    assert_eq!(library_telemetry(&handle), None);
}

/// The library CUE's maximum after 20 blocks of track 1 at `volume`.
fn library_max_at(volume: f32) -> f32 {
    let (mut conductor, handle, device, mut now) = library_conductor();
    let fp_model::EngineAction::StartLibraryCue {
        mut request,
        paused,
    } = library_preview(1, 0.0)
    else {
        unreachable!()
    };
    request.volume = volume;
    conductor.execute(
        fp_model::EngineAction::StartLibraryCue { request, paused },
        now,
    );
    settle(&mut conductor, now);
    play_blocks(&mut conductor, &device, &mut now, 20);
    library_telemetry(&handle).unwrap().meter.max_db
}

/// LB59: the library CUE's meter reads after its listening level.
#[test]
fn lb59_the_library_meter_reads_after_the_listening_level() {
    let full = library_max_at(1.0);
    let half = library_max_at(0.5);
    assert!(full > -60.0, "{full}");
    assert!((full - half - 6.02).abs() < 0.2, "{full} {half}");
}

/// Plays track `n` in the library CUE for 200 ms, stops it and lets 500 ms
/// pass; returns the meter while playing and after.
fn preview_then_stop(
    conductor: &mut Conductor,
    handle: &ConductorHandle,
    device: &OfflineDevice,
    now: &mut Instant,
    n: u64,
) -> (
    fp_engine::meter::MeterReading,
    fp_engine::meter::MeterReading,
) {
    conductor.execute(library_preview(n, 0.0), *now);
    settle(conductor, *now);
    play_blocks(conductor, device, now, 20);
    let playing = library_telemetry(handle).unwrap().meter;
    conductor.execute(fp_model::EngineAction::StopLibraryCue, *now);
    play_blocks(conductor, device, now, 2);
    for _ in 0..50 {
        conductor.tick(*now);
        *now += Duration::from_millis(10);
    }
    conductor.execute(
        fp_model::EngineAction::StartLibraryCue {
            request: fp_model::LibraryCueRequest {
                track: fp_model::TrackId(n),
                path: PathBuf::from(format!("track{n}")),
                from_secs: 0.0,
                format: None,
                normalization: fp_model::Normalization::default(),
                volume: 1.0,
            },
            paused: true,
        },
        *now,
    );
    conductor.tick(*now);
    let stopped = library_telemetry(handle).unwrap().meter;
    (playing, stopped)
}

#[test]
fn the_library_meter_maximum_restarts_with_a_new_track() {
    let (mut conductor, handle, device, mut now) = library_conductor();
    let (playing, held) = preview_then_stop(&mut conductor, &handle, &device, &mut now, 1);
    assert!(playing.max_db > -60.0, "{playing:?}");
    assert!(
        held.max_db >= playing.max_db,
        "the same track keeps it: {held:?}"
    );
    conductor.execute(library_preview(2, 0.0), now);
    conductor.tick(now);
    let restarted = library_telemetry(&handle).unwrap().meter;
    assert!(
        restarted.max_db < playing.max_db - 3.0,
        "a new track restarts it: {restarted:?}"
    );
}

#[test]
fn the_library_meter_maximum_restarts_on_request() {
    let (mut conductor, handle, device, mut now) = library_conductor();
    let (playing, _) = preview_then_stop(&mut conductor, &handle, &device, &mut now, 1);
    assert!(handle.reset_library_cue_meter_max());
    conductor.tick(now);
    let restarted = library_telemetry(&handle).unwrap().meter;
    assert!(restarted.max_db < playing.max_db - 3.0, "{restarted:?}");
}

/// Background work (the analysis, the folder watch) has a queue of its
/// own: however much of it waits, an operator's command is never refused.
#[test]
fn background_work_never_refuses_an_operator_command() {
    let (mut conductor, handle, _device, now) = offline_conductor(model(1, 3));
    conductor.tick(now);
    let p = handle.model.load().players[0].id;
    let mut queued = 0;
    while handle.send_background(Command::SetVolume(p, 0.5)) {
        queued += 1;
        assert!(queued < 1_000_000, "the background queue is bounded");
    }
    assert!(queued > 0);
    assert!(
        handle.send(Command::SetVolume(p, 0.25)),
        "the operator's command is taken"
    );
    conductor.tick(now);
    assert!(
        handle.send_background(Command::SetVolume(p, 0.5)),
        "drained"
    );
}

/// In one tick the operator's commands are applied before background work.
#[test]
fn operator_commands_go_before_background_work() {
    let (mut conductor, handle, _device, now) = offline_conductor(model(1, 3));
    conductor.tick(now);
    let p = handle.model.load().players[0].id;
    assert!(handle.send_background(Command::SetVolume(p, 0.5)));
    assert!(handle.send(Command::SetVolume(p, 0.25)));
    conductor.tick(now);
    let volume = handle.model.load().player(p).unwrap().volume;
    assert_eq!(volume, 0.5, "the background command came second");
}

#[test]
fn every_tick_sets_the_wall_clock() {
    let (mut conductor, _handle, _device, now) = offline_conductor(model(1, 1));
    let before = fp_model::WallTime::now();
    conductor.tick(now);
    let after = fp_model::WallTime::now();
    let wall = conductor.state().wall_now;
    assert!(
        before <= wall && wall <= after,
        "{before:?} <= {wall:?} <= {after:?}"
    );
}

#[test]
fn the_conductor_seeds_the_random_generator() {
    let (conductor, _handle, _device, _now) = offline_conductor(model(1, 1));
    assert_ne!(conductor.state().rng, fp_model::SplitMix64::default());
}

#[test]
fn air_times_ahead_of_the_clock_are_brought_back_at_start() {
    // Final review, Important 2: a stamp from a clock that was a year
    // ahead would otherwise block its track and artist for a year.
    let mut state = model(1, 1);
    let track = state.library.ids()[0];
    let year = 365 * 24 * 3_600 * 1_000;
    state.air_times.record(
        track,
        fp_model::WallTime(fp_model::WallTime::now().0 + year),
    );
    let (conductor, _handle, _device, _now) = offline_conductor(state);
    let after = fp_model::WallTime::now();
    assert!(conductor.state().air_times.get(track).unwrap() <= after);
}

#[test]
fn the_conductor_ticks_automation() {
    use chrono::Timelike;
    use fp_model::local_time::TimeOfDay;
    use fp_model::schedule::{Block, Item};
    let mut state = model(1, 2);
    fp_model::rotation::ensure_default(&mut state, "Music");
    fp_model::filler::ensure(&mut state, "Music filler");
    fp_model::automation::ensure(&mut state, "Schedule");
    fp_model::schedule::ensure_default(&mut state, "Base");
    let base = state.schedule.templates()[0].id;
    let track = state.library.ids().into_iter().next().unwrap();
    let schedule = state.automation.as_ref().unwrap().player;
    let (mut conductor, handle, _device, now) = offline_conductor(state);
    conductor.tick(now);
    assert_ne!(
        conductor.state().local_now,
        chrono::NaiveDateTime::default()
    );
    // Automation runs with nothing scheduled; then a block that started at
    // the start of this minute appears: only the tick can start it.
    assert!(handle.send(Command::StartAutomation));
    conductor.tick(now);
    let local = conductor.state().local_now;
    let start = TimeOfDay::hms(local.hour(), local.minute(), 0).unwrap();
    assert!(handle.send(Command::AddBlock {
        template: base,
        start
    }));
    conductor.tick(now);
    let id = conductor.state().schedule.template(base).unwrap().blocks[0].id;
    let items = vec![Item::Track {
        track,
        time_critical: false,
    }];
    assert!(handle.send(Command::UpdateBlock {
        template: base,
        block: Block { id, start, items }
    }));
    conductor.tick(now);
    let player = conductor.state().player(schedule).unwrap().clone();
    assert_eq!(player.transport, Transport::Playing);
    let entry = player.current.unwrap();
    assert_eq!(
        conductor.state().playlists.entry(entry).unwrap().track,
        track
    );
}

/// AU25: a hand-over that cuts the music fill's song beyond the maximum is
/// information when the song was taken because none fitted, and a warning
/// when the music ran late.
#[test]
fn a_hand_over_cut_is_planned_only_when_no_song_fitted() {
    let planned = "as planned: no song fitted";
    let late = "the music ran late";
    // Songs of 600 s: a block 60 s away fits none of them.
    let lines = hand_over_after(60);
    assert_eq!(
        (lines.count(planned), lines.count(late)),
        (1, 0),
        "{}",
        lines.text()
    );
    // A block 600 s away fits the first one exactly.
    let lines = hand_over_after(600);
    assert_eq!(
        (lines.count(planned), lines.count(late)),
        (0, 1),
        "{}",
        lines.text()
    );
}

/// Automation starts at 10:00 with songs of 600 s and a block `secs`
/// later; the clock then jumps to the block while the engine is still at
/// the start of the song, so the hand-over cuts most of it.
fn hand_over_after(secs: u32) -> support::Lines {
    use fp_model::local_time::TimeOfDay;
    use fp_model::schedule::{Block, Item};
    let ((), lines) = support::capture(|| {
        let mut state = model(1, 3);
        for t in state.library.ids() {
            state.library.get_mut(t).unwrap().duration_secs = 600.0;
        }
        fp_model::rotation::ensure_default(&mut state, "Music");
        let filler_player = {
            fp_model::filler::ensure(&mut state, "Music filler");
            state.filler.as_ref().unwrap().player
        };
        fp_model::automation::ensure(&mut state, "Schedule");
        fp_model::schedule::ensure_default(&mut state, "Base");
        let base = state.schedule.templates()[0].id;
        let track = state.library.ids()[0];
        // A day ahead: the conductor's first look is at the real clock.
        let local = (chrono::Local::now().date_naive() + chrono::Days::new(2))
            .and_hms_opt(10, 0, 0)
            .unwrap();
        let wall = fp_model::WallTime(local.and_utc().timestamp_millis());
        let (mut c, handle, _device, now) = offline_conductor(state);
        c.tick_at(now, wall, local);
        let start = TimeOfDay::hms(10, secs / 60, secs % 60).unwrap();
        assert!(handle.send(Command::AddBlock {
            template: base,
            start
        }));
        c.tick_at(now, wall, local);
        let id = c.state().schedule.template(base).unwrap().blocks[0].id;
        let items = vec![Item::Track {
            track,
            time_critical: false,
        }];
        assert!(handle.send(Command::UpdateBlock {
            template: base,
            block: Block { id, start, items }
        }));
        assert!(handle.send(Command::StartAutomation));
        c.tick_at(now, wall, local);
        keep_up(&mut c, now);
        c.tick_at(now, wall, local);
        let filler = c.state().player(filler_player).unwrap();
        assert_eq!(filler.transport, Transport::Playing);
        // The clock runs to the block in ticks of 100 ms; the engine, never
        // rendered, stays at the start of the song.
        for tenth in 1..=secs * 10 {
            let ms = i64::from(tenth) * 100;
            c.tick_at(
                now,
                fp_model::WallTime(wall.0 + ms),
                local + chrono::Duration::milliseconds(ms),
            );
        }
    });
    lines
}
