use serde_json::json;
use sim_protocol::{
    AdvisorActionPatch, AdvisorBudgetPatch, AdvisorDiagnosis, AdvisorDraft, AdvisorDraftField,
    AdvisorDraftPreview, AdvisorHighlightKind, AdvisorMode, AdvisorQueryKind, AdvisorRuleHit,
    AdvisorTaxPatch, IpcErrorCode, ReplayEntry, SimCommand, MAX_SAFE_INT,
};
use ts_rs::TS;

#[test]
fn advisor_patches_omit_untouched_fields_but_keep_zero() {
    for wire in [
        json!({"type":"AdjustFinances", "taxes":{"commercial":0}}),
        json!({"type":"AdjustFinances", "budget":{"water":80}}),
        json!({"type":"AdjustFinances", "taxes":{"residential":9,"industrial":20},
               "budget":{"power":70,"water":70}}),
        json!({"type":"HighlightTile", "highlight":{
            "x":62,"y":62,"width":2,"height":2,"kind":"recommend","label":"算力中心选址"
        }}),
    ] {
        let patch: AdvisorActionPatch = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(serde_json::to_value(patch).unwrap(), wire);
    }
    let info = json!({"rule_id":"A19", "summary":"算力中心附加税递减", "detail":"第 3 座起减半"});
    let hit: AdvisorRuleHit = serde_json::from_value(info.clone()).unwrap();
    assert!(hit.action.is_none());
    assert_eq!(serde_json::to_value(hit).unwrap(), info);
    assert_eq!(
        serde_json::to_value(AdvisorHighlightKind::Alert).unwrap(),
        "alert"
    );
}

#[test]
fn typescript_preserves_optional_patch_fields_and_safe_tick() {
    assert!(AdvisorTaxPatch::decl().contains("residential?: number"));
    assert!(AdvisorBudgetPatch::decl().contains("power?: number"));
    assert!(AdvisorActionPatch::decl().contains("budget?: AdvisorBudgetPatch"));
    assert!(AdvisorRuleHit::decl().contains("action?: AdvisorActionCard"));
    assert!(AdvisorHighlightKind::decl().contains("\"recommend\""));
    assert!(AdvisorDiagnosis::decl().contains("state_tick: number"));

    let mut diagnosis = AdvisorDiagnosis {
        mode: AdvisorMode::LocalRules,
        query: AdvisorQueryKind::DiagnoseBottleneck,
        summary: "城市运转良好".into(),
        items: vec![],
        state_tick: MAX_SAFE_INT as u64,
    };
    diagnosis.validate_safe_integers().unwrap();
    let wire = serde_json::to_value(&diagnosis).unwrap();
    assert_eq!(wire["mode"], "local_rules");
    assert_eq!(wire["query"], "diagnose_bottleneck");
    assert_eq!(
        serde_json::from_value::<AdvisorDiagnosis>(wire).unwrap(),
        diagnosis
    );
    diagnosis.state_tick += 1;
    assert_eq!(
        diagnosis.validate_safe_integers().unwrap_err().code,
        IpcErrorCode::UnsafeIntegerRange
    );
}

#[test]
fn draft_fields_and_internal_replay_command_keep_their_wire_types() {
    let declaration = AdvisorDraft::decl();
    for field in ["draft_id", "created_tick", "expires_at_tick"] {
        assert!(declaration.contains(&format!("{field}: number")));
    }
    assert!(AdvisorDraftPreview::decl().contains("draft_id: number"));
    assert!(AdvisorDraftField::decl().contains("\"tax_r\""));
    assert!(ReplayEntry::decl().contains("command: ReplayCommand"));
    assert!(SimCommand::decl().contains("draft_id: number"));
    let wire = json!({
        "type": "ApplyAdvisorDraft", "draft_id": MAX_SAFE_INT,
        "actions": {"taxes":{"commercial":0}, "budget":{"water":80}}
    });
    let command: SimCommand = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(serde_json::to_value(command).unwrap(), wire);
}
