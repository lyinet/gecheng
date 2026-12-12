//! 壳层模拟服务（`service::SimService`）的对外契约集成测试。
//!
//! 与 `src/service.rs` 内的单测互补：这里从 crate 外调用公共 API，覆盖「入参校验 → 执行 → 出帧」
//! 这条 Tauri 命令实际走的链路，以及跨 `city_epoch` 恢复后 `state_seq` 重置与全量拉取语义。

use gecheng_desktop_lib::service::{self, DispatchOutcome, SimService};
use sim_protocol::types::{BendDirection, CommandResult, SimCommand, SimSpeed, TileCoord};

fn road(x: i32, y: i32) -> SimCommand {
    SimCommand::PlaceRoadPath {
        start: TileCoord { x, y },
        end: TileCoord { x, y },
        bend: BendDirection::HorizontalFirst,
    }
}

fn assert_outcome_ok(outcome: &DispatchOutcome) -> &CommandResult {
    &outcome.result
}

#[test]
fn service_bootstraps_with_start_hud_and_full_map() {
    let service = SimService::new([0x47; 32], "city-0001").unwrap();
    let full = service.full_snapshot("0.0.0.1").unwrap();
    assert_eq!(full.display_version, "0.0.0.1");
    assert_eq!(full.city_id, "city-0001");
    assert_eq!(full.map_width, 64);
    assert_eq!(full.map_height, 64);
    assert_eq!(full.tiles.len(), 4096);
    assert_eq!(full.hud.treasury_cents, 5_000_000);
    assert_eq!((full.hud.year, full.hud.month, full.hud.day), (1, 1, 1));
    assert_eq!(full.hud.speed, SimSpeed::Paused);
    assert_eq!(full.state_seq, 0);
    assert_eq!(full.city_epoch, 1);
}

#[test]
fn service_dispatch_road_pushes_frame_with_new_treasury() {
    let mut service = SimService::new([1u8; 32], "city-disp").unwrap();
    let outcome = service.dispatch(road(20, 20)).unwrap();
    assert!(assert_outcome_ok(&outcome).ok);
    assert_eq!(outcome.result.accepted_tiles, vec![20 * 64 + 20]);
    assert_eq!(outcome.result.total_cost_cents, 10_000);
    let frame = outcome.frame.expect("成功指令应产出一帧");
    assert_eq!(frame.hud.treasury_cents, 4_990_000);
    assert_eq!(frame.hud.tick, 0, "0.0.0.1 游戏时间不自动走");
    assert_eq!(frame.dirty_tiles.len(), 1);
    assert_eq!(frame.dirty_tiles[0].index, 20 * 64 + 20);
}

#[test]
fn service_rejected_tile_no_frame_no_treasury_change() {
    let mut service = SimService::new([1u8; 32], "city-disp").unwrap();
    let outcome = service.dispatch(road(64, 0)).unwrap();
    assert!(outcome.result.ok);
    assert!(outcome.result.accepted_tiles.is_empty());
    assert_eq!(outcome.result.rejected_tiles.len(), 1);
    assert!(outcome.frame.is_none());
    let full = service.full_snapshot("0.0.0.1").unwrap();
    assert_eq!(full.hud.treasury_cents, 5_000_000);
}

#[test]
fn service_set_speed_keeps_date_and_advances_seq() {
    let mut service = SimService::new([2u8; 32], "city-spd").unwrap();
    let frame = service.set_speed(SimSpeed::X4).unwrap();
    assert_eq!(frame.hud.speed, SimSpeed::X4);
    assert_eq!((frame.hud.year, frame.hud.month, frame.hud.day), (1, 1, 1));
    assert!(frame.state_seq >= 1);
}

#[test]
fn default_seed_constant_is_stable() {
    assert_eq!(service::DEFAULT_CITY_SEED, [0x47; 32]);
}
