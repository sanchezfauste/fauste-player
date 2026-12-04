//! The Music fill window (windows spec MW1–MW4): the rotations, each
//! edited beside a searchable list, and the music fill's rules. Every
//! edit sends the whole rotation (`UpdateRotation`); the model checks it
//! and a refusal shows like any other. Desktop only.

use egui::{Align, Layout, Rect, RichText, ScrollArea, Ui, UiBuilder, vec2};
use egui_phosphor::regular as icon;
use fp_model::library_search::fold;
use fp_model::rotation::{STEP_MAX_RANGE, STEP_MIN_RANGE};
use fp_model::windows::{WindowId, WindowView};
use fp_model::{
    Command, Rotation, RotationId, RotationStep, SettingsSection, StepSource, TrackKind,
};

use super::app::{Scene, ViewState};
use super::library::category_dialog::{KINDS, kind_key};
use super::settings::{button, fitted_combo, labelled_row, note, row, update};
use super::theme;
use super::widgets::{self, TileStyle, font};
use super::window_frame::{self, FrameKeys, FrameSpec, FrameState};

/// The window's egui id.
pub(crate) const ID: &str = "music-fill-window";
/// The size it opens at (WF3).
const DEFAULT_SIZE: egui::Vec2 = vec2(900.0, 600.0);
const MIN_SIZE: egui::Vec2 = vec2(640.0, 420.0);
/// The width of the list column (MW2).
const LIST_WIDTH: f32 = 280.0;
const TABS_HEIGHT: f32 = 36.0;
/// The widest the editor's controls get: the name, a step's source and
/// its counts, the rules' sliders, all one width.
const CONTROL_WIDTH: f32 = 380.0;
/// The end of a count slider's rail: counts are mostly small, and a rail
/// over the whole range left them at its left end. A larger count
/// (up to `STEP_MAX_RANGE`) is typed into its box.
const COUNT_RAIL_END: u8 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum MusicFillTab {
    #[default]
    Rotations,
    Rules,
}

/// What the window remembers between frames (never saved).
#[derive(Debug, Default)]
pub(crate) struct MusicFillUi {
    pub frame: FrameState,
    tab: MusicFillTab,
    search: String,
    /// The rotation being edited (`None` or gone: the default).
    selected: Option<RotationId>,
    /// Its name while it is typed.
    name: Option<(RotationId, String)>,
    /// Restore defaults waits for an answer.
    confirm_restore: bool,
    /// Duplicate was pressed (MW3): the rotations there were then; the one
    /// that appears is selected once the snapshot holds it.
    duplicating: Option<Vec<RotationId>>,
}

impl MusicFillUi {
    /// Restore defaults is asking (a modal of the window's own).
    pub(crate) fn asking(&self) -> bool {
        self.confirm_restore
    }
}

/// Opens the window, or brings it to the front un-minimised.
pub(crate) fn open(scene: &Scene<'_>, view_state: &mut ViewState) {
    let saved = scene.state.windows.get(WindowId::MusicFill);
    let view = WindowView {
        open: true,
        minimised: false,
        ..view_state.music_fill_window.frame.current(saved)
    };
    if view != *saved {
        scene.ctl.send(Command::SetWindowView {
            window: WindowId::MusicFill,
            view,
        });
    }
    window_frame::bring_to_front(&scene.ctx, ID);
}

/// Draws the window while it is open (never on a phone).
pub(crate) fn draw(ctx: &egui::Context, scene: &Scene<'_>, view_state: &mut ViewState) {
    let saved = scene.state.windows.get(WindowId::MusicFill);
    let area = match view_state.middle {
        Some(area) if saved.open && !view_state.phone_active => area,
        _ => {
            let st = &mut view_state.music_fill_window;
            st.frame.reset();
            // A question left open goes with the window.
            st.confirm_restore = false;
            return;
        }
    };
    let t = scene.i18n;
    let title = t.tr("music-fill-window-title");
    let spec = FrameSpec {
        id: ID,
        title: &title,
        min_size: MIN_SIZE,
        default_size: Some(DEFAULT_SIZE),
        keys: FrameKeys {
            close: "music-fill-window-close",
            maximise: "music-fill-window-maximise",
            restore: "music-fill-window-restore",
            minimise: "music-fill-window-minimise",
            expand: "music-fill-window-expand",
        },
    };
    let st = &mut view_state.music_fill_window;
    let mut frame = std::mem::take(&mut st.frame);
    let out = window_frame::show(ctx, scene, &mut frame, saved, area, &spec, |ui, body| {
        contents(ui, scene, st, body);
    });
    st.frame = frame;
    if let Some(view) = out.send {
        scene.ctl.send(Command::SetWindowView {
            window: WindowId::MusicFill,
            view,
        });
    }
    confirm_restore(ctx, scene, st);
}

fn contents(ui: &mut Ui, scene: &Scene<'_>, st: &mut MusicFillUi, body: Rect) {
    let t = scene.i18n;
    let tabs = Rect::from_min_size(body.min, vec2(body.width(), TABS_HEIGHT));
    let mut tabs_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(tabs.shrink2(vec2(12.0, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    for (tab, key) in [
        (MusicFillTab::Rotations, "music-fill-tab-rotations"),
        (MusicFillTab::Rules, "music-fill-tab-rules"),
    ] {
        if tabs_ui
            .selectable_label(st.tab == tab, RichText::new(t.tr(key)).font(font(13.0)))
            .clicked()
        {
            st.tab = tab;
        }
    }
    let rest = Rect::from_min_max(egui::pos2(body.left(), tabs.bottom()), body.max).shrink(12.0);
    let mut rest_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(rest)
            .layout(Layout::top_down(Align::Min)),
    );
    rest_ui.set_clip_rect(rest.intersect(ui.clip_rect()));
    match st.tab {
        MusicFillTab::Rotations => rotations(&mut rest_ui, scene, st),
        MusicFillTab::Rules => {
            ScrollArea::vertical()
                .id_salt("music-fill-rules")
                .show(&mut rest_ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if button(ui, &t.tr("settings-restore")) {
                                st.confirm_restore = true;
                            }
                        });
                    });
                    ui.add_space(8.0);
                    rules(ui, scene);
                });
        }
    }
}

/// MW2: the searchable list on the left, the selected rotation on the
/// right.
fn rotations(ui: &mut Ui, scene: &Scene<'_>, st: &mut MusicFillUi) {
    let t = scene.i18n;
    let rotations = &scene.state.rotations;
    // MW3: the copy Duplicate made is selected once it is there.
    if let Some(known) = &st.duplicating
        && let Some(copy) = rotations.iter().find(|r| !known.contains(&r.id))
    {
        st.selected = Some(copy.id);
        st.name = None;
        st.duplicating = None;
    }
    // The selection follows a rotation deleted meanwhile to the default.
    if st.selected.and_then(|id| rotations.get(id)).is_none() {
        st.selected = rotations.default_id();
    }
    let default = rotations.default_id();
    let playing = scene
        .state
        .filler
        .as_ref()
        .and_then(|f| f.rotation)
        .or(default);
    let room = ui.max_rect();
    let list_rect = Rect::from_min_size(room.min, vec2(LIST_WIDTH, room.height()));
    let editor_rect =
        Rect::from_min_max(egui::pos2(list_rect.right() + 16.0, room.top()), room.max);
    let mut list = ui.new_child(
        UiBuilder::new()
            .max_rect(list_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    list.spacing_mut().item_spacing = vec2(6.0, 6.0);
    let hint = t.tr("music-fill-search-hint");
    let label = t.tr("music-fill-search");
    let search = list.add(
        egui::TextEdit::singleline(&mut st.search)
            .hint_text(&hint)
            .background_color(theme::NEUTRAL_800)
            .font(font(12.0))
            .desired_width(LIST_WIDTH),
    );
    search.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, label.clone()));
    let wanted = fold(st.search.trim());
    // Two rows of buttons and their gaps.
    let buttons_height = 84.0;
    let list_height = (list.available_height() - buttons_height).max(60.0);
    ScrollArea::vertical()
        .id_salt("music-fill-rotations")
        .max_height(list_height)
        .auto_shrink([false, false])
        .show(&mut list, |ui| {
            ui.set_width(LIST_WIDTH);
            // Each row as wide as the list, its name at the left.
            ui.with_layout(Layout::top_down_justified(Align::Min), |ui| {
                for r in rotations.iter() {
                    if !wanted.is_empty() && !fold(&r.name).contains(&wanted) {
                        continue;
                    }
                    let mut text = r.name.clone();
                    if Some(r.id) == default {
                        text = format!("{text}  {}", icon::STAR);
                    }
                    if Some(r.id) == playing {
                        text = format!("{text}  {}", icon::SPEAKER_HIGH);
                    }
                    let response = ui.selectable_label(
                        st.selected == Some(r.id),
                        RichText::new(text).font(font(13.0)),
                    );
                    // The name alone for assistive technology, with what the
                    // glyphs say.
                    let mut said = r.name.clone();
                    if Some(r.id) == default {
                        said = t.tr_args("music-fill-default", &[("name", said.into())]);
                    }
                    if Some(r.id) == playing {
                        said = t.tr_args("music-fill-playing", &[("name", said.into())]);
                    }
                    let name = r.name.clone();
                    let on = st.selected == Some(r.id);
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(egui::Role::Button, true, on, name.clone())
                    });
                    response.clone().on_hover_text(said);
                    if response.clicked() {
                        st.selected = Some(r.id);
                        st.name = None;
                    }
                }
            });
        });
    list.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        let new = t.tr("settings-rotation-new");
        if widgets::text_button(ui, Some(icon::PLUS), &new, true, TileStyle::plain()).clicked() {
            scene.ctl.send(Command::CreateRotation {
                name: t.tr("settings-rotation-new-name"),
                steps: vec![music_step()],
            });
        }
        let selected = st.selected;
        let duplicate = t.tr("music-fill-duplicate");
        if widgets::text_button(
            ui,
            Some(icon::COPY),
            &duplicate,
            selected.is_some(),
            TileStyle::plain(),
        )
        .clicked()
            && let Some(id) = selected
            && let Some(r) = rotations.get(id)
        {
            let name = t.tr_args("music-fill-copy-name", &[("name", r.name.clone().into())]);
            st.duplicating = Some(rotations.iter().map(|r| r.id).collect());
            scene
                .ctl
                .send(Command::DuplicateRotation { rotation: id, name });
        }
        let make_default = t.tr("settings-rotation-make-default");
        let can = selected.is_some() && selected != default;
        if widgets::text_button(ui, Some(icon::STAR), &make_default, can, TileStyle::plain())
            .clicked()
            && let Some(id) = selected
        {
            scene.ctl.send(Command::SetDefaultRotation(id));
        }
        let delete = t.tr("settings-rotation-delete");
        if widgets::text_button(
            ui,
            Some(icon::TRASH),
            &delete,
            selected.is_some(),
            TileStyle::plain(),
        )
        .clicked()
            && let Some(id) = selected
        {
            scene.ctl.send(Command::DeleteRotation(id));
        }
    });
    let Some(rotation) = st.selected.and_then(|id| rotations.get(id)).cloned() else {
        return;
    };
    let mut editor = ui.new_child(
        UiBuilder::new()
            .max_rect(editor_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    ScrollArea::vertical()
        .id_salt("music-fill-editor")
        .auto_shrink([false, false])
        .show(&mut editor, |ui| {
            note(ui, &t.tr("settings-rotations-hint"), theme::NEUTRAL_400);
            ui.add_space(8.0);
            name_row(ui, scene, &mut st.name, &rotation);
            steps(ui, scene, &rotation);
        });
}

/// Asks before restoring the rules (MW4).
fn confirm_restore(ctx: &egui::Context, scene: &Scene<'_>, st: &mut MusicFillUi) {
    if !st.confirm_restore {
        return;
    }
    let t = scene.i18n;
    let mut answer = None;
    let modal = egui::Modal::new(egui::Id::unique("music-fill-restore"))
        .frame(egui::Frame::new().fill(theme::SURFACE).inner_margin(20.0))
        .backdrop_color(theme::NEUTRAL_900.gamma_multiply(0.5))
        .show(ctx, |ui| {
            ui.set_width(360.0);
            ui.spacing_mut().item_spacing = vec2(8.0, 12.0);
            ui.add(
                egui::Label::new(
                    RichText::new(t.tr("settings-restore-question"))
                        .font(font(13.0))
                        .color(theme::TEXT),
                )
                .selectable(false)
                .wrap(),
            );
            ui.horizontal(|ui| {
                if button(ui, &t.tr("settings-restore-cancel")) {
                    answer = Some(false);
                }
                if button(ui, &t.tr("settings-restore-confirm")) {
                    answer = Some(true);
                }
            });
        });
    if answer.is_none() && modal.should_close() {
        answer = Some(false);
    }
    match answer {
        Some(true) => {
            scene
                .ctl
                .send(Command::RestoreDefaults(SettingsSection::Automation));
            st.confirm_restore = false;
        }
        Some(false) => st.confirm_restore = false,
        None => {}
    }
}

/// AU27, AU31, AU32: the filler's look-ahead and kept rows, and the
/// separation rules.
fn rules(ui: &mut Ui, scene: &Scene<'_>) {
    let t = scene.i18n;
    let a = scene.state.config.automation.clone();
    // Units are symbols, as the other sliders' " ms".
    let minutes = " min";
    let mut v = a.track_separation_mins;
    let label = t.tr("settings-track-separation-mins");
    row(
        ui,
        &label,
        Some(&t.tr("settings-hint-track-separation-mins")),
        |ui| {
            if slider(ui, &mut v, 0..=10_080, 15.0, minutes, &label) {
                update(scene, |c| c.automation.track_separation_mins = v);
            }
        },
    );
    let mut v = a.track_separation_percent;
    let label = t.tr("settings-track-separation-percent");
    row(
        ui,
        &label,
        Some(&t.tr("settings-hint-track-separation-percent")),
        |ui| {
            if slider(ui, &mut v, 0..=95, 1.0, " %", &label) {
                update(scene, |c| c.automation.track_separation_percent = v);
            }
        },
    );
    let mut v = a.artist_separation_mins;
    let label = t.tr("settings-artist-separation-mins");
    row(
        ui,
        &label,
        Some(&t.tr("settings-hint-artist-separation-mins")),
        |ui| {
            if slider(ui, &mut v, 0..=1_440, 5.0, minutes, &label) {
                update(scene, |c| c.automation.artist_separation_mins = v);
            }
        },
    );
    let mut v = a.filler_lookahead_mins;
    let label = t.tr("settings-filler-lookahead");
    row(
        ui,
        &label,
        Some(&t.tr("settings-hint-filler-lookahead")),
        |ui| {
            if slider(ui, &mut v, 5..=240, 5.0, minutes, &label) {
                update(scene, |c| c.automation.filler_lookahead_mins = v);
            }
        },
    );
    let mut v = a.filler_played_kept;
    let label = t.tr("settings-filler-kept");
    row(ui, &label, Some(&t.tr("settings-hint-filler-kept")), |ui| {
        if slider(ui, &mut v, 10..=1_000, 10.0, "", &label) {
            update(scene, |c| c.automation.filler_played_kept = v);
        }
    });
}

/// The longest value a rule shows (the track separation's maximum).
const RULE_VALUE_WIDEST: &str = "10080 min";

/// A rule's slider, as wide as the editor's other controls.
fn slider<T: egui::emath::Numeric>(
    ui: &mut Ui,
    value: &mut T,
    range: std::ops::RangeInclusive<T>,
    step: f64,
    suffix: &str,
    label: &str,
) -> bool {
    let width = control_width(ui);
    // One value width for every rule, so their rails line up.
    sized_slider(ui, width, RULE_VALUE_WIDEST, |ui| {
        super::settings::slider(ui, value, range, step, suffix, label)
    })
}

/// How wide the editor's controls are in the column `ui` has.
fn control_width(ui: &Ui) -> f32 {
    ui.available_width().min(CONTROL_WIDTH)
}

/// Runs `add` (one slider) with its rail long enough that the slider and
/// its value box (as wide as `widest`, its longest text) take `width`.
fn sized_slider<R>(ui: &mut Ui, width: f32, widest: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let text = ui
        .painter()
        .layout_no_wrap(
            widest.to_owned(),
            egui::TextStyle::Body.resolve(ui.style()),
            theme::TEXT,
        )
        .size()
        .x;
    let spacing = ui.spacing();
    let value_box = (text + 2.0 * spacing.button_padding.x).max(spacing.interact_size.x);
    let rail = (width - value_box - spacing.item_spacing.x).max(60.0);
    ui.scope(|ui| {
        ui.spacing_mut().slider_width = rail;
        add(ui)
    })
    .inner
}

/// A step's count: the slider's rail ends at `COUNT_RAIL_END`, its box
/// takes any count of `range`. Returns whether it changed.
fn count_slider(
    ui: &mut Ui,
    value: &mut u8,
    range: std::ops::RangeInclusive<u8>,
    width: f32,
    label: &str,
) -> bool {
    let (low, high) = (*range.start(), *range.end());
    let rail = low..=COUNT_RAIL_END.clamp(low, high);
    let widest = high.to_string();
    let response = sized_slider(ui, width, &widest, |ui| {
        ui.add(
            egui::Slider::new(value, rail)
                .step_by(1.0)
                .clamping(egui::SliderClamping::Never)
                .trailing_fill(true),
        )
    });
    *value = (*value).clamp(low, high);
    let owned = label.to_owned();
    let v = f64::from(*value);
    response.widget_info(|| egui::WidgetInfo::slider(true, v, owned.clone()));
    response.changed()
}

fn music_step() -> RotationStep {
    RotationStep {
        source: StepSource::Kind(TrackKind::Music),
        min: 1,
        max: 1,
    }
}

/// The selected rotation's name, sent when the box is left or Enter
/// pressed.
fn name_row(
    ui: &mut Ui,
    scene: &Scene<'_>,
    name: &mut Option<(RotationId, String)>,
    rotation: &Rotation,
) {
    let t = scene.i18n;
    let label = t.tr("settings-rotation-name");
    labelled_row(ui, &label, None, |ui, label| {
        let draft = match name {
            Some((id, text)) if *id == rotation.id => text,
            other => {
                *other = Some((rotation.id, rotation.name.clone()));
                match other {
                    Some((_, text)) => text,
                    None => return,
                }
            }
        };
        let response = ui
            .add(egui::TextEdit::singleline(draft).desired_width(control_width(ui)))
            .labelled_by(label);
        if response.lost_focus() && draft.trim() != rotation.name {
            scene.ctl.send(Command::UpdateRotation(Rotation {
                name: draft.clone(),
                ..rotation.clone()
            }));
        }
    });
}

/// One row per step: its source, its counts, and moving or removing it.
fn steps(ui: &mut Ui, scene: &Scene<'_>, rotation: &Rotation) {
    let t = scene.i18n;
    let send = |steps: Vec<RotationStep>| {
        scene.ctl.send(Command::UpdateRotation(Rotation {
            steps,
            ..rotation.clone()
        }));
    };
    let count = rotation.steps.len();
    for (i, step) in rotation.steps.iter().enumerate() {
        let n = i + 1;
        let title = t.tr_args("settings-rotation-step", &[("n", n.into())]);
        row(ui, &title, None, |ui| {
            let width = control_width(ui);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                // The source list as tall as the name box above it.
                ui.spacing_mut().interact_size.y = 24.0;
                let shown = source_name(scene, &step.source);
                let mut chosen = None;
                fitted_combo(
                    ui,
                    ("rotation-step-source", rotation.id.0, i),
                    shown,
                    Some(width),
                    |ui| {
                        for (source, name) in sources(scene) {
                            if ui.selectable_label(source == step.source, name).clicked() {
                                chosen = Some(source);
                            }
                        }
                    },
                );
                if let Some(source) = chosen.filter(|s| *s != step.source) {
                    let mut steps = rotation.steps.clone();
                    if let Some(s) = steps.get_mut(i) {
                        s.source = source;
                    }
                    send(steps);
                }
                if let StepSource::Category(id) = step.source
                    && scene.state.categories.get(id).is_none()
                {
                    note(ui, &t.tr("rotation-step-missing"), theme::AMBER);
                }
                let (mut min, mut max) = (step.min, step.max);
                let at_least = t.tr_args("settings-rotation-step-min", &[("n", n.into())]);
                let at_most = t.tr_args("settings-rotation-step-max", &[("n", n.into())]);
                // Each count named on screen, the names in one column so the
                // two sliders line up.
                let shown_least = t.tr("settings-rotation-at-least");
                let shown_most = t.tr("settings-rotation-at-most");
                let name_width = [&shown_least, &shown_most]
                    .iter()
                    .map(|s| {
                        ui.painter()
                            .layout_no_wrap((*s).clone(), font(12.0), theme::NEUTRAL_400)
                            .size()
                            .x
                    })
                    .fold(0.0_f32, f32::max);
                // AU1: at least 0 (the step may sit out), at most 1 or more.
                let count_row = |ui: &mut Ui,
                                 name: &str,
                                 value: &mut u8,
                                 range: std::ops::RangeInclusive<u8>,
                                 label: &str| {
                    ui.horizontal(|ui| {
                        ui.add_sized(
                            vec2(name_width, 18.0),
                            egui::Label::new(
                                RichText::new(name)
                                    .font(font(12.0))
                                    .color(theme::NEUTRAL_400),
                            ),
                        );
                        let rail = width - name_width - ui.spacing().item_spacing.x;
                        count_slider(ui, value, range, rail, label)
                    })
                    .inner
                };
                let min_changed = count_row(ui, &shown_least, &mut min, STEP_MIN_RANGE, &at_least);
                let max_changed = count_row(ui, &shown_most, &mut max, STEP_MAX_RANGE, &at_most);
                if min_changed || max_changed {
                    // The counts stay in order: the one not moved follows.
                    if min_changed {
                        max = max.max(min);
                    } else {
                        min = min.min(max);
                    }
                    let mut steps = rotation.steps.clone();
                    if let Some(s) = steps.get_mut(i) {
                        s.min = min;
                        s.max = max;
                    }
                    send(steps);
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = vec2(4.0, 0.0);
                    let up = t.tr("settings-rotation-step-up");
                    if widgets::text_button(
                        ui,
                        Some(icon::ARROW_UP),
                        &up,
                        i > 0,
                        TileStyle::plain(),
                    )
                    .clicked()
                    {
                        let mut steps = rotation.steps.clone();
                        steps.swap(i, i - 1);
                        send(steps);
                    }
                    let down = t.tr("settings-rotation-step-down");
                    if widgets::text_button(
                        ui,
                        Some(icon::ARROW_DOWN),
                        &down,
                        n < count,
                        TileStyle::plain(),
                    )
                    .clicked()
                    {
                        let mut steps = rotation.steps.clone();
                        steps.swap(i, i + 1);
                        send(steps);
                    }
                    let remove = t.tr("settings-rotation-step-remove");
                    if widgets::text_button(
                        ui,
                        Some(icon::X),
                        &remove,
                        count > 1,
                        TileStyle::plain(),
                    )
                    .clicked()
                    {
                        let mut steps = rotation.steps.clone();
                        steps.remove(i);
                        send(steps);
                    }
                });
            });
        });
    }
    let add = t.tr("settings-rotation-step-add");
    if widgets::text_button(ui, Some(icon::PLUS), &add, true, TileStyle::plain()).clicked() {
        let mut steps = rotation.steps.clone();
        steps.push(music_step());
        send(steps);
    }
}

/// Every source a step can take: the categories as indented paths, then
/// each kind.
fn sources(scene: &Scene<'_>) -> Vec<(StepSource, String)> {
    let categories = &scene.state.categories;
    let mut out: Vec<(StepSource, String)> = categories
        .iter()
        .map(|c| {
            let mut depth = 0;
            let mut parent = c.parent;
            while let Some(p) = parent.and_then(|p| categories.get(p)) {
                depth += 1;
                parent = p.parent;
                if depth > 64 {
                    break;
                }
            }
            (
                StepSource::Category(c.id),
                format!("{}{}", "   ".repeat(depth), c.name),
            )
        })
        .collect();
    out.extend(KINDS.iter().map(|k| {
        (
            StepSource::Kind(*k),
            source_name(scene, &StepSource::Kind(*k)),
        )
    }));
    out
}

fn source_name(scene: &Scene<'_>, source: &StepSource) -> String {
    let t = scene.i18n;
    match source {
        StepSource::Category(id) => scene
            .state
            .categories
            .get(*id)
            .map_or_else(|| t.tr("rotation-step-missing"), |c| c.name.clone()),
        StepSource::Kind(kind) => t.tr_args(
            "rotation-source-kind",
            &[("kind", t.tr(kind_key(*kind)).into())],
        ),
    }
}
