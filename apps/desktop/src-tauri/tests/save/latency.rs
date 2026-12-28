//! §9.6：计时覆盖整次磁盘操作，包含覆盖保存的旧档读取、临时档校验和刷盘。

use std::time::{Duration, Instant};

use sim_core::{clock::TICKS_PER_MONTH, coord_to_index, SimEngine};
use sim_protocol::{
    BendDirection::{HorizontalFirst, VerticalFirst},
    SimCommand, TerrainKind, TileCoord,
    ZoneKind::{Commercial, Industrial, Residential},
};

use super::{metadata, SaveRepository, TestDir, DEFAULT_SLOT};

fn apply(city: &mut SimEngine, cmd: SimCommand) {
    let (result, _) = city.apply_command(cmd);
    assert!(result.ok && result.rejected_tiles.is_empty(), "{result:?}");
}

fn opening_standard() -> SimEngine {
    let mut seed = [0; 32];
    seed[..8].copy_from_slice(&1_u64.to_le_bytes());
    let mut city = SimEngine::new_from_seed(seed).unwrap();
    let script: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../tools/sim-cli/scripts/opening_standard.json"
    ))
    .unwrap();
    for entry in script["commands"].as_array().unwrap() {
        city.step_ticks(entry["tick"].as_u64().unwrap() - city.state().tick);
        apply(
            &mut city,
            serde_json::from_value(entry["command"].clone()).unwrap(),
        );
    }
    city.step_ticks(60 * TICKS_PER_MONTH - city.state().tick);
    city
}

fn expand_waterfront(base: &SimEngine) -> SimEngine {
    let at = |x, y| TileCoord { x, y };
    // 与内核续跑夹具相同，仅预置一格水体，抵消工业升级后的部分污染扣分。
    let mut state = base.state().clone();
    state.tiles[usize::from(coord_to_index(at(39, 30)).unwrap())].terrain = TerrainKind::Water;
    let mut city = SimEngine::from_state(state).unwrap();
    for cmd in [
        SimCommand::PlaceRoadPath {
            start: at(50, 21),
            end: at(10, 32),
            bend: VerticalFirst,
        },
        SimCommand::PlaceRoadPath {
            start: at(51, 32),
            end: at(55, 32),
            bend: HorizontalFirst,
        },
        SimCommand::SetTaxRates {
            r: Some(4),
            c: Some(4),
            i: Some(4),
        },
    ] {
        apply(&mut city, cmd);
    }
    // 双公园之间的地块与外围地块地价不同，两处工业的区别在于是否临水。
    for x in [12, 14, 25, 27, 38, 40, 46, 48] {
        apply(
            &mut city,
            SimCommand::PlaceBuilding {
                def_id: "park_small".into(),
                anchor: at(x, 31),
                rotation: 0,
            },
        );
    }
    for (zone, x) in [
        (Residential, 13),
        (Residential, 16),
        (Commercial, 26),
        (Commercial, 29),
        (Industrial, 39),
        (Industrial, 47),
    ] {
        apply(
            &mut city,
            SimCommand::PlaceZoneRect {
                zone,
                start: at(x, 31),
                end: at(x, 31),
            },
        );
    }
    city.step_ticks(4 * TICKS_PER_MONTH);
    city
}

fn assert_midgame(city: &SimEngine) {
    let mut levels = [[0_usize; 3]; 3];
    for tile in &city.state().tiles {
        if let (true, Some(_), Some(zone)) = (tile.is_anchor, tile.building_id, tile.zone) {
            levels[zone as usize][usize::from(tile.level - 1)] += 1;
        }
    }
    let count = levels.iter().flatten().sum::<usize>();
    let hud = city.hud_snapshot();
    println!(
        "tick={} RCI={count} Lv1/2/3 R={:?} C={:?} I={:?} population={} months={} happiness={:?}",
        hud.tick,
        levels[0],
        levels[1],
        levels[2],
        hud.population,
        hud.monthly_records.len(),
        hud.happiness_avg
    );
    assert!(count >= 120 && levels.iter().flatten().all(|&n| n > 0));
    assert!(hud.population >= 800 && hud.happiness_avg.is_some_and(|score| score > 0));
    assert_eq!(hud.monthly_records.len(), 12);
    assert_ne!(hud.last_month_net_cents, 0);
    assert!(hud.power_demand > 0 && hud.water_demand > 0 && !hud.power_outage && !hud.water_outage);
    assert!(city.pollution_overlay().iter().any(|&p| p > 0));
}

fn report(operation: &str, samples: &mut [Duration]) -> Duration {
    samples.sort_unstable();
    // 最近秩，使用未舍入的 Duration 判定门限。
    let percentile = |p: usize| samples[(samples.len() * p).div_ceil(100) - 1];
    let ms = |p| percentile(p).as_secs_f64() * 1000.0;
    println!(
        "{operation} n={} p50={:.3} p95={:.3} max={:.3} ms",
        samples.len(),
        ms(50),
        ms(95),
        ms(100)
    );
    percentile(95)
}

fn measure(name: &str, city: &SimEngine) {
    const WARMUP: usize = 3;
    const SAMPLES: usize = 50;
    let dir = TestDir::new(name);
    let mut repo = dir.repo();
    let meta = metadata();
    let expected = city.compute_state_hash();
    let mut saves = Vec::with_capacity(SAMPLES);
    let mut loads = Vec::with_capacity(SAMPLES);
    for i in 0..WARMUP + SAMPLES {
        let start = Instant::now();
        let receipt = repo.save(DEFAULT_SLOT, city, &meta).unwrap();
        let saved = start.elapsed();
        let start = Instant::now();
        let loaded = repo.load(DEFAULT_SLOT).unwrap();
        let elapsed = start.elapsed();
        assert_eq!(receipt.header.revision, i as u64 + 1);
        assert_eq!(loaded.header, receipt.header);
        assert_eq!(loaded.engine.compute_state_hash(), expected);
        if i >= WARMUP {
            saves.push(saved);
            loads.push(elapsed);
        }
    }
    dir.assert_only_slot();
    let limit = Duration::from_millis(if cfg!(debug_assertions) { 1000 } else { 30 });
    println!(
        "{name} tick={} warmup={WARMUP} p95 limit={limit:?}",
        city.state().tick
    );
    let save = report("save", &mut saves);
    let load = report("load", &mut loads);
    assert!(
        save < limit && load < limit,
        "{name} save={save:?} load={load:?} p95 limit={limit:?}"
    );
}

#[test]
fn save_latency_midgame() {
    let base = opening_standard();
    // 正式门禁额外保留 D-T-46 的原始第 60 月场景，避免 debug 重复跑两轮计时。
    if !cfg!(debug_assertions) {
        measure("opening-standard-60", &base);
    }
    let city = expand_waterfront(&base);
    assert_midgame(&city);
    measure("waterfront-64", &city);
}
