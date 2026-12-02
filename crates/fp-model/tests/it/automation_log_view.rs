#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Automation remote spec RA3: what the Log shows while the music fill
//! plays for it, one helper for the desktop header and the remote API.

use fp_model::Command;

use crate::automation_rig::{Rig, song};

fn rig() -> Rig {
    Rig::new(vec![(11, 0, vec![song(1)])])
}

#[test]
fn the_log_shows_the_fill_while_it_is_current() {
    let mut r = rig();
    r.at_hms(10, 0, 0);
    r.apply(Command::StartAutomation);
    assert_eq!(
        fp_model::automation::log_fill_player(&r.s),
        Some(r.filler_player())
    );
}

#[test]
fn the_log_shows_the_fill_paused_by_the_log() {
    let mut r = rig();
    r.at_hms(10, 0, 0);
    r.apply(Command::StartAutomation);
    let log = r.schedule_player();
    r.apply(Command::Pause(log));
    assert_eq!(
        fp_model::automation::log_fill_player(&r.s),
        Some(r.filler_player())
    );
}

#[test]
fn the_log_shows_its_own_row_otherwise() {
    let mut r = rig();
    r.at_hms(10, 0, 0);
    assert_eq!(fp_model::automation::log_fill_player(&r.s), None);
    r.apply(Command::StartAutomation);
    r.at_hms(11, 0, 0);
    assert!(r.playing(r.schedule_player()).is_some());
    assert_eq!(fp_model::automation::log_fill_player(&r.s), None);
}
