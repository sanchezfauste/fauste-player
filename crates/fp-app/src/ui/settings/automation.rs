//! Settings → Automation (automation spec §8.2, §11; rework AR20): the
//! templates and days, the rotations and their steps, then the music
//! fill's rules.
//! Every edit sends the whole rotation (`UpdateRotation`); the model checks
//! it and a refusal shows like any other.

use egui::Ui;

use super::SettingsState;
use crate::ui::app::{Scene, ViewState};

/// The templates and days part's state.
#[derive(Default)]
pub(crate) struct AutomationState {
    plans: super::plans::PlansState,
}

pub(super) fn section(
    ui: &mut Ui,
    scene: &Scene<'_>,
    view_state: &mut ViewState,
    st: &mut SettingsState,
) {
    super::plans::section(ui, scene, view_state, &mut st.automation.plans);
}
