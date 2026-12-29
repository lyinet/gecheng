import { assertProposalVote, type ProposalStatus } from "../../../../packages/shared-protocol/src/bridge";
import { Channel, invoke } from "@tauri-apps/api/core";
import {
  type AdvisorDraftPreview,
  type AdvisorDraftResult,
  type AdvisorFreeQuestionRequest,
  type AdvisorFreeQuestionResponse,
  type AdvisorQueryKind,
  type AiCityQuotaStatus,
  type AiConfigUpdateRequest,
  type AiConfigView,
  type AiConnectionTestResult,
  type AiUsageToday,
  type AdvisorResponse,
  type BuildingInspection,
  type CommandResult,
  type DeleteSlotResponse,
  type FullSnapshot,
  type IpcStats,
  type LoadGameResponse,
  type MapPresetInfo,
  type NewCityRequest,
  type NewCityResponse,
  type OverlayBytes,
  type OverlayLayer,
  type OverlaySnapshot,
  type SaveGameResponse,
  type SaveSlotList,
  type SaveSlotInfo,
  type TileInspection,
  assertDraftId,
  assertOverlayLayer,
  assertPlayerCommand,
  assertTileIndex,
  parseOverlay,
  validateAdvisorPreview,
  validateAdvisorResponse,
  validateAdvisorResult,
  validateBuildingInspection,
  validateTileInspection,
  type SimBridge,
  type SimCommand,
  type SimSpeed,
  type StateFrame,
  type Unsubscribe,
  validateCommandResultSafeIntegers,
  validateFullSnapshotSafeIntegers,
  validateLoadGameResponseSafeIntegers,
  validateSaveGameResponseSafeIntegers,
  validateSaveSlotInfoSafeIntegers,
  validateSaveSlotListSafeIntegers,
  validateStateFrameSafeIntegers,
} from "@gecheng/shared-protocol";
import { validateAiConfigView, validateAiConnectionTest, validateFreeQuestion } from "./ai-validation";
import { queryError } from "./query-error";

/**
 * Tauri 桌面端真实桥接（全前端唯一允许导入 @tauri-apps/api/core 的模块，D-T-01）
 */
export class TauriSimBridge implements SimBridge {
  private readonly stats: IpcStats = {
    mode: "tauri",
    invokeCount: 0,
    dispatchCount: 0,
    fullSnapshotCount: 0,
    stateFrameCount: 0,
    resyncCount: 0,
    lastStateSeq: 0,
    lastCityEpoch: 0,
  };

  public getStats(): IpcStats {
    return { ...this.stats };
  }

  public recordResync(): void {
    this.stats.resyncCount += 1;
  }

  public async getFullSnapshot(): Promise<FullSnapshot> {
    this.stats.invokeCount += 1;
    this.stats.fullSnapshotCount += 1;
    const snapshot = await invoke<FullSnapshot>("sim_get_full_snapshot");
    validateFullSnapshotSafeIntegers(snapshot);
    this.stats.lastCityEpoch = snapshot.city_epoch;
    this.stats.lastStateSeq = snapshot.state_seq;
    return snapshot;
  }

  public async inspectTile(index: number): Promise<TileInspection> {
    assertTileIndex(index);
    this.stats.invokeCount += 1;
    try {
      return validateTileInspection(await invoke<TileInspection>("sim_inspect_tile", { index }));
    } catch (error) {
      throw queryError(error);
    }
  }

  public async inspectBuilding(index: number): Promise<BuildingInspection | null> {
    assertTileIndex(index);
    this.stats.invokeCount += 1;
    try {
      const building = await invoke<BuildingInspection | null>("sim_inspect_building", { index });
      return validateBuildingInspection(building);
    } catch (error) {
      throw queryError(error);
    }
  }

  public async getOverlay(layer: OverlayLayer): Promise<OverlaySnapshot> {
    assertOverlayLayer(layer);
    this.stats.invokeCount += 1;
    try {
      return parseOverlay(await invoke<OverlayBytes>("sim_get_overlay", { layer }));
    } catch (error) {
      throw queryError(error);
    }
  }

  public async dispatch(command: SimCommand): Promise<CommandResult> {
    assertPlayerCommand(command);
    this.stats.invokeCount += 1;
    this.stats.dispatchCount += 1;
    const result = await invoke<CommandResult>("sim_dispatch", { command });
    validateCommandResultSafeIntegers(result);
    return result;
  }

  public async proposalStatus(): Promise<ProposalStatus> {
    this.stats.invokeCount += 1;
    try {
      return await invoke<ProposalStatus>("proposal_status");
    } catch (error) {
      throw queryError(error);
    }
  }

  public async proposalResolve(...args: [number, "a" | "b"]): Promise<CommandResult> {
    assertProposalVote(args);
    const [proposalId, option] = args;
    this.stats.invokeCount += 1;
    try {
      return validateCommandResultSafeIntegers(
        await invoke<CommandResult>("proposal_resolve", { proposalId, option }),
      );
    } catch (error) {
      throw queryError(error);
    }
  }

  public async advisorDiagnose(query: AdvisorQueryKind): Promise<AdvisorResponse> {
    this.stats.invokeCount += 1;
    try {
      return validateAdvisorResponse(
        await invoke<AdvisorResponse>("advisor_diagnose", { query }),
      );
    } catch (error) {
      throw queryError(error);
    }
  }

  public async advisorFreeQuestion(
    request: AdvisorFreeQuestionRequest,
  ): Promise<AdvisorFreeQuestionResponse> {
    this.stats.invokeCount += 1;
    try {
      return validateFreeQuestion(
        await invoke<AdvisorFreeQuestionResponse>("advisor_free_question", { request }),
      );
    } catch (error) {
      throw queryError(error);
    }
  }

  public async diagExport(): ReturnType<SimBridge["diagExport"]> {
    try {
      this.stats.invokeCount += 1;
      const choice = await invoke<{ status?: unknown; path?: unknown }>("diag_choose_export_path");
      if (choice?.status === "cancelled") return { status: "cancelled" };
      if (choice?.status !== "chosen" || typeof choice.path !== "string" || !choice.path.startsWith("/")) {
        throw new Error("诊断包保存位置无效");
      }
      this.stats.invokeCount += 1;
      const bytes = await invoke<number>("diag_export", { targetPath: choice.path });
      if (!Number.isSafeInteger(bytes) || bytes < 0) throw new Error("诊断包大小无效");
      return { status: "saved", bytes };
    } catch (error) {
      throw queryError(error);
    }
  }

  private async invokeAi(command: string, args?: { request: AiConfigUpdateRequest }): Promise<unknown> {
    this.stats.invokeCount += 1;
    try {
      return await invoke(command, args);
    } catch (error) {
      throw queryError(error);
    }
  }

  public async aiGetConfig(): Promise<AiConfigView> {
    return validateAiConfigView(await this.invokeAi("ai_get_config"));
  }

  public async aiSetConfig(request: AiConfigUpdateRequest): Promise<AiConfigView> {
    return validateAiConfigView(await this.invokeAi("ai_set_config", { request }));
  }

  public async aiClearKey(): Promise<AiConfigView> {
    return validateAiConfigView(await this.invokeAi("ai_clear_key"));
  }

  public async aiTestConnection(): Promise<AiConnectionTestResult> {
    return validateAiConnectionTest(await this.invokeAi("ai_test_connection"));
  }

  public async aiUsageToday(): Promise<AiUsageToday> {
    this.stats.invokeCount += 1;
    try {
      return await invoke<AiUsageToday>("ai_usage_today");
    } catch (error) {
      throw queryError(error);
    }
  }

  public async aiCityQuotaStatus(): Promise<AiCityQuotaStatus> {
    this.stats.invokeCount += 1;
    try {
      return await invoke<AiCityQuotaStatus>("ai_city_quota_status");
    } catch (error) {
      throw queryError(error);
    }
  }

  public async advisorPreviewDraft(draftId: number): Promise<AdvisorDraftPreview> {
    assertDraftId(draftId);
    this.stats.invokeCount += 1;
    try {
      return validateAdvisorPreview(
        await invoke<AdvisorDraftPreview>("advisor_preview_draft", { draftId }),
      );
    } catch (error) {
      throw queryError(error);
    }
  }

  public async advisorApplyDraft(draftId: number): Promise<AdvisorDraftResult> {
    assertDraftId(draftId);
    this.stats.invokeCount += 1;
    try {
      return validateAdvisorResult(
        await invoke<AdvisorDraftResult>("advisor_apply_draft", { draftId }),
      );
    } catch (error) {
      throw queryError(error);
    }
  }

  public async advisorIgnoreDraft(draftId: number): Promise<AdvisorDraftResult> {
    assertDraftId(draftId);
    this.stats.invokeCount += 1;
    try {
      return validateAdvisorResult(
        await invoke<AdvisorDraftResult>("advisor_ignore_draft", { draftId }),
      );
    } catch (error) {
      throw queryError(error);
    }
  }

  public async setSpeed(speed: SimSpeed): Promise<StateFrame> {
    this.stats.invokeCount += 1;
    const frame = await invoke<StateFrame>("sim_set_speed", { speed });
    validateStateFrameSafeIntegers(frame);
    this.stats.lastCityEpoch = frame.city_epoch;
    this.stats.lastStateSeq = frame.state_seq;
    return frame;
  }

  public async saveGame(): Promise<SaveGameResponse> {
    this.stats.invokeCount += 1;
    try {
      const response = validateSaveGameResponseSafeIntegers(
        await invoke<SaveGameResponse>("sim_save_game"),
      );
      this.stats.lastCityEpoch = response.city_epoch;
      this.stats.lastStateSeq = response.state_seq;
      return response;
    } catch (error) {
      throw queryError(error);
    }
  }

  public async loadGame(): Promise<LoadGameResponse> {
    this.stats.invokeCount += 1;
    try {
      const response = validateLoadGameResponseSafeIntegers(
        await invoke<LoadGameResponse>("sim_load_game"),
      );
      this.stats.lastCityEpoch = response.snapshot.city_epoch;
      this.stats.lastStateSeq = response.snapshot.state_seq;
      return response;
    } catch (error) {
      throw queryError(error);
    }
  }

  public async listMapPresets(): Promise<MapPresetInfo[]> {
    this.stats.invokeCount += 1;
    try {
      return await invoke<MapPresetInfo[]>("sim_list_map_presets");
    } catch (error) {
      throw queryError(error);
    }
  }

  public async newCity(request: NewCityRequest): Promise<NewCityResponse> {
    this.stats.invokeCount += 1;
    try {
      const response = await invoke<NewCityResponse>("sim_new_city", { request });
      validateFullSnapshotSafeIntegers(response.snapshot);
      this.stats.lastCityEpoch = response.snapshot.city_epoch;
      this.stats.lastStateSeq = response.snapshot.state_seq;
      return response;
    } catch (error) {
      throw queryError(error);
    }
  }

  public async getSaveSlotInfo(): Promise<SaveSlotInfo> {
    this.stats.invokeCount += 1;
    try {
      return validateSaveSlotInfoSafeIntegers(
        await invoke<SaveSlotInfo>("sim_get_save_slot_info"),
      );
    } catch (error) {
      throw queryError(error);
    }
  }

  public async listSaveSlots(): Promise<SaveSlotList> {
    this.stats.invokeCount += 1;
    try {
      return validateSaveSlotListSafeIntegers(
        await invoke<SaveSlotList>("sim_list_save_slots"),
      );
    } catch (error) {
      throw queryError(error);
    }
  }

  public async saveSlot(slot: string): Promise<SaveGameResponse> {
    this.stats.invokeCount += 1;
    try {
      const response = validateSaveGameResponseSafeIntegers(
        await invoke<SaveGameResponse>("sim_save_slot", { slot }),
      );
      this.stats.lastCityEpoch = response.city_epoch;
      this.stats.lastStateSeq = response.state_seq;
      return response;
    } catch (error) {
      throw queryError(error);
    }
  }

  public async loadSlot(slot: string): Promise<LoadGameResponse> {
    this.stats.invokeCount += 1;
    try {
      const response = validateLoadGameResponseSafeIntegers(
        await invoke<LoadGameResponse>("sim_load_slot", { slot }),
      );
      this.stats.lastCityEpoch = response.snapshot.city_epoch;
      this.stats.lastStateSeq = response.snapshot.state_seq;
      return response;
    } catch (error) {
      throw queryError(error);
    }
  }

  public async deleteSaveSlot(slot: string): Promise<DeleteSlotResponse> {
    this.stats.invokeCount += 1;
    try {
      return await invoke<DeleteSlotResponse>("sim_delete_save_slot", { slot });
    } catch (error) {
      throw queryError(error);
    }
  }

  public async hasUnsavedProgress(): Promise<boolean> {
    this.stats.invokeCount += 1;
    try {
      return await invoke<boolean>("sim_has_unsaved_progress");
    } catch (error) {
      throw queryError(error);
    }
  }

  public async subscribeState(onFrame: (frame: StateFrame) => void): Promise<Unsubscribe> {
    this.stats.invokeCount += 1;
    let active = true;
    const channel = new Channel<StateFrame>();
    channel.onmessage = (frame) => {
      if (!active) return;
      validateStateFrameSafeIntegers(frame);
      this.stats.stateFrameCount += 1;
      this.stats.lastCityEpoch = frame.city_epoch;
      this.stats.lastStateSeq = frame.state_seq;
      onFrame(frame);
    };
    const subscriptionId = await invoke<number>("sim_subscribe_state", { onFrame: channel });
    return () => {
      active = false;
      void invoke("sim_unsubscribe_state", { subscriptionId }).catch(() => {
        // 窗口销毁时忽略取消订阅异常
      });
    };
  }
}
