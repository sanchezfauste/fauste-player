//! The main screen (spec §8.3). The UI reads model and telemetry snapshots
//! every frame, sends commands, and keeps only view state.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crossbeam_channel::{Receiver, Sender};
use egui::{
    Align, Color32, Key, Layout, Rect, RichText, Sense, TextureHandle, Ui, UiBuilder, vec2,
};
use fp_backends::AudioBackend;
use fp_engine::bus::BusHealth;
use fp_engine::conductor::Telemetry;
use fp_model::{
    AppState, Categories, CategoryId, Command, EntryId, KeyChord, ModelError, PlayerId, PlaylistId,
    ShortcutAction, TrackId,
};

use super::about::{self, Opener};
use super::cartwall;
use super::controller::Controller;
use super::cue_on_air;
use super::cue_window;
use super::exit_guard::{self, ExitIntent};
use super::files::audio_paths;
use super::media_browser::{self, MediaBrowser};
use super::notice;
use super::panel_layout;
use super::panels;
use super::pending;
use super::playlist_files::{self, FileOutcome};
use super::reset_played;
use super::settings::{self, SettingsDeps, SettingsState};
use super::tag_editor;
use super::theme;
use super::widgets::{self, TileStyle, font};
use crate::i18n::I18n;
use crate::platform::Platform;
use crate::services::{MediaCache, ServiceRequest};
use crate::tags::{TagJob, TagOutcome, TagWorker};

const TOP_BAR_HEIGHT: f32 = 34.0;
const STATUS_BAR_HEIGHT: f32 = 24.0;
const NOTICE_SECS: f64 = 5.0;
/// How soon a frame follows the conductor's wake (PL32).
const WAKE_WITHIN: std::time::Duration = std::time::Duration::from_millis(33);

/// The payload of a column header being dragged (feedback 2 spec O24): its
/// position in the list of columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DragColumn {
    pub index: usize,
}

/// The payload of an entry being dragged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DragEntry {
    pub entry: EntryId,
}

/// The payload of library rows being dragged (track library spec §7.4):
/// the selected tracks, in the table's order. A playlist inserts them, a
/// cart takes the first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DragTracks {
    pub tracks: Vec<TrackId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DropTarget {
    /// The player whose table shows the target: only that table draws the
    /// drop line (operator feedback 4, Q4.3).
    pub player: PlayerId,
    pub playlist: PlaylistId,
    pub index: usize,
}

/// Where files chosen in a file dialog or dropped on the window go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PickTarget {
    /// Inserted at `index` of `playlist`.
    Playlist { playlist: PlaylistId, index: usize },
    /// Added to the library, under a category (`None`: uncategorised).
    Library(Option<CategoryId>),
    /// The folder a category watches (track library spec LB19): the one
    /// path the folder dialog chose, canonical.
    WatchedFolder(CategoryId),
    /// Inserted before `index` of `block` of a date's Log or a template
    /// (rework AR17).
    Log {
        target: fp_model::log_edit::EditTarget,
        block: fp_model::BlockId,
        index: usize,
    },
}

/// Files chosen in a file dialog or dropped on the window, read on a
/// helper thread (folders become the audio files in them).
pub(crate) struct Picked {
    target: PickTarget,
    paths: Vec<PathBuf>,
}

/// A row a player's table scrolls to once its playlist is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FollowScroll {
    pub entry: EntryId,
    /// Where the row ends up: the top (following the current entry) or the
    /// middle (the next entry at start-up).
    pub align: Align,
    /// Whether the table glides to the row; start-up jumps.
    pub animated: bool,
}

/// The scroll of one player's playlist tabs.
#[derive(Default)]
pub(crate) struct TabScroll {
    pub offset: f32,
    /// The shown playlist, the tab count and the view width (as bits) the
    /// shown tab was last brought into view for; it is revealed again when
    /// this key changes.
    pub revealed: Option<(PlaylistId, usize, u32)>,
}

/// Everything the UI remembers between frames.
#[derive(Default)]
pub(crate) struct ViewState {
    /// The Log's open Add or Change time dialog (rework AR17).
    pub log_dialog: Option<super::schedule::LogDialog>,
    /// The row selected on the Log or in a popup, where Add puts items
    /// (rework AR19c).
    pub log_selection: Option<super::schedule::LogSelection>,
    /// A row just added, to bring into view once its list shows it.
    pub log_reveal: Option<(super::schedule::LogSelection, f64)>,
    /// The Music fill window (windows spec MW1).
    pub music_fill_window: super::music_fill_window::MusicFillUi,
    /// A floating window asked to open this frame (a hook, a button, a
    /// menu); opened once the scene exists.
    pub window_request: Option<fp_model::windows::WindowId>,
    /// A window shortcut pressed this frame (OW5): closes the window when
    /// it is open and in front, else opens it.
    pub window_toggle: Option<fp_model::windows::WindowId>,
    /// The Automation window (windows spec AW1).
    pub automation_window: super::automation_window::AutomationUi,
    /// A plan the Automation window is asked to show this frame.
    pub automation_request: Option<fp_model::log_edit::EditTarget>,
    /// What a phone shows (mobile spec §6); unused elsewhere.
    pub phone: super::touch::PhoneView,
    /// The phone's Music screen (phone layout spec §9), the Library tab's
    /// Device music.
    pub music: super::music::MusicView,
    /// The phone's Library tab (track library spec §11.1).
    pub phone_library: super::phone_library::PhoneLibraryView,
    /// The phone screen the last phone frame showed: leaving the Library
    /// tab stops its preview (LB45).
    pub phone_screen_seen: Option<super::touch::PhoneScreen>,
    /// The device's music, where the platform lists it (Android).
    pub media: Option<MediaBrowser>,
    /// Whether this frame draws a phone's views (no desktop panel buttons).
    pub phone_active: bool,
    /// Where this frame draws the interface (a phone: less its system
    /// bars); `None` before the first frame.
    pub area: Option<Rect>,
    /// The area between the top bar and the status bar in this frame;
    /// `None` before the first frame.
    pub middle: Option<Rect>,
    /// The library window's runtime state (track library spec §7).
    pub(crate) library: super::library::state::LibraryUi,
    /// Touch mode: rows and column headers do not drag (a finger drag
    /// scrolls).
    pub touch: bool,
    pub selection: HashMap<PlayerId, EntryId>,
    /// The Enter that set an entry as Next and may still be followed by a
    /// second one that plays it (see `playlist_keys`).
    pub(crate) enter_armed: Option<super::playlist_keys::Armed>,
    pub active_player: Option<PlayerId>,
    pub drop: Option<DropTarget>,
    pub file_drop: Option<DropTarget>,
    /// The pointer is over a track table but not on a drop target (its
    /// header, a column edge, the scroll bar, or a window over it): files
    /// dropped there are not inserted anywhere (Q4.6).
    pub file_drop_refused: bool,
    /// Where files dropped from the system go on the Log or a template or
    /// day popup (rework AR17): before `index` of `block` of the target.
    pub log_file_drop: Option<(fp_model::log_edit::EditTarget, fp_model::BlockId, usize)>,
    /// The pixel widths of each player's table columns in the last frame,
    /// in the order of `ui.table_columns`.
    pub widths: HashMap<PlayerId, Vec<f32>>,
    /// The column edge being dragged (feedback 2 spec O16).
    pub(crate) live_resize: Option<super::table::LiveResize>,
    pub rows_built: usize,
    /// The row a double-click set as next in the current burst of clicks
    /// (see `table::set_next_on_click`).
    pub(crate) set_next_sent: Option<(PlayerId, EntryId)>,
    pub settings_open: bool,
    pub about_open: bool,
    /// The close guard is asking the operator (feedback 2 spec O6).
    pub exit_guard: Option<ExitIntent>,
    /// The operator confirmed the close: let the window go.
    pub close_confirmed: bool,
    /// The pending panel is open (live settings spec §9.1).
    pub pending_open: bool,
    /// Apply now was pressed (Settings footer or the pending panel).
    pub apply_now_requested: bool,
    /// Apply now's confirmation is open (§9.3).
    pub confirm_apply_now: bool,
    /// The on-air pre-listen request the operator answered (its id): not
    /// shown again while the snapshot still holds it (on-air pre-listen
    /// spec §5).
    pub cue_answered: Option<u64>,
    /// The id of the last on-air pre-listen notice (CA5) put in the status
    /// bar.
    pub cue_notice_seen: Option<u64>,
    /// The notice about tracks an earlier version analysed is open.
    pub outdated_open: bool,
    /// Where each waveform's menu was opened, in seconds.
    pub wave_menu: HashMap<super::wave_view::WaveKey, f64>,
    /// The track whose Loudness… popup is open (loudness normalization
    /// spec N20) and the holder it was opened from, if any (a waveform's
    /// player, for its bit-perfect state).
    pub loudness_popup: Option<(TrackId, Option<fp_model::Holder>)>,
    /// When the operator last used each player's table or tabs (scroll,
    /// entry drag, row menu, tab click), in `Scene::time`.
    pub table_touched: HashMap<PlayerId, f64>,
    /// Where each table body was and how far it was scrolled in the last
    /// frame, by player (as egui keys the table's scroll state): a drag over
    /// it scrolls it from there.
    pub(crate) table_scroll: HashMap<PlayerId, super::table::TableScroll>,
    /// The same for the Log (`true`) and the Automation window's plan
    /// (`false`).
    pub(crate) log_scroll: HashMap<bool, super::table::TableScroll>,
    /// Whether the pointer has moved since files from the system began
    /// hovering the window: until then its position is stale (no pointer
    /// events come with the files on some platforms).
    pub(crate) files_pointed: bool,
    /// The current entry each player's table last saw.
    pub followed: HashMap<PlayerId, Option<EntryId>>,
    /// A current entry the table will follow once the operator's grace has
    /// passed (feedback spec F18).
    pub follow_pending: HashMap<PlayerId, EntryId>,
    /// A row the table scrolls to once its playlist is shown.
    pub follow_scroll: HashMap<PlayerId, FollowScroll>,
    /// The players whose table already had its start-up scroll to the next
    /// entry (feedback 2 spec O7); it happens once, on their first frame.
    pub startup_scrolled: HashSet<PlayerId>,
    /// Each player's CUE window: how it was opened and whether a resize
    /// waits to be sent.
    pub(crate) cue_windows: HashMap<PlayerId, super::cue_window::CueWindowUi>,
    /// Zoomed waveforms; one without a zoom shows the whole track.
    pub wave_zoom: super::wave_view::WaveZooms,
    /// A marker being dragged on a waveform, and the track it belongs to.
    pub marker_drag: Option<(super::wave_view::WaveKey, fp_model::MarkerKind, TrackId)>,
    /// A cart to open in Settings → Cartwall (`Edit…` on a cart).
    pub edit_cart: Option<(fp_model::CartPageId, usize)>,
    /// Open Settings on Audio outputs (a place that needs a route set up,
    /// such as the library's CUE).
    pub open_outputs: bool,
    /// A track whose tags the operator asked to edit (feedback 2 spec O23);
    /// the next frame opens the editor.
    pub edit_tags: Option<TrackId>,
    /// The tag editor, while it is open.
    pub(crate) tag_editor: Option<tag_editor::TagEditor>,
    /// The playlist whose Reset played waits for the operator's answer
    /// (feedback 2 spec O22).
    pub confirm_reset: Option<PlaylistId>,
    /// How far each player's playlist tabs are scrolled (feedback 2 spec
    /// O35).
    pub tab_scroll: HashMap<PlayerId, TabScroll>,
    /// The name being typed in each player's "new playlist" popup.
    pub new_playlist: HashMap<PlayerId, String>,
    /// The shown players' columns in the last frame (resizable layout spec
    /// RL11), for tests.
    pub(crate) player_rects: Vec<(PlayerId, Rect)>,
    /// The cartwall's rectangle in the last frame; `None` while hidden.
    pub(crate) cartwall_rect: Option<Rect>,
    /// A player splitter being dragged or just released (RL12).
    pub(crate) live_split: Option<super::panel_layout::LiveSplit>,
    /// The panel maximised for the moment (RL16); never saved.
    pub(crate) maximised: Option<super::panel_layout::Maximised>,
    /// The cartwall splitter being dragged or just released (RL12).
    pub(crate) cartwall_drag: Option<super::panel_layout::CartwallDrag>,
    notice: Option<(String, f64)>,
    /// Dropouts the engine counted, as the status bar alerts show them.
    dropouts: Dropouts,
}

impl ViewState {
    /// Shows `text` in the status bar for a few seconds from `time`, as a
    /// rejected command's error is shown.
    pub(crate) fn set_notice(&mut self, text: String, time: f64) {
        self.notice = Some((text, time + NOTICE_SECS));
    }
}

/// Where a dropout was counted.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum DropoutSource {
    /// Source underruns on a player (decoding did not keep up).
    Player(PlayerId),
    /// Xruns reported by an output device.
    Device(fp_engine::bus::BusKey),
}

/// The count last seen for each place that can drop out, and until when its
/// alert shows: `NOTICE_SECS` after the last increase (audit A8).
#[derive(Default)]
struct Dropouts(HashMap<DropoutSource, (u64, f64)>);

impl Dropouts {
    /// Notes this frame's counts. Counters start at zero, so a place seen
    /// for the first time with a count above zero has dropped out since the
    /// last frame we saw (a bus opened mid-session): that raises an alert.
    /// A count that fell is a new source on the player, which starts again at zero.
    fn observe(&mut self, telemetry: &Telemetry, time: f64) {
        let counts = telemetry
            .players
            .iter()
            .map(|(id, t)| (DropoutSource::Player(*id), t.underruns))
            .chain(
                telemetry
                    .buses
                    .iter()
                    .map(|b| (DropoutSource::Device(b.key.clone()), b.counters.xruns)),
            );
        for (source, count) in counts {
            match self.0.entry(source) {
                std::collections::hash_map::Entry::Vacant(v) => {
                    let until = if count > 0 {
                        time + NOTICE_SECS
                    } else {
                        f64::NEG_INFINITY
                    };
                    v.insert((count, until));
                }
                std::collections::hash_map::Entry::Occupied(mut o) => {
                    let (seen, until) = o.get_mut();
                    if count > *seen || (count < *seen && count > 0) {
                        *until = time + NOTICE_SECS;
                    }
                    *seen = count;
                }
            }
        }
    }

    /// The alerts to show at `time`, players first, in a fixed order.
    fn alerts(&self, time: f64, state: &AppState, t: &I18n) -> Vec<String> {
        let mut active: Vec<_> = self
            .0
            .iter()
            .filter(|(_, (_, until))| *until > time)
            .collect();
        active.sort_by(|a, b| a.0.cmp(b.0));
        active
            .into_iter()
            .filter_map(|(source, (count, _))| match source {
                DropoutSource::Player(id) => {
                    // A player removed meanwhile has no alert.
                    state.player(*id).ok()?;
                    let player = super::player_name(t, state, *id);
                    Some(t.tr_args(
                        "alert-underruns",
                        &[("player", player.into()), ("count", (*count).into())],
                    ))
                }
                DropoutSource::Device(device) => Some(t.tr_args(
                    "alert-xruns",
                    &[
                        ("device", device.device.clone().into()),
                        ("count", (*count).into()),
                    ],
                )),
            })
            .collect()
    }
}

/// What a frame draws from, shared by the parts of the screen.
pub(crate) struct Scene<'a> {
    pub ctl: &'a dyn Controller,
    pub i18n: &'a I18n,
    pub media: &'a MediaCache,
    /// What the analysis is doing (main spec §6.1).
    pub analysis: &'a crate::activity::AnalysisActivity,
    /// Which watched folders are in trouble (track library spec LB22).
    pub watch: &'a crate::watch::WatchStatus,
    pub state: &'a AppState,
    pub telemetry: &'a Telemetry,
    /// Seconds since start, for blinking.
    pub time: f64,
    pub ctx: egui::Context,
    /// How soon a frame follows another while something moves (adaptive
    /// frame rate spec AF6).
    pub frame_period: std::time::Duration,
    picks: &'a Sender<Picked>,
    pub files: &'a Sender<FileOutcome>,
    pub services: Option<&'a Sender<ServiceRequest>>,
    /// Pickers, links and what the system allows (mobile spec §4).
    pub platform: &'a Arc<dyn Platform>,
}

impl Scene<'_> {
    /// Opens `file` in the configured external editor `program` (EE3);
    /// never waits for it. A failure comes back as a notice.
    pub fn open_in_external_editor(&self, program: PathBuf, file: &Path) {
        playlist_files::open_in_editor(&self.ctx, self.platform, program, file, self.files.clone());
    }

    /// Asks the services thread for something. Without services (tests) or
    /// with a full queue the request is dropped: it is only a convenience.
    pub fn request(&self, request: ServiceRequest) {
        if let Some(services) = self.services {
            let _ = services.try_send(request);
        }
    }

    /// Why `track` cannot be played, with its path, for the tooltip of its
    /// warning icon; `None` when it can.
    pub fn file_tip(&self, track: TrackId) -> Option<String> {
        let track = self.state.library.get(track)?;
        let key = super::view::file_problem(track)?;
        let path = track.path.display().to_string();
        Some(self.i18n.tr_args(key, &[("path", path.into())]))
    }

    /// Why `track` cannot be played, without its path, for the row popup
    /// (which has a Path row of its own); `None` when it can.
    pub fn file_reason(&self, track: TrackId) -> Option<String> {
        let track = self.state.library.get(track)?;
        let key = match track.file_state {
            fp_model::FileState::Ok => return None,
            fp_model::FileState::Missing => "file-missing-reason",
            fp_model::FileState::Unreadable => "file-unreadable-reason",
        };
        Some(self.i18n.tr(key))
    }

    /// Sends the new list of table columns (feedback 2 spec O24), unless it
    /// is the one in use. The model repairs it (`Config::validate`).
    pub fn set_table_columns(&self, columns: Vec<fp_model::TableColumn>) {
        let mut config = self.state.config.clone();
        config.ui.table_columns = columns;
        let _ = config.validate();
        if config.ui.table_columns != self.state.config.ui.table_columns {
            self.ctl.send(Command::UpdateConfig(Box::new(config)));
        }
    }

    /// Opens the native file dialog without blocking the interface.
    pub(crate) fn pick_files(&self, target: PickTarget) {
        let tx = self.picks.clone();
        let ctx = self.ctx.clone();
        let filter = self.i18n.tr("dialog-audio-files");
        let dir = self.state.config.ui.music_dir.clone();
        let platform = self.platform.clone();
        let spawned = std::thread::Builder::new()
            .name("fp-file-dialog".to_owned())
            .spawn(move || {
                let picked = platform.pick_audio_files(&filter, dir);
                let paths = audio_paths(&picked);
                let _ = tx.send(Picked { target, paths });
                ctx.request_repaint();
            });
        if let Err(e) = spawned {
            tracing::error!(error = %e, "could not open the file dialog");
        }
    }

    /// The folder dialog for the folder `category` watches (or takes its
    /// files from, LB52), starting in the current folder or the music
    /// folder. With `canonical` the choice is canonicalised on the dialog's
    /// helper thread (no file-system call on the UI one).
    pub(crate) fn pick_watched_folder(&self, category: CategoryId, canonical: bool) {
        let tx = self.picks.clone();
        let ctx = self.ctx.clone();
        let start = self
            .state
            .categories
            .get(category)
            .and_then(|c| c.watched_folder.clone())
            .or_else(|| self.state.config.ui.music_dir.clone());
        let platform = self.platform.clone();
        let spawned = std::thread::Builder::new()
            .name("fp-folder-dialog".to_owned())
            .spawn(move || {
                let paths = platform
                    .pick_folder(start)
                    .map(|folder| {
                        if canonical {
                            super::files::canonical_path(&folder)
                        } else {
                            folder
                        }
                    })
                    .into_iter()
                    .collect();
                let _ = tx.send(Picked {
                    target: PickTarget::WatchedFolder(category),
                    paths,
                });
                ctx.request_repaint();
            });
        if let Err(e) = spawned {
            tracing::error!(error = %e, "could not open the folder dialog");
        }
    }
}

pub struct AppUi {
    ctl: Arc<dyn Controller>,
    i18n: I18n,
    media: MediaCache,
    /// What the analysis is doing, published by the services thread.
    analysis: crate::activity::ActivityCell,
    /// The watched folders in trouble, published by the services thread.
    watch: crate::watch::WatchCell,
    services: Option<Sender<ServiceRequest>>,
    pub(crate) view: ViewState,
    covers: HashMap<TrackId, TextureHandle>,
    covers_version: u64,
    picks_tx: Sender<Picked>,
    picks_rx: Receiver<Picked>,
    files_tx: Sender<FileOutcome>,
    files_rx: Receiver<FileOutcome>,
    themed: bool,
    /// The frame rate in use while something moves (adaptive frame rate
    /// spec AF3-AF5).
    rate: super::view::AdaptiveRate,
    /// Whether the renderer draws in software (AF2).
    software_renderer: bool,
    /// The cost of the frame before this one, from eframe (AF1).
    frame_cost: Option<f32>,
    /// Whether the last frame was drawn at the animation rate (AF3).
    last_moving: bool,
    #[cfg(feature = "test-hooks")]
    fail_next_frame: bool,
    /// Where the frame clock is in its second, in place of the wall clock
    /// (tests: an idle wait that does not depend on when they run).
    #[cfg(feature = "test-hooks")]
    clock_millis: Option<u32>,
    settings: SettingsState,
    settings_shown: bool,
    /// Whether the start-up check for outdated analyses has run.
    outdated_checked: bool,
    /// How many tracks an earlier version analysed, per model snapshot.
    outdated: crate::services::OutdatedCount,
    /// Tracks waiting for a loudness measurement (Settings > Loudness).
    unmeasured: crate::services::UnmeasuredCount,
    /// The egui context, once the first frame has run.
    ctx: Option<egui::Context>,
    /// Imports asked for before the first frame.
    pending_imports: Vec<PathBuf>,
    /// Playlists handed over by a second start of the application.
    inbox: Option<Receiver<PathBuf>>,
    /// The `config.ui.language` the interface strings follow.
    language: Option<Option<String>>,
    backends: Vec<Arc<dyn AudioBackend>>,
    service_faults: Option<Arc<std::sync::atomic::AtomicU64>>,
    /// The installed third-party notices, found at start-up.
    notices: Option<PathBuf>,
    /// Replaces `Platform::open_url` in the About window (tests).
    opener: Option<Opener>,
    platform: Arc<dyn Platform>,
    /// Where the platform's pickers ask for music (Android, mobile spec
    /// MB7), and what its window remembers.
    media_browser: Option<(MediaBrowser, media_browser::BrowseView)>,
    /// Touch mode (mobile spec §6): the layout follows the screen.
    touch: bool,
    /// The MIDI service's handle (Settings > MIDI), when it started.
    #[cfg(not(target_os = "android"))]
    midi: Option<fp_control::service::MidiHandle>,
    /// The remote servers' state (Settings > Remote), when they started.
    #[cfg(not(target_os = "android"))]
    remote_status: Option<Arc<arc_swap::ArcSwap<fp_remote::RemoteStatus>>>,
    /// Reads and writes tags off the interface thread; started by the first
    /// use of the tag editor.
    tag_worker: Option<TagWorker>,
    /// The image the operator chose for a cover (or `None`: the dialog was
    /// closed), from the dialog's helper thread.
    cover_picks_tx: Sender<CoverPick>,
    cover_picks_rx: Receiver<CoverPick>,
    /// Counts the openings of the tag editor.
    tag_sessions: u64,
    /// The last *Look for changed files* pass whose count was told
    /// (EE7.5).
    changed_told: Option<u64>,
    /// Stands in for the native image dialog in tests.
    #[cfg(feature = "test-hooks")]
    cover_picker: Option<CoverPicker>,
}

/// The answer of the image dialog: the track, the editor session that opened
/// it, and the chosen file (`None` if the dialog was closed).
type CoverPick = (TrackId, u64, Option<PathBuf>);

/// Chooses an image file; runs on the dialog's helper thread.
type CoverPicker = Arc<dyn Fn() -> Option<PathBuf> + Send + Sync>;

impl AppUi {
    pub fn new(ctl: Arc<dyn Controller>, i18n: I18n, media: MediaCache) -> Self {
        let (picks_tx, picks_rx) = crossbeam_channel::unbounded();
        let (files_tx, files_rx) = crossbeam_channel::unbounded();
        let (cover_picks_tx, cover_picks_rx) = crossbeam_channel::unbounded();
        Self {
            ctl,
            i18n,
            media,
            analysis: crate::activity::idle_cell(),
            watch: crate::watch::idle_watch_cell(),
            services: None,
            view: ViewState::default(),
            covers: HashMap::new(),
            covers_version: 0,
            picks_tx,
            picks_rx,
            files_tx,
            files_rx,
            themed: false,
            #[cfg(feature = "test-hooks")]
            fail_next_frame: false,
            #[cfg(feature = "test-hooks")]
            clock_millis: None,
            rate: super::view::AdaptiveRate::default(),
            software_renderer: false,
            frame_cost: None,
            last_moving: false,
            settings: SettingsState::default(),
            settings_shown: false,
            outdated_checked: false,
            outdated: crate::services::OutdatedCount::default(),
            unmeasured: crate::services::UnmeasuredCount::default(),
            ctx: None,
            pending_imports: Vec::new(),
            inbox: None,
            language: None,
            backends: Vec::new(),
            service_faults: None,
            notices: None,
            opener: None,
            platform: system_platform(),
            media_browser: None,
            touch: false,
            #[cfg(not(target_os = "android"))]
            midi: None,
            #[cfg(not(target_os = "android"))]
            remote_status: None,
            tag_worker: None,
            cover_picks_tx,
            cover_picks_rx,
            tag_sessions: 0,
            changed_told: None,
            #[cfg(feature = "test-hooks")]
            cover_picker: None,
        }
    }

    /// The watched folders in trouble (`Services::watch_status`), for the
    /// library tree's marks.
    pub fn with_watch_status(mut self, cell: crate::watch::WatchCell) -> Self {
        self.watch = cell;
        self
    }

    /// The services thread's fault counter, shown as a status-bar alert.
    pub fn with_service_faults(mut self, faults: Arc<std::sync::atomic::AtomicU64>) -> Self {
        self.service_faults = Some(faults);
        self
    }

    /// The audio systems listed in Settings.
    pub fn with_backends(mut self, backends: Vec<Arc<dyn AudioBackend>>) -> Self {
        self.backends = backends;
        self
    }

    /// Where "Re-analyse all" goes.
    pub fn with_services(mut self, services: Sender<ServiceRequest>) -> Self {
        self.services = Some(services);
        self
    }

    /// What the analysis is doing (`Services::activity`), for the status
    /// bar, the rows and Settings → Analysis.
    pub fn with_analysis_activity(mut self, activity: crate::activity::ActivityCell) -> Self {
        self.analysis = activity;
        self
    }

    /// The installed third-party notices file (see `about::find_notices`).
    pub fn with_notices(mut self, notices: Option<PathBuf>) -> Self {
        self.notices = notices;
        self
    }

    /// Whether the renderer draws in software, so that the swap counts in
    /// a frame's cost (adaptive frame rate spec AF1, AF2).
    pub fn with_software_renderer(mut self, software: bool) -> Self {
        self.software_renderer = software;
        self
    }

    /// The previous frame's CPU time and swap time, in seconds, as eframe
    /// reports them (AF1); taken by the next `ui`.
    pub fn observe_frame(&mut self, cpu: Option<f32>, swap: Option<f32>) {
        self.frame_cost = super::view::frame_cost(cpu, swap, self.software_renderer);
    }

    /// How soon a frame follows another while something moves (AF6).
    pub fn frame_period(&self) -> std::time::Duration {
        self.rate.period(&self.ctl.model().config.ui)
    }

    /// The MIDI service, for Settings > MIDI.
    #[cfg(not(target_os = "android"))]
    pub fn with_midi(mut self, midi: fp_control::service::MidiHandle) -> Self {
        self.midi = Some(midi);
        self
    }

    /// The remote servers' state, for Settings > Remote.
    #[cfg(not(target_os = "android"))]
    pub fn with_remote_status(
        mut self,
        status: Arc<arc_swap::ArcSwap<fp_remote::RemoteStatus>>,
    ) -> Self {
        self.remote_status = Some(status);
        self
    }

    /// How the About window opens the notices file.
    pub fn with_notice_opener(mut self, opener: Opener) -> Self {
        self.opener = Some(opener);
        self
    }

    /// The system the interface runs on: pickers, links, the audio focus
    /// and whether user files may be written (`DesktopPlatform` by
    /// default).
    pub fn with_platform(mut self, platform: Arc<dyn Platform>) -> Self {
        self.platform = platform;
        self
    }

    /// The media browser the platform's pickers ask through (Android); its
    /// window shows while a picker waits.
    pub fn with_media_browser(mut self, browser: MediaBrowser) -> Self {
        self.view.media = Some(browser.clone());
        self.media_browser = Some((browser, media_browser::BrowseView::default()));
        self
    }

    /// Touch mode (Android): a phone gets its own views and every target
    /// is easier to hit; a tablet keeps the desktop layout.
    pub fn with_touch(mut self) -> Self {
        self.touch = true;
        self
    }

    /// Goes back one step inside the interface (the phone's Back, phone
    /// layout spec PL2): an open menu closes first, then the media
    /// browser's request is cancelled, then the topmost window or question
    /// closes (as Esc or Cancel would), then a phone's other screen gives
    /// way to Live. False
    /// when there is nothing to go back to, so the app's own Back applies.
    pub fn back(&mut self, ctx: &egui::Context) -> bool {
        if egui::Popup::is_any_open(ctx) {
            egui::Popup::close_all(ctx);
            return true;
        }
        // On-air pre-listen spec §5: the question is cancelled, as Esc
        // would, before anything under it goes back (the close guard, drawn
        // over it, closes first).
        if self.view.exit_guard.is_none() {
            let state = self.ctl.model();
            if let Some(id) = self.cue_question(&state).map(|r| r.id) {
                self.view.cue_answered = Some(id);
                self.ctl.send(Command::CancelCueOnAir(id));
                return true;
            }
        }
        // PL2, PL19b: answering a picker, the Music screen goes up a
        // folder before the request is cancelled.
        if self.view.music.pick.is_some() && self.music_back() {
            return true;
        }
        if let Some((browser, _)) = &self.media_browser
            && browser.pending().is_some()
        {
            browser.cancel_pending();
            return true;
        }
        // Restore defaults' question closes before Settings, as Cancel.
        if self.view.settings_open && self.settings.confirm_restore.take().is_some() {
            return true;
        }
        // PL20: a phone's Settings goes from a section to its list first,
        // unless a question waits over it.
        if self.view.settings_open
            && self.view.phone_active
            && !self.view.confirm_apply_now
            && !self.view.pending_open
            && self.settings.confirm_restore.is_none()
            && self.view.library.dialog.is_none()
            && self.settings.phone_back()
        {
            return true;
        }
        let v = &mut self.view;
        if v.exit_guard.take().is_some()
            || v.tag_editor.take().is_some()
            || v.confirm_reset.take().is_some()
            || v.library.dialog.take().is_some()
            || v.loudness_popup.take().is_some()
        {
            return true;
        }
        for open in [
            &mut v.confirm_apply_now,
            &mut v.pending_open,
            &mut v.outdated_open,
            &mut v.settings_open,
            &mut v.about_open,
        ] {
            if *open {
                *open = false;
                return true;
            }
        }
        if !v.wave_menu.is_empty() {
            v.wave_menu.clear();
            return true;
        }
        // PL2: Device music goes up a folder, and the Library tab back to
        // its selector, before leaving.
        if self.music_back() {
            return true;
        }
        // A pick's own Back (above) wins: the page it holds stays as it is.
        if self.view.phone.screen == super::touch::PhoneScreen::Library
            && self.view.music.pick.is_none()
            && self.view.phone_library.back()
        {
            return true;
        }
        self.view.phone.back()
    }

    /// The phone's Device music one step up (PL2); false elsewhere or at
    /// its top.
    fn music_back(&mut self) -> bool {
        let v = &mut self.view;
        let device = v.music.pick.is_some()
            || v.phone_library.page == super::phone_library::LibraryPage::Device;
        if v.phone.screen != super::touch::PhoneScreen::Library || !device {
            return false;
        }
        let mut files = v
            .media
            .as_ref()
            .map(MediaBrowser::files)
            .unwrap_or_default();
        // A picker's screen lists only what it can take: so does Back.
        if v.music.pick.is_some()
            && let Some((_, mode, _)) = v.media.as_ref().and_then(MediaBrowser::pending)
        {
            files = super::music::pickable(&files, &mode);
        }
        v.music.back(&files)
    }

    pub fn i18n(&self) -> &I18n {
        &self.i18n
    }

    /// Forgets all view state (selection, drags, open dialogs); the next
    /// frame is rebuilt from the current snapshot.
    pub fn reset_view(&mut self) {
        self.view = ViewState {
            media: self.view.media.take(),
            ..ViewState::default()
        };
        self.settings = SettingsState::default();
        self.settings_shown = false;
        self.covers.clear();
    }

    /// Makes the **Change…** button of the tag editor take its image from
    /// `picker` instead of opening the native dialog. Used by tests.
    #[cfg(feature = "test-hooks")]
    pub fn set_cover_picker(
        &mut self,
        picker: impl Fn() -> Option<PathBuf> + Send + Sync + 'static,
    ) {
        self.cover_picker = Some(Arc::new(picker));
    }

    /// Asks for Settings to open on Audio outputs, as the library does.
    /// Used by tests.
    #[cfg(feature = "test-hooks")]
    pub fn open_outputs(&mut self) {
        self.view.open_outputs = true;
    }

    /// Pins how far into its second the clock is when a frame asks for the
    /// next one, so the idle wait (`view::idle_wait`) does not depend on
    /// when a test runs. Used by tests.
    #[cfg(feature = "test-hooks")]
    pub fn pin_clock_millis(&mut self, millis: u32) {
        self.clock_millis = Some(millis);
    }

    /// Starts dragging library tracks, as the library's table does when
    /// its rows are dragged. Used by tests.
    #[cfg(feature = "test-hooks")]
    pub fn start_track_drag(ctx: &egui::Context, tracks: Vec<TrackId>) {
        egui::DragAndDrop::set_payload(ctx, DragTracks { tracks });
    }

    /// Opens the Automation window, as its panel's gear does. Used by
    /// tests.
    #[cfg(feature = "test-hooks")]
    pub fn open_automation_window(&mut self) {
        self.view.window_request = Some(fp_model::windows::WindowId::Automation);
    }

    /// Opens the Automation window on a template or a date. Used by tests.
    #[cfg(feature = "test-hooks")]
    pub fn open_automation_plan(&mut self, target: fp_model::log_edit::EditTarget) {
        self.view.automation_request = Some(target);
    }

    /// Opens the Music fill window, as its panel's gear does. Used by tests.
    #[cfg(feature = "test-hooks")]
    pub fn open_music_fill_window(&mut self) {
        self.view.window_request = Some(fp_model::windows::WindowId::MusicFill);
    }

    /// Makes the next frame panic. Used to test panic isolation.
    #[cfg(feature = "test-hooks")]
    pub fn fail_next_frame(&mut self) {
        self.fail_next_frame = true;
    }

    /// Playlists another start of the application hands over (see
    /// `instance::watch`), imported as they arrive.
    pub fn with_inbox(mut self, inbox: Receiver<PathBuf>) -> Self {
        self.inbox = Some(inbox);
        self
    }

    /// Imports a playlist file (M3U, M3U8, PLS) as a new playlist; the file
    /// is read on a helper thread.
    pub fn import_playlist(&mut self, path: PathBuf) {
        let limits = self.ctl.model().config.limits.clone();
        if let Some(ctx) = self.ctx.clone() {
            playlist_files::import(&ctx, path, limits, self.files_tx.clone());
        } else {
            self.pending_imports.push(path);
        }
    }

    /// Table rows built during the last frame (virtualisation check).
    pub fn rows_built(&self) -> usize {
        self.view.rows_built
    }

    /// The pixel widths of a player's table columns in the last frame, in
    /// the order of `ui.table_columns`.
    pub fn column_widths(&self, player: PlayerId) -> Option<Vec<f32>> {
        self.view.widths.get(&player).cloned()
    }

    /// The shown players' column rectangles in the last frame, in display
    /// order (resizable layout spec RL11).
    pub fn player_rects(&self) -> Vec<(PlayerId, Rect)> {
        self.view.player_rects.clone()
    }

    /// The cartwall's rectangle in the last frame; `None` while it is
    /// hidden.
    pub fn cartwall_rect(&self) -> Option<Rect> {
        self.view.cartwall_rect
    }

    /// The library window's rectangle in the last frame; `None` while it
    /// is closed (track library spec §7.1).
    pub fn library_rect(&self) -> Option<Rect> {
        self.view.library.drawn
    }

    /// The panel maximised for the moment (resizable layout spec RL16).
    pub fn maximised(&self) -> Option<fp_model::layout::Panel> {
        self.view.maximised.as_ref().map(|m| m.panel)
    }

    pub fn ui(&mut self, ui: &mut Ui) {
        #[cfg(feature = "test-hooks")]
        if std::mem::take(&mut self.fail_next_frame) {
            #[allow(clippy::panic)]
            {
                panic!("injected interface failure");
            }
        }
        let ctx = ui.ctx().clone();
        if !self.themed {
            // Fonts are bound from the next frame on; draw nothing until then.
            theme::apply(&ctx);
            if self.touch {
                super::touch::apply_style(&ctx);
            }
            self.themed = true;
            // A command from elsewhere (the remote API, MIDI) changes the
            // model while the interface is idle: it draws then (PL32).
            // Within a frame's time, so a burst of commands (a library
            // scan) draws no more than the frame rate allows.
            let repaint = ctx.clone();
            self.ctl.set_waker(Box::new(move || {
                repaint.request_repaint_after(WAKE_WITHIN);
            }));
            ctx.request_repaint();
            return;
        }
        let state = self.ctl.model();
        // Follow a language change made in Settings (the first frame only
        // records what the interface was built with).
        let wanted = state.config.ui.language.clone();
        match &self.language {
            None => self.language = Some(wanted),
            Some(applied) if *applied != wanted => {
                self.i18n = I18n::new(wanted.as_deref());
                self.language = Some(wanted);
            }
            Some(_) => {}
        }
        let telemetry = self.ctl.telemetry();
        let time = ctx.input(|i| i.time);
        let note = self.rate.observe(
            self.frame_cost.take(),
            self.last_moving,
            time,
            &state.config.ui,
        );
        if let Some(note) = note {
            log_rate(&note);
        }
        let frame_period = self.rate.period(&state.config.ui);
        self.view.rows_built = 0;
        self.view.dropouts.observe(&telemetry, time);
        self.view.file_drop = None;
        self.view.file_drop_refused = false;
        self.view.log_file_drop = None;
        let (hovering, moved) = ctx.input(|i| {
            (
                !i.raw.hovered_files.is_empty(),
                i.events
                    .iter()
                    .any(|e| matches!(e, egui::Event::PointerMoved(_))),
            )
        });
        self.view.files_pointed = hovering && (self.view.files_pointed || moved);
        if !egui::DragAndDrop::has_any_payload(&ctx) {
            self.view.drop = None;
        }
        if self.media.version() != self.covers_version {
            self.covers.clear();
            self.covers_version = self.media.version();
        }
        while let Some(error) = self.ctl.take_rejection() {
            self.view.notice = Some((
                error_text(&self.i18n, &error, &state.categories),
                time + NOTICE_SECS,
            ));
        }
        // On-air pre-listen spec §5: CA5's notice, once per notice.
        if let Some(stopped) = state.cue_on_air.notice
            && self.view.cue_notice_seen != Some(stopped.id)
        {
            self.view.cue_notice_seen = Some(stopped.id);
            let text = cue_on_air::notice_text(&self.i18n, &state, &stopped);
            self.view.notice = Some((text, time + NOTICE_SECS));
        }
        // Paths arrive already filtered (and folders expanded) off this thread.
        if self.ctx.is_none() {
            self.ctx = Some(ctx.clone());
            if let Some((browser, _)) = &self.media_browser {
                browser.set_repaint(ctx.clone());
            }
            for path in std::mem::take(&mut self.pending_imports) {
                self.import_playlist(path);
            }
        }
        let handed: Vec<PathBuf> = self
            .inbox
            .as_ref()
            .map(|rx| rx.try_iter().collect())
            .unwrap_or_default();
        for path in handed {
            tracing::info!(path = %path.display(), "importing a playlist handed over by another start");
            self.import_playlist(path);
        }
        while let Ok(outcome) = self.files_rx.try_recv() {
            let text = self.file_outcome(outcome);
            self.view.notice = Some((text, time + NOTICE_SECS));
        }
        while let Ok(Picked { target, paths }) = self.picks_rx.try_recv() {
            if paths.is_empty() {
                continue;
            }
            self.ctl.send(match target {
                PickTarget::Playlist { playlist, index } => Command::InsertPaths {
                    playlist,
                    index,
                    paths,
                },
                PickTarget::Library(category) => Command::AddToLibrary { paths, category },
                PickTarget::WatchedFolder(category) => Command::SetWatchedFolder {
                    category,
                    folder: paths.into_iter().next(),
                },
                PickTarget::Log {
                    target,
                    block,
                    index,
                } => Command::EditPlan {
                    target,
                    edit: fp_model::log_edit::LogEdit::InsertPaths {
                        block,
                        index,
                        paths,
                    },
                },
            });
        }
        self.tag_outcomes(&state, time);
        self.cover_picks(&ctx, &state);
        if let Some(track) = self.view.edit_tags.take() {
            self.open_tag_editor(&ctx, &state, track);
        }
        // The view follows the model before the keyboard acts (RL16, RL17).
        panels::settle_view(&mut self.view, &state);
        self.keyboard(&ctx, &state);
        let pending = fp_model::pending(&state);
        let analysis = self.analysis.load_full();
        // EE7.5: how many changed files a finished look found, once.
        if let Some((pass, found)) = analysis.changed_found
            && self.changed_told != Some(pass)
        {
            self.changed_told = Some(pass);
            let text = self
                .i18n
                .tr_args("notice-changed-files", &[("count", found.into())]);
            self.view.notice = Some((text, time + NOTICE_SECS));
        }
        let watch = self.watch.load_full();
        let scene = Scene {
            ctl: self.ctl.as_ref(),
            i18n: &self.i18n,
            media: &self.media,
            analysis: &analysis,
            watch: &watch,
            state: &state,
            telemetry: &telemetry,
            time,
            ctx: ctx.clone(),
            frame_period,
            picks: &self.picks_tx,
            files: &self.files_tx,
            services: self.services.as_ref(),
            platform: &self.platform,
        };
        let full = ui.available_rect_before_wrap();
        self.view.area = Some(full);
        ui.painter().rect_filled(full, 0.0, theme::BG);
        let phone = self.touch
            && matches!(
                super::touch::form_factor(full.size()),
                super::touch::FormFactor::Phone { .. }
            );
        let top_height = if phone {
            super::touch::PHONE_TOP_BAR_HEIGHT
        } else {
            TOP_BAR_HEIGHT
        };
        self.view.phone_active = phone;
        super::phone_library::follow_layout(&scene, &mut self.view, phone);
        self.view.touch = self.touch;
        let top = Rect::from_min_size(full.min, vec2(full.width(), top_height));
        let faults = self
            .service_faults
            .as_ref()
            .map_or(0, |f| f.load(std::sync::atomic::Ordering::Acquire));
        // PL28: a phone in landscape gives the bar's height to the screen
        // unless the bar has news.
        let status_height =
            if phone && full.width() > full.height() && !status_news(&scene, &self.view, faults) {
                0.0
            } else {
                STATUS_BAR_HEIGHT
            };
        let status = Rect::from_min_max(
            egui::pos2(full.left(), full.bottom() - status_height),
            full.max,
        );
        let middle = Rect::from_min_max(
            egui::pos2(full.left(), top.bottom()),
            egui::pos2(full.right(), status.top()),
        );
        self.view.middle = Some(middle);
        let mut top_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(top)
                .layout(Layout::left_to_right(Align::Center)),
        );
        top_bar(&mut top_ui, &scene, &mut self.view, &pending, phone, &|d| {
            self.settings.device_label(d)
        });
        let inner = middle.shrink(8.0);
        if phone {
            // Mobile spec §6: a phone draws the screen chosen in its top bar.
            let landscape = full.width() > full.height();
            let mut phone_ui = ui.new_child(
                UiBuilder::new()
                    .max_rect(inner)
                    .id_salt("phone")
                    .layout(Layout::top_down(Align::Min)),
            );
            phone_ui.set_clip_rect(inner);
            super::touch::phone_middle(
                &mut phone_ui,
                &scene,
                &mut self.view,
                &mut self.covers,
                landscape,
            );
            self.view.cartwall_rect = None;
        } else {
            // The middle area (resizable layout spec RL11): the pixel pass turns
            // the layout into the players' row and the cartwall's rectangle.
            let ids = state.player_ids();
            let model_input = panel_layout::PassInput {
                players: &ids,
                layout: &state.layout,
                area: inner,
                cartwall: cartwall::sizes(ui, &scene),
                maximised: None,
            };
            // RL12: a cartwall splitter drag draws its size until the echo.
            let dragged = panels::cartwall_drag_layout(ui, &scene, &mut self.view, &model_input);
            let layout = dragged.as_ref().unwrap_or(&state.layout);
            let pass = |maximised: Option<fp_model::layout::Panel>| {
                panel_layout::arrange(&panel_layout::PassInput {
                    layout,
                    maximised,
                    ..model_input
                })
            };
            let maximised = self.view.maximised.as_ref().map(|m| m.panel);
            let arranged = pass(maximised);
            // RL16: a splitter drag starts from the sizes without the maximised
            // panel.
            let normal = if maximised.is_some() {
                pass(None)
            } else {
                arranged.clone()
            };
            self.view.player_rects.clear();
            if !arranged.widths.is_empty() {
                let mut players_ui = ui.new_child(
                    UiBuilder::new()
                        .max_rect(arranged.players_area)
                        .layout(Layout::left_to_right(Align::Min)),
                );
                panels::players_row(
                    &mut players_ui,
                    &scene,
                    &mut self.view,
                    &mut self.covers,
                    &arranged,
                    &normal,
                );
            }
            self.view.cartwall_rect = arranged.cartwall;
            if let Some(cart_rect) = arranged.cartwall {
                let mut cart_ui = ui.new_child(
                    UiBuilder::new()
                        .max_rect(cart_rect)
                        .id_salt("cartwall")
                        .layout(Layout::top_down(Align::Min)),
                );
                cart_ui.set_clip_rect(cart_rect);
                cartwall::strip(&mut cart_ui, &scene, &mut self.view, !arranged.fit_content);
            }
            // RL12: the splitter beside the cartwall, over the gap.
            panels::cartwall_splitter(ui, &scene, &mut self.view, &model_input, &arranged, &normal);
        }
        let mut status_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(status)
                .layout(Layout::left_to_right(Align::Center)),
        );
        if status_height > 0.0 {
            status_bar(&mut status_ui, &scene, &self.view, faults);
        }
        ui.allocate_rect(full, Sense::hover());
        // The library window and the CUE windows float over the screen; the
        // dialogs below stay on top.
        if let Some(window) = self.view.window_request.take() {
            match window {
                fp_model::windows::WindowId::MusicFill => {
                    super::music_fill_window::open(&scene, &mut self.view)
                }
                fp_model::windows::WindowId::Automation => {
                    super::automation_window::open(&scene, &mut self.view)
                }
            }
        }
        if let Some(window) = self.view.window_toggle.take() {
            toggle_window(&ctx, &scene, &mut self.view, window);
        }
        if let Some(target) = self.view.automation_request.take() {
            super::automation_window::open_on(&scene, &mut self.view, target);
        }
        super::library::draw(&ctx, &scene, &mut self.view);
        super::music_fill_window::draw(&ctx, &scene, &mut self.view);
        super::automation_window::draw(&ctx, &scene, &mut self.view);
        super::schedule::log_dialog(&ctx, &scene, &mut self.view);
        cue_window::show_all(&ctx, &scene, &mut self.view);
        super::loudness_edit::popup(&ctx, &scene, &mut self.view);
        // Once, at start-up: tracks an earlier version analysed wait for
        // the operator (they cost the processor for a while to redo).
        if !self.outdated_checked {
            self.outdated_checked = true;
            self.view.outdated_open = self.services.is_some() && self.outdated.get(&state) > 0;
        }
        // Files dropped on the window, when no dialog is up (handled once
        // the dialogs are drawn).
        let mut take_drops = false;
        // PL19b: while a phone's Music screen answers a picker Settings
        // asked, Settings waits (its state kept) instead of covering it.
        let picking = self.view.phone_active && self.view.music.pick.is_some();
        if self.view.open_outputs {
            self.view.settings_open = true;
        }
        if self.view.settings_open && !picking {
            if !self.settings_shown {
                self.settings.reset();
                self.settings_shown = true;
            }
            if let Some((page, index)) = self.view.edit_cart.take() {
                self.settings.edit_cart(page, index);
            }
            if std::mem::take(&mut self.view.open_outputs) {
                self.settings.show_outputs();
            }
            let pending_tip = {
                let names = |d: &fp_model::OutputDevice| self.settings.device_label(d);
                pending
                    .iter()
                    .map(|p| pending::describe(&self.i18n, &state, &names, p))
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            let deps = SettingsDeps {
                phone: self.view.phone_active,
                area: self.view.area.unwrap_or(ctx.content_rect()),
                backends: &self.backends,
                services: self.services.as_ref(),
                notice: self
                    .view
                    .notice
                    .as_ref()
                    .filter(|(_, until)| *until > time)
                    .map(|(text, _)| text.clone()),
                #[cfg(not(target_os = "android"))]
                midi: self.midi.as_ref(),
                #[cfg(not(target_os = "android"))]
                remote: self.remote_status.as_ref().map(|s| (**s.load()).clone()),
                pending: !pending.is_empty(),
                can_apply: fp_model::has_output_items(&state),
                pending_tip,
                outdated: self.outdated.get(&state),
                unmeasured: self.unmeasured.get(&state),
            };
            let outcome = settings::show(&ctx, &scene, &mut self.view, &mut self.settings, &deps);
            self.view.settings_open = outcome.open;
            self.view.apply_now_requested |= outcome.apply_now;
        } else if !picking {
            self.settings_shown = false;
            // Closing Settings ends MIDI learn: the next press on a surface
            // must act, not bind.
            #[cfg_attr(target_os = "android", allow(unused_variables))]
            let learning = self.settings.midi_learning.take();
            #[cfg(not(target_os = "android"))]
            if learning.is_some()
                && let Some(midi) = &self.midi
            {
                let _ = midi
                    .requests
                    .send(fp_control::service::MidiRequest::CancelLearn);
            }
            if self.view.about_open {
                let opener = self
                    .opener
                    .clone()
                    .unwrap_or_else(|| platform_opener(self.platform.clone()));
                self.view.about_open =
                    about::show(&ctx, &scene, self.notices.as_deref(), opener.as_ref());
            } else if self.view.outdated_open {
                let count = self.outdated.get(&state);
                match notice::show(&ctx, &scene, count) {
                    Some(notice::Answer::AnalyseNow) => {
                        if let Some(services) = &self.services {
                            let _ = services.try_send(ServiceRequest::AnalyseOutdated);
                        }
                        self.view.outdated_open = false;
                    }
                    Some(notice::Answer::Later) => self.view.outdated_open = false,
                    // Tracks on screen are analysed anyway: nothing left.
                    None if count == 0 => self.view.outdated_open = false,
                    None => {}
                }
            } else {
                take_drops = true;
            }
        }
        // O23: the tag editor, under the dialogs that must stay above it.
        if !self.view.settings_open
            && let Some(editor) = &mut self.view.tag_editor
        {
            if state.library.get(editor.track).is_none() {
                self.view.tag_editor = None;
            } else {
                let block = super::view::tag_edit_availability(&state, editor.track);
                match tag_editor::show(&ctx, &scene, editor, block) {
                    tag_editor::EditorAnswer::Cancel => self.view.tag_editor = None,
                    tag_editor::EditorAnswer::Save => {
                        let job = state.library.get(editor.track).and_then(|track| {
                            editor.save_job(
                                &track.path,
                                &state.config.limits,
                                state.config.analysis.cover_thumb_px,
                            )
                        });
                        // The rule is judged again now: the track may have
                        // gone on air since the modal last drew.
                        let started = block.is_none()
                            && job
                                .is_some_and(|job| start_tag_job(&mut self.tag_worker, &ctx, job));
                        if started {
                            editor.saving = true;
                            editor.error = None;
                        } else if block.is_none() {
                            tracing::error!("the tag worker is not running");
                            editor.error = Some(scene.i18n.tr("tags-error-worker"));
                        }
                    }
                    tag_editor::EditorAnswer::ChangeCover => {
                        if !editor.cover_busy {
                            #[cfg(feature = "test-hooks")]
                            let hook = self.cover_picker.clone();
                            #[cfg(not(feature = "test-hooks"))]
                            let hook: Option<CoverPicker> = None;
                            let filter = scene.i18n.tr("dialog-image-files");
                            let platform = self.platform.clone();
                            let folder = state
                                .library
                                .get(editor.track)
                                .and_then(|t| t.path.parent().map(Path::to_path_buf));
                            let pick = move || match hook {
                                Some(picker) => picker(),
                                None => {
                                    platform.pick_file(&filter, &["jpg", "jpeg", "png"], folder)
                                }
                            };
                            if start_cover_dialog(
                                &self.cover_picks_tx,
                                &ctx,
                                (editor.track, editor.session),
                                pick,
                            ) {
                                editor.picking_cover();
                            }
                        }
                    }
                    tag_editor::EditorAnswer::Open => {}
                }
            }
        }
        // The library's category dialogs and removal questions (track
        // library spec §7.3), from its window or from Settings.
        super::library::dialogs(&ctx, &scene, &mut self.view);
        // O22: Reset played asks before it clears the marks of a playlist.
        if let Some(playlist) = self.view.confirm_reset {
            if state.playlists.get(playlist).is_none() {
                // The playlist went away meanwhile: nothing left to confirm.
                self.view.confirm_reset = None;
            } else {
                match reset_played::show(&ctx, &scene) {
                    Some(true) => {
                        scene.ctl.send(Command::ResetPlayed(playlist));
                        self.view.confirm_reset = None;
                    }
                    Some(false) => self.view.confirm_reset = None,
                    None => {}
                }
            }
        }
        // MB7: a picker waits for the operator's choice of music; a phone
        // answers it on its Music screen (PL19b).
        if let Some((browser, view)) = &mut self.media_browser
            && !self.view.phone_active
        {
            media_browser::show(&ctx, scene.i18n, browser, view);
        }
        // Live settings §9.3: Apply now sends at once when it interrupts
        // nothing; otherwise it asks first.
        if std::mem::take(&mut self.view.apply_now_requested) {
            if fp_model::interruptions(&state).is_empty() {
                scene.ctl.send(Command::ApplySettingsNow);
            } else {
                self.view.confirm_apply_now = true;
            }
        }
        if self.view.pending_open && !self.view.confirm_apply_now {
            if pending.is_empty() {
                self.view.pending_open = false;
            } else {
                let names = |d: &fp_model::OutputDevice| self.settings.device_label(d);
                match pending::show_panel(&ctx, &scene, &names) {
                    Some(pending::Answer::Close) => self.view.pending_open = false,
                    // Acted on in this frame, so the confirmation (drawn
                    // below) replaces the panel without a blank frame.
                    Some(pending::Answer::ApplyNow) => {
                        if fp_model::interruptions(&state).is_empty() {
                            scene.ctl.send(Command::ApplySettingsNow);
                        } else {
                            self.view.confirm_apply_now = true;
                        }
                    }
                    None => {}
                }
            }
        }
        if self.view.confirm_apply_now {
            if fp_model::interruptions(&state).is_empty() {
                // What it would interrupt ended meanwhile: nothing left to
                // confirm (as the close guard does), the request stands.
                self.view.confirm_apply_now = false;
                scene.ctl.send(Command::ApplySettingsNow);
            } else {
                let names = |d: &fp_model::OutputDevice| self.settings.device_label(d);
                match pending::show_confirm(&ctx, &scene, &names) {
                    Some(true) => {
                        self.view.confirm_apply_now = false;
                        scene.ctl.send(Command::ApplySettingsNow);
                    }
                    Some(false) => self.view.confirm_apply_now = false,
                    None => {}
                }
            }
        }
        // On-air pre-listen spec §5: a CA3 request asks the operator.
        if let Some(request) = self.cue_question(&state).cloned() {
            match cue_on_air::show(&ctx, &scene, &request) {
                Some(true) => {
                    self.view.cue_answered = Some(request.id);
                    scene.ctl.send(Command::ForceCue(request.start));
                }
                Some(false) => {
                    self.view.cue_answered = Some(request.id);
                    scene.ctl.send(Command::CancelCueOnAir(request.id));
                }
                None => {}
            }
        }
        // The guard takes precedence over Settings and About: drawn last, it
        // is the top modal.
        if let Some(intent) = self.view.exit_guard {
            let items = fp_model::on_air(&state);
            if items.is_empty() {
                // Everything stopped meanwhile: nothing left to confirm.
                self.view.exit_guard = None;
            } else {
                match exit_guard::show(&ctx, &scene, intent, &items) {
                    Some(true) => {
                        for command in exit_guard::stop_commands(&items) {
                            scene.ctl.send(command);
                        }
                        self.view.exit_guard = None;
                        match intent {
                            ExitIntent::Close => {
                                self.view.close_confirmed = true;
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                        }
                    }
                    Some(false) => self.view.exit_guard = None,
                    None => {}
                }
            }
        }
        // Files dropped under the tag editor are discarded, like shortcuts.
        if take_drops && self.view.tag_editor.is_none() && self.view.confirm_reset.is_none() {
            self.file_drops(&ctx, &state);
        }
        let millis = chrono::Local::now().timestamp_subsec_millis();
        #[cfg(feature = "test-hooks")]
        let millis = self.clock_millis.unwrap_or(millis);
        self.last_moving =
            super::view::moving(&state, &telemetry) || !state.cartwall.playing.is_empty();
        ctx.request_repaint_after(super::view::next_frame(
            &state,
            &telemetry,
            millis,
            frame_period,
        ));
    }

    /// O23: opens the tag editor on `track` and asks the tag worker for its
    /// sheet.
    fn open_tag_editor(&mut self, ctx: &egui::Context, state: &AppState, track: TrackId) {
        let Some(t) = state.library.get(track) else {
            return;
        };
        let job = TagJob::ReadSheet {
            track,
            path: t.path.clone(),
            limits: state.config.limits.clone(),
            thumb_px: state.config.analysis.cover_thumb_px,
        };
        self.tag_sessions += 1;
        if start_tag_job(&mut self.tag_worker, ctx, job) {
            self.view.tag_editor = Some(tag_editor::TagEditor::reading(track, self.tag_sessions));
        } else {
            tracing::error!("the tag worker is not running");
            self.view.notice = Some((
                self.i18n.tr("tags-error-worker"),
                ctx.input(|i| i.time) + NOTICE_SECS,
            ));
        }
    }

    /// O23: takes what the tag worker finished: a sheet for the editor, or
    /// the result of a save.
    fn tag_outcomes(&mut self, state: &AppState, time: f64) {
        let outcomes: Vec<TagOutcome> = self
            .tag_worker
            .as_ref()
            .map(|w| w.results().try_iter().collect())
            .unwrap_or_default();
        for outcome in outcomes {
            match outcome {
                TagOutcome::SheetRead { track, sheet } => {
                    if let Some(editor) = &mut self.view.tag_editor
                        && editor.track == track
                    {
                        editor.arrived(sheet.map(|s| *s));
                    }
                }
                TagOutcome::SheetWritten { track, result } => {
                    self.tag_saved(state, time, track, result);
                }
                TagOutcome::CoverLoaded {
                    track,
                    session,
                    result,
                } => {
                    if let Some(editor) = &mut self.view.tag_editor
                        && (editor.track, editor.session) == (track, session)
                    {
                        editor.cover_loaded(result);
                    }
                }
                // The services thread's reads and the summary writes have
                // their own consumers.
                TagOutcome::Read { .. }
                | TagOutcome::Bitrate { .. }
                | TagOutcome::Written { .. } => {}
            }
        }
    }

    /// O23: hands the image the operator chose to the tag worker, which
    /// checks and decodes it; a closed dialog frees the Change button.
    fn cover_picks(&mut self, ctx: &egui::Context, state: &AppState) {
        let picks: Vec<CoverPick> = self.cover_picks_rx.try_iter().collect();
        for (track, session, path) in picks {
            let Some(editor) = self
                .view
                .tag_editor
                .as_mut()
                .filter(|e| (e.track, e.session) == (track, session))
            else {
                continue;
            };
            let Some(path) = path else {
                editor.cover_not_picked();
                continue;
            };
            let job = TagJob::LoadCover {
                track,
                session,
                path,
                limits: state.config.limits.clone(),
                thumb_px: state.config.analysis.cover_thumb_px,
            };
            if !start_tag_job(&mut self.tag_worker, ctx, job) {
                tracing::error!("the tag worker is not running");
                editor.cover_not_picked();
            }
        }
    }

    fn tag_saved(
        &mut self,
        state: &AppState,
        time: f64,
        track: TrackId,
        result: Result<Box<crate::tags::SheetSaved>, fp_analysis::tags::TagWriteError>,
    ) {
        let title = state
            .library
            .get(track)
            .map(|t| t.title.clone())
            .unwrap_or_default();
        let editor = self.view.tag_editor.as_mut().filter(|e| e.track == track);
        match result {
            Ok(saved) => {
                let unstored = editor
                    .as_ref()
                    .map(|e| e.unstored(saved.sheet.as_ref(), &state.config.limits))
                    .unwrap_or_default();
                let cover_unstored = editor
                    .as_ref()
                    .is_some_and(|e| e.cover_unstored(saved.sheet.as_ref()));
                // The cover shown elsewhere (the player, the remote API)
                // follows the file.
                if let Some(sheet) = &saved.sheet
                    && editor.as_ref().is_some_and(|e| e.cover_changed())
                {
                    self.media
                        .set_cover(track, sheet.cover().and_then(|c| c.thumb_shared()));
                }
                let text = if unstored.is_empty() && !cover_unstored {
                    self.i18n.tr_args("tags-saved", &[("title", title.into())])
                } else {
                    let mut names: Vec<String> = unstored
                        .iter()
                        .map(|f| self.i18n.tr(&tag_editor::field_key(*f)))
                        .collect();
                    if cover_unstored {
                        names.push(self.i18n.tr("tags-cover"));
                    }
                    self.i18n.tr_args(
                        "tags-saved-partly",
                        &[("title", title.into()), ("fields", names.join(", ").into())],
                    )
                };
                self.ctl.send(Command::ApplyTags {
                    track,
                    tags: Box::new(saved.tags),
                });
                self.view.notice = Some((text, time + NOTICE_SECS));
                if editor.is_some() {
                    self.view.tag_editor = None;
                }
            }
            Err(e) => {
                let text = self.i18n.tr_args(
                    "tags-save-failed",
                    &[
                        ("title", title.into()),
                        ("error", tag_error_text(&self.i18n, &e).into()),
                    ],
                );
                if let Some(editor) = editor {
                    editor.saving = false;
                    editor.error = Some(text.clone());
                }
                self.view.notice = Some((text, time + NOTICE_SECS));
            }
        }
    }

    /// O6: a close request while something is on air waits for the
    /// operator. Runs once per frame from `eframe::App::logic`, which
    /// eframe also calls while the window is minimized or hidden (when
    /// `ui` does not run), so a close can never bypass it.
    pub fn guard_close(&mut self, ctx: &egui::Context) {
        let close_requested = ctx.input(|i| i.viewport().close_requested());
        if !close_requested || self.view.close_confirmed {
            return;
        }
        if fp_model::on_air(&self.ctl.model()).is_empty() {
            // Nothing to cut: let the window close.
            return;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        // The dialog must be visible even if the window was minimized.
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        self.view.exit_guard = Some(ExitIntent::Close);
    }

    /// The pending on-air pre-listen request the operator has not answered.
    fn cue_question<'a>(&self, state: &'a AppState) -> Option<&'a fp_model::CueConfirmation> {
        state
            .cue_on_air
            .request
            .as_ref()
            .filter(|r| self.view.cue_answered != Some(r.id))
    }

    fn keyboard(&mut self, ctx: &egui::Context, state: &AppState) {
        // The close guard owns the keyboard while it is open, even over a
        // focused text field: Esc cancels it and no shortcut acts. (Esc is
        // answered here, before the modal is drawn, so the modal never
        // sees it; its own `should_close` covers the backdrop click.)
        if self.view.exit_guard.is_some() {
            let escape = ctx.input(|i| {
                i.events.iter().any(|e| {
                    matches!(e, egui::Event::Key {
                        key: Key::Escape,
                        pressed: true,
                        repeat: false,
                        modifiers,
                        ..
                    } if modifiers.is_none())
                })
            });
            if escape {
                self.view.exit_guard = None;
            }
            return;
        }
        // On-air pre-listen spec §5: the question owns the keyboard; Esc
        // and Enter cancel (Cancel is the default), and no shortcut acts.
        if let Some(id) = self.cue_question(state).map(|r| r.id) {
            let cancel = ctx.input_mut(|i| {
                i.consume_key(egui::Modifiers::NONE, Key::Escape)
                    | i.consume_key(egui::Modifiers::NONE, Key::Enter)
            });
            if cancel {
                self.view.cue_answered = Some(id);
                self.ctl.send(Command::CancelCueOnAir(id));
            }
            return;
        }
        // Apply now's confirmation, then the pending panel, own the keyboard
        // the same way: Esc cancels the top one (Cancel is the default). The
        // key is consumed, so Settings under the confirmation does not close
        // on the same press.
        if self.view.confirm_apply_now || self.view.pending_open {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
                if self.view.confirm_apply_now {
                    self.view.confirm_apply_now = false;
                } else {
                    self.view.pending_open = false;
                }
            }
            return;
        }
        // A library dialog or question owns the keyboard: Esc cancels it
        // (consumed, so nothing under it closes on the same press) and no
        // shortcut acts.
        if self.view.library.dialog.is_some() {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
                self.view.library.dialog = None;
            }
            return;
        }
        if ctx.text_edit_focused() {
            return;
        }
        // The tag editor is modal: no shortcut, not even Delete, acts under it.
        if self.view.tag_editor.is_some() {
            return;
        }
        // So is the Reset played question: Esc cancels it, nothing else acts.
        if self.view.confirm_reset.is_some() {
            let escape = ctx.input(|i| {
                i.events.iter().any(|e| {
                    matches!(e, egui::Event::Key {
                        key: Key::Escape,
                        pressed: true,
                        repeat: false,
                        modifiers,
                        ..
                    } if modifiers.is_none())
                })
            });
            if escape {
                self.view.confirm_reset = None;
            }
            return;
        }
        // Configured shortcuts whose key the toolkit knows.
        let bindings: Vec<(Key, &KeyChord, ShortcutAction)> = state
            .config
            .shortcuts
            .iter()
            .filter_map(|s| Key::from_name(&s.chord.key).map(|k| (k, &s.chord, s.action)))
            // Delete, Backspace and Esc keep their fixed meaning.
            .filter(|(k, _, _)| !super::settings::RESERVED_KEYS.contains(k))
            .collect();
        let (fired, held, delete, escape) = ctx.input(|i| {
            // Only the first press counts: holding a key must not repeat it
            // (a repeated Play would skip tracks on air).
            let pressed = |wanted: Key, chord: Option<&KeyChord>, repeats: bool| {
                i.events.iter().any(|e| match e {
                    egui::Event::Key {
                        key,
                        pressed: true,
                        repeat,
                        modifiers,
                        ..
                    } if *key == wanted && (repeats || !*repeat) => match chord {
                        Some(c) => chord_matches(modifiers, c),
                        None => modifiers.is_none(),
                    },
                    _ => false,
                })
            };
            let first_press = |wanted: Key, chord: Option<&KeyChord>| pressed(wanted, chord, false);
            let fired: Vec<ShortcutAction> = bindings
                .iter()
                .filter(|(key, chord, _)| first_press(*key, Some(chord)))
                .map(|(_, _, action)| *action)
                .collect();
            // Keys held on a shortcut, first press or repeat.
            let held: Vec<(Key, KeyChord)> = bindings
                .iter()
                .filter(|(key, chord, _)| pressed(*key, Some(chord), true))
                .map(|(key, chord, _)| (*key, (*chord).clone()))
                .collect();
            (
                fired,
                held,
                first_press(Key::Delete, None) || first_press(Key::Backspace, None),
                first_press(Key::Escape, None),
            )
        });
        if self.view.settings_open {
            if escape && !self.settings.capturing() {
                self.view.settings_open = false;
            }
            return;
        }
        if self.view.about_open {
            if escape {
                self.view.about_open = false;
            }
            return;
        }
        if self.view.outdated_open {
            // Esc is "Later".
            if escape {
                self.view.outdated_open = false;
            }
            return;
        }
        // A key held on a shortcut is taken out of the frame's input, so a
        // focused button or list does not act on it too (Space, Enter), nor
        // on its repeats.
        // Only presses of the shortcut's own chord (Shift+Space still reaches
        // the focused widget when Space is the shortcut), and the releases.
        ctx.input_mut(|i| {
            i.events.retain(|e| match e {
                egui::Event::Key {
                    key,
                    pressed,
                    modifiers,
                    ..
                } => !held
                    .iter()
                    .any(|(k, c)| k == key && (!*pressed || chord_matches(modifiers, c))),
                _ => true,
            });
        });
        // Tab and the arrows move the focus before this runs; a shortcut on
        // them keeps it where it was.
        let moves_focus = [
            Key::Tab,
            Key::ArrowUp,
            Key::ArrowDown,
            Key::ArrowLeft,
            Key::ArrowRight,
        ];
        if held.iter().any(|(k, _)| moves_focus.contains(k)) {
            ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
        }
        for action in fired {
            // OW5: the windows open or close in the frame, once the scene
            // exists.
            let window = match action {
                ShortcutAction::MusicFillWindow => Some(fp_model::windows::WindowId::MusicFill),
                ShortcutAction::AutomationWindow => Some(fp_model::windows::WindowId::Automation),
                _ => None,
            };
            if window.is_some() {
                // Not under a dialog of the windows' own (the plan's Add or
                // Change time, Restore defaults): it would close with them.
                let asking = self.view.log_dialog.is_some() || self.view.music_fill_window.asking();
                if !asking {
                    self.view.window_toggle = window;
                }
                continue;
            }
            // An action that makes no sense now (R28) is ignored.
            if let Some(command) = shortcut_command(state, action)
                && fp_model::command_available(state, &command)
            {
                self.ctl.send(command);
            }
        }
        // Up, Down and Enter on the playlist; a shortcut bound to one of
        // them has taken its events out above.
        super::playlist_keys::handle(ctx, &mut self.view, state, self.ctl.as_ref());
        if delete
            && let Some(player) = self.view.active_player
            && let Some(entry) = self.view.selection.remove(&player)
        {
            // Only an entry of the playlist the player shows can be removed.
            let shown = state
                .player(player)
                .ok()
                .and_then(|p| state.playlists.get(p.playlist))
                .is_some_and(|l| l.position(entry).is_some());
            if shown {
                self.ctl.send(Command::RemoveEntry(entry));
            }
        }
        if escape {
            self.view.selection.clear();
        }
    }

    /// Applies a finished import or export and says what happened.
    fn file_outcome(&mut self, outcome: FileOutcome) -> String {
        let t = &self.i18n;
        match outcome {
            FileOutcome::Imported {
                name,
                result: Ok(list),
            } => {
                let count = list.entries.len();
                let mut text = if count == 0 {
                    t.tr_args("playlist-import-empty", &[("name", name.clone().into())])
                } else {
                    t.tr_args(
                        "playlist-imported",
                        &[("name", name.clone().into()), ("count", count.into())],
                    )
                };
                if list.skipped_streams > 0 {
                    text.push(' ');
                    text.push_str(&t.tr_args(
                        "playlist-streams-skipped",
                        &[("streams", list.skipped_streams.into())],
                    ));
                }
                if count > 0 {
                    let paths = list.entries.into_iter().map(|e| e.path).collect();
                    self.ctl
                        .send(Command::CreatePlaylistFromPaths { name, paths });
                }
                text
            }
            FileOutcome::Imported {
                name,
                result: Err(e),
            } => t.tr_args(
                "playlist-import-failed",
                &[("name", name.into()), ("error", e.text(t).into())],
            ),
            FileOutcome::Exported(Ok(path)) => t.tr_args(
                "playlist-exported",
                &[("path", path.display().to_string().into())],
            ),
            FileOutcome::Exported(Err(e)) => {
                t.tr_args("playlist-export-failed", &[("error", e.text(t).into())])
            }
            FileOutcome::EditorFailed { program, error } => t.tr_args(
                "notice-editor-failed",
                &[
                    ("program", program.display().to_string().into()),
                    ("error", error.into()),
                ],
            ),
        }
    }

    fn file_drops(&mut self, ctx: &egui::Context, state: &AppState) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| !p.as_os_str().is_empty())
                .collect()
        });
        // Playlist files dropped on the window become new playlists.
        let (lists, dropped): (Vec<PathBuf>, Vec<PathBuf>) = dropped
            .into_iter()
            .partition(|p| playlist_files::is_playlist_file(p));
        for list in lists {
            self.import_playlist(list);
        }
        if dropped.is_empty() {
            return;
        }
        // Over the library window: the files join the selected category
        // (track library spec §7.4). A window or a dialog over it hides
        // it: there the files go nowhere (as over a covered table, Q4.6).
        let pointer = ctx.input(|i| i.pointer.hover_pos().or_else(|| i.pointer.interact_pos()));
        match (
            self.view.library.drawn,
            self.view.library.drawn_layer,
            pointer,
        ) {
            (Some(window), Some(layer), Some(p)) if window.contains(p) => {
                if ctx.layer_id_at(p) == Some(layer) {
                    let target =
                        PickTarget::Library(super::library::added_category(&state.library_view));
                    self.read_dropped(ctx, target, dropped);
                }
                return;
            }
            _ => {}
        }
        // On a row of the Log or a popup: into its block.
        if let Some((target, block, index)) = self.view.log_file_drop {
            self.read_dropped(
                ctx,
                PickTarget::Log {
                    target,
                    block,
                    index,
                },
                dropped,
            );
            return;
        }
        // Over a table but not on a target: nothing is inserted (Q4.6).
        if self.view.file_drop.is_none() && self.view.file_drop_refused {
            return;
        }
        // Pointer positions are not reported during an OS drag on every
        // platform: without one, the files go to the end of the list shown
        // by the last player used, or else by the first shown player
        // (resizable layout spec RL18).
        let shown = state.layout.shown_players(&state.player_ids());
        let fallback = || {
            let id = self
                .view
                .active_player
                .filter(|p| shown.contains(p))
                .or_else(|| shown.first().copied())?;
            let player = state.player(id).ok()?;
            let list = state.playlists.get(player.playlist)?;
            Some(DropTarget {
                player: player.id,
                playlist: list.id,
                index: list.entries.len(),
            })
        };
        let Some(target) = self.view.file_drop.or_else(fallback) else {
            if shown.is_empty() {
                // RL18: no player is shown to take the files.
                let until = ctx.input(|i| i.time) + NOTICE_SECS;
                self.view.notice = Some((self.i18n.tr("notice-drop-no-player"), until));
            }
            return;
        };
        let target = PickTarget::Playlist {
            playlist: target.playlist,
            index: target.index,
        };
        self.read_dropped(ctx, target, dropped);
    }

    /// Reads dropped files and folders for `target`. Reading folders can be
    /// slow (network shares, sleeping disks): it happens on a helper thread
    /// and the result comes back as a pick.
    fn read_dropped(&self, ctx: &egui::Context, target: PickTarget, dropped: Vec<PathBuf>) {
        let tx = self.picks_tx.clone();
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("fp-drop-scan".to_owned())
            .spawn(move || {
                let _ = tx.send(Picked {
                    target,
                    paths: audio_paths(&dropped),
                });
                ctx.request_repaint();
            });
        if let Err(e) = spawned {
            tracing::error!(error = %e, "could not read the dropped files");
        }
    }
}

/// Whether `modifiers` are exactly those of `chord`.
fn chord_matches(modifiers: &egui::Modifiers, chord: &KeyChord) -> bool {
    modifiers.ctrl == chord.ctrl
        && modifiers.alt == chord.alt
        && modifiers.shift == chord.shift
        && modifiers.mac_cmd == chord.command
}

/// The command a shortcut stands for, resolving 1-based positions against
/// the players and the cart page shown.
fn shortcut_command(state: &AppState, action: ShortcutAction) -> Option<Command> {
    let wall = &state.cartwall;
    let page_step = |step: isize| {
        let shown = wall.shown_page().map(|p| p.id);
        let index = wall.pages.iter().position(|p| Some(p.id) == shown)?;
        let count = wall.pages.len() as isize;
        let next = (index as isize + step).rem_euclid(count.max(1));
        wall.pages.get(usize::try_from(next).ok()?).map(|p| p.id)
    };
    if let Some(command) = fp_model::player_command(state, action) {
        return Some(command);
    }
    Some(match action {
        ShortcutAction::PlayPlayer(_)
        | ShortcutAction::PausePlayer(_)
        | ShortcutAction::StopPlayer(_)
        | ShortcutAction::FadeStopPlayer(_)
        | ShortcutAction::CuePlayer(_)
        | ShortcutAction::RestartPlayer(_)
        | ShortcutAction::PreviousPlayer(_) => return None,
        ShortcutAction::FireCart(n) => {
            let cart = wall
                .shown_page()?
                .carts
                .get(usize::from(n).checked_sub(1)?)?;
            Command::FireCart(cart.id)
        }
        ShortcutAction::StopAllCarts => Command::StopAllCarts,
        // RL7: while the cartwall is hidden, its collapse toggle does
        // nothing; the top bar's Carts tile shows it.
        ShortcutAction::ToggleCartwall if state.layout.cartwall.hidden => return None,
        ShortcutAction::ToggleCartwall => Command::SetCartwallOpen(!wall.open),
        ShortcutAction::NextCartPage => Command::ShowCartPage(page_step(1)?),
        ShortcutAction::PreviousCartPage => Command::ShowCartPage(page_step(-1)?),
        // Handled by the interface (windows spec OW5).
        ShortcutAction::MusicFillWindow | ShortcutAction::AutomationWindow => return None,
    })
}

/// OW5: a window open, not minimised and in front closes; otherwise it
/// opens, un-minimised and in front.
fn toggle_window(
    ctx: &egui::Context,
    scene: &Scene<'_>,
    view_state: &mut ViewState,
    window: fp_model::windows::WindowId,
) {
    use fp_model::windows::{WindowId, WindowView};
    let id = match window {
        WindowId::MusicFill => super::music_fill_window::ID,
        WindowId::Automation => super::automation_window::ID,
    };
    let saved = scene.state.windows.get(window);
    let layer = egui::LayerId::new(egui::Order::Middle, egui::Id::unique(id));
    let on_top = ctx.memory(|m| m.areas().top_layer_id(egui::Order::Middle)) == Some(layer);
    if saved.open && !saved.minimised && on_top {
        scene.ctl.send(Command::SetWindowView {
            window,
            view: WindowView {
                open: false,
                ..saved.clone()
            },
        });
    } else {
        match window {
            WindowId::MusicFill => super::music_fill_window::open(scene, view_state),
            WindowId::Automation => super::automation_window::open(scene, view_state),
        }
    }
}

/// The status bar's label: the OS and the audio system the engine uses
/// (live settings spec §9.4); the OS alone until the engine has said.
fn platform_label(t: &I18n, state: &AppState) -> String {
    let os = default_platform();
    match state.live.audio_system_in_use.as_deref() {
        None => os,
        Some("null") => format!("{os} · {}", t.tr("settings-backend-null")),
        Some(id) => format!("{os} · {}", fp_backends::display_name(id)),
    }
}

fn default_platform() -> String {
    match std::env::consts::OS {
        "linux" => "Linux".to_owned(),
        "windows" => "Windows".to_owned(),
        "macos" => "macOS".to_owned(),
        other => other.to_owned(),
    }
}

/// Queues `job` on the tag worker, starting the worker first if it is not
/// running yet. `false` if there is no worker to give it to.
fn start_tag_job(worker: &mut Option<TagWorker>, ctx: &egui::Context, job: TagJob) -> bool {
    if worker.is_none() {
        let repaint = ctx.clone();
        *worker = TagWorker::spawn(Box::new(move || repaint.request_repaint())).ok();
    }
    worker.as_ref().is_some_and(|w| w.submit(job))
}

/// Opens the image dialog on a helper thread and sends the chosen path (or
/// `None`) back. `false` if the thread could not start.
fn start_cover_dialog(
    tx: &Sender<CoverPick>,
    ctx: &egui::Context,
    (track, session): (TrackId, u64),
    pick: impl FnOnce() -> Option<PathBuf> + Send + 'static,
) -> bool {
    let (tx, ctx) = (tx.clone(), ctx.clone());
    let spawned = std::thread::Builder::new()
        .name("fp-cover-dialog".to_owned())
        .spawn(move || {
            let _ = tx.send((track, session, pick()));
            ctx.request_repaint();
        });
    if let Err(e) = &spawned {
        tracing::error!(error = %e, "could not open the image dialog");
    }
    spawned.is_ok()
}

/// The native dialogs on desktop; on Android the mobile shell gives its
/// own (`with_platform`) and, until it does, nothing can be picked or
/// written.
fn system_platform() -> Arc<dyn Platform> {
    #[cfg(not(target_os = "android"))]
    return Arc::new(crate::platform::DesktopPlatform);
    #[cfg(target_os = "android")]
    return Arc::new(crate::platform::NoPlatform);
}

/// Opens files and links through `platform`, logging what fails.
fn platform_opener(platform: Arc<dyn Platform>) -> Opener {
    Arc::new(move |path: &Path| {
        if let Err(error) = platform.open_url(&path.to_string_lossy()) {
            tracing::warn!(%error, path = %path.display(), "could not open the file or link");
        }
    })
}

/// Why a save failed, in the interface language.
fn tag_error_text(i18n: &I18n, error: &fp_analysis::tags::TagWriteError) -> String {
    use fp_analysis::tags::TagWriteError as E;
    match error {
        E::Unsupported => i18n.tr("tags-error-unsupported"),
        E::NotFound => i18n.tr("tags-error-not-found"),
        E::Denied => i18n.tr("tags-error-denied"),
        E::InvalidDate => i18n.tr("tags-error-invalid-date"),
        E::InvalidField(field) => i18n.tr_args(
            "tags-error-invalid-field",
            &[("field", i18n.tr(&tag_editor::field_key(*field)).into())],
        ),
        E::CoverNotStorable => i18n.tr("tags-error-cover-not-stored"),
        E::InvalidCover(_) => i18n.tr("tags-error-cover"),
        E::Other(detail) => i18n.tr_args("tags-error-other", &[("detail", detail.clone().into())]),
    }
}

/// A refused command, in the interface language; `categories` names the
/// category a refusal is about.
pub(crate) fn error_text(i18n: &I18n, error: &ModelError, categories: &Categories) -> String {
    match error {
        ModelError::LastPlaylist => i18n.tr("error-last-playlist"),
        ModelError::PlaylistOnAir(_) => i18n.tr("error-playlist-on-air"),
        ModelError::EntryOnAir(_) => i18n.tr("error-entry-on-air"),
        ModelError::StopAfterInSingle => i18n.tr("error-stop-after-single"),
        ModelError::PlayerCountOutOfRange { max, .. } => {
            i18n.tr_args("error-player-count", &[("max", (*max).into())])
        }
        ModelError::PlayerBusy(_) => i18n.tr("error-player-busy"),
        ModelError::UnknownPlayer(_)
        | ModelError::UnknownPlaylist(_)
        | ModelError::UnknownEntry(_)
        | ModelError::UnknownCart(_)
        | ModelError::UnknownCartPage(_)
        | ModelError::UnknownCartPosition(_)
        | ModelError::UnknownCategory(_)
        | ModelError::UnknownRotation(_)
        | ModelError::UnknownTemplate(_)
        | ModelError::UnknownBlock(_)
        | ModelError::UnknownItem
        | ModelError::UnknownTrack(_) => i18n.tr("error-not-found"),
        ModelError::FolderAlreadyWatched(other) => match categories.get(*other) {
            Some(category) => i18n.tr_args(
                "error-folder-watched-by",
                &[("category", category.name.clone().into())],
            ),
            // Deleted meanwhile.
            None => i18n.tr("error-folder-watched"),
        },
        ModelError::CategoryNameEmpty => i18n.tr("error-category-name-empty"),
        ModelError::CategoryNameTaken => i18n.tr("error-category-name-taken"),
        ModelError::CategoryTooDeep => i18n.tr("error-category-too-deep"),
        ModelError::LibraryOnAir(holds) => i18n.tr_args(
            "error-library-on-air",
            &[
                ("entries", holds.entries.len().into()),
                ("carts", holds.carts.len().into()),
            ],
        ),
        ModelError::CategoryIntoItself => i18n.tr("error-category-into-itself"),
        ModelError::InvalidMarker => i18n.tr("error-invalid-marker"),
        ModelError::InvalidTrim => i18n.tr("error-invalid-trim"),
        ModelError::LastCartPage => i18n.tr("error-last-cart-page"),
        ModelError::CartsWouldBeLost => i18n.tr("error-carts-would-be-lost"),
        ModelError::CartGridOutOfRange => i18n.tr("error-cart-grid"),
        ModelError::FaderLocked(_) => i18n.tr("tip-volume-locked"),
        ModelError::NoPlaylists => i18n.tr("error-no-playlists"),
        ModelError::BadLayout => i18n.tr("error-bad-layout"),
        ModelError::LastPanel => i18n.tr("error-last-panel"),
        ModelError::LayoutLocked => i18n.tr("error-layout-locked"),
        ModelError::InvalidRotationStep => i18n.tr("error-rotation-step"),
        ModelError::EmptyRotationName => i18n.tr("error-rotation-name-empty"),
        ModelError::EmptyRotation => i18n.tr("error-rotation-empty"),
        ModelError::LastRotation => i18n.tr("error-last-rotation"),
        ModelError::RotationNotLast => i18n.tr("error-schedule-rotation-last"),
        ModelError::LogRowLocked => i18n.tr("error-log-row-locked"),
        ModelError::PastDate => i18n.tr("error-log-past-date"),
        ModelError::EmptyTemplateName => i18n.tr("error-template-name-empty"),
        ModelError::LastTemplate => i18n.tr("error-last-template"),
        ModelError::TemplateInUse => i18n.tr("error-template-in-use"),
        ModelError::BlockTimeTaken => i18n.tr("error-block-time-taken"),
        ModelError::FillerPlaylist(_) => i18n.tr("error-filler-playlist"),
    }
}

fn top_bar(
    ui: &mut Ui,
    scene: &Scene<'_>,
    view_state: &mut ViewState,
    pending: &[fp_model::Pending],
    phone: bool,
    names: pending::DeviceNames<'_>,
) {
    let rect = ui.max_rect();
    ui.painter().rect_filled(rect, 0.0, theme::NEUTRAL_900);
    ui.painter().rect_filled(
        Rect::from_min_size(
            egui::pos2(rect.left(), rect.bottom() - 1.0),
            vec2(rect.width(), 1.0),
        ),
        0.0,
        theme::NEUTRAL_800,
    );
    ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
    // The clock and the buttons first, from the right end, so that the
    // panel tiles on the left know where they must stop.
    let mut right = ui.new_child(
        UiBuilder::new()
            .id_salt("top-bar-right")
            .max_rect(rect)
            .layout(Layout::right_to_left(Align::Center)),
    );
    top_bar_right(&mut right, scene, view_state, pending, names);
    let right_edge = right.min_rect().left();
    ui.add_space(10.0);
    if phone {
        // Mobile spec §6: a phone shows one screen at a time.
        let landscape = view_state.area.is_some_and(|a| a.width() > a.height());
        super::touch::screen_tiles(
            ui,
            scene,
            &mut view_state.phone,
            right_edge - 12.0,
            landscape,
        );
        return;
    }
    // RL15: the panel tiles and the layout menu, on the left, 12 points
    // clear of the right-hand block.
    if let Some(window) = panels::layout_controls(ui, scene, &view_state.library, right_edge - 12.0)
    {
        view_state.window_request = Some(window);
    }
}

/// The top bar's right-hand block, laid out from the right end: the clock,
/// Settings and About (a phone's More menu instead) and the
/// pending-changes tile.
fn top_bar_right(
    ui: &mut Ui,
    scene: &Scene<'_>,
    view_state: &mut ViewState,
    pending: &[fp_model::Pending],
    names: pending::DeviceNames<'_>,
) {
    // A phone keeps only the icons, as large as a fingertip (mobile spec §6).
    let phone = view_state.phone_active;
    let height = if phone { super::touch::TARGET } else { 24.0 };
    ui.spacing_mut().item_spacing = vec2(if phone { 6.0 } else { 12.0 }, 0.0);
    ui.add_space(if phone { 6.0 } else { 10.0 });
    // A narrow phone leaves the clock out: the tabs need the room.
    if !phone || ui.max_rect().width() >= super::touch::CLOCK_MIN_WIDTH {
        let clock = chrono::Local::now().format("%H:%M:%S").to_string();
        widgets::tabular_label(ui, &clock, &font(13.0), theme::NEUTRAL_200);
    }
    if phone {
        // Right to left: More, then the lock beside the tabs (PL1).
        super::touch::more_menu(ui, scene, view_state);
        super::touch::lock_tile(ui, scene);
    } else {
        settings_and_about(ui, scene, view_state);
    }
    if !pending.is_empty() {
        let i18n = scene.i18n;
        let label = i18n.tr("top-settings-pending");
        let tip = pending
            .iter()
            .map(|p| pending::describe(i18n, scene.state, names, p))
            .collect::<Vec<_>>()
            .join("\n");
        let width = if phone {
            height
        } else {
            ui.painter()
                .layout_no_wrap(label.clone(), font(12.0), theme::AMBER)
                .size()
                .x
                + 34.0
        };
        let style = TileStyle {
            border: theme::AMBER,
            content: theme::AMBER,
            hover_fill: theme::NEUTRAL_800,
            ..TileStyle::plain()
        };
        if widgets::tile_without_tooltip(ui, vec2(width, height), &label, true, style, |p, r, c| {
            let text = if phone {
                egui_phosphor::regular::HOURGLASS.to_owned()
            } else {
                format!("{} {label}", egui_phosphor::regular::HOURGLASS)
            };
            let size = if phone { 18.0 } else { 12.0 };
            p.text(r.center(), egui::Align2::CENTER_CENTER, text, font(size), c);
        })
        .on_hover_text(tip)
        .clicked()
        {
            view_state.pending_open = true;
        }
    }
}

/// The desktop's Settings and About tiles.
fn settings_and_about(ui: &mut Ui, scene: &Scene<'_>, view_state: &mut ViewState) {
    let label = scene.i18n.tr("top-settings");
    let width = ui
        .painter()
        .layout_no_wrap(label.clone(), font(12.0), theme::NEUTRAL_300)
        .size()
        .x
        + 34.0;
    let style = TileStyle {
        border: theme::NEUTRAL_800,
        hover_fill: theme::NEUTRAL_800,
        ..TileStyle::plain()
    };
    if widgets::tile(ui, vec2(width, 24.0), &label, true, style, |p, r, c| {
        let text = format!("{} {label}", egui_phosphor::regular::GEAR_SIX);
        p.text(r.center(), egui::Align2::CENTER_CENTER, text, font(12.0), c);
    })
    .clicked()
    {
        view_state.settings_open = true;
    }
    let about = scene.i18n.tr("tip-about");
    if widgets::tile(ui, vec2(24.0, 24.0), &about, true, style, |p, r, c| {
        p.text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            egui_phosphor::regular::INFO,
            font(14.0),
            c,
        );
    })
    .clicked()
    {
        view_state.about_open = true;
    }
}

/// The status bar's legend: each swatch colour and the message naming it.
/// The MIX swatch is the colour of the lit mix marker on the waveform and the
/// Outro swatch the colour of the outro line.
pub fn status_legend() -> [(Color32, &'static str); 5] {
    [
        (widgets::mix_marker_color(true), "legend-mix"),
        (theme::OUTRO_LINE, "legend-outro"),
        (theme::INTRO, "legend-intro"),
        (theme::NEXT_ROW, "legend-next"),
        (theme::ON_AIR_ROW, "legend-on-air"),
    ]
}

/// The width of a status-bar text.
fn status_text_width(ui: &Ui, text: &str) -> f32 {
    ui.painter()
        .layout_no_wrap(text.to_owned(), font(11.0), theme::NEUTRAL_500)
        .size()
        .x
}

/// The width of one legend item: its swatch, the gap and its label.
fn legend_width(ui: &Ui, label: &str) -> f32 {
    8.0 + 6.0 + status_text_width(ui, label)
}

/// Main spec §6.1: the status bar's analysis item and its tooltip, while
/// anything is analysed or measured.
fn analysis_status(scene: &Scene<'_>) -> Option<(String, String)> {
    let a = scene.analysis;
    if !a.is_busy() {
        return None;
    }
    let t = scene.i18n;
    let measuring = t.tr_args("status-measuring", &[("count", a.loudness.into())]);
    let text = if a.tracks() > 0 {
        t.tr_args("status-analysing", &[("count", a.tracks().into())])
    } else {
        measuring.clone()
    };
    let mut lines = Vec::new();
    if !a.running.is_empty() {
        lines.push(t.tr("tip-analysis-running"));
        for id in &a.running {
            if let Some(track) = scene.state.library.get(*id) {
                let name = track.path.file_name().map_or_else(
                    || track.path.display().to_string(),
                    |n| n.to_string_lossy().into_owned(),
                );
                lines.push(format!("• {name}"));
            }
        }
    }
    if !a.queued.is_empty() {
        lines.push(t.tr_args("tip-analysis-waiting", &[("count", a.queued.len().into())]));
    }
    if let Some(pass) = a.pass {
        lines.push(t.tr_args(
            "tip-analysis-pass",
            &[("done", pass.done.into()), ("total", pass.total.into())],
        ));
    }
    if a.loudness > 0 {
        lines.push(measuring);
    }
    Some((text, lines.join("\n")))
}

fn legend(ui: &mut Ui, color: Color32, label: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
        let text = |ui: &mut Ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(label)
                        .font(font(11.0))
                        .color(theme::NEUTRAL_500),
                )
                .selectable(false),
            );
        };
        let swatch = |ui: &mut Ui| {
            let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
            ui.painter().rect_filled(r, 0.0, color);
        };
        // The swatch comes first in reading order: in a right-to-left bar
        // (which this row inherits) the first widget is the rightmost.
        if ui.layout().prefer_right_to_left() {
            text(ui);
            swatch(ui);
        } else {
            swatch(ui);
            text(ui);
        }
    });
}

/// The status bar's alerts, most urgent first: a lost device, dropouts,
/// the audio focus, the services' faults.
fn status_alerts(scene: &Scene<'_>, view_state: &ViewState, faults: u64) -> Vec<String> {
    let t = scene.i18n;
    let mut alerts: Vec<String> = scene
        .telemetry
        .buses
        .iter()
        .filter(|b| b.health == BusHealth::Lost)
        .map(|b| {
            t.tr_args(
                "alert-device-lost",
                &[("device", b.key.device.clone().into())],
            )
        })
        .collect();
    alerts.extend(view_state.dropouts.alerts(scene.time, scene.state, t));
    // MB4: playout goes on; the operator only learns why the phone may
    // be mixing another app in.
    if scene.platform.audio_focus_lost() {
        alerts.push(t.tr("alert-audio-focus-lost"));
    }
    if faults > 0 {
        alerts.push(t.tr_args("alert-services-fault", &[("count", faults.into())]));
    }
    alerts
}

/// Whether the status bar has something to say besides its legend and the
/// platform: an alert, a notice or the analysis at work. A phone in
/// landscape shows the bar only then (PL28).
fn status_news(scene: &Scene<'_>, view_state: &ViewState, faults: u64) -> bool {
    !status_alerts(scene, view_state, faults).is_empty()
        || view_state
            .notice
            .as_ref()
            .is_some_and(|(_, until)| *until > scene.time)
        || analysis_status(scene).is_some()
}

fn status_bar(ui: &mut Ui, scene: &Scene<'_>, view_state: &ViewState, faults: u64) {
    let rect = ui.max_rect();
    ui.painter().rect_filled(rect, 0.0, theme::NEUTRAL_900);
    ui.painter().rect_filled(
        Rect::from_min_size(rect.min, vec2(rect.width(), 1.0)),
        0.0,
        theme::NEUTRAL_800,
    );
    let t = scene.i18n;
    ui.spacing_mut().item_spacing = vec2(18.0, 0.0);
    ui.add_space(12.0);
    let alerts = status_alerts(scene, view_state, faults);
    let notice = view_state
        .notice
        .as_ref()
        .filter(|(_, until)| *until > scene.time)
        .map(|(text, _)| text.clone());
    // The text on the left: an alert or a notice must stay readable, the
    // shortcut hints may be cut to nothing.
    let (text, color, keep) = if let Some(alert) = alerts.first() {
        (alert.clone(), theme::ON_AIR_TEXT, true)
    } else if let Some(notice) = notice {
        (notice, theme::AMBER, true)
    } else if view_state.touch {
        // The hints name keys, double clicks and right clicks.
        (String::new(), theme::NEUTRAL_500, false)
    } else {
        (t.tr("status-hints"), theme::NEUTRAL_500, false)
    };
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing = vec2(18.0, 0.0);
        ui.add_space(12.0);
        ui.add(
            egui::Label::new(
                RichText::new(platform_label(t, scene.state))
                    .font(font(11.0))
                    .color(theme::NEUTRAL_500),
            )
            .selectable(false),
        );
        // Main spec §6.1: the room left of the platform goes first to an
        // alert or notice, then to the analysis item, then to the legend,
        // whose items give way from the inside out.
        let gap = ui.spacing().item_spacing.x;
        let mut budget = ui.available_width();
        if keep {
            budget -= status_text_width(ui, &text) + gap;
        }
        let busy = analysis_status(scene).filter(|(busy, _)| {
            let width = status_text_width(ui, busy) + gap;
            let fits = width <= budget;
            if fits {
                budget -= width;
            }
            fits
        });
        for (color, key) in status_legend() {
            let label = t.tr(key);
            let width = legend_width(ui, &label) + gap;
            if width > budget {
                break;
            }
            budget -= width;
            legend(ui, color, &label);
        }
        if let Some((busy, tip)) = busy {
            ui.add(
                egui::Label::new(
                    RichText::new(busy)
                        .font(font(11.0))
                        .color(theme::NEUTRAL_400),
                )
                .selectable(false),
            )
            .on_hover_text(tip);
        }
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.add(
                egui::Label::new(RichText::new(text).font(font(11.0)).color(color))
                    .selectable(false)
                    .truncate(),
            );
        });
    });
}

/// One log line for a change of the frame rate (adaptive frame rate spec
/// AF7).
fn log_rate(note: &super::view::RateNote) {
    use super::view::RateNote;
    match note {
        RateNote::Limited {
            fps,
            cost_ms,
            budget,
        } => tracing::info!(
            fps = format_args!("{fps:.1}"),
            frame_ms = format_args!("{cost_ms:.1}"),
            budget_percent = budget,
            "frame rate limited: frames cost more than the budget"
        ),
        RateNote::Changed {
            fps,
            cost_ms,
            budget,
        } => tracing::info!(
            fps = format_args!("{fps:.1}"),
            frame_ms = format_args!("{cost_ms:.1}"),
            budget_percent = budget,
            "frame rate changed"
        ),
        RateNote::Restored { fps } => {
            tracing::info!(
                fps = format_args!("{fps:.1}"),
                "frame rate back to the maximum"
            );
        }
    }
}
