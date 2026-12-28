import type { ConditionAlert, ConditionAlertKind } from "@gecheng/shared-protocol";

const ALERT_NAMES: Record<ConditionAlertKind, string> = {
  power_outage: "缺电",
  water_shortage: "缺水",
  fiscal_deficit: "财政赤字",
  residential_pollution: "住宅重污染",
  high_unemployment: "高失业",
  abandoned: "荒废",
};

interface AlertStripProps {
  alerts: readonly ConditionAlert[];
  onFocusTile: (index: number) => void;
  onOpenFinance: () => void;
}

export function AlertStrip({ alerts, onFocusTile, onOpenFinance }: AlertStripProps) {
  if (!alerts.length) return null;

  return (
    <ul className="alert-strip" data-testid="alert-strip" aria-label="城市预警">
      {alerts.map(({ kind, affected_count, target_index }) => {
        const name = ALERT_NAMES[kind];
        let status = `${affected_count} 栋`;
        let locate: (() => void) | undefined;
        if (kind === "fiscal_deficit") {
          status = "预警中";
          locate = onOpenFinance;
        } else if (kind === "high_unemployment") {
          status = "超过 18%";
        } else if (target_index != null) {
          locate = () => onFocusTile(target_index);
        }
        return (
          <li key={kind} data-testid={`alert-item-${kind}`}>
            <strong>{name}</strong>
            <span data-testid={`alert-count-${kind}`}>{status}</span>
            {locate && (
              <button
                type="button"
                data-testid={`alert-locate-${kind}`}
                title={kind === "fiscal_deficit" ? "打开财政抽屉" : `定位${name}建筑`}
                onClick={locate}
              >
                定位
              </button>
            )}
          </li>
        );
      })}
    </ul>
  );
}
