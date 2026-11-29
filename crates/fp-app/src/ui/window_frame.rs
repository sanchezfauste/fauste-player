//! A floating, non-modal window over the main area (windows spec WF2): its
//! own slim title bar (title, minimise, maximise or restore, close), moved
//! by the title bar, resized from its edges and corners, kept inside the
//! area. The library window, the Music fill window and the Automation
//! window are drawn through it. A move or resize is drawn here and handed
//! back as one view to send when it ends; the caller sends it.

use egui::{
    Align, Align2, CursorIcon, Frame, Id, Layout, Rect, Response, Sense, Stroke, Ui, UiBuilder,
    Vec2, pos2, vec2,
};
use egui_phosphor::regular as icon;
use fp_model::windows::WindowView;

use super::app::Scene;
use super::panels;
use super::theme;
use super::widgets::{self, font, font_semibold};

/// The height of the title bar.
pub(crate) const TITLE_BAR_HEIGHT: f32 = 28.0;
/// The share of the area a window without a default size takes at first,
/// across and down.
const DEFAULT_SHARE: f32 = 0.7;
/// The width of the band along each edge that resizes the window.
const GRIP: f32 = 4.0;

/// What a drag on the window's frame does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Grip {
    /// The title bar: the window moves.
    Move,
    /// An edge or a corner: those edges follow the pointer.
    Resize {
        left: bool,
        right: bool,
        top: bool,
        bottom: bool,
    },
}

/// A move or resize of the window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct LiveRect {
    pub grip: Grip,
    /// The window's rectangle when the drag started.
    pub start: Rect,
    /// Where the pointer was pressed.
    pub origin: egui::Pos2,
    /// The rectangle drawn now.
    pub rect: Rect,
}

/// What a window's frame remembers between frames (never saved).
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct FrameState {
    /// A move or resize being dragged.
    pub live: Option<LiveRect>,
    /// The rectangle a finished drag sent and the view it was sent
    /// against: drawn until the snapshot's view differs from that one
    /// (it then holds the drag's rectangle, or a later change).
    pub pending: Option<(Rect, WindowView)>,
}

impl FrameState {
    /// Forgets a finished drag's rectangle once the snapshot moved on.
    pub(crate) fn settle(&mut self, saved: &WindowView) {
        if self.pending.as_ref().is_some_and(|(_, at)| at != saved) {
            self.pending = None;
        }
    }

    /// `saved` with a finished drag's rectangle the snapshot does not hold
    /// yet, so a view built on it keeps the drag.
    pub(crate) fn current(&self, saved: &WindowView) -> WindowView {
        let mut view = saved.clone();
        if let Some((rect, _)) = &self.pending {
            view.rect = Some(to_saved(*rect));
        }
        view
    }

    /// Ends any drag: the window is not drawn.
    pub(crate) fn reset(&mut self) {
        *self = FrameState::default();
    }
}

/// The Fluent keys of the title bar's buttons.
#[derive(Debug, Clone, Copy)]
pub(crate) struct FrameKeys {
    pub close: &'static str,
    pub maximise: &'static str,
    pub restore: &'static str,
    pub minimise: &'static str,
    pub expand: &'static str,
}

/// What a window is.
pub(crate) struct FrameSpec<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub min_size: Vec2,
    /// The size it opens at before the operator places it, centred; `None`
    /// takes `DEFAULT_SHARE` of the area.
    pub default_size: Option<Vec2>,
    pub keys: FrameKeys,
}

/// What a frame reports.
#[derive(Debug, Clone, Default)]
pub(crate) struct FrameOutput {
    /// The view to send: a finished move or resize, or a title bar button.
    pub send: Option<WindowView>,
    /// Where the window was drawn.
    pub rect: Option<Rect>,
    /// The window's layer: only a pointer on it is over the window.
    pub layer: Option<egui::LayerId>,
}

pub(crate) fn to_saved(rect: Rect) -> [f32; 4] {
    [rect.left(), rect.top(), rect.width(), rect.height()]
}

pub(crate) fn from_saved([x, y, w, h]: [f32; 4]) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

/// Where a window opens before the operator places it: centred in `area`,
/// at `size` or `DEFAULT_SHARE` of the area.
pub(crate) fn default_rect(area: Rect, size: Option<Vec2>) -> Rect {
    Rect::from_center_size(area.center(), size.unwrap_or(area.size() * DEFAULT_SHARE))
}

/// `rect` brought inside `area`: at least `min` (but no larger than the
/// area), then moved in until no part of it is outside.
pub(crate) fn clamp_rect(rect: Rect, area: Rect, min: Vec2) -> Rect {
    let w = rect.width().max(min.x).min(area.width().max(0.0));
    let h = rect.height().max(min.y).min(area.height().max(0.0));
    let x = rect.left().min(area.right() - w).max(area.left());
    let y = rect.top().min(area.bottom() - h).max(area.top());
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

/// The rectangle a drag of `grip` by `delta` makes of `start`, inside
/// `area`: a move keeps the size, a resize keeps the opposite edges and
/// stops at `min`.
pub(crate) fn dragged_rect(start: Rect, grip: Grip, delta: Vec2, area: Rect, min: Vec2) -> Rect {
    match grip {
        Grip::Move => clamp_rect(start.translate(delta), area, min),
        Grip::Resize {
            left,
            right,
            top,
            bottom,
        } => {
            let mut r = start;
            if left {
                r.min.x = (start.min.x + delta.x)
                    .min(start.max.x - min.x)
                    .max(area.left());
            }
            if right {
                r.max.x = (start.max.x + delta.x)
                    .max(start.min.x + min.x)
                    .min(area.right());
            }
            if top {
                r.min.y = (start.min.y + delta.y)
                    .min(start.max.y - min.y)
                    .max(area.top());
            }
            if bottom {
                r.max.y = (start.max.y + delta.y)
                    .max(start.min.y + min.y)
                    .min(area.bottom());
            }
            clamp_rect(r, area, min)
        }
    }
}

/// Moves the window `id` above the other windows (WF5).
pub(crate) fn bring_to_front(ctx: &egui::Context, id: &str) {
    let layer = egui::LayerId::new(egui::Order::Middle, Id::unique(id));
    ctx.memory_mut(|m| m.areas_mut().move_to_top(layer));
}

/// Draws the window of `saved` inside `area`, with `body` in the rectangle
/// under the title bar (not while minimised).
pub(crate) fn show(
    ctx: &egui::Context,
    scene: &Scene<'_>,
    state: &mut FrameState,
    saved: &WindowView,
    area: Rect,
    spec: &FrameSpec<'_>,
    body: impl FnOnce(&mut Ui, Rect),
) -> FrameOutput {
    state.settle(saved);
    let min = spec.min_size;
    let normal = clamp_rect(
        match (&state.live, &state.pending) {
            (Some(live), _) => live.rect,
            (None, Some((rect, _))) => *rect,
            (None, None) => saved
                .rect
                .map_or_else(|| default_rect(area, spec.default_size), from_saved),
        },
        area,
        min,
    );
    let base = if saved.maximised { area } else { normal };
    let shown = if saved.minimised {
        Rect::from_min_size(base.min, vec2(base.width(), TITLE_BAR_HEIGHT))
    } else {
        base
    };
    let mut out = FrameOutput::default();
    let response = egui::Window::new(spec.title)
        .id(Id::unique(spec.id))
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .constrain(false)
        .fixed_rect(shown)
        .frame(
            Frame::new()
                .fill(theme::SURFACE)
                .stroke(Stroke::new(1.0, theme::NEUTRAL_800))
                .inner_margin(0.0),
        )
        .show(ctx, |ui| {
            ui.set_min_size(ui.max_rect().size());
            let movable = !saved.maximised;
            if let Some(view) = title_bar(ui, scene, state, saved, spec, shown, normal, area) {
                out.send = Some(view);
            }
            if !saved.minimised {
                let rest = Rect::from_min_max(
                    pos2(shown.left(), shown.top() + TITLE_BAR_HEIGHT),
                    shown.max,
                )
                .shrink(1.0);
                body(ui, rest);
            }
            if movable
                && !saved.minimised
                && let Some(view) = edges(ui, state, saved, shown, area, min)
            {
                out.send = Some(view);
            }
        });
    out.rect = response.as_ref().map(|r| r.response.rect);
    out.layer = response.map(|r| r.response.layer_id);
    out
}

/// The title bar: the title, then minimise, maximise or restore, and close
/// (the look of a panel header's buttons). Dragging it moves the window.
#[allow(clippy::too_many_arguments)]
fn title_bar(
    ui: &mut Ui,
    scene: &Scene<'_>,
    state: &mut FrameState,
    saved: &WindowView,
    spec: &FrameSpec<'_>,
    shown: Rect,
    normal: Rect,
    area: Rect,
) -> Option<WindowView> {
    let current = &state.current(saved);
    let mut send = None;
    let bar = Rect::from_min_size(shown.min, vec2(shown.width(), TITLE_BAR_HEIGHT));
    let painter = ui.painter();
    painter.rect_filled(bar, 0.0, theme::NEUTRAL_900);
    if !current.minimised {
        painter.hline(
            bar.x_range(),
            bar.bottom() - 0.5,
            Stroke::new(1.0, theme::DIVIDER),
        );
    }
    if !current.maximised {
        let response = ui.interact(
            bar,
            ui.scope_id().with((spec.id, "title-bar")),
            Sense::drag(),
        );
        if let Some(view) = grip_drag(
            state,
            saved,
            &response,
            Grip::Move,
            normal,
            area,
            spec.min_size,
        ) {
            send = Some(view);
        }
    }
    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(bar.shrink2(vec2(10.0, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    // Painted, not a label: the window itself carries the title for
    // assistive technology.
    let buttons = 3.0 * panels::HEADER_BUTTON_SIZE + 2.0 * panels::HEADER_BUTTONS_SPACING;
    let room = Rect::from_min_max(
        pos2(bar.left() + 10.0, bar.top()),
        pos2(bar.right() - 10.0 - buttons - 8.0, bar.bottom()),
    );
    row.painter()
        .with_clip_rect(room.intersect(row.clip_rect()))
        .text(
            pos2(room.left(), room.center().y),
            Align2::LEFT_CENTER,
            spec.title,
            font_semibold(12.0),
            theme::TEXT,
        );
    row.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing = vec2(panels::HEADER_BUTTONS_SPACING, 0.0);
        let t = scene.i18n;
        let button = |ui: &mut Ui, key: &str, glyph: &str| {
            let label = t.tr(key);
            widgets::tile_without_tooltip(
                ui,
                vec2(panels::HEADER_BUTTON_SIZE, panels::HEADER_BUTTON_SIZE),
                &label,
                true,
                panels::header_button_style(),
                |p, r, c| {
                    p.text(r.center(), Align2::CENTER_CENTER, glyph, font(12.0), c);
                },
            )
            .on_hover_text(label)
            .clicked()
        };
        if button(ui, spec.keys.close, icon::X) {
            send = Some(WindowView {
                open: false,
                ..current.clone()
            });
        }
        let (key, glyph) = if current.maximised {
            (spec.keys.restore, icon::CORNERS_IN)
        } else {
            (spec.keys.maximise, icon::CORNERS_OUT)
        };
        if button(ui, key, glyph) {
            send = Some(WindowView {
                maximised: !current.maximised,
                minimised: false,
                ..current.clone()
            });
        }
        let key = if current.minimised {
            spec.keys.expand
        } else {
            spec.keys.minimise
        };
        if button(ui, key, icon::MINUS) {
            send = Some(WindowView {
                minimised: !current.minimised,
                ..current.clone()
            });
        }
    });
    send
}

/// The bands along the edges and the corners that resize the window.
fn edges(
    ui: &mut Ui,
    state: &mut FrameState,
    saved: &WindowView,
    shown: Rect,
    area: Rect,
    min: Vec2,
) -> Option<WindowView> {
    let r = shown;
    let corner = 2.0 * GRIP;
    let resize = |left, right, top, bottom| Grip::Resize {
        left,
        right,
        top,
        bottom,
    };
    // The corners last, so that they win over the edges they overlap.
    let grips = [
        (
            Rect::from_min_max(r.min, pos2(r.left() + GRIP, r.bottom())),
            resize(true, false, false, false),
            CursorIcon::ResizeHorizontal,
        ),
        (
            Rect::from_min_max(pos2(r.right() - GRIP, r.top()), r.max),
            resize(false, true, false, false),
            CursorIcon::ResizeHorizontal,
        ),
        (
            Rect::from_min_max(r.min, pos2(r.right(), r.top() + GRIP)),
            resize(false, false, true, false),
            CursorIcon::ResizeVertical,
        ),
        (
            Rect::from_min_max(pos2(r.left(), r.bottom() - GRIP), r.max),
            resize(false, false, false, true),
            CursorIcon::ResizeVertical,
        ),
        (
            Rect::from_min_size(r.min, vec2(corner, corner)),
            resize(true, false, true, false),
            CursorIcon::ResizeNwSe,
        ),
        (
            Rect::from_min_size(pos2(r.right() - corner, r.top()), vec2(corner, corner)),
            resize(false, true, true, false),
            CursorIcon::ResizeNeSw,
        ),
        (
            Rect::from_min_size(pos2(r.left(), r.bottom() - corner), vec2(corner, corner)),
            resize(true, false, false, true),
            CursorIcon::ResizeNeSw,
        ),
        (
            Rect::from_min_max(r.max - vec2(corner, corner), r.max),
            resize(false, true, false, true),
            CursorIcon::ResizeNwSe,
        ),
    ];
    let mut send = None;
    for (n, (rect, grip, cursor)) in grips.into_iter().enumerate() {
        let response = ui
            .interact(rect, ui.scope_id().with(("window-grip", n)), Sense::drag())
            .on_hover_and_drag_cursor(cursor);
        if let Some(view) = grip_drag(state, saved, &response, grip, shown, area, min) {
            send = Some(view);
        }
    }
    send
}

/// Follows a drag of the title bar or of an edge: the window is drawn where
/// the drag puts it, and a view is returned once, when the drag ends.
fn grip_drag(
    state: &mut FrameState,
    saved: &WindowView,
    response: &Response,
    grip: Grip,
    normal: Rect,
    area: Rect,
    min: Vec2,
) -> Option<WindowView> {
    if response.drag_started() {
        let origin = response
            .ctx
            .input(|i| i.pointer.press_origin())
            .or(response.interact_pointer_pos());
        if let Some(origin) = origin {
            state.live = Some(LiveRect {
                grip,
                start: normal,
                origin,
                rect: normal,
            });
        }
    }
    let live = state.live.as_mut().filter(|l| l.grip == grip)?;
    if !(response.dragged() || response.drag_stopped()) {
        return None;
    }
    let pointer = response
        .interact_pointer_pos()
        .or_else(|| response.ctx.input(|i| i.pointer.latest_pos()));
    if let Some(pointer) = pointer {
        live.rect = dragged_rect(live.start, grip, pointer - live.origin, area, min);
    }
    if !response.drag_stopped() {
        return None;
    }
    // A press without a move (a click) changes nothing.
    let (rect, start) = (live.rect, live.start);
    state.live = None;
    if rect == start {
        return None;
    }
    let current = state.current(saved);
    state.pending = Some((rect, saved.clone()));
    Some(WindowView {
        rect: Some(to_saved(rect)),
        ..current
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect {
        min: pos2(0.0, 40.0),
        max: pos2(1000.0, 740.0),
    };
    const MIN: Vec2 = vec2(480.0, 320.0);

    #[test]
    fn a_rect_off_the_area_is_moved_inside_at_least_the_least_size() {
        let r = clamp_rect(from_saved([5000.0, 5000.0, 100.0, 100.0]), AREA, MIN);
        assert_eq!(r, Rect::from_min_size(pos2(520.0, 420.0), MIN));
    }

    #[test]
    fn a_rect_larger_than_the_area_fills_it() {
        let r = clamp_rect(from_saved([-50.0, 0.0, 3000.0, 3000.0]), AREA, MIN);
        assert_eq!(r, AREA);
    }

    #[test]
    fn a_resize_stops_at_the_least_size() {
        let start = Rect::from_min_size(pos2(100.0, 100.0), vec2(600.0, 400.0));
        let grip = Grip::Resize {
            left: false,
            right: true,
            top: false,
            bottom: false,
        };
        let r = dragged_rect(start, grip, vec2(-500.0, 0.0), AREA, MIN);
        assert_eq!(r.width(), MIN.x);
        assert_eq!(r.left(), 100.0);
    }

    #[test]
    fn the_default_place_is_centred_at_the_given_size() {
        let r = default_rect(AREA, Some(vec2(900.0, 600.0)));
        assert_eq!(r.center(), AREA.center());
        assert_eq!(r.size(), vec2(900.0, 600.0));
        assert_eq!(default_rect(AREA, None).size(), AREA.size() * DEFAULT_SHARE);
    }
}
