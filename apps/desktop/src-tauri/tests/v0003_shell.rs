//! 格城 v0.0.0.3 壳层倍速节拍用例（验收单 §2.3 第 3 条「内核（壳层节拍）」）。
//!
//! 用 `SimService::new_with_clock` 注入共享原子假时钟，断言 `poll_ticks_due`
//! 在暂停 / 1x / 2x / 4x 各走 10 秒时返回 0 / 100 / 200 / 400，以及切速重置基线不补算。
//! 节拍器只算数不执行，日期在轮询过程中不变（执行侧由后端壳层循环负责）。

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use gecheng_desktop_lib::service::{SimClock, SimService};
use sim_protocol::types::SimSpeed;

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
    SimService::new_with_clock([0x33; 32], "shell-v0003", clock).expect("创建服务")
}

#[test]
fn poll_ticks_due_matches_each_speed_after_ten_seconds() {
    let clock = FakeClock::default();
    let handle = clock.clone();
    let mut service = service_with(clock);

    // 开局默认暂停：走 10 秒到期 0 Tick。
    handle.advance_ms(10_000);
    assert_eq!(service.poll_ticks_due(), 0);

    for (speed, expected) in [
        (SimSpeed::X1, 100_u64),
        (SimSpeed::X2, 200_u64),
        (SimSpeed::X4, 400_u64),
    ] {
        let frame = service.set_speed(speed).expect("切倍速");
        assert_eq!(frame.hud.speed, speed);
        assert_eq!(
            (frame.hud.year, frame.hud.month, frame.hud.day),
            (1, 1, 1),
            "切倍速不推进日期"
        );
        handle.advance_ms(10_000);
        assert_eq!(service.poll_ticks_due(), expected, "{speed:?} 走 10 秒");
    }
}

#[test]
fn speed_change_resets_baseline_and_does_not_catch_up() {
    let clock = FakeClock::default();
    let handle = clock.clone();
    let mut service = service_with(clock);

    service.set_speed(SimSpeed::X1).expect("1x");
    handle.advance_ms(150);
    assert_eq!(service.poll_ticks_due(), 1);
    handle.advance_ms(150);
    assert_eq!(service.poll_ticks_due(), 2, "余量结转");

    // 切到 4x：切换前累计的时间不补算。
    service.set_speed(SimSpeed::X4).expect("4x");
    assert_eq!(service.poll_ticks_due(), 0);
    handle.advance_ms(1_000);
    assert_eq!(service.poll_ticks_due(), 40);
}

#[test]
fn paused_time_is_not_replayed_after_resume() {
    let clock = FakeClock::default();
    let handle = clock.clone();
    let mut service = service_with(clock);

    service.set_speed(SimSpeed::X1).expect("1x");
    handle.advance_ms(10_000);
    assert_eq!(service.poll_ticks_due(), 100);

    service.set_speed(SimSpeed::Paused).expect("暂停");
    handle.advance_ms(10_000);
    assert_eq!(service.poll_ticks_due(), 0);
    assert_eq!(
        (
            service.full_snapshot("0.0.0.3").unwrap().hud.year,
            service.full_snapshot("0.0.0.3").unwrap().hud.month,
            service.full_snapshot("0.0.0.3").unwrap().hud.day
        ),
        (1, 1, 1),
        "暂停期间日期不动"
    );

    service.set_speed(SimSpeed::X1).expect("恢复");
    assert_eq!(service.poll_ticks_due(), 0, "恢复不补算暂停期间的时间");
    handle.advance_ms(1_000);
    assert_eq!(service.poll_ticks_due(), 10);
}

#[test]
fn service_initial_speed_is_paused_and_survives_polls() {
    let clock = FakeClock::default();
    let handle = clock.clone();
    let mut service = service_with(clock);

    let snapshot = service.full_snapshot("0.0.0.3").expect("全量快照");
    assert_eq!(snapshot.hud.speed, SimSpeed::Paused);
    assert_eq!(snapshot.hud.tick, 0);

    for _ in 0..3 {
        handle.advance_ms(5_000);
        assert_eq!(service.poll_ticks_due(), 0);
    }
    assert_eq!(service.full_snapshot("0.0.0.3").unwrap().hud.tick, 0);
}
