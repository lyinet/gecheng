//! 本地市政顾问（sim-rules §10.3）。按需读取当前地图、上次 K1 环境场和已发布的 K3 供给。

use sim_protocol::{
    AdvisorActionCard, AdvisorActionPatch, AdvisorBudgetPatch, AdvisorDiagnosis, AdvisorHighlight,
    AdvisorHighlightKind, AdvisorMode, AdvisorQueryKind, AdvisorRuleHit, AdvisorTaxPatch,
    ConditionAlertKind, MonthRecord, TerrainKind, TileCoord, TileOccupancy, TileSnapshot, ZoneKind,
    TILE_FLAG_NO_POWER, TILE_FLAG_NO_WATER,
};

use crate::{
    command::{AUTO_FACTORY_DEF_ID, COMPUTE_CENTER_DEF_ID, MS2_MASK},
    demand, growth, map, network,
    state::MAX_TAX_RATE,
    SimEngine, SimState, DEFAULT_TAX_RATE,
};

const MAX_HITS: usize = 3;
const CENTER_POWER: u32 = 450;

/// D-T-40。本地和模型输出共用，坐标按左上角展开。先检查边界再做加法，避免极值溢出。
pub fn validate_advisor_highlight(tiles: &[TileSnapshot], highlight: &AdvisorHighlight) -> bool {
    let AdvisorHighlight {
        x,
        y,
        width,
        height,
        ..
    } = *highlight;
    if !matches!((width, height), (1, 1) | (2, 2))
        || x < 0
        || y < 0
        || x > i32::from(map::WIDTH) - i32::from(width)
        || y > i32::from(map::HEIGHT) - i32::from(height)
    {
        return false;
    }
    footprint(highlight).all(|index| {
        tiles.get(usize::from(index)).is_some_and(|tile| {
            highlight.kind == AdvisorHighlightKind::Alert
                || (tile.terrain == TerrainKind::Plain
                    && tile.occupancy == TileOccupancy::Empty
                    && tile.zone.is_none()
                    && tile.building_id.is_none())
        })
    })
}

/// 只用于边界已通过校验的高亮。
fn footprint(highlight: &AdvisorHighlight) -> impl Iterator<Item = u16> + '_ {
    let anchor = highlight.y as u16 * map::WIDTH + highlight.x as u16;
    (0..u16::from(highlight.height)).flat_map(move |dy| {
        (0..u16::from(highlight.width)).map(move |dx| anchor + dy * map::WIDTH + dx)
    })
}

fn highlight_card(highlight: AdvisorHighlight) -> AdvisorActionCard {
    let label = match highlight.kind {
        AdvisorHighlightKind::Recommendation => "查看推荐位置",
        AdvisorHighlightKind::Alert => "定位告警热点",
    };
    AdvisorActionCard {
        label: label.into(),
        patch: AdvisorActionPatch::HighlightTile { highlight },
    }
}

fn alert(city: &SimEngine, index: u16, label: &str) -> Option<AdvisorActionCard> {
    let tiles = &city.state().tiles;
    let tile = tiles.get(usize::from(index))?;
    let [width, height] =
        network::tile_definition(tile, city.game_data()).map_or([1, 1], |def| def.footprint);
    let TileCoord { x, y } = map::index_to_coord(index);
    let highlight = AdvisorHighlight {
        x,
        y,
        width,
        height,
        kind: AdvisorHighlightKind::Alert,
        label: label.into(),
    };
    validate_advisor_highlight(tiles, &highlight).then(|| highlight_card(highlight))
}

/// 公园优先靠近地价最低的住宅格。其他选址优先临路，算力中心还看相邻分量余量。
/// 这些是排序偏好，唯一的硬性选址条件是 D-T-40。并列取最小锚点。
fn recommend(
    city: &SimEngine,
    label: &str,
    size: u8,
    near: Option<u16>,
) -> Option<AdvisorActionCard> {
    let tiles = &city.state().tiles;
    let mut highlight = AdvisorHighlight {
        x: 0,
        y: 0,
        width: size,
        height: size,
        kind: AdvisorHighlightKind::Recommendation,
        label: label.into(),
    };
    let near = near.map(map::index_to_coord);
    let mut best = None;
    for tile in tiles {
        let coord = map::index_to_coord(tile.index);
        highlight.x = coord.x;
        highlight.y = coord.y;
        if !validate_advisor_highlight(tiles, &highlight) {
            continue;
        }
        let distance = near.map_or(0, |home| {
            coord.x.abs_diff(home.x) + coord.y.abs_diff(home.y)
        });
        let road = footprint(&highlight).any(|i| growth::has_adjacent_road(tiles, i));
        let power = size == 2
            && footprint(&highlight).any(|i| {
                map::cardinal(map::index_to_coord(i))
                    .into_iter()
                    .filter_map(map::coord_to_index)
                    .filter_map(|n| city.published_power_grid().component_for_tile(n))
                    .any(|(_, c)| c.supply.saturating_sub(c.demand) >= CENTER_POWER)
            });
        let key = (distance, !power, !road, tile.index);
        if best.is_none_or(|old| key < old) {
            best = Some(key);
        }
    }
    let (_, _, _, anchor) = best?;
    let coord = map::index_to_coord(anchor);
    highlight.x = coord.x;
    highlight.y = coord.y;
    Some(highlight_card(highlight))
}

/// 行主序扫描，热点保留最小锚点。多格建筑只处理一次。
#[derive(Default)]
struct Hotspots {
    power_shortage: Option<u16>,
    power_disconnected: Option<u16>,
    water_shortage: Option<u16>,
    water_disconnected: Option<u16>,
    factory: Option<u16>,
    centers: usize,
    park_target: Option<u16>,
    roadless_zone: Option<u16>,
}

impl Hotspots {
    fn collect(city: &SimEngine) -> Self {
        let tiles = &city.state().tiles;
        let mut sites = Self::default();
        let check_water = !city.game_data().e3_enabled();
        let mut value_sum = 0u32;
        let mut homes = 0u32;
        let mut cheapest = None;
        for tile in tiles {
            let index = tile.index;
            if tile.zone.is_some()
                && sites.roadless_zone.is_none()
                && !growth::has_adjacent_road(tiles, index)
            {
                sites.roadless_zone = Some(index);
            }
            // 落成住宅保留原住宅区划，逐格只计一次，也包括尚未开工的住宅区。
            if tile.zone == Some(ZoneKind::Residential) {
                if let Some(value) = city.land_value_at(index) {
                    homes += 1;
                    value_sum += u32::from(value);
                    if cheapest.is_none_or(|old| (value, index) < old) {
                        cheapest = Some((value, index));
                    }
                }
            }
            if !tile.is_anchor || tile.occupancy != TileOccupancy::Building {
                continue;
            }
            // 先筛选已断供建筑，再由检查器区分容量不足和孤岛。有源但拨款为零
            // 仍属容量不足。未邻路的耗水建筑没有分量，检查器返回 None。
            let flags = city.published_flags(tile);
            if flags & (TILE_FLAG_NO_POWER | TILE_FLAG_NO_WATER) != 0 {
                let inspection = city.inspect_tile(index).expect("地图内的建筑锚点");
                if flags & TILE_FLAG_NO_POWER != 0 {
                    if inspection.power.is_none_or(|p| p.is_island_outage) {
                        sites.power_disconnected.get_or_insert(index);
                    } else {
                        sites.power_shortage.get_or_insert(index);
                    }
                }
                if flags & TILE_FLAG_NO_WATER != 0 && check_water {
                    if inspection.water.is_none_or(|w| w.is_island_outage) {
                        sites.water_disconnected.get_or_insert(index);
                    } else {
                        sites.water_shortage.get_or_insert(index);
                    }
                }
            }
            match tile.def_id.as_deref() {
                Some(COMPUTE_CENTER_DEF_ID) => sites.centers += 1,
                Some(AUTO_FACTORY_DEF_ID) if sites.factory.is_none() => {
                    let (Some(id), Some(def)) = (
                        tile.building_id,
                        network::tile_definition(tile, city.game_data()),
                    ) else {
                        continue;
                    };
                    let (_, _, operating) = city.building_operation(tile, id, def);
                    if operating {
                        sites.factory = Some(index);
                    }
                }
                _ => {}
            }
        }
        if homes > 0 && value_sum < 30 * homes {
            sites.park_target = cheapest.map(|(_, index)| index);
        }
        sites
    }
}

fn upkeep_exceeds_tax(month: &MonthRecord) -> bool {
    let tax = i128::from(month.residential_tax_cents)
        + i128::from(month.commercial_tax_cents)
        + i128::from(month.industrial_tax_cents)
        + i128::from(month.ai_tax_cents);
    i128::from(month.road_upkeep_cents) > tax
}

fn raise_taxes(state: &SimState) -> AdvisorTaxPatch {
    let raise = |rate: u8| (rate < MAX_TAX_RATE).then(|| (rate + 2).min(MAX_TAX_RATE));
    AdvisorTaxPatch {
        residential: raise(state.tax_r),
        commercial: raise(state.tax_c),
        industrial: raise(state.tax_i),
    }
}

/// 70 和 80 是绝对目标值，已在目标值的单项省略。
fn budget_target(state: &SimState, target: u8) -> AdvisorBudgetPatch {
    AdvisorBudgetPatch {
        power: (state.budget_power != target).then_some(target),
        water: (state.budget_water != target).then_some(target),
    }
}

/// 钳位后没有变化的字段和空补丁都省略。即使整张卡都省略，仍保留诊断结论。
fn finances(taxes: AdvisorTaxPatch, budget: AdvisorBudgetPatch) -> Option<AdvisorActionCard> {
    let taxes = (taxes != AdvisorTaxPatch::default()).then_some(taxes);
    let budget = (budget != AdvisorBudgetPatch::default()).then_some(budget);
    let label = match (taxes, budget) {
        (Some(_), Some(_)) => "调整税率和拨款",
        (Some(_), None) => "调整税率",
        (None, Some(_)) => "调整拨款",
        (None, None) => return None,
    };
    Some(AdvisorActionCard {
        label: label.into(),
        patch: AdvisorActionPatch::AdjustFinances { taxes, budget },
    })
}

fn hit(rule: u8, summary: &str, detail: &str, action: Option<AdvisorActionCard>) -> AdvisorRuleHit {
    AdvisorRuleHit {
        rule_id: format!("A{rule:02}"),
        summary: summary.into(),
        detail: detail.into(),
        action,
    }
}

impl SimEngine {
    /// 三个快捷问题共用 §10.3 的固定优先级。只给出目标值，不登记、执行或保存草案。
    pub fn diagnose_advisor(&self, query: AdvisorQueryKind) -> AdvisorDiagnosis {
        use ConditionAlertKind::{Abandoned, HighUnemployment, ResidentialPollution};

        let state = self.state();
        let deficit = self.consecutive_deficit_month();
        let alerts = self.condition_alerts();
        let target = |kind| alerts.iter().find(|a| a.kind == kind)?.target_index;
        let sites = Hotspots::collect(self);
        let counts = self.city_counts();
        let labor = demand::labor_force(counts.population);
        let demands = demand::demands(
            &counts,
            i64::from(state.tax_r),
            i64::from(state.tax_c),
            i64::from(state.tax_i),
        );
        let power = self.published_power_grid();
        let reserve = power.total_supply.saturating_sub(power.total_demand);

        // 推荐选址失败时由 ? 跳过该条，只有实际输出的结论占用名额。
        let check = |rule: u8| -> Option<AdvisorRuleHit> {
            let (summary, detail, action) = match rule {
                1 if self.is_bankrupt() => (
                    "已破产，先止血",
                    "国库已用尽。建议将水电拨款调至 70%，各项税率上调 2 个百分点，最高 20%。",
                    finances(raise_taxes(state), budget_target(state, 70)),
                ),
                2 if deficit.is_some_and(upkeep_exceeds_tax) => (
                    "维护费过高",
                    "连续两个月亏损，上月维护费超过税收。建议将水电拨款调至 80%，留意供给变化。",
                    finances(AdvisorTaxPatch::default(), budget_target(state, 80)),
                ),
                3 if deficit.is_some()
                    && [state.tax_r, state.tax_c, state.tax_i]
                        .iter()
                        .all(|&t| t <= 7) =>
                {
                    (
                        "税率偏低",
                        "连续两个月亏损，三项税率均不超过 7%。建议各上调 2 个百分点。",
                        finances(raise_taxes(state), AdvisorBudgetPatch::default()),
                    )
                }
                4 => (
                    "电力不够",
                    "该建筑所在电网容量不足。可提高电力拨款或增建电站。",
                    Some(alert(self, sites.power_shortage?, "缺电建筑")?),
                ),
                5 => (
                    "电网断开",
                    "该建筑未连到电源。可用道路或高压线接通电网。",
                    Some(alert(self, sites.power_disconnected?, "电网断开处")?),
                ),
                6 => (
                    "水量不够",
                    "该建筑所在水网容量不足。可提高供水拨款或增建水塔。",
                    Some(alert(self, sites.water_shortage?, "缺水建筑")?),
                ),
                7 => (
                    "没接上路网",
                    "该建筑未接入有水源的道路。请检查邻路和水塔之间的连接。",
                    Some(alert(self, sites.water_disconnected?, "水网断开处")?),
                ),
                8 if alerts.iter().any(|a| a.kind == HighUnemployment) => (
                    "岗位不够",
                    "全市出现高失业预警。可增划商业区，增加就业机会。",
                    Some(recommend(self, "商业区选址", 1, None)?),
                ),
                9 if demand::displaced_jobs(&counts) > 0
                    && demand::unemployment_bp(&counts) > 1_000 =>
                {
                    (
                        "AI 工厂挤占就业",
                        "自动化工厂已替代部分工业岗位，失业率超过 10%。建议补充其他岗位。",
                        Some(alert(self, sites.factory?, "AI 自动化工厂")?),
                    )
                }
                10 if labor > 0 && 5 * demand::effective_jobs(&counts) > 6 * labor => (
                    "缺劳动力",
                    "有效岗位超过劳动力的 120%。建议增划住宅区吸引居民。",
                    Some(recommend(self, "住宅区选址", 1, None)?),
                ),
                11 => (
                    "住宅污染重",
                    "住宅出现重污染预警。请检查附近的电站和工业污染源。",
                    Some(alert(self, target(ResidentialPollution)?, "住宅污染热点")?),
                ),
                12 => (
                    "地价低、难升级",
                    "住宅平均地价低于 30。可在低地价住宅附近增建街心公园。",
                    Some(recommend(
                        self,
                        "街心公园选址",
                        1,
                        Some(sites.park_target?),
                    )?),
                ),
                13 => (
                    "存在荒废",
                    "检查荒废建筑的道路、水电、满意度和对应区划需求，帮助建筑复苏。",
                    Some(alert(self, target(Abandoned)?, "荒废建筑")?),
                ),
                14 => (
                    "区划没连路",
                    "请在区划的上、右、下、左任一侧接通道路。",
                    Some(alert(self, sites.roadless_zone?, "未临路区划")?),
                ),
                15 if state.tax_r >= 13 && demands.r < 0 => (
                    "住宅税太高",
                    "住宅需求为负。建议将住宅税率调回 9%。",
                    finances(
                        AdvisorTaxPatch {
                            residential: Some(DEFAULT_TAX_RATE),
                            ..Default::default()
                        },
                        AdvisorBudgetPatch::default(),
                    ),
                ),
                16 if demands.c < -20 => (
                    "商业需求低",
                    "商业需求低于 -20。可将商业税率下调 2 个百分点，最低 0%。",
                    finances(
                        AdvisorTaxPatch {
                            commercial: (state.tax_c > 0).then_some(state.tax_c.saturating_sub(2)),
                            ..Default::default()
                        },
                        AdvisorBudgetPatch::default(),
                    ),
                ),
                17 if demands.i < -20 => (
                    "工业需求低",
                    "工业需求低于 -20。可将工业税率下调 2 个百分点，最低 0%。",
                    finances(
                        AdvisorTaxPatch {
                            industrial: (state.tax_i > 0).then_some(state.tax_i.saturating_sub(2)),
                            ..Default::default()
                        },
                        AdvisorBudgetPatch::default(),
                    ),
                ),
                18 if state.milestone_mask & MS2_MASK != 0
                    && sites.centers == 0
                    && reserve >= CENTER_POWER =>
                {
                    (
                        "可以上算力中心",
                        "已解锁算力中心，全城电力余量至少 450。建造前请确认选址的水电接入。",
                        Some(recommend(self, "算力中心选址", 2, None)?),
                    )
                }
                19 if sites.centers >= 3 => (
                    "第 3 座起附加税只有 50%",
                    "现有算力中心已达三座。继续扩建时，请按减半的附加税估算收益。",
                    None,
                ),
                _ => return None,
            };
            Some(hit(rule, summary, detail, action))
        };
        let mut items: Vec<_> = (1..=19).filter_map(check).take(MAX_HITS).collect();
        if items.is_empty() {
            let action = recommend(self, "扩建选址", 1, None);
            let detail = if action.is_some() {
                "可结合区划需求，在推荐空地规划扩建。"
            } else {
                "暂无可建空平地，可先优化现有布局。"
            };
            items.push(hit(20, "城市运转良好", detail, action));
        }
        AdvisorDiagnosis {
            mode: AdvisorMode::LocalRules,
            query,
            summary: items
                .iter()
                .map(|item| item.summary.as_str())
                .collect::<Vec<_>>()
                .join("。"),
            items,
            state_tick: state.tick,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x: i32, y: i32, size: u8) -> AdvisorHighlight {
        AdvisorHighlight {
            x,
            y,
            width: size,
            height: size,
            kind: AdvisorHighlightKind::Recommendation,
            label: "测试选址".into(),
        }
    }

    #[test]
    fn both_highlight_kinds_reject_invalid_origins_and_footprints() {
        let tiles = map::empty_map();
        for kind in [
            AdvisorHighlightKind::Recommendation,
            AdvisorHighlightKind::Alert,
        ] {
            for (x, y, size, valid) in [
                (0, 0, 1, true),
                (63, 63, 1, true),
                (62, 62, 2, true),
                (63, 62, 2, false),
                (62, 63, 2, false),
                (-1, 0, 1, false),
                (0, -1, 1, false),
                (64, 0, 1, false),
                (0, 64, 1, false),
                (i32::MAX, i32::MIN, 2, false),
                (0, 0, 0, false),
                (0, 0, 3, false),
            ] {
                let h = AdvisorHighlight {
                    kind,
                    ..square(x, y, size)
                };
                assert_eq!(validate_advisor_highlight(&tiles, &h), valid, "{h:?}");
            }
            let h = AdvisorHighlight {
                kind,
                height: 2,
                ..square(1, 1, 1)
            };
            assert!(!validate_advisor_highlight(&tiles, &h));
        }
    }

    #[test]
    fn every_recommended_tile_must_be_empty_and_plain_but_alerts_can_target_buildings() {
        let mut tiles = map::empty_map();
        for (size, cells) in [(1, &[0u16][..]), (2, &[0, 1, 64, 65][..])] {
            let h = square(0, 0, size);
            let alert = AdvisorHighlight {
                kind: AdvisorHighlightKind::Alert,
                ..h.clone()
            };
            for &index in cells {
                let pos = usize::from(index);
                assert!(validate_advisor_highlight(&tiles, &h));
                for terrain in [TerrainKind::Water, TerrainKind::Mountain] {
                    tiles[pos].terrain = terrain;
                    assert!(!validate_advisor_highlight(&tiles, &h));
                }
                tiles[pos].terrain = TerrainKind::Plain;
                for occupancy in [
                    TileOccupancy::Road,
                    TileOccupancy::PowerLine,
                    TileOccupancy::Zone,
                    TileOccupancy::Building,
                ] {
                    tiles[pos].occupancy = occupancy;
                    assert!(!validate_advisor_highlight(&tiles, &h));
                    assert!(validate_advisor_highlight(&tiles, &alert));
                }
                tiles[pos] = map::empty_tile(index);
                tiles[pos].zone = Some(ZoneKind::Residential);
                assert!(!validate_advisor_highlight(&tiles, &h));
                tiles[pos].zone = None;
                tiles[pos].building_id = Some(1);
                assert!(!validate_advisor_highlight(&tiles, &h));
                tiles[pos] = map::empty_tile(index);
            }
        }
    }
}
