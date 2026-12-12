//! 时钟换算（sim-rules §2，唯一一张时钟表 G6，tech-architecture §6.1）。
//!
//! 内核只认 Tick 编号，不读任何系统时钟。本模块把 `tick` 换算成「第 N 年 M 月 D 日」，
//! 供 `HudSnapshot` 与日志使用；0.0.0.1 日期固定在第 1 年 1 月 1 日（tick = 0）。

/// 1 游戏日 = 10 Tick（C2）
pub const TICKS_PER_DAY: u64 = 10;
/// 1 游戏月 = 30 日 = 300 Tick（C3）
pub const TICKS_PER_MONTH: u64 = 300;
/// 1 游戏年 = 12 月 = 3,600 Tick（C4）
pub const TICKS_PER_YEAR: u64 = 3_600;
/// 每月天数（自然月固定 30 日，sim-rules §2）
pub const DAYS_PER_MONTH: u64 = 30;
/// 每年月数
pub const MONTHS_PER_YEAR: u64 = 12;

/// 日历时间（第 `year` 年 `month` 月 `day` 日，均从 1 开始）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GameDate {
    pub year: u32,
    pub month: u8,
    pub day: u8,
}

impl GameDate {
    /// 开局日期：第 1 年 1 月 1 日
    pub const START: GameDate = GameDate {
        year: 1,
        month: 1,
        day: 1,
    };
}

/// 把 Tick 编号换算成游戏日期（整除规则，sim-rules §1.2）
///
/// `tick = 0` → 第 1 年 1 月 1 日；`tick = 9` → 第 1 年 1 月 1 日；
/// `tick = 10` → 第 1 年 1 月 2 日；`tick = 300` → 第 1 年 2 月 1 日。
pub fn tick_to_date(tick: u64) -> GameDate {
    let year_offset = tick / TICKS_PER_YEAR;
    let rem_in_year = tick % TICKS_PER_YEAR;
    let month_offset = rem_in_year / TICKS_PER_MONTH;
    let day_offset = (rem_in_year % TICKS_PER_MONTH) / TICKS_PER_DAY;

    GameDate {
        year: (1 + year_offset) as u32,
        month: (1 + month_offset) as u8,
        day: (1 + day_offset) as u8,
    }
}

/// Date → 当日 0 点所在的 Tick 编号（K1 日结判定的逆运算）。
pub fn date_to_tick_at_day_start(date: GameDate) -> u64 {
    let year_offset = u64::from(date.year.saturating_sub(1));
    let month_offset = u64::from(date.month.saturating_sub(1));
    let day_offset = u64::from(date.day.saturating_sub(1));
    year_offset * TICKS_PER_YEAR + month_offset * TICKS_PER_MONTH + day_offset * TICKS_PER_DAY
}

/// 日结 Tick 判定：`tick % 10 == 9`（K1，日结在该 Tick 末尾触发）
pub fn is_day_boundary(tick: u64) -> bool {
    tick % TICKS_PER_DAY == TICKS_PER_DAY - 1
}

/// 月结 Tick 判定：`tick % 300 == 299`（K2，月结在该 Tick 末尾触发，且在 K1 之后）
pub fn is_month_boundary(tick: u64) -> bool {
    tick % TICKS_PER_MONTH == TICKS_PER_MONTH - 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_tick_is_year_one_month_one_day_one() {
        assert_eq!(
            tick_to_date(0),
            GameDate {
                year: 1,
                month: 1,
                day: 1
            }
        );
        assert_eq!(GameDate::START, tick_to_date(0));
    }

    #[test]
    fn day_boundary_advances_date_on_tick_multiple_of_ten() {
        assert_eq!(tick_to_date(9).day, 1);
        assert_eq!(tick_to_date(10).day, 2);
        assert_eq!(
            tick_to_date(20),
            GameDate {
                year: 1,
                month: 1,
                day: 3
            }
        );
    }

    #[test]
    fn month_and_year_boundaries_align_with_clock_table() {
        assert_eq!(
            tick_to_date(300),
            GameDate {
                year: 1,
                month: 2,
                day: 1
            }
        );
        assert_eq!(
            tick_to_date(3_600),
            GameDate {
                year: 2,
                month: 1,
                day: 1
            }
        );
        assert_eq!(
            tick_to_date(3_600 + 300 + 20),
            GameDate {
                year: 2,
                month: 2,
                day: 3
            }
        );
    }

    #[test]
    fn boundary_predicates_match_clock_table() {
        assert!(is_day_boundary(9));
        assert!(is_day_boundary(19));
        assert!(!is_day_boundary(10));
        assert!(is_month_boundary(299));
        assert!(is_month_boundary(36_000 - 1));
        assert!(!is_month_boundary(300));
        assert!(is_day_boundary(299) && is_month_boundary(299));
    }

    #[test]
    fn date_to_tick_roundtrips_day_start() {
        for (tick, expected) in [
            (0u64, GameDate::START),
            (
                3_600u64,
                GameDate {
                    year: 2,
                    month: 1,
                    day: 1,
                },
            ),
            (
                36_000u64,
                GameDate {
                    year: 11,
                    month: 1,
                    day: 1,
                },
            ),
        ] {
            let date = tick_to_date(tick);
            assert_eq!(date, expected);
            assert_eq!(date_to_tick_at_day_start(date), tick);
        }
    }
}
