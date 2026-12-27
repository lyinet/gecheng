import type {
  CommandResult,
  FullSnapshot,
  HudSnapshot,
  OverlayLayer,
  TileInspection,
  SimCommand,
  SimSpeed,
  StateFrame,
  TileSnapshot,
} from "./generated";
import { MAP_HEIGHT, MAP_WIDTH, TILE_COUNT } from "./generated";
import {
  assertOverlayLayer,
  assertSafeInteger,
  assertTileIndex,
  validateTileInspection,
  type MockSimBridgeController,
  type PowerOverlay,
  type SimBridge,
  type Unsubscribe,
} from "./bridge";

/** 默认开局国库：¥50,000（单位：分，仅用于场景初始快照注入） */
const DEFAULT_TREASURY_CENTS = 5_000_000;

export interface MockSimBridgeOptions {
  /** 预设场景名（可通过 URL 参数 ?e2e=1&scenario=low_funds 传入） */
  scenario?: "default" | "low_funds" | "empty_funds";
  /** 显式覆盖初始国库（单位：分） */
  initialTreasuryCents?: number;
  /** 展示版本号（默认 0.0.0.1） */
  displayVersion?: string;
  /** 城市 ID（默认 e2e-city） */
  cityId?: string;
}

function createInitialTiles(): TileSnapshot[] {
  const tiles: TileSnapshot[] = new Array<TileSnapshot>(TILE_COUNT);
  for (let i = 0; i < TILE_COUNT; i += 1) {
    tiles[i] = {
      index: i,
      terrain: "plain",
      occupancy: "empty",
      zone: null,
      def_id: null,
      level: 0,
      building_id: null,
      is_anchor: false,
      road_mask: 0,
      flags: 0,
      rotation: 0,
    };
  }
  return tiles;
}

function resolveScenarioTreasury(options: MockSimBridgeOptions): number {
  if (typeof options.initialTreasuryCents === "number") {
    return options.initialTreasuryCents;
  }
  if (options.scenario === "empty_funds") {
    return 0;
  }
  if (options.scenario === "low_funds") {
    return 5_000;
  }
  return DEFAULT_TREASURY_CENTS;
}

/**
 * 薄桩内存模拟桥接（D-T-16、tech-architecture §10.2）：
 * 仅负责注入初始场景、透传测试预置的 CommandResult 与手动推送的 StateFrame；
 * 严禁在 TypeScript 侧复写任何模拟规则（不扣款、不校验占用/余额、不计算道路掩码）。
 */
export class MockSimBridge implements SimBridge {
  private cityId: string;
  private displayVersion: string;
  private cityEpoch = 1;
  private stateSeq = 0;
  private commandSeq = 0;
  private overlayRev = 0;
  private speed: SimSpeed = "paused";
  private treasuryCents: number;
  private tiles: TileSnapshot[];
  private listeners = new Set<(frame: StateFrame) => void>();
  private inspection: TileInspection | null = null;
  private overlay: PowerOverlay | null = null;
  private nextOverride:
    | CommandResult
    | ((command: SimCommand, current: FullSnapshot) => CommandResult)
    | null = null;

  public readonly controller: MockSimBridgeController;

  constructor(options: MockSimBridgeOptions = {}) {
    this.cityId = options.cityId ?? "e2e-city";
    this.displayVersion = options.displayVersion ?? "0.0.0.1";
    this.treasuryCents = resolveScenarioTreasury(options);
    this.tiles = createInitialTiles();

    this.controller = {
      setNextCommandResult: (override) => {
        this.nextOverride = override;
      },
      setTileInspection: (value) => {
        this.inspection = structuredClone(value);
      },
      setPowerOverlay: (value) => {
        if (value && !(value.cells instanceof Uint8Array)) {
          throw new TypeError("电力图层 cells 必须是 Uint8Array");
        }
        if (value && value.cells.length !== TILE_COUNT) {
          throw new RangeError(`电力图层需要 ${TILE_COUNT} 格`);
        }
        if (value) assertSafeInteger(value.state_seq, "PowerOverlay.state_seq");
        this.overlay = structuredClone(value);
      },
      emitStateFrame: (frame) => {
        this.emitFrame(frame);
      },
      reset: (resetOpts) => {
        this.cityEpoch = resetOpts?.cityEpoch ?? this.cityEpoch + 1;
        this.stateSeq = 0;
        this.commandSeq = 0;
        this.overlayRev = 0;
        this.speed = "paused";
        this.treasuryCents = resetOpts?.treasuryCents ?? DEFAULT_TREASURY_CENTS;
        this.tiles = createInitialTiles();
        this.nextOverride = null;
        this.inspection = null;
        this.overlay = null;
      },
    };
  }

  private buildHud(): HudSnapshot {
    return {
      tick: 0,
      year: 1,
      month: 1,
      day: 1,
      speed: this.speed,
      treasury_cents: this.treasuryCents,
      last_month_net_cents: 0,
      // 薄桩只注入不计算：默认空月度表，注入帧原样透传（含三数对不上的故意注入）
      monthly_records: [],
      population: 0,
      // 失业率薄桩默认 0（v0.0.1.0，D-T-49）：注入帧原样透传，前端只显示不计算
      unemployment_bp: 0,
      happiness_avg: null,
      demand_r: 0,
      demand_c: 0,
      demand_i: 0,
      power_supply: 0,
      power_demand: 0,
      power_outage: false,
      water_supply: 0,
      water_demand: 0,
      water_outage: false,
      alerts_count: 0,
      milestone_mask: 0,
      pending_proposals: 0,
      ai_mode: "local_rule",
    };
  }

  private buildFullSnapshotSync(): FullSnapshot {
    return {
      city_id: this.cityId,
      city_epoch: this.cityEpoch,
      state_seq: this.stateSeq,
      overlay_rev: this.overlayRev,
      display_version: this.displayVersion,
      map_width: MAP_WIDTH,
      map_height: MAP_HEIGHT,
      hud: this.buildHud(),
      tiles: this.tiles.map((t) => ({ ...t })),
    };
  }

  private emitFrame(frame: StateFrame): void {
    for (const listener of this.listeners) {
      listener(frame);
    }
  }

  async getFullSnapshot(): Promise<FullSnapshot> {
    return this.buildFullSnapshotSync();
  }

  async inspectTile(index: number): Promise<TileInspection> {
    assertTileIndex(index);
    if (this.inspection?.index === index) return structuredClone(validateTileInspection(this.inspection));
    return { city_epoch: this.cityEpoch, state_seq: this.stateSeq, index, power: null, water: null };
  }

  async getOverlay(layer: OverlayLayer): Promise<PowerOverlay> {
    assertOverlayLayer(layer);
    if (this.overlay) return { ...this.overlay, cells: this.overlay.cells.slice() };
    return { city_epoch: this.cityEpoch, state_seq: this.stateSeq, cells: new Uint8Array(TILE_COUNT) };
  }

  async setSpeed(speed: SimSpeed): Promise<StateFrame> {
    this.speed = speed;
    this.stateSeq += 1;
    const frame: StateFrame = {
      city_epoch: this.cityEpoch,
      state_seq: this.stateSeq,
      hud: this.buildHud(),
      dirty_tiles: [],
      overlay_rev: this.overlayRev,
    };
    this.emitFrame(frame);
    return frame;
  }

  async subscribeState(onFrame: (frame: StateFrame) => void): Promise<Unsubscribe> {
    this.listeners.add(onFrame);
    return () => {
      this.listeners.delete(onFrame);
    };
  }

  async dispatch(command: SimCommand): Promise<CommandResult> {
    if (this.nextOverride !== null) {
      const override = this.nextOverride;
      this.nextOverride = null;
      return typeof override === "function"
        ? override(command, this.buildFullSnapshotSync())
        : override;
    }

    // 薄桩默认返回空预置结果，不计算扣款、不改地块、不推进状态帧
    this.commandSeq += 1;
    return {
      ok: true,
      command_id: this.commandSeq,
      city_epoch: this.cityEpoch,
      state_seq: this.stateSeq,
      accepted_tiles: [],
      rejected_tiles: [],
      total_cost_cents: 0,
      error: null,
    };
  }
}
