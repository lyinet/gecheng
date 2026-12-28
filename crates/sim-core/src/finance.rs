//! 现金与整数运算（sim-rules §1.1 / §1.2，tech-architecture §5.1 / §6.2）。
//!
//! - 货币一律用「分」（`i64`，¥1 = 100 分），乘法中间量升到 `i128` 再检查回 `i64`。
//! - 溢出返回 `CommandErrorCode::IntegerOverflow`，不静默回绕。
//! - 除法一律 Euclid（`div_euclid` / `rem_euclid`），决策路径禁止浮点。

use sim_protocol::types::{AdvisorFinanceActions, CommandErrorCode};

/// 玩家财政指令与顾问共用范围校验。两种补丁必须同时合法。
pub(crate) fn validate_finance_actions(
    actions: AdvisorFinanceActions,
) -> Result<(), CommandErrorCode> {
    let taxes = actions.taxes.unwrap_or_default();
    if [taxes.residential, taxes.commercial, taxes.industrial]
        .into_iter()
        .flatten()
        .any(|rate| rate > crate::state::MAX_TAX_RATE)
    {
        return Err(CommandErrorCode::InvalidArgument {
            message: "税率必须在 0..=20 范围内".into(),
        });
    }
    let budget = actions.budget.unwrap_or_default();
    if [budget.power, budget.water]
        .into_iter()
        .flatten()
        .any(|value| value > 100)
    {
        return Err(CommandErrorCode::InvalidArgument {
            message: "拨款必须在 0..=100 范围内".into(),
        });
    }
    Ok(())
}

/// 把乘完的 `i128` 中间量检查回 `i64`，越界返 `IntegerOverflow`。
pub fn narrow_cents(value: i128) -> Result<i64, CommandErrorCode> {
    i64::try_from(value).map_err(|_| CommandErrorCode::IntegerOverflow)
}

/// 单价 × 数量（如 `cost_cents × 铺路格数`），中间量用 `i128` 检查溢出。
pub fn multiply_cents(unit_cents: i64, count: u32) -> Result<i64, CommandErrorCode> {
    let widened = i128::from(unit_cents) * i128::from(count);
    narrow_cents(widened)
}

/// 从国库扣钱；余额不足返 `InsufficientFunds { needed_cents, available_cents }`。
pub fn debit(treasury_cents: i64, amount_cents: i64) -> Result<i64, CommandErrorCode> {
    if amount_cents < 0 {
        return Err(CommandErrorCode::InvalidArgument {
            message: format!("扣款金额不得为负：{amount_cents} 分"),
        });
    }
    let Some(next) = treasury_cents.checked_sub(amount_cents) else {
        return Err(CommandErrorCode::IntegerOverflow);
    };
    if next < 0 {
        return Err(CommandErrorCode::InsufficientFunds {
            needed_cents: amount_cents,
            available_cents: treasury_cents,
        });
    }
    Ok(next)
}

/// 给国库加钱（拆返还、紧急援助等）；结果越界返 `IntegerOverflow`。
pub fn credit(treasury_cents: i64, amount_cents: i64) -> Result<i64, CommandErrorCode> {
    treasury_cents
        .checked_add(amount_cents)
        .ok_or(CommandErrorCode::IntegerOverflow)
}

/// 拆除返还：实付造价的 30%，向下取整（sim-rules §4 补充规则 2）。
pub fn refund_cents(paid_cents: i64) -> Result<i64, CommandErrorCode> {
    if paid_cents < 0 {
        return Err(CommandErrorCode::InvalidArgument {
            message: format!("实付造价不得为负：{paid_cents} 分"),
        });
    }
    let refund = i128::from(paid_cents) * 30 / 100;
    narrow_cents(refund)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiply_detects_overflow_in_place() {
        assert_eq!(multiply_cents(10_000, 1).unwrap(), 10_000);
        assert_eq!(multiply_cents(10_000, 4_096).unwrap(), 40_960_000);
        assert_eq!(
            multiply_cents(i64::MAX, 2).unwrap_err(),
            CommandErrorCode::IntegerOverflow
        );
    }

    #[test]
    fn debit_success_and_insufficient_funds() {
        assert_eq!(debit(5_000_000, 10_000).unwrap(), 4_990_000);
        assert_eq!(
            debit(9_000, 10_000).unwrap_err(),
            CommandErrorCode::InsufficientFunds {
                needed_cents: 10_000,
                available_cents: 9_000,
            }
        );
        assert_eq!(debit(10_000, 10_000).unwrap(), 0);
        assert_eq!(
            debit(5_000_000, -1).unwrap_err(),
            CommandErrorCode::InvalidArgument {
                message: "扣款金额不得为负：-1 分".to_string(),
            }
        );
    }

    #[test]
    fn debit_overflow_returns_integer_overflow_not_wrap() {
        assert_eq!(
            debit(i64::MIN + 1, i64::MAX).unwrap_err(),
            CommandErrorCode::IntegerOverflow
        );
    }

    #[test]
    fn credit_and_refund_use_floor_division() {
        assert_eq!(credit(4_990_000, 3_000).unwrap(), 4_993_000);
        assert_eq!(refund_cents(10_000).unwrap(), 3_000);
        assert_eq!(refund_cents(100).unwrap(), 30);
        assert_eq!(refund_cents(99).unwrap(), 29);
        assert_eq!(refund_cents(1).unwrap(), 0);
    }
}
