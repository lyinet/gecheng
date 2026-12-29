import { expect, test } from "@playwright/test";
import { openApp } from "../support";

test("Mock 议会提案只能主动收起或表决，表决后顶栏立即替换政策", async ({ page }) => {
  await openApp(page, "&scenario=pending_proposal");
  const badge = page.getByTestId("council-badge");
  const card = page.getByTestId("council-card");
  const policy = page.getByTestId("hud-policy-happiness");
  await expect(badge).toBeVisible();
  await expect(card).toBeHidden();
  // 顶栏 overflow-x 会裁切下方元素，提示条必须实际绘制在顶栏下面。
  const notice = page.getByTestId("council-notice");
  await expect(notice).toBeVisible();
  await expect.poll(() => notice.evaluate((node) => {
    const rect = (node as HTMLElement).getBoundingClientRect();
    (node as HTMLElement).style.pointerEvents = "auto";
    const hit = document.elementFromPoint(rect.left + rect.width / 2, rect.top + rect.height / 2);
    (node as HTMLElement).style.pointerEvents = "";
    return hit === node && rect.top >= 48 && rect.left >= 0 && rect.right <= window.innerWidth;
  })).toBe(true);
  await expect(policy).toContainText("剩余 3 个月");

  await badge.click();
  await expect(card).toBeFocused();
  const box = await card.boundingBox();
  const viewport = page.viewportSize();
  expect(box).not.toBeNull();
  expect(viewport).not.toBeNull();
  expect(Math.abs(box!.x + box!.width / 2 - viewport!.width / 2)).toBeLessThanOrEqual(2);
  expect(Math.abs(box!.y + box!.height / 2 - viewport!.height / 2)).toBeLessThanOrEqual(2);
  await expect(card).toContainText("城市庆典");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Escape");
  await expect(card).toBeVisible();
  await page.mouse.click(4, 4);
  await expect(card).toBeVisible();
  // 模拟 Chromium 绕过 cancel 强制关闭原生对话框。
  await card.evaluate((node) => (node as HTMLDialogElement).close());
  await expect(card).toBeVisible();

  await page.getByTestId("council-defer").click();
  await expect(card).toBeHidden();
  await expect(badge).toBeFocused();
  await badge.click();
  await page.getByTestId("council-choose-b").click();
  await expect(card).toBeHidden();
  await expect(badge).toBeHidden();
  await expect(policy).toHaveCount(1);
  await expect(policy).toContainText(/[-−]2/);
  await expect(policy).toContainText("剩余 2 个月");
});
