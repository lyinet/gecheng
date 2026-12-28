//! P0-11 切片 1：高压线、电站的放置、拆除与回放。
use sim_core::{coord_to_index, map, SimEngine, SimState, INITIAL_TREASURY_CENTS};
use sim_protocol::types::{
    BendDirection::{self, HorizontalFirst, VerticalFirst},
    CommandErrorCode, CommandResult, RejectedTile, ReplayEntry, SimCommand, TerrainKind, TileCoord,
    TileOccupancy,
    TileRejectReason::{self, InvalidTerrain, Occupied, OutOfBounds},
    TileSnapshot, ZoneKind, MAX_SAFE_INT, ROAD_MASK_E, ROAD_MASK_N, ROAD_MASK_S, ROAD_MASK_W,
};

const SEED: [u8; 32] = [42; 32];
const CITY: &str = "power-placement";

fn fresh() -> SimEngine {
    SimEngine::new_with_seed(SEED, CITY).unwrap()
}

fn setup(edit: impl FnOnce(&mut SimState)) -> SimEngine {
    let mut state = fresh().state().clone();
    edit(&mut state);
    SimEngine::from_state(state).unwrap()
}

fn at(x: i32, y: i32) -> TileCoord {
    TileCoord { x, y }
}

fn line(start: TileCoord, end: TileCoord, bend: BendDirection) -> SimCommand {
    SimCommand::PlacePowerLinePath { start, end, bend }
}

fn plant(anchor: TileCoord, rotation: u8) -> SimCommand {
    SimCommand::PlaceBuilding {
        def_id: "power_coal_s".into(),
        anchor,
        rotation,
    }
}

fn road(start: TileCoord, end: TileCoord) -> SimCommand {
    SimCommand::PlaceRoadPath {
        start,
        end,
        bend: HorizontalFirst,
    }
}

fn zone(start: TileCoord) -> SimCommand {
    SimCommand::PlaceZoneRect {
        zone: ZoneKind::Residential,
        start,
        end: start,
    }
}

fn bulldoze(start: TileCoord, end: TileCoord) -> SimCommand {
    SimCommand::BulldozeRect { start, end }
}

fn assert_dirty_masks(engine: &SimEngine, dirty: &[TileSnapshot], expected: &[(u16, u8)]) {
    assert_eq!(dirty.len(), expected.len());
    for (tile, &(idx, mask)) in dirty.iter().zip(expected) {
        assert_eq!(tile.index, idx);
        assert_eq!(tile.road_mask, mask, "地块 {idx}");
        assert_eq!(tile, &engine.state().tiles[idx as usize]);
    }
}

fn issue(coord: TileCoord, reason: TileRejectReason) -> RejectedTile {
    RejectedTile {
        index: coord_to_index(coord),
        coord,
        reason,
    }
}

/// 拒绝和全跳过都必须只追加一条流水，完整状态（含计数器）除此之外零改动。
fn unchanged(engine: &mut SimEngine, command: SimCommand) -> CommandResult {
    let mut expected = engine.state().clone();
    expected.command_seq += 1;
    expected.replay_log.push(ReplayEntry {
        tick: expected.tick,
        command_seq: expected.command_seq,
        command: command.clone(),
    });
    let seq = engine.state_seq();
    let (result, dirty) = engine.apply_command(command);
    assert_eq!(engine.state(), &expected);
    assert_eq!(engine.state_seq(), seq);
    assert_eq!(result.state_seq, seq);
    assert_eq!(result.total_cost_cents, 0);
    assert_eq!(result.ok, result.error.is_none());
    assert!(result.accepted_tiles.is_empty() && dirty.is_empty());
    result
}

#[test]
fn single_line_tile_can_spend_the_last_cent_and_repeat_is_a_noop() {
    let mut engine = setup(|s| s.treasury_cents = 5_000);
    let cmd = line(at(0, 0), at(0, 0), HorizontalFirst);
    let (r, dirty) = engine.apply_command(cmd.clone());
    assert!(r.ok);
    assert_eq!(r.accepted_tiles, [0]);
    assert_eq!(r.total_cost_cents, 5_000);
    assert_eq!(engine.state().treasury_cents, 0);
    assert_eq!(dirty.len(), 1);
    assert_eq!(dirty[0].occupancy, TileOccupancy::PowerLine);
    let skipped = unchanged(&mut engine, cmd);
    assert!(skipped.ok);
    assert_eq!(skipped.rejected_tiles, [issue(at(0, 0), Occupied)]);
}

#[test]
fn lines_are_row_major_and_charge_each_tile_once() {
    for (end, bend, expected) in [
        (at(1, 3), HorizontalFirst, vec![193, 194, 195]),
        (at(1, 1), HorizontalFirst, vec![65, 129, 193, 194, 195]),
        (at(1, 1), VerticalFirst, vec![65, 66, 67, 131, 195]),
    ] {
        let mut engine = fresh();
        let (r, dirty) = engine.apply_command(line(at(3, 3), end, bend));
        assert!(r.ok && r.rejected_tiles.is_empty());
        assert_eq!(r.accepted_tiles, expected);
        assert_eq!(r.total_cost_cents, 5_000 * expected.len() as i64);
        assert_eq!(
            engine.state().treasury_cents,
            INITIAL_TREASURY_CENTS - r.total_cost_cents
        );
        assert_eq!(engine.state().built_seq, expected.len() as u64);
        assert_eq!(r.state_seq, 1);
        assert_eq!(dirty.len(), expected.len());
        for (tile, index) in dirty.iter().zip(expected) {
            assert_eq!(tile, &engine.state().tiles[index as usize]);
            assert_eq!(tile.occupancy, TileOccupancy::PowerLine);
            assert_eq!(tile.def_id.as_deref(), Some("power_line"));
            assert_eq!(tile.level, 1);
            assert!(tile.is_anchor);
            assert_eq!(tile.road_mask, 0);
        }
    }
}

#[test]
fn line_skips_conflicts_and_leaves_neighboring_road_masks_alone() {
    let mut engine = setup(|s| {
        s.tiles[3].terrain = TerrainKind::Water;
        s.tiles[4].terrain = TerrainKind::Mountain;
    });
    for cmd in [
        road(at(0, 0), at(0, 1)),
        zone(at(2, 0)),
        line(at(5, 0), at(5, 0), VerticalFirst),
        plant(at(6, 0), 0),
    ] {
        assert!(engine.apply_command(cmd).0.ok);
    }
    let before = engine.state().treasury_cents;
    let cmd = line(at(9, 0), at(-1, 0), HorizontalFirst);
    let (r, dirty) = engine.apply_command(cmd.clone());
    assert!(r.ok);
    assert_eq!(r.accepted_tiles, [1, 8, 9]);
    assert_eq!(
        r.rejected_tiles,
        [
            issue(at(-1, 0), OutOfBounds),
            issue(at(0, 0), Occupied),
            issue(at(2, 0), Occupied),
            issue(at(3, 0), InvalidTerrain),
            issue(at(4, 0), InvalidTerrain),
            issue(at(5, 0), Occupied),
            issue(at(6, 0), Occupied),
            issue(at(7, 0), Occupied),
        ]
    );
    assert_eq!(r.total_cost_cents, 15_000);
    assert_eq!(engine.state().treasury_cents, before - 15_000);
    assert_eq!(engine.state().tiles[0].road_mask, ROAD_MASK_S);
    assert_eq!(dirty.iter().map(|t| t.index).collect::<Vec<_>>(), [1, 8, 9]);
    let skipped = unchanged(&mut engine, cmd);
    assert!(skipped.ok);
    assert_eq!(skipped.rejected_tiles.len(), 11);
}

#[test]
fn line_batch_limit_and_extreme_coordinates_are_checked_before_writes() {
    let mut engine = fresh();
    let cmd = line(at(0, 0), at(4095, 1), VerticalFirst);
    assert_eq!(
        unchanged(&mut engine, cmd).error,
        Some(CommandErrorCode::TooManyTiles {
            count: 4097,
            max: 4096
        })
    );
    let cmd = line(at(0, i32::MAX - 1), at(0, i32::MAX), HorizontalFirst);
    let skipped = unchanged(&mut engine, cmd);
    assert!(skipped.ok);
    assert_eq!(skipped.rejected_tiles.len(), 2);
    let (r, _) = engine.apply_command(line(at(-4095, 0), at(0, 0), HorizontalFirst));
    assert_eq!(r.accepted_tiles, [0]);
    assert_eq!(r.rejected_tiles.len(), 4095);
    assert_eq!(r.total_cost_cents, 5_000);
}

#[test]
fn plants_share_one_id_and_one_sequence_per_footprint_for_all_rotations() {
    let mut engine = fresh();
    for rotation in 0..=3 {
        let anchor = at(2 * i32::from(rotation), 2);
        let first = coord_to_index(anchor).unwrap();
        let (r, dirty) = engine.apply_command(plant(anchor, rotation));
        assert!(r.ok && r.rejected_tiles.is_empty());
        assert_eq!(r.accepted_tiles, [first, first + 1, first + 64, first + 65]);
        assert_eq!(dirty.len(), 4);
        assert_eq!(r.total_cost_cents, 800_000);
        let n = u64::from(rotation) + 1;
        let id = map::COUNT as u64 + n;
        assert_eq!(engine.state().next_entity_id, id + 1);
        assert_eq!(engine.state().built_seq, n);
        assert_eq!(
            engine.state().treasury_cents,
            INITIAL_TREASURY_CENTS - 800_000 * n as i64
        );
        for (tile, idx) in dirty.iter().zip(r.accepted_tiles) {
            assert_eq!(tile, &engine.state().tiles[idx as usize]);
            assert_eq!(tile.occupancy, TileOccupancy::Building);
            assert_eq!(tile.def_id.as_deref(), Some("power_coal_s"));
            assert_eq!(tile.level, 1);
            assert_eq!(tile.building_id, Some(id));
            assert_eq!(tile.is_anchor, idx == first);
            assert_eq!(tile.rotation, rotation);
            assert_eq!(tile.road_mask, 0);
        }
    }
}

#[test]
fn plant_conflicts_reject_the_whole_footprint_and_report_all_bad_tiles() {
    let mut engine = setup(|s| {
        s.tiles[66].terrain = TerrainKind::Water;
        s.tiles[67].terrain = TerrainKind::Mountain;
    });
    assert!(engine.apply_command(zone(at(1, 1))).0.ok);
    for (anchor, issues) in [
        (at(0, 0), vec![issue(at(1, 1), Occupied)]),
        (at(3, 0), vec![issue(at(3, 1), InvalidTerrain)]),
        (
            at(1, 0),
            vec![issue(at(1, 1), Occupied), issue(at(2, 1), InvalidTerrain)],
        ),
        (
            at(63, 0),
            vec![issue(at(64, 0), OutOfBounds), issue(at(64, 1), OutOfBounds)],
        ),
        (
            at(0, 63),
            vec![issue(at(0, 64), OutOfBounds), issue(at(1, 64), OutOfBounds)],
        ),
        (
            at(63, 63),
            vec![
                issue(at(64, 63), OutOfBounds),
                issue(at(63, 64), OutOfBounds),
                issue(at(64, 64), OutOfBounds),
            ],
        ),
    ] {
        let r = unchanged(&mut engine, plant(anchor, 1));
        assert!(matches!(
            r.error,
            Some(CommandErrorCode::InvalidArgument { .. })
        ));
        assert_eq!(r.rejected_tiles, issues);
    }
}

#[test]
fn invalid_rotation_unknown_and_unopened_definitions_are_rejected() {
    let mut engine = fresh();
    for (def_id, rotation) in [
        ("unknown", 0),
        ("ai_auto_factory", 0),
        ("power_line", 0),
        ("power_coal_s", 4),
        ("power_coal_s", 255),
    ] {
        let cmd = SimCommand::PlaceBuilding {
            def_id: def_id.into(),
            anchor: at(0, 0),
            rotation,
        };
        let r = unchanged(&mut engine, cmd);
        if def_id == "power_line" {
            assert_eq!(
                r.error,
                Some(CommandErrorCode::UnsupportedInVersion {
                    feature: "place_building".into()
                })
            );
        } else {
            assert!(matches!(
                r.error,
                Some(CommandErrorCode::InvalidArgument { .. })
            ));
            if def_id == "ai_auto_factory" {
                assert_eq!(r.rejected_tiles[0].reason, TileRejectReason::Locked);
            }
        }
    }
}

#[test]
fn both_constructions_are_atomic_when_short_on_cash_or_bankrupt() {
    for (cmd, cost) in [
        (line(at(-1, 0), at(2, 0), HorizontalFirst), 15_000),
        (plant(at(0, 0), 0), 800_000),
    ] {
        for balance in [cost - 1, 0, -1] {
            let mut engine = setup(|s| s.treasury_cents = balance);
            let expected = if balance > 0 {
                CommandErrorCode::InsufficientFunds {
                    needed_cents: cost,
                    available_cents: balance,
                }
            } else {
                CommandErrorCode::Bankrupt
            };
            assert_eq!(unchanged(&mut engine, cmd.clone()).error, Some(expected));
        }
    }
}

#[test]
fn one_non_anchor_tile_demolishes_the_entire_plant_and_returns_one_refund() {
    let mut engine = setup(|s| s.treasury_cents = 800_000);
    let (built, _) = engine.apply_command(plant(at(62, 62), 3));
    assert_eq!(engine.state().treasury_cents, 0);
    let cmd = bulldoze(at(63, 63), at(63, 63));
    let (r, dirty) = engine.apply_command(cmd.clone());
    assert!(r.ok && r.rejected_tiles.is_empty());
    assert_eq!(r.accepted_tiles, built.accepted_tiles);
    assert_eq!(r.total_cost_cents, -240_000);
    assert_eq!(engine.state().treasury_cents, 240_000);
    assert_eq!(dirty.len(), 4);
    for (tile, idx) in dirty.iter().zip(r.accepted_tiles) {
        assert_eq!(tile, &map::empty_tile(idx));
        assert_eq!(tile, &engine.state().tiles[idx as usize]);
    }
    let again = unchanged(&mut engine, cmd);
    assert!(again.ok);
    assert_eq!(
        again.rejected_tiles,
        [issue(at(63, 63), TileRejectReason::NothingToBulldoze)]
    );
}

#[test]
fn bulldoze_preserves_v0010_masks_dirty_order_and_v5_hashes() {
    // 保留 v0.0.1.0 的道路掩码与脏格顺序，哈希按规则版本 5 独立建城。
    for (hit, expected, baseline_hash) in [
        (
            at(12, 10),
            &[
                (651, ROAD_MASK_W),
                (652, ROAD_MASK_E | ROAD_MASK_W),
                (653, ROAD_MASK_E),
            ][..],
            "87cde994ea31cb75b1290b0505254f8b620c9eb5a5189948f478fdc4d5011f67",
        ),
        (
            at(14, 10),
            &[(653, ROAD_MASK_W), (654, ROAD_MASK_W)][..],
            "69fbbab5e35dc9b84e1bc93f32b0c34aa6e106ebc8a2761fd2ce9e029002805e",
        ),
        (
            at(12, 9),
            &[(588, ROAD_MASK_S), (652, ROAD_MASK_E | ROAD_MASK_W)][..],
            "62acad02719d9f34744fba2d46d9c63d72e033baa8041f67329c8ae8ce7c6195",
        ),
    ] {
        let mut engine = SimEngine::new_from_seed([1; 32]).unwrap();
        assert!(engine.apply_command(road(at(10, 10), at(14, 10))).0.ok);
        if hit.y == 9 {
            assert!(engine.apply_command(zone(hit)).0.ok);
        }
        let (r, dirty) = engine.apply_command(bulldoze(hit, hit));
        let index = coord_to_index(hit).unwrap();
        assert_eq!(r.accepted_tiles, [index]);
        assert_eq!(
            engine.state().tiles[index as usize].occupancy,
            TileOccupancy::Empty
        );
        assert_dirty_masks(&engine, &dirty, expected);
        assert!(engine.state().power_topology_dirty);
        assert!(engine.state().water_topology_dirty);
        let replay =
            SimEngine::replay_from_seed([1; 32], &engine.state().city_id, engine.export_replay())
                .unwrap();
        assert_eq!(replay.compute_state_hash(), engine.compute_state_hash());
        assert_eq!(engine.compute_state_hash(), baseline_hash);
    }
}

#[test]
fn only_demolition_refreshes_masks_for_a_plant_next_to_a_road() {
    let mut engine = fresh();
    engine.apply_command(road(at(0, 0), at(0, 1)));
    let (_, placed) = engine.apply_command(plant(at(1, 0), 2));
    assert_dirty_masks(&engine, &placed, &[(1, 0), (2, 0), (65, 0), (66, 0)]);
    let (r, dirty) = engine.apply_command(bulldoze(at(2, 1), at(2, 1)));
    assert_eq!(r.accepted_tiles, [1, 2, 65, 66]);
    assert_dirty_masks(
        &engine,
        &dirty,
        &[
            (0, ROAD_MASK_S),
            (1, ROAD_MASK_W),
            (2, 0),
            (64, ROAD_MASK_N),
            (65, ROAD_MASK_W),
            (66, 0),
        ],
    );
}

#[test]
fn mixed_demolition_refunds_each_plant_once_each_line_tile_and_no_zones() {
    let mut engine = fresh();
    for cmd in [
        plant(at(0, 0), 1),
        plant(at(2, 0), 2),
        line(at(4, 0), at(4, 1), VerticalFirst),
        road(at(5, 0), at(6, 0)),
        zone(at(5, 1)),
    ] {
        assert!(engine.apply_command(cmd).0.ok);
    }
    let before = engine.state().treasury_cents;
    let (r, _) = engine.apply_command(bulldoze(at(5, 1), at(0, 0)));
    assert!(r.ok && r.rejected_tiles.is_empty());
    assert_eq!(r.accepted_tiles, [0, 1, 2, 3, 4, 5, 64, 65, 66, 67, 68, 69]);
    let refund = 2 * 240_000 + 2 * 1_500 + 3_000;
    assert_eq!(r.total_cost_cents, -refund);
    assert_eq!(engine.state().treasury_cents, before + refund);
    assert_eq!(engine.state().tiles[6].road_mask, 0);
    for idx in r.accepted_tiles {
        let mut expected = map::empty_tile(idx);
        if idx == 5 {
            expected.road_mask = ROAD_MASK_E;
        }
        assert_eq!(engine.state().tiles[idx as usize], expected);
    }
}

#[test]
fn line_refund_preserves_adjacent_road_and_failed_credit_is_atomic() {
    let mut engine = fresh();
    engine.apply_command(road(at(0, 0), at(0, 1)));
    let (_, placed) = engine.apply_command(line(at(1, 0), at(1, 1), VerticalFirst));
    assert_dirty_masks(&engine, &placed, &[(1, 0), (65, 0)]);
    let cmd = bulldoze(at(1, 0), at(1, 1));
    let mut state = engine.state().clone();
    state.treasury_cents = i64::MAX;
    let mut full = SimEngine::from_state(state).unwrap();
    assert_eq!(
        unchanged(&mut full, cmd.clone()).error,
        Some(CommandErrorCode::IntegerOverflow)
    );

    let before = engine.state().treasury_cents;
    let (r, dirty) = engine.apply_command(cmd);
    assert_eq!(r.total_cost_cents, -3_000);
    assert_eq!(engine.state().treasury_cents, before + 3_000);
    assert_eq!(r.accepted_tiles, [1, 65]);
    assert_dirty_masks(
        &engine,
        &dirty,
        &[
            (0, ROAD_MASK_S),
            (1, ROAD_MASK_W),
            (64, ROAD_MASK_N),
            (65, ROAD_MASK_W),
        ],
    );
    for idx in [1, 65] {
        let mut expected = map::empty_tile(idx);
        expected.road_mask = ROAD_MASK_W;
        assert_eq!(engine.state().tiles[idx as usize], expected);
    }
}

#[test]
fn unsafe_entity_id_is_rejected_before_debit() {
    let mut engine = setup(|s| s.next_entity_id = MAX_SAFE_INT as u64 + 1);
    assert_eq!(
        unchanged(&mut engine, plant(at(0, 0), 0)).error,
        Some(CommandErrorCode::UnsafeIntegerRange)
    );
}

#[test]
fn replay_preserves_rejections_demolition_and_ids_across_zone_growth() {
    let mut engine = fresh();
    for cmd in [
        road(at(0, 1), at(1, 1)),
        zone(at(0, 0)),
        plant(at(2, 0), 2),
        line(at(4, 0), at(6, 0), HorizontalFirst),
    ] {
        assert!(engine.apply_command(cmd).0.ok);
    }
    engine.step_ticks(150);
    assert_eq!(engine.state().tiles[0].building_id, Some(1));
    let original_id = engine.state().tiles[2].building_id.unwrap();
    assert_ne!(original_id, 1);
    assert!(!unchanged(&mut engine, plant(at(3, 1), 0)).ok);
    assert!(!unchanged(&mut engine, line(at(0, 0), at(4096, 0), VerticalFirst)).ok);
    assert!(!unchanged(&mut engine, bulldoze(at(0, 0), at(64, 64))).ok);
    assert!(engine.apply_command(bulldoze(at(3, 0), at(4, 0))).0.ok);
    assert_eq!(engine.state().tiles[0].building_id, Some(1));
    engine.step_ticks(10);
    assert!(engine.apply_command(plant(at(2, 0), 3)).0.ok);
    assert_eq!(engine.state().tiles[2].building_id, Some(original_id + 1));
    assert_eq!(engine.export_replay().len(), 9);
    let replay = SimEngine::replay_from_seed(SEED, CITY, engine.export_replay()).unwrap();
    assert_eq!(replay.compute_state_hash(), engine.compute_state_hash());
    assert_eq!(replay.state(), engine.state());
}
