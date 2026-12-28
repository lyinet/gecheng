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
  MeshLambertMaterial,
  ReplaceStencilOp,
  SRGBColorSpace,
} from "three";
import {
  ROAD_MASK_E,
  ROAD_MASK_N,
  ROAD_MASK_S,
  ROAD_MASK_W,
  type ProceduralVisualSpec,
  type VisualPartSpec,
} from "@gecheng/shared-protocol";
import { resolvePaletteColor, SCENE_COLORS } from "./palette";

/** 单个外观按材质桶拆分的预合并几何结果 */
export interface MergedVisualBucketGeometry {
  body: BufferGeometry | null;
  accent: BufferGeometry | null;
}

const HEATMAP_WHITE = { value: new Color(0xf2f2f0) };

/** 成品建筑共用视口的模式开关，实例色和顶点色始终保留在原缓冲中。 */
export function createBuildingMaterial(heatmap: { value: number }): MeshLambertMaterial {
  const material = new MeshLambertMaterial({
    vertexColors: true,
    // 默认模板测试始终通过。只有地面图层读取标记，关闭后该网格已移除。
    stencilWrite: true,
    stencilRef: 1,
    stencilZPass: ReplaceStencilOp,
  });
  material.customProgramCacheKey = () => "gecheng-building-heatmap-lambert-v2";
  material.onBeforeCompile = (shader) => {
    shader.uniforms.uHeatmap = heatmap;
    shader.uniforms.uHeatmapWhite = HEATMAP_WHITE;
    shader.vertexShader = `uniform float uHeatmap;
${shader.vertexShader}`.replace(
      "#include <begin_vertex>",
      `#include <begin_vertex>
transformed.y = mix(transformed.y, transformed.y * 0.35, uHeatmap);`,
    );
    // 用视空间法线区分立面，白模的明暗与建筑底色、荒废实例色和场景光色无关。
    shader.fragmentShader = `uniform float uHeatmap;
uniform vec3 uHeatmapWhite;
${shader.fragmentShader}`.replace(
      "#include <opaque_fragment>",
      `if (uHeatmap > 0.5) {
  float faceLight = max(dot(normal, vec3(0.36, 0.48, 0.8)), 0.0);
  outgoingLight = uHeatmapWhite * (0.82 + 0.18 * faceLight);
}
#include <opaque_fragment>`,
    );
  };
  return material;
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

/** 0.0.0.3 内置 1 级住宅回退规格（与 packages/game-data/buildings.json 对齐） */
export const FALLBACK_RES_LV1_VISUAL_SPEC: ProceduralVisualSpec = {
  footprint: [1, 1],
  color: "res_warm",
  levels: [{ level: 1, floors: 1, window_density: 0.25 }],
  parts: [
    {
      shape: "box",
      size: [0.78, 0.72, 0.78],
      offset: [0.0, 0.36, 0.0],
      material: "body",
      color: "res_warm",
    },
  ],
};

/** 0.0.1.0 内置 1 级商业回退规格（与 packages/game-data/buildings.json 对齐） */
export const FALLBACK_COM_LV1_VISUAL_SPEC: ProceduralVisualSpec = {
  footprint: [1, 1],
  color: "com_blue",
  levels: [{ level: 1, floors: 1, window_density: 0.45 }],
  parts: [
    {
      shape: "box",
      size: [0.82, 0.86, 0.82],
      offset: [0.0, 0.43, 0.0],
      material: "body",
      color: "com_blue",
    },
  ],
};

/** 0.0.1.0 内置 1 级工业回退规格（与 packages/game-data/buildings.json 对齐） */
export const FALLBACK_IND_LV1_VISUAL_SPEC: ProceduralVisualSpec = {
  footprint: [1, 1],
  color: "ind_amber",
  levels: [{ level: 1, floors: 1, window_density: 0.15 }],
  parts: [
    {
      shape: "box",
      size: [0.88, 0.68, 0.88],
      offset: [0.0, 0.34, 0.0],
      material: "body",
      color: "ind_amber",
    },
  ],
};

/** 机械臂的局部旋转只用于渲染器补充的部件，在平移到安装位置之前应用。 */
type ModelPart = VisualPartSpec & { rotateX?: number; rotateZ?: number };

/** 按单个 VisualPartSpec 生成已应用偏移与顶点色的非索引 BufferGeometry */
function createPartGeometry(part: ModelPart): BufferGeometry {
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

  if (part.rotateX) nonIndexed.rotateX(part.rotateX);
  if (part.rotateZ) nonIndexed.rotateZ(part.rotateZ);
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

/** 2×2 建筑的局部原点在锚点格心，占地中心为 (0.5, 0.5)。保留数据中的主体与灯带。 */
function aiBuildingDetails(defId: string): ModelPart[] {
  const parts: ModelPart[] = [];
  function box(color: string, size: ModelPart["size"], offset: ModelPart["offset"], rotateZ = 0) {
    parts.push({ shape: "box", material: "body", color, size, offset, rotateZ });
  }
  function drum(color: string, diameter: number, height: number, offset: ModelPart["offset"], rotateX = 0) {
    parts.push({ shape: "cylinder", material: "body", color, size: [diameter, height, diameter], offset, rotateX });
  }

  if (defId === "ai_compute_center") {
    // 机房蓝玻璃横窗、入口门廊和屋面双冷却塔。
    for (const y of [0.42, 0.96]) box("ai_blue_glass", [1.83, 0.18, 1.83], [0.5, y, 0.5]);
    box("ai_cooling_steel", [0.54, 0.72, 0.08], [0.5, 0.36, 1.41]);
    box("ai_cyan_glow", [0.28, 0.58, 0.04], [0.5, 0.29, 1.46]);
    box("utility_steel", [1.54, 0.16, 0.27], [0.5, 1.53, 1.12]);
    for (const x of [0.09, 0.91]) {
      drum("ai_cooling_steel", 0.62, 0.4, [x, 1.65, 0.35]);
      drum("ai_cyan_glow", 0.7, 0.1, [x, 1.88, 0.35]);
      drum("ai_slate", 0.51, 0.04, [x, 1.94, 0.35]);
      drum("utility_steel", 0.16, 0.06, [x, 1.98, 0.35]);
    }
  } else if (defId === "ai_auto_factory") {
    // 后排高跨厂房，前排传送台上方为两节橙色机械臂和夹爪。
    box("utility_steel", [1.7, 0.9, 0.72], [0.5, 1.6, 0.06]);
    box("ai_cyan_glow", [1.74, 0.14, 0.76], [0.5, 1.84, 0.06]);
    box("ai_graphite", [1.78, 0.1, 0.8], [0.5, 2.08, 0.06]);
    for (const x of [-0.21, 0.5, 1.21]) {
      box("ai_safety_orange", [0.11, 0.98, 0.06], [x, 0.49, 1.42]);
    }
    box("utility_steel", [0.9, 0.14, 0.52], [0.85, 1.22, 0.94]);
    box("ai_cyan_glow", [0.3, 0.22, 0.32], [0.97, 1.4, 0.94]);
    drum("utility_steel", 0.45, 0.22, [0.02, 1.26, 0.94]);
    box("ai_safety_orange", [0.21, 1, 0.23], [0.16, 1.8, 0.94], -0.3);
    box("ai_safety_orange", [0.8, 0.18, 0.21], [0.64, 2.09, 0.94], -0.5);
    for (const [x, y] of [[0.3, 2.28], [0.98, 1.9]] as const) {
      drum("ai_graphite", 0.29, 0.3, [x, y, 0.94], Math.PI / 2);
      drum("ai_cyan_glow", 0.14, 0.32, [x, y, 0.94], Math.PI / 2);
    }
    for (const x of [0.85, 1.11]) box("utility_steel", [0.07, 0.24, 0.1], [x, 1.72, 0.94]);
  }
  return parts;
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

  if (defId === "ai_compute_center" || defId === "ai_auto_factory") {
    for (const part of aiBuildingDetails(defId)) bodyGeos.push(createPartGeometry(part));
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

  // 高等级楼体沿用数据定义的高度，在立面合入两道或三道窗带，低矮的工业楼也能辨级。
  const level = spec.levels[0]?.level;
  const facade = spec.parts[0];
  if ((level === 2 || level === 3) && facade?.shape === "box") {
    const [width, height, depth] = facade.size;
    const [x, y, z] = facade.offset;
    for (let i = 0; i < level; i++) {
      bodyGeos.push(createPartGeometry({
        shape: "box",
        size: [width + 0.016, height / level * 0.24, depth + 0.016],
        offset: [x, y - height / 2 + (i + 0.68) * height / level, z],
        material: "body",
        color: defId?.startsWith("com_") ? "#dbeafe" : "#475569",
      }));
    }
  }

  // 为 1 级住宅合入屋顶坡檐与基座细节，保持单 InstancedMesh 1 DrawCall
  if (defId === "res_lv1") {
    const plinthPart: VisualPartSpec = {
      shape: "box",
      size: [0.86, 0.08, 0.86],
      offset: [0, 0.04, 0],
      material: "body",
      color: "#cbd5e1",
    };
    const roofPart: VisualPartSpec = {
      shape: "box",
      size: [0.84, 0.14, 0.84],
      offset: [0, 0.79, 0],
      material: "body",
      color: "#c06c52",
    };
    const roofCapPart: VisualPartSpec = {
      shape: "box",
      size: [0.56, 0.1, 0.56],
      offset: [0, 0.91, 0],
      material: "body",
      color: "#a85740",
    };
    bodyGeos.push(
      createPartGeometry(plinthPart),
      createPartGeometry(roofPart),
      createPartGeometry(roofCapPart),
    );
  }

  // 为 1 级商业合入商业底座、橱窗玻璃带、入口雨棚与平顶女儿墙，保持单 InstancedMesh 1 DrawCall
  if (defId === "com_lv1") {
    const plinthPart: VisualPartSpec = {
      shape: "box",
      size: [0.88, 0.08, 0.88],
      offset: [0, 0.04, 0],
      material: "body",
      color: "#cbd5e1",
    };
    const awningPart: VisualPartSpec = {
      shape: "box",
      size: [0.64, 0.06, 0.16],
      offset: [0, 0.28, 0.44],
      material: "body",
      color: "#1d4ed8",
    };
    const glassBandPart: VisualPartSpec = {
      shape: "box",
      size: [0.85, 0.16, 0.85],
      offset: [0, 0.56, 0],
      material: "body",
      color: "#dbeafe",
    };
    const parapetPart: VisualPartSpec = {
      shape: "box",
      size: [0.86, 0.1, 0.86],
      offset: [0, 0.91, 0],
      material: "body",
      color: "#2563eb",
    };
    const roofUnitPart: VisualPartSpec = {
      shape: "box",
      size: [0.34, 0.12, 0.34],
      offset: [-0.14, 1.0, -0.14],
      material: "body",
      color: "#94a3b8",
    };
    bodyGeos.push(
      createPartGeometry(plinthPart),
      createPartGeometry(awningPart),
      createPartGeometry(glassBandPart),
      createPartGeometry(parapetPart),
      createPartGeometry(roofUnitPart),
    );
  }

  // 为 1 级工业合入厂房水泥台、锯齿屋顶与工业烟囱，保持单 InstancedMesh 1 DrawCall
  if (defId === "ind_lv1") {
    const slabPart: VisualPartSpec = {
      shape: "box",
      size: [0.92, 0.08, 0.92],
      offset: [0, 0.04, 0],
      material: "body",
      color: "#64748b",
    };
    const sawtoothA: VisualPartSpec = {
      shape: "box",
      size: [0.86, 0.14, 0.24],
      offset: [0, 0.74, -0.22],
      material: "body",
      color: "#92400e",
    };
    const sawtoothB: VisualPartSpec = {
      shape: "box",
      size: [0.86, 0.14, 0.24],
      offset: [0, 0.74, 0.18],
      material: "body",
      color: "#92400e",
    };
    const chimneyPart: VisualPartSpec = {
      shape: "cylinder",
      size: [0.16, 0.48, 0.16],
      offset: [0.28, 0.88, -0.26],
      material: "body",
      color: "#475569",
    };
    const chimneyCapPart: VisualPartSpec = {
      shape: "cylinder",
      size: [0.2, 0.06, 0.2],
      offset: [0.28, 1.13, -0.26],
      material: "body",
      color: "#b45309",
    };
    bodyGeos.push(
      createPartGeometry(slabPart),
      createPartGeometry(sawtoothA),
      createPartGeometry(sawtoothB),
      createPartGeometry(chimneyPart),
      createPartGeometry(chimneyCapPart),
    );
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

/**
 * 生成单格空区划着色几何体（0.92×0.024×0.92，贴合地面上方 y=0.014，避免与草地冲突）
 */
export function createZoneTileGeometry(): BufferGeometry {
  const geometry = new BoxGeometry(0.92, 0.024, 0.92);
  geometry.translate(0, 0.014, 0);
  geometry.computeBoundingSphere();
  return geometry;
}

/**
 * 生成统一施工脚手架合并几何体（底座 + 4 根立柱 + 顶部与中层横梁）
 * 所有部件合并为单份顶点色 BufferGeometry，配合单 InstancedMesh 恒定 1 DrawCall
 */
export function createConstructionScaffoldGeometry(): BufferGeometry {
  const baseHex = `#${SCENE_COLORS.scaffoldBase.toString(16).padStart(6, "0")}`;
  const postHex = `#${SCENE_COLORS.scaffoldPost.toString(16).padStart(6, "0")}`;
  const beamHex = `#${SCENE_COLORS.scaffoldBeam.toString(16).padStart(6, "0")}`;

  const parts: VisualPartSpec[] = [
    // 施工地基垫层
    {
      shape: "box",
      size: [0.86, 0.05, 0.86],
      offset: [0, 0.025, 0],
      material: "body",
      color: baseHex,
    },
    // 四角立柱
    { shape: "box", size: [0.07, 0.64, 0.07], offset: [-0.33, 0.34, -0.33], material: "body", color: postHex },
    { shape: "box", size: [0.07, 0.64, 0.07], offset: [0.33, 0.34, -0.33], material: "body", color: postHex },
    { shape: "box", size: [0.07, 0.64, 0.07], offset: [-0.33, 0.34, 0.33], material: "body", color: postHex },
    { shape: "box", size: [0.07, 0.64, 0.07], offset: [0.33, 0.34, 0.33], material: "body", color: postHex },
    // 中层横梁
    { shape: "box", size: [0.72, 0.06, 0.06], offset: [0, 0.34, -0.33], material: "body", color: beamHex },
    { shape: "box", size: [0.72, 0.06, 0.06], offset: [0, 0.34, 0.33], material: "body", color: beamHex },
    { shape: "box", size: [0.06, 0.06, 0.72], offset: [-0.33, 0.34, 0], material: "body", color: beamHex },
    { shape: "box", size: [0.06, 0.06, 0.72], offset: [0.33, 0.34, 0], material: "body", color: beamHex },
    // 顶层横梁
    { shape: "box", size: [0.72, 0.06, 0.06], offset: [0, 0.63, -0.33], material: "body", color: beamHex },
    { shape: "box", size: [0.72, 0.06, 0.06], offset: [0, 0.63, 0.33], material: "body", color: beamHex },
    { shape: "box", size: [0.06, 0.06, 0.72], offset: [-0.33, 0.63, 0], material: "body", color: beamHex },
    { shape: "box", size: [0.06, 0.06, 0.72], offset: [0.33, 0.63, 0], material: "body", color: beamHex },
  ];

  const merged = mergeGeometries(parts.map((part) => createPartGeometry(part)));
  if (!merged) {
    const fallback = new BoxGeometry(0.75, 0.5, 0.75);
    fallback.translate(0, 0.25, 0);
    return fallback;
  }
  return merged;
}

/**
 * 生成单格道路实例化几何体（1×0.06×1，底面贴合 y=0），用于 16 切片图集单 InstancedMesh 合批
 */
export function createRoadSliceGeometry(): BufferGeometry {
  const geometry = new BoxGeometry(1.0, 0.06, 1.0);
  geometry.translate(0, 0.03, 0);
  geometry.computeBoundingSphere();
  return geometry;
}

/**
 * 生成 4×4 共 16 张道路切片图集（对应 road_mask 0..15：N=1, E=2, S=4, W=8）
 * 单张纹理 + 单 InstancedMesh，保证 1 格与 100 格道路永远只占 1 DrawCall
 */
export function createRoadAtlasTexture(): CanvasTexture | null {
  if (typeof document === "undefined") {
    return null;
  }

  const cellPx = 128;
  const gridDim = 4;
  const canvas = document.createElement("canvas");
  canvas.width = cellPx * gridDim;
  canvas.height = cellPx * gridDim;
  const ctx = canvas.getContext("2d");
  if (!ctx) {
    return null;
  }

  const curbBg = "#9aa5b1";
  const curbBorder = "#7b8794";
  const asphalt = "#475569";
  const asphaltInner = "#3f4c5e";
  const laneDash = "#e2e8f0";

  // 路面主干宽度占每格中间 68%，四角保留人行道/路缘石以清晰呈现 16 种连通形态
  const margin = Math.round(cellPx * 0.16);
  const roadSpan = cellPx - margin * 2;
  const center = cellPx / 2;

  for (let mask = 0; mask < 16; mask += 1) {
    const col = mask % gridDim;
    const row = Math.floor(mask / gridDim);
    const ox = col * cellPx;
    const oy = row * cellPx;

    const hasN = (mask & ROAD_MASK_N) !== 0;
    const hasE = (mask & ROAD_MASK_E) !== 0;
    const hasS = (mask & ROAD_MASK_S) !== 0;
    const hasW = (mask & ROAD_MASK_W) !== 0;
    const degree = (hasN ? 1 : 0) + (hasE ? 1 : 0) + (hasS ? 1 : 0) + (hasW ? 1 : 0);

    // 1. 路缘人行道底色
    ctx.fillStyle = curbBg;
    ctx.fillRect(ox, oy, cellPx, cellPx);

    // 2. 中心核心路面与四个方向的连接臂
    ctx.fillStyle = asphalt;
    ctx.fillRect(ox + margin, oy + margin, roadSpan, roadSpan);
    if (hasN) {
      ctx.fillRect(ox + margin, oy, roadSpan, margin + 2);
    }
    if (hasS) {
      ctx.fillRect(ox + margin, oy + cellPx - margin - 2, roadSpan, margin + 2);
    }
    if (hasW) {
      ctx.fillRect(ox, oy + margin, margin + 2, roadSpan);
    }
    if (hasE) {
      ctx.fillRect(ox + cellPx - margin - 2, oy + margin, margin + 2, roadSpan);
    }

    // 3. 路缘内描边（无连接臂的一侧画深色路缘边线）
    ctx.fillStyle = curbBorder;
    const edgeThick = 4;
    if (!hasN) {
      ctx.fillRect(ox + margin, oy + margin, roadSpan, edgeThick);
    }
    if (!hasS) {
      ctx.fillRect(ox + margin, oy + cellPx - margin - edgeThick, roadSpan, edgeThick);
    }
    if (!hasW) {
      ctx.fillRect(ox + margin, oy + margin, edgeThick, roadSpan);
    }
    if (!hasE) {
      ctx.fillRect(ox + cellPx - margin - edgeThick, oy + margin, edgeThick, roadSpan);
    }

    // 4. 路口内区微微加深，增强十字/丁字/拐角视觉辨识
    if (degree >= 3) {
      ctx.fillStyle = asphaltInner;
      ctx.fillRect(ox + margin + 6, oy + margin + 6, roadSpan - 12, roadSpan - 12);
    }

    // 5. 白色道路中线与路口标线
    ctx.fillStyle = laneDash;
    const lineW = 6;
    const halfW = lineW / 2;
    if (degree === 0) {
      // 孤立单格道路：中心方形标线
      ctx.fillRect(ox + center - 8, oy + center - 8, 16, 16);
    } else {
      if (hasN) {
        ctx.fillRect(ox + center - halfW, oy + 6, lineW, center - 16);
      }
      if (hasS) {
        ctx.fillRect(ox + center - halfW, oy + center + 10, lineW, center - 16);
      }
      if (hasW) {
        ctx.fillRect(ox + 6, oy + center - halfW, center - 16, lineW);
      }
      if (hasE) {
        ctx.fillRect(ox + center + 10, oy + center - halfW, center - 16, lineW);
      }
      if (degree === 2) {
        // 直线或 L 型拐角在中心连通标线
        ctx.fillRect(ox + center - halfW, oy + center - halfW, lineW, lineW);
      }
    }
  }

  const texture = new CanvasTexture(canvas);
  texture.colorSpace = SRGBColorSpace;
  texture.generateMipmaps = false;
  texture.minFilter = LinearFilter;
  texture.magFilter = LinearFilter;
  texture.needsUpdate = true;
  return texture;
}

/**
 * 创建绑定 16 切片图集与每实例 UV 偏移属性（aSliceUv）的 Lambert 材质
 * 仅在顶面采样对应切片，侧面固定采样路缘石色区，零额外 DrawCall
 */
export function createRoadAtlasMaterial(atlas: CanvasTexture | null): MeshLambertMaterial {
  const material = new MeshLambertMaterial({
    color: atlas ? 0xffffff : resolvePaletteColor("road_asphalt"),
    map: atlas ?? undefined,
  });

  if (atlas) {
    material.customProgramCacheKey = () => "gecheng-road-atlas-lambert-v1";
    material.onBeforeCompile = (shader) => {
      shader.vertexShader = shader.vertexShader
        .replace(
          "#include <common>",
          `#include <common>
attribute vec2 aSliceUv;`,
        )
        .replace(
          "#include <uv_vertex>",
          `#include <uv_vertex>
#ifdef USE_MAP
  float roadTopMask = step(0.5, normal.y);
  vec2 roadLocalUv = mix(vec2(0.06, 0.06), clamp(vMapUv, vec2(0.015), vec2(0.985)), roadTopMask);
  vMapUv = aSliceUv + roadLocalUv * 0.25;
#endif`,
        );
    };
  }

  return material;
}
