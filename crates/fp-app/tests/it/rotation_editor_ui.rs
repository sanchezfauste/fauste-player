#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! Automation spec §8.2 (rotation part), in the Music fill window
//! (windows spec MW2, MW4).

use crate::support;

use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use fp_app::ui::app::AppUi;
use fp_model::{
    AppState, CategoryId, Command, RotationStep, SettingsSection, StepSource, TrackKind, apply,
};
use support::{Fake, state};

fn with_rotation() -> AppState {
    let mut s = state(2, 1);
    fp_model::rotation::ensure_default(&mut s, "Music");
    s
}

fn open(s: AppState) -> (Harness<'static, AppUi>, std::sync::Arc<Fake>) {
    let (mut h, fake) = support::harness_sized(s, egui::vec2(1400.0, 900.0), |mut ui| {
        ui.open_music_fill_window();
        ui
    });
    h.run_steps(4);
    fake.take_sent();
    (h, fake)
}

#[test]
fn new_rotation_sends_create_with_one_music_step() {
    let (mut h, fake) = open(with_rotation());
    h.get_by_label("New rotation").click();
    h.run_steps(2);
    let sent = fake.take_sent();
    assert!(
        sent.iter().any(|c| matches!(
            c,
            Command::CreateRotation { steps, .. }
                if steps == &vec![RotationStep {
                    source: StepSource::Kind(TrackKind::Music),
                    min: 1,
                    max: 1,
                }]
        )),
        "{sent:?}"
    );
}

#[test]
fn editing_a_step_count_sends_update_rotation() {
    let (mut h, fake) = open(with_rotation());
    h.get_by_role_and_label(Role::Slider, "Step 1, at most")
        .focus();
    h.run_steps(1);
    h.key_press(egui::Key::ArrowRight);
    h.run_steps(2);
    let sent = fake.take_sent();
    assert!(
        sent.iter().any(|c| matches!(
            c,
            Command::UpdateRotation(r) if r.steps[0].max == 2 && r.steps[0].min == 1
        )),
        "{sent:?}"
    );
}

/// The two counts of a step are named on screen, not only for a screen
/// reader: two bare sliders do not say which is the least and which the most.
#[test]
fn a_step_names_its_two_counts() {
    let (h, _fake) = open(with_rotation());
    h.get_by_role_and_label(Role::Label, "At least");
    h.get_by_role_and_label(Role::Label, "At most");
}

/// "Between 0 and 1": the least count goes down to 0; the most stays at
/// 1 or more.
#[test]
fn a_step_count_may_start_at_zero_but_not_end_there() {
    let (mut h, fake) = open(with_rotation());
    h.get_by_role_and_label(Role::Slider, "Step 1, at least")
        .focus();
    h.run_steps(1);
    h.key_press(egui::Key::ArrowLeft);
    h.run_steps(2);
    let sent = fake.take_sent();
    assert!(
        sent.iter().any(|c| matches!(
            c,
            Command::UpdateRotation(r) if r.steps[0].min == 0 && r.steps[0].max == 1
        )),
        "{sent:?}"
    );
    h.get_by_role_and_label(Role::Slider, "Step 1, at most")
        .focus();
    h.run_steps(1);
    h.key_press(egui::Key::ArrowLeft);
    h.run_steps(2);
    let sent = fake.take_sent();
    assert!(
        !sent.iter().any(|c| matches!(
            c,
            Command::UpdateRotation(r) if r.steps[0].max == 0
        )),
        "{sent:?}"
    );
}

#[test]
fn deleting_the_last_rotation_shows_the_error() {
    let (mut h, _fake) = open(with_rotation());
    h.get_by_label("Delete rotation").click();
    h.run_steps(3);
    assert!(
        h.query_all_by_label_contains("The last rotation cannot be deleted")
            .count()
            >= 1
    );
}

#[test]
fn a_step_on_a_deleted_category_is_flagged() {
    let mut s = with_rotation();
    let rotation = s.rotations.default_rotation().unwrap().clone();
    apply(
        &mut s,
        Command::UpdateRotation(fp_model::Rotation {
            steps: vec![RotationStep {
                source: StepSource::Category(CategoryId(987_654)),
                min: 1,
                max: 1,
            }],
            ..rotation
        }),
    )
    .unwrap();
    let (h, _fake) = open(s);
    // The step's source and the warning under it both say so.
    assert!(h.query_all_by_label_contains("Category deleted").count() >= 1);
}

#[test]
fn restore_defaults_resets_the_automation_rules() {
    let mut s = with_rotation();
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
    assert_eq!(
        fake.state.load().config.automation.artist_separation_mins,
        30
    );
}

/// The step's controls use their column: the source list as wide as the
/// name box, and count sliders long enough to move a few steps visibly
/// (a 0–99 rail of egui's 100 px left 1–3 at its left end).
#[test]
fn a_step_fills_its_column() {
    let (h, _fake) = open(with_rotation());
    let name = h
        .query(
            egui_kittest::kittest::by()
                .role(Role::TextInput)
                .value("Music"),
        )
        .unwrap()
        .rect();
    let source = h.get_by_label("All: Music").rect();
    assert!(name.width() >= 300.0, "name {name:?}");
    assert!(
        (source.width() - name.width()).abs() <= 2.0,
        "source {source:?}, name {name:?}"
    );
    for label in ["Step 1, at least", "Step 1, at most"] {
        let slider = h.get_by_role_and_label(Role::Slider, label).rect();
        assert!(slider.width() >= 180.0, "{label}: {slider:?}");
        assert!(slider.right() <= name.right() + 2.0, "{label}: {slider:?}");
    }
}

/// The Rules tab's sliders are as long as the steps' too.
#[test]
fn the_rules_sliders_fill_their_column() {
    let (mut h, _fake) = open(with_rotation());
    h.get_by_label("Rules").click();
    h.run_steps(3);
    let slider = h
        .get_by_role_and_label(Role::Slider, "Same artist again after")
        .rect();
    assert!(slider.width() >= 180.0, "{slider:?}");
}
