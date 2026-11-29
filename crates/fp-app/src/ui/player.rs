//! One player column (spec §8.3): header, info row, transport, waveform,
//! playlist tabs, track table and footer.

use std::collections::HashMap;

use egui::{
    Align, Color32, Layout, Rect, RichText, Sense, Stroke, StrokeKind, TextureHandle, Ui,
    UiBuilder, pos2, vec2,
};
use egui_phosphor::regular as icon;
use fp_model::layout::Panel;
use fp_model::{Command, PlayMode, PlayerId, PlaylistId, TrackId};

use super::app::{DragEntry, DragTracks, FollowScroll, Scene, ViewState};
use super::format;
use super::glyphs::{self, TransportAction};
use super::header_layout;
use super::tab_strip;
use super::table;
use super::theme;
use super::view::{self, PlayerStatus, PlayerView};
use super::wave_panel::{self, WaveBadges, WavePanelInput};
use super::wave_view::{WaveKey, WaveSubject};
use super::widgets::{self, TileStyle, font, font_medium, font_semibold};

const PLAY_SIZE: f32 = 64.0;
const GAP: f32 = 6.0;
/// A player's waveform; the library's preview bar uses the same height.
pub(crate) const WAVE_HEIGHT: f32 = 56.0;
/// The waveform of a phone's Live card: lower, so two cards fit a phone.
const CARD_WAVE_HEIGHT: f32 = 44.0;
/// The Playlists screen's card (PL9): its larger waveform, its height
/// before it was first measured and the most of an upright screen it takes.
const PLAYLISTS_WAVE_HEIGHT: f32 = 72.0;
const PLAYLISTS_CARD_HEIGHT: f32 = 330.0;
/// The shortest a compact card's waveform gets (PL28).
const MIN_WAVE_HEIGHT: f32 = 20.0;
const PLAYLISTS_CARD_SHARE: f32 = 0.55;
const TABS_HEIGHT: f32 = 30.0;
/// Width of the "+" (new playlist) button at the right end of the tabs.
const ADD_TAB_WIDTH: f32 = 30.0;
/// Width of the new-playlist popup.
const NEW_PLAYLIST_POPUP_WIDTH: f32 = 220.0;
const FOOTER_HEIGHT: f32 = 24.0;

/// A player's desktop column. While `locked` (the phone's lock, PL12) its
/// fader only shows the level and its waveform does not seek.
pub(crate) fn column(
    ui: &mut Ui,
    scene: &Scene<'_>,
    view_state: &mut ViewState,
    covers: &mut HashMap<TrackId, TextureHandle>,
    index: usize,
    locked: bool,
) {
    let Some(player) = scene.state.players.get(index) else {
        return;
    };
    let id = player.id;
    // Rework AR16: while the music fill's song is on air for the Log, the
    // Log's header names the fill and shows the filler's transport state;
    // its buttons still act on the Log. The song, its meter and its
    // waveform are the filler column's.
    let fill = log_shows_fill(scene.state, id);
    let telemetry_of = |player: PlayerId| {
        scene
            .telemetry
            .players
            .iter()
            .find(|(p, _)| *p == player)
            .map(|(_, t)| *t)
            .unwrap_or_default()
    };
    let telemetry = telemetry_of(id);
    let pv = match fill {
        Some(filler) => {
            let position = telemetry_of(filler).position_secs;
            view::player_view(scene.state, filler, position, scene.time)
                .map(|pv| fill_view(scene, player, pv))
        }
        None => view::player_view(scene.state, id, telemetry.position_secs, scene.time),
    };
    let Some(mut pv) = pv else {
        return;
    };
    pv.bit_perfect = telemetry.bit_perfect;
    pv.dsd = telemetry.dsd;
    let rect = ui.available_rect_before_wrap();
    ui.painter().rect_filled(rect, 0.0, theme::COLUMN_BG);
    ui.painter().rect_stroke(
        rect,
        0.0,
        Stroke::new(1.0, theme::NEUTRAL_800),
        StrokeKind::Inside,
    );
    let mut ui = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink(1.0))
            .layout(Layout::top_down(Align::Min)),
    );
    let ui = &mut ui;
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    egui::Frame::new()
        .fill(theme::SURFACE)
        .inner_margin(10.0)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 8.0);
            header(ui, scene, view_state, id, &pv);
            top_block(
                ui,
                scene,
                covers,
                id,
                id,
                &pv,
                &telemetry,
                !locked,
                BlockSize::Desktop,
            );
            wave_sized(ui, scene, view_state, id, &pv, WAVE_HEIGHT, true, locked);
            time_row(ui, scene, &pv);
        });
    playlist_area(ui, scene, view_state, id, player.playlist);
}

/// The Log's header while the music fill plays for it: the filler's
/// transport state under the fill's name ("Music fill · Music"), with
/// nothing of the song.
fn fill_view(scene: &Scene<'_>, log: &fp_model::PlayerState, filler: PlayerView) -> PlayerView {
    let name = fp_model::automation::fill_rotation(scene.state)
        .map(|r| r.name.clone())
        .unwrap_or_default();
    PlayerView {
        title: Some(
            scene
                .i18n
                .tr_args("schedule-item-rotation", &[("name", name.into())]),
        ),
        artist: Some(String::new()),
        next_line: None,
        elapsed: 0.0,
        total: None,
        remaining: 0.0,
        end_warning: false,
        intro: None,
        intro_blink: None,
        outro: None,
        markers: view::MarkerFractions::default(),
        mode: log.mode,
        stop_after_current: scene
            .state
            .automation
            .as_ref()
            .is_some_and(|a| a.stop_at_end),
        entry_notice: None,
        bit_perfect: false,
        dsd: false,
        gain: None,
        fill: true,
        ..filler
    }
}

/// The filler, when `id` is the Log and the music fill's song is on air
/// (or paused) for it.
fn log_shows_fill(state: &fp_model::AppState, id: PlayerId) -> Option<PlayerId> {
    let a = state.automation.as_ref()?;
    let fill = fp_model::automation::fill_is_current(state) || a.paused_fill;
    (state.is_schedule(id) && fill)
        .then(|| state.filler.as_ref().map(|f| f.player))
        .flatten()
}

/// A player's playlist tabs, track table and footer, filling `ui`.
fn playlist_area(
    ui: &mut Ui,
    scene: &Scene<'_>,
    view_state: &mut ViewState,
    id: PlayerId,
    playlist: PlaylistId,
) {
    scroll_to_next_once(scene, view_state, id);
    follow_current(scene, view_state, id, playlist);
    if scene.state.is_filler(id) {
        filler_bar(ui, scene);
    } else if scene.state.is_schedule(id) {
        super::schedule::schedule_bar(ui, scene, TABS_HEIGHT);
    } else {
        tabs(ui, scene, view_state, id, playlist);
    }
    let footer_top = ui.max_rect().bottom() - footer_look(view_state.phone_active).height;
    let table_rect = Rect::from_min_max(
        ui.available_rect_before_wrap().min,
        pos2(ui.max_rect().right(), footer_top),
    );
    let mut table_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(table_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    if scene.state.is_schedule(id) {
        super::schedule::schedule_list(&mut table_ui, scene, view_state);
    } else {
        table::track_table(&mut table_ui, scene, view_state, id, playlist);
    }
    let footer_rect = Rect::from_min_max(pos2(ui.max_rect().left(), footer_top), ui.max_rect().max);
    let mut footer_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(footer_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    if scene.state.is_schedule(id) {
        super::schedule::log_footer(&mut footer_ui, scene, view_state);
    } else {
        footer(&mut footer_ui, scene, view_state, id, playlist);
    }
}

/// The phone's Playlists screen for one player (phone layout spec PL8,
/// PL9): its playlist tabs, track list and footer, and its card with a
/// larger waveform where markers are edited (PL11b). Held upright the card
/// is under the list; turned sideways it is on the right.
pub(crate) fn playlists_screen(
    ui: &mut Ui,
    scene: &Scene<'_>,
    view_state: &mut ViewState,
    covers: &mut HashMap<TrackId, TextureHandle>,
    index: usize,
    landscape: bool,
) {
    let Some(player) = scene.state.players.get(index) else {
        return;
    };
    let (id, playlist) = (player.id, player.playlist);
    let area = ui.available_rect_before_wrap();
    let used_id = ui.scope_id().with(("playlists-card-height", id.0));
    let (list, card_rect) = if landscape {
        let half = (area.width() - GAP) / 2.0;
        (
            Rect::from_min_size(area.min, vec2(half, area.height())),
            Rect::from_min_max(pos2(area.right() - half, area.top()), area.max),
        )
    } else {
        // As tall as the card was in the last frame, leaving the list room.
        let height = ui
            .data(|d| d.get_temp::<f32>(used_id))
            .unwrap_or(PLAYLISTS_CARD_HEIGHT)
            .min(area.height() * PLAYLISTS_CARD_SHARE);
        (
            Rect::from_min_max(area.min, pos2(area.right(), area.bottom() - height - GAP)),
            Rect::from_min_max(pos2(area.left(), area.bottom() - height), area.max),
        )
    };
    view_state.player_rects.push((id, area));
    let mut list_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(list)
            .id_salt(("player", id.0))
            .layout(Layout::top_down(Align::Min)),
    );
    list_ui.set_clip_rect(list.intersect(ui.clip_rect()));
    list_ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    playlist_area(&mut list_ui, scene, view_state, id, playlist);
    let mut card_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(card_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    card_ui.set_clip_rect(card_rect.intersect(ui.clip_rect()));
    // The card is compact and its waveform takes the height the rest
    // leaves (PL28), measured in the last frame; a card still taller than
    // its room scrolls.
    let rest_id = ui.scope_id().with(("playlists-card-rest", id.0));
    let room = if landscape {
        card_rect.height()
    } else {
        area.height() * PLAYLISTS_CARD_SHARE
    };
    let rest = ui
        .data(|d| d.get_temp::<f32>(rest_id))
        .unwrap_or(PLAYLISTS_CARD_HEIGHT - MIN_WAVE_HEIGHT);
    let wave = (room - rest).clamp(MIN_WAVE_HEIGHT, PLAYLISTS_WAVE_HEIGHT);
    let output = egui::ScrollArea::vertical()
        .id_salt(("playlists-card", id.0))
        .auto_shrink([false, true])
        .show(&mut card_ui, |ui| {
            card_sized(ui, scene, view_state, covers, index, wave, true);
        });
    let used = output.content_size.y;
    let measured = used - wave;
    // A new measure lays the card out again at once, not at the next idle
    // frame (a rotation, the screen just opened).
    if (measured - rest).abs() > 0.5 {
        ui.ctx().request_repaint();
    }
    ui.data_mut(|d| {
        d.insert_temp(used_id, used);
        d.insert_temp(rest_id, measured);
    });
    ui.allocate_rect(area, egui::Sense::hover());
}

/// A player's card on a phone's Live screen (phone layout spec PL4): the
/// header, the titles with the cover, the waveform as the seek bar and its
/// times, then the transport with the meter and fader; no playlist.
pub(crate) fn card(
    ui: &mut Ui,
    scene: &Scene<'_>,
    view_state: &mut ViewState,
    covers: &mut HashMap<TrackId, TextureHandle>,
    index: usize,
) {
    // Markers are edited on the Playlists screen only (PL11b).
    card_sized(
        ui,
        scene,
        view_state,
        covers,
        index,
        CARD_WAVE_HEIGHT,
        false,
    );
}

/// A player's card with a waveform `wave_height` tall, where markers are
/// edited when `markers` is set.
#[allow(clippy::too_many_arguments)]
fn card_sized(
    ui: &mut Ui,
    scene: &Scene<'_>,
    view_state: &mut ViewState,
    covers: &mut HashMap<TrackId, TextureHandle>,
    index: usize,
    wave_height: f32,
    markers: bool,
) {
    let Some(player) = scene.state.players.get(index) else {
        return;
    };
    let id = player.id;
    let Some((pv, telemetry)) = card_view(scene, id) else {
        return;
    };
    egui::Frame::new()
        .fill(theme::SURFACE)
        .stroke(Stroke::new(1.0, theme::NEUTRAL_800))
        // The same room on every side and between rows as between the
        // buttons.
        .inner_margin(egui::Margin::same(GAP as i8))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(GAP, GAP);
            let locked = super::touch::locked(scene, view_state);
            header(ui, scene, view_state, id, &pv);
            info_row(ui, scene, covers, id, &pv, &telemetry, true);
            wave_sized(ui, scene, view_state, id, &pv, wave_height, markers, locked);
            // A drag that starts on the fader moves it (PL14), unless
            // locked (PL12); one that starts elsewhere scrolls the cards.
            top_block(
                ui,
                scene,
                covers,
                id,
                id,
                &pv,
                &telemetry,
                !locked,
                BlockSize::PhoneCompact,
            );
        });
}

/// What a card shows of player `id`, with its telemetry.
fn card_view(
    scene: &Scene<'_>,
    id: PlayerId,
) -> Option<(PlayerView, fp_engine::engine::PlayerTelemetry)> {
    let telemetry = scene
        .telemetry
        .players
        .iter()
        .find(|(p, _)| *p == id)
        .map(|(_, t)| *t)
        .unwrap_or_default();
    let mut pv = view::player_view(scene.state, id, telemetry.position_secs, scene.time)?;
    pv.bit_perfect = telemetry.bit_perfect;
    pv.dsd = telemetry.dsd;
    Some((pv, telemetry))
}

/// A mini card's height: a finger-sized row and its margins (PL36).
const MINI_CARD_HEIGHT: f32 = PHONE_BUTTON + 2.0 * GAP;

/// A player as one row on a phone held on its side (PL36): its name and
/// status over the title, the remaining time, then Play/Next, Pause and
/// Stop as on its card. A tap outside the buttons opens the player on the
/// Playlists screen.
pub(crate) fn mini_card(ui: &mut Ui, scene: &Scene<'_>, view_state: &mut ViewState, index: usize) {
    let Some(player) = scene.state.players.get(index) else {
        return;
    };
    let id = player.id;
    let Some((pv, _)) = card_view(scene, id) else {
        return;
    };
    let t = scene.i18n;
    let blink = widgets::blink(scene.time);
    let available = fp_model::availability(scene.state, id);
    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), MINI_CARD_HEIGHT), Sense::hover());
    ui.painter().rect(
        rect,
        0.0,
        theme::SURFACE,
        Stroke::new(1.0, theme::NEUTRAL_800),
        StrokeKind::Inside,
    );
    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink(GAP))
            .layout(Layout::right_to_left(Align::Center)),
    );
    row.spacing_mut().item_spacing = vec2(GAP, 0.0);
    let button = vec2(PHONE_BUTTON, PHONE_BUTTON);
    // Right to left: Stop, Pause, then Play/Next.
    let paint = |action: TransportAction| {
        move |p: &egui::Painter, r: Rect, c: Color32| glyphs::paint(p, r, action, 16.0, c)
    };
    let tile = widgets::tile(
        &mut row,
        button,
        &t.tr("tip-stop"),
        available.stop,
        TileStyle::plain(),
        paint(TransportAction::Stop),
    );
    if super::touch::tapped(&row, &tile) {
        scene.ctl.send(Command::Stop(id));
    }
    let paused = pv.status == PlayerStatus::Paused;
    let pause_style = if paused {
        widgets::paused_style(blink)
    } else {
        TileStyle::plain()
    };
    let tile = widgets::tile(
        &mut row,
        button,
        &t.tr("tip-pause"),
        available.pause,
        pause_style,
        paint(TransportAction::Pause),
    );
    if super::touch::tapped(&row, &tile) {
        scene.ctl.send(Command::Pause(id));
    }
    let playing = pv.status == PlayerStatus::OnAir;
    let play_style = if paused {
        paused_play_style(blink)
    } else {
        play_button_style()
    };
    let action = if playing {
        TransportAction::Next
    } else {
        TransportAction::Play
    };
    let tile = widgets::tile(
        &mut row,
        button,
        &play_label(scene, id, playing),
        available.play,
        play_style,
        move |p, r, c| glyphs::paint(p, r, action, 22.0, c),
    );
    if super::touch::tapped(&row, &tile) {
        scene.ctl.send(Command::Play(id));
    }
    let (main, tenths) = format::countdown(pv.remaining);
    let main_font = font_medium(24.0);
    let tenths_font = font_medium(13.0);
    let main_size = widgets::tabular_size(row.painter(), &main, &main_font);
    let tenths_size = widgets::tabular_size(row.painter(), &tenths, &tenths_font);
    let (time, response) = row.allocate_exact_size(
        vec2(main_size.x + tenths_size.x, main_size.y),
        Sense::hover(),
    );
    let spoken = format!("{main}{tenths}");
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, spoken.clone()));
    widgets::paint_tabular(
        row.painter(),
        time.left_top(),
        &main,
        &main_font,
        countdown_colour(&pv),
    );
    widgets::paint_tabular(
        row.painter(),
        pos2(
            time.left() + main_size.x,
            time.bottom() - tenths_size.y - 2.0,
        ),
        &tenths,
        &tenths_font,
        theme::NEUTRAL_500,
    );
    // The rest of the row: name, status and title; a tap opens the player.
    let info = row.available_rect_before_wrap();
    let name = super::player_name(t, scene.state, id);
    let open = row.interact(
        info,
        row.scope_id().with(("mini-card", id.0)),
        Sense::click(),
    );
    let label = name.clone();
    open.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label.clone()));
    if open.clicked() {
        view_state.phone.screen = super::touch::PhoneScreen::Playlists;
        view_state.phone.playlists = Some(id);
    }
    let (dot, status) = status_look(scene, pv.status);
    let painter = row.painter_at(info);
    let top = info.top() + 4.0;
    let number = painter.layout_no_wrap(name, font_semibold(12.0), theme::TEXT);
    let number_width = number.size().x;
    painter.galley(pos2(info.left(), top), number, theme::TEXT);
    let dot_x = info.left() + number_width + 8.0;
    painter.circle_filled(pos2(dot_x, top + 7.0), 3.5, dot);
    painter.text(
        pos2(dot_x + 8.0, top + 7.0),
        egui::Align2::LEFT_CENTER,
        status.to_uppercase(),
        font(10.0),
        theme::NEUTRAL_400,
    );
    let title = pv.title.clone().unwrap_or_else(|| "—".to_owned());
    let mut job = egui::text::LayoutJob::simple_singleline(title, font(13.0), theme::TEXT);
    job.wrap = egui::text::TextWrapping::truncate_at_width(info.width().max(0.0));
    let galley = painter.layout_job(job);
    painter.galley(
        pos2(info.left(), info.bottom() - galley.size().y - 4.0),
        galley,
        theme::TEXT,
    );
}

/// The colour of a status's dot and its name.
fn status_look(scene: &Scene<'_>, status: PlayerStatus) -> (Color32, String) {
    let t = scene.i18n;
    match status {
        PlayerStatus::OnAir => (theme::ON_AIR_TEXT, t.tr("status-on-air")),
        PlayerStatus::Paused => (theme::AMBER, t.tr("status-paused")),
        PlayerStatus::Stopped => (theme::NEUTRAL_700, t.tr("status-stopped")),
    }
}

/// Play's label: Play, or Next on air (BR15: bit-perfect, at once).
fn play_label(scene: &Scene<'_>, id: PlayerId, playing: bool) -> String {
    let t = scene.i18n;
    if !playing {
        t.tr("tip-play")
    } else if fp_model::bit_perfect_player(scene.state, id) {
        t.tr("tip-next-bit-perfect")
    } else {
        t.tr("tip-next")
    }
}

/// The countdown's colour: red on the end warning's beat.
fn countdown_colour(pv: &PlayerView) -> Color32 {
    if pv.end_warning && (pv.remaining * 2.0).floor() as i64 % 2 == 1 {
        theme::ON_AIR_TEXT
    } else {
        theme::TEXT
    }
}

/// Follows the player's current entry in its table (feedback spec F18):
/// when it changes, and once the operator has left the table and tabs alone
/// for `ui.follow_current_grace_secs` (0 never follows), the tab of its
/// playlist is shown and its row scrolled to the top.
fn follow_current(scene: &Scene<'_>, view_state: &mut ViewState, id: PlayerId, shown: PlaylistId) {
    let current = scene.state.player(id).ok().and_then(|p| p.current);
    if view_state.followed.get(&id) != Some(&current) {
        view_state.followed.insert(id, current);
        match current {
            Some(entry) => {
                view_state.follow_pending.insert(id, entry);
            }
            None => {
                view_state.follow_pending.remove(&id);
            }
        }
    }
    let Some(entry) = view_state.follow_pending.get(&id).copied() else {
        return;
    };
    let grace = scene.state.config.ui.follow_current_grace_secs;
    if grace <= 0.0 {
        view_state.follow_pending.remove(&id);
        return;
    }
    let idle = view_state
        .table_touched
        .get(&id)
        .is_none_or(|t| scene.time - t >= grace);
    if !idle {
        return;
    }
    view_state.follow_pending.remove(&id);
    let Some((playlist, _)) = scene.state.playlists.find(entry) else {
        return;
    };
    if playlist != shown {
        scene.ctl.send(Command::ShowPlaylist(id, playlist));
    }
    view_state.follow_scroll.insert(
        id,
        FollowScroll {
            entry,
            align: Align::TOP,
            animated: true,
        },
    );
}

/// O7: the first time a player's column is drawn (the start of the
/// application, or a player added later), its table scrolls so that the
/// next entry is in the middle. Never again: after that the operator, and
/// the following of the current entry, own the scroll position.
fn scroll_to_next_once(scene: &Scene<'_>, view_state: &mut ViewState, id: PlayerId) {
    if !view_state.startup_scrolled.insert(id) {
        return;
    }
    if let Some(entry) = view::start_scroll_target(scene.state, id) {
        view_state.follow_scroll.insert(
            id,
            FollowScroll {
                entry,
                align: Align::Center,
                animated: false,
            },
        );
    }
}

fn small_caps(text: &str, color: Color32) -> RichText {
    RichText::new(text.to_uppercase())
        .font(font(10.0))
        .color(color)
}

fn outlined(ui: &mut Ui, text: &str, border: Color32, color: Color32) {
    outlined_with_tip(ui, text, None, border, color);
}

/// As `outlined`, with a sentence that is the badge's tooltip and
/// accessible name.
fn outlined_with_tip(ui: &mut Ui, text: &str, tip: Option<&str>, border: Color32, color: Color32) {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_uppercase(), font(10.0), color);
    let size = vec2(galley.size().x + 12.0, 18.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter()
        .rect_stroke(rect, 0.0, Stroke::new(1.0, border), StrokeKind::Inside);
    ui.painter().galley(
        pos2(rect.left() + 6.0, rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
    // A badge is named by its sentence when it has one, else by its text.
    let name = tip.unwrap_or(text).to_owned();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, name.clone()));
    if let Some(tip) = tip {
        response.on_hover_text(tip);
    }
}

/// The items of the header's left group, in drawing order. Their `rank` for
/// `header_layout::fit` is the order in which they collapse when the column
/// is narrow: the entry notice first, then "stop after", the fade badge
/// (the Next caption says it too), the DSD hold notice (nothing else shows
/// it), the state text (truncated before it goes) and the dot; the player's
/// number never.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LeftItem {
    Number,
    Dot,
    Status,
    Fading,
    StopAfter,
    EntryNotice,
    DsdHold,
}

impl LeftItem {
    fn rank(self) -> u8 {
        match self {
            Self::Number => 0,
            Self::Dot => 1,
            Self::Status => 2,
            Self::DsdHold => 3,
            Self::Fading => 4,
            Self::StopAfter => 5,
            Self::EntryNotice => 6,
        }
    }
}

/// The width `outlined` takes for `text`.
fn outlined_width(ui: &Ui, text: &str) -> f32 {
    ui.painter()
        .layout_no_wrap(text.to_uppercase(), font(10.0), theme::NEUTRAL_200)
        .size()
        .x
        + 12.0
}

fn header(
    ui: &mut Ui,
    scene: &Scene<'_>,
    view_state: &mut ViewState,
    id: PlayerId,
    pv: &PlayerView,
) {
    const SPACING: f32 = 6.0;
    const CUE_WIDTH: f32 = 50.0;
    const BP_WIDTH: f32 = 28.0;
    const STATUS_MIN_WIDTH: f32 = 30.0;
    // A point of slack, so rounding never lets two items touch.
    const SLACK: f32 = 1.0;
    let t = scene.i18n;
    // RL16: a right click on the header's background opens the panel menu;
    // the tiles, added after it, keep their own clicks. It is no Tab stop.
    let row = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 20.0));
    let background = ui.interact(row, egui::Id::unique(("player-header", id.0)), Sense::CLICK);

    // What the header shows, measured before anything is drawn, so that no
    // two items overlap (the row fits them; the lowest priority collapses).
    let number = super::player_name(t, scene.state, id);
    let (dot, status) = status_look(scene, pv.status);
    let fade_stopping = scene.state.player(id).is_ok_and(|p| p.fade_stopping());
    let fade_text = t.tr(if fade_stopping {
        "badge-fading"
    } else {
        "badge-mixing"
    });
    let stop_after_text = t.tr("badge-stop-after");
    let notice = pv.entry_notice.map(|notice| match notice {
        fp_model::EntryNotice::Repeats => (t.tr("badge-entry-repeat"), t.tr("tip-entry-repeat")),
        fp_model::EntryNotice::StopsAfter => (t.tr("badge-entry-stop"), t.tr("tip-entry-stop")),
    });
    let dsd_hold_text = t.tr("badge-dsd-hold");
    let status_text = small_caps(&status, theme::NEUTRAL_400);
    let status_width = ui
        .painter()
        .layout_no_wrap(status.to_uppercase(), font(10.0), theme::NEUTRAL_400)
        .size()
        .x;
    let mut left: Vec<(LeftItem, f32)> = vec![
        (LeftItem::Number, outlined_width(ui, &number)),
        (LeftItem::Dot, 7.0),
        // The status text truncates down to a least width before it goes.
        (LeftItem::Status, status_width.min(STATUS_MIN_WIDTH)),
    ];
    if pv.fading {
        left.push((LeftItem::Fading, outlined_width(ui, &fade_text)));
    }
    if pv.stop_after_current {
        left.push((LeftItem::StopAfter, outlined_width(ui, &stop_after_text)));
    }
    if let Some((text, _)) = &notice {
        left.push((LeftItem::EntryNotice, outlined_width(ui, text)));
    }
    if pv.dsd_holds_others {
        left.push((LeftItem::DsdHold, outlined_width(ui, &dsd_hold_text)));
    }

    let single_text = t.tr("mode-single");
    let cont_text = t.tr("mode-cont");
    let single_tip = t.tr("tip-single");
    let cont_tip = t.tr("tip-cont");
    let segments = [
        widgets::Segment {
            text: &single_text,
            label: &single_tip,
        },
        widgets::Segment {
            text: &cont_text,
            label: &cont_tip,
        },
    ];
    // B5: the BP badge exists only where the player can be bit-perfect: its
    // Main device runs bit-perfect (the telemetry terms cover a frame of lag
    // after the device changes).
    let show_bp = fp_model::bit_perfect_player(scene.state, id) || pv.bit_perfect || pv.dsd;
    let gain = pv
        .gain
        .as_ref()
        .map(|badge| GainBadgeLayout::new(ui, t, badge));
    let mut right_widths = vec![
        super::panels::header_buttons_width(scene, view_state, Panel::Player(id)),
        CUE_WIDTH,
        widgets::segmented_width(ui, &segments),
    ];
    if show_bp {
        right_widths.push(BP_WIDTH);
    }
    if let Some(gain) = &gain {
        right_widths.push(gain.width);
    }
    let right_width =
        right_widths.iter().sum::<f32>() + SPACING * (right_widths.len() as f32 - 1.0);
    let items: Vec<header_layout::Item> = left
        .iter()
        .map(|(kind, width)| header_layout::Item {
            width: *width,
            rank: kind.rank(),
        })
        .collect();
    let room = row.width() - right_width - SPACING - SLACK;
    let shown = header_layout::fit(&items, room, SPACING);
    // What the shown items leave over goes to the status text.
    let used: f32 = items
        .iter()
        .zip(&shown)
        .filter(|(_, shown)| **shown)
        .map(|(item, _)| item.width + SPACING)
        .sum::<f32>()
        - SPACING;
    let status_room = (STATUS_MIN_WIDTH + (room - used).max(0.0)).min(status_width);
    let has = |wanted: LeftItem| {
        left.iter()
            .zip(&shown)
            .any(|((kind, _), shown)| *kind == wanted && *shown)
    };

    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 20.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing = vec2(SPACING, 0.0);
            outlined(ui, &number, theme::NEUTRAL_700, theme::NEUTRAL_200);
            if has(LeftItem::Dot) {
                let (r, _) = ui.allocate_exact_size(vec2(7.0, 7.0), Sense::hover());
                ui.painter().rect_filled(r, 0.0, dot);
            }
            if has(LeftItem::Status) {
                ui.allocate_ui_with_layout(
                    vec2(status_room, 20.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.add(egui::Label::new(status_text).selectable(false).truncate());
                    },
                );
            }
            if has(LeftItem::Fading) {
                outlined(ui, &fade_text, theme::ACCENT, theme::ACCENT_300);
            }
            if has(LeftItem::StopAfter) {
                outlined(ui, &stop_after_text, theme::AMBER, theme::AMBER_TEXT);
            }
            if let Some((text, tip)) = &notice
                && has(LeftItem::EntryNotice)
            {
                outlined_with_tip(ui, text, Some(tip), theme::AMBER, theme::AMBER_TEXT);
            }
            if has(LeftItem::DsdHold) {
                outlined_with_tip(
                    ui,
                    &dsd_hold_text,
                    Some(&t.tr("tip-dsd-hold")),
                    theme::AMBER,
                    theme::AMBER_TEXT,
                );
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing = vec2(SPACING, 0.0);
                // The panel's buttons: at the right end, never collapsed. A
                // phone has none, and no empty item's spacing either.
                if !view_state.phone_active {
                    ui.scope(|ui| {
                        super::panels::header_buttons(ui, scene, view_state, Panel::Player(id))
                    });
                }
                let cue_style = if pv.cueing {
                    TileStyle {
                        fill: theme::CUE_BG,
                        border: theme::CUE,
                        content: theme::CUE,
                        ..TileStyle::plain()
                    }
                } else {
                    TileStyle {
                        content: theme::NEUTRAL_400,
                        ..TileStyle::plain()
                    }
                };
                let cue_label = t.tr("cue");
                // Without a Cue route the CUE is dimmed (spec §4.6, CA1);
                // on an on-air output its tooltip says where it goes (§5).
                let cue_tip = if fp_model::cue_on_air::cue_is_on_air(
                    scene.state,
                    fp_model::Holder::PlayerCue(id),
                ) {
                    t.tr("tip-cue-on-air")
                } else if pv.cueing || scene.state.config.outputs.player_has_cue(id) {
                    t.tr("tip-cue")
                } else {
                    t.tr("tip-cue-no-output")
                };
                if widgets::tile(
                    ui,
                    vec2(CUE_WIDTH, 20.0),
                    &cue_tip,
                    fp_model::availability(scene.state, id).cue,
                    cue_style,
                    |p, r, c| {
                        p.text(
                            r.center(),
                            egui::Align2::CENTER_CENTER,
                            format!("{} {cue_label}", glyphs::glyph_text(TransportAction::Cue)),
                            font_semibold(9.0),
                            c,
                        );
                    },
                )
                .clicked()
                {
                    scene.ctl.send(Command::ToggleCue(id));
                }
                let modes = [PlayMode::Single, PlayMode::Continuous];
                let selected = usize::from(pv.mode == PlayMode::Continuous);
                if let Some(mode) =
                    widgets::segmented(ui, egui::Id::unique(("play-mode", id)), &segments, selected)
                        .and_then(|i| modes.get(i).copied())
                {
                    scene.ctl.send(Command::SetMode(id, mode));
                }
                if show_bp {
                    let (bp, tip, on) = match fp_model::bp_badge(pv.bit_perfect, pv.dsd) {
                        fp_model::BpBadge::Off => (t.tr("badge-bp"), t.tr("tip-bp-off"), false),
                        fp_model::BpBadge::Pcm => (t.tr("badge-bp"), t.tr("tip-bp-on"), true),
                        fp_model::BpBadge::Dsd => (t.tr("badge-dsd"), t.tr("tip-dsd-on"), true),
                    };
                    widgets::tile(
                        ui,
                        vec2(BP_WIDTH, 20.0),
                        &tip,
                        false,
                        widgets::bp_tile_style(on),
                        |p, r, c| {
                            p.text(
                                r.center(),
                                egui::Align2::CENTER_CENTER,
                                &bp,
                                font_semibold(9.0),
                                c,
                            );
                        },
                    );
                }
                // N18: the gain of the source on air, left of the BP badge.
                if let Some(gain) = &gain {
                    gain.draw(ui, t);
                }
            });
        },
    );
    super::panels::header_menu(&background, scene, view_state, Panel::Player(id));
}

/// The width of the gain badge's tooltip.
const GAIN_TIP_WIDTH: f32 = 320.0;

/// The gain badge of the header (loudness normalization spec N18), measured:
/// a tile named by its tooltip, as the BP badge, with a border in its tone.
/// Its width is that of the widest gain ("-00.0 dB"), so the header does not
/// shift when the gain changes.
struct GainBadgeLayout {
    text: String,
    /// The tooltip as plain text: the tile's accessible name.
    name: String,
    tip: Vec<view::InfoLine>,
    content: Color32,
    width: f32,
}

impl GainBadgeLayout {
    fn new(ui: &Ui, t: &crate::i18n::I18n, badge: &view::GainBadge) -> Self {
        let text = widgets::tr_message(t, &badge.text);
        let name = widgets::info_text(t, &badge.tip);
        let content = match badge.tone {
            view::BadgeTone::Normal => theme::ACCENT,
            view::BadgeTone::Amber => theme::AMBER,
        };
        let measure = |text: &str| {
            ui.painter()
                .layout_no_wrap(text.to_owned(), font_semibold(9.0), content)
                .size()
                .x
        };
        let widest = widgets::tr_message(
            t,
            &view::Message {
                key: "badge-gain",
                args: vec![("gain", "\u{2212}00.0".to_owned())],
            },
        );
        Self {
            width: measure(&text).max(measure(&widest)) + 12.0,
            text,
            name,
            tip: badge.tip.clone(),
            content,
        }
    }

    fn draw(&self, ui: &mut Ui, t: &crate::i18n::I18n) {
        let response = widgets::tile_without_tooltip(
            ui,
            vec2(self.width, 20.0),
            &self.name,
            false,
            TileStyle {
                border: self.content,
                content: self.content,
                dim_when_disabled: false,
                ..TileStyle::plain()
            },
            |p, r, c| {
                p.text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    &self.text,
                    font_semibold(9.0),
                    c,
                );
            },
        );
        response.on_hover_ui(|ui| {
            ui.set_width(GAIN_TIP_WIDTH.min((ui.ctx().content_rect().width() - 16.0).max(120.0)));
            super::loudness_edit::info_block(ui, t, &self.tip);
        });
    }
}

fn cover(
    ui: &mut Ui,
    scene: &Scene<'_>,
    covers: &mut HashMap<TrackId, TextureHandle>,
    track: Option<TrackId>,
    side: f32,
) {
    let (rect, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 0.0, theme::NEUTRAL_900);
    let texture = track.and_then(|track| {
        if let Some(t) = covers.get(&track) {
            return Some(t.clone());
        }
        let media = scene.media.get(track)?;
        let png = media.cover_png.as_ref()?;
        let decoded = image::load_from_memory_with_format(png, image::ImageFormat::Png).ok()?;
        let rgba = decoded.to_rgba8();
        let size = [rgba.width() as usize, rgba.height() as usize];
        let image = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
        let handle = ui.ctx().load_texture(
            format!("cover-{}", track.0),
            image,
            egui::TextureOptions::LINEAR,
        );
        covers.insert(track, handle.clone());
        Some(handle)
    });
    match texture {
        Some(t) => {
            ui.painter().image(
                t.id(),
                rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        None => widgets::glyph(
            ui.painter(),
            rect,
            icon::VINYL_RECORD,
            side * 0.44,
            theme::TEXT.gamma_multiply(0.35),
            false,
        ),
    }
}

/// Width of the meter and fader column for meter `c`.
pub(crate) fn meter_column_width(c: &fp_model::MeterConfig) -> f32 {
    widgets::meter_width(c) + METER_FADER_GAP + widgets::FADER_WIDTH
}
/// The gap between the meter and the fader, which holds their divider with
/// room on both sides.
const METER_FADER_GAP: f32 = 10.0;
/// The divider's width.
const DIVIDER_WIDTH: f32 = 1.0;
/// Gap between the left part and the meter and fader column.
const METER_COLUMN_GAP: f32 = 6.0;
/// Vertical gap between the info row and the transport.
const ROW_GAP: f32 = 8.0;
/// The countdown's digits at full size; `widgets::countdown` shrinks them
/// to 10.5 px for a ten-hour time in a player at its minimum width, beside
/// the widest meter, EBU's, with its two rulers, and the fader with its
/// scale.
const COUNTDOWN_SIZE: f32 = 38.0;

/// How a player's top block is laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlockSize {
    /// The desktop and tablet column.
    Desktop,
    /// A phone's card (PL28–PL30): the time row over the transport, the
    /// info row being above the waveform.
    PhoneCompact,
}

/// The size of a phone's small transport buttons: a finger's (PL29).
const PHONE_BUTTON: f32 = super::touch::TARGET;
/// The smallest a phone's small buttons get on a phone too narrow for
/// [`PHONE_BUTTON`] beside the meter and fader (PL39).
const PHONE_BUTTON_MIN: f32 = 36.0;

/// The width of a phone's transport with small buttons `button` wide: Play
/// (two buttons and a gap) and three columns of small buttons.
fn phone_transport_width(button: f32) -> f32 {
    5.0 * button + 4.0 * GAP
}

/// How a phone card shares its width (PL39): the transport, and right of
/// it the meter and fader column, with the scales that fit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PhoneSplit {
    /// The small buttons' size; Play is two of them and a gap.
    button: f32,
    /// The meter's ruler and the fader's numbers.
    meter_scale: bool,
    fader_scale: bool,
    /// The gap between the meter and the fader, which holds their divider.
    gap: f32,
    /// The meter and fader column's width.
    column: f32,
}

/// The gap between a phone's meter and fader when the meter's scale needs
/// the room: the divider and a little air on each side.
const TIGHT_METER_FADER_GAP: f32 = 4.0;

/// The split of a phone card `width` wide for meter `c`: finger-sized
/// buttons, then the meter's scale and the fader's, each only if it fits
/// beside them, the meter's first. The meter's scale may bring the meter
/// closer to the fader to fit; the fader's never does. Too narrow for the
/// buttons, they shrink (down to [`PHONE_BUTTON_MIN`]) and no scale shows.
fn phone_split(width: f32, c: &fp_model::MeterConfig) -> PhoneSplit {
    let split = |meter_scale: bool, fader_scale: bool, gap: f32| PhoneSplit {
        button: PHONE_BUTTON,
        meter_scale,
        fader_scale,
        gap,
        column: widgets::compact_meter_width(c, meter_scale)
            + gap
            + widgets::compact_fader_width(fader_scale),
    };
    let room = width - phone_transport_width(PHONE_BUTTON) - METER_COLUMN_GAP;
    let fits = [
        split(true, true, METER_FADER_GAP),
        split(true, false, METER_FADER_GAP),
        split(true, false, TIGHT_METER_FADER_GAP),
        split(false, false, METER_FADER_GAP),
    ]
    .into_iter()
    .find(|s| s.column <= room);
    fits.unwrap_or_else(|| {
        let bare = split(false, false, METER_FADER_GAP);
        let left = width - bare.column - METER_COLUMN_GAP;
        PhoneSplit {
            button: ((left - 4.0 * GAP) / 5.0).clamp(PHONE_BUTTON_MIN, PHONE_BUTTON),
            ..bare
        }
    })
}
/// How much a phone's Play glyph and caption grow at most: less than the
/// button, which is wide enough for longer captions.
const PHONE_PLAY_GLYPH_SCALE: f32 = 1.4;
const PHONE_PLAY_CAPTION_SCALE: f32 = 1.35;
/// The height of the info row.
const INFO_HEIGHT: f32 = 64.0;
/// The height of a compact card's info row: two lines, no cover.
const COMPACT_INFO_HEIGHT: f32 = 40.0;

/// The info row and the transport on the left, the meter and fader column
/// on the right spanning both (feedback spec §3.2). A `phone` card has
/// finger-sized buttons, its countdown on the time row and a compact meter
/// and fader (PL29, PL30, PL39).
#[allow(clippy::too_many_arguments)]
fn top_block(
    ui: &mut Ui,
    scene: &Scene<'_>,
    covers: &mut HashMap<TrackId, TextureHandle>,
    id: PlayerId,
    // The player the transport acts on: `id`, or the Log while its header
    // shows the music fill's song (rework AR4-AR6).
    controls: PlayerId,
    pv: &PlayerView,
    telemetry: &fp_engine::engine::PlayerTelemetry,
    fader: bool,
    size: BlockSize,
) {
    let phone = (size != BlockSize::Desktop)
        .then(|| phone_split(ui.available_width(), &scene.state.config.meter));
    let height = match phone {
        Some(p) => phone_time_row_height(ui) + GAP + 2.0 * p.button + GAP,
        None => PLAY_SIZE * 2.0 + ROW_GAP,
    };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let column_width = match phone {
        Some(p) => p.column,
        None => meter_column_width(&scene.state.config.meter),
    };
    let split = (rect.right() - column_width).max(rect.left());
    // A phone's left part is as wide as its buttons, so the countdown above
    // them ends where they end (PL39); the room left goes to the gap before
    // the meter.
    let left_right = match phone {
        Some(p) => (rect.left() + phone_transport_width(p.button)).min(split - METER_COLUMN_GAP),
        None => split - METER_COLUMN_GAP,
    };
    let left = Rect::from_min_max(rect.min, pos2(left_right.max(rect.left()), rect.bottom()));
    let right = Rect::from_min_max(pos2(split, rect.top()), rect.max);
    let mut left_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(left)
            .layout(Layout::top_down(Align::Min)),
    );
    left_ui.spacing_mut().item_spacing = vec2(6.0, ROW_GAP);
    if phone.is_some() {
        // The times over the transport, so the meter and fader span both.
        left_ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        phone_time_row(&mut left_ui, scene, pv);
    } else {
        info_row(&mut left_ui, scene, covers, id, pv, telemetry, false);
    }
    let play_size = phone.map_or(PLAY_SIZE, |p| 2.0 * p.button + GAP);
    transport(
        &mut left_ui,
        scene,
        controls,
        pv,
        play_size,
        phone.is_some(),
    );
    let mut right_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(right)
            .layout(Layout::left_to_right(Align::Min)),
    );
    meter_column(&mut right_ui, scene, id, telemetry, height, fader, phone);
}

/// The height of a phone card's time row: the countdown's at full size,
/// so the row never grows past what the card allocated for it.
fn phone_time_row_height(ui: &Ui) -> f32 {
    widgets::tabular_size(ui.painter(), "0", &font_medium(COUNTDOWN_SIZE)).y
}

/// A phone card's time row, under the waveform (PL29): the elapsed time
/// and the track's total on the left, at the top, the countdown on the
/// right.
fn phone_time_row(ui: &mut Ui, scene: &Scene<'_>, pv: &PlayerView) {
    let text = view::time_text(pv.elapsed, pv.total, &scene.i18n.tr("placeholder-none"));
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), phone_time_row_height(ui)),
        // The times read with the waveform, right under it.
        Layout::left_to_right(Align::Min),
        |ui| {
            widgets::tabular_label(ui, &text, &font(14.0), theme::NEUTRAL_300);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                countdown(ui, pv);
            });
        },
    );
}

/// The level meter and the volume fader, `height` tall; the fader only
/// shows the level unless `fader`.
#[allow(clippy::too_many_arguments)]
fn meter_column(
    ui: &mut Ui,
    scene: &Scene<'_>,
    id: PlayerId,
    telemetry: &fp_engine::engine::PlayerTelemetry,
    height: f32,
    fader: bool,
    phone: Option<PhoneSplit>,
) {
    // BF7: a bit-perfect output holds the volume at 100 %; the fader is
    // drawn at the top (whatever a state not caught up yet says) and
    // disabled.
    let locked = fp_model::fader_locked(scene.state, id);
    let out = meter_fader(
        ui,
        scene,
        &telemetry.meter,
        height,
        FaderView {
            gain: scene.state.player(id).map_or(1.0, |p| p.volume),
            locked,
            enabled: !locked && fader,
            tip: "tip-volume",
        },
        phone,
    );
    if out.reset_max {
        scene.ctl.reset_meter_max(id);
    }
    if let Some(gain) = out.moved {
        scene.ctl.send(Command::SetVolume(id, gain));
    }
}

/// What a meter and fader column's fader shows.
pub(crate) struct FaderView {
    /// The level, a linear gain.
    pub gain: f32,
    /// Held at 100 % (BF7): drawn at the top, with its own tooltip.
    pub locked: bool,
    pub enabled: bool,
    /// The tooltip's message, with the level as `$db`.
    pub tip: &'static str,
}

/// What the operator did on a meter and fader column.
pub(crate) struct MeterFaderInput {
    /// The meter's maximum was clicked.
    pub reset_max: bool,
    /// The fader moved to this gain.
    pub moved: Option<f32>,
}

/// A player's meter and fader column, `height` tall: the meter reading
/// `reading`, the hairline, and the fader with its readout; a phone's
/// narrow form with `phone`. The library's preview bar draws the desktop
/// form too (track library spec LB58). [`meter_column_width`] wide on the
/// desktop.
pub(crate) fn meter_fader(
    ui: &mut Ui,
    scene: &Scene<'_>,
    reading: &fp_engine::meter::MeterReading,
    height: f32,
    f: FaderView,
    phone: Option<PhoneSplit>,
) -> MeterFaderInput {
    let t = scene.i18n;
    let gap = phone.map_or(METER_FADER_GAP, |p| p.gap);
    ui.spacing_mut().item_spacing = vec2(gap, 0.0);
    let meter = &scene.state.config.meter;
    let name = widgets::loudness_line(reading, meter)
        .map(|(value, _)| t.tr_args("meter-loudness", &[("value", value.into())]))
        .unwrap_or_else(|| t.tr("meter-label"));
    let labels = widgets::MeterLabels {
        meter: name,
        max: t.tr_args(
            "meter-max",
            &[("value", widgets::max_readout(reading.max_db).into())],
        ),
        max_tip: t.tr("tip-meter-max"),
    };
    let meter_top = ui.cursor().top();
    let reset_max = match phone {
        Some(p) => widgets::vu_compact(ui, height, reading, meter, &labels, p.meter_scale),
        None => widgets::vu(ui, height, reading, meter, &labels),
    };
    // A hairline in the gap between the meter and the fader, so the two
    // read as separate instruments (itr07 J5).
    // Centred on what shows between the two: from the meter's right edge
    // (its labels end there) to the fader's knob. On the desktop it stops
    // above the level readout under the fader, which may overhang the gap;
    // a phone's narrow readout stays clear of it, so it runs the whole
    // height, past the meter's own bottom line.
    let fader_left = ui.cursor().left();
    let meter_right = fader_left - gap;
    let divider_x = if phone.is_some() {
        meter_right + (gap - DIVIDER_WIDTH) / 2.0
    } else {
        (meter_right + widgets::fader_knob_left(fader_left) - DIVIDER_WIDTH) / 2.0
    };
    let divider_height = if phone.is_some() {
        height
    } else {
        (height - widgets::FADER_READOUT_HEIGHT).max(0.0)
    };
    ui.painter().rect_filled(
        Rect::from_min_size(
            pos2(divider_x, meter_top),
            vec2(DIVIDER_WIDTH, divider_height),
        ),
        0.0,
        theme::DIVIDER,
    );
    let db = match view::volume_db(f.gain) {
        Some(db) => t.tr_args("unit-db", &[("value", format!("{db:.1}").into())]),
        None => t.tr("volume-silent"),
    };
    let tip = if f.locked {
        t.tr("tip-volume-locked")
    } else {
        t.tr_args(f.tip, &[("db", db.into())])
    };
    let position = if f.locked {
        1.0
    } else {
        view::fader_from_gain(f.gain)
    };
    // The level in dB under the fader, on the row of the meter's loudness
    // line; a locked fader shows 0.0, dimmed.
    let readout = if f.locked {
        view::volume_readout(1.0)
    } else {
        view::volume_readout(f.gain)
    }
    .unwrap_or_else(|| t.tr("volume-readout-silent"));
    let enabled = f.enabled && !f.locked;
    let moved = ui
        .vertical(|ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let fader_height = (height - widgets::FADER_READOUT_HEIGHT).max(0.0);
            match phone {
                Some(p) => {
                    let moved = widgets::fader_compact(
                        ui,
                        fader_height,
                        position,
                        &tip,
                        enabled,
                        p.fader_scale,
                    );
                    widgets::fader_readout_compact(ui, &readout, enabled, p.fader_scale);
                    moved
                }
                None => {
                    let moved = widgets::fader(ui, fader_height, position, &tip, enabled);
                    widgets::fader_readout(ui, &readout, enabled);
                    moved
                }
            }
        })
        .inner;
    MeterFaderInput {
        reset_max,
        moved: moved.map(view::gain_from_fader),
    }
}

/// `elapsed / total` under the waveform, right-aligned, close to it.
fn time_row(ui: &mut Ui, scene: &Scene<'_>, pv: &PlayerView) {
    ui.add_space(-4.0);
    let text = view::time_text(pv.elapsed, pv.total, &scene.i18n.tr("placeholder-none"));
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 14.0),
        Layout::right_to_left(Align::Center),
        |ui| {
            widgets::tabular_label(ui, &text, &font(12.0), theme::NEUTRAL_400);
        },
    );
}

fn info_row(
    ui: &mut Ui,
    scene: &Scene<'_>,
    covers: &mut HashMap<TrackId, TextureHandle>,
    id: PlayerId,
    pv: &PlayerView,
    telemetry: &fp_engine::engine::PlayerTelemetry,
    compact: bool,
) {
    let t = scene.i18n;
    let current_track = view::shown_entry(scene.state, id)
        .filter(|_| !pv.fill)
        .and_then(|e| scene.state.playlists.entry(e))
        .map(|e| e.track);
    ui.allocate_ui_with_layout(
        vec2(
            ui.available_width(),
            if compact {
                COMPACT_INFO_HEIGHT
            } else {
                INFO_HEIGHT
            },
        ),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing = vec2(10.0, 0.0);
            let side = if compact {
                COMPACT_INFO_HEIGHT
            } else {
                INFO_HEIGHT
            };
            cover(ui, scene, covers, current_track, side);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 2.0);
                let title = pv.title.clone().unwrap_or_else(|| t.tr("no-track"));
                let artist = match (&pv.title, &pv.artist) {
                    (_, Some(artist)) => artist.clone(),
                    (Some(_), None) => t.tr("unknown-artist"),
                    (None, None) => t.tr("placeholder-none"),
                };
                if !compact {
                    ui.add(
                        egui::Label::new(
                            RichText::new(title)
                                .font(font_medium(15.0))
                                .color(theme::TEXT),
                        )
                        .selectable(false)
                        .truncate(),
                    );
                    ui.add(
                        egui::Label::new(
                            RichText::new(artist)
                                .font(font(13.0))
                                .color(theme::NEUTRAL_400),
                        )
                        .selectable(false)
                        .truncate(),
                    );
                } else {
                    // A compact card: title and artist on one line (PL28).
                    let mut job = egui::text::LayoutJob::default();
                    job.append(
                        &title,
                        0.0,
                        egui::TextFormat::simple(font_medium(15.0), theme::TEXT),
                    );
                    job.append(
                        &artist,
                        8.0,
                        egui::TextFormat::simple(font(13.0), theme::NEUTRAL_400),
                    );
                    ui.add(egui::Label::new(job).selectable(false).truncate());
                }
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
                    let (r, _) = ui.allocate_exact_size(vec2(6.0, 6.0), Sense::hover());
                    ui.painter().rect_filled(r, 0.0, theme::NEXT_TEXT);
                    if pv.cueing {
                        let cue = telemetry
                            .cue_position_secs
                            .map(format::clock)
                            .unwrap_or_default();
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            widgets::tabular_label(ui, &cue, &font(11.0), theme::CUE);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(glyphs::glyph_text(TransportAction::Cue))
                                        .font(font(11.0))
                                        .color(theme::CUE),
                                )
                                .selectable(false),
                            );
                            next_line(ui, scene, pv);
                        });
                    } else {
                        next_line(ui, scene, pv);
                    }
                });
            });
        },
    );
}

fn next_line(ui: &mut Ui, scene: &Scene<'_>, pv: &PlayerView) {
    let text = pv
        .next_line
        .clone()
        .unwrap_or_else(|| scene.i18n.tr("placeholder-none"));
    ui.add(
        egui::Label::new(
            RichText::new(text)
                .font(font(11.0))
                .color(theme::NEUTRAL_300),
        )
        .selectable(false)
        .truncate(),
    );
}

/// Draws a transport button's content in its rectangle and colour.
type PaintFn = Box<dyn Fn(&egui::Painter, Rect, Color32)>;

/// One button of the transport grid.
struct GridButton {
    tip: String,
    enabled: bool,
    style: TileStyle,
    paint: PaintFn,
    command: Command,
}

impl GridButton {
    fn new(tip: String, enabled: bool, style: TileStyle, paint: PaintFn, command: Command) -> Self {
        Self {
            tip,
            enabled,
            style,
            paint,
            command,
        }
    }
}

/// The look of the big Play / Next button (itr07 J4): flat green, no
/// outline, a white icon. Idle it starts the next track; on air it is Next,
/// in the same green. Hover, pressed, disabled and keyboard focus (the ring
/// `widgets::tile` draws) are tokens in `theme`.
pub fn play_button_style() -> TileStyle {
    TileStyle {
        fill: theme::PLAY_FILL,
        border: Color32::TRANSPARENT,
        border_width: 0.0,
        content: theme::PLAY_ICON,
        hover_fill: theme::PLAY_FILL_HOVER,
        hover_border: Color32::TRANSPARENT,
        hover_content: theme::PLAY_ICON,
        active_fill: theme::PLAY_FILL_PRESSED,
        dim_when_disabled: true,
        disabled_fill: Some(theme::PLAY_FILL_DISABLED),
    }
}

/// The Play button of a paused player: it blinks with `blink`, in phase
/// with Pause (main spec rule 6), between its green and a dim one.
pub fn paused_play_style(blink: bool) -> TileStyle {
    TileStyle {
        fill: if blink {
            theme::PLAY_FILL
        } else {
            theme::PLAY_FILL_PAUSED_DIM
        },
        ..play_button_style()
    }
}

/// The part of `r` a fade countdown still covers: anchored to the right edge
/// so the band's leading edge sweeps from left to right, like a cart's.
pub fn sweep_band(r: Rect, left: f32) -> Rect {
    let width = r.width() * left.clamp(0.0, 1.0);
    Rect::from_min_max(pos2(r.right() - width, r.top()), r.max)
}

fn transport(
    ui: &mut Ui,
    scene: &Scene<'_>,
    id: PlayerId,
    pv: &PlayerView,
    play_size: f32,
    phone: bool,
) {
    let t = scene.i18n;
    let blink = widgets::blink(scene.time);
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), play_size),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing = vec2(GAP, GAP);
            let available = fp_model::availability(scene.state, id);
            let playing = pv.status == PlayerStatus::OnAir;
            let play_label = play_label(scene, id, playing);
            let fade_stopping = scene.state.player(id).is_ok_and(|p| p.fade_stopping());
            let caption = if pv.fading {
                // As the header's badge: a fade stop fades, a crossfade mixes.
                t.tr(if fade_stopping {
                    "badge-fading"
                } else {
                    "badge-mixing"
                })
                .to_uppercase()
            } else if playing {
                t.tr("next-caption")
            } else {
                t.tr("play-caption")
            };
            // While a fade runs, the button that started it drains a line
            // from full to empty over the fade: Fade stop for a fade stop,
            // Previous for a crossfade it started, Next/Play for any other
            // crossfade or a segue overlap (the UI times it from the frame that first showed the fade; a
            // new fade (a fade stop pressed during a crossfade) restarts it,
            // on Fade stop).
            let fade_key = egui::Id::unique(("fade-started", id.0));
            let fade_left = if pv.fading {
                let (_, started) = ui.data_mut(|d| {
                    let entry =
                        d.get_temp_mut_or_insert_with(fade_key, || (pv.fade_seq, scene.time));
                    if entry.0 != pv.fade_seq {
                        *entry = (pv.fade_seq, scene.time);
                    }
                    *entry
                });
                Some(view::fade_remaining_fraction(
                    started, scene.time, pv.fade_ms,
                ))
            } else {
                ui.data_mut(|d| d.remove_temp::<(u64, f64)>(fade_key));
                None
            };
            let stop_left = fade_left.filter(|_| fade_stopping);
            // I20: the countdown sits on the button that started the fade;
            // a segue overlap, which no button started, drains on Next.
            let next_left = fade_left
                .filter(|_| !fade_stopping && pv.fade_origin != fp_model::FadeOrigin::Previous);
            let previous_left = fade_left
                .filter(|_| !fade_stopping && pv.fade_origin == fp_model::FadeOrigin::Previous);
            let mut play_style = if pv.status == PlayerStatus::Paused {
                paused_play_style(blink)
            } else {
                play_button_style()
            };
            if next_left.is_some() {
                // Next cannot be pressed while it fades, but it is the
                // button counting the fade down: keep the on-air look and
                // an undimmed icon instead of the muted disabled green.
                play_style.disabled_fill = Some(play_style.fill);
                play_style.dim_when_disabled = false;
            }
            let play_action = if playing {
                TransportAction::Next
            } else {
                TransportAction::Play
            };
            let play = widgets::tile(
                ui,
                vec2(play_size, play_size),
                &play_label,
                available.play,
                play_style,
                |p, r, c| {
                    if let Some(left) = next_left {
                        // Full strength even though Next is unavailable during a
                        // fade: the countdown must stay visible.
                        p.rect_filled(sweep_band(r, left), 0.0, theme::play_sweep());
                    }
                    // The glyph and the caption grow with the button.
                    let scale = play_size / PLAY_SIZE;
                    glyphs::paint(
                        p,
                        r.translate(vec2(0.0, -6.0 * scale)),
                        play_action,
                        28.0 * scale.min(PHONE_PLAY_GLYPH_SCALE),
                        c,
                    );
                    p.text(
                        pos2(r.center().x, r.bottom() - 12.0 * scale),
                        egui::Align2::CENTER_CENTER,
                        &caption,
                        font_semibold(8.0 * scale.min(PHONE_PLAY_CAPTION_SCALE)),
                        c,
                    );
                },
            );
            if super::touch::tapped(ui, &play) {
                scene.ctl.send(Command::Play(id));
            }
            let small = vec2((play_size - GAP) / 2.0, (play_size - GAP) / 2.0);
            let paused = pv.status == PlayerStatus::Paused;
            let pause_style = if paused {
                widgets::paused_style(blink)
            } else {
                TileStyle::plain()
            };
            let fade_style = if fade_stopping {
                TileStyle {
                    fill: theme::NEUTRAL_800,
                    content: theme::TEXT,
                    ..TileStyle::plain()
                }
            } else {
                TileStyle::plain()
            };
            let sa_style = if pv.stop_after_current {
                TileStyle {
                    fill: theme::AMBER_BG,
                    border: theme::AMBER,
                    content: theme::AMBER_TEXT,
                    ..TileStyle::plain()
                }
            } else {
                TileStyle::plain()
            };
            let sa_tip = if pv.mode == PlayMode::Single && !available.stop_after_current {
                t.tr("tip-stop-after-single")
            } else {
                t.tr("tip-stop-after")
            };
            let fade_tone = fade_style.content;
            let previous_tone = TileStyle::plain().content;
            let fade_button: PaintFn = Box::new(move |p, r, c| {
                if let Some(left) = stop_left {
                    p.rect_filled(sweep_band(r, left), 0.0, theme::sweep_tone(fade_tone));
                }
                glyphs::paint(p, r, TransportAction::FadeStop, 13.0, c);
            });
            let button = |action: TransportAction| -> PaintFn {
                Box::new(move |p, r, c| glyphs::paint(p, r, action, 13.0, c))
            };
            let previous_button: PaintFn = Box::new(move |p, r, c| {
                if let Some(left) = previous_left {
                    p.rect_filled(sweep_band(r, left), 0.0, theme::sweep_tone(previous_tone));
                }
                glyphs::paint(p, r, TransportAction::Previous, 13.0, c);
            });
            // Two rows of three (feedback spec §3.2): Previous and Restart
            // first, then Stop and Pause over Fade stop and Stop after.
            let rows: [[GridButton; 3]; 2] = [
                [
                    GridButton::new(
                        t.tr("tip-previous"),
                        available.previous,
                        TileStyle::plain(),
                        previous_button,
                        Command::Previous(id),
                    ),
                    GridButton::new(
                        t.tr("tip-stop"),
                        available.stop,
                        TileStyle::plain(),
                        button(TransportAction::Stop),
                        Command::Stop(id),
                    ),
                    GridButton::new(
                        t.tr("tip-pause"),
                        available.pause,
                        pause_style,
                        button(TransportAction::Pause),
                        Command::Pause(id),
                    ),
                ],
                [
                    GridButton::new(
                        t.tr("tip-restart"),
                        available.restart,
                        TileStyle::plain(),
                        button(TransportAction::Restart),
                        Command::Restart(id),
                    ),
                    GridButton::new(
                        t.tr("tip-fade-stop"),
                        available.fade_stop,
                        fade_style,
                        fade_button,
                        Command::FadeStop(id),
                    ),
                    GridButton::new(
                        sa_tip,
                        available.stop_after_current,
                        sa_style,
                        button(TransportAction::StopAfter),
                        Command::ToggleStopAfterCurrent(id),
                    ),
                ],
            ];
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing = vec2(GAP, GAP);
                for row in rows {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
                        for b in row {
                            let tile =
                                widgets::tile(ui, small, &b.tip, b.enabled, b.style, |p, r, c| {
                                    (b.paint)(p, r, c);
                                });
                            if super::touch::tapped(ui, &tile) {
                                scene.ctl.send(b.command);
                            }
                        }
                    });
                }
            });
            if !phone {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    countdown(ui, pv);
                });
            }
        },
    );
}

/// The remaining time, large, its tenths small; red on the end warning's
/// beat. Full size when it fits, smaller in a narrow player.
fn countdown(ui: &mut Ui, pv: &PlayerView) {
    widgets::countdown(ui, pv.remaining, countdown_colour(pv), COUNTDOWN_SIZE);
}

/// The player's waveform, `height` tall, its markers editable or not;
/// while `locked` it neither seeks nor edits markers.
#[allow(clippy::too_many_arguments)]
fn wave_sized(
    ui: &mut Ui,
    scene: &Scene<'_>,
    view_state: &mut ViewState,
    id: PlayerId,
    pv: &PlayerView,
    height: f32,
    editable_markers: bool,
    locked: bool,
) {
    // The current track, or the next one waiting while stopped.
    let entry = view::shown_entry(scene.state, id).filter(|_| !pv.fill);
    let track = entry
        .and_then(|e| scene.state.playlists.entry(e))
        .map(|e| e.track);
    let media = track.and_then(|t| scene.media.get(t));
    let input = WavePanelInput {
        key: WaveKey::Player(id),
        subject: entry.map(WaveSubject::Entry),
        track,
        media: media.as_ref(),
        total: pv.total,
        markers: pv.markers,
        mix_active: view::mix_active(scene.state, id),
        // A stopped player's position is pinned (its cue-in or its pending
        // start, rule 3a): following it would undo a zoom made to prepare
        // the next track.
        follow: pv.status != PlayerStatus::Stopped,
        badges: WaveBadges {
            intro: pv.intro,
            intro_blink: pv.intro_blink,
            outro: pv.outro,
        },
        editable_markers,
        height,
        locked,
    };
    if let Some(secs) = wave_panel::show(ui, scene, view_state, &input).seek {
        scene.ctl.send(Command::Seek(id, secs));
    }
}

fn tabs(
    ui: &mut Ui,
    scene: &Scene<'_>,
    view_state: &mut ViewState,
    id: PlayerId,
    shown: PlaylistId,
) {
    let player = scene.state.player(id).ok();
    let current_pl = player
        .and_then(|p| p.current)
        .and_then(|e| scene.state.playlists.find(e))
        .map(|(pl, _)| pl);
    let next_pl = player
        .and_then(|p| p.next)
        .and_then(|e| scene.state.playlists.find(e))
        .map(|(pl, _)| pl);
    let (strip, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), TABS_HEIGHT), Sense::hover());
    ui.painter().rect_filled(strip, 0.0, theme::NEUTRAL_900);
    // The music filler's playlist is never one of the tabs.
    let lists: Vec<&fp_model::Playlist> = scene
        .state
        .playlists
        .iter()
        .filter(|pl| !scene.state.is_automation_playlist(pl.id))
        .collect();
    let count = lists.len();
    // The tabs and their arrows share the strip with the "+" at its end.
    let tabs_area = Rect::from_min_max(
        strip.min,
        pos2(
            (strip.right() - ADD_TAB_WIDTH).max(strip.left()),
            strip.bottom(),
        ),
    );
    let l = tab_strip::layout(tabs_area.width(), count);
    let left_gap = if l.overflow {
        tab_strip::ARROW_WIDTH
    } else {
        0.0
    };
    let view = Rect::from_min_size(
        pos2(strip.left() + left_gap, strip.top()),
        vec2(l.view_width, TABS_HEIGHT),
    );
    let st = view_state.tab_scroll.entry(id).or_default();
    let key = (shown, count, l.view_width.to_bits());
    if st.revealed != Some(key) {
        if let Some(index) = lists.iter().position(|pl| pl.id == shown) {
            st.offset = tab_strip::reveal(st.offset, index, &l);
        }
        st.revealed = Some(key);
    }
    if l.overflow && ui.rect_contains_pointer(tabs_area) {
        let delta = ui.input(|i| i.smooth_scroll_delta);
        if delta != egui::Vec2::ZERO {
            st.offset -= delta.x + delta.y;
            // The wheel was for the tabs, not for the table below.
            ui.ctx()
                .input_mut(|i| i.smooth_scroll_delta = egui::Vec2::ZERO);
        }
    }
    st.offset = if l.overflow {
        tab_strip::clamp_offset(st.offset, l.content_width, l.view_width)
    } else {
        0.0
    };
    if l.overflow {
        let max = (l.content_width - l.view_width).max(0.0);
        for (direction, at, glyph, key) in [
            (-1, strip.left(), icon::CARET_LEFT, "tip-tabs-scroll-left"),
            (
                1,
                tabs_area.right() - tab_strip::ARROW_WIDTH,
                icon::CARET_RIGHT,
                "tip-tabs-scroll-right",
            ),
        ] {
            let enabled = if direction < 0 {
                st.offset > 0.0
            } else {
                st.offset < max
            };
            let area = Rect::from_min_size(
                pos2(at, strip.top()),
                vec2(tab_strip::ARROW_WIDTH, TABS_HEIGHT),
            );
            let label = scene.i18n.tr(key);
            let clicked = ui
                .scope_builder(UiBuilder::new().max_rect(area), |ui| {
                    widgets::tile(
                        ui,
                        area.size(),
                        &label,
                        enabled,
                        TileStyle {
                            border_width: 0.0,
                            ..TileStyle::plain()
                        },
                        |p, r, c| {
                            p.text(
                                r.center(),
                                egui::Align2::CENTER_CENTER,
                                glyph,
                                font(12.0),
                                c,
                            );
                        },
                    )
                })
                .inner
                .clicked();
            if clicked {
                st.offset = tab_strip::step(st.offset, direction, &l);
            }
        }
    }
    let offset = st.offset;
    for (i, pl) in lists.iter().enumerate() {
        let rect = Rect::from_min_size(
            pos2(view.left() - offset + i as f32 * l.tab_width, strip.top()),
            vec2(l.tab_width, TABS_HEIGHT),
        );
        if !rect.intersects(view) {
            continue;
        }
        let response = ui
            .interact(
                rect.intersect(view),
                ui.scope_id().with(("tab", id.0, pl.id.0)),
                Sense::click(),
            )
            .on_hover_text(&pl.name);
        let name = pl.name.clone();
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name.clone()));
        let dropping = response.dnd_hover_payload::<DragEntry>().is_some()
            || response.dnd_hover_payload::<DragTracks>().is_some();
        // egui's release takes the payload whatever its type: each kind is
        // taken only when it is the one dragged.
        if egui::DragAndDrop::has_payload_of_type::<DragEntry>(ui.ctx())
            && let Some(payload) = response.dnd_release_payload::<DragEntry>()
        {
            scene.ctl.send(Command::MoveEntry {
                entry: payload.entry,
                to: pl.id,
                index: pl.entries.len(),
            });
            view_state.drop = None;
        }
        // Library rows join the playlist at its end (track library spec §7.4).
        if let Some(payload) = response.dnd_release_payload::<DragTracks>() {
            scene.ctl.send(Command::InsertTracks {
                playlist: pl.id,
                index: pl.entries.len(),
                tracks: payload.tracks.clone(),
            });
            view_state.drop = None;
        }
        if response.clicked() {
            view_state.table_touched.insert(id, scene.time);
        }
        if response.clicked() && pl.id != shown {
            scene.ctl.send(Command::ShowPlaylist(id, pl.id));
        }
        let on = pl.id == shown;
        let painter = ui.painter().with_clip_rect(view);
        let fill = if dropping {
            theme::ACCENT_900
        } else if on {
            theme::COLUMN_BG
        } else if response.hovered() {
            theme::NEUTRAL_800
        } else {
            Color32::TRANSPARENT
        };
        painter.rect_filled(rect, 0.0, fill);
        if on || dropping {
            painter.rect_filled(
                Rect::from_min_size(rect.left_top(), vec2(rect.width(), 2.0)),
                0.0,
                theme::ACCENT,
            );
        }
        painter.rect_filled(
            Rect::from_min_size(
                pos2(rect.right() - 1.0, rect.top()),
                vec2(1.0, rect.height()),
            ),
            0.0,
            theme::NEUTRAL_800,
        );
        let color = if on || dropping {
            theme::TEXT
        } else {
            theme::NEUTRAL_500
        };
        let mut job = egui::text::LayoutJob::simple_singleline(pl.name.clone(), font(11.0), color);
        job.wrap = egui::text::TextWrapping {
            max_width: (l.tab_width - 24.0).max(8.0),
            max_rows: 1,
            break_anywhere: true,
            overflow_character: Some('…'),
        };
        let galley = painter.layout_job(job);
        let dot = if current_pl == Some(pl.id) {
            Some(theme::ON_AIR_TEXT)
        } else if next_pl == Some(pl.id) {
            Some(theme::NEXT_TEXT)
        } else {
            None
        };
        let text_w = galley.size().x.min(rect.width() - 24.0);
        let start = rect.center().x - (text_w + 12.0) / 2.0;
        if let Some(dot) = dot {
            painter.rect_filled(
                Rect::from_min_size(pos2(start, rect.center().y - 3.0), vec2(6.0, 6.0)),
                0.0,
                dot,
            );
        }
        let text_rect = Rect::from_min_size(
            pos2(start + 12.0, rect.center().y - galley.size().y / 2.0),
            vec2(text_w, galley.size().y),
        );
        painter
            .with_clip_rect(text_rect.intersect(view))
            .galley(text_rect.min, galley, color);
    }
    new_playlist_button(ui, scene, view_state, id, strip);
    let bottom = Rect::from_min_size(
        pos2(strip.left(), strip.bottom() - 1.0),
        vec2(strip.width(), 1.0),
    );
    ui.painter().rect_filled(bottom, 0.0, theme::NEUTRAL_800);
}

/// The "+" at the right end of the tab `strip` and its popup: a name, then
/// Create (or Enter) makes a playlist and shows it in this player (rule 29);
/// Escape or a click outside cancels.
/// The music filler's bar in place of the tab strip (automation spec
/// §8.1): the rotation it plays and, when nothing can be added, why.
fn filler_bar(ui: &mut Ui, scene: &Scene<'_>) {
    let t = scene.i18n;
    let Some(filler) = scene.state.filler.as_ref() else {
        return;
    };
    let (strip, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), TABS_HEIGHT), Sense::hover());
    ui.painter().rect_filled(strip, 0.0, theme::NEUTRAL_900);
    let mut bar = ui.new_child(
        UiBuilder::new()
            .max_rect(strip.shrink2(vec2(8.0, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    bar.spacing_mut().item_spacing = vec2(8.0, 0.0);
    let rotations = &scene.state.rotations;
    let default_text = t.tr_args(
        "filler-rotation-default",
        &[(
            "name",
            rotations
                .default_rotation()
                .map(|r| r.name.clone())
                .unwrap_or_default()
                .into(),
        )],
    );
    let selected = filler
        .rotation
        .and_then(|id| rotations.get(id))
        .map_or_else(|| default_text.clone(), |r| r.name.clone());
    let mut choice = filler.rotation;
    egui::ComboBox::from_label(t.tr("filler-rotation"))
        .selected_text(selected)
        .show_ui(&mut bar, |ui| {
            ui.selectable_value(&mut choice, None, default_text.as_str());
            for r in rotations.iter() {
                ui.selectable_value(&mut choice, Some(r.id), r.name.as_str());
            }
        });
    if choice != filler.rotation {
        scene.ctl.send(Command::SetFillerRotation(choice));
    }
    if filler.starved {
        bar.add(
            egui::Label::new(
                RichText::new(t.tr("filler-starved"))
                    .font(font(11.0))
                    .color(theme::AMBER),
            )
            .truncate(),
        );
    }
}

fn new_playlist_button(
    ui: &mut Ui,
    scene: &Scene<'_>,
    view_state: &mut ViewState,
    id: PlayerId,
    strip: Rect,
) {
    let t = scene.i18n;
    let area = Rect::from_min_max(pos2(strip.right() - ADD_TAB_WIDTH, strip.top()), strip.max);
    let label = t.tr("tip-new-playlist");
    let response = ui
        .scope_builder(UiBuilder::new().max_rect(area), |ui| {
            widgets::tile(
                ui,
                area.size(),
                &label,
                true,
                TileStyle {
                    border_width: 0.0,
                    ..TileStyle::plain()
                },
                |p, r, c| {
                    p.text(
                        r.center(),
                        egui::Align2::CENTER_CENTER,
                        icon::PLUS,
                        font(12.0),
                        c,
                    );
                },
            )
        })
        .inner;
    let opening = response.clicked();
    if opening {
        view_state.new_playlist.insert(id, String::new());
    }
    let name = view_state.new_playlist.entry(id).or_default();
    let hint = t.tr("new-playlist-name");
    let create = t.tr("new-playlist-create");
    egui::Popup::from_toggle_button_response(&response)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_width(NEW_PLAYLIST_POPUP_WIDTH);
            let edit = ui.add(
                egui::TextEdit::singleline(name)
                    .hint_text(hint)
                    .desired_width(f32::INFINITY),
            );
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            // Keep the focus on the name while the popup is open, so the
            // app's shortcuts do not fire under what the operator types (and
            // Escape, which closes the popup, is not read as the app's own).
            let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
            if opening || (!escape && ui.memory(|m| m.focused().is_none())) {
                edit.request_focus();
            }
            let trimmed = name.trim().to_owned();
            let clicked =
                widgets::text_button(ui, None, &create, !trimmed.is_empty(), TileStyle::plain())
                    .clicked();
            if (enter || clicked) && !trimmed.is_empty() {
                scene.ctl.send(Command::CreatePlaylistIn {
                    name: trimmed,
                    player: id,
                });
                // Like a tab click: follow-current leaves the new playlist be.
                view_state.table_touched.insert(id, scene.time);
                name.clear();
                ui.close();
            }
        });
}

fn footer(
    ui: &mut Ui,
    scene: &Scene<'_>,
    view_state: &mut ViewState,
    id: PlayerId,
    playlist: PlaylistId,
) {
    let t = scene.i18n;
    let rect = ui.max_rect();
    ui.painter().rect_filled(rect, 0.0, theme::NEUTRAL_900);
    ui.painter().rect_filled(
        Rect::from_min_size(rect.left_top(), vec2(rect.width(), 1.0)),
        0.0,
        theme::NEUTRAL_800,
    );
    let look = footer_look(view_state.phone_active);
    ui.add_space(look.inset);
    ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
    let add = t.tr("footer-add");
    let add_width = ui
        .painter()
        .layout_no_wrap(add.clone(), font(look.font), theme::NEUTRAL_300)
        .size()
        .x
        + look.tile_pad;
    if widgets::tile(
        ui,
        vec2(add_width, look.tile),
        &t.tr("tip-add"),
        true,
        TileStyle::plain(),
        |p, r, c| {
            p.text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                format!("{} {add}", icon::PLUS),
                font(look.font),
                c,
            );
        },
    )
    .clicked()
    {
        let len = scene
            .state
            .playlists
            .get(playlist)
            .map_or(0, |p| p.entries.len());
        scene.pick_files(super::app::PickTarget::Playlist {
            playlist,
            index: len,
        });
    }
    // O22: clear the played marks of this playlist, after a question. A
    // phone keeps only Add in sight and puts the rest behind ⋯ (PL11).
    if view_state.phone_active {
        footer_more(ui, scene, view_state, playlist);
    } else {
        reset_played_tile(ui, scene, view_state, playlist);
    }
    footer_totals(ui, scene, id, playlist, look);
}

/// The sizes of a playlist's footer.
#[derive(Debug, Clone, Copy)]
struct FooterLook {
    height: f32,
    /// The room before the first tile and after the totals.
    inset: f32,
    tile: f32,
    /// What a text tile adds to its text's width.
    tile_pad: f32,
    font: f32,
}

/// A phone's footer tiles: easy to hit, smaller than the transport's.
const PHONE_FOOTER_TILE: f32 = 26.0;

/// The desktop's slim footer, or a phone's with larger tiles and the
/// card's even margins (PL37).
fn footer_look(phone: bool) -> FooterLook {
    if phone {
        FooterLook {
            height: PHONE_FOOTER_TILE + 2.0 * GAP,
            inset: GAP,
            tile: PHONE_FOOTER_TILE,
            tile_pad: 20.0,
            font: 11.0,
        }
    } else {
        FooterLook {
            height: FOOTER_HEIGHT,
            inset: 10.0,
            tile: 18.0,
            tile_pad: 26.0,
            font: 10.0,
        }
    }
}

/// The footer's ⋯ tile on a phone and its menu (PL11).
fn footer_more(ui: &mut Ui, scene: &Scene<'_>, view_state: &mut ViewState, playlist: PlaylistId) {
    let t = scene.i18n;
    let response = widgets::tile(
        ui,
        vec2(PHONE_FOOTER_TILE, PHONE_FOOTER_TILE),
        &t.tr("tip-footer-more"),
        true,
        TileStyle::plain(),
        |p, r, c| {
            p.text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                icon::DOTS_THREE,
                font(14.0),
                c,
            );
        },
    );
    egui::Popup::menu(&response).show(|ui| {
        ui.set_min_width(200.0);
        let text = t.tr("tip-reset-played");
        let enabled = fp_model::can_reset_played(scene.state, playlist);
        let item = ui.add_enabled(
            enabled,
            egui::Button::new(
                RichText::new(format!(
                    "{}  {}",
                    icon::ARROW_COUNTER_CLOCKWISE,
                    t.tr("footer-reset-played")
                ))
                .font(font(15.0)),
            )
            .min_size(vec2(200.0, 44.0)),
        );
        item.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, text.clone()));
        if item.clicked() {
            view_state.confirm_reset = Some(playlist);
            ui.close();
        }
    });
}

/// The footer's Reset played tile (O22).
fn reset_played_tile(
    ui: &mut Ui,
    scene: &Scene<'_>,
    view_state: &mut ViewState,
    playlist: PlaylistId,
) {
    let t = scene.i18n;
    let reset = t.tr("footer-reset-played");
    let reset_width = ui
        .painter()
        .layout_no_wrap(reset.clone(), font(10.0), theme::NEUTRAL_300)
        .size()
        .x
        + 26.0;
    if widgets::tile(
        ui,
        vec2(reset_width, 18.0),
        &t.tr("tip-reset-played"),
        fp_model::can_reset_played(scene.state, playlist),
        TileStyle::plain(),
        |p, r, c| {
            p.text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                format!("{} {reset}", icon::ARROW_COUNTER_CLOCKWISE),
                font(10.0),
                c,
            );
        },
    )
    .clicked()
    {
        view_state.confirm_reset = Some(playlist);
    }
}

/// The footer's entry count and times, at the right.
fn footer_totals(
    ui: &mut Ui,
    scene: &Scene<'_>,
    id: PlayerId,
    playlist: PlaylistId,
    look: FooterLook,
) {
    let t = scene.i18n;
    let len = scene
        .state
        .playlists
        .get(playlist)
        .map_or(0, |p| p.entries.len());
    ui.add(
        egui::Label::new(
            RichText::new(t.tr_args("footer-count", &[("count", len.into())]))
                .font(font(look.font + 1.0))
                .color(theme::NEUTRAL_500),
        )
        .selectable(false)
        .truncate(),
    );
    let positions: Vec<(PlayerId, f64)> = scene
        .telemetry
        .players
        .iter()
        .filter_map(|(p, t)| t.position_secs.map(|s| (*p, s)))
        .collect();
    let times = view::playlist_times(scene.state, id, playlist, &positions);
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.add_space(look.inset);
        ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
        widgets::tabular_label(
            ui,
            &format::clock(times.total),
            &font(look.font + 1.0),
            theme::NEUTRAL_300,
        );
        ui.add(
            egui::Label::new(
                RichText::new(t.tr("footer-total"))
                    .font(font(look.font + 1.0))
                    .color(theme::NEUTRAL_500),
            )
            .selectable(false),
        );
        let (r, _) = ui.allocate_exact_size(vec2(1.0, 14.0), Sense::hover());
        ui.painter().rect_filled(r, 0.0, theme::NEUTRAL_800);
        widgets::tabular_label(
            ui,
            &format!("-{}", format::clock(times.remaining)),
            &font_medium(13.0),
            theme::TEXT,
        );
    });
}
