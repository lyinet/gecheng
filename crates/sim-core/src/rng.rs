//! 确定性随机数（sim-rules §1.4，tech-architecture §6.2，T9）。
//!
//! 内核唯一随机源是 `ChaCha8Rng`；把 `seed`、`stream`、`word_pos` 三项状态全部序列化入档
//! 并纳入状态哈希。0.0.0.1 内核不限抽随机数（施工候选格并列排序在 0.0.0.3 才用），
//! 但状态字段与快照/恢复能力首版就位，保证读档后续跑一致（D-T-30）。

use rand_chacha::ChaCha8Rng;
use rand_core::{RngCore, SeedableRng};
use serde::{Deserialize, Serialize};

/// PRNG 可序列化状态快照。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RngState {
    pub seed: [u8; 32],
    pub stream: u64,
    pub word_pos: u128,
}

/// 确定性随机源包装：持有 `ChaCha8Rng` 并可导出 / 恢复可入档的状态。
#[derive(Debug, Clone)]
pub struct DeterministicRng {
    rng: ChaCha8Rng,
}

impl DeterministicRng {
    /// 用 32 字节种子新建随机源（stream 与 word_pos 为起点值）。
    pub fn from_seed(seed: [u8; 32]) -> Self {
        Self {
            rng: ChaCha8Rng::from_seed(seed),
        }
    }

    /// 用完整状态重建随机源（读档后续跑，D-T-30）。
    pub fn from_state(state: RngState) -> Self {
        let mut rng = ChaCha8Rng::from_seed(state.seed);
        rng.set_stream(state.stream);
        rng.set_word_pos(state.word_pos);
        Self { rng }
    }

    /// 导出当前可入档状态。
    pub fn snapshot(&self) -> RngState {
        RngState {
            seed: self.rng.get_seed(),
            stream: self.rng.get_stream(),
            word_pos: self.rng.get_word_pos(),
        }
    }

    /// 抽一个 `u32`。
    pub fn next_u32(&mut self) -> u32 {
        self.rng.next_u32()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed() -> [u8; 32] {
        let mut s = [0u8; 32];
        for (i, b) in s.iter_mut().enumerate() {
            *b = i as u8;
        }
        s
    }

    #[test]
    fn same_seed_yields_same_sequence() {
        let mut a = DeterministicRng::from_seed(seed());
        let mut b = DeterministicRng::from_seed(seed());
        for _ in 0..16 {
            assert_eq!(a.next_u32(), b.next_u32());
        }
    }

    #[test]
    fn snapshot_restore_continues_same_sequence() {
        let mut rng = DeterministicRng::from_seed(seed());
        for _ in 0..5 {
            let _ = rng.next_u32();
        }
        let snapshot = rng.snapshot();
        let expected_next = rng.next_u32();

        let restored = {
            let mut r = DeterministicRng::from_state(snapshot);
            (r.next_u32(), r.snapshot())
        };
        assert_eq!(restored.0, expected_next, "恢复后第一个值应一致");
        assert_eq!(restored.1.seed, snapshot.seed);
        assert_eq!(restored.1.stream, snapshot.stream);
    }
}
