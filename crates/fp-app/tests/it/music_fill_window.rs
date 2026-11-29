#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! Windows spec MW1–MW4, WF1–WF3, PS2: the Music fill window.

use crate::support;

use egui::accesskit::Role;
use egui::{Event, Modifiers, PointerButton, Pos2, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{Queryable, by};
use fp_app::ui::app::AppUi;
use fp_model::windows::{WindowId, WindowView};
use fp_model::{
    AppState, Command, RotationId, RotationStep, SettingsSection, StepSource, TrackKind,
};
use support::{Fake, harness_sized, state};

type H = Harness<'static, AppUi>;

const SCREEN: egui::Vec2 = vec2(1400.0, 900.0);

fn create(s: &mut AppState, name: &str) -> RotationId {
    fp_model::apply(
        s,
        Command::CreateRotation {
            name: name.into(),
            steps: vec![RotationStep {
                source: StepSource::Kind(TrackKind::Music),
                min: 1,
                max: 1,
            }],
        },
    )
    .unwrap();
    s.rotations.iter().find(|r| r.name == name).unwrap().id
}

/// The default rotation "Music", then Hits, Gold and Night.
fn rotations() -> (AppState, [RotationId; 3]) {
    let mut s = state(2, 1);
    fp_model::rotation::ensure_default(&mut s, "Music");
    let ids = [
        create(&mut s, "Hits"),
        create(&mut s, "Gold"),
        create(&mut s, "Night"),
    ];
    (s, ids)
}

fn open(s: AppState) -> (H, std::sync::Arc<Fake>) {
    let (mut h, fake) = harness_sized(s, SCREEN, |ui| {
        let mut ui = ui;
        ui.open_music_fill_window();
        ui
    });
    h.run_steps(4);
    fake.take_sent();
    (h, fake)
}

/// The name field shows `name`: the editor is the rotation's.
fn editing(h: &H, name: &str) -> bool {
    h.query(by().role(Role::TextInput).value(name)).is_some()
}

fn listed(h: &H, name: &str) -> bool {
    h.query(by().role(Role::Button).label(name)).is_some()
}

#[test]
fn opens_on_the_default_rotation() {
    let (h, fake) = open(rotations().0);
    assert!(fake.state.load().windows.get(WindowId::MusicFill).open);
    assert!(editing(&h, "Music"));
    assert!(h.query_by_label("Rotations").is_some());
    assert!(h.query_by_label("Rules").is_some());
}

#[test]
fn search_filters_the_list_and_keeps_the_selection() {
    let (mut h, _fake) = open(rotations().0);
    h.get(by().role(Role::Button).label("Gold")).click();
    h.run_steps(2);
    assert!(editing(&h, "Gold"));
    h.get_by_label("Search rotations").click();
    h.run_steps(1);
    h.get_by_label("Search rotations").type_text("hi");
    h.run_steps(2);
    assert!(listed(&h, "Hits"));
    assert!(!listed(&h, "Gold"), "Gold does not match");
    assert!(editing(&h, "Gold"), "the selection stays");
    h.get_by_label("Search rotations").focus();
    h.run_steps(1);
    for _ in 0..2 {
        h.key_press(egui::Key::Backspace);
        h.run_steps(1);
    }
    h.run_steps(2);
    assert!(listed(&h, "Gold"));
}

#[test]
fn duplicate_sends_the_copy_name() {
    let (s, [hits, _, _]) = rotations();
    let (mut h, fake) = open(s);
    h.get(by().role(Role::Button).label("Hits")).click();
    h.run_steps(2);
    h.get_by_label("Duplicate").click();
    h.run_steps(2);
    assert!(fake.take_sent().contains(&Command::DuplicateRotation {
        rotation: hits,
        name: "Hits (copy)".into(),
    }));
}

#[test]
fn the_selected_rotation_deleted_elsewhere_selects_the_default() {
    let (s, [_, gold, _]) = rotations();
    let (mut h, fake) = open(s);
    h.get(by().role(Role::Button).label("Gold")).click();
    h.run_steps(2);
    use fp_app::ui::controller::Controller as _;
    fake.send(Command::DeleteRotation(gold));
    h.run_steps(3);
    assert!(editing(&h, "Music"));
}

#[test]
fn rules_restore_defaults_asks_then_sends() {
    let (mut s, _) = rotations();
    s.config.automation.artist_separation_mins = 5;
    let (mut h, fake) = open(s);
    h.get_by_label("Rules").click();
    h.run_steps(2);
    h.get_by_label("Restore defaults").click();
    h.run_steps(2);
    h.get_by_label("Restore").click();
    h.run_steps(2);
    assert_eq!(
        fake.take_sent(),
        vec![Command::RestoreDefaults(SettingsSection::Automation)]
    );
}

fn press(h: &mut H, at: Pos2, pressed: bool) {
    h.event(Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    });
}

fn drag(h: &mut H, from: Pos2, to: Pos2) {
    h.event(Event::PointerMoved(from));
    h.run_steps(1);
    press(h, from, true);
    h.run_steps(1);
    for step in 1..=10 {
        let t = step as f32 / 10.0;
        h.event(Event::PointerMoved(from + (to - from) * t));
        h.run_steps(1);
    }
    press(h, to, false);
    h.run_steps(3);
}

#[test]
fn dragging_the_title_bar_sends_one_window_view() {
    let (mut h, fake) = open(rotations().0);
    let close = h.get_by_label("Close Music fill").rect();
    // The title bar's empty middle, left of its buttons.
    let from = pos2(close.left() - 300.0, close.center().y);
    drag(&mut h, from, from + vec2(-80.0, 50.0));
    let sent: Vec<WindowView> = fake
        .take_sent()
        .into_iter()
        .filter_map(|c| match c {
            Command::SetWindowView {
                window: WindowId::MusicFill,
                view,
            } => Some(view),
            _ => None,
        })
        .collect();
    assert_eq!(sent.len(), 1, "{sent:?}");
    let [x, _, w, _] = sent[0].rect.unwrap();
    assert!((x - (SCREEN.x - w) / 2.0 + 80.0).abs() < 2.0, "{sent:?}");
}

#[test]
fn a_saved_rect_off_screen_opens_inside() {
    let (mut s, _) = rotations();
    s.windows.music_fill = WindowView {
        open: true,
        rect: Some([5000.0, 5000.0, 900.0, 600.0]),
        minimised: false,
        maximised: false,
    };
    let (mut h, _fake) = harness_sized(s, SCREEN, |ui| ui);
    h.run_steps(3);
    let close = h.get_by_label("Close Music fill").rect();
    assert!(
        close.right() <= SCREEN.x && close.bottom() <= SCREEN.y,
        "{close:?}"
    );
}

#[test]
fn an_open_window_in_the_saved_state_is_drawn_at_start() {
    let (mut s, _) = rotations();
    s.windows.music_fill.open = true;
    let (mut h, fake) = harness_sized(s, SCREEN, |ui| ui);
    h.run_steps(3);
    assert!(editing(&h, "Music"));
    assert!(fake.take_sent().is_empty());
}

fn with_shortcut() -> AppState {
    let (mut s, _) = rotations();
    s.config.shortcuts.push(fp_model::Shortcut {
        action: fp_model::ShortcutAction::MusicFillWindow,
        chord: fp_model::KeyChord {
            key: "M".into(),
            ctrl: true,
            alt: false,
            shift: false,
            command: false,
        },
    });
    s
}

fn window_views(fake: &Fake) -> Vec<bool> {
    fake.take_sent()
        .into_iter()
        .filter_map(|c| match c {
            Command::SetWindowView {
                window: WindowId::MusicFill,
                view,
            } => Some(view.open),
            _ => None,
        })
        .collect()
}

/// OW5: the shortcut opens the window, then closes it.
#[test]
fn the_shortcut_opens_then_closes_the_music_fill_window() {
    let (mut h, fake) = harness_sized(with_shortcut(), SCREEN, |ui| ui);
    h.run_steps(2);
    fake.take_sent();
    h.key_press_modifiers(Modifiers::CTRL, egui::Key::M);
    h.run_steps(3);
    assert_eq!(window_views(&fake), vec![true]);
    assert!(editing(&h, "Music"));
    h.key_press_modifiers(Modifiers::CTRL, egui::Key::M);
    h.run_steps(3);
    assert_eq!(window_views(&fake), vec![false]);
}

#[test]
fn the_shortcut_does_nothing_while_settings_is_open() {
    let (mut h, fake) = harness_sized(with_shortcut(), SCREEN, |ui| ui);
    h.get_by_label("Settings").click();
    h.run_steps(2);
    fake.take_sent();
    h.key_press_modifiers(Modifiers::CTRL, egui::Key::M);
    h.run_steps(3);
    assert!(window_views(&fake).is_empty());
}

/// The music fill and the Log exist, their columns shown.
fn with_columns() -> AppState {
    let (mut s, _) = rotations();
    fp_model::filler::ensure(&mut s, "Music fill");
    fp_model::automation::ensure(&mut s, "Log");
    s.layout.hidden_players.clear();
    s
}

fn plain(s: AppState) -> (H, std::sync::Arc<Fake>) {
    let (mut h, fake) = harness_sized(s, SCREEN, |ui| ui);
    h.run_steps(3);
    fake.take_sent();
    (h, fake)
}

/// OW1: the gear in the Music fill column's header.
#[test]
fn the_gear_in_the_music_fill_header_opens_its_window() {
    let (mut h, _fake) = plain(with_columns());
    assert!(!editing(&h, "Music"));
    h.get_by_label("Music fill settings…").click();
    h.run_steps(3);
    assert!(editing(&h, "Music"));
}

/// OW2: the panel header's menu.
#[test]
fn the_panel_menu_opens_the_window() {
    let (mut h, _fake) = plain(with_columns());
    let gear = h.get_by_label("Music fill settings…").rect();
    // The header's empty background, well left of its buttons.
    let at = pos2(gear.left() - 40.0, gear.center().y);
    h.event(Event::PointerMoved(at));
    h.run_steps(1);
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: at,
            button: PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    h.run_steps(2);
    let items: Vec<_> = h.query_all_by_label("Music fill settings…").collect();
    assert_eq!(items.len(), 2, "the gear and the menu entry");
    items.last().unwrap().click();
    h.run_steps(3);
    assert!(editing(&h, "Music"));
}

/// OW3: the top bar tile's menu, with the column hidden.
#[test]
fn the_tile_menu_opens_the_window_while_the_panel_is_hidden() {
    let mut s = with_columns();
    let filler = s.filler.as_ref().unwrap().player;
    s.layout.hidden_players.push(filler);
    let (mut h, _fake) = plain(s);
    assert!(h.query_by_label("Music fill settings…").is_none());
    h.get_by_label("Show Music fill").click_secondary();
    h.run_steps(2);
    h.get_by_label("Music fill settings…").click();
    h.run_steps(3);
    assert!(editing(&h, "Music"));
}

/// Final review, Important 2 (MW3): the copy is selected, so an edit
/// right after goes to it, not to the original.
#[test]
fn duplicate_selects_the_copy() {
    let (mut h, _fake) = open(rotations().0);
    h.get_by_label("Hits").click();
    h.run_steps(2);
    h.get_by_label("Duplicate").click();
    h.run_steps(3);
    assert!(editing(&h, "Hits (copy)"));
}

/// Final review, Important 3: the shortcut does nothing while the
/// window's own Restore defaults question is open.
#[test]
fn the_shortcut_does_nothing_while_restore_asks() {
    let (mut h, fake) = harness_sized(with_shortcut(), SCREEN, |mut ui| {
        ui.open_music_fill_window();
        ui
    });
    h.run_steps(4);
    h.get_by_label("Rules").click();
    h.run_steps(2);
    h.get_by_label("Restore defaults").click();
    h.run_steps(2);
    fake.take_sent();
    h.key_press_modifiers(Modifiers::CTRL, egui::Key::M);
    h.run_steps(3);
    assert!(window_views(&fake).is_empty());
    assert!(h.query_by_label("Restore").is_some(), "the question stays");
}
