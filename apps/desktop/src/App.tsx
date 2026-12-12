import { useEffect, useRef, useState } from "react";
import { CityViewport } from "@gecheng/renderer";
import type {
  FpsStats,
  HudSnapshot,
  SimcityDebugApi,
  StateFrame,
  TileCoord,
} from "@gecheng/shared-protocol";
import { createSimBridge, type BridgeBundle } from "./bridge/create-bridge";

declare global {
  interface Window {
    __SIMCITY_DEBUG__?: SimcityDebugApi;
  }
}

const DEFAULT_FPS_STATS: FpsStats = {
  currentFps: 0,
  avgFps: 0,
  frameCount: 0,
  lastFrameMs: 0,
};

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

export function App() {
  const canvasHostRef = useRef<HTMLDivElement | null>(null);
  const viewportRef = useRef<CityViewport | null>(null);
  const bridgeBundleRef = useRef<BridgeBundle | null>(null);
  const activeToolRef = useRef<"none" | "road">("road");
  const syncStateRef = useRef<{ cityEpoch: number; stateSeq: number; resyncing: boolean }>({
    cityEpoch: 0,
    stateSeq: 0,
    resyncing: false,
  });

  const [activeTool, setActiveTool] = useState<"none" | "road">("road");
  const [hud, setHud] = useState<HudSnapshot | null>(null);
  const [displayVersion, setDisplayVersion] = useState<string>(__SIMCITY_DISPLAY_VERSION__);
  const [toast, setToast] = useState<string | null>(null);

  useEffect(() => {
    activeToolRef.current = activeTool;
  }, [activeTool]);

  useEffect(() => {
    let disposed = false;
    const bundle = createSimBridge();
    bridgeBundleRef.current = bundle;

    window.__SIMCITY_DEBUG__ = {
      getFpsStats: () => viewportRef.current?.getFpsStats() ?? DEFAULT_FPS_STATS,
      getIpcStats: () => bundle.getIpcStats(),
      mock: bundle.mockController,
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
        setHud(snapshot.hud);
        viewportRef.current?.applyTiles(snapshot.tiles);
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
      setHud(frame.hud);
      if (frame.dirty_tiles.length > 0) {
        viewportRef.current?.applyTiles(frame.dirty_tiles);
      }
    };

    const handleTileClick = async (coord: TileCoord) => {
      if (activeToolRef.current !== "road") return;
      const result = await bundle.bridge.dispatch({
        type: "PlaceRoadPath",
        start: coord,
        end: coord,
        bend: "horizontal_first",
      });
      if (!result.ok && result.error) {
        if (result.error.type === "InsufficientFunds") {
          setToast("国库余额不足，无法铺设道路");
        } else {
          setToast(`操作未生效：${result.error.type}`);
        }
      } else if (result.accepted_tiles.length > 0) {
        setToast(null);
      }
    };

    let unsubscribe: (() => void) | null = null;

    const host = canvasHostRef.current;
    if (host) {
      viewportRef.current = new CityViewport({
        container: host,
        onTileClick: (coord) => {
          void handleTileClick(coord);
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
      setHud(snapshot.hud);
      viewportRef.current?.applyTiles(snapshot.tiles);
    };

    void bootstrap();

    return () => {
      disposed = true;
      unsubscribe?.();
      viewportRef.current?.dispose();
      viewportRef.current = null;
      delete window.__SIMCITY_DEBUG__;
    };
  }, []);

  return (
    <div className="app-root" data-testid="app-root">
      <div className="canvas-host" ref={canvasHostRef} />

      <header className="hud-bar">
        <div className="hud-group">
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

        <div className="hud-group">
          <div className="hud-item">
            <span className="hud-label">版本</span>
            <span className="hud-value" data-testid="hud-version">
              v{displayVersion}
            </span>
          </div>
        </div>
      </header>

      {toast && <div className="status-toast">{toast}</div>}

      <nav className="build-island" data-testid="build-island" aria-label="建造工具栏">
        <button
          type="button"
          className="tool-button"
          data-testid="tool-road"
          data-active={activeTool === "road" ? "true" : "false"}
          onClick={() => setActiveTool((prev) => (prev === "road" ? "none" : "road"))}
        >
          普通道路（¥100）
        </button>
      </nav>
    </div>
  );
}
