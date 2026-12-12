/**
 * 程序化建筑与道路视觉描述类型（精确对齐 tech-architecture §8.1 与 packages/game-data/buildings.json）
 * 仅用于前端渲染消费，不参与 sim-core 模拟计算与 gameDataHash。
 */
export interface VisualLevelSpec {
  level: number;
  floors: number;
  window_density: number;
}

export interface VisualPartSpec {
  shape: string;
  size: [number, number, number];
  offset: [number, number, number];
  material: string;
  color: string;
}

export interface ProceduralVisualSpec {
  footprint: [number, number];
  color: string;
  levels: VisualLevelSpec[];
  parts: VisualPartSpec[];
}

export interface BuildingGameDataEntry {
  def_id: string;
  name: string;
  category: string;
  footprint: [number, number];
  cost_cents: number;
  monthly_upkeep_cents: number;
  power_delta: number;
  water_delta: number;
  conducts_power: boolean;
  conducts_water: boolean;
  residents: number;
  jobs: number;
  pollution_intensity: number;
  pollution_radius: number;
  park_intensity: number;
  park_radius: number;
  extra_monthly_tax_cents: number;
  displaced_jobs: number;
  city_owned: boolean;
  unlock: string;
  since: string;
  visualSpec: ProceduralVisualSpec;
}

export interface BuildingsGameDataFile {
  schema_version: number;
  zone_cost_cents: number;
  buildings: BuildingGameDataEntry[];
}
