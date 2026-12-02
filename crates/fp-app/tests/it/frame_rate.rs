#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! The adaptive frame rate (adaptive frame rate spec AF1–AF8).

use std::time::Duration;

use fp_app::ui::view::{AdaptiveRate, RateNote, frame_cost, is_software_renderer, target_fps};
use fp_model::UiConfig;

const FRAME: f64 = 1.0 / 30.0;

/// Observes `n` moving frames of `cost` seconds, one every `FRAME` from
/// `*now`; returns the notes they produced.
fn run(
    rate: &mut AdaptiveRate,
    ui: &UiConfig,
    cost: f32,
    n: usize,
    now: &mut f64,
) -> Vec<RateNote> {
    let mut notes = Vec::new();
    for _ in 0..n {
        *now += FRAME;
        notes.extend(rate.observe(Some(cost), true, *now, ui));
    }
    notes
}

/// AF2.
#[test]
fn software_renderers_are_recognised() {
    for name in [
        "llvmpipe (LLVM 19.1.7, 128 bits)",
        "softpipe",
        "Google SwiftShader",
        "Apple Software Renderer",
        "GDI Generic",
        "Software Rasterizer",
        "Microsoft Basic Render Driver",
        "SWRAST",
    ] {
        assert!(is_software_renderer(name), "{name}");
    }
    for name in [
        "Mesa Intel(R) HD Graphics 620 (KBL GT2)",
        "NVIDIA GeForce GTX 1060/PCIe/SSE2",
        "AMD Radeon RX 6600 (radeonsi, navi23, LLVM 19.1.7, DRM 3.61)",
        "Apple M1",
        "",
    ] {
        assert!(!is_software_renderer(name), "{name}");
    }
}

/// AF1: the swap counts only with a software renderer.
#[test]
fn a_gpu_swap_never_counts() {
    assert_eq!(frame_cost(Some(0.003), Some(0.016), false), Some(0.003));
    let soft = frame_cost(Some(0.003), Some(0.016), true).unwrap();
    assert!((soft - 0.019).abs() < 1e-6);
    assert_eq!(frame_cost(Some(0.003), None, true), Some(0.003));
    assert_eq!(frame_cost(None, Some(0.016), true), None);
}

/// AF4.
#[test]
fn the_target_follows_the_budget() {
    let ui = UiConfig::default();
    let t = target_fps(0.030, &ui);
    assert!((t - 40.0 / 100.0 / 0.030).abs() < 0.01, "{t}");
    assert_eq!(target_fps(0.002, &ui), 30.0);
    assert_eq!(target_fps(10.0, &ui), 8.0, "held at the floor");
}

/// AF8: the floor never lifts the rate above `max_fps`.
#[test]
fn the_floor_never_exceeds_the_ceiling() {
    let ui = UiConfig {
        min_fps: 20,
        max_fps: 10,
        ..UiConfig::default()
    };
    assert_eq!(target_fps(1.0, &ui), 10.0);
    let mut rate = AdaptiveRate::default();
    let mut now = 0.0;
    run(&mut rate, &ui, 1.0, 60, &mut now);
    assert_eq!(rate.fps(&ui), 10.0);
}

/// AF4: `max_fps` 0 has no ceiling; a cheap frame keeps every display frame.
#[test]
fn an_unlimited_ceiling_stays_unlimited() {
    let ui = UiConfig {
        max_fps: 0,
        ..UiConfig::default()
    };
    let mut rate = AdaptiveRate::default();
    let mut now = 0.0;
    let notes = run(&mut rate, &ui, 0.002, 60, &mut now);
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(rate.period(&ui), Duration::ZERO);
    // A slow renderer limits it all the same.
    run(&mut rate, &ui, 0.050, 120, &mut now);
    assert!(rate.period(&ui) >= Duration::from_millis(120));
}

/// AF3: one slow frame does not move the rate.
#[test]
fn one_slow_frame_does_not_drop_the_rate() {
    let ui = UiConfig::default();
    let mut rate = AdaptiveRate::default();
    let mut now = 0.0;
    run(&mut rate, &ui, 0.002, 60, &mut now);
    let notes = run(&mut rate, &ui, 0.100, 1, &mut now);
    assert!(notes.is_empty());
    assert_eq!(rate.fps(&ui), 30.0);
    assert_eq!(rate.period(&ui), Duration::from_secs(1) / 30);
}

/// AF3–AF5, AF7: a sustained cost limits the rate (one note), cheap frames
/// bring it back by at most 5 fps a second, and a note says so.
#[test]
fn a_sustained_cost_drops_the_rate_and_it_climbs_back_slowly() {
    let ui = UiConfig::default();
    let mut rate = AdaptiveRate::default();
    let mut now = 0.0;
    let notes = run(&mut rate, &ui, 0.030, 60, &mut now);
    let limited = rate.fps(&ui);
    assert!(limited <= 14.0, "{limited}");
    assert_eq!(
        notes
            .iter()
            .filter(|n| matches!(n, RateNote::Limited { .. }))
            .count(),
        1,
        "{notes:?}"
    );
    run(&mut rate, &ui, 0.002, 30, &mut now);
    let after_a_second = rate.fps(&ui);
    assert!(after_a_second <= limited + 5.0 + 1e-3, "{after_a_second}");
    assert!(after_a_second > limited, "it climbs");
    let notes = run(&mut rate, &ui, 0.002, 300, &mut now);
    assert_eq!(rate.fps(&ui), 30.0);
    assert!(
        notes.iter().any(|n| matches!(n, RateNote::Restored { .. })),
        "{notes:?}"
    );
}

/// AF7: a frame cost that hovers around the budget moves the rate just
/// below the ceiling and back again and again; that is not worth a line
/// each time (a software renderer logged thousands a day).
#[test]
fn a_rate_just_below_the_ceiling_is_not_noted() {
    let ui = UiConfig::default();
    let mut rate = AdaptiveRate::default();
    let mut now = 0.0;
    run(&mut rate, &ui, 0.0128, 20, &mut now);
    let mut notes = Vec::new();
    for _ in 0..10 {
        notes.extend(run(&mut rate, &ui, 0.0137, 60, &mut now));
        assert!(rate.fps(&ui) < 30.0, "the rate is limited a little");
        notes.extend(run(&mut rate, &ui, 0.0128, 60, &mut now));
        assert_eq!(rate.fps(&ui), 30.0, "and back at the ceiling");
    }
    assert!(notes.is_empty(), "{notes:?}");
}

/// AF7: a range narrower than the margin (the floor within 5 fps of the
/// ceiling) still notes a rate held at its floor.
#[test]
fn a_narrow_range_still_notes_the_floor() {
    let ui = UiConfig {
        max_fps: 30,
        min_fps: 28,
        ..UiConfig::default()
    };
    let mut rate = AdaptiveRate::default();
    let mut now = 0.0;
    let notes = run(&mut rate, &ui, 0.050, 60, &mut now);
    assert_eq!(rate.fps(&ui), 28.0);
    assert!(
        notes.iter().any(|n| matches!(n, RateNote::Limited { .. })),
        "{notes:?}"
    );
}

/// AF7: after a real limit and its return, a cost hovering at the budget
/// adds nothing to the log.
#[test]
fn hovering_after_a_real_limit_is_quiet() {
    let ui = UiConfig::default();
    let mut rate = AdaptiveRate::default();
    let mut now = 0.0;
    run(&mut rate, &ui, 0.030, 60, &mut now);
    let back = run(&mut rate, &ui, 0.0128, 300, &mut now);
    assert_eq!(rate.fps(&ui), 30.0);
    assert_eq!(
        back.iter()
            .filter(|n| matches!(n, RateNote::Restored { .. }))
            .count(),
        1,
        "{back:?}"
    );
    let mut notes = Vec::new();
    for _ in 0..5 {
        notes.extend(run(&mut rate, &ui, 0.0137, 60, &mut now));
        notes.extend(run(&mut rate, &ui, 0.0128, 60, &mut now));
    }
    assert!(notes.is_empty(), "{notes:?}");
}

/// AF7: while limited, a note only when the rate moves by 5 fps or more.
#[test]
fn notes_are_few() {
    let ui = UiConfig::default();
    let mut rate = AdaptiveRate::default();
    let mut now = 0.0;
    let notes = run(&mut rate, &ui, 0.030, 600, &mut now);
    assert_eq!(notes.len(), 1, "{notes:?}");
}

/// AF3: only frames drawn while something moves count.
#[test]
fn only_moving_frames_count() {
    let ui = UiConfig::default();
    let mut rate = AdaptiveRate::default();
    for i in 0..120 {
        assert!(rate.observe(Some(0.5), false, f64::from(i), &ui).is_none());
    }
    assert_eq!(rate.fps(&ui), 30.0);
}

#[test]
fn no_measurement_keeps_the_ceiling() {
    let ui = UiConfig::default();
    let mut rate = AdaptiveRate::default();
    for i in 0..120 {
        assert!(
            rate.observe(None, true, f64::from(i) * FRAME, &ui)
                .is_none()
        );
    }
    assert_eq!(rate.fps(&ui), 30.0);
}

#[test]
fn a_degenerate_cost_keeps_the_ceiling() {
    let ui = UiConfig::default();
    assert_eq!(target_fps(0.0, &ui), 30.0);
    assert_eq!(target_fps(f32::NAN, &ui), 30.0);
    assert_eq!(target_fps(-1.0, &ui), 30.0);
    let mut rate = AdaptiveRate::default();
    let mut now = 0.0;
    run(&mut rate, &ui, f32::NAN, 30, &mut now);
    run(&mut rate, &ui, 0.0, 30, &mut now);
    assert_eq!(rate.fps(&ui), 30.0);
}

/// One player playing, drawn by a renderer that is software or not, every
/// frame costing 6 ms of CPU and 24 ms of swap (measured with llvmpipe).
fn period_after_slow_frames(software: bool) -> Duration {
    use crate::support::{Fake, state};
    use egui_kittest::Harness;
    use fp_app::i18n::I18n;
    use fp_app::services::MediaCache;
    use fp_app::ui::app::AppUi;
    let mut s = state(1, 3);
    let p = s.players[0].id;
    fp_model::apply(&mut s, fp_model::Command::Play(p)).unwrap();
    let fake = Fake::new(s);
    let app = AppUi::new(fake, I18n::new(Some("en-US")), MediaCache::default())
        .with_software_renderer(software);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1000.0, 700.0))
        .with_step_dt(FRAME as f32)
        .build_ui_state(|ui, app: &mut AppUi| app.ui(ui), app);
    for _ in 0..60 {
        h.state_mut().observe_frame(Some(0.006), Some(0.024));
        h.step();
    }
    h.state().frame_period()
}

/// AF1, AF6: the same frames lower the animation rate only when the
/// renderer draws in software.
#[test]
fn a_slow_software_renderer_lowers_the_animation_rate() {
    assert!(period_after_slow_frames(true) >= Duration::from_secs_f64(1.0 / 14.0));
    assert_eq!(period_after_slow_frames(false), Duration::from_secs(1) / 30);
}

/// AF4, AF5 with `max_fps` 0: after a limited spell, cheap frames bring the
/// rate back to every display frame, with one note, and the log stays quiet.
#[test]
fn an_unlimited_ceiling_comes_back_after_a_slow_spell() {
    let ui = UiConfig {
        max_fps: 0,
        ..UiConfig::default()
    };
    let mut rate = AdaptiveRate::default();
    let mut now = 0.0;
    run(&mut rate, &ui, 0.002, 60, &mut now);
    run(&mut rate, &ui, 0.050, 300, &mut now);
    assert!(rate.period(&ui) > Duration::ZERO);
    let notes = run(&mut rate, &ui, 0.002, 1_800, &mut now);
    assert_eq!(rate.period(&ui), Duration::ZERO);
    assert!(
        notes.iter().any(|n| matches!(n, RateNote::Restored { .. })),
        "{notes:?}"
    );
    assert!(notes.len() <= 12, "{} notes: {notes:?}", notes.len());
}

/// AF3: the frames that start a movement (the first layout of a track that
/// starts) do not limit the rate.
#[test]
fn a_heavy_first_frame_does_not_drop_the_rate() {
    let ui = UiConfig::default();
    let mut rate = AdaptiveRate::default();
    let mut now = 0.0;
    let mut notes = run(&mut rate, &ui, 0.060, 1, &mut now);
    notes.extend(run(&mut rate, &ui, 0.006, 60, &mut now));
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(rate.fps(&ui), 30.0);
}

/// AF3: one slow frame on a moderate baseline (a modest computer with a
/// GPU) does not drop the rate.
#[test]
fn one_slow_frame_on_a_moderate_baseline_does_not_drop_the_rate() {
    let ui = UiConfig::default();
    let mut rate = AdaptiveRate::default();
    let mut now = 0.0;
    run(&mut rate, &ui, 0.006, 60, &mut now);
    let notes = run(&mut rate, &ui, 0.100, 1, &mut now);
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(rate.fps(&ui), 30.0);
}
