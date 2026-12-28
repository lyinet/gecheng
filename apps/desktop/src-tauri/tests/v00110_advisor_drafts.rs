//! 0.0.11.0 切片 2。真实建造和月结制造 A01/A02，回放无需注入城市或草案。

use gecheng_desktop_lib::service::{SimService, DEFAULT_CITY_SEED};
use sim_core::{clock::TICKS_PER_MONTH, save, SimEngine};
use sim_protocol::{
    AdvisorActionPatch, AdvisorDraft,
    AdvisorDraftField::{BudgetPower, TaxI, TaxR},
    AdvisorDraftResult,
    AdvisorDraftStatus::{self, Applied, Expired, Ignored, Invalid, Pending},
    AdvisorQueryKind::DiagnoseBottleneck,
    BendDirection::HorizontalFirst,
    IpcErrorCode, ReplayEntry, SimCommand, TileCoord, ADVISOR_DRAFT_TICKS, MAX_SAFE_INT,
};

const CITY: &str = "advisor-drafts";
const VERSION: &str = "0.0.11.0";

fn fresh() -> SimService {
    SimService::new(DEFAULT_CITY_SEED, CITY).unwrap()
}

fn dispatch(service: &mut SimService, command: SimCommand) {
    let result = service.dispatch(command).unwrap().result;
    assert!(result.ok && result.rejected_tiles.is_empty(), "{result:?}");
}

fn road(service: &mut SimService, end_x: i32) {
    dispatch(
        service,
        SimCommand::PlaceRoadPath {
            start: TileCoord { x: 0, y: 2 },
            end: TileCoord { x: end_x, y: 2 },
            bend: HorizontalFirst,
        },
    );
}

fn bankrupt() -> SimService {
    let mut service = fresh();
    // 6 座电站加 20 格路，恰好花完开局 5,000,000 分。
    for x in 0..6 {
        dispatch(
            &mut service,
            SimCommand::PlaceBuilding {
                def_id: "power_coal_s".into(),
                anchor: TileCoord { x: 2 * x, y: 0 },
                rotation: 0,
            },
        );
    }
    road(&mut service, 19);
    service.advance_ticks(1).unwrap();
    assert_eq!(service.engine().state().treasury_cents, 0);
    service
}

fn draft(service: &mut SimService, rule: &str) -> AdvisorDraft {
    service
        .advisor_diagnose(DiagnoseBottleneck)
        .unwrap()
        .drafts
        .into_iter()
        .find(|d| d.rule_id == rule)
        .unwrap()
}

fn assert_rejected(service: &mut SimService, id: u64, status: AdvisorDraftStatus) {
    let state = service.engine().state().clone();
    let seq = service.engine().state_seq();
    let hash = service.engine().compute_state_hash();
    let preview = service.advisor_preview_draft(id).unwrap();
    assert_eq!(preview.status, status);
    if status == Invalid {
        assert!(preview.changes.is_empty());
    }
    let outcome = service.advisor_apply_draft(id).unwrap();
    assert!(outcome.frame.is_none());
    assert_eq!(outcome.result, AdvisorDraftResult::Rejected { status });
    assert_eq!(service.advisor_ignore_draft(id).unwrap(), outcome.result);
    assert!(service.engine().state() == &state);
    assert_eq!(service.engine().state_seq(), seq);
    assert_eq!(service.engine().compute_state_hash(), hash);
}

fn assert_replays(service: &SimService) {
    let encoded = serde_json::to_vec(service.engine().export_replay()).unwrap();
    let entries: Vec<ReplayEntry> = serde_json::from_slice(&encoded).unwrap();
    let replay = SimEngine::replay_from_seed(DEFAULT_CITY_SEED, CITY, &entries).unwrap();
    assert_eq!(replay.export_replay(), entries.as_slice());
    assert_eq!(
        replay.compute_state_hash(),
        service.engine().compute_state_hash()
    );
}

#[test]
fn a01_one_command_one_frame_one_consumption_and_replay() {
    let mut service = bankrupt();
    let state = service.engine().state().clone();
    let payload = service.encode_payload().unwrap();
    let seq = service.engine().state_seq();
    let hash = service.engine().compute_state_hash();
    let draft = draft(&mut service, "A01");
    assert_eq!(draft.city_epoch, service.engine().city_epoch());
    assert_eq!(draft.created_tick, state.tick);
    assert_eq!(draft.expires_at_tick, state.tick + 900);
    assert_eq!(draft.status, Pending);
    let preview = service.advisor_preview_draft(draft.draft_id).unwrap();
    assert_eq!(preview.status, Pending);
    assert_eq!(preview.changes.len(), 5);
    assert!(service.engine().state() == &state);
    assert_eq!(service.encode_payload().unwrap(), payload);
    assert_eq!(service.engine().compute_state_hash(), hash);
    assert_eq!(service.engine().state_seq(), seq);

    let internal = SimCommand::ApplyAdvisorDraft {
        draft_id: draft.draft_id,
        actions: draft.actions,
    };
    let Err(error) = service.dispatch(internal.clone()) else {
        panic!("玩家不能提交内部指令");
    };
    assert_eq!(error.code, IpcErrorCode::InvalidArgument);
    assert!(service.engine().state() == &state);

    let outcome = service.advisor_apply_draft(draft.draft_id).unwrap();
    let AdvisorDraftResult::Applied { command } = outcome.result else {
        panic!("应接受 A01");
    };
    let frame = outcome.frame.unwrap();
    assert!(command.ok && frame.dirty_tiles.is_empty());
    assert_eq!(command.command_id, state.command_seq + 1);
    assert_eq!(command.state_seq, seq + 1);
    assert_eq!(frame.state_seq, command.state_seq);
    let hud = frame.hud;
    assert_eq!((hud.tax_r, hud.tax_c, hud.tax_i), (11, 11, 11));
    assert_eq!((hud.budget_power, hud.budget_water), (70, 70));
    assert_eq!(hud, service.engine().hud_snapshot());
    assert!(service.engine().state().power_capacity_dirty);
    assert!(service.engine().state().water_capacity_dirty);
    let log = service.engine().export_replay();
    assert_eq!(log.len(), state.replay_log.len() + 1);
    assert_eq!(log.last().unwrap().tick, state.tick);
    assert_eq!(log.last().unwrap().command, internal);
    assert_rejected(&mut service, draft.draft_id, Applied);
    assert_replays(&service);
}

#[test]
fn a02_real_deficit_budget_only_and_a03_ignored_without_a_command() {
    let mut service = fresh();
    let healthy = service.advisor_diagnose(DiagnoseBottleneck).unwrap();
    assert!(healthy.drafts.is_empty());
    assert!(matches!(
        healthy.diagnosis.items[0].action.as_ref().unwrap().patch,
        AdvisorActionPatch::HighlightTile { .. }
    ));
    road(&mut service, 0);
    dispatch(
        &mut service,
        SimCommand::SetTaxRates {
            r: Some(7),
            c: Some(7),
            i: Some(7),
        },
    );
    service.advance_ticks(2 * TICKS_PER_MONTH).unwrap();
    assert!(service.engine().state().treasury_cents > 0);
    let state = service.engine().state().clone();
    let hash = service.engine().compute_state_hash();
    let response = service.advisor_diagnose(DiagnoseBottleneck).unwrap();
    let [budget, taxes] = response.drafts.as_slice() else {
        panic!("应同时登记两张财政卡");
    };
    assert_eq!(budget.rule_id, "A02");
    assert_eq!(taxes.rule_id, "A03");
    assert!(budget.draft_id < taxes.draft_id);
    assert!(budget.actions.taxes.is_none());
    assert_eq!(
        service.advisor_ignore_draft(taxes.draft_id).unwrap(),
        AdvisorDraftResult::Ignored
    );
    assert_rejected(&mut service, taxes.draft_id, Ignored);
    assert!(service.engine().state() == &state);
    assert_eq!(service.engine().compute_state_hash(), hash);

    let outcome = service.advisor_apply_draft(budget.draft_id).unwrap();
    let hud = outcome.frame.unwrap().hud;
    assert_eq!((hud.budget_power, hud.budget_water), (80, 80));
    assert_eq!((hud.tax_r, hud.tax_c, hud.tax_i), (7, 7, 7));
    assert_eq!(
        service.engine().export_replay().last().unwrap().command,
        SimCommand::ApplyAdvisorDraft {
            draft_id: budget.draft_id,
            actions: budget.actions
        }
    );
    assert_replays(&service);
}

#[test]
fn preview_uses_live_values_and_confirmation_keeps_omitted_fields() {
    let mut service = bankrupt();
    dispatch(
        &mut service,
        SimCommand::SetTaxRates {
            r: Some(19),
            c: Some(20),
            i: Some(0),
        },
    );
    dispatch(
        &mut service,
        SimCommand::SetBudget {
            power: None,
            water: Some(70),
        },
    );
    let id = draft(&mut service, "A01").draft_id;
    dispatch(
        &mut service,
        SimCommand::SetTaxRates {
            r: Some(4),
            c: Some(8),
            i: None,
        },
    );
    dispatch(
        &mut service,
        SimCommand::SetBudget {
            power: Some(55),
            water: Some(88),
        },
    );
    let state = service.engine().state().clone();
    let preview = service.advisor_preview_draft(id).unwrap();
    let changes: Vec<_> = preview
        .changes
        .iter()
        .map(|c| (c.field, c.before, c.after))
        .collect();
    assert_eq!(
        changes,
        [(TaxR, 4, 20), (TaxI, 0, 2), (BudgetPower, 55, 70)]
    );
    assert!(service.engine().state() == &state);
    let hud = service.advisor_apply_draft(id).unwrap().frame.unwrap().hud;
    assert_eq!((hud.tax_r, hud.tax_c, hud.tax_i), (20, 8, 2));
    assert_eq!((hud.budget_power, hud.budget_water), (70, 88));
    assert_replays(&service);
}

#[test]
fn expiry_is_exclusive_at_900_ticks_from_registration() {
    assert_eq!(ADVISOR_DRAFT_TICKS, 3 * TICKS_PER_MONTH);
    let mut service = bankrupt();
    let first = draft(&mut service, "A01");
    let second = draft(&mut service, "A01");
    assert_ne!(first.draft_id, second.draft_id);
    assert!(first.created_tick > 0);
    service.advance_ticks(899).unwrap();
    for id in [first.draft_id, second.draft_id] {
        assert_eq!(service.advisor_preview_draft(id).unwrap().status, Pending);
    }
    assert!(service
        .advisor_apply_draft(first.draft_id)
        .unwrap()
        .frame
        .is_some());
    service.advance_ticks(1).unwrap();
    assert_eq!(service.engine().state().tick, second.expires_at_tick);
    assert_rejected(&mut service, second.draft_id, Expired);
    assert_rejected(&mut service, first.draft_id, Applied);
}

#[test]
fn draft_ids_and_unconfirmed_cards_do_not_change_saves_or_hashes() {
    let mut left = bankrupt();
    let mut right = bankrupt();
    let first = draft(&mut left, "A01");
    let pending = draft(&mut right, "A01");
    let second = draft(&mut right, "A01");
    assert_ne!(first.draft_id, second.draft_id);
    left.advisor_apply_draft(first.draft_id).unwrap();
    right.advisor_apply_draft(second.draft_id).unwrap();
    assert_ne!(
        left.engine().export_replay(),
        right.engine().export_replay()
    );
    assert_eq!(
        left.engine().compute_state_hash(),
        right.engine().compute_state_hash()
    );
    let metadata = save::SaveMetadata {
        city_name: "格城".into(),
        updated_at: 1_800_000_000_000,
        display_version: VERSION.into(),
        map_preset: "plain".into(),
    };
    assert!(
        save::encode_envelope(left.engine(), 1, &metadata).unwrap()
            == save::encode_envelope(right.engine(), 1, &metadata).unwrap()
    );

    // 另一张卡已将全部字段改到目标值。沿用财政指令的无变化成功语义，不推空帧。
    let outcome = right.advisor_apply_draft(pending.draft_id).unwrap();
    assert!(matches!(outcome.result, AdvisorDraftResult::Applied { .. }));
    assert!(outcome.frame.is_none());
    assert_rejected(&mut right, pending.draft_id, Applied);
    assert_replays(&right);
}

#[test]
fn replacements_clear_all_drafts_without_reusing_ids_and_failures_keep_them() {
    let mut service = bankrupt();
    let payload = service.encode_payload().unwrap();
    let old = draft(&mut service, "A01");
    service
        .save_slot("slot-1", VERSION, 1_800_000_000_000)
        .unwrap();
    assert!(service.load_payload(b"invalid").is_err());
    assert!(service.load_slot("slot-2", VERSION).is_err());
    assert!(service.new_city("格城", "unknown", VERSION).is_err());
    assert_eq!(
        service.advisor_preview_draft(old.draft_id).unwrap().status,
        Pending
    );

    service.load_slot("slot-1", VERSION).unwrap();
    assert!(service.engine().export_replay().is_empty());
    let slot = draft(&mut service, "A01");
    assert_eq!(slot.city_epoch, old.city_epoch + 1);
    assert!(slot.draft_id > old.draft_id);
    assert_rejected(&mut service, old.draft_id, Invalid);

    service.load_payload(&payload).unwrap();
    let restored = draft(&mut service, "A01");
    assert_eq!(restored.city_epoch, slot.city_epoch + 1);
    assert!(restored.draft_id > slot.draft_id);
    assert_rejected(&mut service, slot.draft_id, Invalid);

    service.new_city("新城", "plain", VERSION).unwrap();
    assert_eq!(service.engine().city_epoch(), restored.city_epoch + 1);
    assert_rejected(&mut service, restored.draft_id, Invalid);
    service.load_game("slot-1", VERSION).unwrap();
    let loaded = draft(&mut service, "A01");
    assert!(loaded.draft_id > restored.draft_id);
    service.reset(DEFAULT_CITY_SEED, CITY).unwrap();
    assert_eq!(service.engine().city_epoch(), loaded.city_epoch + 1);
    assert_rejected(&mut service, loaded.draft_id, Invalid);
}

#[test]
fn unsafe_id_or_command_sequence_never_consumes_or_records_a_draft() {
    let mut service = fresh();
    let mut city = service.engine().state().clone();
    city.treasury_cents = 0;
    city.command_seq = MAX_SAFE_INT as u64;
    let payload = sim_core::save::encode_state_payload(&city).unwrap();
    service.load_payload(&payload).unwrap();
    let id = draft(&mut service, "A01").draft_id;
    let state = service.engine().state().clone();
    let unsafe_id = MAX_SAFE_INT as u64 + 1;
    for err in [
        service.advisor_preview_draft(unsafe_id).unwrap_err(),
        service.advisor_ignore_draft(unsafe_id).unwrap_err(),
        service.advisor_apply_draft(unsafe_id).unwrap_err(),
        service.advisor_apply_draft(id).unwrap_err(),
    ] {
        assert_eq!(err.code, IpcErrorCode::UnsafeIntegerRange);
    }
    assert_eq!(service.advisor_preview_draft(id).unwrap().status, Pending);
    assert!(service.engine().state() == &state);
}
