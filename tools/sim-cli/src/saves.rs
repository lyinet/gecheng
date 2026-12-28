//! 批处理存档与磁盘计时。信封、兼容性检查及引擎重建均由内核负责。

use std::fs;
use std::path::Path;
use std::time::Instant;

use sim_core::{save, SimEngine};

use crate::CliError;

impl From<std::io::Error> for CliError {
    fn from(error: std::io::Error) -> Self {
        Self::Runtime(error.to_string())
    }
}

impl From<save::SaveError> for CliError {
    fn from(error: save::SaveError) -> Self {
        Self::Runtime(error.to_string())
    }
}

pub(super) fn load(path: impl AsRef<Path>) -> Result<save::DecodedSave, CliError> {
    Ok(save::decode_envelope(&fs::read(path)?)?)
}

pub(super) fn export(engine: &SimEngine, path: &str) -> Result<(), CliError> {
    // 离线导出作为独立的第一版，固定时间戳使同一输入生成逐字节相同的夹具。
    let metadata = save::SaveMetadata {
        city_name: engine.state().city_name.clone(),
        updated_at: 0,
        display_version: include_str!("../../../VERSION").trim().into(),
        map_preset: engine.state().map_id.clone(),
    };
    let bytes = save::encode_envelope(engine, 1, &metadata)?;
    if let Some(parent) = Path::new(path).parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, bytes)?;
    Ok(())
}

pub(super) fn bench(path: &str, runs: u64) -> Result<(), CliError> {
    let source = load(path)?;
    let dir = std::env::temp_dir().join(format!("gecheng-save-bench-{}", std::process::id()));
    // 独占创建，绝不复用或清理已有目录。包括校验失败在内都先清理再返回。
    fs::create_dir(&dir)?;
    let result = measure(&source, &dir.join("bench.simsave"), runs);
    fs::remove_dir_all(dir)?;
    result
}

fn measure(source: &save::DecodedSave, path: &Path, runs: u64) -> Result<(), CliError> {
    let mut saves = Vec::new();
    let mut loads = Vec::new();
    let revision = source.header.revision;
    for _ in 0..runs {
        let start = Instant::now();
        let bytes = save::encode_envelope(&source.engine, revision, &source.metadata)?;
        fs::write(path, &bytes)?;
        let readback = fs::read(path)?;
        if readback != bytes {
            return Err(CliError::Runtime("存档读回内容不一致".into()));
        }
        save::decode_envelope(&readback)?;
        saves.push(start.elapsed().as_micros());

        let start = Instant::now();
        let loaded = load(path)?;
        loads.push(start.elapsed().as_micros());
        if loaded.header != source.header {
            return Err(CliError::Runtime("读档后信封头不一致".into()));
        }
    }
    for (name, mut times) in [("save", saves), ("load", loads)] {
        times.sort_unstable();
        let last = times.len() - 1;
        // 最近秩 ceil(0.95 * n)，转为从零开始的下标。
        let p95 = times[last - times.len() / 20];
        println!("{name}_p95_us={p95}");
        println!("{name}_max_us={}", times[last]);
    }
    Ok(())
}
