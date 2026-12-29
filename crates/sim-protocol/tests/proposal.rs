//! §5.3 玩家入口和完整回放使用不同的解码边界。

use serde_json::json;
use sim_protocol::{
    ActivePolicy, BuzzHeadlines, BuzzIssue, IpcErrorCode, MonthRecord, PolicyGroup, ProposalEffect,
    ProposalHistoryEntry, ProposalResult, ReplayEntry, SimCommand, MAX_SAFE_INT,
};
use ts_rs::TS;

#[test]
fn only_replay_entries_decode_proposals_with_their_effects() {
    let effects = json!([
        {"type":"TreasuryDelta", "amount_yuan":-5000},
        {"type":"HappinessTempBonus", "delta":6, "months":3},
        {"type":"TaxIncomeMultiplierPct", "pct_delta":-15, "months":1},
        {"type":"EmploymentTempBonus", "jobs_delta":500, "months":6}
    ]);
    for (result, effects) in [
        ("a", effects.clone()),
        ("b", effects),
        ("shelved", json!([])),
    ] {
        let command = json!({
            "type":"ResolveProposal", "proposal_id":MAX_SAFE_INT, "result":result,
            "arrived_tick":10, "template_id":"city_festival", "template_version":2,
            "effects":effects
        });
        assert!(serde_json::from_value::<SimCommand>(command.clone()).is_err());
        let wire = json!({"tick":12, "command_seq":1, "command":command});
        let entry: ReplayEntry = serde_json::from_value(wire.clone()).unwrap();
        assert!(entry.command.is_internal());
        assert_eq!(serde_json::to_value(&entry).unwrap(), wire);
        assert_eq!(serde_json::to_value(entry.command).unwrap(), command);
    }
    assert!(serde_json::from_value::<ProposalEffect>(json!({"type":"SetBudget"})).is_err());
}

#[test]
fn replay_keeps_player_commands_and_advisor_drafts_decodable() {
    for command in [
        json!({"type":"SetBudget", "power":70, "water":null}),
        json!({"type":"ApplyAdvisorDraft", "draft_id":4, "actions":{"taxes":{"industrial":9}}}),
    ] {
        let bare: SimCommand = serde_json::from_value(command.clone()).unwrap();
        let wire = json!({"tick":0, "command_seq":1, "command":command});
        let entry: ReplayEntry = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(entry.command, bare);
        assert_eq!(serde_json::to_value(entry).unwrap(), wire);
    }
}

#[test]
fn exported_types_keep_replay_commands_safe_numbers_and_optional_monthly_income() {
    let replay = SimCommand::decl();
    for field in [
        "type ReplayCommand",
        "\"ResolveProposal\"",
        "proposal_id: number",
        "result: ProposalResult",
        "arrived_tick: number",
        "template_id: string",
        "template_version: number",
        "effects: Array<ProposalEffect>",
    ] {
        assert!(replay.contains(field), "{field} missing from {replay}");
    }
    assert!(ReplayEntry::decl().contains("command: ReplayCommand"));
    assert!(MonthRecord::decl().contains("one_time_cents?: number"));
    for name in ["a", "b", "shelved"] {
        assert!(ProposalResult::decl().contains(&format!("\"{name}\"")));
    }
    for group in ["happiness", "tax_income", "employment"] {
        assert!(PolicyGroup::decl().contains(&format!("\"{group}\"")));
    }
    let effect = ProposalEffect::decl();
    for field in ["amount_yuan", "delta", "pct_delta", "jobs_delta", "months"] {
        assert!(effect.contains(&format!("{field}: number")));
    }
    let policy = ActivePolicy::decl();
    assert!(policy.contains("group: PolicyGroup"));
    for field in ["value", "proposal_id", "start_tick", "expires_at_tick"] {
        assert!(policy.contains(&format!("{field}: number")));
    }
    let history = ProposalHistoryEntry::decl();
    assert!(history.contains("result: ProposalResult"));
    for field in ["proposal_id", "arrived_tick", "resolved_tick"] {
        assert!(history.contains(&format!("{field}: number")));
    }
    assert!(BuzzIssue::decl().contains("tick: number"));
    assert!(BuzzIssue::decl().contains("headlines: BuzzHeadlines"));
    assert!(BuzzHeadlines::decl().contains("string"));
}

#[test]
fn buzz_requires_two_or_three_texts_and_safe_ticks() {
    for headlines in [json!(["甲", "乙"]), json!(["甲", "乙", "丙"])] {
        let wire = json!({"tick":MAX_SAFE_INT, "headlines":headlines});
        let mut issue: BuzzIssue = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(serde_json::to_value(&issue).unwrap(), wire);
        issue.validate_safe_integers().unwrap();
        issue.tick += 1;
        assert_eq!(
            issue.validate_safe_integers().unwrap_err().code,
            IpcErrorCode::UnsafeIntegerRange
        );
    }
    for headlines in [json!(["甲"]), json!(["甲", "乙", "丙", "丁"])] {
        assert!(serde_json::from_value::<BuzzHeadlines>(headlines).is_err());
    }
}
