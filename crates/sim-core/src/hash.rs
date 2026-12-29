//! 状态哈希（tech-architecture §6.3，D-T-13）。
//!
//! `compute_state_hash()` = 对「规则版本 + 状态」的定宽小端规范编码做 SHA-256。
//! - 最前面写 `ENGINE_RULES_VERSION`；
//! - 覆盖所有影响未来模拟的状态（tick、PRNG 位置、国库、税率、地块、计数器、回放指令序号等）；
//! - 排除展示版本号、保存时间、密钥、配额、`state_seq`、`city_epoch`、`overlay_rev` 这类渲染序号。
//! - P0 存档不带回放流。规则 5 的累计条目数就是 command_seq，不能取读档后的局部日志长度。

use sha2::{Digest, Sha256};

use crate::{save::ENGINE_RULES_VERSION, state, SimState};
use sim_protocol::types::{SimSpeed, TileOccupancy};

/// 计算城市状态哈希（十六进制小写）。
pub fn compute_state_hash(state: &SimState, game_data_hash: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"GECHENG_SIM_STATE_V1");
    hasher.update(ENGINE_RULES_VERSION.to_le_bytes());
    update_str(&mut hasher, game_data_hash);

    // 城市身份与指令流水
    update_str(&mut hasher, &state.city_id);
    hasher.update(state.command_seq.to_le_bytes());
    // 每次分配序号都记一条（包括拒绝）。保留 S6 的第二个 u64。
    hasher.update(state.command_seq.to_le_bytes());

    // 时钟
    hasher.update(state.tick.to_le_bytes());
    hasher.update(state.year.to_le_bytes());
    hasher.update([state.month, state.day, speed_code(state.speed)]);

    // PRNG
    hasher.update(state.rng.seed);
    hasher.update(state.rng.stream.to_le_bytes());
    hasher.update(state.rng.word_pos.to_le_bytes());

    // 财政与调度
    hasher.update(state.treasury_cents.to_le_bytes());
    hasher.update(state.last_month_net_cents.to_le_bytes());
    // 税务累加器余数与月度表（D-T-13「税收累加器余数」；顺序定死见 `docs/ipc-v0.0.1.0.md` §5）：
    // acc_tax_r → acc_tax_c → acc_tax_i → acc_upkeep，月度记录写原五个金额，AI 部分在末尾追加。
    hasher.update(state.acc_tax_r.to_le_bytes());
    hasher.update(state.acc_tax_c.to_le_bytes());
    hasher.update(state.acc_tax_i.to_le_bytes());
    hasher.update(state.acc_upkeep.to_le_bytes());
    hasher.update((state.monthly_records.len() as u32).to_le_bytes());
    for record in &state.monthly_records {
        hasher.update(record.year.to_le_bytes());
        hasher.update([record.month]);
        hasher.update(record.residential_tax_cents.to_le_bytes());
        hasher.update(record.commercial_tax_cents.to_le_bytes());
        hasher.update(record.industrial_tax_cents.to_le_bytes());
        hasher.update(record.road_upkeep_cents.to_le_bytes());
        hasher.update(record.net_cents.to_le_bytes());
    }
    hasher.update([
        state.tax_r,
        state.tax_c,
        state.tax_i,
        state.budget_power,
        state.budget_water,
    ]);
    // 电网重算调度状态会影响下一个 Tick，必须与存档一起进入哈希。
    hasher.update([
        u8::from(state.power_topology_dirty),
        u8::from(state.power_capacity_dirty),
    ]);
    hasher.update(state.built_seq.to_le_bytes());
    // building_order 影响切负荷和 AI 税收排位。条目数与每个 ID/序号均使用定宽小端编码。
    hasher.update(state.building_order.last_seq.to_le_bytes());
    hasher.update((state.building_order.by_id.len() as u64).to_le_bytes());
    for (&building_id, &built_seq) in &state.building_order.by_id {
        hasher.update(building_id.to_le_bytes());
        hasher.update(built_seq.to_le_bytes());
    }
    hasher.update(state.next_entity_id.to_le_bytes());
    hasher.update(state.proposal_seq.to_le_bytes());
    hasher.update(state.last_proposal_tick.to_le_bytes());
    // 未决提案不跨存档，保留规则 5 的零字节。
    hasher.update([state.milestone_mask, 0]);
    // 常住人口与逐栋入住状态影响断电后的复电、需求和税基。
    hasher.update(state.population.to_le_bytes());
    hasher.update((state.resident_by_building.len() as u64).to_le_bytes());
    for (&building_id, &residents) in &state.resident_by_building {
        hasher.update(building_id.to_le_bytes());
        hasher.update(residents.to_le_bytes());
    }

    // 地块（行主序）
    hasher.update((state.tiles.len() as u32).to_le_bytes());
    for tile in &state.tiles {
        hasher.update(tile.index.to_le_bytes());
        hasher.update([
            terrain_code(tile.terrain),
            occupancy_code(tile.occupancy),
            tile.zone.map_or(255, |z| z as u8),
            tile.level,
            u8::from(tile.is_anchor),
            tile.road_mask,
            tile.flags,
            tile.rotation,
        ]);
        match &tile.def_id {
            Some(def_id) => {
                hasher.update([1u8]);
                update_str(&mut hasher, def_id);
            }
            None => hasher.update([0u8]),
        }
        match tile.building_id {
            Some(id) => {
                hasher.update([1u8]);
                hasher.update(id.to_le_bytes());
            }
            None => hasher.update([0u8]),
        }
    }

    // 三类成长计时器（地块段之后追加，`docs/ipc-v0.0.1.0.md` §5）：
    // 条数（u32 LE）+ 按地块 index 升序逐条（index u16 LE、类别 u8、ready_days u16 LE、construct_days u16 LE）。
    hasher.update((state.zone_timers.len() as u32).to_le_bytes());
    for (&index, timer) in &state.zone_timers {
        hasher.update(index.to_le_bytes());
        hasher.update([timer.zone as u8]);
        hasher.update(timer.ready_days.to_le_bytes());
        hasher.update(timer.construct_days.to_le_bytes());
    }

    // 规则 5：水网调度和逐栋连续天数。等级、定义及荒废位已在地块段编码。
    hasher.update([
        u8::from(state.water_topology_dirty),
        u8::from(state.water_capacity_dirty),
    ]);
    for counters in [
        &state.good_days_by_building,
        &state.bad_days_by_building,
        &state.recover_days_by_building,
    ] {
        hasher.update((counters.len() as u64).to_le_bytes());
        for (&id, &days) in counters {
            hasher.update(id.to_le_bytes());
            hasher.update(days.to_le_bytes());
        }
    }

    // 仅在月报和国库无法还原预警时追加标记，其余状态沿用原编码。
    if state.deficit_warning_held {
        hasher.update(b"DEFICIT_HELD_V1");
    }

    // 援助资格由月数和领取位决定。默认状态沿用原编码，其余追加标记和两个定宽字节。
    if state.emergency_aid_months != 0 || state.emergency_aid_claimed {
        hasher.update(b"EMERGENCY_AID_V1");
        hasher.update([
            state.emergency_aid_months,
            u8::from(state.emergency_aid_claimed),
        ]);
    }

    // 默认平地旧城保持规则 5 的字节序列。其余城市同时写入两个带长度的 UTF-8 字符串。
    if !state::is_default_city_name(&state.city_name) || !state::is_default_map_id(&state.map_id) {
        hasher.update(b"CITY_MAP_V1");
        update_str(&mut hasher, &state.city_name);
        update_str(&mut hasher, &state.map_id);
    }

    // AI 税全为零时保持规则 5 旧编码。否则按上文的月报顺序写全列，包括零税月份。
    if state.acc_tax_ai != 0 || state.monthly_records.iter().any(|r| r.ai_tax_cents != 0) {
        hasher.update(b"AI_TAX_V1");
        hasher.update(state.acc_tax_ai.to_le_bytes());
        for record in &state.monthly_records {
            hasher.update(record.ai_tax_cents.to_le_bytes());
        }
    }

    // 旧轨迹没有提案明细，不追加标记、空列表长度或零金额。
    if !state.active_policies.is_empty()
        || !state.ai_proposal_history.is_empty()
        || state.month_one_time_cents != 0
    {
        update_proposals(&mut hasher, state);
    }

    hex_encode(&hasher.finalize())
}

fn update_proposals(hasher: &mut Sha256, state: &SimState) {
    hasher.update(b"PROPOSALS_V1");
    hasher.update(state.month_one_time_cents.to_le_bytes());
    // 按冲突组固定编码，包含过期但尚未在 K2 移除的政策。
    hasher.update((state.active_policies.len() as u64).to_le_bytes());
    for (tag, group) in [
        (0u8, sim_protocol::PolicyGroup::Happiness),
        (1, sim_protocol::PolicyGroup::TaxIncome),
        (2, sim_protocol::PolicyGroup::Employment),
    ] {
        for policy in state.active_policies.iter().filter(|p| p.group == group) {
            hasher.update([tag]);
            hasher.update(policy.value.to_le_bytes());
            hasher.update(policy.start_tick.to_le_bytes());
            hasher.update(policy.expires_at_tick.to_le_bytes());
            hasher.update(policy.proposal_id.to_le_bytes());
        }
    }
    // 历史顺序决定最近使用的模板，保留消费顺序。
    hasher.update((state.ai_proposal_history.len() as u64).to_le_bytes());
    for entry in &state.ai_proposal_history {
        hasher.update(entry.proposal_id.to_le_bytes());
        update_str(hasher, &entry.template_id);
        hasher.update([match entry.result {
            sim_protocol::ProposalResult::A => 0u8,
            sim_protocol::ProposalResult::B => 1,
            sim_protocol::ProposalResult::Shelved => 2,
        }]);
        hasher.update(entry.arrived_tick.to_le_bytes());
        hasher.update(entry.resolved_tick.to_le_bytes());
    }
}

fn update_str(hasher: &mut Sha256, s: &str) {
    hasher.update((s.len() as u32).to_le_bytes());
    hasher.update(s.as_bytes());
}

fn speed_code(speed: SimSpeed) -> u8 {
    match speed {
        SimSpeed::Paused => 0,
        SimSpeed::X1 => 1,
        SimSpeed::X2 => 2,
        SimSpeed::X4 => 3,
    }
}

fn terrain_code(terrain: sim_protocol::types::TerrainKind) -> u8 {
    terrain as u8
}

fn occupancy_code(occupancy: TileOccupancy) -> u8 {
    occupancy as u8
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}
