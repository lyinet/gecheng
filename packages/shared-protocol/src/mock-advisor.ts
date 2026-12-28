import type {
  AdvisorBudgetPatch,
  AdvisorDraftChange,
  AdvisorDraftField,
  AdvisorFinanceActions,
  AdvisorRuleHit,
  AdvisorTaxPatch,
  HudSnapshot,
} from "./generated";

/** 仅预置破产、连续亏损和健康三种场景。完整的 A01–A20 诊断由 Rust 内核负责。 */
export function mockAdvisorItems(hud: HudSnapshot): AdvisorRuleHit[] {
  const items: AdvisorRuleHit[] = [];
  function finances(rule_id: string, summary: string, target: number, taxes?: AdvisorTaxPatch) {
    const budget: AdvisorBudgetPatch = {};
    if (hud.budget_power !== target) budget.power = target;
    if (hud.budget_water !== target) budget.water = target;
    const actions: AdvisorFinanceActions = {};
    if (taxes && Object.keys(taxes).length) actions.taxes = taxes;
    if (Object.keys(budget).length) actions.budget = budget;
    const item: AdvisorRuleHit = {
      rule_id, summary, detail: `建议将水电拨款调至 ${target}%。`,
    };
    if (actions.taxes || actions.budget) {
      item.action = {
        label: actions.taxes ? (actions.budget ? "调整税率和拨款" : "调整税率") : "调整拨款",
        patch: { type: "AdjustFinances", ...actions },
      };
    }
    items.push(item);
  }

  if (hud.treasury_cents <= 0) {
    const taxes: AdvisorTaxPatch = {};
    if (hud.tax_r < 20) taxes.residential = Math.min(20, hud.tax_r + 2);
    if (hud.tax_c < 20) taxes.commercial = Math.min(20, hud.tax_c + 2);
    if (hud.tax_i < 20) taxes.industrial = Math.min(20, hud.tax_i + 2);
    finances("A01", "已破产，先止血", 70, taxes);
  }
  const previous = hud.monthly_records.at(-2);
  const last = hud.monthly_records.at(-1);
  if (previous && last && previous.net_cents < 0 && last.net_cents < 0 &&
      last.road_upkeep_cents > last.residential_tax_cents + last.commercial_tax_cents +
        last.industrial_tax_cents + last.ai_tax_cents) {
    finances("A02", "维护费过高", 80);
  }
  if (!items.length) {
    items.push({ rule_id: "A20", summary: "城市运转良好", detail: "可结合区划需求规划扩建。" });
  }
  return items;
}

export function mockDraftChanges(
  { taxes, budget }: AdvisorFinanceActions,
  hud: HudSnapshot,
): AdvisorDraftChange[] {
  const changes: AdvisorDraftChange[] = [];
  function add(field: AdvisorDraftField, after: number | undefined) {
    if (after !== undefined) changes.push({ field, before: hud[field], after });
  }
  add("tax_r", taxes?.residential);
  add("tax_c", taxes?.commercial);
  add("tax_i", taxes?.industrial);
  add("budget_power", budget?.power);
  add("budget_water", budget?.water);
  return changes;
}
