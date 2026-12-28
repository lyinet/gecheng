import {
  ENVIRONMENT_COLORS, buildingModelId, formatUnemploymentBp, powerOverlayStyle, waterOverlayStyle,
} from "@gecheng/renderer";
import {
  MAP_WIDTH, POWER_OVERLAY_NONE, POWER_OVERLAY_POWERED, POWER_OVERLAY_SOURCE, POWER_OVERLAY_UNPOWERED,
  WATER_OVERLAY_NONE, WATER_OVERLAY_SOURCE, WATER_OVERLAY_UNWATERED, WATER_OVERLAY_WATERED,
  type BuildingInspection, type HudSnapshot, type OverlayLayer,
} from "@gecheng/shared-protocol";
import { BUILDINGS_DATA, buildingName } from "./build-tools";

export function HappinessHud({ hud }: { hud: HudSnapshot | null }) {
  return (
    <div className="hud-item">
      <span className="hud-label">综合满意度</span>
      <span className="hud-value" data-testid="hud-happiness">
        {!hud ? "–" : hud.happiness_avg === null ? "暂无居民" : `${hud.happiness_avg} / 100`}
      </span>
    </div>
  );
}

const OVERLAYS = [
  { layer: "power", label: "电力", hint: "缺电为橙红，已供电为青绿，电源为金黄" },
  { layer: "water", label: "供水", hint: "容量不足为橙红，已供水为蓝色，源设施水塔为深蓝" },
  { layer: "pollution", label: "污染", hint: "颜色越深，污染越重" },
  { layer: "land_value", label: "地价", hint: "颜色越深，地价越高" },
] as const;

const UTILITY_LEGEND = {
  power: [
    [POWER_OVERLAY_NONE, "不在电网"], [POWER_OVERLAY_UNPOWERED, "容量不足"],
    [POWER_OVERLAY_POWERED, "足额供电"], [POWER_OVERLAY_SOURCE, "源设施"],
  ],
  water: [
    [WATER_OVERLAY_NONE, "不在管网"], [WATER_OVERLAY_UNWATERED, "容量不足"],
    [WATER_OVERLAY_WATERED, "足额供水"], [WATER_OVERLAY_SOURCE, "源设施"],
  ],
} as const;

function UtilityLegend({ layer }: { layer: keyof typeof UTILITY_LEGEND }) {
  const styleFor = layer === "power" ? powerOverlayStyle : waterOverlayStyle;
  return UTILITY_LEGEND[layer].map(([value, label]) => {
    const style = styleFor(value);
    // 零值在地图上不着色，图例用中性浅灰表示。
    const backgroundColor = style ? `#${style.color.toString(16).padStart(6, "0")}` : "#f1f2f4";
    return (
      <span className="overlay-legend-step" key={value}>
        <i aria-hidden="true" style={{ backgroundColor }} />
        <span>{value}</span> {label}
      </span>
    );
  });
}

export function OverlayControls({ active, onSelect }: {
  active: OverlayLayer | null;
  onSelect: (layer: OverlayLayer) => void;
}) {
  return (
    <nav className="overlay-controls" aria-label="地图图层">
      <div className="overlay-buttons" data-testid="overlay-strip">
        <span>图层</span>
        {OVERLAYS.map(({ layer, label, hint }) => (
          <button
            key={layer}
            type="button"
            className={`tool-button tool-button-${layer}`}
            data-testid={`toggle-${layer.replace("_", "-")}-overlay`}
            data-active={active === layer}
            aria-pressed={active === layer}
            aria-label={`${label}图层`}
            title={hint}
            onClick={(event) => {
              event.currentTarget.blur();
              onSelect(layer);
            }}
          >
            {label}
          </button>
        ))}
      </div>
      {active && (
        <div className="overlay-legend" data-testid="overlay-legend" data-layer={active} aria-live="polite">
          {active === "power" || active === "water" ? (
            <UtilityLegend layer={active} />
          ) : (
            <>
              <span>{active === "pollution" ? "污染轻" : "地价低"} 0</span>
              <span>50</span>
              <span>100 {active === "pollution" ? "污染重" : "地价高"}</span>
              <div style={{ background: `linear-gradient(to right, ${ENVIRONMENT_COLORS[active].join(", ")})` }} />
            </>
          )}
        </div>
      )}
    </nav>
  );
}

const SCORES = [
  ["tax", "税率"], ["utilities", "水电"], ["pollution", "污染"],
  ["employment", "就业"], ["park", "公园"], ["policy", "政策"],
] as const;

function supply(value: boolean | null, resource: "电" | "水") {
  if (value === null) return "未分配或不适用";
  return value ? `已供${resource}` : `缺${resource}`;
}

export function EmploymentDetails({ hud }: { hud: HudSnapshot }) {
  const { jobs_industrial_raw, displaced_jobs, effective_jobs, jobs_ai, unemployment_bp } = hud;
  const pressure = displaced_jobs > 0
    ? ` · ${unemployment_bp === 0 ? "仅" : ""}替代压力 ${displaced_jobs}`
    : "";
  return (
    <section className="inspector-employment" data-testid="inspector-employment" aria-label="全市就业">
      <h4>全市就业 · AI 岗位 {jobs_ai}</h4>
      <p title="原始为普通工业岗位，有效为全市有效岗位">
        原始 {jobs_industrial_raw} / 被替代 {displaced_jobs} / 有效 {effective_jobs}
      </p>
      <p>失业率 {formatUnemploymentBp(unemployment_bp)}{pressure}</p>
    </section>
  );
}

function buildingStatus(building: BuildingInspection, ai: boolean) {
  if (building.abandoned) return "已荒废";
  if (!ai) return "未荒废";
  if (building.powered === false || building.watered === false) return "已停运";
  if (building.powered === null || building.watered === null) return "等待水电分配";
  // 两种 AI 设施均有固定岗位，停滞时即使水电齐全，检查结果也会返回零岗位。
  return building.jobs > 0 ? "运行中" : "已停运";
}

export function BuildingDetails({ building, hud }: { building: BuildingInspection; hud?: HudSnapshot | null }) {
  const { anchor_index: anchor, def_id: defId, satisfaction } = building;
  const category = BUILDINGS_DATA.buildings.find((entry) => entry.def_id === defId)?.category;
  const residential = category === "residential";
  const business = category === "commercial" || category === "industrial";
  const ai = category === "ai";
  return (
    <section className="building-details" data-testid="building-inspector" aria-label="建筑详情">
      <div className="building-title">
        <strong>{buildingName(buildingModelId(defId, building.level))}</strong>
        <span data-idle={ai && !building.abandoned && building.jobs === 0} data-abandoned={building.abandoned}>
          {buildingStatus(building, ai)}
        </span>
      </div>
      <dl>
        <div><dt>建筑 ID</dt><dd>{building.building_id}</dd></div>
        <div><dt>锚点</dt><dd>({anchor % MAP_WIDTH}, {Math.floor(anchor / MAP_WIDTH)})</dd></div>
        <div><dt>等级</dt><dd>Lv{building.level}</dd></div>
        {(residential || building.resident_capacity > 0) && (
          <div><dt>居民</dt><dd>{building.residents} / {building.resident_capacity}</dd></div>
        )}
        {(business || ai || building.job_capacity > 0) && (
          <div><dt>岗位</dt><dd>{building.jobs} / {building.job_capacity}</dd></div>
        )}
        <div><dt>供电</dt><dd>{supply(building.powered, "电")}</dd></div>
        <div><dt>供水</dt><dd>{supply(building.watered, "水")}</dd></div>
        <div><dt>地价</dt><dd>{building.land_value}</dd></div>
        <div><dt>污染</dt><dd>{building.pollution}</dd></div>
      </dl>
      {satisfaction ? (
        <>
          <h3>{business ? "经营适宜度" : "满意度"} · 总分 {satisfaction.total} / 100</h3>
          <dl className="building-scores">
            {SCORES.map(([key, label]) => {
              const value = satisfaction[key];
              return (
                <div key={key}>
                  <dt>{label}</dt>
                  <dd data-sign={Math.sign(value)}>{value > 0 ? "+" : ""}{value}</dd>
                </div>
              );
            })}
          </dl>
          <p>连续达标 {building.good_days} 天 · 不良 {building.bad_days} 天 · 恢复 {building.recover_days} 天</p>
        </>
      ) : !ai && (
        <p>{residential || business ? "暂无满意度数据" : "市政建筑不计算满意度"}</p>
      )}
      {hud && <EmploymentDetails hud={hud} />}
    </section>
  );
}
