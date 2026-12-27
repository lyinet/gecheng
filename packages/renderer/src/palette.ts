import {
  POWER_OVERLAY_NONE,
  POWER_OVERLAY_POWERED,
  POWER_OVERLAY_SOURCE,
  POWER_OVERLAY_UNPOWERED,
  WATER_OVERLAY_NONE,
  WATER_OVERLAY_SOURCE,
  WATER_OVERLAY_UNWATERED,
  WATER_OVERLAY_WATERED,
} from "@gecheng/shared-protocol";

/**
 * 程序化几何渲染扁平色板（tech-architecture §8.1，T4）
 * 覆盖 packages/game-data/buildings.json 中全部 color 键，保持低饱和度城市沙盘观感。
 */
export const VISUAL_COLOR_PALETTE: Readonly<Record<string, number>> = {
  // 道路与市政基础设施
  road_asphalt: 0x3b4252,
  utility_steel: 0x7c8a9e,
  // 住宅 / 商业 / 工业三区
  res_warm: 0xe6b88a,
  com_blue: 0x6ea8dc,
  ind_amber: 0xd99b52,
  // 能源与给水设施
  power_charcoal: 0x4b5563,
  water_cyan: 0x38bdf8,
  // 公共与绿地
  park_green: 0x5fb878,
  park_canopy: 0x2f855a,
  // AI 特色建筑主体与指示条
  ai_slate: 0x334155,
  ai_cyan_glow: 0x22d3ee,
  ai_graphite: 0x27272a,
  ai_violet_glow: 0xa78bfa,
};

/** 场景环境、地形与交互反馈色值 */
export const SCENE_COLORS = {
  skyBackground: 0xdbeafe,
  hemiSky: 0xf4f9ff,
  hemiGround: 0x6b8f62,
  sunLight: 0xfff8e7,
  groundBaseTop: 0x86c77c,
  groundTileLight: "#89c97e",
  groundTileDark: "#7ec074",
  groundGridLine: "rgba(56, 102, 52, 0.24)",
  groundSideDirt: 0x6d7d69,
  roadFallback: 0x3b4252,
  hoverInspect: 0xfacc15,
  hoverValid: 0x22c55e,
  hoverInvalid: 0xef4444,
  ghostValid: 0x4ade80,
  ghostInvalid: 0xf87171,
  zoneResidential: 0x65c466,
  zoneCommercial: 0x60a5fa,
  zoneIndustrial: 0xf59e0b,
  scaffoldBase: 0xcbd5e1,
  scaffoldBeam: 0xd97706,
  scaffoldPost: 0x92400e,
  outageBadge: "#c62419",
  waterOutageBadge: "#0369a1",
} as const;

const POWER_STYLES: Readonly<Record<number, { color: number; opacity: number } | null>> = {
  [POWER_OVERLAY_NONE]: null,
  [POWER_OVERLAY_UNPOWERED]: { color: 0xff411c, opacity: 0.72 },
  [POWER_OVERLAY_POWERED]: { color: 0x00dcc2, opacity: 0.56 },
  [POWER_OVERLAY_SOURCE]: { color: 0xffd21a, opacity: 0.86 },
};

const WATER_STYLES: typeof POWER_STYLES = {
  [WATER_OVERLAY_NONE]: null,
  [WATER_OVERLAY_UNWATERED]: { color: 0xff411c, opacity: 0.72 },
  [WATER_OVERLAY_WATERED]: { color: 0x2196f3, opacity: 0.56 },
  [WATER_OVERLAY_SOURCE]: { color: 0x0d47a1, opacity: 0.86 },
};

export function waterOverlayStyle(value: number) {
  return WATER_STYLES[value] ?? null;
}

/** 编码是枚举，保留值和空格都不着色。 */
export function powerOverlayStyle(value: number) {
  return POWER_STYLES[value] ?? null;
}

/**
 * 解析颜色键为 24-bit Hex 数值；兼容直接传入 `#rrggbb` 或未知键回退。
 */
export function resolvePaletteColor(colorKey: string, fallback = 0x94a3b8): number {
  const mapped = VISUAL_COLOR_PALETTE[colorKey];
  if (mapped !== undefined) {
    return mapped;
  }
  if (/^#[0-9a-fA-F]{6}$/.test(colorKey)) {
    return Number.parseInt(colorKey.slice(1), 16);
  }
  return fallback;
}
