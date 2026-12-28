//! F2：固定种子变异真实 .simsave，逐例检查读档失败不会改写磁盘。

use std::{collections::BTreeMap, fs, ops::Range, panic::catch_unwind};

use super::{
    envelope, reseal, SaveError, SaveRepoError, SaveRepository, TestDir, DEFAULT_SLOT,
    ENGINE_RULES_VERSION, SAVE_HEADER_LEN, SAVE_SCHEMA_VERSION, SLOT_FILE,
};

const SEED: u64 = 0x0060_0019_c0de_f00d;

struct XorShift64Star(u64);

impl XorShift64Star {
    fn sample(&mut self, range: Range<usize>) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        let word = self.0.wrapping_mul(0x2545_f491_4f6c_dd1d);
        range.start + (word % range.len() as u64) as usize
    }
}

#[test]
fn deterministic_disk_mutations() {
    let dir = TestDir::new("save-corrupt");
    let path = dir.0.join(SLOT_FILE);
    let repo = dir.repo();
    let original = envelope();
    let mut rng = XorShift64Star(SEED);
    let mut counts = BTreeMap::new();
    let mut total = 0;
    let mut check = |kind: &'static str, bytes: &[u8]| {
        total += 1;
        *counts.entry(kind).or_insert(0) += 1;
        let case = format!("seed={SEED:#018x} case={total} {kind} len={}", bytes.len());
        fs::write(&path, bytes).unwrap();
        let result = catch_unwind(|| repo.load(DEFAULT_SLOT))
            .unwrap_or_else(|_| panic!("{case} load panic"));
        let err = result
            .err()
            .unwrap_or_else(|| panic!("{case} 误读为有效档"));
        assert!(!err.user_message().trim().is_empty(), "{case}");
        let SaveRepoError::Codec(reason) = err else {
            panic!("{case} 应返回 Codec，实际为 {err:?}");
        };
        let after = fs::read(&path).unwrap_or_else(|e| panic!("{case} 原文件不可读：{e}"));
        assert!(after == bytes, "{case} 原文件被改写");
        dir.assert_only_slot();
        reason
    };

    // 穷举所有不完整头，另取恰好完整头、分段随机 payload 前缀和缺末字节。
    for cut in 0..SAVE_HEADER_LEN {
        assert!(matches!(
            check("header_cut", &original[..cut]),
            SaveError::TruncatedHeader { actual, .. } if actual == cut
        ));
    }
    let end = original.len() - 1;
    check("payload_cut", &original[..SAVE_HEADER_LEN]);
    let span = end - SAVE_HEADER_LEN - 1;
    for i in 0..12 {
        let cut = SAVE_HEADER_LEN + 1 + rng.sample(i * span / 12..(i + 1) * span / 12);
        check("payload_cut", &original[..cut]);
    }
    check("payload_cut", &original[..end]);

    // 每个字段前后半段各翻转一次单字节、一次双字节。保留原校验和，
    // 即使翻转后仍是合法的 JSON 或版本号，也不可能作为正常存档通过。
    let checksum = SAVE_HEADER_LEN - 32;
    for field in [
        0..8,
        8..12,
        12..16,
        16..80,
        80..checksum - 16,
        checksum - 16..checksum - 8,
        checksum - 8..checksum,
        checksum..SAVE_HEADER_LEN,
        SAVE_HEADER_LEN..original.len(),
    ] {
        let mid = field.start + field.len() / 2;
        for half in [field.start..mid, mid..field.end] {
            let mut bytes = original.clone();
            let first = rng.sample(half.clone());
            bytes[first] ^= 1 << rng.sample(0..8);
            check("single_flip", &bytes);
            let second = if first == half.start {
                first + 1
            } else {
                first - 1
            };
            bytes[second] ^= 1 << rng.sample(0..8);
            check("multi_flip", &bytes);
        }
    }
    for len in [1, 16, 257] {
        let mut bytes = original.clone();
        bytes.extend((0..len).map(|_| rng.sample(0..256) as u8));
        check("trailing", &bytes);
    }
    check("zero", &vec![0; original.len()]);

    // 等长变异后重算校验和，使下列用例确实进入 JSON 解析和版本判定。
    let mut bytes = original.clone();
    let text = bytes[SAVE_HEADER_LEN..]
        .iter()
        .position(|b| !b.is_ascii())
        .unwrap();
    bytes[SAVE_HEADER_LEN + text] = 0xff;
    reseal(&mut bytes);
    assert!(matches!(
        check("invalid_utf8", &bytes),
        SaveError::Serialization(_)
    ));

    let mut bytes = original.clone();
    bytes[SAVE_HEADER_LEN] = b'!';
    reseal(&mut bytes);
    assert!(matches!(
        check("invalid_json", &bytes),
        SaveError::Serialization(_)
    ));

    let mut bytes = original.clone();
    bytes[8..12].copy_from_slice(&(SAVE_SCHEMA_VERSION + 1).to_le_bytes());
    reseal(&mut bytes);
    assert_eq!(
        check("future_schema", &bytes),
        SaveError::UnsupportedFutureVersion {
            found: SAVE_SCHEMA_VERSION + 1,
            current: SAVE_SCHEMA_VERSION
        }
    );

    let mut bytes = original;
    bytes[12..16].copy_from_slice(&(ENGINE_RULES_VERSION + 1).to_le_bytes());
    reseal(&mut bytes);
    assert_eq!(
        check("future_rules", &bytes),
        SaveError::IncompatibleRulesOrData
    );

    println!("save_corrupt seed={SEED:#018x} total={total} {counts:?}");
    assert!(total >= 200);
}
