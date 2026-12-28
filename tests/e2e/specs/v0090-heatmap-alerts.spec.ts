import { expect, test, type APIRequestContext } from "@playwright/test";
import {
  TILE_FLAG_CONSTRUCTING,
  TILE_FLAG_NO_POWER,
  type FullSnapshot,
  type SimCommand,
  type StateFrame,
} from "../../../packages/shared-protocol/src/generated";
import { buildingTile, canvasCenter, emitFrame, openApp } from "../support";

const RUN_REAL = process.env.SIMCITY_BROWSER_HTTP === "1";
const HTTP_PORT = process.env.SIMCITY_HTTP_PORT ?? "8787";
const KERNEL_API = `http://127.0.0.1:${HTTP_PORT}/api`;

async function resetCity(request: APIRequestContext) {
  const response = await request.post(`${KERNEL_API}/sim_reset`, { data: {} });
  expect(response.ok(), "真内核服务未就绪").toBe(true);
}

test.beforeEach(async ({ page, request }) => {
  if (!RUN_REAL) return openApp(page);
  await resetCity(request);
  await page.goto("index.html?backend=http");
  await expect(page.getByTestId("game-canvas")).toBeVisible();
  await expect(page.getByTestId("hud-treasury")).toHaveText("¥50,000");
});

test.afterEach(async ({ request }) => {
  if (RUN_REAL) await resetCity(request);
});

const layers = [
  { layer: "power", labels: ["不在电网", "容量不足", "足额供电", "源设施"] },
  { layer: "water", labels: ["不在管网", "足额供水"] },
  { layer: "pollution", labels: ["污染轻"] },
  { layer: "land_value", labels: ["地价低"] },
] as const;

test("四张热力图互斥切换，图例与白模跟随选择，建造和检查仍可用", async ({ page, request }) => {
  const strip = page.getByTestId("overlay-strip");
  const legend = page.getByTestId("overlay-legend");
  const canvas = page.getByTestId("game-canvas");
  const toggle = (layer: string) => strip.getByTestId(`toggle-${layer.replace("_", "-")}-overlay`);

  await expect(strip).toBeVisible();
  for (const { layer } of layers) {
    await expect(toggle(layer)).toHaveAttribute("aria-pressed", "false");
  }
  await expect(legend).toHaveCount(0);
  await expect(canvas).toHaveAttribute("data-heatmap", "off");

  for (const { layer, labels } of layers) {
    await toggle(layer).click();
    await expect(toggle(layer)).toHaveAttribute("aria-pressed", "true");
    await expect(strip.getByRole("button", { pressed: true })).toHaveCount(1);
    await expect(canvas).toHaveAttribute("data-heatmap", "on");
    await expect(legend).toBeVisible();
    await expect(legend).toHaveAttribute("data-layer", layer);
    for (const label of labels) await expect(legend).toContainText(label);

    if (layer === "power") {
      await expect(page.getByTestId("tool-road")).toHaveAttribute("data-active", "true");
      await page.getByTestId("tool-inspect").click();
      await expect(page.getByTestId("tool-inspect")).toHaveAttribute("data-active", "true");
      await expect(toggle(layer)).toHaveAttribute("aria-pressed", "true");
      await expect(canvas).toHaveAttribute("data-heatmap", "on");
    }

    if (RUN_REAL) {
      const response = await request.post(`${KERNEL_API}/sim_get_overlay`, { data: { layer } });
      expect(response.ok()).toBe(true);
      expect(response.headers()["content-type"]).toContain("application/octet-stream");
      expect(await response.body()).toHaveLength(4108);
    }
  }

  await toggle("land_value").click();
  await expect(toggle("land_value")).toHaveAttribute("aria-pressed", "false");
  await expect(canvas).toHaveAttribute("data-heatmap", "off");
  await expect(legend).toHaveCount(0);
});

async function dispatch(request: APIRequestContext, command: SimCommand) {
  const response = await request.post(`${KERNEL_API}/sim_dispatch`, { data: { command } });
  expect(response.ok(), command.type).toBe(true);
  expect((await response.json()).result, command.type).toMatchObject({ ok: true, rejected_tiles: [] });
}

async function setSpeed(request: APIRequestContext, speed: "x4" | "paused"): Promise<StateFrame> {
  const response = await request.post(`${KERNEL_API}/sim_set_speed`, { data: { speed } });
  expect(response.ok()).toBe(true);
  return response.json();
}

async function snapshot(request: APIRequestContext): Promise<FullSnapshot> {
  const response = await request.get(`${KERNEL_API}/snapshot`);
  expect(response.ok()).toBe(true);
  return response.json();
}

async function cutPowerToIndustrialPair(request: APIRequestContext) {
  // 与 sim-core 的 industrial_pair 一致，等待两栋工厂实际落成。
  await dispatch(request, {
    type: "PlaceBuilding", def_id: "power_coal_s", anchor: { x: 0, y: 0 }, rotation: 0,
  });
  await dispatch(request, {
    type: "PlaceRoadPath", start: { x: 2, y: 1 }, end: { x: 14, y: 1 }, bend: "horizontal_first",
  });
  await dispatch(request, {
    type: "PlaceBuilding", def_id: "water_tower_s", anchor: { x: 14, y: 0 }, rotation: 0,
  });
  await dispatch(request, {
    type: "PlaceZoneRect", zone: "industrial", start: { x: 12, y: 0 }, end: { x: 13, y: 0 },
  });

  await setSpeed(request, "x4");
  await expect.poll(async () => {
    const { tiles } = await snapshot(request);
    return [12, 13].every((index) => {
      const tile = tiles[index];
      return tile?.occupancy === "building" && tile.is_anchor && tile.level >= 1
        && (tile.flags & TILE_FLAG_CONSTRUCTING) === 0;
    });
  }, { timeout: 45_000, intervals: [250, 500] }).toBe(true);
  const paused = await setSpeed(request, "paused");

  // 暂停时改拨款不会立即发布供给结果，等下一次 K3 后再暂停。
  await dispatch(request, { type: "SetBudget", power: 0, water: 100 });
  await setSpeed(request, "x4");
  await expect.poll(async () => {
    const { hud } = await snapshot(request);
    return hud.tick > paused.hud.tick && hud.power_outage;
  }).toBe(true);
  await setSpeed(request, "paused");
}

test("两栋缺电建筑合并为一条预警，定位到下标最小的锚点", async ({ page, request }) => {
  if (RUN_REAL) {
    test.setTimeout(90_000);
    await cutPowerToIndustrialPair(request);
  } else {
    await emitFrame(page, {
      powerOutage: true,
      tiles: [65, 12].map((index) => ({
        ...buildingTile(index, "res_lv1"), building_id: index + 1, flags: TILE_FLAG_NO_POWER,
      })),
    });
  }

  const strip = page.getByTestId("alert-strip");
  await expect(strip.getByRole("listitem")).toHaveCount(1);
  const outage = strip.getByTestId("alert-item-power_outage");
  await expect(outage).toHaveCount(1);
  await expect(outage.getByTestId("alert-count-power_outage")).toHaveText("2 栋");
  await outage.getByTestId("alert-locate-power_outage").click();
  await expect(page.getByTestId("tool-inspect")).toHaveAttribute("data-active", "true");

  const center = await canvasCenter(page);
  await page.mouse.move(center.x, center.y);
  await expect(page.locator(".hover-pill")).toHaveText(/^\(12, 0\)/);
  if (RUN_REAL) {
    await page.mouse.click(center.x, center.y);
    await expect(page.getByTestId("building-inspector")).toBeVisible();
  }
});
