//! v0.0.0.3 壳层节拍执行侧用例（验收 3「内核（壳层节拍）」）。
//!
//! 用假时钟注入 `SimService`，按 `poll_ticks_due` 推进 `advance_ticks`，
//! 断言四挡各走 10 秒执行 0 / 100 / 200 / 400 个 Tick、切倍速不写回放流。

use gecheng_desktop_lib::service::{SimClock, SimService};
use sim_protocol::types::{BendDirection, SimCommand, SimSpeed, TileCoord, ZoneKind};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

#[derive(Clone, Default)]
struct FakeClock {
    now_ms: Arc<AtomicU64>,
}

impl FakeClock {
    fn advance_ms(&self, ms: u64) {
        self.now_ms.fetch_add(ms, Ordering::SeqCst);
    }
}

impl SimClock for FakeClock {
    fn now_ms(&self) -> u64 {
        self.now_ms.load(Ordering::SeqCst)
    }
}

fn service_with_clock(clock: FakeClock) -> SimService {
    SimService::new_with_clock([0x33; 32], "city-shell", clock).unwrap()
}

/// 驱动 10 秒：每 50 ms 轮询一次，累加 `advance_ticks` 实际推进的 Tick 数。
fn run_ten_seconds(service: &mut SimService, clock: &FakeClock) -> u64 {
    let mut advanced = 0u64;
    for _ in 0..200 {
        clock.advance_ms(50);
        let due = service.poll_ticks_due();
        if due > 0 {
            service.advance_ticks(due).unwrap();
            advanced += due;
        }
    }
    advanced
}

#[test]
fn ten_seconds_advances_ticks_by_speed() {
    for (speed, expected) in [
        (SimSpeed::Paused, 0u64),
        (SimSpeed::X1, 100),
        (SimSpeed::X2, 200),
        (SimSpeed::X4, 400),
    ] {
        let clock = FakeClock::default();
        let mut service = service_with_clock(clock.clone());
        service.set_speed(speed).unwrap();
        let advanced = run_ten_seconds(&mut service, &clock);
        assert_eq!(
            advanced, expected,
            "{speed:?} 走 10 秒应推进 {expected} Tick"
        );
        assert_eq!(
            service.full_snapshot("0.0.0.3").unwrap().hud.tick,
            expected,
            "{speed:?} 帧 tick 与推进数一致"
        );
        assert_eq!(
            service.full_snapshot("0.0.0.3").unwrap().hud.speed,
            speed,
            "出帧倍速与设置一致"
        );
    }
}

#[test]
fn paused_does_not_advance_and_resumes_without_catch_up() {
    let clock = FakeClock::default();
    let mut service = service_with_clock(clock.clone());
    // 暂停走 5 秒：tick 恒为 0
    for _ in 0..100 {
        clock.advance_ms(50);
        let due = service.poll_ticks_due();
        assert_eq!(due, 0);
        let _ = service.advance_ticks(due);
    }
    assert_eq!(service.full_snapshot("0.0.0.3").unwrap().hud.tick, 0);
    service.set_speed(SimSpeed::X1).unwrap();
    // 恢复后先走 100 ms 才得 1 Tick；暂停期间的时间不补算
    clock.advance_ms(100);
    let due = service.poll_ticks_due();
    assert_eq!(due, 1, "暂停期间不补算，恢复后只按新基线计数");
}

#[test]
fn switching_speed_does_not_write_replay_log() {
    let clock = FakeClock::default();
    let mut service = service_with_clock(clock.clone());
    // 一条铺路指令进回放流
    service
        .dispatch(SimCommand::PlaceRoadPath {
            start: TileCoord { x: 3, y: 3 },
            end: TileCoord { x: 3, y: 3 },
            bend: BendDirection::HorizontalFirst,
        })
        .unwrap();
    let before = service.engine().export_replay().len();
    service.set_speed(SimSpeed::X4).unwrap();
    service.set_speed(SimSpeed::Paused).unwrap();
    let advanced = run_ten_seconds_after(service.engine().state().tick, &mut service, &clock);
    let _ = advanced;
    assert_eq!(
        service.engine().export_replay().len(),
        before,
        "切倍速与节拍推进都不写回放流"
    );
}

/// 恢复 X1 再推进（避免暂停分支死等）；返回推进 Tick 数。
fn run_ten_seconds_after(tick_before: u64, service: &mut SimService, clock: &FakeClock) -> u64 {
    service.set_speed(SimSpeed::X1).unwrap();
    run_ten_seconds(service, clock);
    service.engine().state().tick.saturating_sub(tick_before)
}

#[test]
fn zone_grows_through_shell_clock_and_population_updates() {
    let clock = FakeClock::default();
    let mut service = service_with_clock(clock.clone());
    // 暂停时建电站和水塔，沿道路给住宅供水供电。
    let plant = service
        .dispatch(SimCommand::PlaceBuilding {
            def_id: "power_coal_s".into(),
            anchor: TileCoord { x: 9, y: 8 },
            rotation: 0,
        })
        .unwrap();
    assert!(plant.result.ok);
    service
        .dispatch(SimCommand::PlaceRoadPath {
            start: TileCoord { x: 10, y: 10 },
            end: TileCoord { x: 12, y: 10 },
            bend: BendDirection::HorizontalFirst,
        })
        .unwrap();
    let tower = service
        .dispatch(SimCommand::PlaceBuilding {
            def_id: "water_tower_s".into(),
            anchor: TileCoord { x: 13, y: 10 },
            rotation: 0,
        })
        .unwrap();
    assert!(tower.result.ok);
    service
        .dispatch(SimCommand::PlaceZoneRect {
            zone: ZoneKind::Residential,
            start: TileCoord { x: 11, y: 9 },
            end: TileCoord { x: 11, y: 9 },
        })
        .unwrap();
    assert_eq!(service.full_snapshot("0.0.0.3").unwrap().hud.population, 0);

    // 1x 走 15 秒 = 150 Tick = 15 个游戏日，房屋落成
    service.set_speed(SimSpeed::X1).unwrap();
    run_ten_seconds(&mut service, &clock);
    for _ in 0..100 {
        clock.advance_ms(50);
        let due = service.poll_ticks_due();
        if due > 0 {
            service.advance_ticks(due).unwrap();
        }
    }
    let hud = service.full_snapshot("0.0.0.3").unwrap().hud;
    assert_eq!(hud.tick, 150, "1x 共走 150 Tick");
    assert_eq!(hud.population, 0, "日结落成后等待水电重算");
    clock.advance_ms(100);
    let due = service.poll_ticks_due();
    assert_eq!(due, 1);
    service.advance_ticks(due).unwrap();
    let hud = service.full_snapshot("0.0.0.3").unwrap().hud;
    assert_eq!(hud.tick, 151);
    assert_eq!(hud.population, 10, "下一 Tick 水电接通后入住 10 人");
}
