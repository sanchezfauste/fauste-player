//! The floating windows' saved state (Music fill and Automation windows
//! spec WF1, PS1): whether each is open, where, and minimised or
//! maximised. Session state, saved with the players; not part of
//! `Config`. The library window keeps its own `LibraryView`, whose four
//! window fields have the same meaning.

use serde::{Deserialize, Serialize};

use crate::layout::lenient;
use crate::library_view::good_rect;

/// One window's place and state. Every field loads leniently.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowView {
    #[serde(deserialize_with = "lenient")]
    pub open: bool,
    /// x, y, width, height in points; `None`: the default place.
    #[serde(deserialize_with = "lenient")]
    pub rect: Option<[f32; 4]>,
    #[serde(deserialize_with = "lenient")]
    pub minimised: bool,
    #[serde(deserialize_with = "lenient")]
    pub maximised: bool,
}

impl WindowView {
    /// The view with a rectangle that is not usable dropped (the window
    /// then opens at its default place).
    pub fn repaired(mut self) -> WindowView {
        self.rect = self.rect.filter(|r| good_rect(*r));
        self
    }
}

/// The floating windows besides the library's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WindowId {
    MusicFill,
    Automation,
}

/// Every floating window's view.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Windows {
    #[serde(deserialize_with = "lenient")]
    pub music_fill: WindowView,
    #[serde(deserialize_with = "lenient")]
    pub automation: WindowView,
}

impl Windows {
    pub fn get(&self, id: WindowId) -> &WindowView {
        match id {
            WindowId::MusicFill => &self.music_fill,
            WindowId::Automation => &self.automation,
        }
    }

    pub fn get_mut(&mut self, id: WindowId) -> &mut WindowView {
        match id {
            WindowId::MusicFill => &mut self.music_fill,
            WindowId::Automation => &mut self.automation,
        }
    }

    /// Both views repaired.
    pub fn repaired(self) -> Windows {
        Windows {
            music_fill: self.music_fill.repaired(),
            automation: self.automation.repaired(),
        }
    }
}

/// The saved windows, a bad field taking its default; `None` only when
/// the value is not an object at all.
pub fn lenient_windows(value: serde_json::Value) -> Option<Windows> {
    Windows::deserialize(value).ok().map(Windows::repaired)
}
