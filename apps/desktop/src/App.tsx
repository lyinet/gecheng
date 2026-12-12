import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import rawBuildingsData from "@gecheng/game-data/buildings.json";
import {
  CityViewport,
  type HoverPreviewStatus,
  type RendererFpsStats,
} from "@gecheng/renderer";
import {
  MAP_WIDTH,
  type BuildingsGameDataFile,
  type CommandResult,
  type HudSnapshot,
  type RejectedTile,
  type SimcityDebugApi,
  type StateFrame,
  type TileCoord,
  type TileSnapshot,
} from "@gecheng/shared-protocol";
import { createSimBridge, type BridgeBundle } from "./bridge/create-bridge";

declare global {
  interface Window {
    __SIMCITY_DEBUG__?: SimcityDebugApi;
  }
}

type ActiveTool = "none" | "road";

interface ToastMessage {
  text: string;
  tone: "info" | "success" | "error";
}

interface HoverReadout {
  coord: TileCoord;
  status: HoverPreviewStatus;
  summary: string;
}

const BUILDINGS_DATA = rawBuildingsData as unknown as BuildingsGameDataFile;
const ROAD_BUILDING_DEF = BUILDINGS_DATA.buildings.find((b) => b.def_id === "road_basic");
const ROAD_COST_CENTS = ROAD_BUILDING_DEF?.cost_cents ?? 10_000;

const DEFAULT_FPS_STATS: RendererFpsStats = {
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

function formatCurrencyYuan(cents: number): string {
  const yuan = Math.trunc(cents / 100);
  const abs = Math.abs(yuan).toLocaleString("en-US");
  return yuan < 0 ? `-¥${abs}` : `¥${abs}`;
}

function formatSignedCurrencyYuan(cents: number): string {
  const yuan = Math.trunc(cents / 100);
  if (yuan === 0) return "¥0";
  const abs = Math.abs(yuan).toLocaleString("en-US");
  return yuan > 0 ? `+¥${abs}` : `-¥${abs}`;
}

function describeRejectedReason(reason: RejectedTile["reason"]): string {
  switch (reason) {
    case "occupied":
      return "该地块已有道路或建筑，无法重复铺设";
    case "invalid_terrain":
      return "该地形不可铺设道路";
    case "out_of_bounds":
      return "超出地图边界，无法铺设道路";
    case "locked":
      return "该功能或建筑尚未解锁";
    case "not_supported_in_version":
      return "当前版本暂不支持该操作";
    default:
      return "该地块暂不可铺设道路";
  }
}

function describeCommandError(result: CommandResult): string {
  if (!result.error) return "操作未生效";
  switch (result.error.type) {
    case "InsufficientFunds":
      return "国库余额不足，无法铺设道路";
    case "Bankrupt":
      return "城市已破产，无法继续建造";
    case "TooManyTiles":
      return "单次建造地块数量超限";
    case "InvalidArgument":
      return `参数错误：${result.error.message}`;
    case "UnsupportedInVersion":
      return `当前版本暂不支持：${result.error.feature}`;
    default:
      return `操作未生效：${result.error.type}`;
  }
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

  if (tool !== "road") {
    const label =
      tile?.occupancy === "road"
        ? "普通道路"
        : tile?.occupancy === "building"
          ? "建筑地块"
          : tile?.terrain === "water"
            ? "水域"
            : "空地（平原）";
    return {
      coord,
      status: "inspect",
      summary: `(${coord.x}, ${coord.y}) · ${label}`,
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
  if (tile.occupancy !== "empty") {
    return {
      coord,
      status: "invalid",
      summary: `(${coord.x}, ${coord.y}) · 地块已占用`,
    };
  }
  if (hud && hud.treasury_cents < ROAD_COST_CENTS) {
    return {
      coord,
      status: "invalid",
      summary: `(${coord.x}, ${coord.y}) · 余额不足（需 ${formatCurrencyYuan(ROAD_COST_CENTS)}）`,
    };
  }

  return {
    coord,
    status: "valid",
    summary: `(${coord.x}, ${coord.y}) · 铺设道路 ${formatCurrencyYuan(ROAD_COST_CENTS)}`,
  };
}

export function App() {
  const isE2e = useMemo(() => isE2eQueryEnabled(), []);

  const canvasHostRef = useRef<HTMLDivElement | null>(null);
  const viewportRef = useRef<CityViewport | null>(null);
  const bridgeBundleRef = useRef<BridgeBundle | null>(null);
  const activeToolRef = useRef<ActiveTool>("road");
  const hudRef = useRef<HudSnapshot | null>(null);
  const tileCacheRef = useRef<Map<number, TileSnapshot>>(new Map());
  const hoveredCoordRef = useRef<TileCoord | null>(null);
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

  const refreshHoverPreview = useCallback((coord: TileCoord | null, tool: ActiveTool) => {
    hoveredCoordRef.current = coord;
    const readout = evaluateLocalHover(coord, tool, tileCacheRef.current, hudRef.current);
    setHoverReadout(readout);
    if (readout) {
      viewportRef.current?.setHoverPreviewStatus(readout.status);
    } else {
      viewportRef.current?.setHoverPreviewStatus(tool === "road" ? "valid" : "inspect");
    }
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
    activeToolRef.current = activeTool;
    viewportRef.current?.setInteractionMode(activeTool === "road" ? "build" : "inspect");
    refreshHoverPreview(hoveredCoordRef.current, activeTool);
  }, [activeTool, refreshHoverPreview]);

  // 全局 Esc 退回检查模式（tech-architecture §8.4）
  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !event.repeat) {
        if (activeToolRef.current !== "none") {
          setActiveTool("none");
        }
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => {
      window.removeEventListener("keydown", handleKeyDown);
    };
  }, []);

  // 初始化 SimBridge 与 Three.js 渲染视口
  useEffect(() => {
    let disposed = false;
    const bundle = createSimBridge();
    bridgeBundleRef.current = bundle;

    window.__SIMCITY_DEBUG__ = {
      getFpsStats: () => viewportRef.current?.getFpsStats() ?? DEFAULT_FPS_STATS,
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
      viewportRef.current?.applyTiles(tiles);
      refreshHoverPreview(hoveredCoordRef.current, activeToolRef.current);
    };

    const updateHudFromKernel = (nextHud: HudSnapshot) => {
      hudRef.current = nextHud;
      setHud(nextHud);
      refreshHoverPreview(hoveredCoordRef.current, activeToolRef.current);
    };

    const requestFullResync = async () => {
      if (syncStateRef.current.resyncing || disposed) return;
      syncStateRef.current.resyncing = true;
      try {
        bundle.recordResync();
        const snapshot = await bundle.bridge.getFullSnapshot();
        if (disposed) return;
        syncStateRef.current.cityEpoch = snapshot.city_epoch;
        syncStateRef.current.stateSeq = snapshot.state_seq;
        setDisplayVersion(snapshot.display_version);
        updateHudFromKernel(snapshot.hud);
        applySnapshotTiles(snapshot.tiles, true);
      } finally {
        syncStateRef.current.resyncing = false;
      }
    };

    const handleStateFrame = (frame: StateFrame) => {
      if (disposed) return;
      const sync = syncStateRef.current;
      // 城市纪元切换或状态帧跳号时触发全量快照兜底（tech-architecture §5.2）
      if (frame.city_epoch !== sync.cityEpoch) {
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
    };

    const handleTileClick = async (coord: TileCoord) => {
      if (activeToolRef.current !== "road") return;
      // 所有建造命令严格经由 SimBridge 派发，前端绝不本地扣款或伪造地块
      const result = await bundle.bridge.dispatch({
        type: "PlaceRoadPath",
        start: coord,
        end: coord,
        bend: "horizontal_first",
      });
      if (disposed) return;

      if (!result.ok && result.error) {
        showToast({ text: describeCommandError(result), tone: "error" });
        return;
      }

      if (result.accepted_tiles.length > 0) {
        showToast({
          text: `已铺设道路 (${coord.x}, ${coord.y})`,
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
    };

    let unsubscribe: (() => void) | null = null;

    const host = canvasHostRef.current;
    if (host) {
      viewportRef.current = new CityViewport({
        container: host,
        buildings: BUILDINGS_DATA.buildings,
        initialMode: activeToolRef.current === "road" ? "build" : "inspect",
        instantTransitions: isE2e,
        onTileClick: (coord) => {
          void handleTileClick(coord);
        },
        onTileHover: (coord) => {
          refreshHoverPreview(coord, activeToolRef.current);
        },
        onSecondaryCancel: () => {
          if (activeToolRef.current !== "none") {
            setActiveTool("none");
          }
        },
      });
    }

    const bootstrap = async () => {
      unsubscribe = await bundle.bridge.subscribeState(handleStateFrame);
      const snapshot = await bundle.bridge.getFullSnapshot();
      if (disposed) return;
      syncStateRef.current.cityEpoch = snapshot.city_epoch;
      syncStateRef.current.stateSeq = snapshot.state_seq;
      setDisplayVersion(snapshot.display_version);
      updateHudFromKernel(snapshot.hud);
      applySnapshotTiles(snapshot.tiles, true);
    };

    void bootstrap();

    return () => {
      disposed = true;
      if (toastTimerRef.current !== null) {
        window.clearTimeout(toastTimerRef.current);
        toastTimerRef.current = null;
      }
      unsubscribe?.();
      viewportRef.current?.dispose();
      viewportRef.current = null;
      delete window.__SIMCITY_DEBUG__;
    };
  }, [isE2e, refreshHoverPreview, showToast]);

  const handleResetCamera = () => {
    viewportRef.current?.resetCamera();
  };

  return (
    <div
      className="app-root"
      data-testid="app-root"
      data-e2e={isE2e ? "1" : undefined}
      data-mode={activeTool === "road" ? "build" : "inspect"}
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
              {hud ? formatCurrencyYuan(hud.treasury_cents) : "¥--"}
            </span>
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
              {hud ? `第 ${hud.year} 年 ${hud.month} 月 ${hud.day} 日` : "第 1 年 1 月 1 日"}
            </span>
          </div>
        </div>

        <div className="hud-group hud-group-right">
          <span className="hud-mode-badge" data-mode={activeTool === "road" ? "build" : "inspect"}>
            {activeTool === "road" ? "建造模式" : "检查模式"}
          </span>
          <button
            type="button"
            className="hud-action-button"
            data-testid="btn-reset-camera"
            title="视角回正 (H / Home)"
            onClick={handleResetCamera}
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

      <main className="viewport-stage">
        <div className="canvas-host" ref={canvasHostRef} />

        {hoverReadout && (
          <div
            className="hover-pill"
            data-status={hoverReadout.status}
            aria-live="polite"
          >
            {hoverReadout.summary}
          </div>
        )}

        {toast && (
          <div className="status-toast" data-tone={toast.tone} role="status">
            {toast.text}
          </div>
        )}

        <nav className="build-island" data-testid="build-island" aria-label="建造工具栏">
          <button
            type="button"
            className="tool-button"
            data-testid="tool-road"
            data-active={activeTool === "road" ? "true" : "false"}
            onClick={() => setActiveTool((prev) => (prev === "road" ? "none" : "road"))}
          >
            普通道路（{formatCurrencyYuan(ROAD_COST_CENTS)}）
          </button>
          <span className="island-hint">
            WASD/右键拖平移 · 滚轮缩放 · H 回正 · Esc 退出
          </span>
        </nav>
      </main>
    </div>
  );
}
