#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
//! Automation remote spec RA6–RA10, RA17: the automation resources.

use std::sync::Arc;

use axum::http::StatusCode;
use fp_model::Command;
use fp_model::automation::ItemRef;
use fp_remote::control::Playback;
use serde_json::json;

use crate::http::{call, ctx};
use crate::support::{self, FakeControl, auto_now, log_and_fill};

fn block(s: &fp_model::AppState) -> fp_model::BlockId {
    s.schedule.templates()[0].blocks[0].id
}

#[tokio::test]
async fn automation_reports_running_after_play_on_the_log() {
    let mut s = support::automation_state();
    let (log, fill) = log_and_fill(&s);
    support::run(&mut s, Command::Play(log));
    let fake = FakeControl::new(s);
    let (status, body, _) = call(ctx(&fake), "GET", "/api/v1/automation", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["running"], true);
    assert_eq!(body["fill_current"], true);
    assert_eq!(body["log_player"], log.0);
    assert_eq!(body["music_fill_player"], fill.0);
    assert_eq!(body["next_block"]["start"], "2026-12-02T21:00:00");
    assert_eq!(body["next"]["index"], 0);
    assert_eq!(body["next"]["kind"], "track");
    assert_eq!(body["next"]["starts_at"], "2026-12-02T21:00:00");
    assert_eq!(body["fill_rotation"]["name"], "Music");
}

#[tokio::test]
async fn no_automation_answers_404() {
    let fake = FakeControl::new(support::demo_state());
    for uri in ["/api/v1/automation", "/api/v1/automation/log"] {
        let (status, body, _) = call(ctx(&fake), "GET", uri, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
        assert_eq!(body["error"], "not_found");
    }
}

#[tokio::test]
async fn the_log_lists_blocks_then_items() {
    let s = support::automation_state();
    let b = block(&s);
    let fake = FakeControl::new(s);
    let (status, body, _) = call(ctx(&fake), "GET", "/api/v1/automation/log", None).await;
    assert_eq!(status, StatusCode::OK);
    let rows = body["rows"].as_array().unwrap();
    let today: Vec<&serde_json::Value> =
        rows.iter().filter(|r| r["date"] == "2026-12-02").collect();
    assert_eq!(today[0]["type"], "block");
    assert_eq!(today[0]["block"], b.0);
    assert_eq!(today[0]["start"], "2026-12-02T21:00:00");
    assert_eq!(today[1]["type"], "item");
    assert_eq!(today[1]["kind"], "track");
    assert_eq!(today[1]["status"], "next");
    assert_eq!(today[2]["kind"], "music_fill");
    assert_eq!(today[2]["status"], "coming");
}

#[tokio::test]
async fn the_log_of_a_later_date_uses_its_template() {
    let s = support::automation_state();
    let fake = FakeControl::new(s);
    let (status, body, _) =
        call(ctx(&fake), "GET", "/api/v1/automation/log/2026-12-09", None).await;
    assert_eq!(status, StatusCode::OK);
    let rows = body["rows"].as_array().unwrap();
    assert_eq!(rows[0]["type"], "block");
    assert_eq!(rows[0]["start"], "2026-12-09T21:00:00");
    let (status, _, _) = call(ctx(&fake), "GET", "/api/v1/automation/log/not-a-date", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn next_set_sends_set_schedule_next() {
    let s = support::automation_state();
    let b = block(&s);
    let fake = FakeControl::new(s);
    let (status, _, _) = call(
        ctx(&fake),
        "PUT",
        "/api/v1/automation/next",
        Some(json!({"date": "2026-12-02", "block": b.0, "index": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let item = ItemRef {
        date: auto_now().date(),
        block: b,
        index: 1,
    };
    assert_eq!(fake.take_sent(), vec![Command::SetScheduleNext(item)]);
}

#[tokio::test]
async fn next_to_an_unknown_item_is_404() {
    let s = support::automation_state();
    let b = block(&s);
    let fake = FakeControl::new(s);
    for body in [
        json!({"date": "2026-12-02", "block": b.0, "index": 9}),
        json!({"date": "2026-12-02", "block": 999_999, "index": 0}),
        json!({"date": "2027-01-20", "block": b.0, "index": 0}),
    ] {
        let (status, _, _) = call(
            ctx(&fake),
            "PUT",
            "/api/v1/automation/next",
            Some(body.clone()),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    }
    assert!(fake.take_sent().is_empty());
}

#[tokio::test]
async fn next_with_a_stale_revision_is_409_stale() {
    let s = support::automation_state();
    let b = block(&s);
    let fake = FakeControl::new(s);
    fake.playback.store(Arc::new(Playback {
        revision: 2,
        ..Default::default()
    }));
    let (status, body, _) = call(
        ctx(&fake),
        "PUT",
        "/api/v1/automation/next",
        Some(json!({"date": "2026-12-02", "block": b.0, "index": 0, "revision": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"], "stale");
    assert!(fake.take_sent().is_empty());
}

#[tokio::test]
async fn delete_next_sends_clear() {
    let fake = FakeControl::new(support::automation_state());
    let (status, _, _) = call(ctx(&fake), "DELETE", "/api/v1/automation/next", None).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(fake.take_sent(), vec![Command::ClearScheduleNext]);
}

#[tokio::test]
async fn rotations_are_listed_and_the_fill_rotation_is_set() {
    let s = support::automation_state();
    let rotation = s.rotations.default_id().unwrap();
    let fake = FakeControl::new(s);
    let (status, body, _) = call(ctx(&fake), "GET", "/api/v1/rotations", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body[0]["id"], rotation.0);
    assert_eq!(body[0]["name"], "Music");
    assert_eq!(body[0]["default"], true);
    let (status, _, _) = call(
        ctx(&fake),
        "PUT",
        "/api/v1/automation/rotation",
        Some(json!({"rotation": rotation.0})),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let (status, _, _) = call(
        ctx(&fake),
        "PUT",
        "/api/v1/automation/rotation",
        Some(json!({"rotation": null})),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(
        fake.take_sent(),
        vec![
            Command::SetFillerRotation(Some(rotation)),
            Command::SetFillerRotation(None)
        ]
    );
    let (status, _, _) = call(
        ctx(&fake),
        "PUT",
        "/api/v1/automation/rotation",
        Some(json!({"rotation": 999_999})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn as_run_since_filters_by_seq() {
    let mut s = support::automation_state();
    let (log, _) = log_and_fill(&s);
    support::run(&mut s, Command::Play(log));
    let at = auto_now() + chrono::TimeDelta::hours(1);
    support::set_clock(&mut s, at);
    let all: Vec<u64> = s.as_run.entries().map(|e| e.seq).collect();
    assert!(all.len() >= 2, "{all:?}");
    let fake = FakeControl::new(s);
    let uri = format!("/api/v1/automation/as-run?since={}", all[1]);
    let (status, body, _) = call(ctx(&fake), "GET", &uri, None).await;
    assert_eq!(status, StatusCode::OK);
    let seqs: Vec<u64> = body
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["seq"].as_u64().unwrap())
        .collect();
    assert_eq!(seqs, all[1..].to_vec());
    let (_, body, _) = call(
        ctx(&fake),
        "GET",
        "/api/v1/automation/as-run?since=999999",
        None,
    )
    .await;
    assert_eq!(body, json!([]));
    let (_, body, _) = call(ctx(&fake), "GET", "/api/v1/automation/as-run", None).await;
    assert_eq!(body[0]["source"], "filler");
    assert_eq!(body[0]["outcome"], "aired");
}

mod edits {
    use super::*;
    use fp_model::local_time::TimeOfDay;
    use fp_model::log_edit::{EditTarget, LogEdit};
    use fp_model::schedule::Item;

    fn post_uri(date: &str) -> String {
        format!("/api/v1/automation/log/{date}/edits")
    }

    fn edit_plan(edit: LogEdit) -> Command {
        Command::EditPlan {
            target: EditTarget::Date(auto_now().date()),
            edit,
        }
    }

    #[tokio::test]
    async fn an_insert_sends_edit_plan_for_the_date() {
        let s = support::automation_state();
        let b = block(&s);
        let track = s.library.iter().nth(1).unwrap().id;
        let fake = FakeControl::new(s);
        let (status, body, _) = call(
            ctx(&fake),
            "POST",
            &post_uri("2026-12-02"),
            Some(json!({"insert": {"block": b.0, "index": 1, "items": [{"track": track.0}]}})),
        )
        .await;
        assert_eq!(status, StatusCode::ACCEPTED, "{body}");
        assert_eq!(
            fake.take_sent(),
            vec![edit_plan(LogEdit::Insert {
                block: b,
                index: 1,
                items: vec![Item::Track {
                    track,
                    time_critical: false
                }],
            })]
        );
    }

    #[tokio::test]
    async fn each_body_maps_to_its_edit() {
        let s = support::automation_state();
        let b = block(&s);
        let fake = FakeControl::new(s);
        let cases = [
            (
                json!({"remove": {"block": b.0, "index": 0}}),
                LogEdit::Remove { block: b, index: 0 },
            ),
            (
                json!({"move": {"from": {"block": b.0, "index": 0}, "to": {"block": b.0, "index": 1}}}),
                LogEdit::Move {
                    from: (b, 0),
                    to: (b, 1),
                },
            ),
            (
                json!({"hard_start": {"block": b.0, "index": 0, "on": true}}),
                LogEdit::SetHardStart {
                    block: b,
                    index: 0,
                    on: true,
                },
            ),
            (
                json!({"set_start": {"block": b.0, "start": "21:30:00"}}),
                LogEdit::MoveBlock {
                    block: b,
                    start: TimeOfDay::hms(21, 30, 0).unwrap(),
                },
            ),
            (
                json!({"add_block": {"start": "22:15:00"}}),
                LogEdit::AddBlock {
                    start: TimeOfDay::hms(22, 15, 0).unwrap(),
                },
            ),
            (
                json!({"remove_block": {"block": b.0}}),
                LogEdit::RemoveBlock { block: b },
            ),
        ];
        for (body, edit) in cases {
            let (status, answer, _) = call(
                ctx(&fake),
                "POST",
                &post_uri("2026-12-02"),
                Some(body.clone()),
            )
            .await;
            assert_eq!(status, StatusCode::ACCEPTED, "{body} → {answer}");
            assert_eq!(fake.take_sent(), vec![edit_plan(edit)], "{body}");
        }
    }

    #[tokio::test]
    async fn an_edit_of_a_past_date_is_409_past_date() {
        let s = support::automation_state();
        let b = block(&s);
        let fake = FakeControl::new(s);
        let (status, body, _) = call(
            ctx(&fake),
            "POST",
            &post_uri("2026-12-01"),
            Some(json!({"remove": {"block": b.0, "index": 0}})),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["error"], "past_date");
        assert!(fake.take_sent().is_empty());
    }

    #[tokio::test]
    async fn an_edit_at_the_row_on_air_is_409_row_locked() {
        let mut s = support::automation_state();
        let (log, _) = log_and_fill(&s);
        let b = block(&s);
        support::run(&mut s, Command::Play(log));
        let at = |h, m, sec| auto_now().date().and_hms_opt(h, m, sec).unwrap();
        for t in [
            at(20, 30, 0),
            at(20, 59, 30),
            at(20, 59, 59),
            at(21, 0, 0),
            at(21, 0, 1),
        ] {
            support::set_clock(&mut s, t);
        }
        assert!(
            s.automation.as_ref().unwrap().on_air.is_some(),
            "the block plays"
        );
        let fake = FakeControl::new(s);
        let (status, body, _) = call(
            ctx(&fake),
            "POST",
            &post_uri("2026-12-02"),
            Some(json!({"remove": {"block": b.0, "index": 0}})),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["error"], "row_locked");
        assert!(fake.take_sent().is_empty());
    }

    #[tokio::test]
    async fn unknown_or_empty_inserts_are_refused() {
        let s = support::automation_state();
        let b = block(&s);
        let fake = FakeControl::new(s);
        let (status, _, _) = call(
            ctx(&fake),
            "POST",
            &post_uri("2026-12-02"),
            Some(json!({"insert": {"block": b.0, "index": 0, "items": [{"track": 999_999}]}})),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _, _) = call(
            ctx(&fake),
            "POST",
            &post_uri("2026-12-02"),
            Some(json!({"insert": {"block": b.0, "index": 0, "items": []}})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(fake.take_sent().is_empty());
    }

    #[tokio::test]
    async fn a_bad_time_or_date_is_400() {
        let s = support::automation_state();
        let fake = FakeControl::new(s);
        let (status, _, _) = call(
            ctx(&fake),
            "POST",
            &post_uri("2026-12-02"),
            Some(json!({"add_block": {"start": "25:00:00"}})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let (status, _, _) = call(
            ctx(&fake),
            "POST",
            &post_uri("tomorrow"),
            Some(json!({"add_block": {"start": "22:00:00"}})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn a_stale_revision_is_409_stale_and_a_current_one_applies() {
        let s = support::automation_state();
        let b = block(&s);
        let fake = FakeControl::new(s);
        fake.playback.store(Arc::new(Playback {
            revision: 5,
            ..Default::default()
        }));
        let body = |r: u64| json!({"remove": {"block": b.0, "index": 0}, "revision": r});
        let (status, answer, _) =
            call(ctx(&fake), "POST", &post_uri("2026-12-02"), Some(body(4))).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(answer["error"], "stale");
        let (status, _, _) = call(ctx(&fake), "POST", &post_uri("2026-12-02"), Some(body(5))).await;
        assert_eq!(status, StatusCode::ACCEPTED);
    }

    /// Final review: the body is strict, like every other body of the API;
    /// a second edit, an unknown key or a misplaced item field is 400 and
    /// nothing is sent.
    #[tokio::test]
    async fn a_loose_body_is_400() {
        let s = support::automation_state();
        let b = block(&s).0;
        let track = s.library.iter().next().unwrap().id.0;
        let rotation = s.rotations.default_id().unwrap().0;
        let fake = FakeControl::new(s);
        for body in [
            json!({"insert": {"block": b, "index": 0, "items": [{"track": track}]}, "remove": {"block": b, "index": 0}}),
            json!({"remove": {"block": b, "index": 0}, "foo": 1}),
            json!({"remove": {"block": b, "index": 0, "extra": 1}}),
            json!({"insert": {"block": b, "index": 0, "items": [{"music_fill": rotation, "time_critical": true}]}}),
            json!({"insert": {"block": b, "index": 0, "items": [{"track": track, "tme_critical": true}]}}),
            json!({"revision": 1}),
        ] {
            let (status, answer, _) = call(
                ctx(&fake),
                "POST",
                &post_uri("2026-12-02"),
                Some(body.clone()),
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{body} → {answer}");
        }
        assert!(fake.take_sent().is_empty());
    }
}
