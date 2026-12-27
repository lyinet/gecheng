//! 格城 v0.0.0.4 壳层「月中暂停」用例（验收单 §2.3 第 2 条）。
//!
//! 用 `SimService::new_with_clock` 注入共享原子假时钟：按验收 1 的城市（燃煤电站 + 水塔 + 50 格路 +
//! 10 格住宅区）从 tick 0 跑到第 2 个月第 15 天（tick 440）暂停，假时钟前进 300 秒，
//! 断言执行 0 个 Tick、继续后不补算；跑完第 2 个月后第 2 个月月税额与不暂停的对照组
//! 相同，月末状态哈希也相同。v0.0.1.0 起月度记录含商业/工业税两列（本城均为 0）。
//!
//! 产品验收单：`.worktrees/pm-0004/docs/iterations/v0.0.0.4.md` §2.3 第 2 条；
//! 接口确认：`.worktrees/arch-0004/docs/ipc-v0.0.0.4.md` §2.1。

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use gecheng_desktop_lib::service::{SimClock, SimService};
use sim_protocol::types::{BendDirection, SimCommand, SimSpeed, TileCoord, ZoneKind};

/// 假单调时钟：克隆句柄共享同一个毫秒计数，测试里手动推进。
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

fn service_with(clock: FakeClock) -> SimService {
    SimService::new_with_clock([0x34; 32], "shell-v0004", clock).expect("创建服务")
}

fn road(x0: i32, y0: i32, x1: i32, y1: i32) -> SimCommand {
    SimCommand::PlaceRoadPath {
        start: TileCoord { x: x0, y: y0 },
        end: TileCoord { x: x1, y: y1 },
        bend: BendDirection::HorizontalFirst,
    }
}

fn zone(x0: i32, y0: i32, x1: i32, y1: i32) -> SimCommand {
    SimCommand::PlaceZoneRect {
        zone: ZoneKind::Residential,
        start: TileCoord { x: x0, y: y0 },
        end: TileCoord { x: x1, y: y1 },
    }
}

/// 验收 1 的布局：电站和水塔接入 50 格直路 (5,10)–(54,10) + 路边 10 格住宅区 (5,11)–(14,11)。
fn build_item1_city(service: &mut SimService) {
    let plant = SimCommand::PlaceBuilding {
        def_id: "power_coal_s".into(),
        anchor: TileCoord { x: 5, y: 8 },
        rotation: 0,
    };
    let tower = SimCommand::PlaceBuilding {
        def_id: "water_tower_s".into(),
        anchor: TileCoord { x: 55, y: 10 },
        rotation: 0,
    };
    for cmd in [plant, road(5, 10, 54, 10), tower, zone(5, 11, 14, 11)] {
        let outcome = service.dispatch(cmd).expect("提交指令");
        assert!(
            outcome.result.ok,
            "城市应建得起来：{:?}",
            outcome.result.error
        );
    }
}

#[test]
fn paused_mid_month_keeps_month_tax_and_end_hash() {
    // 对照组：1x 一口气跑完 600 个 Tick。
    let control_clock = FakeClock::default();
    let control_handle = control_clock.clone();
    let mut control = service_with(control_clock);
    build_item1_city(&mut control);
    control.set_speed(SimSpeed::X1).expect("切 1x");
    // 1x 下 1 Tick = 100 ms（C1、service.rs tick_interval_ms）：600 Tick = 60 秒。
    control_handle.advance_ms(60_000);
    assert_eq!(control.poll_ticks_due(), 600);
    control.advance_ticks(600).expect("推进对照组");

    // 暂停组：跑到 tick 440（第 2 个月第 15 天）暂停 5 分钟，继续后不补算。
    let clock = FakeClock::default();
    let handle = clock.clone();
    let mut service = service_with(clock);
    build_item1_city(&mut service);
    service.set_speed(SimSpeed::X1).expect("切 1x");
    handle.advance_ms(44_000);
    assert_eq!(service.poll_ticks_due(), 440);
    service.advance_ticks(440).expect("推进到月中");
    assert_eq!(service.engine().state().tick, 440);

    service.set_speed(SimSpeed::Paused).expect("暂停");
    let before = service.engine().hud_snapshot();
    handle.advance_ms(300_000);
    assert_eq!(service.poll_ticks_due(), 0, "暂停 5 分钟到期 0 个 Tick");
    assert_eq!(service.engine().state().tick, 440, "暂停期间不推进 Tick");
    let during = service.engine().hud_snapshot();
    assert_eq!(
        during.treasury_cents, before.treasury_cents,
        "暂停时国库不动"
    );
    assert_eq!(
        during.last_month_net_cents, before.last_month_net_cents,
        "暂停时上月净收支不动"
    );
    assert_eq!(
        (during.year, during.month, during.day),
        (before.year, before.month, before.day),
        "暂停时日期不动"
    );

    service.set_speed(SimSpeed::X1).expect("继续");
    handle.advance_ms(16_000);
    assert_eq!(
        service.poll_ticks_due(),
        160,
        "继续后只计新到期的 160 个 Tick"
    );
    service.advance_ticks(160).expect("跑完第 2 个月");

    assert_eq!(service.engine().state().tick, 600);
    assert_eq!(
        service.engine().compute_state_hash(),
        control.engine().compute_state_hash(),
        "暂停不改变月末状态哈希"
    );
    let hud = service.engine().hud_snapshot();
    assert_eq!(hud.last_month_net_cents, -42_000, "第 2 个月净收支 −¥420");
    let month2 = &hud.monthly_records[1];
    assert_eq!(
        (
            month2.year,
            month2.month,
            month2.residential_tax_cents,
            month2.commercial_tax_cents,
            month2.industrial_tax_cents,
            month2.road_upkeep_cents,
            month2.net_cents
        ),
        (1, 2, 18_000, 0, 0, 60_000, -42_000),
        "暂停后第 2 个月住宅税仍为 ¥180"
    );
}
