use std::fs;
use std::path::PathBuf;

use sim_protocol::save::{ENGINE_RULES_VERSION, SAVE_SCHEMA_VERSION};
use sim_protocol::types::{
    ActivePolicy, BuzzHeadlines, BuzzIssue, PendingProposal, PolicyGroup, ProposalEffect,
    ProposalHistoryEntry, ProposalResult, ProposalStatus,
};
use sim_protocol::types::{
    AdvisorActionCard, AdvisorActionPatch, AdvisorBudgetPatch, AdvisorDiagnosis, AdvisorDraft,
    AdvisorDraftChange, AdvisorDraftField, AdvisorDraftPreview, AdvisorDraftResult,
    AdvisorDraftStatus, AdvisorFinanceActions, AdvisorHighlight, AdvisorHighlightKind, AdvisorMode,
    AdvisorQueryKind, AdvisorResponse, AdvisorRuleHit, AdvisorTaxPatch, ADVISOR_DRAFT_TICKS,
};
use sim_protocol::types::{AdvisorFreeQuestionRequest, AdvisorFreeQuestionResponse};
use sim_protocol::types::{
    AiCityQuotaStatus, AiConfigUpdateRequest, AiConfigView, AiConnectionTestResult,
    AiFallbackReason, AiProviderConfig, AiProviderPreset, AiProviderPresetInfo, AiUsageToday,
};
use sim_protocol::types::{
    AiMode, BendDirection, BuildingInspection, BuildingPowerInspection, BuildingWaterInspection,
    CommandErrorCode, CommandResult, DeleteSlotResponse, FallbackCandidate, FullSnapshot,
    HudSnapshot, IpcError, IpcErrorCode, LoadGameResponse, MapPresetInfo, MonthRecord,
    NewCityRequest, NewCityResponse, OverlayLayer, PowerInspection, RejectedTile, ReplayEntry,
    SatisfactionBreakdown, SaveGameResponse, SaveSlotInfo, SaveSlotList, SaveSlotStatus,
    SimCommand, SimSpeed, SlotLoadError, StateFrame, TerrainKind, TileCoord, TileInspection,
    TileOccupancy, TileRejectReason, TileSnapshot, WaterInspection, ZoneKind, MAP_HEIGHT,
    MAP_WIDTH, MAX_SAFE_INT, MIN_SAFE_INT, OVERLAY_HEADER_BYTES, POWER_OVERLAY_NONE,
    POWER_OVERLAY_POWERED, POWER_OVERLAY_SOURCE, POWER_OVERLAY_UNPOWERED, ROAD_MASK_E, ROAD_MASK_N,
    ROAD_MASK_S, ROAD_MASK_W, TILE_COUNT, TILE_FLAG_ABANDONED, TILE_FLAG_CONSTRUCTING,
    TILE_FLAG_NO_POWER, TILE_FLAG_NO_WATER, TILE_FLAG_STALLED, WATER_OVERLAY_NONE,
    WATER_OVERLAY_SOURCE, WATER_OVERLAY_UNWATERED, WATER_OVERLAY_WATERED,
};
use sim_protocol::types::{ConditionAlert, ConditionAlertKind};
use ts_rs::TS;

/// 生成单文件 TypeScript 协议声明，供前后端共享并在 CI 中校验无漂移
fn build_generated_ts() -> String {
    let decls: Vec<String> = vec![
        SimSpeed::decl(),
        AiMode::decl(),
        AdvisorQueryKind::decl(),
        AdvisorMode::decl(),
        AdvisorTaxPatch::decl(),
        AdvisorBudgetPatch::decl(),
        AdvisorHighlightKind::decl(),
        AdvisorHighlight::decl(),
        AdvisorActionPatch::decl(),
        AdvisorActionCard::decl(),
        AdvisorRuleHit::decl(),
        AdvisorDiagnosis::decl(),
        AdvisorFinanceActions::decl(),
        AdvisorDraftStatus::decl(),
        AdvisorDraft::decl(),
        AdvisorResponse::decl(),
        AdvisorDraftField::decl(),
        AdvisorDraftChange::decl(),
        AdvisorDraftPreview::decl(),
        AdvisorDraftResult::decl(),
        ProposalResult::decl(),
        ProposalEffect::decl(),
        PolicyGroup::decl(),
        ActivePolicy::decl(),
        ProposalHistoryEntry::decl(),
        BuzzHeadlines::decl(),
        BuzzIssue::decl(),
        PendingProposal::decl(),
        ProposalStatus::decl(),
        TerrainKind::decl(),
        ZoneKind::decl(),
        TileOccupancy::decl(),
        TileCoord::decl(),
        BendDirection::decl(),
        TileSnapshot::decl(),
        OverlayLayer::decl(),
        BuildingPowerInspection::decl(),
        PowerInspection::decl(),
        BuildingWaterInspection::decl(),
        WaterInspection::decl(),
        TileInspection::decl(),
        SatisfactionBreakdown::decl(),
        BuildingInspection::decl(),
        MonthRecord::decl(),
        ConditionAlertKind::decl(),
        ConditionAlert::decl(),
        HudSnapshot::decl(),
        StateFrame::decl(),
        FullSnapshot::decl(),
        MapPresetInfo::decl(),
        NewCityRequest::decl(),
        NewCityResponse::decl(),
        SaveSlotStatus::decl(),
        SaveSlotInfo::decl(),
        FallbackCandidate::decl(),
        SaveSlotList::decl(),
        SlotLoadError::decl(),
        DeleteSlotResponse::decl(),
        SaveGameResponse::decl(),
        LoadGameResponse::decl(),
        SimCommand::decl(),
        r#"type SimCommand = Exclude<ReplayCommand, { type: "ApplyAdvisorDraft" | "ResolveProposal" }>;"#.into(),
        TileRejectReason::decl(),
        RejectedTile::decl(),
        CommandErrorCode::decl(),
        CommandResult::decl(),
        IpcErrorCode::decl(),
        IpcError::decl(),
        AiProviderPreset::decl(),
        AiProviderPresetInfo::decl(),
        AiProviderConfig::decl(),
        AiConfigUpdateRequest::decl(),
        AiConfigView::decl(),
        AiFallbackReason::decl(),
        AiConnectionTestResult::decl(),
        AdvisorFreeQuestionRequest::decl(),
        AdvisorFreeQuestionResponse::decl(),
        AiUsageToday::decl(),
        AiCityQuotaStatus::decl(),
        ReplayEntry::decl(),
    ];

    let mut out = String::new();
    out.push_str("// AUTO-GENERATED BY `cargo run -p sim-protocol --bin export_ts`.\n");
    out.push_str("// 请勿手动编辑本文件；协议变更请在 crates/sim-protocol 中修改后重新导出。\n\n");

    out.push_str(&format!("export const MAP_WIDTH = {MAP_WIDTH} as const;\n"));
    out.push_str(&format!(
        "export const MAP_HEIGHT = {MAP_HEIGHT} as const;\n"
    ));
    out.push_str(&format!(
        "export const TILE_COUNT = {TILE_COUNT} as const;\n"
    ));
    out.push_str(&format!(
        "export const ADVISOR_DRAFT_TICKS = {ADVISOR_DRAFT_TICKS} as const;\n"
    ));
    out.push_str(&format!(
        "export const OVERLAY_HEADER_BYTES = {OVERLAY_HEADER_BYTES} as const;\n\
         export const POWER_OVERLAY_NONE = {POWER_OVERLAY_NONE} as const;\n\
         export const POWER_OVERLAY_UNPOWERED = {POWER_OVERLAY_UNPOWERED} as const;\n\
         export const POWER_OVERLAY_POWERED = {POWER_OVERLAY_POWERED} as const;\n\
         export const POWER_OVERLAY_SOURCE = {POWER_OVERLAY_SOURCE} as const;\n\
         export const WATER_OVERLAY_NONE = {WATER_OVERLAY_NONE} as const;\n\
         export const WATER_OVERLAY_UNWATERED = {WATER_OVERLAY_UNWATERED} as const;\n\
         export const WATER_OVERLAY_WATERED = {WATER_OVERLAY_WATERED} as const;\n\
         export const WATER_OVERLAY_SOURCE = {WATER_OVERLAY_SOURCE} as const;\n"
    ));
    out.push_str(&format!(
        "export const MAX_SAFE_INT = {MAX_SAFE_INT} as const;\n"
    ));
    out.push_str(&format!(
        "export const MIN_SAFE_INT = {MIN_SAFE_INT} as const;\n"
    ));
    out.push_str(&format!(
        "export const SAVE_SCHEMA_VERSION = {SAVE_SCHEMA_VERSION} as const;\n"
    ));
    out.push_str(&format!(
        "export const ENGINE_RULES_VERSION = {ENGINE_RULES_VERSION} as const;\n\n"
    ));

    out.push_str(&format!(
        "export const ROAD_MASK_N = {ROAD_MASK_N} as const;\n"
    ));
    out.push_str(&format!(
        "export const ROAD_MASK_E = {ROAD_MASK_E} as const;\n"
    ));
    out.push_str(&format!(
        "export const ROAD_MASK_S = {ROAD_MASK_S} as const;\n"
    ));
    out.push_str(&format!(
        "export const ROAD_MASK_W = {ROAD_MASK_W} as const;\n\n"
    ));

    out.push_str(&format!(
        "export const TILE_FLAG_CONSTRUCTING = {TILE_FLAG_CONSTRUCTING} as const;\n"
    ));
    out.push_str(&format!(
        "export const TILE_FLAG_NO_POWER = {TILE_FLAG_NO_POWER} as const;\n"
    ));
    out.push_str(&format!(
        "export const TILE_FLAG_NO_WATER = {TILE_FLAG_NO_WATER} as const;\n"
    ));
    out.push_str(&format!(
        "export const TILE_FLAG_STALLED = {TILE_FLAG_STALLED} as const;\n"
    ));
    out.push_str(&format!(
        "export const TILE_FLAG_ABANDONED = {TILE_FLAG_ABANDONED} as const;\n\n"
    ));

    for decl in decls {
        // ts-rs 会在字段注释前留空格，统一去除行尾空白并使用 LF。
        let normalized = decl
            .lines()
            .map(str::trim_end)
            .collect::<Vec<_>>()
            .join("\n");
        let trimmed = normalized.trim();
        if trimmed.starts_with("export ") {
            out.push_str(trimmed);
        } else {
            out.push_str("export ");
            out.push_str(trimmed);
        }
        out.push_str("\n\n");
    }

    // 统一结尾为单一 LF，避免多余空行触发 diff
    while out.ends_with("\n\n") {
        out.pop();
    }
    out
}

#[test]
fn shared_protocol_matches_the_rust_export() {
    assert_eq!(
        build_generated_ts(),
        include_str!("../../../../packages/shared-protocol/src/generated.ts"),
        "请运行 pnpm export-types 同步协议绑定"
    );
}

fn main() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let target_path = manifest_dir
        .join("..")
        .join("..")
        .join("packages")
        .join("shared-protocol")
        .join("src")
        .join("generated.ts");

    if let Some(parent) = target_path.parent() {
        fs::create_dir_all(parent).expect("创建 generated.ts 输出目录失败");
    }

    let content = build_generated_ts();
    fs::write(&target_path, content).expect("写入 generated.ts 失败");
    println!("已导出 TypeScript 协议声明至 {}", target_path.display());
}
