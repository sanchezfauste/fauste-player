#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The floating windows' state in the database (the `windows` row of `kv`;
//! windows spec PS1).

use fp_model::windows::{WindowId, WindowView, Windows};
use fp_model::{AppState, Command, Config, apply};
use fp_store::{AppPaths, Store};

use crate::support::{edit_kv, save_all};

fn store(dir: &tempfile::TempDir) -> Store {
    Store::new(AppPaths::under(dir.path()), Config::default().limits)
}

fn open_automation(state: &mut AppState, rect: [f32; 4]) -> WindowView {
    let view = WindowView {
        open: true,
        rect: Some(rect),
        minimised: false,
        maximised: false,
    };
    apply(
        state,
        Command::SetWindowView {
            window: WindowId::Automation,
            view: view.clone(),
        },
    )
    .unwrap();
    view
}

#[test]
fn windows_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = store(&dir);
    let mut state = AppState::new(Config::default(), "Main");
    let view = open_automation(&mut state, [10.0, 20.0, 1100.0, 680.0]);
    save_all(&mut s, &state, 0.0);
    let loaded = store(&dir).load("Main");
    assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
    assert_eq!(*loaded.state.windows.get(WindowId::Automation), view);
    // A change save writes it too.
    let closed = WindowView {
        open: false,
        ..view
    };
    apply(
        &mut state,
        Command::SetWindowView {
            window: WindowId::Automation,
            view: closed.clone(),
        },
    )
    .unwrap();
    save_all(&mut s, &state, 0.0);
    assert_eq!(
        *store(&dir)
            .load("Main")
            .state
            .windows
            .get(WindowId::Automation),
        closed
    );
}

#[test]
fn an_unreadable_windows_record_loads_closed() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = store(&dir);
    let mut state = AppState::new(Config::default(), "Main");
    open_automation(&mut state, [10.0, 20.0, 1100.0, 680.0]);
    save_all(&mut s, &state, 0.0);
    edit_kv(&s, "windows", |v| *v = serde_json::json!("nonsense"));
    let loaded = store(&dir).load("Main");
    assert_eq!(loaded.state.windows, Windows::default());
    assert!(!loaded.warnings.is_empty());
}

#[test]
fn a_database_without_windows_loads_closed() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = store(&dir);
    let state = AppState::new(Config::default(), "Main");
    save_all(&mut s, &state, 0.0);
    crate::support::edit_db(&s, |db| {
        db.conn()
            .execute("DELETE FROM kv WHERE key = 'windows'", [])
            .unwrap();
    });
    let loaded = store(&dir).load("Main");
    assert_eq!(loaded.state.windows, Windows::default());
}
