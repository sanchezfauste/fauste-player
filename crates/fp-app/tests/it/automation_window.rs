#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! Windows spec AW1–AW6 (automation rework AR21–AR22): the Automation
//! window, with a template or a date edited in place beside its list.

use crate::support;

use egui_kittest::kittest::{NodeT, Queryable};
use fp_model::log_edit::{EditTarget, LogEdit};
use fp_model::schedule::{Block, Item};
use fp_model::{AppState, Command, TemplateId, apply};
use support::state;

/// "Base" with a 10:00 block holding "Top of the Hour", and "Weekend";
/// today is Tuesday 2026-11-17, 08:00.
fn with_templates() -> (AppState, TemplateId, TemplateId) {
    let mut s = state(4, 3);
    fp_model::rotation::ensure_default(&mut s, "Music");
    fp_model::filler::ensure(&mut s, "Music fill");
    fp_model::automation::ensure(&mut s, "Log");
    fp_model::schedule::ensure_default(&mut s, "Base");
    apply(
        &mut s,
        Command::CreateTemplate {
            name: "Weekend".into(),
        },
    )
    .unwrap();
    s.local_now = chrono::NaiveDate::from_ymd_opt(2026, 11, 17)
        .unwrap()
        .and_hms_opt(8, 0, 0)
        .unwrap();
    let mut t = fp_model::Track::new(fp_model::TrackId(9000), "/m/top.wav".into());
    t.title = "Top of the Hour".into();
    t.duration_secs = 12.0;
    s.library.insert(t);
    let base = s.schedule.templates()[0].id;
    let weekend = s.schedule.templates()[1].id;
    let start = fp_model::local_time::TimeOfDay::hms(10, 0, 0).unwrap();
    apply(
        &mut s,
        Command::AddBlock {
            template: base,
            start,
        },
    )
    .unwrap();
    let block = s.schedule.template(base).unwrap().blocks[0].id;
    apply(
        &mut s,
        Command::UpdateBlock {
            template: base,
            block: Block {
                id: block,
                start,
                items: vec![Item::Track {
                    track: fp_model::TrackId(9000),
                    time_critical: false,
                }],
            },
        },
    )
    .unwrap();
    (s, base, weekend)
}

fn open(
    s: AppState,
    target: EditTarget,
) -> (
    egui_kittest::Harness<'static, fp_app::ui::app::AppUi>,
    std::sync::Arc<support::Fake>,
) {
    let (mut h, fake) = support::harness_sized(s, egui::vec2(1400.0, 900.0), |mut ui| {
        ui.open_automation_plan(target);
        ui
    });
    h.run_steps(4);
    (h, fake)
}

fn edits(sent: &[Command]) -> Vec<(EditTarget, LogEdit)> {
    sent.iter()
        .filter_map(|c| match c {
            Command::EditPlan { target, edit } => Some((*target, edit.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn the_popup_lists_a_templates_blocks() {
    let (s, base, _) = with_templates();
    let (h, _fake) = open(s, EditTarget::Template(base));
    assert!(h.query_by_label("Template · Base").is_some());
    // The Log shows yesterday's, today's and tomorrow's 10:00 block (its
    // column is hidden here); the popup shows the template's one.
    assert_eq!(h.query_all_by_label_contains("Top of the Hour").count(), 1);
    assert!(h.query_by_label_contains("10:00:00").is_some());
}

#[test]
fn add_block_in_the_popup_edits_the_template() {
    let (s, base, _) = with_templates();
    let (mut h, fake) = open(s, EditTarget::Template(base));
    fake.take_sent();
    h.get_by_label("Block…").click();
    h.run();
    h.get_by_label("OK").click();
    h.run();
    let sent = edits(&fake.take_sent());
    assert_eq!(
        sent,
        vec![(
            EditTarget::Template(base),
            LogEdit::AddBlock {
                start: fp_model::local_time::TimeOfDay::hms(11, 0, 0).unwrap()
            }
        )]
    );
}

#[test]
fn remove_in_the_popup_edits_the_template() {
    let (s, base, _) = with_templates();
    let block = s.schedule.template(base).unwrap().blocks[0].id;
    let (mut h, fake) = open(s, EditTarget::Template(base));
    fake.take_sent();
    h.get_by_label_contains("Top of the Hour").click_secondary();
    h.run();
    h.get_by_label("Remove").click();
    h.run();
    assert_eq!(
        edits(&fake.take_sent()),
        vec![(
            EditTarget::Template(base),
            LogEdit::Remove { block, index: 0 }
        )]
    );
}

/// AW5: a template gone shows another, never a stale plan.
#[test]
fn a_deleted_template_is_not_shown() {
    let (mut s, _, weekend) = with_templates();
    apply(&mut s, Command::DeleteTemplate(weekend)).unwrap();
    let (h, _fake) = open(s, EditTarget::Template(weekend));
    assert!(h.query_by_label("Template · Weekend").is_none());
    assert!(h.query_by_label("Template · Base").is_some());
}

/// AW5: Weekend, the last, deleted while shown: the one before it shows.
/// (Base is in the week plan, so it cannot be deleted.)
#[test]
fn the_selected_template_deleted_elsewhere_selects_a_neighbour() {
    let (s, _, weekend) = with_templates();
    let (mut h, fake) = open(s, EditTarget::Template(weekend));
    assert!(h.query_by_label("Template · Weekend").is_some());
    use fp_app::ui::controller::Controller as _;
    fake.send(Command::DeleteTemplate(weekend));
    h.run_steps(3);
    assert!(h.query_by_label("Template · Weekend").is_none());
    assert!(h.query_by_label("Template · Base").is_some());
}

#[test]
fn a_date_popup_edits_that_date() {
    let (s, _, _) = with_templates();
    let thursday = chrono::NaiveDate::from_ymd_opt(2026, 11, 19).unwrap();
    let (mut h, fake) = open(s, EditTarget::Date(thursday));
    assert!(h.query_by_label("Day · 2026-11-19").is_some());
    fake.take_sent();
    h.get_by_label_contains("Top of the Hour").click_secondary();
    h.run();
    h.get_by_label("Remove").click();
    h.run();
    let sent = edits(&fake.take_sent());
    assert!(matches!(
        sent.as_slice(),
        [(EditTarget::Date(d), LogEdit::Remove { index: 0, .. })] if *d == thursday
    ));
}

#[test]
fn tracks_dropped_on_the_popup_go_into_the_template() {
    let (s, base, _) = with_templates();
    let block = s.schedule.template(base).unwrap().blocks[0].id;
    let (mut h, fake) = open(s, EditTarget::Template(base));
    fake.take_sent();
    // The row's upper half: before it.
    let at = h.get_by_label_contains("Top of the Hour").rect().left_top() + egui::vec2(4.0, 1.0);
    h.event(egui::Event::PointerMoved(at));
    h.run();
    fp_app::ui::app::AppUi::start_track_drag(&h.ctx, vec![fp_model::TrackId(1)]);
    h.run();
    h.event(egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    assert_eq!(
        edits(&fake.take_sent()),
        vec![(
            EditTarget::Template(base),
            LogEdit::Insert {
                block,
                index: 0,
                items: vec![Item::Track {
                    track: fp_model::TrackId(1),
                    time_critical: false,
                }],
            }
        )]
    );
}

#[test]
fn an_empty_template_has_no_blocks_not_none_today() {
    let (s, _, weekend) = with_templates();
    let (h, _fake) = open(s, EditTarget::Template(weekend));
    assert!(h.query_by_label("Template · Weekend").is_some());
    assert!(h.query_by_label("No blocks yet").is_some());
    assert!(h.query_by_label("No blocks today").is_none());
}

/// AR19: a past date shows, read-only.
#[test]
fn a_past_date_is_read_only() {
    let (s, _, _) = with_templates();
    let monday = chrono::NaiveDate::from_ymd_opt(2026, 11, 16).unwrap();
    let (h, _fake) = open(s, EditTarget::Date(monday));
    assert!(h.query_by_label("Day · 2026-11-16").is_some());
    assert!(h.get_by_label("Block…").accesskit_node().is_disabled());
}

#[test]
fn the_close_button_closes_the_window() {
    let (s, base, _) = with_templates();
    let (mut h, fake) = open(s, EditTarget::Template(base));
    h.get_by_label("Close Automation").click();
    h.run();
    h.run();
    assert!(h.query_by_label_contains("Template ·").is_none());
    assert!(!fake.state.load().windows.automation.open);
}

#[test]
fn escape_cancels_the_popups_dialog_and_keeps_the_popup() {
    let (s, base, _) = with_templates();
    let (mut h, fake) = open(s, EditTarget::Template(base));
    fake.take_sent();
    h.get_by_label("Block…").click();
    h.run();
    assert!(h.query_by_label("OK").is_some());
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.query_by_label("OK").is_none());
    assert!(h.query_by_label("Template · Base").is_some());
    assert!(edits(&fake.take_sent()).is_empty());
}

/// AW3: today is edited in the Log column only.
#[test]
fn today_is_read_only_with_the_note() {
    let (s, _, _) = with_templates();
    let today = s.local_now.date();
    let (h, _fake) = open(s, EditTarget::Date(today));
    assert!(h.query_by_label("Day · 2026-11-17").is_some());
    assert!(h.query_by_label("Today is edited in the Log.").is_some());
    assert!(h.get_by_label("Block…").accesskit_node().is_disabled());
}

#[derive(Debug)]
struct Dropped(std::path::PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &std::path::Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

#[test]
fn files_dropped_on_the_popup_go_into_the_template() {
    let dir = tempfile::tempdir().unwrap();
    let file = fp_app::ui::files::canonical_path(dir.path()).join("new.wav");
    std::fs::write(&file, b"x").unwrap();
    let (s, base, _) = with_templates();
    let block = s.schedule.template(base).unwrap().blocks[0].id;
    let (mut h, fake) = open(s, EditTarget::Template(base));
    let at = h.get_by_label_contains("Top of the Hour").rect().left_top() + egui::vec2(4.0, 1.0);
    h.hover_at(at);
    h.step();
    fake.take_sent();
    h.input_mut()
        .dropped_files
        .push(std::sync::Arc::new(Dropped(file.clone())));
    for _ in 0..40 {
        h.run_steps(1);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let sent = fake.take_sent();
    assert_eq!(
        edits(&sent),
        vec![(
            EditTarget::Template(base),
            LogEdit::InsertPaths {
                block,
                index: 0,
                paths: vec![file],
            }
        )]
    );
    assert!(
        !sent
            .iter()
            .any(|c| matches!(c, Command::InsertPaths { .. }))
    );
}

#[test]
fn the_popups_footer_shows_every_add_button() {
    let (s, base, _) = with_templates();
    let (h, _fake) = open(s, EditTarget::Template(base));
    for label in [
        "Track…",
        "Category track…",
        "Music fill (rotation)…",
        "Block…",
    ] {
        assert!(h.query_by_label(label).is_some(), "{label}");
    }
    assert!(h.query_by_label("More to add").is_none());
}

#[test]
fn a_column_edge_of_the_list_resizes_like_a_playlists() {
    let (s, base, _) = with_templates();
    let log = s.automation.as_ref().unwrap().player;
    let (mut h, fake) = open(s, EditTarget::Template(base));
    // The popup's header: the one with a Time column.
    let time = h.get_by_label("TIME").rect();
    let artist = h
        .query_all_by_label("ARTIST")
        .map(|n| n.rect())
        .find(|r| (r.center().y - time.center().y).abs() < 1.0)
        .unwrap();
    let from = egui::pos2(artist.left() - 8.0, artist.center().y);
    h.event(egui::Event::PointerMoved(from));
    h.run_steps(1);
    let press = |h: &mut egui_kittest::Harness<'static, fp_app::ui::app::AppUi>,
                 pos: egui::Pos2,
                 pressed: bool| {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    };
    press(&mut h, from, true);
    h.run_steps(2);
    fake.take_sent();
    let to = egui::pos2(from.x + 60.0, from.y);
    for step in 1..=6 {
        h.event(egui::Event::PointerMoved(egui::pos2(
            from.x + step as f32 * 10.0,
            from.y,
        )));
        h.run_steps(1);
    }
    press(&mut h, to, false);
    h.run_steps(2);
    let sent: Vec<_> = fake
        .take_sent()
        .into_iter()
        .filter_map(|c| match c {
            Command::SetColumnWidths(player, widths) => Some((player, widths)),
            _ => None,
        })
        .collect();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].0, log);
    let title = sent[0].1.fraction(fp_model::TableColumn::Title).unwrap();
    let artist = sent[0].1.fraction(fp_model::TableColumn::Artist).unwrap();
    assert!(title > artist, "{:?}", sent[0].1);
}

#[test]
fn the_popups_add_goes_below_the_selected_row_and_shows_it() {
    let (mut s, base, _) = with_templates();
    let rotation = s.rotations.default_id().unwrap();
    // A block every hour, each a song and a Music fill: more rows than
    // the popup shows.
    for hour in (0..24u32).filter(|h| *h != 10) {
        let start = fp_model::local_time::TimeOfDay::hms(hour, 0, 0).unwrap();
        apply(
            &mut s,
            Command::AddBlock {
                template: base,
                start,
            },
        )
        .unwrap();
    }
    let blocks: Vec<_> = s.schedule.template(base).unwrap().blocks.clone();
    for b in blocks {
        let items = vec![
            Item::Track {
                track: fp_model::TrackId(9000),
                time_critical: false,
            },
            Item::Rotation { rotation },
        ];
        apply(
            &mut s,
            Command::UpdateBlock {
                template: base,
                block: Block { items, ..b },
            },
        )
        .unwrap();
    }
    apply(
        &mut s,
        Command::CreateCategory {
            parent: None,
            name: "Spots".into(),
            color: None,
            kind: fp_model::TrackKind::Ad,
        },
    )
    .unwrap();
    let category = s.categories.iter().next().unwrap().id;
    let first = s
        .schedule
        .template(base)
        .unwrap()
        .blocks
        .iter()
        .min_by_key(|b| b.start)
        .unwrap()
        .id;
    let (mut h, fake) = open(s, EditTarget::Template(base));
    let at = h
        .query_all_by_label_contains("Top of the Hour")
        .next()
        .unwrap()
        .rect()
        .center();
    h.hover_at(at);
    h.run();
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
    // Scrolled to the end: the selected row is out of sight.
    h.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -20000.0),
        modifiers: egui::Modifiers::NONE,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
    });
    h.run_steps(30);
    assert!(h.query_by_label_contains("00:00:00").is_none());
    fake.take_sent();
    h.get_by_label("Category track…").click();
    h.run();
    h.get_by_label("OK").click();
    h.run_steps(30);
    assert_eq!(
        edits(&fake.take_sent()),
        vec![(
            EditTarget::Template(base),
            LogEdit::Insert {
                block: first,
                index: 1,
                items: vec![Item::Category {
                    category,
                    time_critical: false,
                }],
            }
        )]
    );
    // The added row is brought into view.
    assert!(h.query_by_label_contains("Spots").is_some());
}

#[test]
fn a_dropped_track_is_selected_so_add_follows_it() {
    let (mut s, base, _) = with_templates();
    apply(
        &mut s,
        Command::CreateCategory {
            parent: None,
            name: "Spots".into(),
            color: None,
            kind: fp_model::TrackKind::Ad,
        },
    )
    .unwrap();
    let category = s.categories.iter().next().unwrap().id;
    let block = s.schedule.template(base).unwrap().blocks[0].id;
    let (mut h, fake) = open(s, EditTarget::Template(base));
    // Before "Top of the Hour", on its upper half.
    let at = h.get_by_label_contains("Top of the Hour").rect().left_top() + egui::vec2(4.0, 1.0);
    h.event(egui::Event::PointerMoved(at));
    h.run();
    fp_app::ui::app::AppUi::start_track_drag(&h.ctx, vec![fp_model::TrackId(1)]);
    h.run();
    h.event(egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    fake.take_sent();
    h.get_by_label("Category track…").click();
    h.run();
    h.get_by_label("OK").click();
    h.run();
    assert_eq!(
        edits(&fake.take_sent()),
        vec![(
            EditTarget::Template(base),
            LogEdit::Insert {
                block,
                index: 1,
                items: vec![Item::Category {
                    category,
                    time_critical: false,
                }],
            }
        )]
    );
}

#[test]
fn a_far_date_popup_adds_below_the_selected_row() {
    let (mut s, _, _) = with_templates();
    apply(
        &mut s,
        Command::CreateCategory {
            parent: None,
            name: "Spots".into(),
            color: None,
            kind: fp_model::TrackKind::Ad,
        },
    )
    .unwrap();
    let category = s.categories.iter().next().unwrap().id;
    // Past tomorrow: outside the Log's days.
    let thursday = chrono::NaiveDate::from_ymd_opt(2026, 11, 19).unwrap();
    let (mut h, fake) = open(s, EditTarget::Date(thursday));
    // Its row menu has the item's Hard start too.
    h.get_by_label_contains("Top of the Hour").click_secondary();
    h.run();
    assert!(h.query_by_label("Hard start").is_some());
    h.key_press(egui::Key::Escape);
    h.run();
    h.get_by_label_contains("Top of the Hour").click();
    h.run();
    fake.take_sent();
    h.get_by_label("Category track…").click();
    h.run();
    h.get_by_label("OK").click();
    h.run();
    let sent = edits(&fake.take_sent());
    assert!(
        matches!(
            sent.as_slice(),
            [(EditTarget::Date(d), LogEdit::Insert { index: 1, items, .. })]
                if *d == thursday && items == &vec![Item::Category { category, time_critical: false }]
        ),
        "{sent:?}"
    );
}

fn open_window(
    s: AppState,
) -> (
    egui_kittest::Harness<'static, fp_app::ui::app::AppUi>,
    std::sync::Arc<support::Fake>,
) {
    let (mut h, fake) = support::harness_sized(s, egui::vec2(1400.0, 900.0), |mut ui| {
        ui.open_automation_window();
        ui
    });
    h.run_steps(4);
    fake.take_sent();
    (h, fake)
}

#[test]
fn selecting_a_template_shows_its_plan_beside_the_list() {
    let (s, _, _) = with_templates();
    let (mut h, _fake) = open_window(s);
    assert!(h.query_by_label("Template · Base").is_some());
    assert!(h.query_by_label_contains("Top of the Hour").is_some());
    h.get_by_label("Weekend").click();
    h.run_steps(2);
    assert!(h.query_by_label("Template · Weekend").is_some());
    assert!(h.query_by_label_contains("Top of the Hour").is_none());
}

#[test]
fn search_filters_the_templates_and_keeps_the_selection() {
    let (s, _, _) = with_templates();
    let (mut h, _fake) = open_window(s);
    h.get_by_label("Weekend").click();
    h.run_steps(2);
    h.get_by_label("Search templates").click();
    h.run_steps(1);
    h.get_by_label("Search templates").type_text("ba");
    h.run_steps(2);
    assert!(h.query_by_label("Base").is_some());
    assert!(h.query_by_label("Weekend").is_none());
    assert!(h.query_by_label("Template · Weekend").is_some());
}

#[test]
fn new_template_sends_create_template() {
    let (s, _, _) = with_templates();
    let (mut h, fake) = open_window(s);
    h.get_by_label("New template").click();
    h.run_steps(2);
    assert!(
        fake.take_sent()
            .iter()
            .any(|c| matches!(c, Command::CreateTemplate { .. }))
    );
}

#[test]
fn a_name_typed_is_sent_when_another_template_is_chosen() {
    let (s, _, weekend) = with_templates();
    let (mut h, fake) = open_window(s);
    h.get_by_label("Weekend").click();
    h.run_steps(2);
    h.get(
        egui_kittest::kittest::by()
            .role(egui::accesskit::Role::TextInput)
            .value("Weekend"),
    )
    .focus();
    h.run_steps(2);
    h.event(egui::Event::Key {
        key: egui::Key::End,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.event(egui::Event::Text(" days".into()));
    h.run_steps(2);
    h.get_by_label("Base").click();
    h.run_steps(3);
    assert!(fake.take_sent().contains(&Command::RenameTemplate {
        template: weekend,
        name: "Weekend days".into(),
    }));
}

#[test]
fn the_week_plan_sets_a_weekday_template() {
    let (s, _, weekend) = with_templates();
    let (mut h, fake) = open_window(s);
    h.get_by_label("Week and days").click();
    h.run_steps(2);
    h.get_by_label("Saturday").click();
    h.run_steps(2);
    let options: Vec<_> = h.query_all_by_label("Weekend").collect();
    options.last().unwrap().click();
    h.run_steps(2);
    assert!(fake.take_sent().contains(&Command::SetWeekTemplate {
        weekday: chrono::Weekday::Sat,
        template: weekend,
    }));
}

#[test]
fn a_future_date_can_use_another_template() {
    let (s, _, weekend) = with_templates();
    let (mut h, fake) = open_window(s);
    h.get_by_label("Week and days").click();
    h.run_steps(2);
    h.get_by_label("19").click();
    h.run_steps(2);
    assert!(h.query_by_label("Day · 2026-11-19").is_some());
    h.get_by_label("Template").click();
    h.run_steps(2);
    let options: Vec<_> = h.query_all_by_label("Weekend").collect();
    options.last().unwrap().click();
    h.run_steps(2);
    assert!(fake.take_sent().contains(&Command::SetDateTemplate {
        date: chrono::NaiveDate::from_ymd_opt(2026, 11, 19).unwrap(),
        template: Some(weekend),
    }));
}

#[test]
fn the_log_has_no_edit_button() {
    let (s, _, _) = with_templates();
    let (h, _fake) = support::harness(s);
    assert!(h.query_by_label("Edit log").is_none());
}

/// `with_templates`, the Log column shown.
fn with_log() -> AppState {
    let (mut s, _, _) = with_templates();
    s.layout.hidden_players.clear();
    s
}

/// OW1: the gear in the Log's header.
#[test]
fn the_gear_in_the_log_header_opens_the_automation_window() {
    let (mut h, _fake) = support::harness_sized(with_log(), egui::vec2(1400.0, 900.0), |ui| ui);
    h.run_steps(3);
    h.get_by_label("Automation settings…").click();
    h.run_steps(3);
    assert!(h.query_by_label("Template · Base").is_some());
}

/// OW4: Edit template… on a block header of the Log.
#[test]
fn edit_template_on_a_block_header_opens_its_template() {
    let s = with_log();
    // Every weekday uses Base: the block's template is Base.
    let (mut h, _fake) = support::harness_sized(s, egui::vec2(1400.0, 900.0), |ui| ui);
    h.run_steps(3);
    h.query_all_by_label_contains("10:00")
        .next()
        .unwrap()
        .click();
    h.run_steps(2);
    h.get_by_label("Edit template…").click();
    h.run_steps(3);
    assert!(h.query_by_label("Template · Base").is_some());
}

/// OW4: a block of its date alone has no template to edit.
#[test]
fn a_date_only_block_has_no_edit_template() {
    let mut s = with_log();
    let today = s.local_now.date();
    apply(
        &mut s,
        Command::EditPlan {
            target: EditTarget::Date(today),
            edit: LogEdit::AddBlock {
                start: fp_model::local_time::TimeOfDay::hms(15, 0, 0).unwrap(),
            },
        },
    )
    .unwrap();
    let (mut h, _fake) = support::harness_sized(s, egui::vec2(1400.0, 900.0), |ui| ui);
    h.run_steps(3);
    h.query_all_by_label_contains("15:00")
        .next()
        .unwrap()
        .click();
    h.run_steps(2);
    assert!(h.query_by_label("Edit template…").is_none());
}

/// Final review, Important 1: today's plan in the window is read-only
/// (AW3): a library track dropped on it changes nothing.
#[test]
fn a_track_dropped_on_todays_plan_changes_nothing() {
    let (s, _, _) = with_templates();
    let today = s.local_now.date();
    let (mut h, fake) = open(s, EditTarget::Date(today));
    fake.take_sent();
    let at = h.get_by_label_contains("Top of the Hour").rect().left_top() + egui::vec2(4.0, 1.0);
    h.event(egui::Event::PointerMoved(at));
    h.run();
    fp_app::ui::app::AppUi::start_track_drag(&h.ctx, vec![fp_model::TrackId(1)]);
    h.run();
    h.event(egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    assert!(edits(&fake.take_sent()).is_empty());
}

/// Final review, Important 1: nor does a file dropped on it.
#[test]
fn a_file_dropped_on_todays_plan_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let file = fp_app::ui::files::canonical_path(dir.path()).join("new.wav");
    std::fs::write(&file, b"x").unwrap();
    let (s, _, _) = with_templates();
    let today = s.local_now.date();
    let (mut h, fake) = open(s, EditTarget::Date(today));
    let at = h.get_by_label_contains("Top of the Hour").rect().left_top() + egui::vec2(4.0, 1.0);
    h.hover_at(at);
    h.step();
    fake.take_sent();
    h.input_mut()
        .dropped_files
        .push(std::sync::Arc::new(Dropped(file)));
    for _ in 0..40 {
        h.run_steps(1);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let sent = fake.take_sent();
    assert!(edits(&sent).is_empty(), "{sent:?}");
    assert!(
        !sent
            .iter()
            .any(|c| matches!(c, Command::InsertPaths { .. }))
    );
}

/// Final review, Important 3: the shortcut does nothing while a dialog of
/// the window's plan is open.
#[test]
fn the_shortcut_does_nothing_while_the_plans_dialog_is_open() {
    let (mut s, base, _) = with_templates();
    s.config.shortcuts.push(fp_model::Shortcut {
        action: fp_model::ShortcutAction::AutomationWindow,
        chord: fp_model::KeyChord {
            key: "A".into(),
            ctrl: true,
            alt: false,
            shift: false,
            command: false,
        },
    });
    let (mut h, fake) = open(s, EditTarget::Template(base));
    h.get_by_label("Block…").click();
    h.run();
    assert!(h.query_by_label("OK").is_some());
    fake.take_sent();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::A);
    h.run_steps(3);
    assert!(fake.state.load().windows.automation.open);
    assert!(h.query_by_label("OK").is_some(), "the dialog stays");
}

/// "Base" with a second block at 11:00 holding "Station ID", after the
/// 10:00 one: (state, base, 10:00 block, 11:00 block).
fn with_two_blocks() -> (AppState, TemplateId, fp_model::BlockId, fp_model::BlockId) {
    let (mut s, base, _) = with_templates();
    let mut t = fp_model::Track::new(fp_model::TrackId(9001), "/m/id.wav".into());
    t.title = "Station ID".into();
    t.duration_secs = 5.0;
    s.library.insert(t);
    let start = fp_model::local_time::TimeOfDay::hms(11, 0, 0).unwrap();
    apply(
        &mut s,
        Command::AddBlock {
            template: base,
            start,
        },
    )
    .unwrap();
    let blocks = s.schedule.template(base).unwrap().blocks.clone();
    let first = blocks[0].id;
    let last = blocks[1].id;
    apply(
        &mut s,
        Command::UpdateBlock {
            template: base,
            block: Block {
                id: last,
                start,
                items: vec![Item::Track {
                    track: fp_model::TrackId(9001),
                    time_critical: false,
                }],
            },
        },
    )
    .unwrap();
    (s, base, first, last)
}

fn press(h: &mut egui_kittest::Harness<'_, fp_app::ui::app::AppUi>, pos: egui::Pos2, down: bool) {
    h.event(egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed: down,
        modifiers: egui::Modifiers::NONE,
    });
}

/// Presses at `from`, moves to `to` in steps and releases there.
fn drag(
    h: &mut egui_kittest::Harness<'_, fp_app::ui::app::AppUi>,
    from: egui::Pos2,
    to: egui::Pos2,
) {
    h.event(egui::Event::PointerMoved(from));
    h.run_steps(1);
    press(h, from, true);
    h.run_steps(1);
    for step in 1..=10 {
        let t = step as f32 / 10.0;
        h.event(egui::Event::PointerMoved(from + (to - from) * t));
        h.run_steps(1);
    }
    press(h, to, false);
    h.run_steps(3);
}

/// As on a player: the empty space under the last row is the end of the
/// list, so the last block's end takes a drop.
#[test]
fn tracks_dropped_below_the_last_row_go_to_the_last_blocks_end() {
    let (s, base, _, last) = with_two_blocks();
    let (mut h, fake) = open(s, EditTarget::Template(base));
    fake.take_sent();
    let at = h.get_by_label_contains("Station ID").rect().left_bottom() + egui::vec2(4.0, 40.0);
    h.event(egui::Event::PointerMoved(at));
    h.run();
    fp_app::ui::app::AppUi::start_track_drag(&h.ctx, vec![fp_model::TrackId(1)]);
    h.run();
    press(&mut h, at, false);
    h.run();
    assert_eq!(
        edits(&fake.take_sent()),
        vec![(
            EditTarget::Template(base),
            LogEdit::Insert {
                block: last,
                index: 1,
                items: vec![Item::Track {
                    track: fp_model::TrackId(1),
                    time_critical: false,
                }],
            }
        )]
    );
}

#[test]
fn a_row_dragged_below_the_last_row_moves_to_the_last_blocks_end() {
    let (s, base, first, last) = with_two_blocks();
    let (mut h, fake) = open(s, EditTarget::Template(base));
    fake.take_sent();
    let from = h.get_by_label_contains("Top of the Hour").rect().center();
    let to = h.get_by_label_contains("Station ID").rect().left_bottom() + egui::vec2(4.0, 40.0);
    drag(&mut h, from, to);
    assert_eq!(
        edits(&fake.take_sent()),
        vec![(
            EditTarget::Template(base),
            LogEdit::Move {
                from: (first, 0),
                to: (last, 1),
            }
        )]
    );
}

/// The upper half of a block header is the end of the block above it.
#[test]
fn a_row_dropped_on_a_headers_upper_half_goes_to_the_block_above() {
    let (s, base, first, last) = with_two_blocks();
    let (mut h, fake) = open(s, EditTarget::Template(base));
    fake.take_sent();
    let from = h.get_by_label_contains("Station ID").rect().center();
    // The header's time ("11:00"; its item's is "11:00:00").
    let header = h.get_by_label("11:00").rect();
    let to = egui::pos2(from.x, header.center().y - 4.0);
    drag(&mut h, from, to);
    assert_eq!(
        edits(&fake.take_sent()),
        vec![(
            EditTarget::Template(base),
            LogEdit::Move {
                from: (last, 0),
                to: (first, 1),
            }
        )]
    );
}

/// As a playlist (operator feedback 4): a row held near the bottom edge of
/// a long plan scrolls it, so a row can go where it does not show yet.
#[test]
fn holding_a_row_near_the_plans_bottom_edge_scrolls_it() {
    let (mut s, base, _) = with_templates();
    let block = s.schedule.template(base).unwrap().blocks[0].id;
    let items = (0..60)
        .map(|n| {
            let id = fp_model::TrackId(9100 + n);
            let mut t = fp_model::Track::new(id, format!("/m/{n}.wav").into());
            t.title = format!("Item {n}");
            t.duration_secs = 5.0;
            s.library.insert(t);
            Item::Track {
                track: id,
                time_critical: false,
            }
        })
        .collect();
    apply(
        &mut s,
        Command::UpdateBlock {
            template: base,
            block: Block {
                id: block,
                start: fp_model::local_time::TimeOfDay::hms(10, 0, 0).unwrap(),
                items,
            },
        },
    )
    .unwrap();
    let (mut h, _fake) = open(s, EditTarget::Template(base));
    let last_built = |h: &egui_kittest::Harness<'_, fp_app::ui::app::AppUi>| {
        (0..60)
            .rev()
            .find_map(|n| {
                h.query_by_label(&format!("Item {n}"))
                    .map(|r| (n, r.rect()))
            })
            .unwrap()
    };
    let (before, _) = last_built(&h);
    assert!(before < 59, "the plan is longer than the window");
    let from = h.get_by_label("Item 0").rect().center();
    // The table builds a row or so under its body: two rows up is inside
    // it, near its bottom edge.
    let near = h.get_by_label(&format!("Item {}", before - 2)).rect();
    let near_bottom = egui::pos2(from.x, near.center().y);
    h.event(egui::Event::PointerMoved(from));
    h.run_steps(1);
    press(&mut h, from, true);
    h.run_steps(1);
    for step in 1..=10 {
        let t = step as f32 / 10.0;
        h.event(egui::Event::PointerMoved(from + (near_bottom - from) * t));
        h.run_steps(1);
    }
    h.run_steps(50);
    let (after, _) = last_built(&h);
    assert!(
        after > before,
        "rows below came into view: {after} > {before}"
    );
    press(&mut h, near_bottom, false);
    h.run_steps(3);
}
