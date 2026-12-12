import {
  BoxGeometry,
  Color,
  DirectionalLight,
  DoubleSide,
  EdgesGeometry,
  HemisphereLight,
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
  type BuildingGameDataEntry,
  type FpsStats,
  type ProceduralVisualSpec,
  type TileCoord,
  type TileSnapshot,
} from "@gecheng/shared-protocol";
import {
  IsometricCameraController,
  type ViewportInteractionMode,
} from "./camera-controller";
import {
  buildMergedVisualSpecGeometry,
  createGroundGridTexture,
  FALLBACK_ROAD_VISUAL_SPEC,
} from "./geometry-builder";
import { SCENE_COLORS } from "./palette";

export type { ViewportInteractionMode } from "./camera-controller";
export { VISUAL_COLOR_PALETTE, SCENE_COLORS, resolvePaletteColor } from "./palette";
export {
  buildMergedVisualSpecGeometry,
  FALLBACK_ROAD_VISUAL_SPEC,
} from "./geometry-builder";

/** 悬停地块反馈状态（用于本地红绿预览，零 IPC） */
export type HoverPreviewStatus = "inspect" | "valid" | "invalid";

/** 扩展帧率与渲染统计（完全兼容 shared-protocol 的 FpsStats） */
export interface RendererFpsStats extends FpsStats {
  p95FrameMs: number;
  drawCalls: number;
  instanceCount: number;
}

export interface CityViewportOptions {
  container: HTMLElement;
  /** 来自 packages/game-data/buildings.json 的建筑定义（用于读取 visualSpec） */
  buildings?: ReadonlyArray<BuildingGameDataEntry>;
  /** 初始交互模式（默认 "build" 与默认选中道路工具一致） */
  initialMode?: ViewportInteractionMode;
  /** ?e2e=1 时关闭相机缓动改为瞬时响应（D-T-44） */
  instantTransitions?: boolean;
  /** 地块点击回调 */
  onTileClick?: (coord: TileCoord) => void;
  /** 悬停地块变化回调（由前端本地判断可建性，严禁发 IPC） */
  onTileHover?: (coord: TileCoord | null) => void;
  /** 建造模式下右键单击取消施工回调 */
  onSecondaryCancel?: () => void;
}

const FRAME_SAMPLE_WINDOW = 3600; // 约 60s @ 60fps

/**
 * 64×64 城市地图 Three.js 正交渲染视口（tech-architecture §8、T4）
 * - 几何按 ProceduralVisualSpec 预合并并按材质桶合批至 InstancedMesh（DrawCall ≤ 25）
 * - Lambert 材质 + 固定主光 / 半球光，关闭全城实时阴影
 * - 悬停拾取仅对 y = 0 平面解析求交，严禁调用 IPC
 */
export class CityViewport {
  private readonly container: HTMLElement;
  private readonly renderer: WebGLRenderer;
  private readonly scene: Scene;
  private readonly camera: OrthographicCamera;
  // 保留 raycaster 与 groundPlane 字段名以兼容单测原型注入
  private readonly raycaster = new Raycaster();
  private readonly groundPlane = new Plane(new Vector3(0, 1, 0), 0);

  private readonly cameraController: IsometricCameraController;
  private readonly groundTexture: CanvasTexture | null;
  private readonly groundGeometry: BoxGeometry;
  private readonly groundMaterials: MeshLambertMaterial[];

  // 道路实例化桶（单 InstancedMesh，1 DrawCall）
  private readonly roadGeometry: BufferGeometry;
  private readonly roadMaterial: MeshLambertMaterial;
  private readonly roadInstancedMesh: InstancedMesh;
  private readonly roadTiles = new Set<number>();
  private readonly dummyObject = new Object3D();
  private readonly identityMatrix = new Matrix4();

  // 悬停高亮框与建造虚影（最多 2 DrawCall）
  private readonly hoverFillGeo: PlaneGeometry;
  private readonly hoverFillMat: MeshBasicMaterial;
  private readonly hoverFillMesh: Mesh;
  private readonly hoverBorderGeo: EdgesGeometry;
  private readonly hoverBorderMat: LineBasicMaterial;
  private readonly hoverBorderLines: LineSegments;
  private readonly ghostMaterial: MeshBasicMaterial;
  private readonly ghostMesh: Mesh;

  private readonly onTileClick?: (coord: TileCoord) => void;
  private readonly onTileHover?: (coord: TileCoord | null) => void;
  private readonly onSecondaryCancel?: () => void;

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
  private readonly frameSamples: number[] = [];
  private lastDrawCalls = 0;

  constructor(options: CityViewportOptions) {
    this.container = options.container;
    this.mode = options.initialMode ?? "build";
    this.onTileClick = options.onTileClick;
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
      powerPreference: "high-performance",
    });
    this.renderer.shadowMap.enabled = false;
    this.renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
    this.renderer.setSize(width, height);
    this.renderer.domElement.dataset.testid = "game-canvas";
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

    // 按 buildings.json 中的 road_basic.visualSpec 预合并道路几何并创建 InstancedMesh（1 DrawCall）
    const roadVisualSpec = this.resolveRoadVisualSpec(options.buildings);
    const mergedRoad = buildMergedVisualSpecGeometry(roadVisualSpec, "road_basic");
    this.roadGeometry = mergedRoad.body ?? new BoxGeometry(1, 0.06, 1);
    if (mergedRoad.accent) {
      mergedRoad.accent.dispose();
    }
    this.roadMaterial = new MeshLambertMaterial({
      vertexColors: true,
    });
    this.roadInstancedMesh = new InstancedMesh(
      this.roadGeometry,
      this.roadMaterial,
      TILE_COUNT,
    );
    this.roadInstancedMesh.count = 0;
    this.roadInstancedMesh.frustumCulled = false;
    this.scene.add(this.roadInstancedMesh);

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

    // 建造模式道路半透明虚影（复用预合并几何体）
    this.ghostMaterial = new MeshBasicMaterial({
      color: SCENE_COLORS.ghostValid,
      transparent: true,
      opacity: 0.48,
      depthWrite: false,
    });
    this.ghostMesh = new Mesh(this.roadGeometry, this.ghostMaterial);
    this.ghostMesh.position.y = 0.015;
    this.ghostMesh.visible = false;
    this.scene.add(this.ghostMesh);

    // 正交等距相机控制器（WASD/方向键、滚轮、拖拽、H/Home 回正）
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

    this.lastTimeMs = performance.now();
    this.loop(this.lastTimeMs);
  }

  /** 设置当前交互模式（检查 / 建造） */
  public setInteractionMode(mode: ViewportInteractionMode): void {
    this.mode = mode;
    if (mode === "inspect") {
      this.setHoverPreviewStatus("inspect");
    } else if (this.hoverStatus === "inspect") {
      this.setHoverPreviewStatus("valid");
    }
    this.syncHoverVisuals();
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

  /** 主动重置相机视角至地图中心 */
  public resetCamera(): void {
    this.cameraController.resetView();
  }

  /** 应用全量或增量地块快照并刷新道路 InstancedMesh 缓冲 */
  public applyTiles(tiles: TileSnapshot[]): void {
    let changed = false;
    for (const tile of tiles) {
      if (tile.occupancy === "road") {
        if (!this.roadTiles.has(tile.index)) {
          this.roadTiles.add(tile.index);
          changed = true;
        }
      } else if (this.roadTiles.delete(tile.index)) {
        changed = true;
      }
    }

    if (changed) {
      this.rebuildRoadInstances();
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

  /** 暴露给 window.__SIMCITY_DEBUG__.getFpsStats() 的实时帧率与 DrawCall 统计 */
  public getFpsStats(): RendererFpsStats {
    const avgMs = this.frameCount > 0 ? this.totalFrameMs / this.frameCount : 16.67;
    const p95Ms = this.computeP95FrameMs();
    return {
      currentFps: this.lastFrameMs > 0 ? Math.round((1000 / this.lastFrameMs) * 10) / 10 : 60,
      avgFps: avgMs > 0 ? Math.round((1000 / avgMs) * 10) / 10 : 60,
      frameCount: this.frameCount,
      lastFrameMs: Math.round(this.lastFrameMs * 100) / 100,
      p95FrameMs: Math.round(p95Ms * 100) / 100,
      drawCalls: this.lastDrawCalls,
      instanceCount: this.roadInstancedMesh.count,
    };
  }

  public dispose(): void {
    this.disposed = true;
    if (this.rafId !== null) {
      cancelAnimationFrame(this.rafId);
      this.rafId = null;
    }

    this.cameraController.dispose();
    this.renderer.domElement.removeEventListener("pointermove", this.handlePointerMove);
    this.renderer.domElement.removeEventListener("pointerleave", this.handlePointerLeave);
    window.removeEventListener("resize", this.handleResize);

    this.groundTexture?.dispose();
    this.groundGeometry.dispose();
    const disposedMats = new Set<MeshLambertMaterial>();
    for (const mat of this.groundMaterials) {
      if (!disposedMats.has(mat)) {
        mat.dispose();
        disposedMats.add(mat);
      }
    }

    this.roadGeometry.dispose();
    this.roadMaterial.dispose();
    this.roadInstancedMesh.dispose();

    this.hoverFillGeo.dispose();
    this.hoverFillMat.dispose();
    this.hoverBorderGeo.dispose();
    this.hoverBorderMat.dispose();
    this.ghostMaterial.dispose();

    this.renderer.dispose();
    if (this.renderer.domElement.parentNode === this.container) {
      this.container.removeChild(this.renderer.domElement);
    }
  }

  private resolveRoadVisualSpec(
    buildings?: ReadonlyArray<BuildingGameDataEntry>,
  ): ProceduralVisualSpec {
    const entry = buildings?.find((item) => item.def_id === "road_basic");
    return entry?.visualSpec ?? FALLBACK_ROAD_VISUAL_SPEC;
  }

  private rebuildRoadInstances(): void {
    let instanceIndex = 0;
    for (const tileIndex of this.roadTiles) {
      const x = tileIndex % MAP_WIDTH;
      const y = Math.floor(tileIndex / MAP_WIDTH);
      this.dummyObject.position.set(x + 0.5, 0, y + 0.5);
      this.dummyObject.rotation.set(0, 0, 0);
      this.dummyObject.scale.set(1, 1, 1);
      this.dummyObject.updateMatrix();
      this.roadInstancedMesh.setMatrixAt(instanceIndex, this.dummyObject.matrix);
      instanceIndex += 1;
    }
    this.roadInstancedMesh.count = instanceIndex;
    if (instanceIndex === 0) {
      // 确保空集合时矩阵缓冲仍处于有效状态
      this.roadInstancedMesh.setMatrixAt(0, this.identityMatrix);
    }
    this.roadInstancedMesh.instanceMatrix.needsUpdate = true;
  }

  private computeP95FrameMs(): number {
    if (this.frameSamples.length === 0) {
      return this.lastFrameMs;
    }
    const sorted = [...this.frameSamples].sort((a, b) => a - b);
    const idx = Math.min(Math.floor(sorted.length * 0.95), sorted.length - 1);
    return sorted[idx] ?? this.lastFrameMs;
  }

  private syncHoverVisuals(): void {
    const coord = this.lastHoveredCoord;
    if (!coord || this.cameraController.isDragging()) {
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
    if (this.frameSamples.length >= FRAME_SAMPLE_WINDOW) {
      this.frameSamples.shift();
    }
    this.frameSamples.push(dtMs);

    this.cameraController.update(dtMs / 1000);

    this.renderer.render(this.scene, this.camera);
    this.lastDrawCalls = this.renderer.info.render.calls;
    this.rafId = requestAnimationFrame(this.loop);
  };
}
