import {
  BoxGeometry,
  Color,
  DirectionalLight,
  DoubleSide,
  EdgesGeometry,
  HemisphereLight,
  InstancedBufferAttribute,
  InstancedMesh,
  LineBasicMaterial,
  LineSegments,
  Matrix4,
  Mesh,
  MeshBasicMaterial,
  MeshLambertMaterial,
  Object3D,
  OrthographicCamera,
  Plane,
  PlaneGeometry,
  Raycaster,
  Scene,
  Vector2,
  Vector3,
  WebGLRenderer,
  type BufferGeometry,
  type CanvasTexture,
} from "three";
import {
  MAP_HEIGHT,
  MAP_WIDTH,
  TILE_COUNT,
  TILE_FLAG_ABANDONED,
  type AdvisorHighlight,
  type BuildingGameDataEntry,
  type FpsStats,
  type OverlayLayer,
  type TileCoord,
  type TileSnapshot,
  type ZoneKind,
} from "@gecheng/shared-protocol";
import { addAdvisorHighlight } from "./advisor-highlight";
import {
  getRoadSliceUvOffset,
  getZoneTileColorHex,
  resolveBuildingBucketKey,
  resolveTileVisualKind,
  selectRoadSliceIndex,
} from "./build-math";
import {
  IsometricCameraController,
  type ViewportInteractionMode,
} from "./camera-controller";
import {
  FALLBACK_COM_LV1_VISUAL_SPEC,
  FALLBACK_IND_LV1_VISUAL_SPEC,
  FALLBACK_RES_LV1_VISUAL_SPEC,
  buildMergedVisualSpecGeometry,
  createBuildingMaterial,
  createConstructionScaffoldGeometry,
  createGroundGridTexture,
  createRoadAtlasMaterial,
  createRoadAtlasTexture,
  createRoadSliceGeometry,
  createZoneTileGeometry,
  mergeGeometries,
} from "./geometry-builder";
import { resolvePaletteColor, SCENE_COLORS } from "./palette";
import { UtilityVisuals } from "./power-visuals";
import { updateTerrainIndex, type TerrainSurfaceKind } from "./terrain-visuals";

export type { ViewportInteractionMode } from "./camera-controller";
export {
  ADVISOR_HIGHLIGHT_COLORS, VISUAL_COLOR_PALETTE, SCENE_COLORS, ENVIRONMENT_COLORS,
  powerOverlayStyle, waterOverlayStyle,
  pollutionOverlayStyle, landValueOverlayStyle, resolvePaletteColor,
} from "./palette";
export { collectOutageIcons } from "./power-visuals";
export {
  describeTerrain,
  terrainSurfaceKind,
  unbuildableTerrainHint,
  updateTerrainIndex,
  type TerrainSurfaceKind,
} from "./terrain-visuals";
export {
  FALLBACK_COM_LV1_VISUAL_SPEC,
  FALLBACK_IND_LV1_VISUAL_SPEC,
  FALLBACK_RES_LV1_VISUAL_SPEC,
  FALLBACK_ROAD_VISUAL_SPEC,
  buildMergedVisualSpecGeometry,
  createConstructionScaffoldGeometry,
  createRoadAtlasMaterial,
  createRoadAtlasTexture,
  createRoadSliceGeometry,
  createZoneTileGeometry,
} from "./geometry-builder";
export {
  BANKRUPT_MESSAGE,
  BULLDOZE_CONFIRM_THRESHOLD,
  CORE_2X2_BUILDING_IDS,
  DEMAND_MAX,
  DEMAND_MIN,
  FINANCE_DRAWER_WIDTH_PX,
  FINANCE_EMPTY_MESSAGE,
  FINANCE_TABLE_COLUMNS,
  MAX_MONTHLY_RECORD_ROWS,
  ROAD_REFUND_RATE_PERCENT,
  ROAD_UNIT_COST_CENTS,
  UNEMPLOYMENT_BP_MAX,
  UNEMPLOYMENT_BP_MIN,
  ZONE_UNIT_COST_CENTS,
  clampDemandValue,
  computeDemandBarMetrics,
  coordToTileIndex,
  expandRectTiles,
  expandRoadPath,
  formatGameDate,
  formatMonthLabel,
  formatPopulation,
  formatShortfall,
  formatSignedCurrencyYuan,
  formatSignedYuan,
  formatUnemploymentBp,
  formatYuan,
  buildingModelId,
  getRoadSliceUvOffset,
  getZoneTileColorHex,
  isCore2x2BuildingId,
  isInMapBounds,
  needsBulldozeConfirm,
  previewRoadCost,
  previewZoneCost,
  resolveBuildingBucketKey,
  resolveSpaceToggleSpeed,
  resolveTileVisualKind,
  selectRecentMonthlyRecords,
  selectRoadSliceIndex,
  sortMonthlyRecordsDesc,
  type BulldozeConfirmOptions,
  type BulldozeConfirmResult,
  type Core2x2BuildingId,
  type DemandBarDirection,
  type DemandBarMetrics,
  type FinanceTableColumnDef,
  type FinanceTableColumnKey,
  type RoadCostPreview,
  type RunningSimSpeed,
  type SpaceToggleSpeedResult,
  type TileSnapshotLookup,
  type TileVisualKind,
  type TileVisualState,
} from "./build-math";

/** 悬停地块反馈状态（用于本地红绿预览，零 IPC） */
export type HoverPreviewStatus = "inspect" | "valid" | "invalid";

/** 多格拖拽/框选预览单项状态 */
export type PreviewTileStatus = "valid" | "invalid" | "bulldoze";

export interface PreviewTileItem {
  coord: TileCoord;
  status: PreviewTileStatus;
}

/** 与 shared-protocol 的 FpsStats 完全对齐 */
export type RendererFpsStats = FpsStats;

export interface CityViewportOptions {
  container: HTMLElement;
  /** 来自 packages/game-data/buildings.json 的建筑定义（用于读取 visualSpec） */
  buildings?: ReadonlyArray<BuildingGameDataEntry>;
  /** 初始交互模式（默认 "build" 与默认选中道路工具一致） */
  initialMode?: ViewportInteractionMode;
  /** ?e2e=1 时关闭相机缓动改为瞬时响应（D-T-44） */
  instantTransitions?: boolean;
  /** 地块单击回调（若未提供 onBuildDragEnd 时回退调用） */
  onTileClick?: (coord: TileCoord) => void;
  /** 建造模式下左键按下开始拖拽 */
  onBuildDragStart?: (coord: TileCoord) => void;
  /** 建造模式下左键拖拽移至新地块 */
  onBuildDragMove?: (coord: TileCoord) => void;
  /** 建造模式下左键松开完成拖拽（含单格点击；落点在地图外时传 null） */
  onBuildDragEnd?: (coord: TileCoord | null) => void;
  /** 建造模式下拖拽被右键或失焦中断作废 */
  onBuildDragCancel?: () => void;
  /** 悬停地块变化回调（由前端本地判断可建性，严禁发 IPC） */
  onTileHover?: (coord: TileCoord | null) => void;
  /** 建造模式下右键单击取消施工回调 */
  onSecondaryCancel?: () => void;
}

interface FrameSample {
  timeMs: number;
  dtMs: number;
}

const MAX_FRAME_SAMPLES = 7200; // 约 120s @ 60fps
const DEFAULT_STATS_WINDOW_SEC = 60;

const PREVIEW_COLOR_VALID = new Color(SCENE_COLORS.hoverValid);
const PREVIEW_COLOR_INVALID = new Color(SCENE_COLORS.hoverInvalid);
const PREVIEW_COLOR_BULLDOZE = new Color(0xf97316);

// 水面低于区划顶面（0.026），山地也低于悬停和拖拽预览（0.075 / 0.09）。
const TERRAIN_SURFACES = {
  water: { height: 0.008, color: new Color(SCENE_COLORS.terrainWater) },
  mountain: { height: 0.04, color: new Color(SCENE_COLORS.terrainMountain) },
};

const ZONE_COLOR_RESIDENTIAL = new Color(getZoneTileColorHex("residential"));
const ZONE_COLOR_COMMERCIAL = new Color(getZoneTileColorHex("commercial"));
const ZONE_COLOR_INDUSTRIAL = new Color(getZoneTileColorHex("industrial"));
const NORMAL_TINT = new Color(0xffffff);

interface BuildingInstanceBucket {
  readonly defId: string;
  readonly geometry: BufferGeometry;
  readonly material: MeshLambertMaterial;
  readonly mesh: InstancedMesh;
  readonly abandonedByTile: Map<number, boolean>;
  readonly abandonedTint: Color;
}

/**
 * 64×64 城市地图 Three.js 正交渲染视口（tech-architecture §8、T4）
 * - 16 张道路切片合入单张 4×4 图集 + 单 InstancedMesh（1 格与 100 格 DrawCall 恒定不变）
 * - Lambert 材质 + 固定主光 / 半球光，关闭全城实时阴影
 * - 悬停拾取与拖拽预览仅对 y = 0 平面解析求交，严禁调用 IPC
 */
export class CityViewport {
  private readonly container: HTMLElement;
  private readonly renderer: WebGLRenderer;
  private readonly scene: Scene;
  private readonly utilityVisuals: UtilityVisuals;
  private readonly camera: OrthographicCamera;
  // 保留 raycaster 与 groundPlane 字段名以兼容单测原型注入
  private readonly raycaster = new Raycaster();
  private readonly groundPlane = new Plane(new Vector3(0, 1, 0), 0);

  private readonly cameraController: IsometricCameraController;
  private readonly groundTexture: CanvasTexture | null;
  private readonly groundGeometry: BoxGeometry;
  private readonly groundMaterials: MeshLambertMaterial[];

  private terrainTiles: ReadonlyMap<number, TerrainSurfaceKind> = new Map();
  private readonly terrainGeometry = new BoxGeometry(1, 1, 1);
  private readonly terrainMaterial = new MeshLambertMaterial();
  private readonly terrainInstancedMesh: InstancedMesh;

  // 道路 16 切片实例化桶（单 InstancedMesh，1 DrawCall）
  private readonly roadAtlasTexture: CanvasTexture | null;
  private readonly roadGeometry: BufferGeometry;
  private readonly roadSliceUvArray: Float32Array;
  private readonly roadSliceUvAttr: InstancedBufferAttribute;
  private readonly roadMaterial: MeshLambertMaterial;
  private readonly roadInstancedMesh: InstancedMesh;
  /** tileIndex -> 规范化后的 road_mask (0..15) */
  private readonly roadTiles = new Map<number, number>();
  private readonly dummyObject = new Object3D();
  private readonly identityMatrix = new Matrix4();

  // 空区划着色实例化桶（单 InstancedMesh，按区划类别写入实例色）
  private readonly zoneGeometry: BufferGeometry;
  private readonly zoneMaterial: MeshLambertMaterial;
  private readonly zoneInstancedMesh: InstancedMesh;
  /** tileIndex -> 区划类型 */
  private readonly zoneTiles = new Map<number, ZoneKind>();

  // 施工中脚手架实例化桶（单 InstancedMesh，1 DrawCall）
  private readonly constructingGeometry: BufferGeometry;
  private readonly constructingMaterial: MeshLambertMaterial;
  private readonly constructingInstancedMesh: InstancedMesh;
  private readonly constructingTiles = new Set<number>();

  // 成品建筑实例化桶（按 def_id 分桶，每个型号 1 个 InstancedMesh）
  private readonly heatmapUniform = { value: 0 };
  private readonly buildingBuckets = new Map<string, BuildingInstanceBucket>();
  /** tileIndex -> 当前所在建筑桶的 def_id */
  private readonly buildingTileDefMap = new Map<number, string>();

  // 悬停高亮框与单格建造虚影
  private readonly hoverFillGeo: PlaneGeometry;
  private readonly hoverFillMat: MeshBasicMaterial;
  private readonly hoverFillMesh: Mesh;
  private readonly hoverBorderGeo: EdgesGeometry;
  private readonly hoverBorderMat: LineBasicMaterial;
  private readonly hoverBorderLines: LineSegments;
  private readonly ghostMaterial: MeshBasicMaterial;
  private readonly ghostMesh: Mesh;

  // 多格拖拽 / 推土机框选预览桶（单 InstancedMesh，仅在预览非空时显示）
  private readonly previewGeo: PlaneGeometry;
  private readonly previewMat: MeshBasicMaterial;
  private readonly previewInstancedMesh: InstancedMesh;
  private hasActiveMultiPreview = false;
  private removeAdvisorHighlight: (() => void) | null = null;

  private readonly onTileClick?: (coord: TileCoord) => void;
  private readonly onBuildDragStart?: (coord: TileCoord) => void;
  private readonly onBuildDragMove?: (coord: TileCoord) => void;
  private readonly onBuildDragEnd?: (coord: TileCoord | null) => void;
  private readonly onBuildDragCancel?: () => void;
  private readonly onTileHover?: (coord: TileCoord | null) => void;
  private readonly onSecondaryCancel?: () => void;
  private readonly resizeObserver: ResizeObserver | null;

  private mode: ViewportInteractionMode;
  private hoverStatus: HoverPreviewStatus = "valid";
  private lastPointerPos: { x: number; y: number } | null = null;
  private lastHoveredCoord: TileCoord | null = null;

  private rafId: number | null = null;
  private disposed = false;
  private lastTimeMs = 0;
  private frameCount = 0;
  private totalFrameMs = 0;
  private lastFrameMs = 16.67;
  private readonly frameSamples: FrameSample[] = [];
  private lastDrawCalls = 0;

  constructor(options: CityViewportOptions) {
    this.container = options.container;
    this.mode = options.initialMode ?? "build";
    this.onTileClick = options.onTileClick;
    this.onBuildDragStart = options.onBuildDragStart;
    this.onBuildDragMove = options.onBuildDragMove;
    this.onBuildDragEnd = options.onBuildDragEnd;
    this.onBuildDragCancel = options.onBuildDragCancel;
    this.onTileHover = options.onTileHover;
    this.onSecondaryCancel = options.onSecondaryCancel;

    this.scene = new Scene();
    this.scene.background = new Color(SCENE_COLORS.skyBackground);

    const width = Math.max(this.container.clientWidth, 1);
    const height = Math.max(this.container.clientHeight, 1);
    const aspect = width / height;
    this.camera = new OrthographicCamera(
      (-44 * aspect) / 2,
      (44 * aspect) / 2,
      44 / 2,
      -44 / 2,
      0.1,
      500,
    );

    this.renderer = new WebGLRenderer({
      antialias: true,
      stencil: true,
      powerPreference: "high-performance",
    });
    this.renderer.shadowMap.enabled = false;
    this.renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
    this.renderer.setSize(width, height);
    this.renderer.domElement.dataset.testid = "game-canvas";
    this.renderer.domElement.dataset.heatmap = "off";
    this.renderer.domElement.style.display = "block";
    this.renderer.domElement.style.width = "100%";
    this.renderer.domElement.style.height = "100%";
    this.renderer.domElement.style.touchAction = "none";
    this.container.appendChild(this.renderer.domElement);

    // 固定光照：1 盏半球光 + 1 盏定向主光，不开实时阴影（T4）
    const hemisphereLight = new HemisphereLight(
      SCENE_COLORS.hemiSky,
      SCENE_COLORS.hemiGround,
      0.85,
    );
    this.scene.add(hemisphereLight);

    const sunLight = new DirectionalLight(SCENE_COLORS.sunLight, 0.92);
    sunLight.position.set(52, 86, 36);
    this.scene.add(sunLight);

    // 64×64 棋盘草地地形块（程序化纹理合进单 Mesh，仅占 1 DrawCall）
    this.groundTexture = createGroundGridTexture(MAP_WIDTH, MAP_HEIGHT);
    const topMat = new MeshLambertMaterial({
      color: this.groundTexture ? 0xffffff : SCENE_COLORS.groundBaseTop,
      map: this.groundTexture,
    });
    const sideMat = new MeshLambertMaterial({
      color: SCENE_COLORS.groundSideDirt,
    });
    this.groundMaterials = [sideMat, sideMat, topMat, sideMat, sideMat, sideMat];
    this.groundGeometry = new BoxGeometry(MAP_WIDTH, 0.8, MAP_HEIGHT);
    const groundMesh = new Mesh(this.groundGeometry, this.groundMaterials);
    groundMesh.position.set(MAP_WIDTH / 2, -0.4, MAP_HEIGHT / 2);
    this.scene.add(groundMesh);

    this.terrainInstancedMesh = new InstancedMesh(
      this.terrainGeometry,
      this.terrainMaterial,
      TILE_COUNT,
    );
    this.terrainInstancedMesh.count = 0;
    this.terrainInstancedMesh.visible = false;
    this.terrainInstancedMesh.frustumCulled = false;
    this.scene.add(this.terrainInstancedMesh);

    // 16 切片道路单 InstancedMesh 桶（每实例通过 aSliceUv 偏移到 4×4 图集对应切片）
    this.roadAtlasTexture = createRoadAtlasTexture();
    this.roadGeometry = createRoadSliceGeometry();
    this.roadSliceUvArray = new Float32Array(TILE_COUNT * 2);
    this.roadSliceUvAttr = new InstancedBufferAttribute(this.roadSliceUvArray, 2);
    this.roadGeometry.setAttribute("aSliceUv", this.roadSliceUvAttr);
    this.roadMaterial = createRoadAtlasMaterial(this.roadAtlasTexture);
    this.roadInstancedMesh = new InstancedMesh(
      this.roadGeometry,
      this.roadMaterial,
      TILE_COUNT,
    );
    this.roadInstancedMesh.count = 0;
    this.roadInstancedMesh.visible = false;
    this.roadInstancedMesh.frustumCulled = false;
    this.scene.add(this.roadInstancedMesh);

    // 空区划着色单 InstancedMesh 桶（零实例时隐藏，避免多余 DrawCall）
    this.zoneGeometry = createZoneTileGeometry();
    this.zoneMaterial = new MeshLambertMaterial({
      color: 0xffffff,
      transparent: true,
      opacity: 0.72,
    });
    this.zoneInstancedMesh = new InstancedMesh(
      this.zoneGeometry,
      this.zoneMaterial,
      TILE_COUNT,
    );
    this.zoneInstancedMesh.count = 0;
    this.zoneInstancedMesh.renderOrder = -2;
    this.zoneInstancedMesh.visible = false;
    this.zoneInstancedMesh.frustumCulled = false;
    this.scene.add(this.zoneInstancedMesh);

    // 统一施工脚手架单 InstancedMesh 桶
    this.constructingGeometry = createConstructionScaffoldGeometry();
    this.constructingMaterial = new MeshLambertMaterial({
      vertexColors: true,
    });
    this.constructingInstancedMesh = new InstancedMesh(
      this.constructingGeometry,
      this.constructingMaterial,
      TILE_COUNT,
    );
    this.constructingInstancedMesh.count = 0;
    this.constructingInstancedMesh.visible = false;
    this.constructingInstancedMesh.frustumCulled = false;
    this.scene.add(this.constructingInstancedMesh);

    // 按 buildings.json visualSpec 初始化成品建筑实例化桶（保证 res_lv1 始终可用）
    this.initBuildingBuckets(options.buildings);
    this.utilityVisuals = new UtilityVisuals(this.scene, (defId) => {
      const key = resolveBuildingBucketKey(defId, this.buildingBuckets);
      return this.buildingBuckets.get(key)?.geometry.boundingBox?.max.y ?? 1;
    });

    // 悬停预览填充面与边框（本地实时红绿反馈）
    this.hoverFillGeo = new PlaneGeometry(0.96, 0.96);
    this.hoverFillMat = new MeshBasicMaterial({
      color: SCENE_COLORS.hoverValid,
      transparent: true,
      opacity: 0.32,
      side: DoubleSide,
      depthWrite: false,
    });
    this.hoverFillMesh = new Mesh(this.hoverFillGeo, this.hoverFillMat);
    this.hoverFillMesh.rotation.x = -Math.PI / 2;
    this.hoverFillMesh.position.y = 0.075;
    this.hoverFillMesh.visible = false;
    this.scene.add(this.hoverFillMesh);

    this.hoverBorderGeo = new EdgesGeometry(new BoxGeometry(0.98, 0.02, 0.98));
    this.hoverBorderMat = new LineBasicMaterial({
      color: SCENE_COLORS.hoverValid,
    });
    this.hoverBorderLines = new LineSegments(this.hoverBorderGeo, this.hoverBorderMat);
    this.hoverBorderLines.position.y = 0.08;
    this.hoverBorderLines.visible = false;
    this.scene.add(this.hoverBorderLines);

    // 建造模式单格半透明虚影
    this.ghostMaterial = new MeshBasicMaterial({
      color: SCENE_COLORS.ghostValid,
      transparent: true,
      opacity: 0.45,
      depthWrite: false,
    });
    this.ghostMesh = new Mesh(this.roadGeometry, this.ghostMaterial);
    this.ghostMesh.position.y = 0.015;
    this.ghostMesh.visible = false;
    this.scene.add(this.ghostMesh);

    // 多格拖拽 / 推土机框选预览桶（单 InstancedMesh，未拖拽时隐藏，0 额外常驻 DrawCall）
    this.previewGeo = new PlaneGeometry(0.94, 0.94);
    this.previewGeo.rotateX(-Math.PI / 2);
    this.previewMat = new MeshBasicMaterial({
      color: 0xffffff,
      transparent: true,
      opacity: 0.5,
      side: DoubleSide,
      depthWrite: false,
    });
    this.previewInstancedMesh = new InstancedMesh(
      this.previewGeo,
      this.previewMat,
      TILE_COUNT,
    );
    this.previewInstancedMesh.count = 0;
    this.previewInstancedMesh.visible = false;
    this.previewInstancedMesh.frustumCulled = false;
    this.scene.add(this.previewInstancedMesh);

    // 正交等距相机与拖拽控制器
    this.cameraController = new IsometricCameraController({
      camera: this.camera,
      domElement: this.renderer.domElement,
      instantTransitions: options.instantTransitions,
      getMode: () => this.mode,
      onPrimaryClick: (clientX, clientY) => {
        const coord = this.screenToTile(clientX, clientY);
        if (coord) {
          this.onTileClick?.(coord);
        }
      },
      onBuildDragStart: (clientX, clientY) => {
        const coord = this.screenToTile(clientX, clientY);
        if (coord) {
          this.onBuildDragStart?.(coord);
        }
      },
      onBuildDragMove: (clientX, clientY) => {
        const coord = this.screenToTile(clientX, clientY);
        if (coord) {
          this.onBuildDragMove?.(coord);
        }
      },
      onBuildDragEnd: (clientX, clientY) => {
        const coord = this.screenToTile(clientX, clientY);
        if (this.onBuildDragEnd) {
          this.onBuildDragEnd(coord);
        } else if (coord) {
          this.onTileClick?.(coord);
        }
      },
      onBuildDragCancel: () => {
        this.onBuildDragCancel?.();
      },
      onSecondaryCancel: () => {
        this.onSecondaryCancel?.();
      },
      onCameraChange: () => {
        if (this.lastPointerPos) {
          this.updateHoverFromScreen(this.lastPointerPos.x, this.lastPointerPos.y);
        }
      },
    });

    this.renderer.domElement.addEventListener("pointermove", this.handlePointerMove);
    this.renderer.domElement.addEventListener("pointerleave", this.handlePointerLeave);
    window.addEventListener("resize", this.handleResize);
    // 监听容器尺寸变化（如右侧抽屉展开/收起时画布实时跟随缩放，保持投影比例与拾取精准）
    if (typeof ResizeObserver !== "undefined") {
      this.resizeObserver = new ResizeObserver(() => {
        this.handleResize();
      });
      this.resizeObserver.observe(this.container);
    } else {
      this.resizeObserver = null;
    }

    this.lastTimeMs = performance.now();
    this.loop(this.lastTimeMs);
  }

  /** 设置当前交互模式（检查 / 建造） */
  public setInteractionMode(mode: ViewportInteractionMode): void {
    this.mode = mode;
    if (mode === "inspect") {
      this.cameraController.cancelActiveBuildDrag();
      this.setHoverPreviewStatus("inspect");
    } else if (this.hoverStatus === "inspect") {
      this.setHoverPreviewStatus("valid");
    }
    this.syncHoverVisuals();
  }

  /** 中断正在进行的左键建造拖拽（供按 Esc 取消时调用） */
  public cancelActiveBuildDrag(): void {
    this.cameraController.cancelActiveBuildDrag();
  }

  /** 由上层业务按本地快照同步悬停格可建状态（零 IPC） */
  public setHoverPreviewStatus(status: HoverPreviewStatus): void {
    this.hoverStatus = status;
    let fillColor: number = SCENE_COLORS.hoverInspect;
    let ghostColor: number = SCENE_COLORS.ghostValid;
    if (status === "valid") {
      fillColor = SCENE_COLORS.hoverValid;
      ghostColor = SCENE_COLORS.ghostValid;
    } else if (status === "invalid") {
      fillColor = SCENE_COLORS.hoverInvalid;
      ghostColor = SCENE_COLORS.ghostInvalid;
    }
    this.hoverFillMat.color.setHex(fillColor);
    this.hoverBorderMat.color.setHex(fillColor);
    this.ghostMaterial.color.setHex(ghostColor);
    this.syncHoverVisuals();
  }

  /** 设置多格拖拽 / 推土机框选预览虚影（空数组表示清空） */
  public setPreviewTiles(items: ReadonlyArray<PreviewTileItem>): void {
    const clampedCount = Math.min(items.length, TILE_COUNT);
    if (clampedCount === 0) {
      this.hasActiveMultiPreview = false;
      this.previewInstancedMesh.count = 0;
      this.previewInstancedMesh.visible = false;
      this.syncHoverVisuals();
      return;
    }

    this.hasActiveMultiPreview = true;
    for (let i = 0; i < clampedCount; i += 1) {
      const item = items[i]!;
      this.dummyObject.position.set(item.coord.x + 0.5, 0.09, item.coord.y + 0.5);
      this.dummyObject.rotation.set(0, 0, 0);
      this.dummyObject.scale.set(1, 1, 1);
      this.dummyObject.updateMatrix();
      this.previewInstancedMesh.setMatrixAt(i, this.dummyObject.matrix);

      const color =
        item.status === "valid"
          ? PREVIEW_COLOR_VALID
          : item.status === "bulldoze"
            ? PREVIEW_COLOR_BULLDOZE
            : PREVIEW_COLOR_INVALID;
      this.previewInstancedMesh.setColorAt(i, color);
    }

    this.previewInstancedMesh.count = clampedCount;
    this.previewInstancedMesh.instanceMatrix.needsUpdate = true;
    if (this.previewInstancedMesh.instanceColor) {
      this.previewInstancedMesh.instanceColor.needsUpdate = true;
    }
    this.previewInstancedMesh.visible = true;
    this.syncHoverVisuals();
  }

  /** 主动重置相机视角至地图中心 */
  public resetCamera(): void {
    this.cameraController.resetView();
  }

  public focusTile(tileIndex: number): void {
    this.cameraController.focusTile(tileIndex);
  }

  /** 只在目标合法时飞镜并替换当前顾问框，保留工具、预览和图层选择。 */
  public showAdvisorHighlight(highlight: AdvisorHighlight): boolean {
    if (this.disposed || (highlight?.kind !== "recommend" && highlight?.kind !== "alert")) return false;
    if (!this.cameraController.focusArea(highlight)) return false;

    this.clearAdvisorHighlight();
    this.removeAdvisorHighlight = addAdvisorHighlight(this.scene, highlight);
    const canvas = this.renderer?.domElement;
    if (canvas) {
      const { kind, x, y, width, height } = highlight;
      canvas.dataset.advisorHighlight = JSON.stringify({ kind, x, y, width, height });
    }
    return true;
  }

  public clearAdvisorHighlight(): void {
    this.removeAdvisorHighlight?.();
    this.removeAdvisorHighlight = null;
    const canvas = this.renderer?.domElement;
    if (canvas) delete canvas.dataset.advisorHighlight;
  }

  public setHeatmapMode(enabled: boolean): void {
    // 视口持续逐帧绘制，下一帧直接读取共享值，无需重新编译或更新实例。
    this.heatmapUniform.value = enabled ? 1 : 0;
    const canvas = this.renderer?.domElement;
    if (canvas) canvas.dataset.heatmap = enabled ? "on" : "off";
  }

  public setOverlay(layer: OverlayLayer, cells: Uint8Array | null): void {
    this.utilityVisuals.setOverlay(cells, layer);
  }

  public setPowerOverlay(cells: Uint8Array | null): void {
    this.setOverlay("power", cells);
  }

  public setWaterOverlay(cells: Uint8Array | null): void {
    this.setOverlay("water", cells);
  }

  /** 应用全量或增量地块快照并刷新地形 / 道路 / 区划 / 施工脚手架 / 建筑 InstancedMesh 缓冲 */
  public applyTiles(tiles: TileSnapshot[], replaceAll = false): void {
    this.utilityVisuals.applyTiles(tiles, replaceAll);
    if (this.terrainTiles && this.terrainInstancedMesh) {
      const terrainTiles = updateTerrainIndex(this.terrainTiles, tiles, replaceAll);
      if (terrainTiles !== this.terrainTiles) {
        this.terrainTiles = terrainTiles;
        this.rebuildTerrainInstances();
      }
    }
    let roadDirty = false;
    let zoneDirty = false;
    let constructingDirty = false;
    const dirtyBuildingDefs = new Set<string>();

    const removeFromRoad = (tileIndex: number): void => {
      if (this.roadTiles.delete(tileIndex)) {
        roadDirty = true;
      }
    };
    const removeFromZone = (tileIndex: number): void => {
      if (this.zoneTiles.delete(tileIndex)) {
        zoneDirty = true;
      }
    };
    const removeFromConstructing = (tileIndex: number): void => {
      if (this.constructingTiles.delete(tileIndex)) {
        constructingDirty = true;
      }
    };
    const removeFromBuilding = (tileIndex: number): void => {
      const prevDef = this.buildingTileDefMap.get(tileIndex);
      if (prevDef) {
        this.buildingTileDefMap.delete(tileIndex);
        const bucket = this.buildingBuckets.get(prevDef);
        if (bucket?.abandonedByTile.delete(tileIndex)) {
          dirtyBuildingDefs.add(prevDef);
        }
      }
    };

    if (replaceAll) {
      for (const index of this.buildingTileDefMap.keys()) removeFromBuilding(index);
    }
    for (const tile of tiles) {
      const visual = resolveTileVisualKind(tile);
      const idx = tile.index;

      if (visual.kind === "road") {
        removeFromZone(idx);
        removeFromConstructing(idx);
        removeFromBuilding(idx);
        const nextMask = selectRoadSliceIndex(tile.road_mask);
        if (this.roadTiles.get(idx) !== nextMask) {
          this.roadTiles.set(idx, nextMask);
          roadDirty = true;
        }
      } else if (visual.kind === "constructing") {
        removeFromRoad(idx);
        removeFromZone(idx);
        removeFromBuilding(idx);
        if (!this.constructingTiles.has(idx)) {
          this.constructingTiles.add(idx);
          constructingDirty = true;
        }
      } else if (visual.kind === "building" && visual.defId && tile.is_anchor !== false) {
        removeFromRoad(idx);
        removeFromZone(idx);
        removeFromConstructing(idx);
        const bucketKey = resolveBuildingBucketKey(visual.defId, this.buildingBuckets);
        const prevDef = this.buildingTileDefMap.get(idx);
        if (prevDef !== bucketKey) removeFromBuilding(idx);
        const bucket = this.buildingBuckets.get(bucketKey);
        const abandoned = (tile.flags & TILE_FLAG_ABANDONED) !== 0;
        if (bucket && bucket.abandonedByTile.get(idx) !== abandoned) {
          bucket.abandonedByTile.set(idx, abandoned);
          this.buildingTileDefMap.set(idx, bucketKey);
          dirtyBuildingDefs.add(bucketKey);
        }
      } else if (visual.kind === "zone" && visual.zone) {
        removeFromRoad(idx);
        removeFromConstructing(idx);
        removeFromBuilding(idx);
        if (this.zoneTiles.get(idx) !== visual.zone) {
          this.zoneTiles.set(idx, visual.zone);
          zoneDirty = true;
        }
      } else {
        removeFromRoad(idx);
        removeFromZone(idx);
        removeFromConstructing(idx);
        removeFromBuilding(idx);
      }
    }

    if (roadDirty) {
      this.rebuildRoadInstances();
    }
    if (zoneDirty) {
      this.rebuildZoneInstances();
    }
    if (constructingDirty) {
      this.rebuildConstructingInstances();
    }
    for (const defId of dirtyBuildingDefs) {
      this.rebuildBuildingBucket(defId);
    }
  }

  /** 将屏幕坐标解析投影至 y = 0 地平面并换算格网坐标（越界返回 null） */
  public screenToTile(clientX: number, clientY: number): TileCoord | null {
    const rect = this.renderer.domElement.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) {
      return null;
    }
    const ndc = new Vector2(
      ((clientX - rect.left) / rect.width) * 2 - 1,
      -((clientY - rect.top) / rect.height) * 2 + 1,
    );
    this.raycaster.setFromCamera(ndc, this.camera);
    const hit = new Vector3();
    if (!this.raycaster.ray.intersectPlane(this.groundPlane, hit)) {
      return null;
    }
    const x = Math.floor(hit.x);
    const y = Math.floor(hit.z);
    if (x < 0 || y < 0 || x >= MAP_WIDTH || y >= MAP_HEIGHT) {
      return null;
    }
    return { x, y };
  }

  /** 将地块中心世界坐标投影为画布容器内相对像素坐标（用于框旁轻确认定位） */
  public tileToScreen(coord: TileCoord): { x: number; y: number } | null {
    const rect = this.renderer.domElement.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) {
      return null;
    }
    const worldPos = new Vector3(coord.x + 0.5, 0.08, coord.y + 0.5);
    worldPos.project(this.camera);
    const x = ((worldPos.x + 1) * 0.5) * rect.width;
    const y = ((-worldPos.y + 1) * 0.5) * rect.height;
    return { x, y };
  }

  /** 暴露给 window.__SIMCITY_DEBUG__.getFpsStats() 的实时帧率、p95、DrawCall 与实例数统计 */
  public getFpsStats(options?: { windowSec?: number }): FpsStats {
    const windowSec =
      options?.windowSec && Number.isFinite(options.windowSec) && options.windowSec > 0
        ? options.windowSec
        : DEFAULT_STATS_WINDOW_SEC;
    const avgMs = this.frameCount > 0 ? this.totalFrameMs / this.frameCount : 16.67;
    const p95Ms = this.computeP95FrameMs(windowSec);
    let totalInstances =
      (this.terrainInstancedMesh?.count ?? 0) +
      (this.roadInstancedMesh?.count ?? 0) +
      (this.zoneInstancedMesh?.count ?? 0) +
      (this.constructingInstancedMesh?.count ?? 0);
    if (this.buildingBuckets) {
      for (const bucket of this.buildingBuckets.values()) {
        totalInstances += bucket.mesh.count;
      }
    }
    return {
      currentFps: this.lastFrameMs > 0 ? Math.round((1000 / this.lastFrameMs) * 10) / 10 : 60,
      avgFps: avgMs > 0 ? Math.round((1000 / avgMs) * 10) / 10 : 60,
      frameCount: this.frameCount,
      lastFrameMs: Math.round(this.lastFrameMs * 100) / 100,
      p95FrameMs: Math.round(p95Ms * 100) / 100,
      drawCalls: this.lastDrawCalls,
      instanceCount: totalInstances,
    };
  }

  public dispose(): void {
    if (this.disposed) return;
    this.disposed = true;
    this.clearAdvisorHighlight();
    if (this.rafId !== null) {
      cancelAnimationFrame(this.rafId);
      this.rafId = null;
    }

    this.cameraController.dispose();
    const canvas = this.renderer?.domElement;
    canvas?.removeEventListener("pointermove", this.handlePointerMove);
    canvas?.removeEventListener("pointerleave", this.handlePointerLeave);
    window.removeEventListener("resize", this.handleResize);
    this.resizeObserver?.disconnect();
    this.utilityVisuals.dispose();

    this.groundTexture?.dispose();
    this.groundGeometry.dispose();
    const disposedMats = new Set<MeshLambertMaterial>();
    for (const mat of this.groundMaterials) {
      if (!disposedMats.has(mat)) {
        mat.dispose();
        disposedMats.add(mat);
      }
    }

    this.terrainGeometry.dispose();
    this.terrainMaterial.dispose();
    this.terrainInstancedMesh.dispose();

    this.roadAtlasTexture?.dispose();
    this.roadGeometry.dispose();
    this.roadMaterial.dispose();
    this.roadInstancedMesh.dispose();

    this.zoneGeometry.dispose();
    this.zoneMaterial.dispose();
    this.zoneInstancedMesh.dispose();

    this.constructingGeometry.dispose();
    this.constructingMaterial.dispose();
    this.constructingInstancedMesh.dispose();

    for (const bucket of this.buildingBuckets.values()) {
      bucket.geometry.dispose();
      bucket.material.dispose();
      bucket.mesh.dispose();
    }
    this.buildingBuckets.clear();

    this.hoverFillGeo.dispose();
    this.hoverFillMat.dispose();
    this.hoverBorderGeo.dispose();
    this.hoverBorderMat.dispose();
    this.ghostMaterial.dispose();

    this.previewGeo.dispose();
    this.previewMat.dispose();
    this.previewInstancedMesh.dispose();

    this.renderer?.dispose();
    if (canvas && canvas.parentNode === this.container) {
      this.container.removeChild(canvas);
    }
  }

  private rebuildRoadInstances(): void {
    let instanceIndex = 0;
    for (const [tileIndex, roadMask] of this.roadTiles.entries()) {
      const x = tileIndex % MAP_WIDTH;
      const y = Math.floor(tileIndex / MAP_WIDTH);
      this.dummyObject.position.set(x + 0.5, 0, y + 0.5);
      this.dummyObject.rotation.set(0, 0, 0);
      this.dummyObject.scale.set(1, 1, 1);
      this.dummyObject.updateMatrix();
      this.roadInstancedMesh.setMatrixAt(instanceIndex, this.dummyObject.matrix);

      const uv = getRoadSliceUvOffset(roadMask);
      this.roadSliceUvArray[instanceIndex * 2] = uv.u;
      this.roadSliceUvArray[instanceIndex * 2 + 1] = uv.v;

      instanceIndex += 1;
    }
    this.roadInstancedMesh.count = instanceIndex;
    this.roadInstancedMesh.visible = instanceIndex > 0;
    if (instanceIndex === 0) {
      // 确保空集合时矩阵缓冲仍处于有效状态
      this.roadInstancedMesh.setMatrixAt(0, this.identityMatrix);
      this.roadSliceUvArray[0] = 0;
      this.roadSliceUvArray[1] = 0.75;
    }
    this.roadInstancedMesh.instanceMatrix.needsUpdate = true;
    this.roadSliceUvAttr.needsUpdate = true;
  }

  private initBuildingBuckets(buildings?: ReadonlyArray<BuildingGameDataEntry>): void {
    const entries: Array<{ id: string; spec: NonNullable<BuildingGameDataEntry["visualSpec"]> }> =
      [];

    if (buildings) {
      for (const entry of buildings) {
        if (entry.def_id === "road_basic" || !entry.visualSpec) {
          continue;
        }
        entries.push({ id: entry.def_id, spec: entry.visualSpec });
      }
    }

    if (!entries.some((item) => item.id === "res_lv1")) {
      entries.push({ id: "res_lv1", spec: FALLBACK_RES_LV1_VISUAL_SPEC });
    }
    if (!entries.some((item) => item.id === "com_lv1")) {
      entries.push({ id: "com_lv1", spec: FALLBACK_COM_LV1_VISUAL_SPEC });
    }
    if (!entries.some((item) => item.id === "ind_lv1")) {
      entries.push({ id: "ind_lv1", spec: FALLBACK_IND_LV1_VISUAL_SPEC });
    }

    for (const { id, spec } of entries) {
      const merged = buildMergedVisualSpecGeometry(spec, id);
      // 装饰色与主体共用顶点色材质，合到同一实例桶以保留灯带和白模开关。
      const geometry = merged.body && merged.accent
        ? mergeGeometries([merged.body, merged.accent])
        : merged.body ?? merged.accent;
      if (!geometry) {
        continue;
      }
      geometry.computeBoundingBox();
      const material = createBuildingMaterial(this.heatmapUniform);
      const mesh = new InstancedMesh(geometry, material, TILE_COUNT);
      mesh.count = 0;
      mesh.visible = false;
      mesh.frustumCulled = false;
      this.scene.add(mesh);

      // 实例色与顶点色相乘。抵消各型号的主体底色，让荒废建筑呈同一冷灰色。
      const base = new Color(resolvePaletteColor(spec.color));
      const gray = new Color(SCENE_COLORS.abandonedBody);
      this.buildingBuckets.set(id, {
        defId: id,
        geometry,
        material,
        mesh,
        abandonedByTile: new Map(),
        abandonedTint: new Color(
          gray.r / Math.max(base.r, 0.01), gray.g / Math.max(base.g, 0.01), gray.b / Math.max(base.b, 0.01),
        ),
      });
    }
  }

  private rebuildTerrainInstances(): void {
    const mesh = this.terrainInstancedMesh;
    mesh.count = this.terrainTiles.size;
    mesh.visible = mesh.count > 0;
    if (!mesh.visible) return;

    let instanceIndex = 0;
    this.dummyObject.rotation.set(0, 0, 0);
    for (const [index, kind] of this.terrainTiles) {
      const { height, color } = TERRAIN_SURFACES[kind];
      const x = index % MAP_WIDTH;
      const y = Math.floor(index / MAP_WIDTH);
      this.dummyObject.position.set(x + 0.5, height / 2, y + 0.5);
      this.dummyObject.scale.set(1, height, 1);
      this.dummyObject.updateMatrix();
      mesh.setMatrixAt(instanceIndex, this.dummyObject.matrix);
      mesh.setColorAt(instanceIndex, color);
      instanceIndex += 1;
    }
    mesh.instanceMatrix.needsUpdate = true;
    if (mesh.instanceColor) mesh.instanceColor.needsUpdate = true;
  }

  private rebuildZoneInstances(): void {
    let instanceIndex = 0;
    for (const [tileIndex, zoneKind] of this.zoneTiles.entries()) {
      const x = tileIndex % MAP_WIDTH;
      const y = Math.floor(tileIndex / MAP_WIDTH);
      this.dummyObject.position.set(x + 0.5, 0, y + 0.5);
      this.dummyObject.rotation.set(0, 0, 0);
      this.dummyObject.scale.set(1, 1, 1);
      this.dummyObject.updateMatrix();
      this.zoneInstancedMesh.setMatrixAt(instanceIndex, this.dummyObject.matrix);

      const zoneColor =
        zoneKind === "commercial"
          ? ZONE_COLOR_COMMERCIAL
          : zoneKind === "industrial"
            ? ZONE_COLOR_INDUSTRIAL
            : ZONE_COLOR_RESIDENTIAL;
      this.zoneInstancedMesh.setColorAt(instanceIndex, zoneColor);
      instanceIndex += 1;
    }

    this.zoneInstancedMesh.count = instanceIndex;
    this.zoneInstancedMesh.visible = instanceIndex > 0;
    if (instanceIndex === 0) {
      this.zoneInstancedMesh.setMatrixAt(0, this.identityMatrix);
      this.zoneInstancedMesh.setColorAt(0, ZONE_COLOR_RESIDENTIAL);
    }
    this.zoneInstancedMesh.instanceMatrix.needsUpdate = true;
    if (this.zoneInstancedMesh.instanceColor) {
      this.zoneInstancedMesh.instanceColor.needsUpdate = true;
    }
  }

  private rebuildConstructingInstances(): void {
    let instanceIndex = 0;
    for (const tileIndex of this.constructingTiles) {
      const x = tileIndex % MAP_WIDTH;
      const y = Math.floor(tileIndex / MAP_WIDTH);
      this.dummyObject.position.set(x + 0.5, 0, y + 0.5);
      this.dummyObject.rotation.set(0, 0, 0);
      this.dummyObject.scale.set(1, 1, 1);
      this.dummyObject.updateMatrix();
      this.constructingInstancedMesh.setMatrixAt(instanceIndex, this.dummyObject.matrix);
      instanceIndex += 1;
    }

    this.constructingInstancedMesh.count = instanceIndex;
    this.constructingInstancedMesh.visible = instanceIndex > 0;
    if (instanceIndex === 0) {
      this.constructingInstancedMesh.setMatrixAt(0, this.identityMatrix);
    }
    this.constructingInstancedMesh.instanceMatrix.needsUpdate = true;
  }

  private rebuildBuildingBucket(defId: string): void {
    const bucket = this.buildingBuckets.get(defId);
    if (!bucket) return;

    let instanceIndex = 0;
    for (const [tileIndex, abandoned] of bucket.abandonedByTile) {
      const x = tileIndex % MAP_WIDTH;
      const y = Math.floor(tileIndex / MAP_WIDTH);
      this.dummyObject.position.set(x + 0.5, 0, y + 0.5);
      this.dummyObject.rotation.set(0, 0, 0);
      this.dummyObject.scale.set(1, 1, 1);
      this.dummyObject.updateMatrix();
      bucket.mesh.setMatrixAt(instanceIndex, this.dummyObject.matrix);
      bucket.mesh.setColorAt(instanceIndex, abandoned ? bucket.abandonedTint : NORMAL_TINT);
      instanceIndex += 1;
    }

    bucket.mesh.count = instanceIndex;
    bucket.mesh.visible = instanceIndex > 0;
    if (instanceIndex === 0) {
      bucket.mesh.setMatrixAt(0, this.identityMatrix);
    }
    bucket.mesh.instanceMatrix.needsUpdate = true;
    if (bucket.mesh.instanceColor) bucket.mesh.instanceColor.needsUpdate = true;
  }

  private computeP95FrameMs(windowSec: number): number {
    if (this.frameSamples.length === 0) {
      return this.lastFrameMs;
    }
    const cutoffMs = this.lastTimeMs - windowSec * 1000;
    const values: number[] = [];
    for (let i = this.frameSamples.length - 1; i >= 0; i -= 1) {
      const sample = this.frameSamples[i]!;
      if (sample.timeMs < cutoffMs) {
        break;
      }
      values.push(sample.dtMs);
    }
    if (values.length === 0) {
      return this.lastFrameMs;
    }
    values.sort((a, b) => a - b);
    const idx = Math.min(Math.floor(values.length * 0.95), values.length - 1);
    return values[idx] ?? this.lastFrameMs;
  }

  private syncHoverVisuals(): void {
    const coord = this.lastHoveredCoord;
    if (!coord || this.cameraController.isDragging() || this.hasActiveMultiPreview) {
      this.hoverFillMesh.visible = false;
      this.hoverBorderLines.visible = false;
      this.ghostMesh.visible = false;
      return;
    }

    const wx = coord.x + 0.5;
    const wz = coord.y + 0.5;
    this.hoverFillMesh.position.set(wx, 0.075, wz);
    this.hoverFillMesh.visible = true;

    this.hoverBorderLines.position.set(wx, 0.08, wz);
    this.hoverBorderLines.visible = true;

    if (this.mode === "build") {
      this.ghostMesh.position.set(wx, 0.015, wz);
      this.ghostMesh.visible = true;
    } else {
      this.ghostMesh.visible = false;
    }
  }

  private updateHoverFromScreen(clientX: number, clientY: number): void {
    const coord = this.screenToTile(clientX, clientY);
    const prev = this.lastHoveredCoord;
    const changed =
      (prev === null) !== (coord === null) ||
      (prev !== null && coord !== null && (prev.x !== coord.x || prev.y !== coord.y));

    this.lastHoveredCoord = coord;
    this.syncHoverVisuals();

    if (changed) {
      this.onTileHover?.(coord);
    }
  }

  /** 主动同步渲染器画布与正交相机纵横比（供外层布局变更后立即对齐） */
  public resize(): void {
    this.handleResize();
  }

  private readonly handleResize = (): void => {
    const width = Math.max(this.container.clientWidth, 1);
    const height = Math.max(this.container.clientHeight, 1);
    this.renderer.setSize(width, height);
    this.cameraController.syncViewportSize();
  };

  private readonly handlePointerMove = (event: PointerEvent): void => {
    this.lastPointerPos = { x: event.clientX, y: event.clientY };
    this.updateHoverFromScreen(event.clientX, event.clientY);
  };

  private readonly handlePointerLeave = (): void => {
    this.lastPointerPos = null;
    if (this.lastHoveredCoord !== null) {
      this.lastHoveredCoord = null;
      this.syncHoverVisuals();
      this.onTileHover?.(null);
    }
  };

  private readonly loop = (nowMs: number): void => {
    if (this.disposed) return;
    const dtMs = Math.max(nowMs - this.lastTimeMs, 0.1);
    this.lastTimeMs = nowMs;
    this.lastFrameMs = dtMs;
    this.frameCount += 1;
    this.totalFrameMs += dtMs;
    if (this.frameSamples.length >= MAX_FRAME_SAMPLES) {
      this.frameSamples.shift();
    }
    this.frameSamples.push({ timeMs: nowMs, dtMs });

    this.cameraController.update(dtMs / 1000);
    const width = this.renderer.domElement.width / this.renderer.getPixelRatio();
    this.utilityVisuals.animate(nowMs, (this.camera.right - this.camera.left) / (width * this.camera.zoom));

    this.renderer.render(this.scene, this.camera);
    this.lastDrawCalls = this.renderer.info.render.calls;
    this.rafId = requestAnimationFrame(this.loop);
  };
}
