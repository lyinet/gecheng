import { Group, type Scene } from "three";
import { Line2 } from "three/addons/lines/Line2.js";
import { LineGeometry } from "three/addons/lines/LineGeometry.js";
import { LineMaterial } from "three/addons/lines/LineMaterial.js";
import type { AdvisorHighlight } from "@gecheng/shared-protocol";
import { ADVISOR_HIGHLIGHT_COLORS, SCENE_COLORS } from "./palette";

/** 沿地表外边界画空心框。两道线共用几何，线宽按屏幕像素保持，缩小时仍可辨认。 */
export function addAdvisorHighlight(scene: Scene, { x, y, width, height, kind }: AdvisorHighlight) {
  const right = x + width;
  const bottom = y + height;
  const geometry = new LineGeometry();
  geometry.setPositions([
    x, 0, y,
    right, 0, y,
    right, 0, bottom,
    x, 0, bottom,
    x, 0, y,
  ]);

  // 进入透明队列，在热力图、预览和告警图标之后绘制，已占地块的建筑也不会挡住框。
  const layer = new Group();
  layer.renderOrder = 2;
  const style = { transparent: true, depthTest: false, depthWrite: false, toneMapped: false };
  const outline = new LineMaterial({ ...style, color: SCENE_COLORS.advisorOutline, linewidth: 5 });
  const stroke = new LineMaterial({ ...style, color: ADVISOR_HIGHLIGHT_COLORS[kind], linewidth: 3 });
  const frame = new Line2(geometry, stroke);
  frame.renderOrder = 1;
  layer.add(new Line2(geometry, outline), frame);
  scene.add(layer);

  return () => {
    scene.remove(layer);
    geometry.dispose();
    outline.dispose();
    stroke.dispose();
  };
}
