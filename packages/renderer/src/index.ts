import * as THREE from "three";
import {
  MAP_HEIGHT,
  MAP_WIDTH,
  type FpsStats,
  type TileCoord,
  type TileSnapshot,
} from "@gecheng/shared-protocol";

export interface CityViewportOptions {
  container: HTMLElement;
  onTileClick?: (coord: TileCoord) => void;
  onTileHover?: (coord: TileCoord | null) => void;
}

/**
 * 64×64 城市地图 Three.js 正交渲染骨架（tech-architecture §8）
 * 使用 y = 0 平面解析求交拾取地块，不引入 Physics 引擎或 Raycaster 全网格遍历。
 */
export class CityViewport {
  private readonly container: HTMLElement;
  private readonly renderer: THREE.WebGLRenderer;
  private readonly scene: THREE.Scene;
  private readonly camera: THREE.OrthographicCamera;
  private readonly raycaster = new THREE.Raycaster();
  private readonly groundPlane = new THREE.Plane(new THREE.Vector3(0, 1, 0), 0);
  private readonly roadMeshes = new Map<number, THREE.Mesh>();
  private readonly roadGeometry: THREE.BoxGeometry;
  private readonly roadMaterial: THREE.MeshLambertMaterial;
  private readonly hoverMesh: THREE.Mesh;

  private readonly onTileClick?: (coord: TileCoord) => void;
  private readonly onTileHover?: (coord: TileCoord | null) => void;

  private rafId: number | null = null;
  private disposed = false;
  private lastTimeMs = 0;
  private frameCount = 0;
  private totalFrameMs = 0;
  private lastFrameMs = 16.67;
  private frustumSize = 44;

  // 相机平移目标点（默认对准 64×64 地图中心）
  private readonly target = new THREE.Vector3(MAP_WIDTH / 2, 0, MAP_HEIGHT / 2);
  private readonly cameraOffset = new THREE.Vector3(40, 42, 40);

  constructor(options: CityViewportOptions) {
    this.container = options.container;
    this.onTileClick = options.onTileClick;
    this.onTileHover = options.onTileHover;

    this.scene = new THREE.Scene();
    this.scene.background = new THREE.Color(0xdbeafe);

    const width = Math.max(this.container.clientWidth, 1);
    const height = Math.max(this.container.clientHeight, 1);
    const aspect = width / height;
    this.camera = new THREE.OrthographicCamera(
      (-this.frustumSize * aspect) / 2,
      (this.frustumSize * aspect) / 2,
      this.frustumSize / 2,
      -this.frustumSize / 2,
      0.1,
      500,
    );
    this.updateCameraTransform();

    this.renderer = new THREE.WebGLRenderer({ antialias: true, powerPreference: "high-performance" });
    this.renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
    this.renderer.setSize(width, height);
    this.renderer.domElement.dataset.testid = "game-canvas";
    this.renderer.domElement.style.display = "block";
    this.renderer.domElement.style.width = "100%";
    this.renderer.domElement.style.height = "100%";
    this.container.appendChild(this.renderer.domElement);

    // 基础光照与 64×64 棋盘草地底板
    const ambient = new THREE.AmbientLight(0xffffff, 0.78);
    this.scene.add(ambient);
    const sun = new THREE.DirectionalLight(0xfffbeb, 0.75);
    sun.position.set(48, 80, 32);
    this.scene.add(sun);

    const groundGeo = new THREE.PlaneGeometry(MAP_WIDTH, MAP_HEIGHT);
    const groundMat = new THREE.MeshLambertMaterial({ color: 0x86c77c });
    const ground = new THREE.Mesh(groundGeo, groundMat);
    ground.rotation.x = -Math.PI / 2;
    ground.position.set(MAP_WIDTH / 2, 0, MAP_HEIGHT / 2);
    this.scene.add(ground);

    const grid = new THREE.GridHelper(MAP_WIDTH, MAP_WIDTH, 0x5f9c57, 0x6fb166);
    grid.position.set(MAP_WIDTH / 2, 0.01, MAP_HEIGHT / 2);
    this.scene.add(grid);

    this.roadGeometry = new THREE.BoxGeometry(0.92, 0.08, 0.92);
    this.roadMaterial = new THREE.MeshLambertMaterial({ color: 0x3b4252 });

    const hoverGeo = new THREE.PlaneGeometry(0.96, 0.96);
    const hoverMat = new THREE.MeshBasicMaterial({
      color: 0xfacc15,
      transparent: true,
      opacity: 0.45,
      side: THREE.DoubleSide,
    });
    this.hoverMesh = new THREE.Mesh(hoverGeo, hoverMat);
    this.hoverMesh.rotation.x = -Math.PI / 2;
    this.hoverMesh.position.y = 0.06;
    this.hoverMesh.visible = false;
    this.scene.add(this.hoverMesh);

    this.renderer.domElement.addEventListener("pointermove", this.handlePointerMove);
    this.renderer.domElement.addEventListener("click", this.handleClick);
    window.addEventListener("resize", this.handleResize);

    this.lastTimeMs = performance.now();
    this.loop(this.lastTimeMs);
  }

  /** 应用全量或增量地块快照更新道路网格 */
  public applyTiles(tiles: TileSnapshot[]): void {
    for (const tile of tiles) {
      const existing = this.roadMeshes.get(tile.index);
      if (tile.occupancy === "road") {
        if (!existing) {
          const x = tile.index % MAP_WIDTH;
          const y = Math.floor(tile.index / MAP_WIDTH);
          const mesh = new THREE.Mesh(this.roadGeometry, this.roadMaterial);
          mesh.position.set(x + 0.5, 0.04, y + 0.5);
          this.scene.add(mesh);
          this.roadMeshes.set(tile.index, mesh);
        }
      } else if (existing) {
        this.scene.remove(existing);
        this.roadMeshes.delete(tile.index);
      }
    }
  }

  /** 将屏幕坐标解析投影至 y = 0 地平面并换算格网坐标（越界返回 null） */
  public screenToTile(clientX: number, clientY: number): TileCoord | null {
    const rect = this.renderer.domElement.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) {
      return null;
    }
    const ndc = new THREE.Vector2(
      ((clientX - rect.left) / rect.width) * 2 - 1,
      -((clientY - rect.top) / rect.height) * 2 + 1,
    );
    this.raycaster.setFromCamera(ndc, this.camera);
    const hit = new THREE.Vector3();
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

  /** 暴露给 window.__SIMCITY_DEBUG__.getFpsStats() 的实时帧率统计 */
  public getFpsStats(): FpsStats {
    const avgMs = this.frameCount > 0 ? this.totalFrameMs / this.frameCount : 16.67;
    return {
      currentFps: this.lastFrameMs > 0 ? Math.round((1000 / this.lastFrameMs) * 10) / 10 : 60,
      avgFps: avgMs > 0 ? Math.round((1000 / avgMs) * 10) / 10 : 60,
      frameCount: this.frameCount,
      lastFrameMs: Math.round(this.lastFrameMs * 100) / 100,
    };
  }

  public dispose(): void {
    this.disposed = true;
    if (this.rafId !== null) {
      cancelAnimationFrame(this.rafId);
      this.rafId = null;
    }
    this.renderer.domElement.removeEventListener("pointermove", this.handlePointerMove);
    this.renderer.domElement.removeEventListener("click", this.handleClick);
    window.removeEventListener("resize", this.handleResize);
    this.roadGeometry.dispose();
    this.roadMaterial.dispose();
    this.renderer.dispose();
    if (this.renderer.domElement.parentNode === this.container) {
      this.container.removeChild(this.renderer.domElement);
    }
  }

  private updateCameraTransform(): void {
    this.camera.position.copy(this.target).add(this.cameraOffset);
    this.camera.lookAt(this.target);
    this.camera.updateProjectionMatrix();
  }

  private readonly handleResize = (): void => {
    const width = Math.max(this.container.clientWidth, 1);
    const height = Math.max(this.container.clientHeight, 1);
    const aspect = width / height;
    this.camera.left = (-this.frustumSize * aspect) / 2;
    this.camera.right = (this.frustumSize * aspect) / 2;
    this.camera.top = this.frustumSize / 2;
    this.camera.bottom = -this.frustumSize / 2;
    this.camera.updateProjectionMatrix();
    this.renderer.setSize(width, height);
  };

  private readonly handlePointerMove = (event: PointerEvent): void => {
    const coord = this.screenToTile(event.clientX, event.clientY);
    if (coord) {
      this.hoverMesh.visible = true;
      this.hoverMesh.position.set(coord.x + 0.5, 0.06, coord.y + 0.5);
    } else {
      this.hoverMesh.visible = false;
    }
    this.onTileHover?.(coord);
  };

  private readonly handleClick = (event: MouseEvent): void => {
    const coord = this.screenToTile(event.clientX, event.clientY);
    if (coord) {
      this.onTileClick?.(coord);
    }
  };

  private readonly loop = (nowMs: number): void => {
    if (this.disposed) return;
    const dt = Math.max(nowMs - this.lastTimeMs, 0.1);
    this.lastTimeMs = nowMs;
    this.lastFrameMs = dt;
    this.frameCount += 1;
    this.totalFrameMs += dt;

    this.renderer.render(this.scene, this.camera);
    this.rafId = requestAnimationFrame(this.loop);
  };
}
