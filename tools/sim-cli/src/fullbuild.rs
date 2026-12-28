//! §10.5 滨海平原。每期先成长，再用已落成街区的税收支付下一期建设费。

use sim_core::{clock::TICKS_PER_MONTH, coord_to_index, preset_maps::COASTAL_PLAIN, SimEngine};
use sim_protocol::types::{
    BendDirection, SimCommand, TerrainKind, TileCoord, TileOccupancy, TileSnapshot, ZoneKind,
    TILE_FLAG_ABANDONED, TILE_FLAG_STALLED,
};

use crate::CliError;

const CENTER: &str = "ai_compute_center";
const FACTORY: &str = "ai_auto_factory";

fn at(x: i32, y: i32) -> TileCoord {
    TileCoord { x, y }
}

fn tile(city: &SimEngine, x: i32, y: i32) -> &TileSnapshot {
    &city.state().tiles[usize::from(coord_to_index(at(x, y)).unwrap())]
}

fn apply(city: &mut SimEngine, command: SimCommand) -> Result<(), CliError> {
    let (result, _) = city.apply_command(command);
    if !result.ok || !result.rejected_tiles.is_empty() {
        return Err(CliError::Runtime(format!("满建指令失败：{result:?}")));
    }
    Ok(())
}

fn road(city: &mut SimEngine, start: TileCoord, end: TileCoord) -> Result<(), CliError> {
    apply(
        city,
        SimCommand::PlaceRoadPath {
            start,
            end,
            bend: BendDirection::HorizontalFirst,
        },
    )
}

fn place(city: &mut SimEngine, id: &str, anchor: TileCoord) -> Result<(), CliError> {
    apply(
        city,
        SimCommand::PlaceBuilding {
            def_id: id.into(),
            anchor,
            rotation: 0,
        },
    )
}

fn zone(city: &mut SimEngine, zone: ZoneKind, start: TileCoord) -> Result<(), CliError> {
    apply(
        city,
        SimCommand::PlaceZoneRect {
            zone,
            start,
            end: start,
        },
    )
}

fn taxes(city: &mut SimEngine, rate: u8) -> Result<(), CliError> {
    apply(
        city,
        SimCommand::SetTaxRates {
            r: Some(rate),
            c: Some(rate),
            i: Some(rate),
        },
    )
}

fn mature(t: &TileSnapshot) -> bool {
    t.occupancy == TileOccupancy::Building
        && t.level == 3
        && t.flags & (TILE_FLAG_ABANDONED | TILE_FLAG_STALLED) == 0
}

fn unfinished(city: &SimEngine) -> Option<&TileSnapshot> {
    city.state()
        .tiles
        .iter()
        .find(|t| t.zone.is_some() && !mature(t))
}

fn grow(city: &mut SimEngine) -> Result<(), CliError> {
    taxes(city, 0)?;
    for _ in 0..120 {
        city.step_ticks(TICKS_PER_MONTH);
        if unfinished(city).is_none() {
            return Ok(());
        }
    }
    let stalled = unfinished(city);
    let value = stalled.and_then(|t| city.land_value_at(t.index));
    let hud = city.hud_snapshot();
    let demand = (hud.demand_r, hud.demand_c, hud.demand_i);
    let outages = (hud.power_outage, hud.water_outage);
    Err(CliError::Runtime(format!(
        "区划未升至 Lv3：{stalled:?} land={value:?} demand={demand:?} outages={outages:?}"
    )))
}

fn fund(city: &mut SimEngine, yuan: i64) -> Result<(), CliError> {
    taxes(city, 20)?;
    for _ in 0..120 {
        if city.state().treasury_cents >= yuan * 100 {
            return Ok(());
        }
        city.step_ticks(TICKS_PER_MONTH);
    }
    Err(CliError::Runtime(format!("未筹足下一期建设费 ¥{yuan}")))
}

// 每三行共用一条横路，x=20 纵路连通各街区。每侧 13R/5C，西侧避开山地后再加 3R/1C。
// 公园间距至多四格，边缘两排也能拿满 30 地价加成。电站集中在西缘，离住宅至少十格。
fn district(city: &mut SimEngine, row: i32) -> Result<(), CliError> {
    let y = row * 3;
    let west = !(2..7).contains(&row);
    road(city, at(20, y), at(20, y + 2))?;
    road(city, at(21, y + 1), at(45, y + 1))?;
    if west {
        let start = if row == 0 { 2 } else { 13 };
        road(city, at(start, y + 1), at(19, y + 1))?;
    }
    let left = if west { 13 } else { 21 };
    for side in [y, y + 2] {
        for x in left..=45 {
            let point = at(x, side);
            match x {
                20 => {}
                13 | 16 | 19 | 21 | 25 | 29 | 33 | 37 | 41 | 45 => {
                    place(city, "park_small", point)?;
                }
                14 | 22 | 26 | 30 | 34 | 38 => zone(city, ZoneKind::Commercial, point)?,
                _ => zone(city, ZoneKind::Residential, point)?,
            }
        }
    }
    Ok(())
}

// 工业 Lv2 自身也产生污染。沿海每隔六行留一个滨水格，两侧公园抵消部分污染，地价可达 71。
fn waterfront(city: &mut SimEngine) -> Result<(), CliError> {
    for y in 0..63 {
        let coast = (46..64)
            .find(|&x| tile(city, x, y).terrain == TerrainKind::Water)
            .ok_or_else(|| CliError::Runtime(format!("第 {y} 行未找到海岸")))?;
        if y % 3 == 1 {
            let industrial = y % 6 == 1;
            let end = coast - 1 - i32::from(industrial);
            road(city, at(46, y), at(end, y))?;
            if industrial {
                zone(city, ZoneKind::Industrial, at(coast - 1, y))?;
            }
        } else {
            for x in 46..coast {
                place(city, "park_small", at(x, y))?;
            }
        }
    }
    Ok(())
}

fn validate(city: &SimEngine) -> Result<(), CliError> {
    let tiles = &city.state().tiles;
    let mut buildable = 0usize;
    let mut occupied = 0usize;
    let mut zones = [0; 3];
    let mut centers = 0;
    let mut factories = 0;
    for t in tiles {
        if t.terrain != TerrainKind::Plain {
            continue;
        }
        buildable += 1;
        if t.occupancy != TileOccupancy::Empty {
            occupied += 1;
        }
        if let Some(kind) = t.zone {
            if !mature(t) {
                return Err(CliError::Runtime(format!("未满级区划：{t:?}")));
            }
            zones[kind as usize] += 1;
        }
        if t.is_anchor {
            match t.def_id.as_deref() {
                Some(CENTER) => centers += 1,
                Some(FACTORY) => factories += 1,
                _ => {}
            }
        }
    }
    let hud = city.hud_snapshot();
    let percent = (occupied * 100).checked_div(buildable).unwrap_or(0);
    eprintln!("occupied={occupied}/{buildable} ({percent}%) zones_lv3={zones:?}");
    let jobs_ai = hud.jobs_ai;
    eprintln!("centers={centers} factories={factories} jobs_ai={jobs_ai}");
    // 两座中心各 20 岗，两座工厂各 10 岗。仅运转中的建筑计入 HUD。
    if percent < 90
        || zones.contains(&0)
        || (centers, factories, hud.jobs_ai) != (2, 2, 60)
        || hud.power_outage
        || hud.water_outage
        || hud.milestone_mask != 15
    {
        return Err(CliError::Runtime("满建夹具未通过验收".into()));
    }
    Ok(())
}

pub(super) fn generate() -> Result<SimEngine, CliError> {
    let mut seed = [0; 32];
    seed[0] = 1;
    let city = SimEngine::new_with_preset(seed, "fullbuild", "滨海算力都市", COASTAL_PLAIN);
    let mut city = city.map_err(CliError::Runtime)?;
    road(&mut city, at(2, 2), at(2, 23))?;
    let (mut rows, mut plants, mut towers) = (0, 0, 0);
    // 各期累计街区、电站、水塔数量及下一期预留建设费（元）。
    let phases = [
        (2, 1, 2, 130_000),
        (7, 3, 5, 400_000),
        (21, 12, 16, 600_000),
    ];
    for (blocks, power, water, reserve) in phases {
        for n in plants..power {
            place(&mut city, "power_coal_s", at(0, 2 * n))?;
        }
        for n in towers..water {
            place(&mut city, "water_tower_s", at(3, n + 2))?;
        }
        for row in rows..blocks {
            district(&mut city, row)?;
        }
        (rows, plants, towers) = (blocks, power, water);
        grow(&mut city)?;
        fund(&mut city, reserve)?;
    }

    waterfront(&mut city)?;
    grow(&mut city)?;
    if city.state().milestone_mask != 15 {
        return Err(CliError::Runtime("尚未达成 MS4".into()));
    }
    road(&mut city, at(3, 25), at(12, 25))?;
    for (x, id) in [(4, CENTER), (6, CENTER), (8, FACTORY), (10, FACTORY)] {
        place(&mut city, id, at(x, 26))?;
    }
    // 西侧电站与城区间补齐道路和绿带，保留山地及既有设施。
    for y in 0..63 {
        for x in 3..13 {
            let t = tile(&city, x, y);
            if t.terrain == TerrainKind::Plain && t.occupancy == TileOccupancy::Empty {
                if y % 3 == 1 {
                    road(&mut city, at(x, y), at(x, y))?;
                } else {
                    place(&mut city, "park_small", at(x, y))?;
                }
            }
        }
    }
    taxes(&mut city, 9)?;
    city.step_ticks(TICKS_PER_MONTH);
    validate(&city)?;
    Ok(city)
}
