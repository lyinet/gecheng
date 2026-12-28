import {
  BufferAttribute,
  BufferGeometry,
  CanvasTexture,
  DataTexture,
  EqualStencilFunc,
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
  TILE_FLAG_ABANDONED,
  TILE_FLAG_NO_POWER,
  TILE_FLAG_NO_WATER,
  type OverlayLayer,
  type TileSnapshot,
} from "@gecheng/shared-protocol";
import { buildingModelId } from "./build-math";
import {
  landValueOverlayStyle, pollutionOverlayStyle, powerOverlayStyle, SCENE_COLORS, waterOverlayStyle,
} from "./palette";

const ICON_SIZE = 22;
const OVERLAY_STYLES = {
  power: powerOverlayStyle,
  water: waterOverlayStyle,
  pollution: pollutionOverlayStyle,
  land_value: landValueOverlayStyle,
};
const BADGES = ["power", "water", "abandoned"] as const;
type Badge = (typeof BADGES)[number];
const BADGE_FLAGS = { power: TILE_FLAG_NO_POWER, water: TILE_FLAG_NO_WATER, abandoned: TILE_FLAG_ABANDONED };
type OutageIcon = { x: number; z: number; defId: string | null; slot: number };

/** 用整栋建筑的占地求中心，允许仅部分格收到缺电标记。无 ID 的格使用独立的键空间。 */
function groupOutages(tiles: Iterable<TileSnapshot>) {
  const groups = new Map<number | string, {
    x: number; z: number; count: number; defId: string | null; flags: number;
  }>();
  for (const tile of tiles) {
    if (tile.occupancy !== "building") continue;
    const key = tile.building_id ?? `tile:${tile.index}`;
    let group = groups.get(key);
    if (!group) {
      group = { x: 0, z: 0, count: 0, defId: tile.def_id, flags: 0 };
      groups.set(key, group);
    }
    if (tile.is_anchor && tile.def_id) group.defId = buildingModelId(tile.def_id, tile.level);
    group.x += (tile.index % MAP_WIDTH) + 0.5;
    group.z += Math.floor(tile.index / MAP_WIDTH) + 0.5;
    group.count++;
    group.flags |= tile.flags;
  }
  const icons: Record<Badge, OutageIcon[]> = { power: [], water: [], abandoned: [] };
  for (const { x, z, count, defId, flags } of groups.values()) {
    if (!flags) continue;
    const active = BADGES.filter((badge) => (flags & BADGE_FLAGS[badge]) !== 0);
    active.forEach((badge, index) => {
      icons[badge].push({ x: x / count, z: z / count, defId, slot: index - (active.length - 1) / 2 });
    });
  }
  return icons;
}

/** 返回占地中心，屏幕偏移由渲染时的正交投影决定。 */
export function collectOutageIcons(tiles: Iterable<TileSnapshot>, layer: Badge = "power") {
  return groupOutages(tiles)[layer].map(({ x, z, defId }) => ({ x, z, defId }));
}

function createOverlay(layer: OverlayLayer) {
  const pixels = new Uint8Array(TILE_COUNT * 4);
  const texture = new DataTexture(pixels, MAP_WIDTH, MAP_HEIGHT);
  texture.colorSpace = SRGBColorSpace;
  // 水平面旋转后 v=1 位于 z=0，协议第 0 行对应地图北边。
  texture.flipY = true;
  const mesh = new Mesh(
    new PlaneGeometry(MAP_WIDTH, MAP_HEIGHT),
    new MeshBasicMaterial({
      map: texture, transparent: true, alphaTest: 0.01, depthTest: false, depthWrite: false,
      // 保持地表各高度上的着色，只跳过成品建筑写入的模板像素。
      stencilWrite: true, stencilFunc: EqualStencilFunc, stencilRef: 0,
    }),
  );
  mesh.rotation.x = -Math.PI / 2;
  mesh.position.set(MAP_WIDTH / 2, 0, MAP_HEIGHT / 2);
  mesh.renderOrder = -1; // 区划之上、建造预览之下
  return { layer, pixels, texture, mesh };
}

/** 每种告警用一张徽标纹理和一批屏幕朝向的点，缩放地图时图标仍保持可读。 */
function createOutagePoints(layer: Badge) {
  if (typeof document === "undefined") return null;
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 64;
  const ctx = canvas.getContext("2d");
  if (!ctx) return null;
  ctx.fillStyle = {
    power: SCENE_COLORS.outageBadge, water: SCENE_COLORS.waterOutageBadge, abandoned: SCENE_COLORS.abandonedBadge,
  }[layer];
  ctx.strokeStyle = "#fff";
  ctx.lineWidth = 4;
  ctx.beginPath();
  ctx.arc(32, 32, 29, 0, Math.PI * 2);
  ctx.fill();
  ctx.stroke();
  ctx.fillStyle = "#fff";
  ctx.fill(new Path2D({
    water: "M32 9 C28 18 17 28 17 38 A15 15 0 0 0 47 38 C47 28 36 18 32 9 Z",
    power: "M33 10 L16 36 H30 L26 55 L49 27 H35 L42 10 Z",
    abandoned: "M12 28 L32 11 L52 28 L48 33 L32 20 L16 33 Z M20 34 L25 29 L32 36 L39 29 L44 34 L37 41 L44 48 L39 53 L32 46 L25 53 L20 48 L27 41 Z",
  }[layer]));

  const texture = new CanvasTexture(canvas);
  texture.colorSpace = SRGBColorSpace;
  const geometry = new BufferGeometry();
  geometry.setAttribute("position", new BufferAttribute(new Float32Array(TILE_COUNT * 3), 3));
  const points = new Points(geometry, new PointsMaterial({
    map: texture, size: ICON_SIZE, sizeAttenuation: false, transparent: true, depthTest: false, depthWrite: false,
  }));
  points.name = `${layer}-outage`;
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

export class UtilityVisuals {
  private overlay: ReturnType<typeof createOverlay> | null = null;
  private readonly points: Record<Badge, ReturnType<typeof createOutagePoints>> = { power: null, water: null, abandoned: null };
  private icons: Record<Badge, OutageIcon[]> = { power: [], water: [], abandoned: [] };
  private offset = 0;
  private readonly buildings = new Map<number, TileSnapshot>();

  constructor(
    private readonly scene: Scene,
    private readonly roofHeight: (defId: string | null) => number,
  ) {}

  setOverlay(cells: Uint8Array | null, layer: OverlayLayer = "power") {
    if (cells && cells.length !== TILE_COUNT) throw new RangeError(`图层需要 ${TILE_COUNT} 格`);
    if (this.overlay && (!cells || this.overlay.layer !== layer)) {
      release(this.overlay.mesh);
      this.overlay = null;
    }
    if (!cells) return;
    if (!this.overlay) {
      this.overlay = createOverlay(layer);
      this.scene.add(this.overlay.mesh);
    }
    const { pixels, texture } = this.overlay;
    const styleFor = OVERLAY_STYLES[layer];
    pixels.fill(0);
    for (let i = 0; i < cells.length; i++) {
      const style = styleFor(cells[i]!);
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
    this.icons = groupOutages(this.buildings.values());
    for (const layer of BADGES) {
      const count = this.icons[layer].length;
      let points = this.points[layer];
      if (!count) {
        if (points) release(points);
        this.points[layer] = null;
        continue;
      }
      if (!points) {
        points = createOutagePoints(layer);
        if (!points) continue;
        this.points[layer] = points;
        this.scene.add(points);
      }
      points.geometry.setDrawRange(0, count);
      this.positionIcons(layer);
    }
  }

  private positionIcons(layer: Badge) {
    const positions = this.points[layer]?.geometry.getAttribute("position");
    if (!positions) return;
    // 等距相机的屏幕右向为 (1, 0, -1) / √2，多枚标识在屋顶上方居中排列。
    this.icons[layer].forEach(({ x, z, defId, slot }, i) => {
      const dx = slot * this.offset;
      positions.setXYZ(i, x + dx, this.roofHeight(defId) + 0.65, z - dx);
    });
    positions.needsUpdate = true;
  }

  animate(nowMs: number, unitsPerPixel?: number) {
    // 徽标固定为 22 CSS 像素。缩放时按投影换算，双图标之间始终留 2 像素。
    const offset = unitsPerPixel === undefined ? this.offset : (ICON_SIZE + 2) * unitsPerPixel * Math.SQRT1_2;
    const resized = this.offset !== offset;
    this.offset = offset;
    for (const layer of BADGES) {
      const points = this.points[layer];
      if (!points) continue;
      if (resized) this.positionIcons(layer);
      if (layer !== "abandoned") points.material.opacity = 0.68 + 0.32 * Math.cos(nowMs * Math.PI / 600);
    }
  }

  private clearIcons() {
    for (const layer of BADGES) {
      const points = this.points[layer];
      if (points) release(points);
      this.points[layer] = null;
      this.icons[layer] = [];
    }
  }

  dispose() {
    this.setOverlay(null);
    this.buildings.clear();
    this.clearIcons();
  }
}

export { UtilityVisuals as PowerVisuals };
