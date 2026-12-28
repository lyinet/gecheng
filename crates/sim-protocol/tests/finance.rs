use serde_json::{json, Value};
use sim_protocol::{HudSnapshot, SimCommand};

fn hud_wire() -> Value {
    json!({
        "tick": 900, "year": 1, "month": 4, "day": 1, "speed": "paused",
        "treasury_cents": -1_000_000, "last_month_net_cents": 0, "monthly_records": [],
        "tax_r": 0, "tax_c": 12, "tax_i": 20, "budget_power": 60, "budget_water": 100,
        "deficit_warning": true, "is_bankrupt": true,
        "emergency_aid_available": true, "emergency_aid_claimed": false,
        "population": 0, "jobs_industrial_raw": 0, "displaced_jobs": 0,
        "jobs_ai": 0, "effective_jobs": 0, "unemployment_bp": 0, "happiness_avg": null,
        "demand_r": 0, "demand_c": 0, "demand_i": 0,
        "power_supply": 0, "power_demand": 0, "power_outage": false,
        "water_supply": 0, "water_demand": 0, "water_outage": false,
        "alerts_count": 0,
        "alerts": [{"kind": "fiscal_deficit", "affected_count": 0, "target_index": null}],
        "milestone_mask": 0, "pending_proposals": 0, "ai_mode": "local_rule"
    })
}

#[test]
fn legacy_hud_defaults_to_no_condition_alerts() {
    let mut wire = hud_wire();
    let fields = wire.as_object_mut().unwrap();
    for key in [
        "alerts",
        "jobs_industrial_raw",
        "displaced_jobs",
        "jobs_ai",
        "effective_jobs",
    ] {
        assert!(fields.remove(key).is_some());
    }
    let hud: HudSnapshot = serde_json::from_value(wire).unwrap();
    assert!(hud.alerts.is_empty());
    assert_eq!(hud.jobs_industrial_raw, 0);
    assert_eq!(hud.displaced_jobs, 0);
    assert_eq!(hud.jobs_ai, 0);
    assert_eq!(hud.effective_jobs, 0);
}

#[test]
fn happiness_avg_round_trips_as_explicit_null_or_integer() {
    for score in [None, Some(0), Some(52), Some(100)] {
        let mut wire = hud_wire();
        wire["population"] = json!(if score.is_some() { 10 } else { 0 });
        wire["happiness_avg"] = json!(score);
        let hud: HudSnapshot = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(hud.happiness_avg, score);
        assert_eq!(serde_json::to_value(hud).unwrap(), wire);
    }
}

#[test]
fn finance_hud_round_trips_with_snake_case_keys_and_integer_percentages() {
    let wire = hud_wire();
    let hud: HudSnapshot = serde_json::from_value(wire.clone()).unwrap();
    hud.validate_safe_integers().unwrap();
    assert_eq!((hud.tax_r, hud.tax_c, hud.tax_i), (0, 12, 20));
    assert_eq!((hud.budget_power, hud.budget_water), (60, 100));
    assert!(hud.deficit_warning && hud.is_bankrupt);
    assert!(hud.emergency_aid_available && !hud.emergency_aid_claimed);
    assert_eq!(serde_json::to_value(hud).unwrap(), wire);
}

#[test]
fn finance_commands_keep_their_type_tags_and_nullable_percentages() {
    for wire in [
        json!({"type": "SetTaxRates", "r": 12, "c": null, "i": 0}),
        json!({"type": "SetBudget", "power": null, "water": 60}),
        json!({"type": "AcceptEmergencyAid"}),
    ] {
        let command: SimCommand = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(serde_json::to_value(command).unwrap(), wire);
    }
    for invalid in [
        json!({"type": "SetTaxRates", "r": -1}),
        json!({"type": "SetBudget", "power": 256}),
    ] {
        assert!(serde_json::from_value::<SimCommand>(invalid).is_err());
    }
}
