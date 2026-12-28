//! P0-19 / D-T-30：只读借用原引擎写档，原引擎继续运行作为对照。另一条路径
//! 只从 .simsave 字节恢复，比较模拟状态和上次发布给界面的水电、环境与逐栋信息。
mod common;

use common::{coal_plant, water_tower};
use sim_core::{
    clock::{TICKS_PER_DAY, TICKS_PER_MONTH},
    coord_to_index,
    save::{decode_envelope, encode_envelope, SaveMetadata},
    SimEngine,
};
use sim_protocol::{
    BendDirection::HorizontalFirst,
    BuildingInspection, SimCommand, SimSpeed, TerrainKind, TileCoord,
    ZoneKind::{self, Commercial, Industrial, Residential},
    TILE_FLAG_CONSTRUCTING, TILE_FLAG_NO_POWER, TILE_FLAG_NO_WATER,
};

const VERSION: &str = "0.0.6.0";
const GRACE_END: u64 = 90 * TICKS_PER_DAY;

fn fresh() -> SimEngine {
    SimEngine::new_with_seed([6; 32], "7b52a981-b795-4d31-a4dd-931509230060").unwrap()
}

fn apply(city: &mut SimEngine, command: SimCommand) {
    let (result, _) = city.apply_command(command);
    assert!(result.ok && result.rejected_tiles.is_empty(), "{result:?}");
}

fn at(x: i32, y: i32) -> TileCoord {
    TileCoord { x, y }
}

// 道路位于 y=2，沿街建筑与区划位于 y=1。
fn lot(x: i32) -> u16 {
    coord_to_index(at(x, 1)).unwrap()
}

fn building(city: &SimEngine, x: i32) -> BuildingInspection {
    city.inspect_building(lot(x))
        .unwrap_or_else(|| panic!("x={x} 尚未落成"))
}

fn zone(kind: ZoneKind, left: i32, right: i32) -> SimCommand {
    SimCommand::PlaceZoneRect {
        zone: kind,
        start: at(left, 1),
        end: at(right, 1),
    }
}

fn park(x: i32) -> SimCommand {
    SimCommand::PlaceBuilding {
        def_id: "park_small".into(),
        anchor: at(x, 1),
        rotation: 1,
    }
}

fn budget(power: u8, water: u8) -> SimCommand {
    SimCommand::SetBudget {
        power: Some(power),
        water: Some(water),
    }
}

fn district() -> SimEngine {
    // 只预置一格滨水地形，使工业升级后仍能满足地价门槛。建筑与所有计数器均由模拟产生。
    let mut terrain = fresh().state().clone();
    terrain.tiles[usize::from(coord_to_index(at(18, 0)).unwrap())].terrain = TerrainKind::Water;
    let mut city = SimEngine::from_state(terrain).unwrap();
    for command in [
        coal_plant(0, 0),
        SimCommand::PlacePowerLinePath {
            start: at(2, 1),
            end: at(4, 1),
            bend: HorizontalFirst,
        },
        SimCommand::PlaceRoadPath {
            start: at(4, 2),
            end: at(59, 2),
            bend: HorizontalFirst,
        },
        water_tower(6, 1),
        SimCommand::SetTaxRates {
            r: Some(1),
            c: Some(2),
            i: Some(3),
        },
        budget(83, 74),
        park(29),
        park(31),
        zone(Residential, 30, 30),
    ] {
        apply(&mut city, command);
    }
    city
}

fn run_to(city: &mut SimEngine, tick: u64) {
    city.step_ticks(tick - city.state().tick);
}

fn assert_equivalent(control: &SimEngine, loaded: &SimEngine) {
    let tick = control.state().tick;
    assert_eq!(loaded.state().tick, tick);
    assert_eq!(
        loaded.compute_state_hash(),
        control.compute_state_hash(),
        "tick {tick}"
    );
    assert_eq!(loaded.state().rng, control.state().rng, "tick {tick}");
    // 独立于哈希核对完整内核状态，包括原始地块、税费累加器、援助月数和各类计时器。
    // 回放流仅记录各自会话内的指令，command_seq 则必须相等。
    let mut original_state = control.state().clone();
    let mut resumed_state = loaded.state().clone();
    original_state.replay_log.clear();
    resumed_state.replay_log.clear();
    assert!(resumed_state == original_state, "tick {tick} 内核状态");

    let expected = control.full_snapshot(VERSION);
    let actual = loaded.full_snapshot(VERSION);
    assert_eq!(actual.city_id, expected.city_id);
    assert_eq!(actual.hud, expected.hud, "tick {tick}");
    assert!(actual.tiles == expected.tiles, "tick {tick} 发布地块");
    assert!(
        loaded.power_overlay() == control.power_overlay(),
        "tick {tick} 供电"
    );
    assert!(
        loaded.water_overlay() == control.water_overlay(),
        "tick {tick} 供水"
    );
    assert!(
        loaded.pollution_overlay() == control.pollution_overlay(),
        "tick {tick} 污染"
    );
    assert!(
        loaded.land_value_overlay() == control.land_value_overlay(),
        "tick {tick} 地价"
    );

    // 忽略会话纪元和帧序号，其余字段（含供给、满意度、等级、荒废位和三类天数）逐栋比较。
    for tile in expected
        .tiles
        .iter()
        .filter(|t| t.is_anchor && t.building_id.is_some())
    {
        let before = control.inspect_building(tile.index).unwrap();
        let mut after = loaded.inspect_building(tile.index).unwrap();
        after.city_epoch = before.city_epoch;
        after.state_seq = before.state_seq;
        assert_eq!(after, before, "tick {tick} 建筑锚点 {}", tile.index);
    }
}

fn save_and_load(control: &SimEngine) -> SimEngine {
    let metadata = SaveMetadata {
        city_name: "滨水新城".into(),
        updated_at: 1_800_000_000_000,
        display_version: VERSION.into(),
        map_preset: "plain".into(),
    };
    let bytes = encode_envelope(control, 7, &metadata).unwrap();
    assert!(
        bytes == encode_envelope(control, 7, &metadata).unwrap(),
        "重复保存字节不一致"
    );
    let decoded = decode_envelope(&bytes).unwrap();
    assert_eq!(decoded.header.revision, 7);
    assert_eq!(decoded.metadata, metadata);
    let loaded = decoded.engine;
    assert_eq!((loaded.state_seq(), loaded.overlay_rev()), (0, 0));
    assert!(loaded.export_replay().is_empty());
    assert_equivalent(control, &loaded);
    loaded
}

fn advance(control: &mut SimEngine, loaded: &mut SimEngine, ticks: u64) {
    let expected = control.step_ticks(ticks);
    let actual = loaded.step_ticks(ticks);
    assert_eq!(actual, expected, "tick {} 脏地块", control.state().tick);
    assert_equivalent(control, loaded);
}

#[test]
fn rich_city_continues_random_construction_and_monthly_settlement_for_120_ticks() {
    let mut control = district();
    control.set_speed(SimSpeed::X4);
    for cmd in [
        park(11),
        park(13),
        park(17),
        park(19),
        zone(Commercial, 12, 12),
        zone(Industrial, 18, 18),
        zone(Residential, 33, 33),
        zone(Residential, 39, 44),
    ] {
        apply(&mut control, cmd);
    }
    // 三类建筑均经历 Lv1 → Lv2 → Lv3。更远的住宅分别停在 Lv2 和 Lv1。
    for (day, level) in [(15, 1), (45, 2), (75, 3)] {
        run_to(&mut control, day * TICKS_PER_DAY);
        for x in [12, 18, 30] {
            assert_eq!(building(&control, x).level, level, "day {day}, x={x}");
        }
    }
    run_to(&mut control, 800);
    apply(&mut control, zone(Residential, 48, 59));
    // 第 85 天最后一 Tick 前保存。12 个同地价候选格将在读档后首次竞争名额。
    const M: u64 = 849;
    run_to(&mut control, M);
    apply(&mut control, park(38)); // 水电待刷新，地价和满意度仍用上次日结。
    let state = control.state();
    let hud = control.hud_snapshot();
    assert_eq!((hud.tax_r, hud.tax_c, hud.tax_i), (1, 2, 3));
    assert_eq!((hud.budget_power, hud.budget_water), (83, 74));
    assert!(hud.power_demand > 0 && hud.water_demand > 0 && !hud.power_outage && !hud.water_outage);
    assert_eq!(hud.monthly_records.len(), 2);
    assert!(hud.last_month_net_cents != 0 && hud.demand_r > 0 && hud.happiness_avg.is_some());
    assert!([
        state.acc_tax_r,
        state.acc_tax_c,
        state.acc_tax_i,
        state.acc_upkeep
    ]
    .into_iter()
    .all(|v| v > 0));
    assert!(
        state.pollution_sources.is_some()
            && state.power_topology_dirty
            && state.water_topology_dirty
    );
    assert_eq!(
        (building(&control, 33).level, building(&control, 39).level),
        (2, 1)
    );
    assert!(building(&control, 18).pollution > building(&control, 30).pollution);
    assert!(building(&control, 30).land_value > building(&control, 39).land_value);
    for x in 48..=59 {
        assert_eq!(state.zone_timers[&lot(x)].ready_days, 4);
        assert_eq!(control.land_value_at(lot(x)), Some(40));
    }
    let initial_pos = state.rng.word_pos;
    assert!(initial_pos > 0);
    let mut loaded = save_and_load(&control);
    let mut previous = 0;
    for offset in [1, 10, 30, 51, 60, 101, 102, 120] {
        advance(&mut control, &mut loaded, offset - previous);
        assert_eq!(loaded.state().tick, M + offset);
        previous = offset;
        if offset == 1 {
            assert_eq!(loaded.state().rng.word_pos, initial_pos + 12);
            let starts = (48..=59)
                .filter(|&x| {
                    loaded.state().tiles[usize::from(lot(x))].flags & TILE_FLAG_CONSTRUCTING != 0
                })
                .count();
            assert!((1..12).contains(&starts));
        }
    }
    assert!(loaded.state().rng.word_pos > initial_pos + 12);
    assert!(loaded.state().population > hud.population as i32);
    assert_eq!(loaded.state().monthly_records.len(), 3);
    assert!(building(&loaded, 39).good_days > 0);
}

#[test]
fn fresh_tick_zero_resumes_for_60_ticks() {
    let mut control = fresh();
    assert_eq!(control.state().tick, 0);
    let mut loaded = save_and_load(&control);
    advance(&mut control, &mut loaded, 60);
    assert_eq!(loaded.state().tick, 60);
}

#[test]
fn opening_grace_ends_on_the_same_day_with_both_utilities_out() {
    let mut control = district();
    apply(&mut control, budget(0, 0));
    run_to(&mut control, GRACE_END - 30);
    let home = building(&control, 30);
    assert_eq!(
        control.state().tiles[usize::from(lot(30))].flags,
        TILE_FLAG_NO_POWER | TILE_FLAG_NO_WATER
    );
    assert!(home.satisfaction.unwrap().total >= 25);
    assert_eq!(home.bad_days, 0);

    // 宽容期由 tick 导出。第 90 天仍免罚，第 91 天起断供才计入连续天数。
    let mut loaded = save_and_load(&control);
    advance(&mut control, &mut loaded, 30);
    assert_eq!(loaded.state().tick, GRACE_END);
    assert_eq!(building(&loaded, 30).bad_days, 0);
    advance(&mut control, &mut loaded, 10);
    assert_eq!(building(&loaded, 30).bad_days, 1);
    advance(&mut control, &mut loaded, 20);
    assert_eq!(building(&loaded, 30).bad_days, 3);
}

#[test]
fn bankruptcy_aid_eligibility_and_claim_survive_monthly_settlements() {
    let mut control = fresh();
    // 六座电站月维护 240,000 分，第五次月结起余额连续低于或等于 -1,000,000 分。
    for x in (0..12).step_by(2) {
        apply(&mut control, coal_plant(x, 0));
    }
    run_to(&mut control, 7 * TICKS_PER_MONTH - 30);
    assert!(control.is_bankrupt() && control.deficit_warning());
    assert_eq!(control.state().emergency_aid_months, 2);
    assert!(!control.emergency_aid_available());

    let mut loaded = save_and_load(&control);
    advance(&mut control, &mut loaded, 29);
    assert!(!loaded.emergency_aid_available());
    advance(&mut control, &mut loaded, 1);
    assert!(loaded.emergency_aid_available());
    assert_eq!(loaded.state().treasury_cents, -1_480_000);
    for city in [&mut control, &mut loaded] {
        apply(city, SimCommand::AcceptEmergencyAid);
        assert_eq!(city.state().treasury_cents, 520_000);
        assert!(
            city.state().emergency_aid_claimed && !city.is_bankrupt() && city.deficit_warning()
        );
    }
    assert_equivalent(&control, &loaded);
    advance(&mut control, &mut loaded, 30);

    // 援助已经消耗。再次写档，验证下一次月结不会重新产生资格。
    run_to(&mut control, 8 * TICKS_PER_MONTH - 30);
    let mut rescued = save_and_load(&control);
    advance(&mut control, &mut rescued, 60);
    assert_eq!(rescued.state().treasury_cents, 280_000);
    assert_eq!(rescued.state().monthly_records.len(), 8);
    assert!(rescued.state().emergency_aid_claimed && !rescued.emergency_aid_available());
    assert_eq!(rescued.state().emergency_aid_months, 0);
}

#[test]
fn refund_keeps_deficit_warning_until_break_even() {
    let mut control = fresh();
    for x in (0..10).step_by(2) {
        apply(&mut control, coal_plant(x, 0));
    }
    control.step_ticks(TICKS_PER_MONTH);
    assert!(!control.deficit_warning());
    apply(&mut control, coal_plant(10, 0));
    assert!(control.is_bankrupt());
    apply(
        &mut control,
        SimCommand::BulldozeRect {
            start: at(10, 0),
            end: at(10, 0),
        },
    );
    apply(&mut control, budget(0, 100));
    run_to(&mut control, 2 * TICKS_PER_MONTH - 30);
    // 国库已回升，且只有一期亏损月报。此时必须靠保留位延续预警。
    assert_eq!(control.state().treasury_cents, 240_000);
    assert!(control.state().deficit_warning_held);
    let mut loaded = save_and_load(&control);
    advance(&mut control, &mut loaded, 29);
    assert!(loaded.deficit_warning());
    advance(&mut control, &mut loaded, 1);
    assert_eq!(loaded.state().last_month_net_cents, 0);
    assert!(!loaded.deficit_warning() && !loaded.state().deficit_warning_held);
    advance(&mut control, &mut loaded, 30);
}

#[test]
fn bad_days_abandonment_and_recovery_resume_at_each_transition() {
    let mut control = district();
    run_to(&mut control, GRACE_END);
    assert_eq!(building(&control, 30).level, 3);
    apply(&mut control, budget(0, 100));
    control.step_ticks(57 * TICKS_PER_DAY);
    assert_eq!(building(&control, 30).bad_days, 57);
    let mut loaded = save_and_load(&control);
    advance(&mut control, &mut loaded, 29);
    assert_eq!(building(&loaded, 30).bad_days, 59);
    advance(&mut control, &mut loaded, 1);
    let abandoned = building(&loaded, 30);
    assert!(abandoned.abandoned);
    assert_eq!(
        (abandoned.level, abandoned.bad_days, abandoned.residents),
        (3, 0, 0)
    );
    advance(&mut control, &mut loaded, 30);

    // 已荒废，恢复拨款但 K3 尚未重新分配。新存档必须保留当前断供和待刷新状态。
    apply(&mut control, budget(83, 74));
    let mut restored = save_and_load(&control);
    assert!(building(&restored, 30).abandoned);
    advance(&mut control, &mut restored, 60);
    assert_eq!(building(&restored, 30).recover_days, 6);

    control.step_ticks(6 * TICKS_PER_DAY);
    assert_eq!(building(&control, 30).recover_days, 12);
    let mut recovering = save_and_load(&control);
    advance(&mut control, &mut recovering, 29);
    assert_eq!(building(&recovering, 30).recover_days, 14);
    advance(&mut control, &mut recovering, 1);
    let recovered = building(&recovering, 30);
    assert!(!recovered.abandoned);
    assert_eq!(recovered.building_id, abandoned.building_id);
    assert_eq!(
        (recovered.level, recovered.recover_days, recovered.residents),
        (1, 0, 10)
    );
    advance(&mut control, &mut recovering, 30);
    assert_eq!(building(&recovering, 30).good_days, 3);
}
