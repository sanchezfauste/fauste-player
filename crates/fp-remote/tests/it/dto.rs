#![allow(clippy::unwrap_used)]
use crate::support;

use fp_model::{Command, MarkerKind, PlayerId};
use fp_remote::control::Playback;
use fp_remote::dto;
use support::demo_state;

#[test]
fn the_state_lists_players_in_display_order_with_one_based_positions() {
    let s = demo_state();
    let out = dto::state(
        &s,
        &Playback {
            revision: 7,
            ..Default::default()
        },
    );
    assert_eq!(out.revision, 7);
    assert_eq!(out.players.len(), 4);
    assert_eq!(out.players[0].position, Some(1));
    assert_eq!(out.players[3].position, Some(4));
    assert_eq!(out.players[0].transport, "stopped");
    assert_eq!(out.players[0].mode, "continuous");
    assert_eq!(out.playlists.len(), 2);
    assert_eq!(out.playlists[0].entry_count, 3);
}

#[test]
fn a_player_reports_next_fader_and_times_like_the_ui() {
    let mut s = demo_state();
    let p = s.players[0].id;
    fp_model::apply(&mut s, Command::Play(p)).unwrap();
    s.players[0].volume = 1.0;
    let playback = Playback {
        players: vec![(p, 30.0)],
        ..Default::default()
    };
    let out = dto::player(&s, &playback, p).unwrap();
    assert_eq!(out.transport, "playing");
    assert_eq!(out.fader, 1.0);
    let current = out.current.unwrap();
    assert_eq!(current.track.title, format!("Title {}", current.track.id.0));
    assert_eq!(out.elapsed_secs, Some(30.0));
    assert_eq!(out.remaining_secs, Some(150.0));
    assert!(out.next.is_some());
    assert!(dto::player(&s, &playback, PlayerId(999_999)).is_none());
}

#[test]
fn a_stopped_player_without_current_has_no_times() {
    let s = demo_state();
    let out = dto::player(&s, &Playback::default(), s.players[1].id).unwrap();
    assert!(out.current.is_none());
    assert_eq!(out.elapsed_secs, None);
    assert_eq!(out.remaining_secs, None);
}

#[test]
fn playlist_entries_say_who_plays_them() {
    let mut s = demo_state();
    let p = s.players[0].id;
    fp_model::apply(&mut s, Command::Play(p)).unwrap();
    let list = s.playlists.first_id().unwrap();
    let out = dto::playlist(&s, list).unwrap();
    assert_eq!(out.entries.len(), 3);
    assert_eq!(out.entries[0].on_air, vec![p]);
    assert!(out.entries[1].next_on.contains(&p));
    assert!(!out.entries[0].repeat);
}

#[test]
fn a_track_carries_markers_and_hides_its_path() {
    let mut s = demo_state();
    let id = s.playlists.iter().next().unwrap().entries[0].track;
    fp_model::apply(
        &mut s,
        Command::SetMarker {
            track: id,
            kind: MarkerKind::IntroEnd,
            secs: Some(12.0),
        },
    )
    .unwrap();
    let out = dto::track(&s, id).unwrap();
    assert_eq!(out.kind, "music");
    assert_eq!(out.file_state, "ok");
    let intro = out.markers.intro_end.clone().unwrap();
    assert_eq!(intro.secs, 12.0);
    assert_eq!(intro.source, "manual");
    let json = serde_json::to_string(&out).unwrap();
    assert!(!json.contains("/m/"), "{json}");
}

#[test]
fn the_cartwall_shows_its_page_and_carts() {
    let s = demo_state();
    let out = dto::cartwall(&s, &Playback::default());
    let page = &out.pages[0];
    assert_eq!(out.shown_page, Some(page.id));
    assert_eq!(page.carts[0].index, 0);
    assert!(page.carts[0].track.is_some());
    assert!(page.carts[1].track.is_none());
    assert_eq!(page.carts[0].kind, "jingle");
    assert!(out.playing.is_empty());
    assert_eq!(out.cue, None);
}

#[test]
fn a_playing_cart_reports_its_times() {
    let mut s = demo_state();
    let cart = s.cartwall.pages[0].carts[0].id;
    fp_model::apply(&mut s, Command::FireCart(cart)).unwrap();
    let playback = Playback {
        carts: vec![(cart, 10.0)],
        ..Default::default()
    };
    let out = dto::cartwall(&s, &playback);
    assert_eq!(out.playing[0].cart, cart);
    assert_eq!(out.playing[0].elapsed_secs, Some(10.0));
    assert_eq!(out.playing[0].remaining_secs, Some(170.0));
}

#[test]
fn cart_times_are_clamped_and_unknown_without_a_duration() {
    let mut s = demo_state();
    let cart = s.cartwall.pages[0].carts[0].id;
    fp_model::apply(&mut s, Command::FireCart(cart)).unwrap();
    let late = Playback {
        carts: vec![(cart, 500.0)],
        ..Default::default()
    };
    assert_eq!(
        dto::cartwall(&s, &late).playing[0].remaining_secs,
        Some(0.0)
    );
    let t = s.cartwall.pages[0].carts[0].track.unwrap();
    s.library.get_mut(t).unwrap().duration_secs = 0.0;
    let out = dto::cartwall(
        &s,
        &Playback {
            carts: vec![(cart, 3.0)],
            ..Default::default()
        },
    );
    assert_eq!(out.playing[0].remaining_secs, None);
}

/// A long waveform is reduced to at most `max` buckets: whole groups of
/// buckets, each with the lowest minimum, the highest maximum and the RMS
/// of their RMS.
#[test]
fn a_waveform_reduces_to_at_most_n_buckets() {
    let w = fp_remote::control::WaveformData {
        bucket_secs: 0.01,
        peaks: vec![[-1, 2, 3], [-5, 1, 4], [0, 9, 0], [-2, 2, 2], [-3, 3, 3]],
    };
    let r = w.reduced(2);
    assert_eq!(r.peaks.len(), 2);
    assert!((r.bucket_secs - 0.03).abs() < 1e-12, "{}", r.bucket_secs);
    // sqrt((9 + 16 + 0) / 3) = 2.886… → 3
    assert_eq!(r.peaks[0], [-5, 9, 3]);
    assert_eq!(r.peaks[1], [-3, 3, 3]);
    assert_eq!(w.reduced(10), w, "short enough already");
    assert_eq!(w.reduced(0), w, "0 means no reduction");
}

fn cut_the_current_track_at(s: &mut fp_model::AppState, p: PlayerId, secs: f64) {
    let entry = s.player(p).unwrap().current.unwrap();
    let track = s.playlists.entry(entry).unwrap().track;
    fp_model::apply(
        s,
        Command::SetMarker {
            track,
            kind: MarkerKind::CueOut,
            secs: Some(secs),
        },
    )
    .unwrap();
}

#[test]
fn a_player_reports_its_remaining_time_to_the_play_range() {
    let mut s = demo_state();
    let p = s.players[0].id;
    fp_model::apply(&mut s, Command::Play(p)).unwrap();
    cut_the_current_track_at(&mut s, p, 100.0);
    let playback = Playback {
        players: vec![(p, 30.0)],
        ..Default::default()
    };
    assert_eq!(
        dto::player(&s, &playback, p).unwrap().remaining_secs,
        Some(70.0)
    );
    s.config.players.use_cue_markers = false;
    assert_eq!(
        dto::player(&s, &playback, p).unwrap().remaining_secs,
        Some(150.0)
    );
}

#[test]
fn bf13_a_player_says_whether_its_fader_is_locked() {
    let mut s = demo_state();
    let p = s.players[0].id;
    let playback = Playback::default();
    assert!(!dto::player(&s, &playback, p).unwrap().fader_locked);
    support::lock_first_player(&mut s);
    let out = dto::player(&s, &playback, p).unwrap();
    assert!(out.fader_locked);
    assert!((out.fader - 1.0).abs() < 1e-6);
    let json = serde_json::to_value(&out).unwrap();
    assert_eq!(json["fader_locked"], serde_json::Value::Bool(true));
}

#[test]
fn n23_a_track_carries_its_loudness_and_edit() {
    let mut s = demo_state();
    let id = s.playlists.iter().next().unwrap().entries[0].track;
    let fresh = dto::track(&s, id).unwrap();
    assert_eq!(fresh.loudness, None, "not measured yet");
    assert_eq!(
        fresh.loudness_edit,
        dto::LoudnessEditDto {
            excluded: false,
            trim_db: 0.0
        }
    );
    s.library.get_mut(id).unwrap().loudness = Some(fp_model::LoudnessMeasurement {
        integrated_lufs: Some(-14.5),
        true_peak_dbtp: -0.5,
    });
    fp_model::apply(
        &mut s,
        Command::SetTrackLoudness {
            track: id,
            excluded: true,
            trim_db: 1.5,
        },
    )
    .unwrap();
    let out = dto::track(&s, id).unwrap();
    assert_eq!(
        out.loudness,
        Some(dto::LoudnessDto {
            integrated_lufs: Some(-14.5),
            true_peak_dbtp: -0.5
        })
    );
    assert_eq!(
        out.loudness_edit,
        dto::LoudnessEditDto {
            excluded: true,
            trim_db: 1.5
        }
    );
    let json = serde_json::to_value(&out).unwrap();
    assert_eq!(json["loudness_edit"]["excluded"], true);
    assert_eq!(json["loudness"]["integrated_lufs"], -14.5);
}

#[test]
fn n23_status_names() {
    use fp_model::{GainLimit, NormalizationStatus as S};
    for (status, name) in [
        (S::Applied { limited: None }, "applied"),
        (
            S::Applied {
                limited: Some(GainLimit::TruePeak),
            },
            "limited_true_peak",
        ),
        (
            S::Applied {
                limited: Some(GainLimit::MaxBoost),
            },
            "limited_max_boost",
        ),
        (S::Off, "off"),
        (S::Excluded, "excluded"),
        (S::NotMeasured, "not_measured"),
        (S::Silent, "silent"),
        (S::BitPerfect, "bit_perfect"),
    ] {
        assert_eq!(dto::normalization_name(status), name);
    }
}

fn normalizing() -> fp_model::AppState {
    let mut s = demo_state();
    s.config.loudness.normalize = true;
    for track_id in s.library.ids() {
        let t = s.library.get_mut(track_id).unwrap();
        t.loudness = Some(fp_model::LoudnessMeasurement {
            integrated_lufs: Some(-20.0),
            true_peak_dbtp: -10.0,
        });
    }
    s
}

#[test]
fn n23_the_player_reports_the_gain_on_air() {
    let mut s = normalizing();
    let p = s.players[0].id;
    let stopped = dto::player(&s, &Playback::default(), p).unwrap();
    assert_eq!(stopped.normalization, None);
    fp_model::apply(&mut s, Command::Play(p)).unwrap();
    let out = dto::player(&s, &Playback::default(), p).unwrap();
    assert_eq!(
        out.normalization,
        Some(dto::NormalizationDto {
            gain_db: 4.0,
            status: "applied"
        })
    );
    let json = serde_json::to_value(&out).unwrap();
    assert_eq!(json["normalization"]["status"], "applied");
    fp_model::apply(&mut s, Command::Pause(p)).unwrap();
    assert!(
        dto::player(&s, &Playback::default(), p)
            .unwrap()
            .normalization
            .is_some(),
        "paused keeps it"
    );
}

#[test]
fn n23_a_bit_perfect_player_reports_unity_gain() {
    let mut s = normalizing();
    support::lock_first_player(&mut s);
    let p = s.players[0].id;
    fp_model::apply(&mut s, Command::Play(p)).unwrap();
    assert_eq!(
        dto::player(&s, &Playback::default(), p)
            .unwrap()
            .normalization,
        Some(dto::NormalizationDto {
            gain_db: 0.0,
            status: "bit_perfect"
        })
    );
}

#[test]
fn n23_a_playing_cart_reports_its_gain() {
    let mut s = normalizing();
    let cart = s.cartwall.pages[0].carts[0].id;
    fp_model::apply(&mut s, Command::FireCart(cart)).unwrap();
    let wall = dto::cartwall(&s, &Playback::default());
    assert_eq!(
        wall.playing[0].normalization,
        dto::NormalizationDto {
            gain_db: 4.0,
            status: "applied"
        }
    );
}

#[test]
fn the_reported_fader_is_the_travel_on_the_mixing_desk_curve() {
    let mut s = demo_state();
    let p = s.players[0].id;
    // -15.9 dB is half the travel.
    s.players[0].volume = 10f32.powf(-15.9 / 20.0);
    let out = dto::player(&s, &Playback::default(), p).unwrap();
    assert!((out.fader - 0.5).abs() < 0.005, "{}", out.fader);
}

/// Cart colour spec CC9: the cart DTO has the colour's name, or `null`.
#[test]
fn cc9_a_cart_has_its_colour_name_or_null() {
    let mut s = demo_state();
    let page = s.cartwall.pages[0].id;
    let c = s.cartwall.pages[0].carts[0].clone();
    fp_model::apply(
        &mut s,
        Command::SetCart {
            page,
            index: 0,
            edit: fp_model::CartEdit {
                name: c.name,
                kind: c.kind,
                looped: c.looped,
                exclusive: c.exclusive,
                color: Some(fp_model::CartColor::Violet),
            },
        },
    )
    .unwrap();
    let out = dto::cartwall(&s, &Playback::default());
    assert_eq!(out.pages[0].carts[0].color, Some("violet"));
    assert_eq!(out.pages[0].carts[1].color, None);
    let json = serde_json::to_value(&out).unwrap();
    assert_eq!(json["pages"][0]["carts"][0]["color"], "violet");
    let plain = &json["pages"][0]["carts"][1];
    assert!(
        plain.get("color").is_some_and(serde_json::Value::is_null),
        "{plain}"
    );
}

#[test]
fn a_track_reports_its_bit_rate_in_bit_per_second() {
    let mut s = demo_state();
    let id = s.library.iter().next().unwrap().id;
    s.library.get_mut(id).unwrap().format = Some(fp_model::AudioFormat {
        sample_rate: 44_100,
        bits: None,
        channels: 2,
        dsd_rate: None,
        bitrate: Some(320_000),
    });
    let t = dto::track(&s, id).unwrap();
    assert_eq!(t.format.unwrap().bitrate, Some(320_000));
}

/// Automation remote spec RA1, RA5: the Music fill and its list are
/// listed with their role (they were hidden before).
#[test]
fn the_api_lists_the_filler_and_its_playlist_with_their_role() {
    let mut s = demo_state();
    fp_model::filler::ensure(&mut s, "Music filler");
    let filler = s.filler.clone().unwrap();
    let out = dto::state(&s, &Playback::default());
    assert_eq!(out.players.len(), 5);
    assert_eq!(out.playlists.len(), 3);
    let p = dto::player(&s, &Playback::default(), filler.player).unwrap();
    assert_eq!((p.role, p.position), ("music_fill", None));
    assert_eq!(
        dto::playlist(&s, filler.playlist).unwrap().role,
        "music_fill"
    );
}

#[test]
fn players_lists_the_automation_players_first_with_their_roles() {
    let s = support::automation_state();
    let out = dto::players(&s, &Playback::default());
    let roles: Vec<&str> = out.iter().map(|p| p.role).collect();
    assert_eq!(
        roles,
        ["log", "music_fill", "player", "player", "player", "player"]
    );
    let positions: Vec<Option<usize>> = out.iter().map(|p| p.position).collect();
    assert_eq!(positions, [None, None, Some(1), Some(2), Some(3), Some(4)]);
    assert_eq!(out[0].playlist, None);
    assert!(out[1].playlist.is_some());
}

#[test]
fn the_log_follows_the_music_fill_while_it_is_current() {
    let mut s = support::automation_state();
    let (log, fill) = support::log_and_fill(&s);
    support::run(&mut s, Command::Play(log));
    assert!(s.automation.as_ref().unwrap().running);
    let fill_song = s.player(fill).unwrap().current.unwrap();
    let out = dto::player(&s, &Playback::default(), log).unwrap();
    assert_eq!(out.role, "log");
    assert_eq!(out.transport, "playing");
    assert_eq!(out.current.unwrap().entry, Some(fill_song));
    assert_eq!(out.playlist, None);
}

#[test]
fn the_log_next_is_the_next_items_track_without_an_entry() {
    let s = support::automation_state();
    let (log, _) = support::log_and_fill(&s);
    let first = s.library.iter().next().unwrap().id;
    let out = dto::player(&s, &Playback::default(), log).unwrap();
    let next = out.next.expect("the 21:00 block's first item is next");
    assert_eq!(next.entry, None);
    assert_eq!(next.track.id, first);
}

#[test]
fn the_music_fill_list_is_listed_with_its_role() {
    let s = support::automation_state();
    let fill_list = s.filler.as_ref().unwrap().playlist;
    let lists = dto::playlists(&s);
    let fill = lists.iter().find(|l| l.id == fill_list).unwrap();
    assert_eq!(fill.role, "music_fill");
    assert!(
        lists
            .iter()
            .filter(|l| l.id != fill_list)
            .all(|l| l.role == "playlist")
    );
    assert_eq!(dto::playlist(&s, fill_list).unwrap().role, "music_fill");
}

#[test]
fn the_logs_list_is_never_listed() {
    let s = support::automation_state();
    let log_list = s.automation.as_ref().unwrap().playlist;
    assert!(dto::playlists(&s).iter().all(|l| l.id != log_list));
    assert!(dto::playlist(&s, log_list).is_none());
}

#[test]
fn a_model_without_automation_lists_only_the_players() {
    let s = demo_state();
    let out = dto::players(&s, &Playback::default());
    assert!(out.iter().all(|p| p.role == "player"));
    assert_eq!(out.len(), 4);
}

/// Final review ruling: while a block is on air, the Log's next is the
/// block's next row, as the desktop header shows it (RA3, anti-goal: the
/// API never differs from the desktop).
#[test]
fn while_a_block_plays_the_log_next_is_its_next_row() {
    use fp_model::schedule::{Block, Item};
    let mut s = support::automation_state();
    let (log, _) = support::log_and_fill(&s);
    let base = s.schedule.templates()[0].id;
    let block = s.schedule.templates()[0].blocks[0].clone();
    let tracks: Vec<_> = s.library.iter().map(|t| t.id).take(2).collect();
    let items = tracks
        .iter()
        .map(|t| Item::Track {
            track: *t,
            time_critical: false,
        })
        .collect();
    support::run(
        &mut s,
        Command::UpdateBlock {
            template: base,
            block: Block { items, ..block },
        },
    );
    support::run(&mut s, Command::Play(log));
    let at = |h, m, sec| support::auto_now().date().and_hms_opt(h, m, sec).unwrap();
    for t in [
        at(20, 30, 0),
        at(20, 59, 30),
        at(20, 59, 59),
        at(21, 0, 0),
        at(21, 0, 1),
    ] {
        support::set_clock(&mut s, t);
    }
    let p = s.player(log).unwrap();
    assert!(p.current.is_some(), "the block is on air");
    let row_next = p.next.expect("the block's second row is next");
    let out = dto::player(&s, &Playback::default(), log).unwrap();
    let next = out.next.unwrap();
    assert_eq!(next.entry, Some(row_next));
    assert_eq!(next.track.id, tracks[1]);
}
