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
