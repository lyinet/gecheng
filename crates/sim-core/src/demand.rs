//! 劳动力、失业率与 RCI 需求（v0.0.1.0，sim-rules §6，`docs/ipc-v0.0.1.0.md` §2.1）。
//!
//! 全部是纯函数：不存状态，由人口与地块表现场计数的岗位**实时导出**；
//! 日结 K1 算开工名额时用**日初快照**套同一组函数（两处同源）。
//!
//! 岗位替代只影响就业和需求，工业税始终使用原始岗位。
//! 除法一律**整体 floor**（负数也向 −∞ 取整，Rust 用 `div_euclid`），不先除后乘、不走浮点。

/// 参与需求与就业计算的现场计数（由地块表 + `buildings.json` 得出）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CityCounts {
    /// `P`：运转中住宅的居民总数
    pub population: i64,
    /// `J_C`：运转中商业岗位合计
    pub jobs_commercial: i64,
    /// `J_I_raw`：运转中普通工业原始岗位合计
    pub jobs_industrial_raw: i64,
    /// `J_AI`：运转中算力中心和自动化工厂的岗位，不计入工业税基。
    pub jobs_ai: i64,
    /// 运转中自动化工厂的替代量合计，待全城工业岗位统计完毕后再截断。
    pub job_displacement: i64,
    /// `J_policy`：当前 Tick 生效的全城岗位增量，只计入 J_eff。
    pub jobs_policy: i64,
}

/// RCI 三项需求（−100..=100）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Demands {
    pub r: i32,
    pub c: i32,
    pub i: i32,
}

impl Demands {
    /// 按 `[住宅, 商业, 工业]` 顺序的数组（供日结按类取需求）。
    pub fn as_array(&self) -> [i32; 3] {
        [self.r, self.c, self.i]
    }
}

/// 劳动力 `L = floor(6P / 10)`（sim-rules §6.1）。
pub fn labor_force(population: i64) -> i64 {
    (population.max(0) * 6).div_euclid(10)
}

/// 全城实际被替代的普通工业岗位（§6.2）。
pub fn displaced_jobs(counts: &CityCounts) -> i64 {
    let raw = counts.jobs_industrial_raw.max(0);
    counts.job_displacement.clamp(0, raw)
}

/// 工业需求使用的 `J_I_eff` 包含 AI 岗位，不含就业政策增量（§6.3）。
fn effective_industrial_jobs(counts: &CityCounts) -> i64 {
    counts.jobs_industrial_raw.max(0) - displaced_jobs(counts) + counts.jobs_ai.max(0)
}

/// 全城有效岗位 `J_eff`（§6.2）。
pub fn effective_jobs(counts: &CityCounts) -> i64 {
    (counts.jobs_commercial.max(0) + effective_industrial_jobs(counts) + counts.jobs_policy).max(0)
}

/// 失业率万分比：`L == 0` 时为 0，否则 `floor(10000 × (L − employed) / L)`，`employed = min(L, J_eff)`。
pub fn unemployment_bp(counts: &CityCounts) -> u32 {
    let labor = labor_force(counts.population);
    if labor <= 0 {
        return 0;
    }
    let employed = labor.min(effective_jobs(counts));
    let bp = (10_000 * (labor - employed)).div_euclid(labor);
    u32::try_from(bp.clamp(0, 10_000)).unwrap_or(0)
}

/// 夹到 −100..=100。
fn clamp_demand(value: i64) -> i32 {
    value.clamp(-100, 100) as i32
}

/// 住宅需求 `D_R = clamp(40 + floor(100 × (J_eff − L) / max(L, 100)) − 3 × (t_R − 9), −100, 100)`。
pub fn demand_r(counts: &CityCounts, tax_r: i64) -> i32 {
    let labor = labor_force(counts.population);
    let jobs = effective_jobs(counts);
    let term = (100 * (jobs - labor)).div_euclid(labor.max(100));
    clamp_demand(40 + term - 3 * (tax_r - 9))
}

/// 商业需求 `T_C = floor(P / 4)`，
/// `D_C = clamp(20 + floor(100 × (T_C − J_C) / max(T_C, 25)) − 3 × (t_C − 9), −100, 100)`。
pub fn demand_c(counts: &CityCounts, tax_c: i64) -> i32 {
    let target = counts.population.max(0).div_euclid(4);
    let jobs = counts.jobs_commercial.max(0);
    let term = (100 * (target - jobs)).div_euclid(target.max(25));
    clamp_demand(20 + term - 3 * (tax_c - 9))
}

/// 工业需求 `T_I = floor(7P / 20)`，
/// `D_I = clamp(20 + floor(100 × (T_I − J_I_eff) / max(T_I, 25)) − 3 × (t_I − 9), −100, 100)`。
pub fn demand_i(counts: &CityCounts, tax_i: i64) -> i32 {
    let target = (counts.population.max(0) * 7).div_euclid(20);
    let jobs = effective_industrial_jobs(counts);
    let term = (100 * (target - jobs)).div_euclid(target.max(25));
    clamp_demand(20 + term - 3 * (tax_i - 9))
}

/// 一次算出 RCI 三项需求（税率从状态读，不写死 9）。
pub fn demands(counts: &CityCounts, tax_r: i64, tax_c: i64, tax_i: i64) -> Demands {
    Demands {
        r: demand_r(counts, tax_r),
        c: demand_c(counts, tax_c),
        i: demand_i(counts, tax_i),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_city_is_40_20_20_and_zero_unemployment() {
        let counts = CityCounts::default();
        let d = demands(&counts, 9, 9, 9);
        assert_eq!((d.r, d.c, d.i), (40, 20, 20));
        assert_eq!(unemployment_bp(&counts), 0);
    }

    #[test]
    fn two_hundred_residents_without_jobs() {
        let counts = CityCounts {
            population: 200,
            ..CityCounts::default()
        };
        assert_eq!(labor_force(counts.population), 120);
        assert_eq!(unemployment_bp(&counts), 10_000);
        let d = demands(&counts, 9, 9, 9);
        assert_eq!((d.r, d.c, d.i), (-60, 100, 100));
    }

    #[test]
    fn jobs_without_residents_raise_residential_and_lower_business() {
        let counts = CityCounts {
            jobs_commercial: 8,
            jobs_industrial_raw: 12,
            ..CityCounts::default()
        };
        let d = demands(&counts, 9, 9, 9);
        assert_eq!((d.r, d.c, d.i), (60, -12, -28));
        assert_eq!(unemployment_bp(&counts), 0);
    }

    #[test]
    fn negative_terms_floor_toward_negative_infinity() {
        // P = 20、L = 12、J_eff = 0：40 + floor(−1200 / 100) = 28
        let counts = CityCounts {
            population: 20,
            ..CityCounts::default()
        };
        assert_eq!(demand_r(&counts, 9), 28);
        // P = 40、L = 24：40 + floor(−2400 / 100) = 16
        let counts = CityCounts {
            population: 40,
            ..counts
        };
        assert_eq!(demand_r(&counts, 9), 16);
        // P = 60、L = 36：40 − 36 = 4
        let counts = CityCounts {
            population: 60,
            ..counts
        };
        assert_eq!(demand_r(&counts, 9), 4);
        // P = 80、L = 48：40 − 48 = −8
        let counts = CityCounts {
            population: 80,
            ..counts
        };
        assert_eq!(demand_r(&counts, 9), -8);
    }

    #[test]
    fn unemployment_bp_floors() {
        // L = 120、J_eff = 100：floor(10000 × 20 / 120) = 1666
        let counts = CityCounts {
            population: 200,
            jobs_commercial: 60,
            jobs_industrial_raw: 40,
            ..CityCounts::default()
        };
        assert_eq!(unemployment_bp(&counts), 1_666);
        // 岗位富余：失业率 0
        let counts = CityCounts {
            population: 200,
            jobs_commercial: 200,
            ..CityCounts::default()
        };
        assert_eq!(unemployment_bp(&counts), 0);
    }

    #[test]
    fn employment_policy_changes_total_jobs_only_and_cannot_make_them_negative() {
        let mut counts = CityCounts {
            population: 200,
            jobs_industrial_raw: 100,
            jobs_ai: 10,
            job_displacement: 60,
            jobs_policy: -80,
            ..CityCounts::default()
        };
        assert_eq!(effective_jobs(&counts), 0);
        let industrial = demand_i(&counts, 9);
        counts.jobs_policy = 20;
        assert_eq!(effective_jobs(&counts), 70);
        assert_eq!(demand_i(&counts, 9), industrial);
    }

    #[test]
    fn tax_term_shifts_demand_by_three_per_point() {
        let counts = CityCounts::default();
        assert_eq!(demand_r(&counts, 12), 31);
        assert_eq!(demand_c(&counts, 6), 29);
        assert_eq!(demand_i(&counts, 16), -1);
    }
}
