import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  CityViewport,
  FINANCE_EMPTY_MESSAGE,
  FINANCE_TABLE_COLUMNS,
  computeDemandBarMetrics,
  expandRectTiles,
  formatGameDate,
  formatMonthLabel,
  formatPopulation,
  formatShortfall,
  formatSignedCurrencyYuan,
  formatUnemploymentBp,
  formatYuan,
  previewZoneCost,
  resolveSpaceToggleSpeed,
  resolveTileVisualKind,
  selectRecentMonthlyRecords,
  type HoverPreviewStatus,
  type PreviewTileItem,
  type RunningSimSpeed,
} from "@gecheng/renderer";
import {
  MAP_WIDTH,
  type BendDirection,
  type FpsStats,
  type FullSnapshot,
  type HudSnapshot,
  type SimSpeed,
  type SimcityDebugApi,
  type StateFrame,
  type TileCoord,
  type TileSnapshot,
  type ZoneKind,
} from "@gecheng/shared-protocol";
import { createSimBridge, type BridgeBundle } from "./bridge/create-bridge";
import {
  BUILDINGS_DATA,
  COAL_COST_CENTS,
  LINE_COST_CENTS,
  ROAD_COST_CENTS,
  ZONE_COST_CENTS,
  describeCommandError,
  describeRejectedReason,
  flipBend,
  powerCommand,
  powerFeedback,
  previewBulldoze,
  previewCoalPlant,
  previewPath,
  requestBulldoze,
  rotatePlant,
  type PowerTool,
  type ToastMessage,
} from "./build-tools";
import { createPowerOverlayController, createTileInspector, powerHud, type InspectionView } from "./power-ui";

declare global {
  interface Window {
    __SIMCITY_DEBUG__?: SimcityDebugApi;
  }
}

type ZoneTool = "zone_residential" | "zone_commercial" | "zone_industrial";
type BuildTool = "road" | PowerTool | ZoneTool | "bulldoze";
type ActiveTool = "none" | BuildTool;

interface ZoneToolMeta {
  readonly tool: ZoneTool;
  readonly zone: ZoneKind;
  readonly label: string;
  readonly name: string;
  readonly modeLabel: string;
  readonly testId: string;
  readonly buttonClass: string;
}

const ZONE_TOOL_METAS: ReadonlyArray<ZoneToolMeta> = [
  {
    tool: "zone_residential",
    zone: "residential",
    label: "住宅区",
    name: "住宅区划",
    modeLabel: "区划模式",
    testId: "tool-zone-residential",
    buttonClass: "tool-button-zone",
  },
  {
    tool: "zone_commercial",
    zone: "commercial",
    label: "商业区",
    name: "商业区划",
    modeLabel: "商业区划",
    testId: "tool-zone-commercial",
    buttonClass: "tool-button-zone-commercial",
  },
  {
    tool: "zone_industrial",
    zone: "industrial",
    label: "工业区",
    name: "工业区划",
    modeLabel: "工业区划",
    testId: "tool-zone-industrial",
    buttonClass: "tool-button-zone-industrial",
  },
];

const TOOL_BUTTONS: ReadonlyArray<{
  tool: ActiveTool;
  label: string;
  modeLabel: string;
  testId: string;
  buttonClass?: string;
}> = [
  {
    tool: "road",
    label: `普通道路（${formatYuan(ROAD_COST_CENTS)}）`,
    modeLabel: "道路模式",
    testId: "tool-road",
  },
  {
    tool: "power_coal_s",
    label: `燃煤电站（${formatYuan(COAL_COST_CENTS)}）`,
    modeLabel: "燃煤电站",
    testId: "tool-power-coal",
    buttonClass: "tool-button-power",
  },
  {
    tool: "power_line",
    label: `高压线（${formatYuan(LINE_COST_CENTS)}/格）`,
    modeLabel: "高压线",
    testId: "tool-power-line",
    buttonClass: "tool-button-power",
  },
  ...ZONE_TOOL_METAS.map((meta) => ({
    ...meta,
    label: `${meta.label}（${formatYuan(ZONE_COST_CENTS)}）`,
  })),
  {
    tool: "bulldoze",
    label: "推土机",
    modeLabel: "拆除模式",
    testId: "tool-bulldoze",
    buttonClass: "tool-button-bulldoze",
  },
  { tool: "none", label: "检查", modeLabel: "检查模式", testId: "tool-inspect" },
];

const ZONE_TOOL_META_MAP: Readonly<Record<ZoneTool, ZoneToolMeta>> = {
  zone_residential: ZONE_TOOL_METAS[0]!,
  zone_commercial: ZONE_TOOL_METAS[1]!,
  zone_industrial: ZONE_TOOL_METAS[2]!,
};

function getZoneToolMeta(tool: ActiveTool): ZoneToolMeta | null {
  if (
    tool === "zone_residential" ||
    tool === "zone_commercial" ||
    tool === "zone_industrial"
  ) {
    return ZONE_TOOL_META_MAP[tool];
  }
  return null;
}

interface HoverReadout {
  coord: TileCoord;
  status: HoverPreviewStatus;
  summary: string;
}

interface ActiveDragSession {
  tool: BuildTool;
  start: TileCoord;
  end: TileCoord;
  bend: BendDirection;
}

interface BuildPreviewBanner {
  tool: BuildTool;
  text: string;
  insufficient: boolean;
  invalid?: boolean;
  rotation?: number;
  bend?: BendDirection;
}

interface PendingBulldozeConfirm {
  resolve: (confirmed: boolean) => void;
  removableCount: number;
  hasCore2x2: boolean;
  refundCents: number;
  anchorX: number;
  anchorY: number;
}

const SPEED_OPTIONS: ReadonlyArray<{ speed: SimSpeed; label: string; testId: string }> = [
  { speed: "paused", label: "暂停", testId: "speed-paused" },
  { speed: "x1", label: "1x", testId: "speed-x1" },
  { speed: "x2", label: "2x", testId: "speed-x2" },
  { speed: "x4", label: "4x", testId: "speed-x4" },
];

function isEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  const tag = target.tagName;
  return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || target.isContentEditable;
}

const DEFAULT_FPS_STATS: FpsStats = {
  currentFps: 0,
  avgFps: 0,
  frameCount: 0,
  lastFrameMs: 0,
  p95FrameMs: 0,
  drawCalls: 0,
  instanceCount: 0,
};

function isE2eQueryEnabled(): boolean {
  if (typeof window === "undefined") return false;
  return new URLSearchParams(window.location.search).get("e2e") === "1";
}

function tileIndex(coord: TileCoord): number {
  return coord.y * MAP_WIDTH + coord.x;
}

/**
 * 依据本地只读快照缓存判断悬停地块反馈（严禁调用 IPC，tech-architecture §8.5）
 */
function evaluateLocalHover(
  coord: TileCoord | null,
  tool: ActiveTool,
  tileCache: Map<number, TileSnapshot>,
  hud: HudSnapshot | null,
): HoverReadout | null {
  if (!coord) return null;
  const tile = tileCache.get(tileIndex(coord));

  if (tool === "none") {
    const visual = tile ? resolveTileVisualKind(tile) : null;
    const label =
      visual?.kind === "constructing"
        ? "施工中"
        : visual?.kind === "building"
          ? tile?.def_id === "res_lv1"
            ? "住宅 1 级"
            : tile?.def_id === "com_lv1"
              ? "商业 1 级"
              : tile?.def_id === "ind_lv1"
                ? "工业 1 级"
                : "建筑地块"
          : visual?.kind === "road"
            ? "普通道路"
            : visual?.kind === "zone"
              ? visual.zone === "commercial"
                ? "商业区划"
                : visual.zone === "industrial"
                  ? "工业区划"
                  : "住宅区划"
              : tile?.terrain === "water"
                ? "水域"
                : "空地（平原）";
    const powerLabel = tile?.occupancy === "power_line"
      ? "高压线"
      : tile?.def_id === "power_coal_s" ? "燃煤电站" : null;
    return {
      coord,
      status: "inspect",
      summary: `(${coord.x}, ${coord.y}) · ${powerLabel ?? label}`,
    };
  }

  if (tool === "bulldoze") {
    if (!tile) {
      return {
        coord,
        status: "inspect",
        summary: `(${coord.x}, ${coord.y}) · 等待地图加载`,
      };
    }
    if (tile.occupancy !== "empty" || tile.zone !== null) {
      return {
        coord,
        status: "invalid",
        summary: `(${coord.x}, ${coord.y}) · 可拆除（拖拽框选）`,
      };
    }
    return {
      coord,
      status: "inspect",
      summary: `(${coord.x}, ${coord.y}) · 空地（拖拽框选可拆格）`,
    };
  }

  if (!tile) {
    return {
      coord,
      status: "invalid",
      summary: `(${coord.x}, ${coord.y}) · 等待地图加载`,
    };
  }
  if (tile.terrain !== "plain") {
    return {
      coord,
      status: "invalid",
      summary: `(${coord.x}, ${coord.y}) · 地形不可建造`,
    };
  }
  if (tile.occupancy !== "empty" || tile.zone !== null) {
    return {
      coord,
      status: "invalid",
      summary: `(${coord.x}, ${coord.y}) · 地块已占用`,
    };
  }

  const zoneMeta = getZoneToolMeta(tool);
  const unitCostCents = zoneMeta ? ZONE_COST_CENTS : tool === "power_line" ? LINE_COST_CENTS : ROAD_COST_CENTS;
  if (hud && hud.treasury_cents < unitCostCents) {
    return {
      coord,
      status: "invalid",
      summary: `(${coord.x}, ${coord.y}) · ${formatShortfall(unitCostCents, hud.treasury_cents)}`,
    };
  }

  if (zoneMeta) {
    return {
      coord,
      status: "valid",
      summary: `(${coord.x}, ${coord.y}) · ${zoneMeta.name} ${formatYuan(ZONE_COST_CENTS)}（拖拽框选）`,
    };
  }

  return {
    coord,
    status: "valid",
    summary: `(${coord.x}, ${coord.y}) · 铺设${tool === "power_line" ? "高压线" : "道路"} ${formatYuan(unitCostCents)}（拖拽可铺 L 型）`,
  };
}

export function App() {
  const isE2e = useMemo(() => isE2eQueryEnabled(), []);

  const stageRef = useRef<HTMLElement | null>(null);
  const canvasHostRef = useRef<HTMLDivElement | null>(null);
  const viewportRef = useRef<CityViewport | null>(null);
  const bridgeBundleRef = useRef<BridgeBundle | null>(null);
  const activeToolRef = useRef<ActiveTool>("road");
  const inspectorRef = useRef<ReturnType<typeof createTileInspector> | null>(null);
  const [inspection, setInspection] = useState<InspectionView | null>(null);
  const powerOverlayRef = useRef<ReturnType<typeof createPowerOverlayController> | null>(null);
  const [powerOverlayEnabled, setPowerOverlayEnabled] = useState(false);
  const rotationRef = useRef(0);
  const hudRef = useRef<HudSnapshot | null>(null);
  const tileCacheRef = useRef<Map<number, TileSnapshot>>(new Map());
  const hoveredCoordRef = useRef<TileCoord | null>(null);
  const dragSessionRef = useRef<ActiveDragSession | null>(null);
  const pendingConfirmRef = useRef<PendingBulldozeConfirm | null>(null);
  const lastRunningSpeedRef = useRef<RunningSimSpeed>("x1");
  const handleStateFrameRef = useRef<((frame: StateFrame) => void) | null>(null);
  const toastTimerRef = useRef<number | null>(null);
  const syncStateRef = useRef<{ cityEpoch: number; stateSeq: number; resyncing: boolean }>({
    cityEpoch: 0,
    stateSeq: 0,
    resyncing: false,
  });

  const [activeTool, setActiveTool] = useState<ActiveTool>("road");
  const [hud, setHud] = useState<HudSnapshot | null>(null);
  const [displayVersion, setDisplayVersion] = useState<string>(__SIMCITY_DISPLAY_VERSION__);
  const [toast, setToast] = useState<ToastMessage | null>(null);
  const [hoverReadout, setHoverReadout] = useState<HoverReadout | null>(null);
  const [previewBanner, setPreviewBanner] = useState<BuildPreviewBanner | null>(null);
  const [pendingConfirm, setPendingConfirm] = useState<PendingBulldozeConfirm | null>(null);
  const [financeDrawerOpen, setFinanceDrawerOpen] = useState<boolean>(false);

  const showToast = useCallback(
    (next: ToastMessage | null) => {
      if (toastTimerRef.current !== null) {
        window.clearTimeout(toastTimerRef.current);
        toastTimerRef.current = null;
      }
      setToast(next);
      if (next && !isE2e) {
        toastTimerRef.current = window.setTimeout(() => {
          setToast(null);
          toastTimerRef.current = null;
        }, 2400);
      }
    },
    [isE2e],
  );

  const showPlantPreview = useCallback((coord: TileCoord | null) => {
    if (!coord) {
      viewportRef.current?.setPreviewTiles([]);
      setPreviewBanner(null);
      return;
    }
    const rotation = rotationRef.current;
    const { items, text, invalid, insufficient } = previewCoalPlant(
      coord, rotation, tileCacheRef.current, hudRef.current?.treasury_cents ?? 0,
    );
    viewportRef.current?.setPreviewTiles(items);
    setPreviewBanner({ tool: "power_coal_s", rotation, text, invalid, insufficient });
  }, []);

  const refreshHoverPreview = useCallback((coord: TileCoord | null, tool: ActiveTool) => {
    hoveredCoordRef.current = coord;
    if (tool === "power_coal_s") {
      setHoverReadout(null);
      showPlantPreview(coord);
      return;
    }
    const readout = evaluateLocalHover(coord, tool, tileCacheRef.current, hudRef.current);
    setHoverReadout(readout);
    if (readout) {
      viewportRef.current?.setHoverPreviewStatus(readout.status);
    } else {
      viewportRef.current?.setHoverPreviewStatus(
        tool === "road" || tool === "power_line" || getZoneToolMeta(tool) !== null ? "valid" : "inspect",
      );
    }
  }, [showPlantPreview]);

  /** 按当前拖拽会话刷新画布多格预览与 DOM 预览条（纯本地计算，零 IPC） */
  const syncDragPreview = useCallback((session: ActiveDragSession | null) => {
    if (!session) {
      viewportRef.current?.setPreviewTiles([]);
      setPreviewBanner(null);
      return;
    }

    const tileCache = tileCacheRef.current;
    const treasuryCents = hudRef.current?.treasury_cents ?? 0;

    if (session.tool === "power_coal_s") {
      showPlantPreview(session.end);
      return;
    }
    if (session.tool === "road" || session.tool === "power_line") {
      const { tool, start, end, bend } = session;
      const { items, text, insufficient } = previewPath(tool, start, end, bend, tileCache, treasuryCents);
      viewportRef.current?.setPreviewTiles(items);
      setPreviewBanner({ tool, text, insufficient, bend });
      return;
    }

    const zoneMeta = getZoneToolMeta(session.tool);
    if (zoneMeta) {
      const rectCoords = expandRectTiles(session.start, session.end);
      const preview = previewZoneCost(rectCoords, tileCache, treasuryCents, ZONE_COST_CENTS);
      const buildableSet = new Set(preview.buildableTiles.map((c) => `${c.x},${c.y}`));
      const items: PreviewTileItem[] = rectCoords.map((coord) => ({
        coord,
        status: preview.affordable && buildableSet.has(`${coord.x},${coord.y}`) ? "valid" : "invalid",
      }));
      viewportRef.current?.setPreviewTiles(items);

      const baseText = `${zoneMeta.name} ${preview.buildableCount} 格 · 预计 ${formatYuan(preview.costCents)}`;
      const bannerText = preview.affordable
        ? baseText
        : `${baseText} · ${formatShortfall(preview.costCents, treasuryCents)}`;

      setPreviewBanner({
        tool: session.tool,
        text: bannerText,
        insufficient: !preview.affordable,
      });
      return;
    }

    const summary = previewBulldoze(session.start, session.end, tileCache);
    viewportRef.current?.setPreviewTiles(summary.items);
    const confirmSuffix = summary.needsConfirm ? " · 松手后需确认" : "";
    setPreviewBanner({
      tool: "bulldoze",
      text: `推土机框选 · 可拆 ${summary.removableCount} 格 · 预计返还 ${formatYuan(summary.refundCents)}${confirmSuffix}`,
      insufficient: false,
    });
  }, [showPlantPreview]);

  const finishPendingConfirm = useCallback((confirmed = false) => {
    const current = pendingConfirmRef.current;
    pendingConfirmRef.current = null;
    current?.resolve(confirmed);
    setPendingConfirm(null);
    if (!dragSessionRef.current) {
      viewportRef.current?.setPreviewTiles([]);
    }
  }, []);

  const cancelDragAndExitTool = useCallback(
    (exitTool: boolean) => {
      viewportRef.current?.cancelActiveBuildDrag();
      dragSessionRef.current = null;
      syncDragPreview(null);
      if (exitTool && activeToolRef.current !== "none") {
        setActiveTool("none");
      }
    },
    [syncDragPreview],
  );

  /** 执行推土机拆除指令（不需确认或点击确认按钮后调用） */
  const dispatchBulldozeRect = useCallback(
    async (start: TileCoord, end: TileCoord) => {
      const bundle = bridgeBundleRef.current;
      if (!bundle) return;
      const result = await bundle.bridge.dispatch({
        type: "BulldozeRect",
        start,
        end,
      });

      if (!result.ok && result.error) {
        showToast({ text: describeCommandError(result), tone: "error" });
        return;
      }

      if (result.accepted_tiles.length > 0) {
        const refundText =
          result.total_cost_cents < 0 ? `，返还 ${formatYuan(-result.total_cost_cents)}` : "";
        showToast({
          text: `已拆除 ${result.accepted_tiles.length} 格${refundText}`,
          tone: "success",
        });
        return;
      }

      const firstRejected = result.rejected_tiles[0];
      if (firstRejected) {
        showToast({
          text: describeRejectedReason(firstRejected.reason),
          tone: "info",
        });
      }
    },
    [showToast],
  );

  const selectTool = useCallback(
    (target: ActiveTool) => {
      finishPendingConfirm();
      if (dragSessionRef.current) {
        cancelDragAndExitTool(false);
      }
      setActiveTool((prev) => (prev === target ? "none" : target));
    },
    [cancelDragAndExitTool, finishPendingConfirm],
  );

  /** 通过 SimBridge 切换模拟倍速，高亮严格由内核回推帧驱动 */
  const handleSelectSpeed = useCallback(async (target: SimSpeed) => {
    const bundle = bridgeBundleRef.current;
    if (!bundle) return;
    if (target !== "paused") {
      lastRunningSpeedRef.current = target;
    }
    const frame = await bundle.bridge.setSpeed(target);
    handleStateFrameRef.current?.(frame);
  }, []);

  // 同步 ?e2e=1 标记到根文档以关闭全部 CSS 过渡与动画（D-T-44）
  useEffect(() => {
    if (!isE2e) return;
    document.documentElement.dataset.e2e = "1";
    return () => {
      delete document.documentElement.dataset.e2e;
    };
  }, [isE2e]);

  // 同步当前工具模式至渲染视口，并刷新悬停红绿反馈
  useEffect(() => {
    if (activeToolRef.current === "power_coal_s") showPlantPreview(null);
    if (activeTool !== "none") inspectorRef.current?.clear();
    activeToolRef.current = activeTool;
    viewportRef.current?.setInteractionMode(activeTool === "none" ? "inspect" : "build");
    refreshHoverPreview(hoveredCoordRef.current, activeTool);
  }, [activeTool, refreshHoverPreview, showPlantPreview]);

  // 右侧抽屉展开/收起改变主画布宽度时，立即同步 Three.js 画布尺寸与正交投影比例
  useEffect(() => {
    viewportRef.current?.resize();
  }, [financeDrawerOpen]);

  // 全局快捷键：Space 切换暂停/倍速；拖拽中 Tab 翻转折弯方向；Esc 作废拖拽 / 关闭确认框 / 退回检查模式
  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      if (
        (event.code === "Space" || event.key === " ") &&
        !event.ctrlKey &&
        !event.metaKey &&
        !event.altKey &&
        !isEditableTarget(event.target)
      ) {
        // 阻止默认滚动以及聚焦在按钮上时由浏览器补发的二次点击
        event.preventDefault();
        if (!event.repeat) {
          const currentSpeed: SimSpeed = hudRef.current?.speed ?? "paused";
          const { nextSpeed, nextLastRunningSpeed } = resolveSpaceToggleSpeed(
            currentSpeed,
            lastRunningSpeedRef.current,
          );
          lastRunningSpeedRef.current = nextLastRunningSpeed;
          void handleSelectSpeed(nextSpeed);
        }
        return;
      }

      if (
        activeToolRef.current === "power_coal_s" &&
        (event.code === "KeyR" || event.key.toLowerCase() === "r") &&
        !event.ctrlKey && !event.metaKey && !event.altKey && !isEditableTarget(event.target)
      ) {
        event.preventDefault();
        const rotation = rotatePlant(rotationRef.current, event.repeat);
        if (rotation !== rotationRef.current) {
          rotationRef.current = rotation;
          showPlantPreview(hoveredCoordRef.current);
        }
        return;
      }

      if (event.key === "Tab") {
        const session = dragSessionRef.current;
        if (session && (session.tool === "road" || session.tool === "power_line")) {
          event.preventDefault();
          if (event.repeat) return;
          const updated: ActiveDragSession = { ...session, bend: flipBend(session.bend) };
          dragSessionRef.current = updated;
          syncDragPreview(updated);
        }
        return;
      }

      if (event.key === "Escape" && !event.repeat) {
        if (dragSessionRef.current) {
          event.preventDefault();
          cancelDragAndExitTool(true);
          return;
        }
        if (pendingConfirmRef.current) {
          event.preventDefault();
          finishPendingConfirm();
          return;
        }
        if (activeToolRef.current !== "none") {
          setActiveTool("none");
        } else {
          inspectorRef.current?.clear();
        }
      }
    };
    window.addEventListener("keydown", handleKeyDown, { capture: true });
    return () => {
      window.removeEventListener("keydown", handleKeyDown, { capture: true });
    };
  }, [cancelDragAndExitTool, finishPendingConfirm, handleSelectSpeed, showPlantPreview, syncDragPreview]);

  // 初始化 SimBridge 与 Three.js 渲染视口
  useEffect(() => {
    let disposed = false;
    const bundle = createSimBridge();
    bridgeBundleRef.current = bundle;
    const inspector = createTileInspector(bundle.bridge, () => syncStateRef.current.cityEpoch, setInspection);
    inspectorRef.current = inspector;
    const powerOverlay = createPowerOverlayController(bundle.bridge, (cells) => {
      viewportRef.current?.setPowerOverlay(cells);
    });
    powerOverlayRef.current = powerOverlay;

    window.__SIMCITY_DEBUG__ = {
      getFpsStats: (options?: { windowSec?: number }) =>
        viewportRef.current?.getFpsStats(options) ?? DEFAULT_FPS_STATS,
      getIpcStats: () => bundle.getIpcStats(),
      mock: bundle.mockController,
    };

    const applySnapshotTiles = (tiles: TileSnapshot[], replaceAll: boolean) => {
      if (replaceAll) {
        tileCacheRef.current.clear();
      }
      for (const tile of tiles) {
        tileCacheRef.current.set(tile.index, tile);
      }
      viewportRef.current?.applyTiles(tiles, replaceAll);
      refreshHoverPreview(hoveredCoordRef.current, activeToolRef.current);
      if (dragSessionRef.current) {
        syncDragPreview(dragSessionRef.current);
      }
    };

    const updateHudFromKernel = (nextHud: HudSnapshot) => {
      hudRef.current = nextHud;
      if (nextHud.speed !== "paused") {
        lastRunningSpeedRef.current = nextHud.speed;
      }
      setHud(nextHud);
      refreshHoverPreview(hoveredCoordRef.current, activeToolRef.current);
      if (dragSessionRef.current) {
        syncDragPreview(dragSessionRef.current);
      }
    };

    const applyFullSnapshot = (snapshot: FullSnapshot) => {
      if (disposed) return;
      const sync = syncStateRef.current;
      if (sync.cityEpoch !== snapshot.city_epoch) inspector.clear();
      sync.cityEpoch = snapshot.city_epoch;
      sync.stateSeq = snapshot.state_seq;
      setDisplayVersion(snapshot.display_version);
      updateHudFromKernel(snapshot.hud);
      applySnapshotTiles(snapshot.tiles, true);
      void powerOverlay.sync(snapshot);
      void inspector.refresh(snapshot.tiles);
    };

    const requestFullResync = async () => {
      if (syncStateRef.current.resyncing || disposed) return;
      syncStateRef.current.resyncing = true;
      try {
        bundle.recordResync();
        applyFullSnapshot(await bundle.bridge.getFullSnapshot());
      } finally {
        syncStateRef.current.resyncing = false;
      }
    };

    const handleStateFrame = (frame: StateFrame) => {
      if (disposed) return;
      const sync = syncStateRef.current;
      // 城市纪元切换或状态帧跳号时触发全量快照兜底（tech-architecture §5.2）
      if (frame.city_epoch !== sync.cityEpoch) {
        powerOverlay.reset();
        // 旧城断电图标独立于图层开关，在等待新快照时一并清空。
        viewportRef.current?.applyTiles([], true);
        inspector.clear();
        if (pendingConfirmRef.current) finishPendingConfirm();
        void requestFullResync();
        return;
      }
      if (frame.state_seq <= sync.stateSeq) {
        return;
      }
      if (frame.state_seq > sync.stateSeq + 1) {
        void requestFullResync();
        return;
      }
      sync.stateSeq = frame.state_seq;
      updateHudFromKernel(frame.hud);
      if (frame.dirty_tiles.length > 0) {
        applySnapshotTiles(frame.dirty_tiles, false);
      }
      // 纯时间帧不重查。电网可能在下一 Tick 才发布，且没有可见地块变化。
      const revisionChanged = frame.overlay_rev !== powerOverlay.revision;
      // 跨城重同步期间可能还有旧城市的帧，图层等全量快照确认城市与版本。
      if (revisionChanged && !sync.resyncing) void powerOverlay.sync(frame);
      if (frame.dirty_tiles.length > 0 || revisionChanged) {
        void inspector.refresh(frame.dirty_tiles);
      }
    };
    handleStateFrameRef.current = handleStateFrame;

    const handleBuildDragStart = (coord: TileCoord) => {
      const tool = activeToolRef.current;
      if (tool === "none") return;
      // 开始新框选时自动收起旧的推土机轻确认框
      if (pendingConfirmRef.current) {
        finishPendingConfirm();
      }
      const nextSession: ActiveDragSession = {
        tool,
        start: coord,
        end: coord,
        bend: "horizontal_first",
      };
      dragSessionRef.current = nextSession;
      syncDragPreview(nextSession);
    };

    const handleBuildDragMove = (coord: TileCoord) => {
      const session = dragSessionRef.current;
      if (!session) return;
      if (session.end.x === coord.x && session.end.y === coord.y) {
        return;
      }
      const updated: ActiveDragSession = { ...session, end: coord };
      dragSessionRef.current = updated;
      syncDragPreview(updated);
    };

    const handleBuildDragEnd = async (endCoord: TileCoord | null) => {
      const session = dragSessionRef.current;
      if (!session) return;
      dragSessionRef.current = null;
      const finalEnd = endCoord ?? session.end;

      if (session.tool === "power_line" || session.tool === "power_coal_s") {
        if (session.tool === "power_coal_s") {
          refreshHoverPreview(endCoord, session.tool);
        } else {
          syncDragPreview(null);
        }
        const command = powerCommand(
          session.tool,
          session.start,
          session.tool === "power_line" ? finalEnd : endCoord,
          session.bend,
          rotationRef.current,
        );
        if (!command) {
          if (endCoord) showToast({ tone: "info", text: "已取消放置，请单击地块建造燃煤电站" });
          return;
        }
        try {
          const result = await bundle.bridge.dispatch(command);
          if (!disposed) showToast(powerFeedback(session.tool, result));
        } catch (error) {
          if (disposed) return;
          const message = error && typeof error === "object" && "message" in error
            ? String(error.message) : "建造请求失败";
          showToast({ tone: "error", text: message });
        }
        return;
      }

      if (session.tool === "road") {
        syncDragPreview(null);
        // 所有建造命令严格经由 SimBridge 派发，松手只发 1 条 PlaceRoadPath
        const result = await bundle.bridge.dispatch({
          type: "PlaceRoadPath",
          start: session.start,
          end: finalEnd,
          bend: session.bend,
        });
        if (disposed) return;

        if (!result.ok && result.error) {
          showToast({ text: describeCommandError(result), tone: "error" });
          return;
        }

        if (result.accepted_tiles.length > 0) {
          const isSingle =
            session.start.x === finalEnd.x &&
            session.start.y === finalEnd.y &&
            result.accepted_tiles.length === 1;
          showToast({
            text: isSingle
              ? `已铺设道路 (${finalEnd.x}, ${finalEnd.y})`
              : `已铺设 ${result.accepted_tiles.length} 格道路（花费 ${formatYuan(result.total_cost_cents)}）`,
            tone: "success",
          });
          return;
        }

        const firstRejected = result.rejected_tiles[0];
        if (firstRejected) {
          showToast({
            text: describeRejectedReason(firstRejected.reason),
            tone: "info",
          });
        }
        return;
      }

      const zoneMeta = getZoneToolMeta(session.tool);
      if (zoneMeta) {
        syncDragPreview(null);
        // 住宅/商业/工业区划框选松手只发 1 条 PlaceZoneRect，扣款与结果严格以内核回执为准
        const result = await bundle.bridge.dispatch({
          type: "PlaceZoneRect",
          zone: zoneMeta.zone,
          start: session.start,
          end: finalEnd,
        });
        if (disposed) return;

        if (!result.ok && result.error) {
          showToast({ text: describeCommandError(result), tone: "error" });
          return;
        }

        if (result.accepted_tiles.length > 0) {
          showToast({
            text: `已划定 ${result.accepted_tiles.length} 格${zoneMeta.label}（花费 ${formatYuan(result.total_cost_cents)}）`,
            tone: "success",
          });
          return;
        }

        const firstRejected = result.rejected_tiles[0];
        if (firstRejected) {
          showToast({
            text: describeRejectedReason(firstRejected.reason),
            tone: "info",
          });
        }
        return;
      }

      // 推土机框选结算：按本地最近快照判定是否需要弹轻确认
      const summary = previewBulldoze(session.start, finalEnd, tileCacheRef.current);
      const resolve = requestBulldoze(summary.needsConfirm, () => {
        void dispatchBulldozeRect(session.start, finalEnd);
      });
      if (resolve) {
        setPreviewBanner(null);
        viewportRef.current?.setPreviewTiles(summary.items);
        const midCoord: TileCoord = {
          x: Math.round((session.start.x + finalEnd.x) / 2),
          y: Math.round((session.start.y + finalEnd.y) / 2),
        };
        const projected = viewportRef.current?.tileToScreen(midCoord);
        const stageWidth = stageRef.current?.clientWidth ?? 1280;
        const stageHeight = stageRef.current?.clientHeight ?? 720;
        const anchorX = Math.min(Math.max((projected?.x ?? stageWidth / 2) + 20, 140), stageWidth - 150);
        const anchorY = Math.min(Math.max((projected?.y ?? stageHeight / 2) - 12, 84), stageHeight - 160);

        const confirmState: PendingBulldozeConfirm = {
          resolve,
          removableCount: summary.removableCount,
          hasCore2x2: summary.hasCore2x2,
          refundCents: summary.refundCents,
          anchorX,
          anchorY,
        };
        pendingConfirmRef.current = confirmState;
        setPendingConfirm(confirmState);
        return;
      }

      syncDragPreview(null);
    };

    const handleBuildDragCancel = () => {
      dragSessionRef.current = null;
      syncDragPreview(null);
      if (activeToolRef.current !== "none") {
        setActiveTool("none");
      }
    };

    let unsubscribe: (() => void) | null = null;

    const host = canvasHostRef.current;
    if (host) {
      viewportRef.current = new CityViewport({
        container: host,
        buildings: BUILDINGS_DATA.buildings,
        initialMode: activeToolRef.current === "none" ? "inspect" : "build",
        instantTransitions: isE2e,
        onTileClick: (coord) => {
          if (activeToolRef.current === "none") void inspector.select(tileIndex(coord));
        },
        onBuildDragStart: handleBuildDragStart,
        onBuildDragMove: handleBuildDragMove,
        onBuildDragEnd: (coord) => {
          void handleBuildDragEnd(coord);
        },
        onBuildDragCancel: handleBuildDragCancel,
        onTileHover: (coord) => {
          refreshHoverPreview(coord, activeToolRef.current);
        },
        onSecondaryCancel: () => {
          if (pendingConfirmRef.current) {
            finishPendingConfirm();
          }
          if (activeToolRef.current !== "none") {
            setActiveTool("none");
          }
        },
      });
    }

    const bootstrap = async () => {
      unsubscribe = await bundle.bridge.subscribeState(handleStateFrame);
      applyFullSnapshot(await bundle.bridge.getFullSnapshot());
    };

    void bootstrap();

    return () => {
      disposed = true;
      powerOverlay.reset();
      powerOverlayRef.current = null;
      inspector.clear();
      inspectorRef.current = null;
      handleStateFrameRef.current = null;
      if (toastTimerRef.current !== null) {
        window.clearTimeout(toastTimerRef.current);
        toastTimerRef.current = null;
      }
      unsubscribe?.();
      viewportRef.current?.dispose();
      viewportRef.current = null;
      delete window.__SIMCITY_DEBUG__;
    };
  }, [finishPendingConfirm, dispatchBulldozeRect, isE2e, refreshHoverPreview, showToast, syncDragPreview]);

  const handleResetCamera = () => {
    viewportRef.current?.resetCamera();
  };

  const power = powerHud(hud);
  const modeAttr = activeTool === "none" ? "inspect" : "build";
  const modeLabel = TOOL_BUTTONS.find((meta) => meta.tool === activeTool)?.modeLabel;
  const currentSpeed: SimSpeed = hud?.speed ?? "paused";
  const monthlyRows = useMemo(
    () => selectRecentMonthlyRecords(hud?.monthly_records ?? []),
    [hud?.monthly_records],
  );
  const demandBars = useMemo(
    () => [
      {
        key: "r",
        shortLabel: "R",
        name: "住宅需求",
        testId: "hud-demand-r",
        metrics: computeDemandBarMetrics(hud?.demand_r ?? 0),
      },
      {
        key: "c",
        shortLabel: "C",
        name: "商业需求",
        testId: "hud-demand-c",
        metrics: computeDemandBarMetrics(hud?.demand_c ?? 0),
      },
      {
        key: "i",
        shortLabel: "I",
        name: "工业需求",
        testId: "hud-demand-i",
        metrics: computeDemandBarMetrics(hud?.demand_i ?? 0),
      },
    ],
    [hud?.demand_r, hud?.demand_c, hud?.demand_i],
  );

  return (
    <div
      className="app-root"
      data-testid="app-root"
      data-e2e={isE2e ? "1" : undefined}
      data-mode={modeAttr}
      data-tool={activeTool}
    >
      <header className="hud-bar">
        <div className="hud-group">
          <div className="hud-brand" aria-label="格城">
            <span className="hud-brand-dot" />
            <span className="hud-brand-name">格城</span>
          </div>
          <div className="hud-divider" />
          <div className="hud-item">
            <span className="hud-label">国库余额</span>
            <span className="hud-value" data-testid="hud-treasury">
              {hud ? formatYuan(hud.treasury_cents) : "¥--"}
            </span>
          </div>
          <div className="hud-item">
            <span className="hud-label">人口</span>
            <span className="hud-value" data-testid="hud-population">
              {hud ? formatPopulation(hud.population) : "0"}
            </span>
          </div>
          <div className="hud-item">
            <span className="hud-label">失业率</span>
            <span className="hud-value" data-testid="hud-unemployment">
              {hud ? formatUnemploymentBp(hud.unemployment_bp) : "0.0%"}
            </span>
          </div>
          <div className="hud-item">
            <span className="hud-label">电力供给 / 需求</span>
            <span className="hud-value" data-testid="hud-power">{power.totals}</span>
          </div>
          {power.warning && (
            <span className="hud-outage" data-testid="hud-power-outage" role="status">
              {power.warning}
            </span>
          )}
          <div className="hud-demand-group" role="group" aria-label="RCI 需求条（-100 到 100）">
            {demandBars.map((bar) => {
              const fillStyle =
                bar.metrics.direction === "positive"
                  ? { bottom: "50%", height: `${bar.metrics.barHeightPercent}%` }
                  : bar.metrics.direction === "negative"
                    ? { top: "50%", height: `${bar.metrics.barHeightPercent}%` }
                    : { bottom: "50%", height: "0%" };
              return (
                <div
                  key={bar.key}
                  className={`hud-demand-item hud-demand-${bar.key}`}
                  data-testid={bar.testId}
                  data-value={String(bar.metrics.value)}
                  data-direction={bar.metrics.direction}
                  role="meter"
                  aria-label={`${bar.name} ${bar.metrics.value}`}
                  aria-valuemin={-100}
                  aria-valuemax={100}
                  aria-valuenow={bar.metrics.value}
                  title={`${bar.name}：${bar.metrics.value}（范围 -100..100，0 在中线）`}
                >
                  <div className="hud-demand-track">
                    <span className="hud-demand-zero-line" aria-hidden="true" />
                    <span
                      className="hud-demand-fill"
                      data-direction={bar.metrics.direction}
                      style={fillStyle}
                    />
                  </div>
                  <div className="hud-demand-meta">
                    <span className="hud-demand-letter">{bar.shortLabel}</span>
                    <span className="hud-demand-num">{bar.metrics.value}</span>
                  </div>
                </div>
              );
            })}
          </div>
          <div className="hud-item">
            <span className="hud-label">上月净收支</span>
            <span className="hud-value" data-testid="hud-net-income">
              {hud ? formatSignedCurrencyYuan(hud.last_month_net_cents) : "¥0"}
            </span>
          </div>
          <div className="hud-item">
            <span className="hud-label">日期</span>
            <span className="hud-value" data-testid="hud-date">
              {hud ? formatGameDate(hud.year, hud.month, hud.day) : formatGameDate(1, 1, 1)}
            </span>
          </div>
        </div>

        <div className="hud-group hud-group-right">
          <div className="speed-control" data-testid="speed-control" role="group" aria-label="模拟倍速">
            {SPEED_OPTIONS.map((opt) => (
              <button
                key={opt.speed}
                type="button"
                className="speed-button"
                data-testid={opt.testId}
                data-active={currentSpeed === opt.speed ? "true" : "false"}
                aria-pressed={currentSpeed === opt.speed}
                title={`${opt.label}（Space 暂停/恢复）`}
                onClick={(event) => {
                  // 点击后移出焦点，配合全局 Space 拦截杜绝重复触发按钮点击
                  event.currentTarget.blur();
                  void handleSelectSpeed(opt.speed);
                }}
              >
                {opt.label}
              </button>
            ))}
          </div>
          <span className="hud-mode-badge" data-mode={modeAttr} data-tool={activeTool}>
            {modeLabel}
          </span>
          <button
            type="button"
            className="hud-action-button"
            data-testid="finance-entry"
            data-active={financeDrawerOpen ? "true" : "false"}
            aria-expanded={financeDrawerOpen}
            title="打开或关闭月度财政收支抽屉"
            onClick={(event) => {
              event.currentTarget.blur();
              setFinanceDrawerOpen((prev) => !prev);
            }}
          >
            财政
          </button>
          <button
            type="button"
            className="hud-action-button"
            data-testid="btn-reset-camera"
            title="视角回正 (H / Home)"
            onClick={(event) => {
              event.currentTarget.blur();
              handleResetCamera();
            }}
          >
            回正
          </button>
          <div className="hud-item hud-item-version">
            <span className="hud-label">版本</span>
            <span className="hud-value" data-testid="hud-version">
              v{displayVersion}
            </span>
          </div>
        </div>
      </header>

      <div className="workspace-shell" data-drawer-open={financeDrawerOpen ? "true" : "false"}>
        <main className="viewport-stage" ref={stageRef}>
        <div className="canvas-host" ref={canvasHostRef} />

        {activeTool === "none" && inspection && (
          <aside className="power-inspector" data-testid="power-inspector" aria-label="电力检查器">
            <div className="inspector-heading">
              <strong>电力检查 · ({inspection.index % MAP_WIDTH}, {Math.floor(inspection.index / MAP_WIDTH)})</strong>
              <button type="button" aria-label="关闭检查器" onClick={() => inspectorRef.current?.clear()}>
                ×
              </button>
            </div>
            {inspection.message ? (
              <p role="status">{inspection.message}</p>
            ) : (
              <dl>
                {inspection.rows.map(([label, value]) => (
                  <div key={label}>
                    <dt>{label}</dt>
                    <dd>{value}</dd>
                  </div>
                ))}
              </dl>
            )}
          </aside>
        )}

        {previewBanner && (
          <div
            className="build-preview-banner"
            data-testid="build-preview"
            data-tool={previewBanner.tool}
            data-insufficient={previewBanner.insufficient ? "true" : "false"}
            data-bend={previewBanner.bend}
            data-invalid={previewBanner.invalid}
            data-rotation={previewBanner.rotation}
            aria-live="polite"
          >
            {previewBanner.text}
          </div>
        )}

        {!previewBanner && hoverReadout && (
          <div
            className="hover-pill"
            data-status={hoverReadout.status}
            aria-live="polite"
          >
            {hoverReadout.summary}
          </div>
        )}

        {pendingConfirm && (
          <div
            className="bulldoze-confirm-card"
            data-testid="bulldoze-confirm"
            role="dialog"
            aria-label="确认拆除"
            style={{ left: `${pendingConfirm.anchorX}px`, top: `${pendingConfirm.anchorY}px` }}
            onPointerDown={(event) => event.stopPropagation()}
          >
            <div className="bulldoze-confirm-title">确认拆除选区？</div>
            <div className="bulldoze-confirm-body">
              <span data-testid="bulldoze-confirm-count">
                将拆除 {pendingConfirm.removableCount} 格
                {pendingConfirm.hasCore2x2 ? "（含整座核心设施）" : ""}
              </span>
              <span className="bulldoze-confirm-refund">
                预计返还 {formatYuan(pendingConfirm.refundCents)}
              </span>
            </div>
            <div className="bulldoze-confirm-actions">
              <button
                type="button"
                className="confirm-btn confirm-btn-cancel"
                data-testid="btn-bulldoze-cancel"
                onClick={() => finishPendingConfirm()}
              >
                取消
              </button>
              <button
                type="button"
                className="confirm-btn confirm-btn-danger"
                data-testid="btn-bulldoze-confirm"
                onClick={() => finishPendingConfirm(true)}
              >
                确认拆除
              </button>
            </div>
          </div>
        )}

        {toast && (
          <div
            className="status-toast"
            data-testid="status-toast"
            data-tone={toast.tone}
            role="status"
          >
            {toast.text}
          </div>
        )}

        <nav className="build-island" data-testid="build-island" aria-label="建造工具栏">
          {TOOL_BUTTONS.map((meta) => (
            <button
              key={meta.tool}
              type="button"
              className={meta.buttonClass ? `tool-button ${meta.buttonClass}` : "tool-button"}
              data-testid={meta.testId}
              data-active={activeTool === meta.tool ? "true" : "false"}
              onClick={(event) => {
                event.currentTarget.blur();
                selectTool(meta.tool);
              }}
            >
              {meta.label}
            </button>
          ))}
          <button
            type="button"
            className="tool-button tool-button-power"
            data-testid="toggle-power-overlay"
            data-active={powerOverlayEnabled}
            aria-pressed={powerOverlayEnabled}
            title="缺电为橙红，已供电为青绿，电源为金黄"
            onClick={(event) => {
              event.currentTarget.blur();
              const controller = powerOverlayRef.current;
              if (!controller) return;
              void controller.setEnabled(!controller.enabled);
              setPowerOverlayEnabled(controller.enabled);
            }}
          >
            电力图层
          </button>
          <span className="island-hint">
            {activeTool === "power_coal_s" ? "单击放置 · R 旋转 · Esc 取消"
              : activeTool === "none" ? "单击地块查看供电 · H 回正"
              : activeTool === "road" || activeTool === "power_line"
                ? "拖拽建造 · Tab 翻折弯 · Esc 取消"
                : "拖拽框选 · Space 暂停 · Esc 取消"}
          </span>
        </nav>
        </main>

        {financeDrawerOpen && (
          <aside
            className="finance-drawer"
            data-testid="finance-drawer"
            aria-label="月度收支表"
          >
            <div className="finance-drawer-header">
              <div className="finance-drawer-heading">
                <h2 className="finance-drawer-title">财政收支</h2>
                <span className="finance-drawer-subtitle">最近 12 个月</span>
              </div>
              <button
                type="button"
                className="finance-close-button"
                data-testid="finance-close"
                aria-label="关闭财政抽屉"
                onClick={(event) => {
                  event.currentTarget.blur();
                  setFinanceDrawerOpen(false);
                }}
              >
                关闭
              </button>
            </div>

            <div className="finance-drawer-body">
              <table className="finance-table" data-testid="finance-table">
                <thead>
                  <tr>
                    {FINANCE_TABLE_COLUMNS.map((col) => (
                      <th
                        key={col.key}
                        scope="col"
                        className={col.key === "month" ? undefined : "finance-num-col"}
                        data-testid={col.testId}
                      >
                        {col.label}
                      </th>
                    ))}
                  </tr>
                </thead>
                <tbody>
                  {monthlyRows.map((record, index) => {
                    const netSign =
                      record.net_cents > 0
                        ? "positive"
                        : record.net_cents < 0
                          ? "negative"
                          : "zero";
                    return (
                      <tr
                        key={`${record.year}-${record.month}-${index}`}
                        data-testid="finance-row"
                        data-year={String(record.year)}
                        data-month={String(record.month)}
                      >
                        <td>{formatMonthLabel(record.year, record.month)}</td>
                        <td className="finance-num-col">
                          {formatYuan(record.residential_tax_cents)}
                        </td>
                        <td className="finance-num-col">
                          {formatYuan(record.commercial_tax_cents)}
                        </td>
                        <td className="finance-num-col">
                          {formatYuan(record.industrial_tax_cents)}
                        </td>
                        <td className="finance-num-col">
                          {formatYuan(record.road_upkeep_cents)}
                        </td>
                        <td className="finance-num-col finance-net-cell" data-sign={netSign}>
                          {formatSignedCurrencyYuan(record.net_cents)}
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>

              {monthlyRows.length === 0 && (
                <div className="finance-empty" data-testid="finance-empty">
                  {FINANCE_EMPTY_MESSAGE}
                </div>
              )}
            </div>
          </aside>
        )}
      </div>
    </div>
  );
}
