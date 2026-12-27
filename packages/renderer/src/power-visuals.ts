import {
  BufferAttribute,
  BufferGeometry,
  CanvasTexture,
  DataTexture,
  Mesh,
  MeshBasicMaterial,
  PlaneGeometry,
  Points,
  PointsMaterial,
  SRGBColorSpace,
  type Scene,
} from "three";
import {
  MAP_HEIGHT,
  MAP_WIDTH,
  TILE_COUNT,
  TILE_FLAG_NO_POWER,
  type TileSnapshot,
} from "@gecheng/shared-protocol";
import { powerOverlayStyle, SCENE_COLORS } from "./palette";

/** 用整栋建筑的占地求中心，允许仅部分格收到缺电标记。无 ID 的格使用独立的键空间。 */
export function collectOutageIcons(tiles: Iterable<TileSnapshot>) {
  const groups = new Map<number | string, {
    x: number; z: number; count: number; defId: string | null; outage: boolean;
  }>();
  for (const tile of tiles) {
    if (tile.occupancy !== "building") continue;
    const key = tile.building_id ?? `tile:${tile.index}`;
    let group = groups.get(key);
    if (!group) {
      group = { x: 0, z: 0, count: 0, defId: tile.def_id, outage: false };
      groups.set(key, group);
    }
    if (tile.is_anchor) group.defId = tile.def_id;
    group.x += (tile.index % MAP_WIDTH) + 0.5;
    group.z += Math.floor(tile.index / MAP_WIDTH) + 0.5;
    group.count++;
    group.outage ||= (tile.flags & TILE_FLAG_NO_POWER) !== 0;
  }
  const icons = [];
  for (const { x, z, count, defId, outage } of groups.values()) {
    if (outage) icons.push({ x: x / count, z: z / count, defId });
  }
  return icons;
}

function createOverlay() {
  const pixels = new Uint8Array(TILE_COUNT * 4);
  const texture = new DataTexture(pixels, MAP_WIDTH, MAP_HEIGHT);
  texture.colorSpace = SRGBColorSpace;
  // 水平面旋转后 v=1 位于 z=0，协议第 0 行对应地图北边。
  texture.flipY = true;
  const mesh = new Mesh(
    new PlaneGeometry(MAP_WIDTH, MAP_HEIGHT),
    new MeshBasicMaterial({
      map: texture, transparent: true, alphaTest: 0.01, depthTest: false, depthWrite: false,
    }),
  );
  mesh.rotation.x = -Math.PI / 2;
  mesh.position.set(MAP_WIDTH / 2, 0, MAP_HEIGHT / 2);
  mesh.renderOrder = -1; // 区划之上、建造预览之下
  return { pixels, texture, mesh };
}

/** 一张闪电徽标纹理和一批屏幕朝向的点，缩放地图时图标仍保持可读。 */
function createOutagePoints() {
  if (typeof document === "undefined") return null;
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 64;
  const ctx = canvas.getContext("2d");
  if (!ctx) return null;
  ctx.fillStyle = SCENE_COLORS.outageBadge;
  ctx.strokeStyle = "#fff";
  ctx.lineWidth = 4;
  ctx.beginPath();
  ctx.arc(32, 32, 29, 0, Math.PI * 2);
  ctx.fill();
  ctx.stroke();
  ctx.fillStyle = "#fff";
  ctx.fill(new Path2D("M33 10 L16 36 H30 L26 55 L49 27 H35 L42 10 Z"));

  const texture = new CanvasTexture(canvas);
  texture.colorSpace = SRGBColorSpace;
  const geometry = new BufferGeometry();
  geometry.setAttribute("position", new BufferAttribute(new Float32Array(TILE_COUNT * 3), 3));
  const points = new Points(geometry, new PointsMaterial({
    map: texture, size: 22, sizeAttenuation: false, transparent: true, depthTest: false, depthWrite: false,
  }));
  points.frustumCulled = false;
  points.renderOrder = 1;
  return points;
}

function release(object: Mesh<PlaneGeometry, MeshBasicMaterial> | Points<BufferGeometry, PointsMaterial>) {
  object.removeFromParent();
  object.geometry.dispose();
  object.material.map?.dispose();
  object.material.dispose();
}

export class PowerVisuals {
  private overlay: ReturnType<typeof createOverlay> | null = null;
  private points: ReturnType<typeof createOutagePoints> = null;
  private readonly buildings = new Map<number, TileSnapshot>();

  constructor(
    private readonly scene: Scene,
    private readonly roofHeight: (defId: string | null) => number,
  ) {}

  setOverlay(cells: Uint8Array | null) {
    if (!cells) {
      if (this.overlay) release(this.overlay.mesh);
      this.overlay = null;
      return;
    }
    if (cells.length !== TILE_COUNT) throw new RangeError(`电力图层需要 ${TILE_COUNT} 格`);
    if (!this.overlay) {
      this.overlay = createOverlay();
      this.scene.add(this.overlay.mesh);
    }
    const { pixels, texture } = this.overlay;
    pixels.fill(0);
    for (let i = 0; i < cells.length; i++) {
      const style = powerOverlayStyle(cells[i]!);
      if (!style) continue;
      const offset = i * 4;
      pixels[offset] = style.color >> 16;
      pixels[offset + 1] = (style.color >> 8) & 0xff;
      pixels[offset + 2] = style.color & 0xff;
      pixels[offset + 3] = Math.round(style.opacity * 255);
    }
    texture.needsUpdate = true;
  }

  applyTiles(tiles: readonly TileSnapshot[], replaceAll: boolean) {
    if (replaceAll) {
      this.buildings.clear();
      this.clearIcons();
      if (tiles.length === 0) this.setOverlay(null);
    }
    let dirty = false;
    for (const tile of tiles) {
      if (tile.occupancy === "building") {
        this.buildings.set(tile.index, tile);
        dirty = true;
      } else if (this.buildings.delete(tile.index)) {
        dirty = true;
      }
    }
    if (!dirty) return;
    const icons = collectOutageIcons(this.buildings.values());
    if (!icons.length) return this.clearIcons();
    if (!this.points) {
      this.points = createOutagePoints();
      if (!this.points) return;
      this.scene.add(this.points);
    }
    const positions = this.points.geometry.getAttribute("position");
    icons.forEach(({ x, z, defId }, i) => {
      positions.setXYZ(i, x, this.roofHeight(defId) + 0.65, z);
    });
    positions.needsUpdate = true;
    this.points.geometry.setDrawRange(0, icons.length);
  }

  animate(nowMs: number) {
    if (this.points) this.points.material.opacity = 0.68 + 0.32 * Math.cos(nowMs * Math.PI / 600);
  }

  private clearIcons() {
    if (this.points) release(this.points);
    this.points = null;
  }

  dispose() {
    this.setOverlay(null);
    this.buildings.clear();
    this.clearIcons();
  }
}
