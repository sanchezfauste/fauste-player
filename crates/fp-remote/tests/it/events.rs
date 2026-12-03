#![allow(clippy::unwrap_used)]
use crate::support;

use fp_model::{Command, MarkerKind, Transport};
use fp_remote::control::Playback;
use fp_remote::events::{Event, diff, position};
use support::demo_state;

fn names(events: &[Event]) -> Vec<&'static str> {
    events.iter().map(Event::name).collect()
}

#[test]
fn an_unchanged_snapshot_has_no_events() {
    let s = demo_state();
    assert!(diff(&s, &s.clone(), &Playback::default()).is_empty());
}

#[test]
fn playing_changes_the_player_and_its_playlist() {
    let old = demo_state();
    let mut new = old.clone();
    let p = new.players[0].id;
    fp_model::apply(&mut new, Command::Play(p)).unwrap();
    let events = diff(&old, &new, &Playback::default());
    assert!(names(&events).contains(&"player"));
    assert!(names(&events).contains(&"playlist"));
    let Some(Event::Player(dto)) = events.iter().find(|e| e.name() == "player") else {
        panic!("{events:?}")
    };
    assert_eq!(dto.id, p);
    assert_eq!(dto.transport, "playing");
}

#[test]
fn a_fader_lock_alone_is_a_player_change() {
    // Bit-perfect spec BF13: the volume is already at 100 %, so only
    // `fader_locked` changes when the player lands on a bit-perfect output.
    let old = demo_state();
    let p = old.players[0].id;
    assert!((old.players[0].volume - 1.0).abs() < f32::EPSILON);
    let mut new = old.clone();
    support::lock_first_player(&mut new);
    let events = diff(&old, &new, &Playback::default());
    let Some(Event::Player(dto)) = events.iter().find(|e| e.name() == "player") else {
        panic!("{events:?}")
    };
    assert_eq!(dto.id, p);
    assert!(dto.fader_locked);
}

#[test]
fn a_moving_position_alone_is_not_a_player_change() {
    let mut old = demo_state();
    let p = old.players[0].id;
    fp_model::apply(&mut old, Command::Play(p)).unwrap();
    let new = old.clone();
    let pb = Playback {
        players: vec![(p, 42.0)],
        ..Default::default()
    };
    assert!(diff(&old, &new, &pb).is_empty());
}

#[test]
fn a_deleted_playlist_is_announced() {
    let old = demo_state();
    let mut new = old.clone();
    let night = new.playlists.iter().nth(1).unwrap().id;
    fp_model::apply(&mut new, Command::DeletePlaylist(night)).unwrap();
    let events = diff(&old, &new, &Playback::default());
    assert!(
        matches!(events.as_slice(), [Event::PlaylistRemoved(r)] if r.id == night),
        "{events:?}"
    );
}

#[test]
fn a_marker_change_announces_the_track() {
    let old = demo_state();
    let mut new = old.clone();
    let t = new.playlists.iter().next().unwrap().entries[0].track;
    fp_model::apply(
        &mut new,
        Command::SetMarker {
            track: t,
            kind: MarkerKind::IntroEnd,
            secs: Some(9.0),
        },
    )
    .unwrap();
    assert!(names(&diff(&old, &new, &Playback::default())).contains(&"track"));
}

/// Snapshots that share their library announce no track; one edited track
/// announces exactly itself.
#[test]
fn track_events_follow_library_changes_only() {
    let old = demo_state();
    let shared = old.clone();
    let tracks = |events: &[Event]| names(events).iter().filter(|n| **n == "track").count();
    assert_eq!(tracks(&diff(&old, &shared, &Playback::default())), 0);
    let mut new = old.clone();
    let t = new.playlists.iter().next().unwrap().entries[0].track;
    fp_model::apply(
        &mut new,
        Command::SetMarker {
            track: t,
            kind: MarkerKind::IntroEnd,
            secs: Some(9.0),
        },
    )
    .unwrap();
    assert_eq!(tracks(&diff(&old, &new, &Playback::default())), 1);
}

#[test]
fn firing_a_cart_changes_the_cartwall() {
    let old = demo_state();
    let mut new = old.clone();
    let c = new.cartwall.pages[0].carts[0].id;
    fp_model::apply(&mut new, Command::FireCart(c)).unwrap();
    assert_eq!(
        names(&diff(&old, &new, &Playback::default())),
        vec!["cartwall"]
    );
}

#[test]
fn a_different_player_count_sends_the_whole_state() {
    let old = demo_state();
    let mut new = old.clone();
    fp_model::apply(&mut new, Command::SetPlayerCount(2)).unwrap();
    assert_eq!(
        names(&diff(&old, &new, &Playback::default())),
        vec!["state"]
    );
}

#[test]
fn position_only_while_something_plays() {
    let mut s = demo_state();
    assert!(position(&s, &Playback::default()).is_none());
    let p = s.players[0].id;
    fp_model::apply(&mut s, Command::Play(p)).unwrap();
    assert_eq!(s.players[0].transport, Transport::Playing);
    let pos = position(
        &s,
        &Playback {
            players: vec![(p, 20.0)],
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(pos.players[0].elapsed_secs, Some(20.0));
    assert_eq!(pos.players[0].remaining_secs, Some(160.0));
    assert!(pos.carts.is_empty());
}

#[test]
fn events_serialise_to_json() {
    let old = demo_state();
    let mut new = old.clone();
    let c = new.cartwall.pages[0].carts[0].id;
    fp_model::apply(&mut new, Command::FireCart(c)).unwrap();
    let json: serde_json::Value =
        serde_json::from_str(&diff(&old, &new, &Playback::default())[0].json()).unwrap();
    assert!(json["playing"].is_array());
}

mod automation {
    use super::support::{self, auto_now, log_and_fill};
    use fp_model::Command;
    use fp_remote::events::{AutomationWatch, Event};

    fn names(events: &[Event]) -> Vec<&'static str> {
        events.iter().map(Event::name).collect()
    }

    #[test]
    fn the_first_look_is_a_baseline() {
        let s = support::automation_state();
        let mut watch = AutomationWatch::default();
        assert!(watch.changes(&s, 1).is_empty());
    }

    #[test]
    fn a_command_that_starts_automation_emits_automation_and_log() {
        let mut s = support::automation_state();
        let mut watch = AutomationWatch::default();
        watch.changes(&s, 1);
        let (log, _) = log_and_fill(&s);
        support::run(&mut s, Command::Play(log));
        let events = watch.changes(&s, 2);
        let names = names(&events);
        assert!(names.contains(&"automation"), "{names:?}");
        assert!(names.contains(&"log"), "{names:?}");
        let Some(Event::Automation(dto)) = events.iter().find(|e| e.name() == "automation") else {
            panic!("{events:?}")
        };
        assert!(dto.running);
        assert_eq!(dto.revision, 2);
    }

    #[test]
    fn the_clock_alone_moves_a_row_and_emits_log_once() {
        let mut s = support::automation_state();
        let mut watch = AutomationWatch::default();
        watch.changes(&s, 1);
        // Automation stopped: the 21:00 block's start passes and its rows
        // turn missed, with no command.
        support::set_clock(&mut s, auto_now() + chrono::TimeDelta::minutes(70));
        let events = watch.changes(&s, 1);
        assert!(names(&events).contains(&"log"), "{events:?}");
        assert!(watch.changes(&s, 1).is_empty());
    }

    #[test]
    fn each_new_as_run_entry_is_emitted_once() {
        let mut s = support::automation_state();
        let mut watch = AutomationWatch::default();
        watch.changes(&s, 1);
        let (log, _) = log_and_fill(&s);
        support::run(&mut s, Command::Play(log));
        let first: Vec<u64> = watch
            .changes(&s, 2)
            .iter()
            .filter_map(|e| match e {
                Event::AsRun(dto) => Some(dto.seq),
                _ => None,
            })
            .collect();
        assert_eq!(first.len(), 1, "{first:?}");
        let again = watch.changes(&s, 2);
        assert!(!names(&again).contains(&"as_run"), "{again:?}");
    }

    #[test]
    fn nothing_changes_nothing_is_emitted() {
        let mut s = support::automation_state();
        let (log, _) = log_and_fill(&s);
        support::run(&mut s, Command::Play(log));
        let mut watch = AutomationWatch::default();
        watch.changes(&s, 1);
        assert!(watch.changes(&s, 1).is_empty());
    }

    #[test]
    fn a_model_without_automation_emits_nothing() {
        let s = support::demo_state();
        let mut watch = AutomationWatch::default();
        watch.changes(&s, 1);
        assert!(watch.changes(&s, 2).is_empty());
    }
}

/// Final review: RA11, the Log is in `position` while the music fill plays
/// for it (its own transport is stopped then).
#[test]
fn position_includes_the_log_while_the_fill_plays_for_it() {
    let mut s = support::automation_state();
    let (log, fill) = support::log_and_fill(&s);
    support::run(&mut s, Command::Play(log));
    let pos = position(&s, &Playback::default()).unwrap();
    let ids: Vec<fp_model::PlayerId> = pos.players.iter().map(|p| p.id).collect();
    assert!(ids.contains(&log), "{ids:?}");
    assert!(ids.contains(&fill), "{ids:?}");
}
