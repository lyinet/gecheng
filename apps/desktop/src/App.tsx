import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  CityViewport,
  computeDemandBarMetrics,
  describeTerrain,
  expandRectTiles,
  formatGameDate,
  formatPopulation,
  formatShortfall,
  formatSignedCurrencyYuan,
  formatUnemploymentBp,
  formatYuan,
  previewZoneCost,
  resolveSpaceToggleSpeed,
  resolveTileVisualKind,
  unbuildableTerrainHint,
  type HoverPreviewStatus,
  type PreviewTileItem,
  type RunningSimSpeed,
} from "@gecheng/renderer";
import {
  MAP_WIDTH,
  TILE_FLAG_ABANDONED,
  type AdvisorHighlight,
  type BendDirection,
  type FpsStats,
  type FullSnapshot,
  type HudSnapshot,
  type OverlayLayer,
  type SimCommand,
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
  FACILITIES,
  LINE_COST_CENTS,
  ROAD_COST_CENTS,
  WATER_TOWER_COST_CENTS,
  ZONE_COST_CENTS,
  buildingName,
  commandErrorToast,
  createBuildInput,
  describeRejectedReason,
  facilityRequirements,
  flipBend,
  formatBuildPreviewBanner,
  isFacilityTool,
  previewBulldoze,
  previewFacility,
  previewPath,
  toolLockHint,
  utilityCommand,
  utilityFeedback,
  type ActiveDragSession,
  type BuildTool,
  type FacilityTool,
  type ToastMessage,
  type ZoneTool,
} from "./build-tools";
import { createUtilityOverlayController, createTileInspector, type InspectionView } from "./power-ui";
import { createFinanceController, EMPTY_FINANCE } from "./finance-ui";
import { BankruptBuildNotice, EmergencyAidDialog, FinanceDrawer, FinanceHudAlerts } from "./finance-panels";
import { createAdvisorController, EMPTY_ADVISOR, shouldShowAdvisor } from "./advisor-ui";
import { createFreeQuestionController, EMPTY_FREE_QUESTION } from "./advisor-free-question";
import { AdvisorDrawer, ClearAdvisorHighlightButton } from "./advisor-panel";
import { TileInspectorPanel, UtilityHud } from "./utility-panels";
import { HappinessHud, OverlayControls } from "./environment-panels";
import { AlertStrip } from "./alerts-panel";
import { EMPTY_MILESTONES, updateMilestones, type MilestoneState } from "./milestones-ui";
import { MilestoneBanner } from "./milestone-banner";
import {
  STARTER_STEP_IDS,
  createStarterChecklistState,
  readStarterCollapsed,
  readStarterSkipped,
  updateStarterChecklist,
  writeStarterCollapsed,
  writeStarterSkipped,
  type StarterChecklistState,
} from "./starter-checklist";
import { StarterChecklistPanel, shouldShowStarterChecklist } from "./starter-checklist-panel";
import {
  createSaveUiController,
  EMPTY_SAVE_UI_STATE,
  formatSaveSlotSummary,
  isLoadDisabled,
  shouldApplyFullSnapshot,
  type SaveUiState,
} from "./save-ui";
import {
  createSaveSlotsUiController,
  EMPTY_SAVE_SLOTS_UI_STATE,
  formatSaveSlotStatus,
  formatSaveSlotTime,
  type SaveSlotsUiState,
} from "./save-slots-ui";
import { createCloseGuard, handleBeforeUnload, shouldBlockClose } from "./close-guard";
import { createLobbyUiController, displayCityName, shouldShowLaunchLobby, type LobbyUiController } from "./lobby-ui";
import { LaunchLobby, type LobbyMode } from "./LaunchLobby";
import { AiSettingsDrawer } from "./ai-settings-panel";
import { ActivePolicies, OpinionDrawer } from "./opinion-panel";
import { createOpinionController, EMPTY_OPINION_VIEW } from "./opinion-ui";
import { CouncilPanel } from "./council-panel";
import { createCouncilController, EMPTY_COUNCIL_VIEW } from "./council-ui";

declare global {
  interface Window {
    __SIMCITY_DEBUG__?: SimcityDebugApi;
  }
}

type ActiveTool = "none" | BuildTool;
type WorkspaceDrawer = "finance" | "slots" | "advisor" | "opinion" | "settings" | null;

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
  details?: string;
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
  {
    tool: "water_tower_s",
    label: `市政水塔（${formatYuan(WATER_TOWER_COST_CENTS)}）`,
    modeLabel: "市政水塔",
    testId: "tool-water-tower",
    buttonClass: "tool-button-water",
  },
  {
    tool: "park_small",
    label: `${FACILITIES.park_small.name}（${formatYuan(FACILITIES.park_small.cost_cents)}）`,
    modeLabel: FACILITIES.park_small.name,
    testId: "tool-park-small",
    buttonClass: "tool-button-park",
  },
  ...(["ai_compute_center", "ai_auto_factory"] as const).map((tool) => {
    const { name, cost_cents, footprint } = FACILITIES[tool];
    return {
      tool,
      label: `${name}（${formatYuan(cost_cents)}）`,
      modeLabel: name,
      testId: `tool-${tool.replaceAll("_", "-")}`,
      buttonClass: "tool-button-ai",
      details: `${footprint.join("×")} · ${facilityRequirements(tool)}`,
    };
  }),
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

export function BuildToolbar({ activeTool, milestoneMask, onSelect }: {
  activeTool: ActiveTool;
  milestoneMask: number;
  onSelect: (tool: ActiveTool) => void;
}) {
  return (
    <nav className="build-island" data-testid="build-island" aria-label="建造工具栏">
      {TOOL_BUTTONS.map((meta) => {
        const hint = toolLockHint(meta.tool, milestoneMask);
        const title = meta.details ? [meta.label, hint, meta.details].filter(Boolean).join(" · ") : undefined;
        return (
          <button
            key={meta.tool}
            type="button"
            className={meta.buttonClass ? `tool-button ${meta.buttonClass}` : "tool-button"}
            data-testid={meta.testId}
            data-active={!hint && activeTool === meta.tool ? "true" : "false"}
            disabled={!!hint}
            title={title}
            aria-label={title}
            onClick={(event) => {
              event.currentTarget.blur();
              onSelect(meta.tool);
            }}
          >
            {meta.label}
            {hint && <small>{hint}</small>}
          </button>
        );
      })}
      <span className="island-hint">
        {isFacilityTool(activeTool) ? "单击放置 · R 旋转 · Esc 取消"
          : activeTool === "none" ? "单击查看建筑或水电网络 · Esc 关闭"
          : activeTool === "road" || activeTool === "power_line"
            ? "拖拽建造 · Tab 翻折弯 · Esc 取消"
            : "拖拽框选 · Space 暂停 · Esc 取消"}
      </span>
    </nav>
  );
}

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

interface BuildPreviewBanner {
  tool: BuildTool;
  text: string;
  insufficient: boolean;
  invalid?: boolean;
  rotation?: number;
  bend?: BendDirection;
}

interface PendingBulldozeConfirm {
  removableCount: number;
  facilities: string;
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

const MANUAL_SAVE_SLOTS = ["slot-1", "slot-2", "slot-3"] as const;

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
export function evaluateLocalHover(
  coord: TileCoord | null,
  tool: ActiveTool,
  tileCache: Map<number, TileSnapshot>,
  hud: HudSnapshot | null,
): HoverReadout | null {
  if (!coord) return null;
  const tile = tileCache.get(tileIndex(coord));

  if (tool === "none") {
    const visual = tile ? resolveTileVisualKind(tile) : null;
    if (tile && visual?.kind === "building" && visual.defId) {
      const state = (tile.flags & TILE_FLAG_ABANDONED) !== 0 ? " · 已荒废" : "";
      return {
        coord, status: "inspect",
        summary: `(${coord.x}, ${coord.y}) · ${buildingName(visual.defId)}${state} · 单击查看详情`,
      };
    }
    const label =
      visual?.kind === "constructing"
        ? "施工中"
        : tile?.occupancy === "power_line"
          ? "高压线"
          : visual?.kind === "road"
            ? "普通道路"
            : visual?.kind === "zone"
              ? visual.zone === "commercial"
                ? "商业区划"
                : visual.zone === "industrial"
                  ? "工业区划"
                  : "住宅区划"
              : describeTerrain(tile?.terrain ?? "plain");
    return {
      coord,
      status: "inspect",
      summary: `(${coord.x}, ${coord.y}) · ${label}`,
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
  const terrainHint = unbuildableTerrainHint(tile.terrain);
  if (terrainHint) {
    return {
      coord,
      status: "invalid",
      summary: `(${coord.x}, ${coord.y}) · ${terrainHint}`,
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

interface AdvisorSelection {
  ruleKey: string;
  label: string;
}

/** 每次操作读取当前视口，切换地块时只有定位成功才更新抽屉和画布提示。 */
export function createAdvisorHighlightActions(
  viewportRef: { current: Pick<CityViewport, "showAdvisorHighlight" | "clearAdvisorHighlight"> | null },
  select: (selection: AdvisorSelection | null) => void,
  showToast: (message: ToastMessage) => void,
) {
  return {
    onHighlight(ruleKey: string, highlight: AdvisorHighlight) {
      const viewport = viewportRef.current;
      if (!viewport) return;
      if (!viewport.showAdvisorHighlight(highlight)) {
        showToast({ tone: "error", text: "高亮位置无效，请重新诊断。" });
        return;
      }
      select({ ruleKey, label: highlight.label });
    },
    onClear() {
      viewportRef.current?.clearAdvisorHighlight();
      select(null);
    },
  };
}

export function App() {
  const isE2e = useMemo(() => isE2eQueryEnabled(), []);
  const launchLobby = useMemo(
    () => typeof window !== "undefined" && shouldShowLaunchLobby(window.location.search),
    [],
  );
  const [lobbyMode, setLobbyMode] = useState<LobbyMode | null>(launchLobby ? "launch" : null);
  const [lobbyController, setLobbyController] = useState<LobbyUiController | null>(null);
  const [cityName, setCityName] = useState("格城");

  const stageRef = useRef<HTMLElement | null>(null);
  const canvasHostRef = useRef<HTMLDivElement | null>(null);
  const viewportRef = useRef<CityViewport | null>(null);
  const bridgeBundleRef = useRef<BridgeBundle | null>(null);
  const saveUiControllerRef = useRef<ReturnType<typeof createSaveUiController> | null>(null);
  const saveSlotsControllerRef = useRef<ReturnType<typeof createSaveSlotsUiController> | null>(null);
  const closeGuardRef = useRef<ReturnType<typeof createCloseGuard> | null>(null);
  const activeToolRef = useRef<ActiveTool>("road");
  const inspectorRef = useRef<ReturnType<typeof createTileInspector> | null>(null);
  const [inspection, setInspection] = useState<InspectionView | null>(null);
  const overlayRef = useRef<ReturnType<typeof createUtilityOverlayController> | null>(null);
  const [activeOverlay, setActiveOverlay] = useState<OverlayLayer | null>(null);
  const [buildInput] = useState(createBuildInput);
  const financeRef = useRef<ReturnType<typeof createFinanceController> | null>(null);
  const [finance, setFinance] = useState(EMPTY_FINANCE);
  const advisorRef = useRef<ReturnType<typeof createAdvisorController> | null>(null);
  const [advisor, setAdvisor] = useState(EMPTY_ADVISOR);
  const freeQuestionRef = useRef<ReturnType<typeof createFreeQuestionController> | null>(null);
  const [freeQuestion, setFreeQuestion] = useState(EMPTY_FREE_QUESTION);
  const [advisorHighlight, setAdvisorHighlight] = useState<AdvisorSelection | null>(null);
  const [saveUi, setSaveUi] = useState<SaveUiState>(EMPTY_SAVE_UI_STATE);
  const [saveSlotsUi, setSaveSlotsUi] = useState<SaveSlotsUiState>(EMPTY_SAVE_SLOTS_UI_STATE);
  const hudRef = useRef<HudSnapshot | null>(null);
  const tileCacheRef = useRef<Map<number, TileSnapshot>>(new Map());
  const hoveredCoordRef = useRef<TileCoord | null>(null);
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
  const [milestones, setMilestones] = useState(EMPTY_MILESTONES);
  const milestonesRef = useRef(milestones);
  const [starterChecklist, setStarterChecklist] = useState<StarterChecklistState>(createStarterChecklistState);
  const starterChecklistRef = useRef(starterChecklist);
  const [starterSkipped, setStarterSkipped] = useState(() => readStarterSkipped());
  const [starterCollapsed, setStarterCollapsed] = useState(() => readStarterCollapsed());
  const [displayVersion, setDisplayVersion] = useState<string>(__SIMCITY_DISPLAY_VERSION__);
  const [toast, setToast] = useState<ToastMessage | null>(null);
  const [hoverReadout, setHoverReadout] = useState<HoverReadout | null>(null);
  const [previewBanner, setPreviewBanner] = useState<BuildPreviewBanner | null>(null);
  const [pendingConfirm, setPendingConfirm] = useState<PendingBulldozeConfirm | null>(null);
  const [drawer, setDrawer] = useState<WorkspaceDrawer>(null);
  const financeDrawerOpen = drawer === "finance";
  const saveSlotsPanelOpen = drawer === "slots";
  const advisorVisible = shouldShowAdvisor(milestones.mask, lobbyMode);
  const advisorDrawerOpen = advisorVisible && drawer === "advisor";
  const opinionDrawerOpen = drawer === "opinion";
  const settingsDrawerOpen = drawer === "settings";
  const [opinion, setOpinion] = useState(EMPTY_OPINION_VIEW);
  const opinionRef = useRef<ReturnType<typeof createOpinionController> | null>(null);
  const opinionToggleRef = useRef<HTMLButtonElement>(null);
  const [council, setCouncil] = useState(EMPTY_COUNCIL_VIEW);
  const councilRef = useRef<ReturnType<typeof createCouncilController> | null>(null);

  const toggleStarterCollapsed = useCallback(() => {
    const next = !starterCollapsed;
    setStarterCollapsed(next);
    writeStarterCollapsed(next);
  }, [starterCollapsed]);

  const skipStarterChecklist = useCallback(() => {
    setStarterSkipped(true);
    writeStarterSkipped(true);
  }, []);

  const selectOverlay = useCallback((layer: OverlayLayer | null) => {
    const controller = overlayRef.current;
    if (!controller) return;
    void controller.select(controller.activeLayer === layer ? null : layer, {
      deferUntilSnapshot: syncStateRef.current.resyncing,
    });
    // 切层时会先清空旧纹理，白模跟随同步更新的选择，等待新纹理期间保持开启。
    viewportRef.current?.setHeatmapMode(controller.activeLayer !== null);
    setActiveOverlay(controller.activeLayer);
  }, []);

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

  const highlightActions = useMemo(
    () => createAdvisorHighlightActions(viewportRef, setAdvisorHighlight, showToast),
    [showToast],
  );

  const showFacilityPreview = useCallback((tool: FacilityTool, coord: TileCoord | null) => {
    if (!coord) {
      viewportRef.current?.setPreviewTiles([]);
      setPreviewBanner(null);
      return;
    }
    const rotation = buildInput.rotation;
    const { items, text, invalid, insufficient } = previewFacility(
      tool, coord, rotation, tileCacheRef.current, hudRef.current?.treasury_cents ?? 0,
    );
    viewportRef.current?.setPreviewTiles(items);
    setPreviewBanner({ tool, rotation, text, invalid, insufficient });
  }, [buildInput]);

  const refreshHoverPreview = useCallback((coord: TileCoord | null, tool: ActiveTool) => {
    hoveredCoordRef.current = coord;
    if (isFacilityTool(tool)) {
      setHoverReadout(null);
      showFacilityPreview(tool, coord);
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
  }, [showFacilityPreview]);

  /** 按当前拖拽会话刷新画布多格预览与 DOM 预览条（纯本地计算，零 IPC） */
  const syncDragPreview = useCallback((session: ActiveDragSession | null) => {
    if (!session) {
      viewportRef.current?.setPreviewTiles([]);
      setPreviewBanner(null);
      return;
    }

    const tileCache = tileCacheRef.current;
    const treasuryCents = hudRef.current?.treasury_cents ?? 0;

    if (isFacilityTool(session.tool)) {
      showFacilityPreview(session.tool, session.end);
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
      setPreviewBanner({
        tool: session.tool,
        text: formatBuildPreviewBanner(baseText, preview, tileCache, treasuryCents),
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
  }, [showFacilityPreview]);

  const finishPendingConfirm = useCallback((confirmed = false) => {
    buildInput.finishConfirm(confirmed);
    setPendingConfirm(null);
    if (!buildInput.drag) {
      viewportRef.current?.setPreviewTiles([]);
    }
  }, [buildInput]);

  const resetBuildInput = useCallback(() => {
    viewportRef.current?.cancelActiveBuildDrag();
    buildInput.reset();
    setPendingConfirm(null);
    syncDragPreview(null);
  }, [buildInput, syncDragPreview]);

  /** 执行推土机拆除指令（不需确认或点击确认按钮后调用） */
  const dispatchBulldozeRect = useCallback(
    async (command: Extract<SimCommand, { type: "BulldozeRect" }>) => {
      const bundle = bridgeBundleRef.current;
      if (!bundle) return;
      const result = await bundle.bridge.dispatch(command);

      if (!result.ok && result.error) {
        showToast(commandErrorToast(result));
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
      if (toolLockHint(target, milestonesRef.current.mask)) return;
      resetBuildInput();
      const next = activeToolRef.current === target ? "none" : target;
      activeToolRef.current = next;
      setActiveTool(next);
    },
    [resetBuildInput],
  );

  const publishMilestones = useCallback((next: MilestoneState) => {
    if (next === milestonesRef.current) return;
    milestonesRef.current = next;
    setMilestones(next);
    // 在下一次指针事件前同步取消旧城工具和未提交的放置手势。
    if (toolLockHint(activeToolRef.current, next.mask)) selectTool("none");
  }, [selectTool]);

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

  // 浏览器只能在同步 beforeunload 事件中读取缓存。Tauri 关闭事件则显式拦截并确认。
  useEffect(() => {
    const tauriRuntime = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
    if (!tauriRuntime) {
      const handleWindowBeforeUnload = (event: BeforeUnloadEvent) => {
        handleBeforeUnload(event, closeGuardRef.current?.getCachedUnsavedProgress() ?? false);
      };
      window.addEventListener("beforeunload", handleWindowBeforeUnload);
      return () => window.removeEventListener("beforeunload", handleWindowBeforeUnload);
    }

    let disposed = false;
    let unlisten: (() => void) | null = null;
    const registerTauriCloseGuard = async () => {
      const { getCurrentWindow } = await import("@tauri-apps/api/window");
      if (disposed) return;
      const currentWindow = getCurrentWindow();
      const remove = await currentWindow.onCloseRequested(async (event) => {
        if (!shouldBlockClose(closeGuardRef.current?.getCachedUnsavedProgress() ?? false)) return;
        event.preventDefault();
        if (window.confirm("当前有未保存的进度，确定关闭游戏吗？")) {
          await currentWindow.destroy();
        }
      });
      if (disposed) remove();
      else unlisten = remove;
    };
    void registerTauriCloseGuard();
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  // 同步当前工具模式至渲染视口，并刷新悬停红绿反馈
  useEffect(() => {
    if (activeTool !== "none") inspectorRef.current?.clear();
    activeToolRef.current = activeTool;
    viewportRef.current?.setInteractionMode(activeTool === "none" ? "inspect" : "build");
    refreshHoverPreview(hoveredCoordRef.current, activeTool);
  }, [activeTool, refreshHoverPreview]);

  // 右侧抽屉展开/收起改变主画布宽度时，立即同步 Three.js 画布尺寸与正交投影比例
  useEffect(() => {
    viewportRef.current?.resize();
  }, [financeDrawerOpen, saveSlotsPanelOpen, advisorDrawerOpen, opinionDrawerOpen]);

  // 全局快捷键：Space 切换暂停/倍速；拖拽中 Tab 翻转折弯方向；Esc 作废拖拽 / 关闭确认框 / 退回检查模式
  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      // 按钮禁用时焦点可能落到 body。只有议会卡片禁用原生 Esc 取消行为。
      const dialog = document.querySelector("dialog[open]");
      if (dialog) {
        if (event.key === "Escape" && dialog.classList.contains("council-card")) event.preventDefault();
        event.stopPropagation();
        return;
      }
      if (
        event.target instanceof Element &&
        event.target.closest(".finance-drawer, .advisor-drawer, .advisor-highlight-bar, .council")
      ) return;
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
        isFacilityTool(activeToolRef.current) &&
        (event.code === "KeyR" || event.key.toLowerCase() === "r") &&
        !event.ctrlKey && !event.metaKey && !event.altKey && !isEditableTarget(event.target)
      ) {
        event.preventDefault();
        buildInput.rotate(event.repeat);
        if (!event.repeat) {
          showFacilityPreview(activeToolRef.current, hoveredCoordRef.current);
        }
        return;
      }

      if (event.key === "Tab") {
        const session = buildInput.drag;
        if (session && (session.tool === "road" || session.tool === "power_line")) {
          event.preventDefault();
          if (event.repeat) return;
          session.bend = flipBend(session.bend);
          syncDragPreview(session);
        }
        return;
      }

      if (event.key === "Escape" && !event.repeat) {
        if (buildInput.awaitingConfirm) {
          event.preventDefault();
          finishPendingConfirm();
          return;
        }
        if (activeToolRef.current !== "none") {
          event.preventDefault();
          selectTool("none");
        } else {
          inspectorRef.current?.clear();
        }
      }
    };
    window.addEventListener("keydown", handleKeyDown, { capture: true });
    return () => {
      window.removeEventListener("keydown", handleKeyDown, { capture: true });
    };
  }, [buildInput, finishPendingConfirm, handleSelectSpeed, selectTool, showFacilityPreview, syncDragPreview]);

  // 初始化 SimBridge 与 Three.js 渲染视口
  useEffect(() => {
    let disposed = false;
    const bundle = createSimBridge();
    bridgeBundleRef.current = bundle;
    const closeGuard = createCloseGuard();
    closeGuardRef.current = closeGuard;
    const controls = createFinanceController(bundle.bridge, (next) => {
      // 援助可能在拖建途中弹出，避免弹窗上的松手事件提交地图操作。
      if (next.aid?.status === "open" && buildInput.drag) resetBuildInput();
      setFinance(next);
    });
    financeRef.current = controls;
    const advisorController = createAdvisorController(bundle.bridge, setAdvisor, highlightActions.onClear);
    advisorRef.current = advisorController;
    const freeQuestionController = createFreeQuestionController(
      bundle.bridge,
      () => syncStateRef.current.cityEpoch,
      setFreeQuestion,
    );
    freeQuestionRef.current = freeQuestionController;
    const inspector = createTileInspector(bundle.bridge, () => syncStateRef.current.cityEpoch, setInspection);
    inspectorRef.current = inspector;
    const overlay = createUtilityOverlayController(bundle.bridge, (layer, cells) => {
      viewportRef.current?.setOverlay(layer, cells);
    });
    overlayRef.current = overlay;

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
      if (buildInput.drag) syncDragPreview(buildInput.drag);
    };

    const syncStarterChecklist = (source: StateFrame | FullSnapshot) => {
      const previous = starterChecklistRef.current;
      const next = updateStarterChecklist(previous, source.city_epoch, source.hud, tileCacheRef.current.values());
      if (
        previous.cityEpoch === next.cityEpoch &&
        STARTER_STEP_IDS.every((id) => previous.progress[id] === next.progress[id])
      ) return;
      starterChecklistRef.current = next;
      setStarterChecklist(next);
    };

    const updateHudFromKernel = (source: StateFrame | FullSnapshot) => {
      const nextHud = source.hud;
      if (hudRef.current?.is_bankrupt && !nextHud.is_bankrupt) {
        setToast((current) => current?.bankrupt ? null : current);
      }
      controls.sync(source);
      hudRef.current = nextHud;
      if (nextHud.speed !== "paused") {
        lastRunningSpeedRef.current = nextHud.speed;
      }
      setHud(nextHud);
      refreshHoverPreview(hoveredCoordRef.current, activeToolRef.current);
      if (buildInput.drag) syncDragPreview(buildInput.drag);
    };

    const opinionController = createOpinionController(
      () => bundle.bridge.proposalStatus(),
      () => syncStateRef.current.cityEpoch,
      (view) => {
        setOpinion(view);
        if (view.phase === "ready" && view.data) councilRef.current?.onPending(view.data.pending);
      },
    );
    opinionRef.current = opinionController;
    const councilController = createCouncilController(
      (id, choice) => bundle.bridge.proposalResolve(id, choice),
      () => opinionController.refresh(),
      setCouncil,
    );
    councilRef.current = councilController;

    const resetTransientUi = (clearOverlaySelection = false) => {
      showToast(null);
      inspector.clear();
      // 读档强制替换时清掉图层选择；纪元切换的重同步保留用户已开启的图层，
      // 由新快照重新拉取（与 0.0.5.0 行为一致）。
      if (clearOverlaySelection) selectOverlay(null);
      overlay.reset();
      setHoverReadout(null);
      hoveredCoordRef.current = null;
      setPendingConfirm(null);
      setPreviewBanner(null);
      setDrawer((current) => current === "slots" ? current : null);
      advisorController.reset();
      freeQuestionController.reset();
      councilController.reset();
      opinionController.reset();
      resetBuildInput();
      viewportRef.current?.setHoverPreviewStatus("inspect");
    };

    const applyFullSnapshot = (snapshot: FullSnapshot, force = false, fromResync = false) => {
      const sync = syncStateRef.current;
      if (disposed || (!force && sync.resyncing)) return;
      if (!shouldApplyFullSnapshot(sync.cityEpoch, snapshot.city_epoch, force)) return;
      const sameCityResync = fromResync && !force && sync.cityEpoch === snapshot.city_epoch;
      if (force || sync.cityEpoch !== snapshot.city_epoch) resetTransientUi(force);
      sync.cityEpoch = snapshot.city_epoch;
      sync.stateSeq = snapshot.state_seq;
      void opinionController.onFullSnapshot(sameCityResync);
      closeGuard.updateCurrent({ cityEpoch: snapshot.city_epoch, stateSeq: snapshot.state_seq });
      setCityName(displayCityName(snapshot.city_name));
      setDisplayVersion(snapshot.display_version);
      publishMilestones(updateMilestones(
        milestonesRef.current, snapshot.city_epoch, snapshot.hud.milestone_mask, force ? "load" : "snapshot",
      ));
      updateHudFromKernel(snapshot);
      applySnapshotTiles(snapshot.tiles, true);
      syncStarterChecklist(snapshot);
      void overlay.sync(snapshot);
      void inspector.refresh(snapshot.tiles);
    };

    const requestFullResync = async () => {
      if (syncStateRef.current.resyncing || disposed) return;
      syncStateRef.current.resyncing = true;
      let snapshot: FullSnapshot;
      try {
        bundle.recordResync();
        snapshot = await bundle.bridge.getFullSnapshot();
      } finally {
        syncStateRef.current.resyncing = false;
      }
      applyFullSnapshot(snapshot, false, true);
    };

    const handleStateFrame = (frame: StateFrame) => {
      if (disposed) return;
      closeGuard.updateCurrent({ cityEpoch: frame.city_epoch, stateSeq: frame.state_seq });
      const sync = syncStateRef.current;
      // 城市纪元切换或状态帧跳号时触发全量快照兜底（tech-architecture §5.2）
      if (frame.city_epoch !== sync.cityEpoch) {
        resetTransientUi();
        publishMilestones(EMPTY_MILESTONES);
        // 旧城缺电、缺水图标独立于图层开关，在等待新快照时一并清空。
        viewportRef.current?.applyTiles([], true);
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
      const previous = hudRef.current;
      updateHudFromKernel(frame);
      if (frame.dirty_tiles.length > 0) {
        applySnapshotTiles(frame.dirty_tiles, false);
      }
      // 重同步期间仍可能收到序号连续的旧城帧，清单和图层都等全量快照确认城市与版本。
      if (!sync.resyncing) {
        councilController.onFrame(frame.council_pending_id);
        publishMilestones(updateMilestones(milestonesRef.current, frame.city_epoch, frame.hud.milestone_mask, "frame"));
        syncStarterChecklist(frame);
      }
      const revisionChanged = frame.overlay_rev !== overlay.revision;
      if (revisionChanged && !sync.resyncing) void overlay.sync(frame);
      void inspector.syncFrame(frame, previous, revisionChanged);
    };
    handleStateFrameRef.current = handleStateFrame;

    const saveUiController = createSaveUiController({
      bridge: bundle.bridge,
      onLoadSnapshot: (snapshot) => applyFullSnapshot(snapshot, true),
      onProgressChanged: (position) => closeGuard.setBaseline(position),
    });
    saveUiControllerRef.current = saveUiController;
    const unsubscribeSaveUi = saveUiController.subscribe(() => {
      setSaveUi(saveUiController.getSnapshot());
    });
    setSaveUi(saveUiController.getSnapshot());

    const saveSlotsController = createSaveSlotsUiController({
      bridge: bundle.bridge,
      onLoadSnapshot: (snapshot) => applyFullSnapshot(snapshot, true),
      onSlotsChanged: () => saveUiController.refreshSlotInfo(),
      onProgressChanged: (position) => closeGuard.setBaseline(position),
    });
    saveSlotsControllerRef.current = saveSlotsController;
    const unsubscribeSaveSlotsUi = saveSlotsController.subscribe(() => {
      setSaveSlotsUi(saveSlotsController.getSnapshot());
    });
    setSaveSlotsUi(saveSlotsController.getSnapshot());

    const lobby = createLobbyUiController({
      bridge: bundle.bridge,
      onLoadSnapshot: (snapshot) => {
        if (disposed) return;
        applyFullSnapshot(snapshot, true);
        closeGuard.setBaseline({ cityEpoch: snapshot.city_epoch, stateSeq: snapshot.state_seq });
        setLobbyMode(null);
      },
    });

    const handleBuildDragStart = (coord: TileCoord) => {
      const tool = activeToolRef.current;
      if (tool === "none") return;
      const session = buildInput.start(tool, coord);
      if (!session) setPendingConfirm(null);
      syncDragPreview(session);
    };

    const handleBuildDragMove = (coord: TileCoord) => {
      const session = buildInput.move(coord);
      if (session) syncDragPreview(session);
    };

    const handleBuildDragEnd = async (endCoord: TileCoord | null) => {
      const session = buildInput.end();
      if (!session) return;
      const finalEnd = endCoord ?? session.end;

      if (session.tool === "power_line" || isFacilityTool(session.tool)) {
        const command = utilityCommand(
          session.tool,
          session.start,
          session.tool === "power_line" ? finalEnd : endCoord,
          session.bend,
          buildInput.rotation,
          session.moved,
          milestonesRef.current.mask,
        );
        if (isFacilityTool(session.tool)) {
          refreshHoverPreview(command ? endCoord : null, session.tool);
        } else {
          syncDragPreview(null);
        }
        if (!command) {
          if (endCoord && isFacilityTool(session.tool)) {
            showToast({ tone: "info", text: `已取消放置，请单击地块建造${FACILITIES[session.tool].name}` });
          }
          return;
        }
        try {
          const result = await bundle.bridge.dispatch(command);
          if (!disposed) showToast(utilityFeedback(session.tool, result));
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
          showToast(commandErrorToast(result));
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
          showToast(commandErrorToast(result));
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
      const needsConfirmation = buildInput.bulldoze(summary.needsConfirm, () => {
        void dispatchBulldozeRect(summary.command);
      });
      if (needsConfirmation) {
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
        // 浮卡从锚点向上展开，预留水塔与电站同框时的两行说明。
        const anchorY = Math.min(Math.max((projected?.y ?? stageHeight / 2) - 12, 160), stageHeight - 160);

        const confirmState: PendingBulldozeConfirm = {
          removableCount: summary.removableCount,
          facilities: summary.facilities,
          refundCents: summary.refundCents,
          anchorX,
          anchorY,
        };
        setPendingConfirm(confirmState);
        return;
      }

      syncDragPreview(null);
    };

    const handleBuildDragCancel = () => selectTool("none");

    let unsubscribe: (() => void) | null = null;

    const host = canvasHostRef.current;
    if (host) {
      viewportRef.current = new CityViewport({
        container: host,
        buildings: BUILDINGS_DATA.buildings,
        initialMode: activeToolRef.current === "none" ? "inspect" : "build",
        instantTransitions: isE2e,
        onTileClick: (coord) => {
          if (activeToolRef.current !== "none") return;
          const index = tileIndex(coord);
          const tile = tileCacheRef.current.get(index);
          if (tile && tile.occupancy !== "empty") setDrawer((current) => current === "slots" ? current : null);
          void inspector.select(index, tile);
        },
        onBuildDragStart: handleBuildDragStart,
        onBuildDragMove: handleBuildDragMove,
        onBuildDragEnd: (coord) => {
          void handleBuildDragEnd(coord);
        },
        onBuildDragCancel: handleBuildDragCancel,
        onTileHover: (coord) => {
          if (!coord) buildInput.move(null);
          refreshHoverPreview(coord, activeToolRef.current);
        },
        onSecondaryCancel: handleBuildDragCancel,
      });
    }

    const bootstrap = async () => {
      unsubscribe = await bundle.bridge.subscribeState(handleStateFrame);
      const initialSnapshot = await bundle.bridge.getFullSnapshot();
      applyFullSnapshot(initialSnapshot);
      closeGuard.initialize({
        cityEpoch: initialSnapshot.city_epoch,
        stateSeq: initialSnapshot.state_seq,
      });
      void saveUiController.refreshSlotInfo();
      void saveSlotsController.refresh();
      if (!disposed) {
        setLobbyController(lobby);
        if (launchLobby) void lobby.refresh();
      }
    };

    void bootstrap();

    return () => {
      disposed = true;
      controls.dispose();
      financeRef.current = null;
      advisorController.dispose();
      advisorRef.current = null;
      freeQuestionController.dispose();
      freeQuestionRef.current = null;
      overlay.reset();
      overlayRef.current = null;
      unsubscribeSaveUi();
      saveUiControllerRef.current = null;
      unsubscribeSaveSlotsUi();
      saveSlotsControllerRef.current = null;
      opinionController.dispose();
      opinionRef.current = null;
      councilController.dispose();
      councilRef.current = null;
      closeGuardRef.current = null;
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
  }, [buildInput, dispatchBulldozeRect, highlightActions, isE2e, launchLobby, publishMilestones, refreshHoverPreview, resetBuildInput, selectOverlay, selectTool, showToast, syncDragPreview]);

  // 抽屉和议会卡共享舆情查询，切到其他抽屉或直接关闭时也能停止补拉。
  const opinionVisible = lobbyMode === null && (opinionDrawerOpen || council.open);
  useEffect(() => {
    void opinionRef.current?.setVisible(opinionVisible);
  }, [opinionVisible]);

  const handleResetCamera = () => {
    viewportRef.current?.resetCamera();
  };

  const showDrawer = (next: WorkspaceDrawer) => {
    if (next) inspectorRef.current?.clear();
    if (next === "slots") void saveSlotsControllerRef.current?.refresh();
    if (next === "advisor") void advisorRef.current?.refresh();
    setDrawer(next);
  };

  const focusAlertTile = (index: number) => {
    inspectorRef.current?.clear();
    setDrawer(null);
    selectTool("none");
    viewportRef.current?.focusTile(index);
  };

  const modeAttr = activeTool === "none" ? "inspect" : "build";
  const modeLabel = TOOL_BUTTONS.find((meta) => meta.tool === activeTool)?.modeLabel;
  const currentSpeed: SimSpeed = hud?.speed ?? "paused";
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
  const saveSlotSummary = saveUiControllerRef.current?.getSlotSummary()
    ?? formatSaveSlotSummary(saveUi.saveSlotInfo);
  const saveControlsBusy = saveUi.saveBusy || saveUi.loadBusy;
  const loadDisabled = !saveUiControllerRef.current || isLoadDisabled(saveUi);
  const returnToLobby = () => {
    highlightActions.onClear();
    setDrawer(null);
    setLobbyMode("return");
    void lobbyController?.refresh();
  };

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
          <div className="hud-brand" data-testid="hud-city-name" aria-label={cityName}>
            <span className="hud-brand-dot" />
            <span className="hud-brand-name">{cityName}</span>
          </div>
          <button
            type="button"
            className="hud-action-button"
            data-testid="btn-open-lobby"
            disabled={!lobbyController || saveControlsBusy || saveSlotsUi.busy}
            onClick={() => {
              if (advisorDrawerOpen || settingsDrawerOpen) setDrawer(null);
              if (closeGuardRef.current?.getCachedUnsavedProgress()) setLobbyMode("confirm");
              else returnToLobby();
            }}
          >
            大厅
          </button>
          <div className="hud-divider" />
          <div className="hud-item">
            <span className="hud-label">国库余额</span>
            <span className="hud-value" data-testid="hud-treasury">
              {hud ? formatYuan(hud.treasury_cents) : "¥--"}
            </span>
          </div>
          <FinanceHudAlerts hud={hud} />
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
          <HappinessHud hud={hud} />
          <UtilityHud hud={hud} />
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
          <ActivePolicies view={opinion} tick={hud?.tick ?? 0} />
          {!lobbyMode && (
            <CouncilPanel
              view={council}
              fallbackFocus={opinionToggleRef}
              onOpen={() => councilRef.current?.open()}
              onDefer={() => councilRef.current?.defer()}
              onChoose={(choice) => void councilRef.current?.choose(choice)}
            />
          )}
          <button
            type="button"
            ref={opinionToggleRef}
            className="hud-action-button"
            data-testid="opinion-toggle"
            data-active={opinionDrawerOpen}
            aria-expanded={opinionDrawerOpen}
            aria-controls={opinionDrawerOpen ? "opinion-drawer" : undefined}
            onClick={(event) => {
              event.currentTarget.blur();
              showDrawer(opinionDrawerOpen ? null : "opinion");
            }}
          >
            市民舆情
          </button>
          <button
            type="button"
            className="hud-action-button"
            data-testid="settings-toggle"
            data-active={settingsDrawerOpen}
            aria-expanded={settingsDrawerOpen}
            aria-controls={settingsDrawerOpen ? "settings-drawer" : undefined}
            onClick={(event) => {
              event.currentTarget.blur();
              showDrawer(settingsDrawerOpen ? null : "settings");
            }}
          >
            设置
          </button>
          {advisorVisible && (
            <button
              type="button"
              className="hud-action-button"
              data-testid="advisor-toggle"
              data-active={advisorDrawerOpen}
              aria-expanded={advisorDrawerOpen}
              aria-controls={advisorDrawerOpen ? "advisor-drawer" : undefined}
              onClick={(event) => {
                event.currentTarget.blur();
                showDrawer(advisorDrawerOpen ? null : "advisor");
              }}
            >
              AI 顾问
            </button>
          )}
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
          <div className="save-slot-control" aria-label="存档">
            <span className="save-slot-summary" data-testid="save-slot-summary" title={saveSlotSummary}>
              {saveSlotSummary}
            </span>
            <div className="save-slot-actions">
              <button
                type="button"
                className="hud-action-button"
                data-testid="btn-save-game"
                disabled={!saveUiControllerRef.current || saveControlsBusy}
                aria-busy={saveUi.saveBusy}
                onClick={(event) => {
                  event.currentTarget.blur();
                  void saveUiControllerRef.current?.save();
                }}
              >
                {saveUi.saveBusy ? "保存中…" : "保存"}
              </button>
              <button
                type="button"
                className="hud-action-button"
                data-testid="btn-load-game"
                disabled={loadDisabled}
                aria-busy={saveUi.loadBusy}
                onClick={(event) => {
                  event.currentTarget.blur();
                  void saveUiControllerRef.current?.load();
                }}
              >
                {saveUi.loadBusy ? "读取中…" : "读取"}
              </button>
              <button
                type="button"
                className="hud-action-button"
                data-testid="btn-save-slots"
                data-active={saveSlotsPanelOpen ? "true" : "false"}
                aria-expanded={saveSlotsPanelOpen}
                onClick={(event) => {
                  event.currentTarget.blur();
                  showDrawer(saveSlotsPanelOpen ? null : "slots");
                }}
              >
                存档槽
              </button>
            </div>
            {saveUi.saveFeedback && (
              <span
                className="save-feedback"
                data-testid="save-feedback"
                data-kind={saveUi.saveFeedback.kind}
                role="status"
                aria-live="polite"
              >
                {saveUi.saveFeedback.text}
              </span>
            )}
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
            title="查看财政收支、调整税率与拨款"
            onClick={(event) => {
              event.currentTarget.blur();
              showDrawer(financeDrawerOpen ? null : "finance");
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

      <div
        className="workspace-shell"
        data-drawer-open={
          financeDrawerOpen || saveSlotsPanelOpen || advisorDrawerOpen || opinionDrawerOpen || settingsDrawerOpen
            ? "true" : "false"
        }
      >
        <main className="viewport-stage" ref={stageRef}>
        <div className="canvas-host" ref={canvasHostRef} />

        <OverlayControls active={activeOverlay} onSelect={selectOverlay} />

        {shouldShowStarterChecklist({
          lobbyMode,
          skipped: starterSkipped,
          cityEpoch: starterChecklist.cityEpoch,
          hasHud: hud !== null,
        }) && (
          <StarterChecklistPanel
            progress={starterChecklist.progress}
            population={hud?.population ?? 0}
            milestoneMask={milestones.mask}
            collapsed={starterCollapsed}
            onToggleCollapsed={toggleStarterCollapsed}
            onSkip={skipStarterChecklist}
          />
        )}

        <div className="viewport-panels">
          <MilestoneBanner
            mask={milestones.bannerMask}
            onClose={() => publishMilestones({ ...milestonesRef.current, bannerMask: 0 })}
          />
          <AlertStrip
            alerts={hud?.alerts ?? []}
            onFocusTile={focusAlertTile}
            onOpenFinance={() => showDrawer("finance")}
          />
          {activeTool === "none" && inspection && (
            <TileInspectorPanel view={inspection} hud={hud} onClose={() => inspectorRef.current?.clear()} />
          )}
        </div>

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
                {pendingConfirm.facilities && `（含${pendingConfirm.facilities}）`}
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

        <BankruptBuildNotice hud={hud} rejected={!!toast?.bankrupt} />

        {advisorHighlight && !advisorDrawerOpen && lobbyMode === null && (
          <div className="advisor-highlight-bar" data-testid="advisor-highlight-bar">
            <span>已高亮 · {advisorHighlight.label}</span>
            <ClearAdvisorHighlightButton onClear={highlightActions.onClear} />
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

        <BuildToolbar activeTool={activeTool} milestoneMask={milestones.mask} onSelect={selectTool} />
        </main>

        {saveSlotsPanelOpen && (
          <aside className="save-slots-drawer" data-testid="save-slots-panel" aria-label="存档槽面板">
            <div className="save-slots-drawer-header">
              <div className="finance-drawer-title">存档槽</div>
              <button
                type="button"
                className="finance-close-button"
                onClick={() => setDrawer(null)}
              >
                关闭
              </button>
            </div>
            <div className="save-slots-drawer-body">
              {saveSlotsUi.list?.has_unsaved_progress && (
                <div className="save-slots-unsaved" data-testid="unsaved-progress-indicator" role="status">
                  有未保存的进度
                </div>
              )}

              {saveSlotsUi.listError && (
                <div className="save-slots-error" role="alert">{saveSlotsUi.listError}</div>
              )}

              {saveSlotsUi.pendingConfirmation && (
                <div className="save-slots-confirm" role="dialog" aria-label="确认存档操作">
                  <span>
                    {saveSlotsUi.pendingConfirmation.action === "save"
                      ? `确认覆盖 ${saveSlotsUi.pendingConfirmation.slot}？`
                      : `确认删除 ${saveSlotsUi.pendingConfirmation.slot}？`}
                  </span>
                  <div className="save-slots-confirm-actions">
                    <button
                      type="button"
                      className="confirm-btn confirm-btn-cancel"
                      data-testid="btn-slot-cancel"
                      onClick={() => saveSlotsControllerRef.current?.cancelPending()}
                    >
                      取消
                    </button>
                    <button
                      type="button"
                      className="confirm-btn confirm-btn-danger"
                      data-testid="btn-slot-confirm"
                      disabled={saveSlotsUi.busy}
                      onClick={() => void saveSlotsControllerRef.current?.confirmPending()}
                    >
                      {saveSlotsUi.pendingConfirmation.action === "save" ? "确认覆盖" : "确认删除"}
                    </button>
                  </div>
                </div>
              )}

              <section className="save-slots-section" aria-labelledby="manual-save-slots-title">
                <h3 id="manual-save-slots-title">手动存档</h3>
                <div className="save-slots-list">
                  {MANUAL_SAVE_SLOTS.map((slot) => {
                    const info = saveSlotsUi.list?.manual_slots.find((item) => item.slot === slot) ?? null;
                    const empty = !info || info.status === "empty";
                    const reason = info?.status === "corrupted"
                      ? info.message || "无法读取此存档"
                      : info?.status === "incompatible"
                        ? info.message || "当前版本无法读取此存档"
                        : null;
                    return (
                      <article className="save-slot-card" data-testid={`manual-slot-${slot}`} key={slot}>
                        <div className="save-slot-card-heading">
                          <strong>{slot}</strong>
                          <span className={`save-slot-status save-slot-status-${info?.status ?? "empty"}`}>
                            {info ? formatSaveSlotStatus(info.status) : "加载中"}
                          </span>
                        </div>
                        <div className="save-slot-card-meta">
                          <span>Tick：{info?.tick ?? "-"}</span>
                          <span>保存时间：{formatSaveSlotTime(info?.saved_at_unix_ms ?? null)}</span>
                          {reason && <span>原因：{reason}</span>}
                        </div>
                        <div className="save-slot-card-actions">
                          <button
                            type="button"
                            className="hud-action-button"
                            data-testid={`btn-slot-save-${slot}`}
                            disabled={saveSlotsUi.busy || !info}
                            onClick={() => void saveSlotsControllerRef.current?.requestSave(slot)}
                          >
                            保存到此槽
                          </button>
                          <button
                            type="button"
                            className="hud-action-button"
                            data-testid={`btn-slot-load-${slot}`}
                            disabled={saveSlotsUi.busy || empty}
                            onClick={() => void saveSlotsControllerRef.current?.loadSlot(slot)}
                          >
                            读取
                          </button>
                          <button
                            type="button"
                            className="hud-action-button"
                            data-testid={`btn-slot-delete-${slot}`}
                            disabled={saveSlotsUi.busy || empty}
                            onClick={() => saveSlotsControllerRef.current?.requestDelete(slot)}
                          >
                            删除
                          </button>
                        </div>
                      </article>
                    );
                  })}
                </div>
              </section>

              <section className="save-slots-section" aria-labelledby="autosave-slots-title">
                <h3 id="autosave-slots-title">自动存档 <span>只读，新到旧</span></h3>
                <div className="save-slots-list">
                  {saveSlotsUi.list?.autosaves.length ? saveSlotsUi.list.autosaves.map((info) => (
                    <article className="save-slot-card" data-testid={`autosave-${info.slot}`} key={info.slot}>
                      <div className="save-slot-card-heading">
                        <strong>{info.slot}</strong>
                        <span className={`save-slot-status save-slot-status-${info.status}`}>
                          {formatSaveSlotStatus(info.status)}
                        </span>
                      </div>
                      <div className="save-slot-card-meta">
                        <span>Tick：{info.tick ?? "-"}</span>
                        <span>保存时间：{formatSaveSlotTime(info.saved_at_unix_ms)}</span>
                        {(info.status === "corrupted" || info.status === "incompatible") && (
                          <span>
                            原因：{info.message || (info.status === "corrupted" ? "无法读取此存档" : "当前版本无法读取此存档")}
                          </span>
                        )}
                      </div>
                      <div className="save-slot-card-actions">
                        <button
                          type="button"
                          className="hud-action-button"
                          data-testid={`btn-slot-load-${info.slot}`}
                          disabled={saveSlotsUi.busy || info.status === "empty"}
                          onClick={() => void saveSlotsControllerRef.current?.loadSlot(info.slot)}
                        >
                          读取
                        </button>
                      </div>
                    </article>
                  )) : <div className="save-slots-empty">暂无自动存档</div>}
                </div>
              </section>

              {saveSlotsUi.loadFailure && (
                <div className="save-slots-load-error" role="alert">
                  <strong>读取失败：{saveSlotsUi.loadFailure.message}</strong>
                  {saveSlotsUi.loadFailure.fallback && (
                    <>
                      <span>
                        候选：{saveSlotsUi.loadFailure.fallback.slot} · 保存时间：{formatSaveSlotTime(saveSlotsUi.loadFailure.fallback.saved_at_unix_ms)} · Tick {saveSlotsUi.loadFailure.fallback.tick}
                        {saveSlotsUi.loadFailure.fallback.month !== null && ` · 第 ${saveSlotsUi.loadFailure.fallback.month} 月`}
                      </span>
                      <button
                        type="button"
                        className="hud-action-button"
                        data-testid="btn-restore-fallback"
                        disabled={saveSlotsUi.busy}
                        onClick={() => void saveSlotsControllerRef.current?.loadSlot(saveSlotsUi.loadFailure!.fallback!.slot)}
                      >
                        恢复最近自动存档
                      </button>
                    </>
                  )}
                </div>
              )}

              {saveSlotsUi.feedback && (
                <div
                  className="save-slots-feedback"
                  data-testid="save-slots-feedback"
                  data-kind={saveSlotsUi.feedback.kind}
                  role="status"
                  aria-live="polite"
                >
                  {saveSlotsUi.feedback.text}
                </div>
              )}
            </div>
          </aside>
        )}

        {financeDrawerOpen && hud && (
          <FinanceDrawer
            key={finance.cityEpoch}
            hud={hud}
            view={finance}
            onChange={(field, value) => void financeRef.current?.change(field, value)}
            onOpenAid={() => financeRef.current?.openAid()}
            onClose={() => setDrawer(null)}
          />
        )}
        {opinionDrawerOpen && (
          <OpinionDrawer view={opinion} onClose={() => setDrawer(null)} />
        )}
        {settingsDrawerOpen && bridgeBundleRef.current && (
          <AiSettingsDrawer bridge={bridgeBundleRef.current.bridge} onClose={() => setDrawer(null)} />
        )}
        {advisorDrawerOpen && (
          <AdvisorDrawer
            view={advisor}
            tick={hud?.tick ?? 0}
            highlightControls={{
              ...highlightActions,
              activeRuleKey: advisorHighlight?.ruleKey ?? null,
            }}
            onDiagnose={(query) => void advisorRef.current?.diagnose(query, milestones.cityEpoch)}
            onDecide={(id, decision) => void advisorRef.current?.decide(id, decision)}
            onRefresh={() => void advisorRef.current?.refresh()}
            onClose={() => setDrawer(null)}
            freeQuestion={{
              view: freeQuestion,
              onInput: (text) => freeQuestionRef.current?.setInput(text),
              onSubmit: () => void freeQuestionRef.current?.submit(),
            }}
          />
        )}
      </div>
      {lobbyMode ? (
        <LaunchLobby
          mode={lobbyMode}
          controller={lobbyController}
          currentCityName={cityName}
          hasUnsavedProgress={closeGuardRef.current?.getCachedUnsavedProgress() ?? false}
          onReturn={returnToLobby}
          onResume={() => setLobbyMode(null)}
        />
      ) : (
        <EmergencyAidDialog
          aid={finance.aid}
          onAccept={() => void financeRef.current?.acceptAid()}
          onDismiss={() => financeRef.current?.dismissAid()}
        />
      )}
    </div>
  );
}
