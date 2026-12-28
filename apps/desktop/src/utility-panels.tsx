import { MAP_WIDTH, type HudSnapshot } from "@gecheng/shared-protocol";
import { powerHud, waterHud, type InspectionView } from "./power-ui";
import { BuildingDetails, EmploymentDetails } from "./environment-panels";

export function UtilityHud({ hud }: { hud: HudSnapshot | null }) {
  const power = powerHud(hud);
  const water = waterHud(hud);
  return (
    <>
      <div className="hud-item">
        <span className="hud-label">电力供给 / 需求</span>
        <span className="hud-value" data-testid="hud-power">{power.totals}</span>
      </div>
      <div className="hud-item">
        <span className="hud-label">供水供给 / 需求</span>
        <span className="hud-value" data-testid="hud-water">{water.totals}</span>
      </div>
      {(power.warning || water.warning) && (
        <div className="hud-item">
          {power.warning && (
            <span className="hud-outage" data-testid="hud-power-outage" role="status">{power.warning}</span>
          )}
          {water.warning && (
            <span className="hud-outage" data-testid="hud-water-outage" role="status">{water.warning}</span>
          )}
        </div>
      )}
    </>
  );
}

function NetworkDetails({ title, rows }: { title: string; rows: InspectionView["rows"] }) {
  if (!rows.length) return null;
  return (
    <section aria-label={title}>
      <h3>{title}</h3>
      <dl>
        {rows.map(([label, value]) => (
          <div key={label}>
            <dt>{label}</dt>
            <dd>{value}</dd>
          </div>
        ))}
      </dl>
    </section>
  );
}

export function TileInspectorPanel({ view, hud, onClose }: {
  view: InspectionView;
  hud?: HudSnapshot | null;
  onClose: () => void;
}) {
  const building = view.building;
  const networks = (
    <div className="inspector-networks">
      <NetworkDetails title="供电" rows={view.rows} />
      <NetworkDetails title="供水" rows={view.waterRows} />
    </div>
  );
  return (
    <aside
      className="power-inspector"
      data-testid="power-inspector"
      aria-label={building ? "建筑检查器" : "供电与供水检查器"}
    >
      <div className="inspector-heading">
        <strong>{building ? "建筑检查" : "地块检查"} · ({view.index % MAP_WIDTH}, {Math.floor(view.index / MAP_WIDTH)})</strong>
        <button type="button" data-testid="close-inspector" aria-label="关闭检查器" onClick={onClose}>×</button>
      </div>
      {building && <BuildingDetails building={building} hud={hud} />}
      {view.buildingError && <p role="status">{view.buildingError}</p>}
      {view.rows.length || view.waterRows.length ? (
        building ? <details><summary>供电与供水网络</summary>{networks}</details> : networks
      ) : !building && !view.buildingError && <p role="status">{view.message}</p>}
      {!building && hud && <EmploymentDetails hud={hud} />}
    </aside>
  );
}
