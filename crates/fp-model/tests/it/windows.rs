#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The floating windows' saved state (Music fill and Automation windows
//! spec WF1, PS1).

use fp_model::windows::{WindowId, WindowView};
use fp_model::{AppState, Command, Config, apply};

fn state() -> AppState {
    AppState::new(Config::default(), "P")
}

fn view(rect: [f32; 4]) -> WindowView {
    WindowView {
        open: true,
        rect: Some(rect),
        minimised: false,
        maximised: false,
    }
}

#[test]
fn windows_default_closed() {
    let s = state();
    for id in [WindowId::MusicFill, WindowId::Automation] {
        assert_eq!(*s.windows.get(id), WindowView::default());
        assert!(!s.windows.get(id).open);
    }
}

#[test]
fn set_window_view_stores_it() {
    let mut s = state();
    let v = view([10.0, 20.0, 900.0, 600.0]);
    apply(
        &mut s,
        Command::SetWindowView {
            window: WindowId::MusicFill,
            view: v.clone(),
        },
    )
    .unwrap();
    assert_eq!(*s.windows.get(WindowId::MusicFill), v);
    assert_eq!(*s.windows.get(WindowId::Automation), WindowView::default());
}

#[test]
fn a_rect_that_is_not_usable_is_dropped() {
    for rect in [[f32::NAN, 0.0, 900.0, 600.0], [0.0, 0.0, -5.0, 600.0]] {
        let mut s = state();
        apply(
            &mut s,
            Command::SetWindowView {
                window: WindowId::Automation,
                view: view(rect),
            },
        )
        .unwrap();
        let saved = s.windows.get(WindowId::Automation);
        assert!(saved.open);
        assert_eq!(saved.rect, None, "{rect:?}");
    }
}

#[test]
fn lenient_loading_keeps_the_good_fields() {
    let value = serde_json::json!({
        "music_fill": {"open": true, "rect": "nonsense", "minimised": 3},
        "automation": 7
    });
    let w = fp_model::windows::lenient_windows(value).unwrap();
    assert!(w.music_fill.open);
    assert_eq!(w.music_fill.rect, None);
    assert!(!w.music_fill.minimised);
    assert_eq!(w.automation, WindowView::default());
}
