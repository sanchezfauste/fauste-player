//! The Automation window (windows spec AW1–AW6): the day templates, each
//! edited in place beside a searchable list, and the week plan with the
//! single dates. A template's plan is the Log's list, which never plays,
//! with its Add footer (automation rework AR21–AR22); today and past
//! dates show read-only: the Log column is today's one live view.
//! Desktop only.

use chrono::{Datelike, Days, Months, NaiveDate, Weekday};
use egui::{Align, Layout, Rect, RichText, ScrollArea, Ui, UiBuilder, pos2, vec2};
use egui_phosphor::regular as icon;
use fp_model::automation::{ScheduleRow, plan_view};
use fp_model::library_search::fold;
use fp_model::log_edit::EditTarget;
use fp_model::windows::{WindowId, WindowView};
use fp_model::{Command, TemplateId};

use super::app::{Scene, ViewState};
use super::settings::note;
use super::theme;
use super::widgets::{font, font_semibold};
use super::window_frame::{self, FrameKeys, FrameSpec, FrameState};

/// The window's egui id.
pub(crate) const ID: &str = "automation-window";
/// The size it opens at (WF3).
const DEFAULT_SIZE: egui::Vec2 = vec2(1100.0, 680.0);
const MIN_SIZE: egui::Vec2 = vec2(760.0, 460.0);
/// The width of the list column (AW2).
const LIST_WIDTH: f32 = 260.0;
/// The width of the week plan and the month (AW3): the month's seven
/// columns and the weekday combos with their names.
const WEEK_WIDTH: f32 = 300.0;
const TABS_HEIGHT: f32 = 36.0;
/// The plan's heading and its footer, as a player's.
const HEADING_HEIGHT: f32 = 28.0;
const FOOTER_HEIGHT: f32 = 24.0;

const WEEKDAYS: [(Weekday, &str); 7] = [
    (Weekday::Mon, "weekday-monday"),
    (Weekday::Tue, "weekday-tuesday"),
    (Weekday::Wed, "weekday-wednesday"),
    (Weekday::Thu, "weekday-thursday"),
    (Weekday::Fri, "weekday-friday"),
    (Weekday::Sat, "weekday-saturday"),
    (Weekday::Sun, "weekday-sunday"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum AutomationTab {
    #[default]
    Templates,
    WeekAndDays,
}

/// What the window remembers between frames (never saved).
#[derive(Debug, Default)]
pub(crate) struct AutomationUi {
    pub frame: FrameState,
    tab: AutomationTab,
    search: String,
    /// The template shown (`None` or gone: see `selected_template`).
    template: Option<TemplateId>,
    /// Where the shown template stood in the list: a template deleted
    /// under it gives way to the one that takes its place (AW5).
    template_index: usize,
    /// The template name being typed.
    name_draft: Option<(TemplateId, String)>,
    /// The chosen date (`None`: today) and the month the grid shows (its
    /// first day; `None`: the date's).
    date: Option<NaiveDate>,
    month: Option<NaiveDate>,
    /// The plan shown last frame: its selection and dialog go when it
    /// changes.
    shown: Option<EditTarget>,
}

/// Opens the window, or brings it to the front un-minimised.
pub(crate) fn open(scene: &Scene<'_>, view_state: &mut ViewState) {
    let saved = scene.state.windows.get(WindowId::Automation);
    let view = WindowView {
        open: true,
        minimised: false,
        ..view_state.automation_window.frame.current(saved)
    };
    if view != *saved {
        scene.ctl.send(Command::SetWindowView {
            window: WindowId::Automation,
            view,
        });
    }
    window_frame::bring_to_front(&scene.ctx, ID);
}

/// Opens the window on `target`: a template on the Templates tab (the
/// search cleared so it shows, AW4), a date on Week and days.
pub(crate) fn open_on(scene: &Scene<'_>, view_state: &mut ViewState, target: EditTarget) {
    let st = &mut view_state.automation_window;
    match target {
        EditTarget::Template(id) => {
            st.tab = AutomationTab::Templates;
            st.template = Some(id);
            st.search.clear();
        }
        EditTarget::Date(date) => {
            st.tab = AutomationTab::WeekAndDays;
            st.date = Some(date);
            st.month = Some(first_of_month(date));
        }
    }
    open(scene, view_state);
}

/// Draws the window while it is open (never on a phone).
pub(crate) fn draw(ctx: &egui::Context, scene: &Scene<'_>, view_state: &mut ViewState) {
    let saved = scene.state.windows.get(WindowId::Automation);
    let area = match view_state.middle {
        Some(area) if saved.open && !view_state.phone_active => area,
        _ => {
            let st = &mut view_state.automation_window;
            st.frame.reset();
            if let Some(target) = st.shown.take() {
                forget(view_state, target);
            }
            return;
        }
    };
    let t = scene.i18n;
    let title = t.tr("automation-window-title");
    let spec = FrameSpec {
        id: ID,
        title: &title,
        min_size: MIN_SIZE,
        default_size: Some(DEFAULT_SIZE),
        keys: FrameKeys {
            close: "automation-window-close",
            maximise: "automation-window-maximise",
            restore: "automation-window-restore",
            minimise: "automation-window-minimise",
            expand: "automation-window-expand",
        },
    };
    let mut st = std::mem::take(&mut view_state.automation_window);
    let mut frame = std::mem::take(&mut st.frame);
    let out = window_frame::show(ctx, scene, &mut frame, saved, area, &spec, |ui, body| {
        contents(ui, scene, view_state, &mut st, body);
    });
    st.frame = frame;
    view_state.automation_window = st;
    if let Some(view) = out.send {
        scene.ctl.send(Command::SetWindowView {
            window: WindowId::Automation,
            view,
        });
    }
}

/// The selection and the dialog of a plan no longer shown go with it
/// (AR19c).
fn forget(view_state: &mut ViewState, target: EditTarget) {
    if view_state.log_selection.is_some_and(|s| !s.log) {
        view_state.log_selection = None;
    }
    if view_state
        .log_dialog
        .as_ref()
        .is_some_and(|d| d.target() == target)
    {
        view_state.log_dialog = None;
    }
}

fn contents(
    ui: &mut Ui,
    scene: &Scene<'_>,
    view_state: &mut ViewState,
    st: &mut AutomationUi,
    body: Rect,
) {
    let t = scene.i18n;
    let tabs = Rect::from_min_size(body.min, vec2(body.width(), TABS_HEIGHT));
    let mut tabs_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(tabs.shrink2(vec2(12.0, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    for (tab, key) in [
        (AutomationTab::Templates, "automation-tab-templates"),
        (AutomationTab::WeekAndDays, "automation-tab-week"),
    ] {
        if tabs_ui
            .selectable_label(st.tab == tab, RichText::new(t.tr(key)).font(font(13.0)))
            .clicked()
            && st.tab != tab
        {
            send_name(scene, st);
            st.tab = tab;
        }
    }
    let rest = Rect::from_min_max(pos2(body.left(), tabs.bottom()), body.max).shrink(12.0);
    let width = match st.tab {
        AutomationTab::Templates => LIST_WIDTH,
        AutomationTab::WeekAndDays => WEEK_WIDTH,
    };
    let left = Rect::from_min_size(rest.min, vec2(width, rest.height()));
    let right = Rect::from_min_max(pos2(left.right() + 16.0, rest.top()), rest.max);
    let mut left_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(left)
            .layout(Layout::top_down(Align::Min)),
    );
    left_ui.set_clip_rect(left.intersect(ui.clip_rect()));
    let shown = match st.tab {
        AutomationTab::Templates => templates(&mut left_ui, scene, st).map(EditTarget::Template),
        AutomationTab::WeekAndDays => {
            Some(EditTarget::Date(week_and_days(&mut left_ui, scene, st)))
        }
    };
    if st.shown != shown {
        if let Some(old) = st.shown {
            forget(view_state, old);
        }
        st.shown = shown;
    }
    let mut right_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(right)
            .layout(Layout::top_down(Align::Min)),
    );
    right_ui.set_clip_rect(right.intersect(ui.clip_rect()));
    match shown {
        Some(EditTarget::Date(date)) => date_plan(&mut right_ui, scene, view_state, date, right),
        Some(target) => plan(&mut right_ui, scene, view_state, target, right, true),
        None => {
            right_ui.label(
                RichText::new(t.tr("automation-no-templates"))
                    .font(font(13.0))
                    .color(theme::NEUTRAL_400),
            );
        }
    }
}

/// The template the list shows selected: the chosen one, else the one
/// that took the place of a deleted one, else the first (AW5).
fn selected_template(scene: &Scene<'_>, st: &mut AutomationUi) -> Option<TemplateId> {
    let list = scene.state.schedule.templates();
    let found = st
        .template
        .and_then(|id| list.iter().position(|t| t.id == id))
        .or_else(|| {
            (!list.is_empty()).then(|| st.template_index.min(list.len().saturating_sub(1)))
        });
    st.template_index = found.unwrap_or(0);
    let id = found.and_then(|i| list.get(i)).map(|t| t.id);
    st.template = id;
    id
}

/// AW2: the search, the templates, New, Duplicate, Delete and the name;
/// the template shown.
fn templates(ui: &mut Ui, scene: &Scene<'_>, st: &mut AutomationUi) -> Option<TemplateId> {
    let t = scene.i18n;
    let schedule = &scene.state.schedule;
    let selected = selected_template(scene, st);
    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
    let hint = t.tr("automation-search-hint");
    let label = t.tr("automation-search");
    let search = ui.add(
        egui::TextEdit::singleline(&mut st.search)
            .hint_text(&hint)
            .background_color(theme::NEUTRAL_800)
            .font(font(12.0))
            .desired_width(LIST_WIDTH),
    );
    search.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, label.clone()));
    let wanted = fold(st.search.trim());
    let list_height = (ui.available_height() - 120.0).max(60.0);
    let mut clicked = None;
    ScrollArea::vertical()
        .id_salt("automation-templates")
        .max_height(list_height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.set_width(LIST_WIDTH);
            for template in schedule.templates() {
                if !wanted.is_empty() && !fold(&template.name).contains(&wanted) {
                    continue;
                }
                if ui
                    .selectable_label(
                        selected == Some(template.id),
                        RichText::new(template.name.as_str()).font(font(13.0)),
                    )
                    .clicked()
                {
                    clicked = Some(template.id);
                }
            }
        });
    if let Some(id) = clicked.filter(|id| Some(*id) != selected) {
        send_name(scene, st);
        st.template = Some(id);
    }
    ui.horizontal_wrapped(|ui| {
        if ui.button(t.tr("schedule-template-new")).clicked() {
            scene.ctl.send(Command::CreateTemplate {
                name: t.tr("schedule-template-new"),
            });
        }
        if let Some(id) = selected {
            if ui.button(t.tr("schedule-template-duplicate")).clicked() {
                let name = t.tr_args(
                    "schedule-template-copy-name",
                    &[("name", template_name(scene, id).into())],
                );
                scene
                    .ctl
                    .send(Command::DuplicateTemplate { template: id, name });
            }
            if ui.button(t.tr("schedule-template-delete")).clicked() {
                scene.ctl.send(Command::DeleteTemplate(id));
            }
        }
    });
    if let Some(id) = st.template {
        rename(ui, scene, st, id);
    }
    st.template
}

/// The template's name, sent when the field loses focus.
fn rename(ui: &mut Ui, scene: &Scene<'_>, st: &mut AutomationUi, id: TemplateId) {
    let t = scene.i18n;
    let current = template_name(scene, id);
    let draft = match &mut st.name_draft {
        Some((d, text)) if *d == id => text,
        slot => &mut slot.insert((id, current.clone())).1,
    };
    let label = ui.label(RichText::new(t.tr("schedule-template-name")).font(font(12.0)));
    let response = ui
        .add(egui::TextEdit::singleline(draft).desired_width(LIST_WIDTH - 20.0))
        .labelled_by(label.id);
    if response.lost_focus() {
        send_name(scene, st);
    } else if !response.has_focus() {
        st.name_draft = None;
    }
}

/// Sends the name being typed, if it changes the template's, and forgets
/// it.
fn send_name(scene: &Scene<'_>, st: &mut AutomationUi) {
    let Some((id, draft)) = st.name_draft.take() else {
        return;
    };
    let name = draft.trim().to_owned();
    if !name.is_empty() && name != template_name(scene, id) {
        scene
            .ctl
            .send(Command::RenameTemplate { template: id, name });
    }
}

/// AW3, left: the week plan and the month; the chosen date.
fn week_and_days(ui: &mut Ui, scene: &Scene<'_>, st: &mut AutomationUi) -> NaiveDate {
    let t = scene.i18n;
    let today = scene.state.local_now.date();
    let date = st.date.unwrap_or(today);
    ScrollArea::vertical()
        .id_salt("automation-week")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            week(ui, scene);
            ui.add_space(16.0);
            heading(ui, &t.tr("settings-plans-days"));
            month_grid(ui, scene, st, date, today);
        });
    st.date.unwrap_or(today)
}

/// AW3, right: the chosen date's template and its plan; today and past
/// dates read-only.
fn date_plan(
    ui: &mut Ui,
    scene: &Scene<'_>,
    view_state: &mut ViewState,
    date: NaiveDate,
    room: Rect,
) {
    let t = scene.i18n;
    let schedule = &scene.state.schedule;
    let today = scene.state.local_now.date();
    let editable = date > today;
    let own = schedule.date_plan(date).and_then(|p| p.template);
    let weekday_text = t.tr_args(
        "schedule-date-weekday-template",
        &[(
            "name",
            schedule
                .week()
                .get(date.weekday())
                .map(|id| template_name(scene, id))
                .unwrap_or_default()
                .into(),
        )],
    );
    let mut choice = own;
    let top = ui.cursor().top();
    ui.add_enabled_ui(editable, |ui| {
        egui::ComboBox::from_label(t.tr("schedule-date-template"))
            .width(180.0)
            .selected_text(own.map_or_else(|| weekday_text.clone(), |id| template_name(scene, id)))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut choice, None, weekday_text.as_str());
                for template in schedule.templates() {
                    ui.selectable_value(&mut choice, Some(template.id), template.name.as_str());
                }
            });
    });
    if editable && choice != own {
        scene.ctl.send(Command::SetDateTemplate {
            date,
            template: choice,
        });
    }
    if date == today {
        note(ui, &t.tr("automation-today-in-log"), theme::AMBER);
    }
    ui.add_space(6.0);
    let used = ui.cursor().top() - top;
    let rest = Rect::from_min_max(pos2(room.left(), room.top() + used), room.max);
    plan(
        ui,
        scene,
        view_state,
        EditTarget::Date(date),
        rest,
        editable,
    );
}

/// The plan of `target` in `room`: its heading, the list and the Add
/// footer, disabled when it is not `editable`.
fn plan(
    ui: &mut Ui,
    scene: &Scene<'_>,
    view_state: &mut ViewState,
    target: EditTarget,
    room: Rect,
    editable: bool,
) {
    let t = scene.i18n;
    let title = match target {
        EditTarget::Template(id) => t.tr_args(
            "plan-window-template",
            &[("name", template_name(scene, id).into())],
        ),
        EditTarget::Date(date) => t.tr_args(
            "plan-window-date",
            &[("date", date.format("%Y-%m-%d").to_string().into())],
        ),
    };
    let heading_rect = Rect::from_min_size(room.min, vec2(room.width(), HEADING_HEIGHT));
    let mut heading_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(heading_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    heading_ui.label(
        RichText::new(title)
            .font(font_semibold(13.0))
            .color(theme::TEXT),
    );
    let rows = plan_view(scene.state, target);
    let template = match target {
        EditTarget::Template(id) => Some(id),
        EditTarget::Date(_) => None,
    };
    let footer_top = room.bottom() - FOOTER_HEIGHT;
    let table = Rect::from_min_max(
        pos2(room.left(), heading_rect.bottom()),
        pos2(room.right(), footer_top),
    );
    let footer = Rect::from_min_max(pos2(room.left(), footer_top), room.max);
    let add_to = add_to(scene, &rows, target);
    let mut table_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(table)
            .layout(Layout::top_down(Align::Min)),
    );
    table_ui.set_clip_rect(table.intersect(ui.clip_rect()));
    if !editable {
        table_ui.disable();
    }
    super::schedule::log_table(&mut table_ui, scene, view_state, &rows, template, false);
    let mut footer_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(footer)
            .layout(Layout::left_to_right(Align::Center)),
    );
    if !editable {
        footer_ui.disable();
    }
    super::schedule::plan_footer(&mut footer_ui, scene, view_state, target, add_to, false);
    ui.allocate_rect(room, egui::Sense::hover());
}

/// Where the plan's Add puts items: its last block that has not played.
fn add_to(
    scene: &Scene<'_>,
    rows: &[ScheduleRow],
    target: EditTarget,
) -> Option<(EditTarget, fp_model::BlockId)> {
    rows.iter()
        .rev()
        .find_map(|r| match r {
            ScheduleRow::Block { block, count, .. }
                if super::schedule::open_at_end(scene, target, *block, *count) =>
            {
                Some(*block)
            }
            _ => None,
        })
        .map(|block| (target, block))
}

/// The template's name, or "?" when it is gone.
fn template_name(scene: &Scene<'_>, id: TemplateId) -> String {
    scene
        .state
        .schedule
        .template(id)
        .map_or_else(|| "?".to_owned(), |t| t.name.clone())
}

fn heading(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .font(font_semibold(13.0))
            .color(theme::TEXT),
    );
}

/// The week plan (AU9): each weekday's template.
fn week(ui: &mut Ui, scene: &Scene<'_>) {
    let t = scene.i18n;
    let schedule = &scene.state.schedule;
    heading(ui, &t.tr("settings-plans-week"));
    for (weekday, key) in WEEKDAYS {
        let current = schedule.week().get(weekday);
        let mut choice = current;
        egui::ComboBox::from_label(RichText::new(t.tr(key)).font(font(13.0)).color(theme::TEXT))
            .width(140.0)
            .selected_text(current.map(|c| template_name(scene, c)).unwrap_or_default())
            .show_ui(ui, |ui| {
                for template in schedule.templates() {
                    ui.selectable_value(&mut choice, Some(template.id), template.name.as_str());
                }
            });
        if let Some(template) = choice
            && choice != current
        {
            scene
                .ctl
                .send(Command::SetWeekTemplate { weekday, template });
        }
    }
}

fn first_of_month(date: NaiveDate) -> NaiveDate {
    date.with_day(1).unwrap_or(date)
}

/// Previous and Next month, Today, and the month's days (Monday first);
/// the chosen date is highlighted and dates with changes are amber.
fn month_grid(
    ui: &mut Ui,
    scene: &Scene<'_>,
    st: &mut AutomationUi,
    date: NaiveDate,
    today: NaiveDate,
) {
    let t = scene.i18n;
    let month = st.month.unwrap_or_else(|| first_of_month(date));
    ui.horizontal(|ui| {
        let previous = ui
            .button(icon::CARET_LEFT)
            .on_hover_text(t.tr("schedule-date-prev-month"));
        previous.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, true, t.tr("schedule-date-prev-month"))
        });
        if previous.clicked() {
            st.month = month.checked_sub_months(Months::new(1));
        }
        ui.label(
            RichText::new(format!(
                "{} {}",
                t.tr(&format!("month-{}", month.month())),
                month.year()
            ))
            .font(font_semibold(13.0)),
        );
        let next = ui
            .button(icon::CARET_RIGHT)
            .on_hover_text(t.tr("schedule-date-next-month"));
        next.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, true, t.tr("schedule-date-next-month"))
        });
        if next.clicked() {
            st.month = month.checked_add_months(Months::new(1));
        }
        if ui.button(t.tr("schedule-date-today")).clicked() {
            st.date = Some(today);
            st.month = Some(first_of_month(today));
        }
    });
    let schedule = &scene.state.schedule;
    egui::Grid::new("automation-month")
        .num_columns(7)
        .spacing(vec2(2.0, 2.0))
        .show(ui, |ui| {
            for (_, key) in WEEKDAYS {
                let short = t.tr(&key.replacen("weekday-", "weekday-short-", 1));
                ui.label(
                    RichText::new(short)
                        .font(font(11.0))
                        .color(theme::NEUTRAL_500),
                );
            }
            ui.end_row();
            let lead = month.weekday().num_days_from_monday();
            for _ in 0..lead {
                ui.label("");
            }
            let mut day = month;
            let mut column = lead;
            while day.month() == month.month() {
                let changed = schedule.date_plan(day).is_some();
                let mut text = RichText::new(day.day().to_string()).font(font(12.0));
                if changed {
                    text = text.color(theme::AMBER);
                }
                if day == today {
                    text = text.underline();
                }
                let mut response = ui.add_sized(
                    vec2(32.0, 24.0),
                    egui::Button::selectable(day == date, text),
                );
                if changed {
                    response = response.on_hover_text(t.tr("schedule-date-changes"));
                }
                if response.clicked() {
                    st.date = Some(day);
                }
                column += 1;
                if column.is_multiple_of(7) {
                    ui.end_row();
                }
                let Some(next) = day.checked_add_days(Days::new(1)) else {
                    break;
                };
                day = next;
            }
        });
}
