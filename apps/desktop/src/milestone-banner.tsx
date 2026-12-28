import { formatPopulation, formatYuan } from "@gecheng/renderer";
import { POPULATION_MILESTONES } from "./milestones-ui";

export function MilestoneBanner({ mask, onClose }: { mask: number; onClose: () => void }) {
  const reached = POPULATION_MILESTONES.filter(({ bit }) => (mask & bit) !== 0);
  if (!reached.length) return null;
  return (
    <section className="milestone-banner" data-testid="milestone-banner" aria-label="人口里程碑">
      <div role="status" aria-live="polite">
        <strong>人口里程碑晋级</strong>
        {reached.map(({ id, population, reward, subsidyCents }) => (
          <p key={id} data-testid={`milestone-${id.toLowerCase()}`}>
            {id} · 人口 {formatPopulation(population)} · {reward} · <b>补贴 {formatYuan(subsidyCents)}</b>
          </p>
        ))}
      </div>
      <button type="button" data-testid="milestone-close" aria-label="关闭里程碑横幅" onClick={onClose}>×</button>
    </section>
  );
}
