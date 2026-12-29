//! 0.0.11.0 切片 1，按 §10.3 核对真实月结、供给、就业、环境和规则优先级。

#[path = "common/ai.rs"]
mod ai;

use ai::{apply, at, place, reject, road, save_bytes};
use sim_core::{
    clock::{TICKS_PER_DAY, TICKS_PER_MONTH},
    validate_advisor_highlight, SimEngine, SimState,
};
use sim_protocol::{
    AdvisorActionPatch, AdvisorBudgetPatch, AdvisorDiagnosis, AdvisorHighlight,
    AdvisorHighlightKind::{Alert, Recommendation},
    AdvisorMode,
    AdvisorQueryKind::{DiagnoseBottleneck, OptimizeFinances, RecommendExpansion},
    AdvisorRuleHit, AdvisorTaxPatch, MonthRecord, SimCommand, TerrainKind, TileOccupancy,
    ZoneKind::{self, Commercial, Industrial, Residential},
    TILE_FLAG_ABANDONED, TILE_FLAG_STALLED,
};

const CENTER: &str = "ai_compute_center";
const FACTORY: &str = "ai_auto_factory";

fn fresh() -> SimEngine {
    SimEngine::new_with_seed([11; 32], "advisor").unwrap()
}

fn diagnose(city: &SimEngine) -> AdvisorDiagnosis {
    let diagnosis = city.diagnose_advisor(DiagnoseBottleneck);
    assert_eq!(diagnosis.mode, AdvisorMode::LocalRules);
    assert_eq!(diagnosis.query, DiagnoseBottleneck);
    assert_eq!(diagnosis.state_tick, city.state().tick);
    assert!(!diagnosis.summary.is_empty());
    assert!((1..=3).contains(&diagnosis.items.len()));
    for item in &diagnosis.items {
        assert!(!item.summary.is_empty() && !item.detail.is_empty());
        if let Some(card) = &item.action {
            assert!(!card.label.is_empty());
            if let AdvisorActionPatch::HighlightTile { highlight } = &card.patch {
                assert!(validate_advisor_highlight(&city.state().tiles, highlight));
                assert!(!highlight.label.is_empty());
            }
        }
    }
    diagnosis
}

fn ids(diagnosis: &AdvisorDiagnosis) -> Vec<&str> {
    diagnosis
        .items
        .iter()
        .map(|hit| hit.rule_id.as_str())
        .collect()
}

fn item<'a>(diagnosis: &'a AdvisorDiagnosis, id: &str) -> &'a AdvisorRuleHit {
    diagnosis
        .items
        .iter()
        .find(|hit| hit.rule_id == id)
        .unwrap_or_else(|| panic!("缺少 {id}，实际命中 {:?}", ids(diagnosis)))
}

fn highlight<'a>(diagnosis: &'a AdvisorDiagnosis, id: &str) -> &'a AdvisorHighlight {
    let action = item(diagnosis, id).action.as_ref().unwrap();
    let AdvisorActionPatch::HighlightTile { highlight } = &action.patch else {
        panic!("{id} 应为地图定位")
    };
    highlight
}

fn assert_finances(
    diagnosis: &AdvisorDiagnosis,
    id: &str,
    taxes: Option<AdvisorTaxPatch>,
    budget: Option<AdvisorBudgetPatch>,
) {
    assert_eq!(
        item(diagnosis, id).action.as_ref().unwrap().patch,
        AdvisorActionPatch::AdjustFinances { taxes, budget }
    );
}

fn budget(power: u8, water: u8) -> SimCommand {
    SimCommand::SetBudget {
        power: Some(power),
        water: Some(water),
    }
}

fn taxes(r: u8, c: u8, i: u8) -> SimCommand {
    SimCommand::SetTaxRates {
        r: Some(r),
        c: Some(c),
        i: Some(i),
    }
}

fn zone(kind: ZoneKind, x: i32, y: i32) -> SimCommand {
    SimCommand::PlaceZoneRect {
        zone: kind,
        start: at(x, y),
        end: at(x, y),
    }
}

fn unlock(city: &SimEngine) -> SimEngine {
    let mut state = city.state().clone();
    state.milestone_mask = 0b0111;
    SimEngine::from_state(state).unwrap()
}

/// 固定已落成的区划等级与数量，y=3 从 x=4 起排列。入住、供给与岗位由内核计算。
fn district(groups: &[(ZoneKind, u8, usize)]) -> SimEngine {
    let mut state = fresh().state().clone();
    state.treasury_cents = 12_000_000;
    let mut start = 3 * 64 + 4;
    for &(kind, level, count) in groups {
        let prefix = match kind {
            Residential => "res",
            Commercial => "com",
            Industrial => "ind",
        };
        for tile in &mut state.tiles[start..start + count] {
            let id = u64::from(tile.index) + 1;
            tile.occupancy = TileOccupancy::Building;
            tile.zone = Some(kind);
            tile.def_id = Some(format!("{prefix}_lv{level}"));
            tile.level = level;
            tile.building_id = Some(id);
            tile.is_anchor = true;
            state.building_order.last_seq += 1;
            state
                .building_order
                .by_id
                .insert(id, state.building_order.last_seq);
            state.next_entity_id = id + 1;
            state.resident_by_building.insert(id, 0);
        }
        start += count;
    }
    let mut city = SimEngine::from_state(state).unwrap();
    apply(&mut city, place("power_coal_s", 0, 0));
    apply(&mut city, place("water_tower_s", 0, 2));
    apply(&mut city, road(at(1, 2), at(60, 2)));
    city.step_ticks(1);
    city
}

fn block_empty_land(state: &mut SimState) {
    for tile in &mut state.tiles {
        if tile.occupancy == TileOccupancy::Empty {
            tile.terrain = TerrainKind::Mountain;
        }
    }
}

#[test]
fn a01_bankruptcy_targets_both_budgets_and_caps_each_tax_independently() {
    let mut state = fresh().state().clone();
    state.treasury_cents = 1;
    state.tax_r = 19;
    state.tax_c = 20;
    state.tax_i = 0;
    let solvent = SimEngine::from_state(state.clone()).unwrap();
    assert!(solvent.deficit_warning());
    assert_eq!(ids(&diagnose(&solvent)), ["A20"]);

    for cents in [0, -1] {
        state.treasury_cents = cents;
        let mut city = SimEngine::from_state(state.clone()).unwrap();
        let before = city.compute_state_hash();
        let result = diagnose(&city);
        assert_eq!(ids(&result), ["A01"]);
        assert_finances(
            &result,
            "A01",
            Some(AdvisorTaxPatch {
                residential: Some(20),
                commercial: None,
                industrial: Some(2),
            }),
            Some(AdvisorBudgetPatch {
                power: Some(70),
                water: Some(70),
            }),
        );
        assert_eq!(city.compute_state_hash(), before);
        apply(&mut city, taxes(20, 20, 20));
        apply(&mut city, budget(70, 100));
        assert_finances(
            &diagnose(&city),
            "A01",
            None,
            Some(AdvisorBudgetPatch {
                power: None,
                water: Some(70),
            }),
        );
        apply(&mut city, budget(70, 70));
        assert!(item(&diagnose(&city), "A01").action.is_none());
    }
}

#[test]
fn a02_real_month_closes_and_a03_requires_all_three_low_rates() {
    let mut city = fresh();
    apply(&mut city, road(at(0, 0), at(0, 0)));
    apply(&mut city, taxes(7, 7, 7));
    city.step_ticks(2 * TICKS_PER_MONTH - 1);
    assert_eq!(city.state().monthly_records.len(), 1);
    assert_eq!(ids(&diagnose(&city)), ["A20"]);
    city.step_ticks(1);
    assert!(city.state().treasury_cents > 0);
    let result = diagnose(&city);
    assert_eq!(ids(&result), ["A02", "A03"]);
    assert_finances(
        &result,
        "A02",
        None,
        Some(AdvisorBudgetPatch {
            power: Some(80),
            water: Some(80),
        }),
    );
    assert_finances(
        &result,
        "A03",
        Some(AdvisorTaxPatch {
            residential: Some(9),
            commercial: Some(9),
            industrial: Some(9),
        }),
        None,
    );
    apply(&mut city, budget(80, 100));
    for (r, c, i) in [(8, 7, 7), (7, 8, 7), (7, 7, 8)] {
        apply(&mut city, taxes(r, c, i));
        let result = diagnose(&city);
        assert_eq!(ids(&result), ["A02"]);
        assert_finances(
            &result,
            "A02",
            None,
            Some(AdvisorBudgetPatch {
                power: None,
                water: Some(80),
            }),
        );
    }
}

fn month(month: u8, net: i64, upkeep: i64) -> MonthRecord {
    MonthRecord {
        year: 1,
        month,
        residential_tax_cents: 10,
        commercial_tax_cents: 20,
        industrial_tax_cents: 30,
        ai_tax_cents: 40,
        road_upkeep_cents: upkeep,
        one_time_cents: None,
        net_cents: net,
    }
}

#[test]
fn a02_checks_last_two_nets_and_latest_upkeep_against_all_four_taxes() {
    let mut state = fresh().state().clone();
    state.treasury_cents = 1;
    // 分别改变两个谓词，特意把最近月的净额与分类明细解耦，防止只看 net 或预警位。
    for (previous, last, upkeep, expected) in [
        (0, -1, 101, "A20"),
        (1, -1, 101, "A20"),
        (-1, 0, 101, "A20"),
        (-1, -1, 99, "A20"),
        (-1, -1, 100, "A20"),
        (-1, -1, 101, "A02"),
    ] {
        state.monthly_records = vec![
            month(1, -2, 102),
            month(2, previous, 100 - previous),
            month(3, last, upkeep),
        ];
        state.last_month_net_cents = last;
        let city = SimEngine::from_state(state.clone()).unwrap();
        assert_eq!(
            ids(&diagnose(&city)),
            [expected],
            "{previous} {last} {upkeep}"
        );
    }
}

#[test]
fn a01_precedes_a02_and_only_first_three_hits_survive_for_every_query() {
    let mut city = fresh();
    apply(&mut city, zone(Commercial, 4, 4));
    apply(&mut city, taxes(7, 6, 5));
    let mut state = city.state().clone();
    state.monthly_records = vec![month(1, -1, 101), month(2, -1, 101)];
    state.last_month_net_cents = -1;
    assert_eq!(
        ids(&diagnose(&SimEngine::from_state(state.clone()).unwrap())),
        ["A02", "A03", "A14"]
    );
    state.treasury_cents = 0;
    let city = SimEngine::from_state(state).unwrap();
    for query in [DiagnoseBottleneck, OptimizeFinances, RecommendExpansion] {
        let result = city.diagnose_advisor(query);
        assert_eq!(result.query, query);
        assert_eq!(ids(&result), ["A01", "A02", "A03"]);
        assert_finances(
            &result,
            "A01",
            Some(AdvisorTaxPatch {
                residential: Some(9),
                commercial: Some(8),
                industrial: Some(7),
            }),
            Some(AdvisorBudgetPatch {
                power: Some(70),
                water: Some(70),
            }),
        );
    }
}

#[test]
fn a04_to_a07_distinguish_capacity_from_source_free_islands_at_publication() {
    let mut city = district(&[(Residential, 1, 2)]);
    assert_eq!(ids(&diagnose(&city)), ["A08"]);
    // 有源但拨款为零。暂停期间检查器和顾问仍应使用同一份供给。
    apply(&mut city, budget(0, 0));
    assert_eq!(ids(&diagnose(&city)), ["A08"]);
    city.step_ticks(1);
    let result = diagnose(&city);
    assert_eq!(ids(&result), ["A04", "A06"]);
    for id in ["A04", "A06"] {
        let h = highlight(&result, id);
        assert_eq!((h.kind, h.x, h.y, h.width, h.height), (Alert, 4, 3, 1, 1));
    }
    apply(&mut city, budget(100, 0));
    city.step_ticks(1);
    assert_eq!(ids(&diagnose(&city)), ["A06"]);
    apply(&mut city, budget(100, 100));
    city.step_ticks(1);
    assert_eq!(ids(&diagnose(&city)), ["A08"]);

    // 靠近水电设施一端的路断开，住宅仍邻路，全城总产能充足。
    apply(
        &mut city,
        SimCommand::BulldozeRect {
            start: at(2, 2),
            end: at(2, 2),
        },
    );
    assert_eq!(ids(&diagnose(&city)), ["A08"]);
    city.step_ticks(1);
    let hud = city.hud_snapshot();
    assert!(hud.power_supply > hud.power_demand && hud.water_supply > hud.water_demand);
    let result = diagnose(&city);
    assert_eq!(ids(&result), ["A05", "A07"]);
    for id in ["A05", "A07"] {
        let h = highlight(&result, id);
        assert_eq!((h.kind, h.x, h.y), (Alert, 4, 3));
    }
    apply(&mut city, road(at(2, 2), at(2, 2)));
    city.step_ticks(1);
    assert_eq!(ids(&diagnose(&city)), ["A08"]);
}

#[test]
fn a07_unconnected_terminal_has_no_water_component_and_highlights_its_full_footprint() {
    let mut city = unlock(&fresh());
    apply(&mut city, place("power_coal_s", 0, 0));
    apply(&mut city, place(FACTORY, 2, 0));
    // 等待首次 K3 的新建筑不能误报为孤岛。
    assert_eq!(ids(&diagnose(&city)), ["A20"]);
    city.step_ticks(1);
    assert!(city.inspect_tile(2).unwrap().water.is_none());
    let result = diagnose(&city);
    assert_eq!(ids(&result), ["A07", "A18"]);
    let h = highlight(&result, "A07");
    assert_eq!((h.kind, h.x, h.y, h.width, h.height), (Alert, 2, 0, 2, 2));
}

#[test]
fn a08_uses_the_high_unemployment_alert_strictly_above_1800_bp() {
    // 250 人，150 劳动力。岗位 45 + 45 + 25 + 8 = 123，恰好 18% 失业。
    let mut city = district(&[
        (Residential, 3, 5),
        (Industrial, 3, 2),
        (Industrial, 2, 1),
        (Commercial, 1, 1),
    ]);
    assert_eq!(city.hud_snapshot().unemployment_bp, 1_800);
    assert!(!ids(&diagnose(&city)).contains(&"A08"));
    apply(
        &mut city,
        SimCommand::BulldozeRect {
            start: at(12, 3),
            end: at(12, 3),
        },
    );
    city.step_ticks(1);
    assert_eq!(city.hud_snapshot().unemployment_bp, 2_333);
    let result = diagnose(&city);
    let h = highlight(&result, "A08");
    assert_eq!((h.kind, h.width, h.height), (Recommendation, 1, 1));
    assert!(h.label.contains("商业"));
    // 首个临路空格在 (2, 1)，下标更小但不临路的格被排在后面。
    assert_eq!((h.x, h.y), (2, 1));
}

#[test]
fn a09_needs_real_displacement_and_more_than_1000_bp_and_locates_an_operating_factory() {
    // 500 人，300 劳动力。300 原始工业岗位 − 60 + 10 AI + 20 商业 = 270。
    let mut city = unlock(&district(&[
        (Residential, 3, 10),
        (Industrial, 2, 12),
        (Commercial, 2, 1),
    ]));
    apply(&mut city, place(FACTORY, 14, 0));
    city.step_ticks(1);
    let hud = city.hud_snapshot();
    assert_eq!((hud.displaced_jobs, hud.unemployment_bp), (60, 1_000));
    assert!(!ids(&diagnose(&city)).contains(&"A09"));

    apply(
        &mut city,
        SimCommand::BulldozeRect {
            start: at(26, 3),
            end: at(26, 3),
        },
    );
    let stalled = apply(&mut city, place(FACTORY, 4, 0));
    let mut state = city.state().clone();
    for i in stalled.accepted_tiles {
        state.tiles[usize::from(i)].flags |= TILE_FLAG_STALLED;
    }
    let city = SimEngine::from_state(state).unwrap();
    let hud = city.hud_snapshot();
    assert_eq!((hud.displaced_jobs, hud.unemployment_bp), (60, 1_666));
    let result = diagnose(&city);
    assert!(!ids(&result).contains(&"A08"));
    let h = highlight(&result, "A09");
    assert_eq!((h.kind, h.x, h.y, h.width, h.height), (Alert, 14, 0, 2, 2));

    let mut no_industry = unlock(&district(&[(Residential, 3, 2)]));
    apply(&mut no_industry, place(FACTORY, 14, 0));
    no_industry.step_ticks(1);
    let hud = no_industry.hud_snapshot();
    assert!(hud.unemployment_bp > 1_800 && hud.displaced_jobs == 0);
    assert!(!ids(&diagnose(&no_industry)).contains(&"A09"));
}

#[test]
fn a10_requires_positive_labor_and_strictly_more_than_six_jobs_per_five_workers() {
    let empty = district(&[(Commercial, 2, 2)]);
    assert!(!ids(&diagnose(&empty)).contains(&"A10"));
    let equal = district(&[(Residential, 3, 1), (Industrial, 1, 3)]);
    assert_eq!(equal.hud_snapshot().effective_jobs, 36);
    assert!(!ids(&diagnose(&equal)).contains(&"A10"));
    let shortage = district(&[(Residential, 3, 1), (Commercial, 2, 2)]);
    assert_eq!(shortage.hud_snapshot().effective_jobs, 40);
    let result = diagnose(&shortage);
    let h = highlight(&result, "A10");
    assert_eq!(h.kind, Recommendation);
    assert!(h.label.contains("住宅"));
    let mut state = shortage.state().clone();
    block_empty_land(&mut state);
    assert_eq!(
        ids(&diagnose(&SimEngine::from_state(state).unwrap())),
        ["A16"]
    );
}

#[test]
fn a11_and_a13_follow_residential_alerts_across_pollution_and_abandonment() {
    let mut city = fresh();
    apply(&mut city, place("power_coal_s", 0, 0));
    apply(&mut city, road(at(2, 1), at(14, 1)));
    apply(&mut city, place("water_tower_s", 14, 0));
    apply(&mut city, zone(Residential, 4, 0));
    apply(&mut city, zone(Industrial, 9, 0));
    apply(&mut city, place("park_small", 8, 0));
    city.step_ticks(16 * TICKS_PER_DAY);
    // K1 取电站 49 + 工业 3 − 公园 1。
    assert_eq!(city.pollution_at(4), Some(51));
    let result = diagnose(&city);
    let h = highlight(&result, "A11");
    assert_eq!((h.kind, h.x, h.y), (Alert, 4, 0));
    assert!(!ids(&result).contains(&"A13"));
    assert_eq!(highlight(&result, "A12").kind, Recommendation);

    let mut state = city.state().clone();
    state.tiles[4].flags |= TILE_FLAG_ABANDONED;
    let abandoned = SimEngine::from_state(state).unwrap();
    assert_eq!(abandoned.pollution_at(4), Some(51));
    let result = diagnose(&abandoned);
    assert!(!ids(&result).contains(&"A11"));
    let h = highlight(&result, "A13");
    assert_eq!((h.kind, h.x, h.y), (Alert, 4, 0));

    apply(&mut city, place("park_small", 6, 2));
    assert!(ids(&diagnose(&city)).contains(&"A11"));
    city.step_ticks(TICKS_PER_DAY);
    assert_eq!(city.pollution_at(4), Some(50));
    assert!(!ids(&diagnose(&city)).contains(&"A11"));
}

#[test]
fn a12_compares_unrounded_residential_zone_mean_and_needs_a_park_site() {
    let mut city = fresh();
    apply(&mut city, place("power_coal_s", 0, 0));
    city.step_ticks(TICKS_PER_DAY);
    assert_eq!(ids(&diagnose(&city)), ["A20"]);
    let mut equal = city.clone();
    apply(&mut equal, zone(Residential, 8, 0));
    apply(&mut equal, zone(Residential, 9, 0));
    assert_eq!(
        (equal.land_value_at(8), equal.land_value_at(9)),
        (Some(28), Some(32))
    );
    assert_eq!(ids(&diagnose(&equal)), ["A14"]);

    apply(&mut city, zone(Residential, 6, 0));
    apply(&mut city, zone(Residential, 11, 0));
    assert_eq!(
        (city.land_value_at(6), city.land_value_at(11)),
        (Some(19), Some(40))
    );
    let result = diagnose(&city);
    assert_eq!(ids(&result), ["A12", "A14"]);
    let h = highlight(&result, "A12");
    assert_eq!((h.kind, h.x, h.y), (Recommendation, 5, 0));
    assert!(h.label.contains("公园"));
    let mut state = city.state().clone();
    block_empty_land(&mut state);
    assert_eq!(
        ids(&diagnose(&SimEngine::from_state(state).unwrap())),
        ["A14"]
    );
}

#[test]
fn a14_requires_cardinal_road_adjacency() {
    let mut city = fresh();
    apply(&mut city, zone(Commercial, 8, 8));
    apply(&mut city, road(at(7, 7), at(7, 7)));
    let result = diagnose(&city);
    assert_eq!(ids(&result), ["A14"]);
    let h = highlight(&result, "A14");
    assert_eq!((h.kind, h.x, h.y), (Alert, 8, 8));
    apply(&mut city, road(at(8, 7), at(8, 7)));
    assert_eq!(ids(&diagnose(&city)), ["A20"]);
}

#[test]
fn a15_thresholds_and_missing_a08_site_leave_only_the_residential_patch() {
    // 100 人、60 劳动力。32 岗位时 D_R = 40 − 28 − 12 = 0。
    let mut equal = district(&[(Residential, 3, 2), (Commercial, 1, 4)]);
    apply(&mut equal, taxes(13, 9, 9));
    assert_eq!(equal.hud_snapshot().demand_r, 0);
    assert!(!ids(&diagnose(&equal)).contains(&"A15"));
    let mut city = district(&[(Residential, 3, 2), (Commercial, 1, 3)]);
    apply(&mut city, taxes(12, 9, 9));
    assert!(city.hud_snapshot().demand_r < 0);
    assert_eq!(ids(&diagnose(&city)), ["A08"]);
    apply(&mut city, taxes(13, 9, 9));
    assert_eq!(ids(&diagnose(&city)), ["A08", "A15"]);
    let mut state = city.state().clone();
    block_empty_land(&mut state);
    let result = diagnose(&SimEngine::from_state(state).unwrap());
    assert_eq!(ids(&result), ["A15"]);
    assert_finances(
        &result,
        "A15",
        Some(AdvisorTaxPatch {
            residential: Some(9),
            ..Default::default()
        }),
        None,
    );
}

#[test]
fn a16_a17_strict_demand_threshold_single_field_patches_and_zero_floor() {
    let mut city = district(&[(Residential, 1, 4), (Commercial, 2, 1), (Industrial, 1, 2)]);
    let hud = city.hud_snapshot();
    assert_eq!((hud.demand_c, hud.demand_i), (-20, -20));
    assert_eq!(ids(&diagnose(&city)), ["A10"]);
    apply(&mut city, taxes(9, 10, 10));
    let result = diagnose(&city);
    assert_eq!(ids(&result), ["A10", "A16", "A17"]);
    let check = |result: &AdvisorDiagnosis, target| {
        assert_finances(
            result,
            "A16",
            Some(AdvisorTaxPatch {
                commercial: Some(target),
                ..Default::default()
            }),
            None,
        );
        assert_finances(
            result,
            "A17",
            Some(AdvisorTaxPatch {
                industrial: Some(target),
                ..Default::default()
            }),
            None,
        );
    };
    check(&result, 8);
    let mut city = district(&[(Commercial, 2, 1), (Industrial, 2, 1)]);
    apply(&mut city, taxes(9, 1, 1));
    check(&diagnose(&city), 0);
    apply(&mut city, taxes(9, 0, 0));
    let result = diagnose(&city);
    assert_eq!(ids(&result), ["A16", "A17"]);
    assert!(result.items.iter().all(|hit| hit.action.is_none()));
}

#[test]
fn a18_requires_ms2_and_450_spare_power_and_suggests_a_buildable_square() {
    let mut state = district(&[(Residential, 3, 1)]).state().clone();
    state.milestone_mask = 0b0001;
    let mut locked = SimEngine::from_state(state.clone()).unwrap();
    reject(&mut locked, place(CENTER, 14, 0));
    assert!(!ids(&diagnose(&locked)).contains(&"A18"));
    state.milestone_mask = 0b0011;
    let mut city = SimEngine::from_state(state).unwrap();
    apply(&mut city, budget(45, 100));
    city.step_ticks(1);
    let hud = city.hud_snapshot();
    assert_eq!((hud.power_supply, hud.power_demand), (450, 10));
    assert!(!ids(&diagnose(&city)).contains(&"A18"));
    apply(&mut city, budget(46, 100));
    assert!(!ids(&diagnose(&city)).contains(&"A18"));
    city.step_ticks(1);
    let hud = city.hud_snapshot();
    assert_eq!(hud.power_supply - hud.power_demand, 450);
    let result = diagnose(&city);
    assert_eq!(ids(&result), ["A08", "A18"]);
    let h = highlight(&result, "A18");
    assert_eq!((h.kind, h.width, h.height), (Recommendation, 2, 2));
    assert_eq!((h.x, h.y), (2, 0));
    let placed = apply(&mut city, place(CENTER, h.x, h.y));
    assert_eq!(placed.accepted_tiles.len(), 4);
    // 建筑列表已改变，即使暂停时供需还没刷新，也不能再推荐首座。
    assert!(!ids(&diagnose(&city)).contains(&"A18"));

    let mut short = unlock(&district(&[(Residential, 1, 1), (Commercial, 1, 3)]));
    apply(&mut short, budget(46, 100));
    short.step_ticks(1);
    let hud = short.hud_snapshot();
    assert_eq!(hud.power_supply - hud.power_demand, 449);
    assert!(!ids(&diagnose(&short)).contains(&"A18"));
}

#[test]
fn a19_counts_anchors_including_stopped_centers_and_has_no_action() {
    let mut city = unlock(&district(&[]));
    for x in [4, 8] {
        apply(&mut city, place(CENTER, x, 0));
        city.step_ticks(1);
        let result = diagnose(&city);
        assert!(!ids(&result).contains(&"A18"));
        assert!(!ids(&result).contains(&"A19"));
    }
    apply(&mut city, place(CENTER, 12, 0));
    city.step_ticks(1);
    assert_eq!(city.inspect_building(12).unwrap().powered, Some(false));
    let result = diagnose(&city);
    assert_eq!(ids(&result), ["A04", "A17", "A19"]);
    let info = item(&result, "A19");
    assert!(info.summary.contains("50%"));
    assert!(info.action.is_none());
    apply(
        &mut city,
        SimCommand::BulldozeRect {
            start: at(13, 1),
            end: at(13, 1),
        },
    );
    assert!(!ids(&diagnose(&city)).contains(&"A19"));
}

#[test]
fn a18_skips_fragmented_sites_and_a20_survives_without_any_empty_land() {
    let city = unlock(&district(&[]));
    assert_eq!(ids(&diagnose(&city)), ["A18"]);
    let mut state = city.state().clone();
    block_empty_land(&mut state);
    // 左上角为 (62, 62) 的四格仅空三格。A18 跳过，A20 可以给出单格选址。
    for index in [4030, 4031, 4094] {
        state.tiles[index].terrain = TerrainKind::Plain;
    }
    let result = diagnose(&SimEngine::from_state(state.clone()).unwrap());
    assert_eq!(ids(&result), ["A20"]);
    let h = highlight(&result, "A20");
    assert_eq!(
        (h.kind, h.x, h.y, h.width, h.height),
        (Recommendation, 62, 62, 1, 1)
    );
    state.tiles[4095].terrain = TerrainKind::Plain;
    let result = diagnose(&SimEngine::from_state(state.clone()).unwrap());
    let h = highlight(&result, "A18");
    assert_eq!((h.x, h.y), (62, 62));
    block_empty_land(&mut state);
    let result = diagnose(&SimEngine::from_state(state).unwrap());
    assert_eq!(ids(&result), ["A20"]);
    assert!(item(&result, "A20").action.is_none());
}

#[test]
fn a20_on_a_fully_occupied_map_has_no_highlight() {
    let mut state = fresh().state().clone();
    state.treasury_cents = 50_000_000;
    let mut city = SimEngine::from_state(state).unwrap();
    for y in 0..64 {
        apply(&mut city, road(at(0, y), at(63, y)));
    }
    assert!(city
        .state()
        .tiles
        .iter()
        .all(|tile| tile.occupancy == TileOccupancy::Road));
    let result = diagnose(&city);
    assert_eq!(ids(&result), ["A20"]);
    assert!(result.items[0].action.is_none());
}

#[test]
fn a20_empty_city_and_repeated_diagnoses_are_deterministic_and_read_only() {
    let mut city = fresh();
    let result = diagnose(&city);
    assert_eq!(ids(&result), ["A20"]);
    let h = highlight(&result, "A20");
    assert_eq!((h.kind, h.x, h.y), (Recommendation, 0, 0));

    apply(&mut city, place("power_coal_s", 0, 0));
    apply(&mut city, place("water_tower_s", 0, 2));
    apply(&mut city, road(at(1, 2), at(6, 2)));
    apply(&mut city, zone(Residential, 3, 1));
    city.step_ticks(16 * TICKS_PER_DAY);
    let hash = city.compute_state_hash();
    let seq = city.state_seq();
    let replay = city.export_replay().to_vec();
    let saved = save_bytes(&city);
    let first = diagnose(&city);
    assert_eq!(ids(&first), ["A08", "A11", "A12"]);
    assert_eq!(diagnose(&city), first);
    assert_eq!(city.compute_state_hash(), hash);
    assert_eq!(city.state_seq(), seq);
    assert_eq!(city.export_replay(), replay.as_slice());
    assert_eq!(save_bytes(&city), saved);
    let restored = sim_core::save::decode_envelope(&saved).unwrap().engine;
    assert_eq!(diagnose(&restored), first);
}
