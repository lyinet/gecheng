import type {
  CommandResult,
  FullSnapshot,
  HudSnapshot,
  SimCommand,
  SimSpeed,
  StateFrame,
  TileCoord,
  TileSnapshot,
} from "./generated";
import {
  MAP_HEIGHT,
  MAP_WIDTH,
  ROAD_MASK_E,
  ROAD_MASK_N,
  ROAD_MASK_S,
  ROAD_MASK_W,
  TILE_COUNT,
} from "./generated";
import type { MockSimBridgeController, SimBridge, Unsubscribe } from "./bridge";

/** 默认开局国库：¥50,000（单位：分） */
const DEFAULT_TREASURY_CENTS = 5_000_000;
/** road_basic 造价：¥100（单位：分） */
const ROAD_BASIC_COST_CENTS = 10_000;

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

function coordToIndex(coord: TileCoord): number | null {
  if (coord.x < 0 || coord.y < 0 || coord.x >= MAP_WIDTH || coord.y >= MAP_HEIGHT) {
    return null;
  }
  return coord.y * MAP_WIDTH + coord.x;
}

function computeRoadMask(tiles: TileSnapshot[], index: number): number {
  const x = index % MAP_WIDTH;
  const y = Math.floor(index / MAP_WIDTH);
  let mask = 0;
  const neighbors: Array<[number, number, number]> = [
    [x, y - 1, ROAD_MASK_N],
    [x + 1, y, ROAD_MASK_E],
    [x, y + 1, ROAD_MASK_S],
    [x - 1, y, ROAD_MASK_W],
  ];
  for (const [nx, ny, bit] of neighbors) {
    const idx = coordToIndex({ x: nx, y: ny });
    if (idx !== null && tiles[idx]?.occupancy === "road") {
      mask |= bit;
    }
  }
  return mask;
}

function resolveScenarioTreasury(options: MockSimBridgeOptions): number {
  if (typeof options.initialTreasuryCents === "number") {
    return options.initialTreasuryCents;
  }
  if (options.scenario === "empty_funds") {
    return 0;
  }
  if (options.scenario === "low_funds") {
    return 5_000; // ¥50，不足以铺 1 格 ¥100 道路
  }
  return DEFAULT_TREASURY_CENTS;
}

/**
 * 内存模拟桥接实现：用于 Playwright（?e2e=1）与 Vitest 单元测试，无需拉起 Tauri 进程。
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
      population: 0,
      happiness_avg: null,
      demand_r: 0,
      demand_c: 0,
      demand_i: 0,
      power_supply: 0,
      power_demand: 0,
      water_supply: 0,
      water_demand: 0,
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

    this.commandSeq += 1;
    const commandId = this.commandSeq;

    if (command.type !== "PlaceRoadPath") {
      return {
        ok: false,
        command_id: commandId,
        city_epoch: this.cityEpoch,
        state_seq: this.stateSeq,
        accepted_tiles: [],
        rejected_tiles: [],
        total_cost_cents: 0,
        error: {
          type: "UnsupportedInVersion",
          feature: command.type,
        },
      };
    }

    if (command.start.x !== command.end.x || command.start.y !== command.end.y) {
      return {
        ok: false,
        command_id: commandId,
        city_epoch: this.cityEpoch,
        state_seq: this.stateSeq,
        accepted_tiles: [],
        rejected_tiles: [],
        total_cost_cents: 0,
        error: {
          type: "UnsupportedInVersion",
          feature: "drag_road_path",
        },
      };
    }

    const index = coordToIndex(command.start);
    if (index === null) {
      return {
        ok: true,
        command_id: commandId,
        city_epoch: this.cityEpoch,
        state_seq: this.stateSeq,
        accepted_tiles: [],
        rejected_tiles: [{ index: null, coord: command.start, reason: "out_of_bounds" }],
        total_cost_cents: 0,
        error: null,
      };
    }

    const target = this.tiles[index];
    if (!target || target.terrain !== "plain") {
      return {
        ok: true,
        command_id: commandId,
        city_epoch: this.cityEpoch,
        state_seq: this.stateSeq,
        accepted_tiles: [],
        rejected_tiles: [{ index, coord: command.start, reason: "invalid_terrain" }],
        total_cost_cents: 0,
        error: null,
      };
    }

    if (target.occupancy !== "empty") {
      return {
        ok: true,
        command_id: commandId,
        city_epoch: this.cityEpoch,
        state_seq: this.stateSeq,
        accepted_tiles: [],
        rejected_tiles: [{ index, coord: command.start, reason: "occupied" }],
        total_cost_cents: 0,
        error: null,
      };
    }

    if (this.treasuryCents < ROAD_BASIC_COST_CENTS) {
      return {
        ok: false,
        command_id: commandId,
        city_epoch: this.cityEpoch,
        state_seq: this.stateSeq,
        accepted_tiles: [],
        rejected_tiles: [],
        total_cost_cents: 0,
        error: {
          type: "InsufficientFunds",
          needed_cents: ROAD_BASIC_COST_CENTS,
          available_cents: this.treasuryCents,
        },
      };
    }

    this.treasuryCents -= ROAD_BASIC_COST_CENTS;
    target.occupancy = "road";
    target.def_id = "road_basic";
    target.level = 1;
    target.is_anchor = true;

    const affected = new Set<number>([index]);
    const dirs: Array<[number, number]> = [
      [0, -1],
      [1, 0],
      [0, 1],
      [-1, 0],
    ];
    for (const [dx, dy] of dirs) {
      const nIdx = coordToIndex({ x: command.start.x + dx, y: command.start.y + dy });
      if (nIdx !== null && this.tiles[nIdx]?.occupancy === "road") {
        affected.add(nIdx);
      }
    }

    const sortedAffected = Array.from(affected).sort((a, b) => a - b);
    const dirtyTiles: TileSnapshot[] = [];
    for (const idx of sortedAffected) {
      const tile = this.tiles[idx];
      if (!tile) continue;
      tile.road_mask = computeRoadMask(this.tiles, idx);
      dirtyTiles.push({ ...tile });
    }

    this.stateSeq += 1;
    this.emitFrame({
      city_epoch: this.cityEpoch,
      state_seq: this.stateSeq,
      hud: this.buildHud(),
      dirty_tiles: dirtyTiles,
      overlay_rev: this.overlayRev,
    });

    return {
      ok: true,
      command_id: commandId,
      city_epoch: this.cityEpoch,
      state_seq: this.stateSeq,
      accepted_tiles: [index],
      rejected_tiles: [],
      total_cost_cents: ROAD_BASIC_COST_CENTS,
      error: null,
    };
  }
}
