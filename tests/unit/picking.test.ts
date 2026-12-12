import { describe, expect, it } from "vitest";
import * as THREE from "three";
import { CityViewport } from "@gecheng/renderer";

/**
 * 拾取换算用例（产品验收 0.0.0.1 第 3 条的 vitest 证据，tech §8.5）。
 *
 * CityViewport 构造时会创建 WebGLRenderer，Node 环境没有 WebGL；
 * 这里只实例化原型并注入 screenToTile 实际用到的四个内部字段，
 * 走的仍是生产代码的「相机射线 × y = 0 平面求交」实现，而不是复制公式。
 */
interface ViewportInternals {
  renderer: { domElement: { getBoundingClientRect: () => DOMRect } };
  camera: THREE.OrthographicCamera;
  raycaster: THREE.Raycaster;
  groundPlane: THREE.Plane;
}

function makeViewport(width = 800, height = 600) {
  const viewport = Object.create(CityViewport.prototype) as CityViewport;
  const frustumSize = 44;
  const aspect = width / height;
  const camera = new THREE.OrthographicCamera(
    (-frustumSize * aspect) / 2,
    (frustumSize * aspect) / 2,
    frustumSize / 2,
    -frustumSize / 2,
    0.1,
    500,
  );
  camera.position.set(32 + 40, 42, 32 + 40);
  camera.lookAt(new THREE.Vector3(32, 0, 32));
  camera.updateProjectionMatrix();
  camera.updateMatrixWorld(true);

  const rect = {
    left: 0,
    top: 0,
    width,
    height,
    right: width,
    bottom: height,
    x: 0,
    y: 0,
    toJSON: () => ({}),
  } as DOMRect;

  Object.assign(viewport as unknown as ViewportInternals, {
    renderer: { domElement: { getBoundingClientRect: () => rect } },
    camera,
    raycaster: new THREE.Raycaster(),
    groundPlane: new THREE.Plane(new THREE.Vector3(0, 1, 0), 0),
  });
  return viewport;
}

describe("CityViewport.screenToTile：相机射线与 y = 0 平面求交", () => {
  it("画布中心命中地图中心附近（相机 target = 32,0,32）", () => {
    const viewport = makeViewport();
    const tile = viewport.screenToTile(400, 300);
    expect(tile).not.toBeNull();
    expect(Math.abs((tile?.x ?? -1) - 32)).toBeLessThanOrEqual(1);
    expect(Math.abs((tile?.y ?? -1) - 32)).toBeLessThanOrEqual(1);
  });

  it("不同屏幕点换算为不同地块，且都在 0..63 内", () => {
    const viewport = makeViewport();
    const left = viewport.screenToTile(300, 300);
    const right = viewport.screenToTile(500, 300);
    const up = viewport.screenToTile(400, 200);
    for (const tile of [left, right, up]) {
      expect(tile).not.toBeNull();
      expect(tile?.x).toBeGreaterThanOrEqual(0);
      expect(tile?.x).toBeLessThan(64);
      expect(tile?.y).toBeGreaterThanOrEqual(0);
      expect(tile?.y).toBeLessThan(64);
    }
    expect(left?.x).not.toBe(right?.x);
    expect(up?.y).not.toBe(viewport.screenToTile(400, 400)?.y);
  });

  it("交点落在地图外时返回 null", () => {
    const viewport = makeViewport();
    expect(viewport.screenToTile(10000, 6000)).toBeNull();
  });

  it("画布尺寸为 0 时返回 null（不抛异常）", () => {
    const viewport = makeViewport(0, 0);
    expect(viewport.screenToTile(0, 0)).toBeNull();
  });
});