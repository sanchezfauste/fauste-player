//! Settings → General: what belongs to no single area of the app, the
//! interface language and the external editor (external editor spec EE1),
//! which the library, the playlists and the players all start.

use std::path::PathBuf;

use crossbeam_channel::Receiver;
use egui::{RichText, Ui};
use egui_phosphor::regular as icon;

use super::{SettingsState, fitted_combo, labelled_row, row, update};
use crate::ui::app::Scene;
use crate::ui::theme;
use crate::ui::widgets::{self, TileStyle, font};

pub(super) fn section(ui: &mut Ui, scene: &Scene<'_>, st: &mut SettingsState) {
    language(ui, scene);
    // EE1, §6: only where programs can be started (not on Android, nor in
    // the Flatpak and snap builds).
    if scene.platform.can_launch_programs() {
        external_editor(ui, scene, st);
    }
}

/// The interface language: "System" or one of the registered locales.
fn language(ui: &mut Ui, scene: &Scene<'_>) {
    let t = scene.i18n;
    let configured = scene.state.config.ui.language.clone();
    // A tag no locale is registered for behaves as "System" and shows so.
    let current = configured
        .as_deref()
        .and_then(crate::i18n::locale)
        .map(|l| l.tag);
    labelled_row(ui, &t.tr("settings-language-title"), None, |ui, label| {
        // "System", then every language in its own name, in registry order.
        let system = t.tr("settings-language-system");
        let mut choices = vec![(None, system.as_str())];
        choices.extend(crate::i18n::LOCALES.iter().map(|l| (Some(l.tag), l.name)));
        let shown = choices
            .iter()
            .find(|(tag, _)| current == *tag)
            .map_or(system.as_str(), |(_, n)| *n)
            .to_owned();
        fitted_combo(ui, "language", shown.clone(), Some(260.0), |ui| {
            for (tag, name) in &choices {
                let on = current == *tag;
                if ui.selectable_label(on, *name).clicked() && configured.as_deref() != *tag {
                    let tag = tag.map(str::to_owned);
                    update(scene, |c| c.ui.language = tag);
                }
            }
        })
        .labelled_by(label);
    });
}

/// The editor's program (EE1): its path, Choose… (the native file dialog,
/// off the interface thread) and Clear.
fn external_editor(ui: &mut Ui, scene: &Scene<'_>, st: &mut SettingsState) {
    let t = scene.i18n;
    let current = scene.state.config.library.external_editor.clone();
    // No editor set: a dimmed placeholder rather than an empty space.
    let (shown, colour) = match &current {
        Some(p) => (p.display().to_string(), theme::NEUTRAL_300),
        None => (t.tr("settings-external-editor-none"), theme::NEUTRAL_500),
    };
    row(
        ui,
        &t.tr("settings-external-editor"),
        Some(&t.tr("settings-hint-external-editor")),
        |ui| {
            ui.add(
                egui::Label::new(RichText::new(shown).font(font(12.0)).color(colour))
                    .selectable(false)
                    .truncate(),
            );
            let choose = t.tr("settings-choose");
            if widgets::text_button(
                ui,
                Some(icon::FOLDER_OPEN),
                &choose,
                st.editor.is_none(),
                TileStyle::plain(),
            )
            .clicked()
            {
                st.editor = pick_program(scene, current.clone());
            }
            let clear = t.tr("settings-clear");
            if widgets::text_button(ui, None, &clear, current.is_some(), TileStyle::plain())
                .clicked()
            {
                update(scene, |c| c.library.external_editor = None);
            }
        },
    );
}

/// Opens the file dialog for the editor's program on a helper thread, in
/// the folder of the current one; no extension filter (programs have none
/// on Linux and macOS).
fn pick_program(scene: &Scene<'_>, current: Option<PathBuf>) -> Option<Receiver<Option<PathBuf>>> {
    let (tx, rx) = crossbeam_channel::bounded(1);
    let ctx = scene.ctx.clone();
    let title = scene.i18n.tr("settings-external-editor");
    let start = current.and_then(|p| p.parent().map(PathBuf::from));
    let platform = scene.platform.clone();
    let spawned = std::thread::Builder::new()
        .name("fp-editor-dialog".to_owned())
        .spawn(move || {
            let _ = tx.send(platform.pick_file(&title, &[], start));
            ctx.request_repaint();
        });
    match spawned {
        Ok(_) => Some(rx),
        Err(e) => {
            tracing::error!(error = %e, "could not open the file dialog");
            None
        }
    }
}
