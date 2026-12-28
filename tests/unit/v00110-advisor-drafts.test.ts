import { afterEach, describe, expect, expectTypeOf, it, vi } from "vitest";
import {
  ADVISOR_DRAFT_TICKS, MockSimBridge,
  type AdvisorDraft, type HudSnapshot, type ReplayCommand, type SimBridge, type SimCommand,
  type StateFrame,
} from "@gecheng/shared-protocol";
import { createSimBridge } from "../../apps/desktop/src/bridge/create-bridge";
import { HttpSimBridge } from "../../apps/desktop/src/bridge/http-bridge";
import { TauriSimBridge } from "../../apps/desktop/src/bridge/tauri-bridge";

const query = "diagnose_bottleneck";
const bankrupt = () => new MockSimBridge({ scenario: "empty_funds" });

async function draft(bridge: SimBridge): Promise<AdvisorDraft> {
  const response = await bridge.advisorDiagnose(query);
  expect(response.drafts).toHaveLength(1);
  return response.drafts[0]!;
}

async function publish(bridge: MockSimBridge, values: Partial<HudSnapshot>) {
  const snapshot = await bridge.getFullSnapshot();
  bridge.controller.emitStateFrame({
    city_epoch: snapshot.city_epoch,
    state_seq: snapshot.state_seq + 1,
    hud: { ...snapshot.hud, ...values },
    overlay_rev: snapshot.overlay_rev,
    dirty_tiles: [],
  });
}

afterEach(() => vi.unstubAllGlobals());

describe("0.0.11.0 顾问草案 MockSimBridge", () => {
  it("诊断与预览只读，返回卡片与登记表隔离，双击只执行一次并发一帧", async () => {
    const bridge = bankrupt();
    const frames: StateFrame[] = [];
    await bridge.subscribeState((frame) => frames.push(frame));
    const before = await bridge.getFullSnapshot();
    const card = await draft(bridge);
    const id = card.draft_id;
    expect(card).toMatchObject({
      city_epoch: before.city_epoch, rule_id: "A01", status: "pending",
      created_tick: 0, expires_at_tick: 900,
    });
    card.actions.taxes!.residential = 0;
    card.actions.budget!.power = 0;
    card.status = "ignored";
    const preview = await bridge.advisorPreviewDraft(id);
    expect(preview.status).toBe("pending");
    expect(preview.changes).toEqual([
      { field: "tax_r", before: 9, after: 11 },
      { field: "tax_c", before: 9, after: 11 },
      { field: "tax_i", before: 9, after: 11 },
      { field: "budget_power", before: 100, after: 70 },
      { field: "budget_water", before: 100, after: 70 },
    ]);
    expect(await bridge.getFullSnapshot()).toEqual(before);
    expect(await bridge.hasUnsavedProgress()).toBe(false);
    expect(frames).toHaveLength(0);

    const [accepted, repeated] = await Promise.all([
      bridge.advisorApplyDraft(id), bridge.advisorApplyDraft(id),
    ]);
    expect(accepted).toMatchObject({
      type: "Applied", command: { ok: true, command_id: 1, state_seq: 1, city_epoch: before.city_epoch },
    });
    expect(repeated).toEqual({ type: "Rejected", status: "applied" });
    expect(await bridge.advisorIgnoreDraft(id)).toEqual(repeated);
    expect((await bridge.advisorPreviewDraft(id)).status).toBe("applied");
    expect(frames).toHaveLength(1);
    expect(frames[0]).toMatchObject({
      state_seq: 1, dirty_tiles: [],
      hud: { tax_r: 11, tax_c: 11, tax_i: 11, budget_power: 70, budget_water: 70 },
    });
    expect((await bridge.getFullSnapshot()).hud).toEqual(frames[0]!.hud);
    expect(await bridge.hasUnsavedProgress()).toBe(true);
  });

  it("忽略不推帧、不改变存档基线，之后确认或再次忽略都被拒绝", async () => {
    const bridge = bankrupt();
    const listener = vi.fn();
    await bridge.subscribeState(listener);
    const before = await bridge.getFullSnapshot();
    const id = (await draft(bridge)).draft_id;
    expect(await bridge.advisorIgnoreDraft(id)).toEqual({ type: "Ignored" });
    expect((await bridge.advisorPreviewDraft(id)).status).toBe("ignored");
    const rejected = { type: "Rejected", status: "ignored" };
    expect(await bridge.advisorApplyDraft(id)).toEqual(rejected);
    expect(await bridge.advisorIgnoreDraft(id)).toEqual(rejected);
    expect(listener).not.toHaveBeenCalled();
    expect(await bridge.getFullSnapshot()).toEqual(before);
    expect(await bridge.hasUnsavedProgress()).toBe(false);
  });

  it("最新 HUD 提供原值，目标值固定且省略项保留玩家的修改", async () => {
    const bridge = bankrupt();
    await publish(bridge, { tax_r: 19, tax_c: 20, tax_i: 0, budget_water: 70 });
    const id = (await draft(bridge)).draft_id;
    await publish(bridge, { tax_r: 4, tax_c: 8, budget_power: 55, budget_water: 88 });
    expect((await bridge.advisorPreviewDraft(id)).changes).toEqual([
      { field: "tax_r", before: 4, after: 20 },
      { field: "tax_i", before: 0, after: 2 },
      { field: "budget_power", before: 55, after: 70 },
    ]);
    await bridge.advisorApplyDraft(id);
    expect((await bridge.getFullSnapshot()).hud).toMatchObject({
      tax_r: 20, tax_c: 8, tax_i: 2, budget_power: 70, budget_water: 88,
    });
  });

  it("以创建 Tick 为起点，+899 可执行，+900 自动过期", async () => {
    const bridge = bankrupt();
    await publish(bridge, { tick: 123 });
    const first = await draft(bridge);
    const second = await draft(bridge);
    expect(ADVISOR_DRAFT_TICKS).toBe(900);
    expect(second.draft_id).toBeGreaterThan(first.draft_id);
    expect(second.expires_at_tick).toBe(1023);
    await publish(bridge, { tick: 1022 });
    expect((await bridge.advisorPreviewDraft(second.draft_id)).status).toBe("pending");
    expect((await bridge.advisorApplyDraft(first.draft_id)).type).toBe("Applied");
    await publish(bridge, { tick: 1023 });
    const before = await bridge.getFullSnapshot();
    const rejected = { type: "Rejected", status: "expired" };
    expect(await bridge.advisorApplyDraft(second.draft_id)).toEqual(rejected);
    expect(await bridge.advisorIgnoreDraft(second.draft_id)).toEqual(rejected);
    expect((await bridge.advisorPreviewDraft(second.draft_id)).status).toBe("expired");
    expect((await bridge.advisorPreviewDraft(first.draft_id)).status).toBe("applied");
    expect(await bridge.getFullSnapshot()).toEqual(before);
  });

  it("读档、新建、重置、跨纪元帧清空草案，旧 ID 不能命中新卡", async () => {
    const bridge = bankrupt();
    const invalid = async (id: number) => {
      expect(await bridge.advisorPreviewDraft(id)).toEqual({ draft_id: id, status: "invalid", changes: [] });
      expect(await bridge.advisorApplyDraft(id)).toEqual({ type: "Rejected", status: "invalid" });
    };
    const saved = await draft(bridge);
    await bridge.saveSlot("slot-1");
    await expect(bridge.loadSlot("slot-2")).rejects.toMatchObject({ code: "save_not_found" });
    expect((await bridge.advisorPreviewDraft(saved.draft_id)).status).toBe("pending");
    await bridge.loadSlot("slot-1");
    const loaded = await draft(bridge);
    expect(loaded.draft_id).toBeGreaterThan(saved.draft_id);
    await invalid(saved.draft_id);
    await bridge.newCity({ city_name: "新城", map_id: "plain" });
    await invalid(loaded.draft_id);
    expect((await bridge.advisorDiagnose(query)).drafts).toEqual([]);
    await bridge.loadGame();
    const old = await draft(bridge);
    bridge.controller.reset({ treasuryCents: 0 });
    const fresh = await draft(bridge);
    expect(fresh.draft_id).toBeGreaterThan(old.draft_id);
    await invalid(old.draft_id);
    const snapshot = await bridge.getFullSnapshot();
    bridge.controller.emitStateFrame({
      city_epoch: snapshot.city_epoch + 1, state_seq: 0, overlay_rev: 0, hud: snapshot.hud, dirty_tiles: [],
    });
    await invalid(fresh.draft_id);
  });

  it("连续亏损的 A02 卡只改拨款", async () => {
    const bridge = new MockSimBridge();
    await publish(bridge, {
      monthly_records: [1, 2].map((month) => ({
        year: 1, month, residential_tax_cents: 0, commercial_tax_cents: 0,
        industrial_tax_cents: 0, ai_tax_cents: 0, road_upkeep_cents: 100, net_cents: -100,
      })),
    });
    const card = await draft(bridge);
    expect(card.rule_id).toBe("A02");
    expect(card.actions.taxes).toBeUndefined();
    await bridge.advisorApplyDraft(card.draft_id);
    expect((await bridge.getFullSnapshot()).hud).toMatchObject({
      budget_power: 80, budget_water: 80, tax_r: 9, tax_c: 9, tax_i: 9,
    });
  });
});

describe("0.0.11.0 顾问桥接", () => {
  it("内部指令只出现在回放类型中，非法 ID 和伪造指令不会发送", async () => {
    type Internal = { type: "ApplyAdvisorDraft" };
    expectTypeOf<Extract<SimCommand, Internal>>().toBeNever();
    expectTypeOf<Extract<ReplayCommand, Internal>["draft_id"]>().toEqualTypeOf<number>();
    const forged = { type: "ApplyAdvisorDraft", draft_id: 1, actions: {} } as unknown as SimCommand;
    const invoke = vi.fn();
    const fetch = vi.fn();
    vi.stubGlobal("window", { __TAURI_INTERNALS__: { invoke } });
    vi.stubGlobal("fetch", fetch);
    for (const bridge of [bankrupt(), new TauriSimBridge(), new HttpSimBridge()]) {
      await expect(bridge.dispatch(forged)).rejects.toThrow(TypeError);
      for (const id of [-1, 0.5, 2 ** 53, NaN]) {
        await expect(bridge.advisorPreviewDraft(id)).rejects.toThrow(RangeError);
        await expect(bridge.advisorApplyDraft(id)).rejects.toThrow(RangeError);
        await expect(bridge.advisorIgnoreDraft(id)).rejects.toThrow(RangeError);
      }
    }
    expect(invoke).not.toHaveBeenCalled();
    expect(fetch).not.toHaveBeenCalled();
  });

  it.each([HttpSimBridge, TauriSimBridge])("%s 只发送问题或 ID，并复核响应安全整数", async (Bridge) => {
    const invoke = vi.fn();
    const fetch = vi.fn();
    vi.stubGlobal("window", { __TAURI_INTERNALS__: { invoke } });
    vi.stubGlobal("fetch", fetch);
    const bridge = new Bridge();
    function reply(value: unknown) {
      invoke.mockResolvedValue(value);
      fetch.mockImplementation(async () => Response.json(value));
    }
    function checkRequest(name: string, args: object) {
      if (bridge instanceof HttpSimBridge) {
        expect(fetch).toHaveBeenLastCalledWith("/api/" + name, expect.objectContaining({
          method: "POST", body: JSON.stringify(args),
        }));
      } else {
        expect(invoke.mock.lastCall?.slice(0, 2)).toEqual([name, args]);
      }
    }
    const mock = bankrupt();
    const response = await mock.advisorDiagnose(query);
    const id = response.drafts[0]!.draft_id;
    const args = bridge instanceof HttpSimBridge ? { draft_id: id } : { draftId: id };
    reply(response);
    expect(await bridge.advisorDiagnose(query)).toEqual(response);
    checkRequest("advisor_diagnose", { query });
    const preview = await mock.advisorPreviewDraft(id);
    reply(preview);
    expect(await bridge.advisorPreviewDraft(id)).toEqual(preview);
    checkRequest("advisor_preview_draft", args);
    const result = await mock.advisorApplyDraft(id);
    reply(result);
    expect(await bridge.advisorApplyDraft(id)).toEqual(result);
    checkRequest("advisor_apply_draft", args);
    const rejection = await mock.advisorIgnoreDraft(id);
    reply(rejection);
    expect(await bridge.advisorIgnoreDraft(id)).toEqual(rejection);
    checkRequest("advisor_ignore_draft", args);
    expect(bridge.getStats().invokeCount).toBe(4);
    response.drafts[0]!.expires_at_tick = 2 ** 53;
    reply(response);
    await expect(bridge.advisorDiagnose(query)).rejects.toThrow(RangeError);
    if (result.type !== "Applied") throw new Error("需要成功回执");
    reply({ ...result, command: { ...result.command, command_id: 2 ** 53 } });
    await expect(bridge.advisorApplyDraft(id)).rejects.toThrow(RangeError);
  });

  it("Mock 包装器只统计显式调用，推帧不产生额外调用", async () => {
    vi.stubGlobal("window", { location: { search: "?e2e=1&scenario=empty_funds" } });
    vi.stubGlobal("__SIMCITY_DISPLAY_VERSION__", "test");
    const { bridge, getIpcStats } = createSimBridge();
    const listener = vi.fn();
    const unsubscribe = await bridge.subscribeState(listener);
    const before = getIpcStats().invokeCount;
    const id = (await draft(bridge)).draft_id;
    await bridge.advisorPreviewDraft(id);
    await bridge.advisorApplyDraft(id);
    await bridge.advisorIgnoreDraft(id);
    expect(listener).toHaveBeenCalledTimes(1);
    expect(getIpcStats()).toMatchObject({ invokeCount: before + 4, stateFrameCount: 1 });
    unsubscribe();
  });
});
