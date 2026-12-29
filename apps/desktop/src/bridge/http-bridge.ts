import { assertProposalVote, type ProposalStatus } from "../../../../packages/shared-protocol/src/bridge";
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
  type SaveSlotList,
  type IpcStats,
  type LoadGameResponse,
  type MapPresetInfo,
  type NewCityRequest,
  type NewCityResponse,
  type OverlayLayer,
  type OverlaySnapshot,
  type SaveGameResponse,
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

/** 帧轮询间隔（毫秒）：桌面端走 Tauri Channel 直推，浏览器模式靠轮询补齐，100 ms 足够验收手感 */
const FRAME_POLL_INTERVAL_MS = 100;

/** 服务端 sim_dispatch 的响应外壳：Tauri 端只回结果并广播帧，HTTP 端把同一帧顺带带回 */
interface DispatchResponse {
  result: CommandResult;
  frame: StateFrame | null;
}

interface FramesResponse {
  frames: StateFrame[];
  latest_state_seq: number;
}

/**
 * 浏览器模式真实桥接：经 Vite 代理调用本机 sim_http 服务的同一个 Rust 内核
 * （SimService，与 Tauri 桌面端共用同一条执行路径），不经 Mock、不经 Tauri IPC。
 * 仅当 URL 带 `?backend=http` 且非 Tauri 运行时由 create-bridge 选中。
 */
export class HttpSimBridge implements SimBridge {
  private pollGeneration = 0;
  private readonly stats: IpcStats = {
    mode: "http",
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
    const snapshot = await this.post<FullSnapshot>("/api/sim_get_full_snapshot", {});
    validateFullSnapshotSafeIntegers(snapshot);
    this.stats.lastCityEpoch = snapshot.city_epoch;
    this.stats.lastStateSeq = snapshot.state_seq;
    return snapshot;
  }

  public async inspectTile(index: number): Promise<TileInspection> {
    assertTileIndex(index);
    this.stats.invokeCount += 1;
    const response = await this.query("/api/sim_inspect_tile", { index }, "application/json");
    return validateTileInspection(await response.json());
  }

  public async inspectBuilding(index: number): Promise<BuildingInspection | null> {
    assertTileIndex(index);
    this.stats.invokeCount += 1;
    const response = await this.query("/api/sim_inspect_building", { index }, "application/json");
    return validateBuildingInspection(await response.json());
  }

  public async getOverlay(layer: OverlayLayer): Promise<OverlaySnapshot> {
    assertOverlayLayer(layer);
    this.stats.invokeCount += 1;
    const response = await this.query("/api/sim_get_overlay", { layer }, "application/octet-stream");
    return parseOverlay(await response.arrayBuffer());
  }

  public async dispatch(command: SimCommand): Promise<CommandResult> {
    assertPlayerCommand(command);
    this.stats.invokeCount += 1;
    this.stats.dispatchCount += 1;
    const response = await this.post<DispatchResponse>("/api/sim_dispatch", { command });
    const result = validateCommandResultSafeIntegers(response.result);
    // 服务端已把帧放入帧缓冲，subscribeState 的轮询会按 seq 顺序送达（同一条路径，不重复直推）
    return result;
  }

  public async proposalStatus(): Promise<ProposalStatus> {
    this.stats.invokeCount += 1;
    return this.post<ProposalStatus>("/api/proposal_status", {});
  }

  public async proposalResolve(...args: [number, "a" | "b"]): Promise<CommandResult> {
    assertProposalVote(args);
    const [proposal_id, option] = args;
    this.stats.invokeCount += 1;
    return validateCommandResultSafeIntegers(
      await this.post<CommandResult>("/api/proposal_resolve", { proposal_id, option }),
    );
  }

  public async advisorDiagnose(query: AdvisorQueryKind): Promise<AdvisorResponse> {
    this.stats.invokeCount += 1;
    return validateAdvisorResponse(
      await this.post<AdvisorResponse>("/api/advisor_diagnose", { query }),
    );
  }

  public async advisorFreeQuestion(
    request: AdvisorFreeQuestionRequest,
  ): Promise<AdvisorFreeQuestionResponse> {
    this.stats.invokeCount += 1;
    return validateFreeQuestion(
      await this.post<AdvisorFreeQuestionResponse>("/api/advisor_free_question", request),
    );
  }

  public async diagExport(): ReturnType<SimBridge["diagExport"]> {
    this.stats.invokeCount += 1;
    const result = await this.post<{ status?: unknown; bytes?: unknown }>("/api/diag_export", {});
    if (result?.status === "cancelled") return { status: "cancelled" };
    if (
      result?.status === "saved" &&
      typeof result.bytes === "number" &&
      Number.isSafeInteger(result.bytes) &&
      result.bytes >= 0
    ) {
      return { status: "saved", bytes: result.bytes };
    }
    throw new Error("诊断包导出响应无效");
  }

  public async aiGetConfig(): Promise<AiConfigView> {
    this.stats.invokeCount += 1;
    return validateAiConfigView(await this.post<unknown>("/api/ai_get_config", {}));
  }

  public async aiSetConfig(request: AiConfigUpdateRequest): Promise<AiConfigView> {
    this.stats.invokeCount += 1;
    return validateAiConfigView(await this.post<unknown>("/api/ai_set_config", request));
  }

  public async aiClearKey(): Promise<AiConfigView> {
    this.stats.invokeCount += 1;
    return validateAiConfigView(await this.post<unknown>("/api/ai_clear_key", {}));
  }

  public async aiTestConnection(): Promise<AiConnectionTestResult> {
    this.stats.invokeCount += 1;
    return validateAiConnectionTest(await this.post<unknown>("/api/ai_test_connection", {}));
  }

  public async aiUsageToday(): Promise<AiUsageToday> {
    this.stats.invokeCount += 1;
    return this.post<AiUsageToday>("/api/ai_usage_today", {});
  }

  public async aiCityQuotaStatus(): Promise<AiCityQuotaStatus> {
    this.stats.invokeCount += 1;
    return this.post<AiCityQuotaStatus>("/api/ai_city_quota_status", {});
  }

  public async advisorPreviewDraft(draftId: number): Promise<AdvisorDraftPreview> {
    assertDraftId(draftId);
    this.stats.invokeCount += 1;
    return validateAdvisorPreview(
      await this.post<AdvisorDraftPreview>("/api/advisor_preview_draft", { draft_id: draftId }),
    );
  }

  public async advisorApplyDraft(draftId: number): Promise<AdvisorDraftResult> {
    assertDraftId(draftId);
    this.stats.invokeCount += 1;
    return validateAdvisorResult(
      await this.post<AdvisorDraftResult>("/api/advisor_apply_draft", { draft_id: draftId }),
    );
  }

  public async advisorIgnoreDraft(draftId: number): Promise<AdvisorDraftResult> {
    assertDraftId(draftId);
    this.stats.invokeCount += 1;
    return validateAdvisorResult(
      await this.post<AdvisorDraftResult>("/api/advisor_ignore_draft", { draft_id: draftId }),
    );
  }

  public async setSpeed(speed: SimSpeed): Promise<StateFrame> {
    this.stats.invokeCount += 1;
    const frame = validateStateFrameSafeIntegers(
      await this.post<StateFrame>("/api/sim_set_speed", { speed }),
    );
    this.stats.lastCityEpoch = frame.city_epoch;
    this.stats.lastStateSeq = frame.state_seq;
    return frame;
  }

  public async saveGame(): Promise<SaveGameResponse> {
    this.stats.invokeCount += 1;
    const response = validateSaveGameResponseSafeIntegers(
      await this.post<SaveGameResponse>("/api/sim_save_game", {}),
    );
    this.stats.lastCityEpoch = response.city_epoch;
    this.stats.lastStateSeq = response.state_seq;
    return response;
  }

  public async loadGame(): Promise<LoadGameResponse> {
    this.stats.invokeCount += 1;
    const response = validateLoadGameResponseSafeIntegers(
      await this.post<LoadGameResponse>("/api/sim_load_game", {}),
    );
    this.pollGeneration += 1;
    this.stats.lastCityEpoch = response.snapshot.city_epoch;
    this.stats.lastStateSeq = response.snapshot.state_seq;
    return response;
  }

  public async listMapPresets(): Promise<MapPresetInfo[]> {
    this.stats.invokeCount += 1;
    return this.get<MapPresetInfo[]>("/api/sim_list_map_presets");
  }

  public async newCity(request: NewCityRequest): Promise<NewCityResponse> {
    this.stats.invokeCount += 1;
    const response = await this.post<NewCityResponse>("/api/sim_new_city", request);
    validateFullSnapshotSafeIntegers(response.snapshot);
    this.pollGeneration += 1;
    this.stats.lastCityEpoch = response.snapshot.city_epoch;
    this.stats.lastStateSeq = response.snapshot.state_seq;
    return response;
  }

  public async getSaveSlotInfo(): Promise<SaveSlotInfo> {
    this.stats.invokeCount += 1;
    return validateSaveSlotInfoSafeIntegers(
      await this.get<SaveSlotInfo>("/api/sim_save_slot_info"),
    );
  }

  public async listSaveSlots(): Promise<SaveSlotList> {
    this.stats.invokeCount += 1;
    return validateSaveSlotListSafeIntegers(
      await this.get<SaveSlotList>("/api/sim_list_save_slots"),
    );
  }

  public async saveSlot(slot: string): Promise<SaveGameResponse> {
    this.stats.invokeCount += 1;
    const response = validateSaveGameResponseSafeIntegers(
      await this.post<SaveGameResponse>("/api/sim_save_slot", { slot }),
    );
    this.stats.lastCityEpoch = response.city_epoch;
    this.stats.lastStateSeq = response.state_seq;
    return response;
  }

  public async loadSlot(slot: string): Promise<LoadGameResponse> {
    this.stats.invokeCount += 1;
    const response = validateLoadGameResponseSafeIntegers(
      await this.post<LoadGameResponse>("/api/sim_load_slot", { slot }),
    );
    this.pollGeneration += 1;
    this.stats.lastCityEpoch = response.snapshot.city_epoch;
    this.stats.lastStateSeq = response.snapshot.state_seq;
    return response;
  }

  public async deleteSaveSlot(slot: string): Promise<DeleteSlotResponse> {
    this.stats.invokeCount += 1;
    return this.post<DeleteSlotResponse>("/api/sim_delete_save_slot", { slot });
  }

  public async hasUnsavedProgress(): Promise<boolean> {
    this.stats.invokeCount += 1;
    return this.get<boolean>("/api/sim_has_unsaved_progress");
  }

  public async subscribeState(onFrame: (frame: StateFrame) => void): Promise<Unsubscribe> {
    this.stats.invokeCount += 1;
    let active = true;
    let lastSeq = 0;
    let lastEpoch = 0;
    let generation = this.pollGeneration;
    let polling = false;

    const poll = async (): Promise<void> => {
      if (!active || polling) return;
      polling = true;
      try {
        if (generation !== this.pollGeneration) {
          generation = this.pollGeneration;
          lastSeq = 0;
          lastEpoch = this.stats.lastCityEpoch;
        }
        const response = await this.get<FramesResponse>(
          `/api/sim_frames?after_seq=${lastSeq}`,
        );
        for (const rawFrame of response.frames) {
          if (!active) break;
          const frame = validateStateFrameSafeIntegers(rawFrame);
          if (frame.city_epoch !== lastEpoch) {
            lastEpoch = frame.city_epoch;
            lastSeq = 0;
          }
          if (frame.state_seq <= lastSeq) continue;
          lastSeq = frame.state_seq;
          this.stats.stateFrameCount += 1;
          this.stats.lastCityEpoch = frame.city_epoch;
          this.stats.lastStateSeq = frame.state_seq;
          onFrame(frame);
        }
      } catch {
        // 服务暂不可用时静默重试下一轮；页面操作会经 getFullSnapshot 报错暴露真问题
      } finally {
        polling = false;
      }
    };

    void poll();
    const timer = window.setInterval(() => {
      void poll();
    }, FRAME_POLL_INTERVAL_MS);

    return () => {
      active = false;
      window.clearInterval(timer);
    };
  }

  private async get<T>(path: string): Promise<T> {
    const response = await this.request(path, { headers: { Accept: "application/json" } });
    return this.readJson<T>(response);
  }

  private async post<T>(path: string, body: unknown): Promise<T> {
    const response = await this.postResponse(path, body, "application/json");
    return this.readJson<T>(response);
  }

  private async query(path: string, body: unknown, accept: string): Promise<Response> {
    const response = await this.postResponse(path, body, accept);
    if (!response.ok) throw queryError(await response.json());
    return response;
  }

  private postResponse(path: string, body: unknown, accept: string): Promise<Response> {
    return this.request(path, {
      method: "POST",
      headers: { "Content-Type": "application/json", Accept: accept },
      body: JSON.stringify(body),
    });
  }

  private async request(path: string, init: RequestInit): Promise<Response> {
    try {
      return await fetch(path, init);
    } catch {
      throw new Error("连不上真内核服务（sim_http）：请确认已用 pnpm dev:browser 启动浏览器模式");
    }
  }

  private async readJson<T>(response: Response): Promise<T> {
    const payload = (await response.json()) as T & { message?: string };
    if (!response.ok) {
      const detail =
        typeof payload?.message === "string" ? payload.message : `HTTP ${response.status}`;
      const error = queryError(payload);
      if (error.message === "查询失败") {
        throw new Error(`真内核服务返回错误：${detail}`);
      }
      throw error;
    }
    return payload;
  }
}
