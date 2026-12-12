import {
  BoxGeometry,
  BufferAttribute,
  BufferGeometry,
  CanvasTexture,
  Color,
  CylinderGeometry,
  LinearFilter,
  LinearMipmapLinearFilter,
  Matrix4,
  SRGBColorSpace,
} from "three";
import type { ProceduralVisualSpec, VisualPartSpec } from "@gecheng/shared-protocol";
import { resolvePaletteColor, SCENE_COLORS } from "./palette";

/** 单个外观按材质桶拆分的预合并几何结果 */
export interface MergedVisualBucketGeometry {
  body: BufferGeometry | null;
  accent: BufferGeometry | null;
}

/** 0.0.0.1 内置道路回退规格（当外部未传入 buildings.json 时使用） */
export const FALLBACK_ROAD_VISUAL_SPEC: ProceduralVisualSpec = {
  footprint: [1, 1],
  color: "road_asphalt",
  levels: [{ level: 1, floors: 1, window_density: 0 }],
  parts: [
    {
      shape: "box",
      size: [1.0, 0.06, 1.0],
      offset: [0.0, 0.03, 0.0],
      material: "body",
      color: "road_asphalt",
    },
  ],
};

/** 按单个 VisualPartSpec 生成已应用偏移与顶点色的非索引 BufferGeometry */
function createPartGeometry(part: VisualPartSpec): BufferGeometry {
  const [sx, sy, sz] = part.size;
  const [ox, oy, oz] = part.offset;

  let raw: BufferGeometry;
  if (part.shape === "cylinder") {
    const radius = Math.max(sx, sz) * 0.5;
    raw = new CylinderGeometry(radius, radius, sy, 12);
  } else if (part.shape === "prism") {
    const radius = Math.max(sx, sz) * 0.5;
    raw = new CylinderGeometry(radius * 0.12, radius, sy, 6);
  } else {
    raw = new BoxGeometry(sx, sy, sz);
  }

  const nonIndexed = raw.index ? raw.toNonIndexed() : raw;
  if (nonIndexed !== raw) {
    raw.dispose();
  }

  if (ox !== 0 || oy !== 0 || oz !== 0) {
    const translation = new Matrix4().makeTranslation(ox, oy, oz);
    nonIndexed.applyMatrix4(translation);
  }

  // 写入顶点色，后续同桶几何可直接合批至单一 InstancedMesh
  const posAttr = nonIndexed.getAttribute("position");
  const vertexCount = posAttr.count;
  const color = new Color(resolvePaletteColor(part.color));
  const colors = new Float32Array(vertexCount * 3);
  for (let i = 0; i < vertexCount; i += 1) {
    colors[i * 3] = color.r;
    colors[i * 3 + 1] = color.g;
    colors[i * 3 + 2] = color.b;
  }
  nonIndexed.setAttribute("color", new BufferAttribute(colors, 3));

  return nonIndexed;
}

/** 将多份非索引几何体预合并为单份 BufferGeometry（不引入额外依赖） */
export function mergeGeometries(geometries: BufferGeometry[]): BufferGeometry | null {
  if (geometries.length === 0) {
    return null;
  }

  let totalVertices = 0;
  for (const geo of geometries) {
    const pos = geo.getAttribute("position");
    totalVertices += pos.count;
  }

  const positions = new Float32Array(totalVertices * 3);
  const normals = new Float32Array(totalVertices * 3);
  const colors = new Float32Array(totalVertices * 3);
  const uvs = new Float32Array(totalVertices * 2);

  let offset = 0;
  for (const geo of geometries) {
    const pos = geo.getAttribute("position");
    const norm = geo.getAttribute("normal");
    const col = geo.getAttribute("color");
    const uv = geo.getAttribute("uv");
    const count = pos.count;

    for (let i = 0; i < count; i += 1) {
      const dst3 = (offset + i) * 3;
      const dst2 = (offset + i) * 2;

      positions[dst3] = pos.getX(i);
      positions[dst3 + 1] = pos.getY(i);
      positions[dst3 + 2] = pos.getZ(i);

      if (norm) {
        normals[dst3] = norm.getX(i);
        normals[dst3 + 1] = norm.getY(i);
        normals[dst3 + 2] = norm.getZ(i);
      } else {
        normals[dst3 + 1] = 1;
      }

      if (col) {
        colors[dst3] = col.getX(i);
        colors[dst3 + 1] = col.getY(i);
        colors[dst3 + 2] = col.getZ(i);
      } else {
        colors[dst3] = 1;
        colors[dst3 + 1] = 1;
        colors[dst3 + 2] = 1;
      }

      if (uv) {
        uvs[dst2] = uv.getX(i);
        uvs[dst2 + 1] = uv.getY(i);
      }
    }

    offset += count;
    geo.dispose();
  }

  const merged = new BufferGeometry();
  merged.setAttribute("position", new BufferAttribute(positions, 3));
  merged.setAttribute("normal", new BufferAttribute(normals, 3));
  merged.setAttribute("color", new BufferAttribute(colors, 3));
  merged.setAttribute("uv", new BufferAttribute(uvs, 2));
  merged.computeBoundingSphere();
  return merged;
}

/**
 * 按 ProceduralVisualSpec 将部件按材质桶（body / accent）预合并为单份几何（T4）。
 * 道路部件会额外叠入浅色路面标线装饰条，仍归属同一 body 几何体（0 新增 DrawCall）。
 */
export function buildMergedVisualSpecGeometry(
  spec: ProceduralVisualSpec,
  defId?: string,
): MergedVisualBucketGeometry {
  const bodyGeos: BufferGeometry[] = [];
  const accentGeos: BufferGeometry[] = [];

  for (const part of spec.parts) {
    const geo = createPartGeometry(part);
    if (part.material === "accent") {
      accentGeos.push(geo);
    } else {
      bodyGeos.push(geo);
    }
  }

  // 为道路预合并细腻的路缘与中心标线，保持单 InstancedMesh 1 DrawCall
  if (defId === "road_basic") {
    const curbPart: VisualPartSpec = {
      shape: "box",
      size: [0.98, 0.04, 0.98],
      offset: [0, 0.02, 0],
      material: "body",
      color: "#525b6e",
    };
    const centerMarkPart: VisualPartSpec = {
      shape: "box",
      size: [0.16, 0.012, 0.16],
      offset: [0, 0.064, 0],
      material: "body",
      color: "#e2e8f0",
    };
    bodyGeos.push(createPartGeometry(curbPart), createPartGeometry(centerMarkPart));
  }

  return {
    body: mergeGeometries(bodyGeos),
    accent: mergeGeometries(accentGeos),
  };
}

/**
 * 生成 64×64 棋盘草地程序化纹理（1 张纹理 + 1 个地形网格 = 1 DrawCall，替代额外 GridHelper）
 */
export function createGroundGridTexture(mapWidth: number, mapHeight: number): CanvasTexture | null {
  if (typeof document === "undefined") {
    return null;
  }
  const tilePx = 16;
  const canvas = document.createElement("canvas");
  canvas.width = mapWidth * tilePx;
  canvas.height = mapHeight * tilePx;
  const ctx = canvas.getContext("2d");
  if (!ctx) {
    return null;
  }

  for (let y = 0; y < mapHeight; y += 1) {
    for (let x = 0; x < mapWidth; x += 1) {
      ctx.fillStyle =
        (x + y) % 2 === 0 ? SCENE_COLORS.groundTileLight : SCENE_COLORS.groundTileDark;
      ctx.fillRect(x * tilePx, y * tilePx, tilePx, tilePx);
    }
  }

  ctx.strokeStyle = SCENE_COLORS.groundGridLine;
  ctx.lineWidth = 1;
  ctx.beginPath();
  for (let x = 0; x <= mapWidth; x += 1) {
    const px = x * tilePx + 0.5;
    ctx.moveTo(px, 0);
    ctx.lineTo(px, mapHeight * tilePx);
  }
  for (let y = 0; y <= mapHeight; y += 1) {
    const py = y * tilePx + 0.5;
    ctx.moveTo(0, py);
    ctx.lineTo(mapWidth * tilePx, py);
  }
  ctx.stroke();

  const texture = new CanvasTexture(canvas);
  texture.colorSpace = SRGBColorSpace;
  texture.generateMipmaps = true;
  texture.minFilter = LinearMipmapLinearFilter;
  texture.magFilter = LinearFilter;
  texture.needsUpdate = true;
  return texture;
}
