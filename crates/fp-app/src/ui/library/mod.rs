//! The library window (track library spec §7.1, LB24–LB26): a floating,
//! non-modal window over the main area with its own title bar (minimise,
//! maximise or restore, close), moved by its title bar and resized from its
//! edges. Its place and state are `AppState::library_view`; a move, resize
//! or split drag is drawn here and sent as one `Command::SetLibraryView`
//! when it ends. Under the title bar, the preview bar pre-listens the
//! selected row on the library CUE (spec §8, `preview`).

pub(crate) mod category_dialog;
pub(crate) mod confirm;
pub(crate) mod menu;
pub(crate) use menu::{mark_reviewed, move_to_category, open_in_editor};
mod preview;
pub(crate) use preview::PREVIEW_BAR_HEIGHT;
pub(crate) mod state;
mod table;
pub(crate) mod tree;

use egui::{Align, CursorIcon, Layout, Rect, Sense, Stroke, Ui, UiBuilder, Vec2, pos2, vec2};
use fp_model::library_view::{LibrarySelection, LibraryView};
use fp_model::{CategoryId, Command, TrackId};

use super::app::{Scene, ViewState};
use super::theme;
use super::window_frame::{self, FrameKeys, FrameSpec};
use state::{LibraryUi, LiveTree, Pending, Reveal};

pub(crate) use super::window_frame::TITLE_BAR_HEIGHT;
/// The least size the window is resized to.
pub(crate) const MIN_SIZE: Vec2 = vec2(480.0, 320.0);
/// The tree's width until the operator moves the splitter.
pub(crate) const DEFAULT_TREE_WIDTH: f32 = 220.0;
/// The width of the splitter between the tree and the table.
const SPLITTER: f32 = 6.0;
/// The least widths of the tree and of the table.
const MIN_TREE: f32 = 120.0;
const MIN_TABLE: f32 = 200.0;

/// The tree's width inside a body `total` points wide.
fn tree_width(width: f32, total: f32) -> f32 {
    width.min(total - SPLITTER - MIN_TABLE).max(MIN_TREE)
}

fn send(scene: &Scene<'_>, view: LibraryView) {
    scene.ctl.send(Command::SetLibraryView(Box::new(view)));
}

/// The view to build a send on: the snapshot's, with the rectangle and
/// tree width of a finished drag the snapshot does not hold yet, so that a
/// second view sent meanwhile keeps it.
pub(crate) fn current_view(saved: &LibraryView, library: &LibraryUi) -> LibraryView {
    let mut view = saved.clone();
    view.rect = library.frame.current(&saved.window()).rect;
    if let Some(pending) = &library.pending_tree {
        view.tree_width = Some(pending.value);
    }
    view
}

/// *Show in library* (track library spec §9): opens the window on the
/// category of `track` (*Uncategorised* when it has none), clears the
/// search and, once the table lists it, selects its row and scrolls to it.
pub(crate) fn show_track(scene: &Scene<'_>, view_state: &mut ViewState, track: TrackId) {
    let state = scene.state;
    let Some(found) = state.library.get(track) else {
        return;
    };
    let library = &mut view_state.library;
    let mut view = current_view(&state.library_view, library);
    let selection = match found.category {
        Some(id) if state.categories.get(id).is_some() => LibrarySelection::Category(id),
        _ => LibrarySelection::Uncategorised,
    };
    // The category is shown in the tree: its ancestors open.
    if let LibrarySelection::Category(id) = selection {
        let mut up = state.categories.get(id).and_then(|c| c.parent);
        while let Some(parent) = up {
            if !view.expanded.contains(&parent) {
                view.expanded.push(parent);
            }
            up = state.categories.get(parent).and_then(|c| c.parent);
        }
    }
    library.search.clear();
    library.reveal = Some(Reveal::new(track, selection, &state.library_view));
    send(
        scene,
        LibraryView {
            open: true,
            minimised: false,
            selection,
            ..view
        },
    );
}

/// Opens the window, or closes it (the top bar's Library tile, LB24).
pub(crate) fn toggle(scene: &Scene<'_>, library: &LibraryUi) {
    let view = current_view(&scene.state.library_view, library);
    send(
        scene,
        LibraryView {
            open: !view.open,
            ..view
        },
    );
}

/// Forgets a finished drag's value once the snapshot has moved on from the view
/// it was sent against (it then holds the drag's view, or a later one).
fn settle(library: &mut LibraryUi, saved: &LibraryView) {
    library.frame.settle(&saved.window());
    if library
        .pending_tree
        .as_ref()
        .is_some_and(|p| *p.sent_against != *saved)
    {
        library.pending_tree = None;
    }
}

/// Draws the library window while it is open (never on a phone).
pub(crate) fn draw(ctx: &egui::Context, scene: &Scene<'_>, view_state: &mut ViewState) {
    view_state.library.drawn = None;
    view_state.library.drawn_layer = None;
    let saved = &scene.state.library_view;
    let area = match view_state.middle {
        Some(area) if saved.open && !view_state.phone_active => area,
        _ => {
            let library = &mut view_state.library;
            library.frame.reset();
            library.live_tree = None;
            library.pending_tree = None;
            // The open window reports its selection again (LB34).
            library.preview_sent = None;
            return;
        }
    };
    settle(&mut view_state.library, saved);
    let title = scene.i18n.tr("library-window-title");
    let spec = FrameSpec {
        id: "library-window",
        title: &title,
        min_size: MIN_SIZE,
        default_size: None,
        keys: FrameKeys {
            close: "library-window-close",
            maximise: "library-window-maximise",
            restore: "library-window-restore",
            minimise: "library-window-minimise",
            expand: "library-window-expand",
        },
    };
    let mut frame = std::mem::take(&mut view_state.library.frame);
    let out = window_frame::show(
        ctx,
        scene,
        &mut frame,
        &saved.window(),
        area,
        &spec,
        |ui, body| {
            // The preview bar above the tree and the table (LB32); a
            // minimised window draws neither and keeps the preview (LB35).
            let bar = Rect::from_min_size(
                body.min,
                vec2(body.width(), PREVIEW_BAR_HEIGHT.min(body.height())),
            );
            let mut bar_ui = ui.new_child(
                UiBuilder::new()
                    .max_rect(bar)
                    .id_salt("library-preview")
                    .layout(Layout::top_down(Align::Min)),
            );
            bar_ui.set_clip_rect(bar.intersect(ui.clip_rect()));
            preview::preview_bar(&mut bar_ui, scene, view_state);
            let rest = Rect::from_min_max(pos2(body.left(), bar.bottom()), body.max);
            split(ui, scene, view_state, rest, tree, table);
            preview::follow_selection(scene, &mut view_state.library);
        },
    );
    view_state.library.frame = frame;
    if let Some(window) = out.send {
        let view = current_view(saved, &view_state.library).with_window(window);
        send(scene, view);
    }
    view_state.library.drawn = out.rect;
    view_state.library.drawn_layer = out.layer;
}

/// The window's body: the tree on the left and the table on the right of a
/// splitter whose place is `LibraryView::tree_width`.
fn split(
    ui: &mut Ui,
    scene: &Scene<'_>,
    view_state: &mut ViewState,
    body: Rect,
    left: impl FnOnce(&mut Ui, &Scene<'_>, &mut ViewState),
    right: impl FnOnce(&mut Ui, &Scene<'_>, &mut ViewState),
) {
    let saved = &scene.state.library_view;
    let wanted = view_state
        .library
        .live_tree
        .map(|t| t.width)
        .or(view_state.library.pending_tree.as_ref().map(|p| p.value))
        .or(saved.tree_width)
        .unwrap_or(DEFAULT_TREE_WIDTH);
    let width = tree_width(wanted, body.width());
    let tree_rect = Rect::from_min_size(body.min, vec2(width, body.height()));
    let table_rect = Rect::from_min_max(pos2(body.left() + width + SPLITTER, body.top()), body.max);
    let clip = ui.clip_rect();
    let mut tree_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(tree_rect)
            .id_salt("library-tree")
            .layout(Layout::top_down(Align::Min)),
    );
    tree_ui.set_clip_rect(tree_rect.intersect(clip));
    left(&mut tree_ui, scene, view_state);
    let mut table_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(table_rect)
            .id_salt("library-table")
            .layout(Layout::top_down(Align::Min)),
    );
    table_ui.set_clip_rect(table_rect.intersect(clip));
    right(&mut table_ui, scene, view_state);
    splitter(ui, scene, &mut view_state.library, body, width);
}

/// The splitter between the tree and the table: a drag moves it, and the
/// new width is sent when the drag ends.
fn splitter(ui: &mut Ui, scene: &Scene<'_>, library: &mut LibraryUi, body: Rect, width: f32) {
    let rect = Rect::from_min_size(
        pos2(body.left() + width, body.top()),
        vec2(SPLITTER, body.height()),
    );
    let response = ui
        .interact(rect, ui.scope_id().with("library-splitter"), Sense::drag())
        .on_hover_and_drag_cursor(CursorIcon::ResizeHorizontal);
    let colour = if response.hovered() || response.dragged() {
        theme::NEUTRAL_700
    } else {
        theme::DIVIDER
    };
    ui.painter()
        .vline(rect.center().x, rect.y_range(), Stroke::new(1.0, colour));
    if response.drag_started()
        && let Some(origin) = response
            .ctx
            .input(|i| i.pointer.press_origin())
            .or(response.interact_pointer_pos())
    {
        library.live_tree = Some(LiveTree {
            start: width,
            origin: origin.x,
            width,
        });
    }
    let Some(live) = library.live_tree.as_mut() else {
        return;
    };
    if !(response.dragged() || response.drag_stopped()) {
        return;
    }
    if let Some(pointer) = response
        .interact_pointer_pos()
        .or_else(|| response.ctx.input(|i| i.pointer.latest_pos()))
    {
        live.width = tree_width(live.start + pointer.x - live.origin, body.width());
    }
    if response.drag_stopped() {
        let (width, start) = (live.width, live.start);
        library.live_tree = None;
        if width == start {
            return;
        }
        let saved = &scene.state.library_view;
        library.pending_tree = Some(Pending {
            value: width,
            sent_against: Box::new(saved.clone()),
        });
        send(scene, current_view(saved, library));
    }
}

/// The category tree (track library spec §7.3).
fn tree(ui: &mut Ui, scene: &Scene<'_>, view_state: &mut ViewState) {
    tree::category_tree(ui, scene, view_state, tree::TreeMode::Window);
}

/// The library's dialogs (a category's name, colour and kind) and its
/// removal questions, over everything else.
pub(crate) fn dialogs(ctx: &egui::Context, scene: &Scene<'_>, view_state: &mut ViewState) {
    category_dialog::draw(ctx, scene, view_state);
    confirm::draw_confirmations(ctx, scene, view_state);
}

/// The search field, the Whole library toggle and the table (track library
/// spec §7.4, §7.5).
fn table(ui: &mut Ui, scene: &Scene<'_>, view_state: &mut ViewState) {
    table::table(ui, scene, view_state);
}

/// The category that added files join (track library spec §7.4): the
/// selected one; none (uncategorised) with *All tracks*, *Uncategorised*
/// or *Markers to review* selected.
pub(crate) fn added_category(view: &LibraryView) -> Option<CategoryId> {
    match view.selection {
        LibrarySelection::Category(id) => Some(id),
        LibrarySelection::All
        | LibrarySelection::Uncategorised
        | LibrarySelection::MarkersToReview => None,
    }
}
