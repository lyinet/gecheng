import { OrthographicCamera, Vector3 } from "three";
import { MAP_HEIGHT, MAP_WIDTH, TILE_COUNT, type TileCoord } from "@gecheng/shared-protocol";

/** 渲染器交互模式：检查模式（左键拖拽平移）或建造模式（左键放置，右/中键拖拽平移） */
export type ViewportInteractionMode = "inspect" | "build";

export interface CameraControllerOptions {
  camera: OrthographicCamera;
  domElement: HTMLElement;
  /** ?e2e=1 时为 true：关闭相机缓动改为瞬时响应（D-T-44） */
  instantTransitions?: boolean;
  /** 获取当前交互模式 */
  getMode: () => ViewportInteractionMode;
  /** 鼠标点击地块（非拖拽，向后兼容）回调 */
  onPrimaryClick?: (clientX: number, clientY: number) => void;
  /** 建造模式下左键按下开始拖拽 */
  onBuildDragStart?: (clientX: number, clientY: number) => void;
  /** 建造模式下左键拖拽移动 */
  onBuildDragMove?: (clientX: number, clientY: number) => void;
  /** 建造模式下左键松开结束拖拽（含单格点击） */
  onBuildDragEnd?: (clientX: number, clientY: number) => void;
  /** 建造模式下拖拽被右键或外部中断作废 */
  onBuildDragCancel?: () => void;
  /** 右键单击取消施工（未拖拽移动）回调（tech-architecture §8.4） */
  onSecondaryCancel?: () => void;
  /** 相机发生变化时回调（便于实时同步悬停格） */
  onCameraChange?: () => void;
}

const DEFAULT_TARGET_X = MAP_WIDTH / 2;
const DEFAULT_TARGET_Z = MAP_HEIGHT / 2;
const DEFAULT_FRUSTUM_SIZE = 44;
const MIN_FRUSTUM_SIZE = 12;
const MAX_FRUSTUM_SIZE = 76;
const TARGET_MARGIN = 6;
const DRAG_THRESHOLD_PX = 5;
const KEY_PAN_SPEED_FACTOR = 0.85; // 每秒平移量与当前视野高度的比例
const ZOOM_STEP_RATIO = 0.0014;

/**
 * 固定等距斜角正交相机控制器（tech-architecture §8、§8.4；G3 暂不绑定 Q/E 旋转）
 */
export class IsometricCameraController {
  private readonly camera: OrthographicCamera;
  private readonly domElement: HTMLElement;
  private readonly getMode: () => ViewportInteractionMode;
  private readonly onPrimaryClick?: (clientX: number, clientY: number) => void;
  private readonly onBuildDragStart?: (clientX: number, clientY: number) => void;
  private readonly onBuildDragMove?: (clientX: number, clientY: number) => void;
  private readonly onBuildDragEnd?: (clientX: number, clientY: number) => void;
  private readonly onBuildDragCancel?: () => void;
  private readonly onSecondaryCancel?: () => void;
  private readonly onCameraChange?: () => void;
  private instantTransitions: boolean;

  private readonly cameraOffset = new Vector3(40, 42, 40);
  private readonly currentTarget = new Vector3(DEFAULT_TARGET_X, 0, DEFAULT_TARGET_Z);
  private readonly desiredTarget = new Vector3(DEFAULT_TARGET_X, 0, DEFAULT_TARGET_Z);
  private currentFrustum = DEFAULT_FRUSTUM_SIZE;
  private desiredFrustum = DEFAULT_FRUSTUM_SIZE;
  private aspect = 1;

  // 地平面上的屏幕右方向与屏幕前（上）方向单位向量，用于等距平移对齐
  private readonly groundRight = new Vector3();
  private readonly groundForward = new Vector3();
  private readonly tempVec = new Vector3();

  // 按键状态（支持 WASD 与方向键）
  private readonly pressedKeys = new Set<string>();

  // 指针拖拽状态（相机平移）
  private pointerState: {
    active: boolean;
    pointerId: number;
    button: number;
    startX: number;
    startY: number;
    lastX: number;
    lastY: number;
    dragged: boolean;
    canPan: boolean;
  } = {
    active: false,
    pointerId: -1,
    button: -1,
    startX: 0,
    startY: 0,
    lastX: 0,
    lastY: 0,
    dragged: false,
    canPan: false,
  };

  // 建造/推土机左键拖拽会话状态（独立于相机平移，支持拖拽中按右键立即作废）
  private buildDragState: {
    active: boolean;
    pointerId: number;
  } = {
    active: false,
    pointerId: -1,
  };

  constructor(options: CameraControllerOptions) {
    this.camera = options.camera;
    this.domElement = options.domElement;
    this.instantTransitions = Boolean(options.instantTransitions);
    this.getMode = options.getMode;
    this.onPrimaryClick = options.onPrimaryClick;
    this.onBuildDragStart = options.onBuildDragStart;
    this.onBuildDragMove = options.onBuildDragMove;
    this.onBuildDragEnd = options.onBuildDragEnd;
    this.onBuildDragCancel = options.onBuildDragCancel;
    this.onSecondaryCancel = options.onSecondaryCancel;
    this.onCameraChange = options.onCameraChange;

    this.computeGroundAxes();
    this.syncViewportSize();
    this.applyCameraTransform();

    this.domElement.addEventListener("pointerdown", this.handlePointerDown);
    this.domElement.addEventListener("mousedown", this.handleMouseDown);
    window.addEventListener("pointermove", this.handlePointerMove);
    window.addEventListener("pointerup", this.handlePointerUp);
    window.addEventListener("pointercancel", this.handlePointerUp);
    this.domElement.addEventListener("wheel", this.handleWheel, { passive: false });
    this.domElement.addEventListener("contextmenu", this.handleContextMenu);
    window.addEventListener("keydown", this.handleKeyDown);
    window.addEventListener("keyup", this.handleKeyUp);
    window.addEventListener("blur", this.handleWindowBlur);
  }

  public setInstantTransitions(instant: boolean): void {
    this.instantTransitions = instant;
  }

  /** 同步画布容器宽高比并刷新正交投影矩阵 */
  public syncViewportSize(): void {
    const width = Math.max(this.domElement.clientWidth, 1);
    const height = Math.max(this.domElement.clientHeight, 1);
    this.aspect = width / height;
    this.updateProjection();
  }

  /** 视角回正至地图中心与默认缩放（H / Home） */
  public resetView(): void {
    this.desiredFrustum = DEFAULT_FRUSTUM_SIZE;
    this.moveTarget(DEFAULT_TARGET_X, DEFAULT_TARGET_Z);
  }

  /** 保留当前缩放，将目标地块的地面中心移到画布中心。 */
  public focusTile(tileIndex: number): void {
    if (!Number.isInteger(tileIndex) || tileIndex < 0 || tileIndex >= TILE_COUNT) return;
    this.moveTarget(tileIndex % MAP_WIDTH + 0.5, Math.floor(tileIndex / MAP_WIDTH) + 0.5);
  }

  /** 按地块外边界取区域中心，偶数格的中心落在格线或交点上。 */
  public focusArea({ x, y, width, height }: TileCoord & { width: number; height: number }): boolean {
    if (
      !Number.isInteger(x) || !Number.isInteger(y) ||
      !Number.isInteger(width) || !Number.isInteger(height) ||
      x < 0 || y < 0 || width < 1 || height < 1 ||
      x + width > MAP_WIDTH || y + height > MAP_HEIGHT
    ) return false;

    this.moveTarget(x + width / 2, y + height / 2);
    return true;
  }

  private moveTarget(x: number, z: number): void {
    this.desiredTarget.set(x, 0, z);
    this.clampTarget(this.desiredTarget);
    if (this.instantTransitions) {
      this.currentTarget.copy(this.desiredTarget);
      this.currentFrustum = this.desiredFrustum;
      this.applyCameraTransform();
      this.onCameraChange?.();
    }
  }

  /** 每帧推进键盘平移与阻尼插值 */
  public update(dtSeconds: number): boolean {
    const clampedDt = Math.min(Math.max(dtSeconds, 0.001), 0.1);
    let moved = false;

    const panInputX =
      (this.pressedKeys.has("KeyD") || this.pressedKeys.has("ArrowRight") ? 1 : 0) -
      (this.pressedKeys.has("KeyA") || this.pressedKeys.has("ArrowLeft") ? 1 : 0);
    const panInputY =
      (this.pressedKeys.has("KeyW") || this.pressedKeys.has("ArrowUp") ? 1 : 0) -
      (this.pressedKeys.has("KeyS") || this.pressedKeys.has("ArrowDown") ? 1 : 0);

    if (panInputX !== 0 || panInputY !== 0) {
      const len = Math.hypot(panInputX, panInputY);
      const nx = panInputX / len;
      const ny = panInputY / len;
      const distance = this.currentFrustum * KEY_PAN_SPEED_FACTOR * clampedDt;

      this.desiredTarget.addScaledVector(this.groundRight, nx * distance);
      this.desiredTarget.addScaledVector(this.groundForward, ny * distance);
      this.clampTarget(this.desiredTarget);

      if (this.instantTransitions) {
        this.currentTarget.copy(this.desiredTarget);
      }
      moved = true;
    }

    const targetDiffSq = this.currentTarget.distanceToSquared(this.desiredTarget);
    const frustumDiff = Math.abs(this.currentFrustum - this.desiredFrustum);

    if (targetDiffSq > 1e-6 || frustumDiff > 1e-4) {
      if (this.instantTransitions) {
        this.currentTarget.copy(this.desiredTarget);
        this.currentFrustum = this.desiredFrustum;
      } else {
        const lerpAlpha = 1 - Math.exp(-16 * clampedDt);
        this.currentTarget.lerp(this.desiredTarget, lerpAlpha);
        this.currentFrustum += (this.desiredFrustum - this.currentFrustum) * lerpAlpha;
        if (this.currentTarget.distanceToSquared(this.desiredTarget) <= 1e-6) {
          this.currentTarget.copy(this.desiredTarget);
        }
        if (Math.abs(this.currentFrustum - this.desiredFrustum) <= 1e-4) {
          this.currentFrustum = this.desiredFrustum;
        }
      }
      this.applyCameraTransform();
      moved = true;
    } else if (moved) {
      this.applyCameraTransform();
    }

    if (moved) {
      this.onCameraChange?.();
    }
    return moved;
  }

  public isDragging(): boolean {
    return (this.pointerState.active && this.pointerState.dragged) || this.buildDragState.active;
  }

  public isBuildDragging(): boolean {
    return this.buildDragState.active;
  }

  /** 取消正在进行的左键建造拖拽（供 Esc 等外部快捷键调用），随后松开左键不再派发指令 */
  public cancelActiveBuildDrag(): boolean {
    if (!this.buildDragState.active) {
      return false;
    }
    const pointerId = this.buildDragState.pointerId;
    this.buildDragState.active = false;
    this.buildDragState.pointerId = -1;
    this.releaseCaptureSafe(pointerId);
    return true;
  }

  public dispose(): void {
    this.domElement.removeEventListener("pointerdown", this.handlePointerDown);
    this.domElement.removeEventListener("mousedown", this.handleMouseDown);
    window.removeEventListener("pointermove", this.handlePointerMove);
    window.removeEventListener("pointerup", this.handlePointerUp);
    window.removeEventListener("pointercancel", this.handlePointerUp);
    this.domElement.removeEventListener("wheel", this.handleWheel);
    this.domElement.removeEventListener("contextmenu", this.handleContextMenu);
    window.removeEventListener("keydown", this.handleKeyDown);
    window.removeEventListener("keyup", this.handleKeyUp);
    window.removeEventListener("blur", this.handleWindowBlur);
    this.pressedKeys.clear();
  }

  /** 根据固定等距偏移量预计算屏幕横纵轴在 y=0 地平面上的投影单位向量 */
  private computeGroundAxes(): void {
    // 视线水平分量指向 (-offset.x, 0, -offset.z)
    this.groundForward.set(-this.cameraOffset.x, 0, -this.cameraOffset.z).normalize();
    // 右手系：groundRight = groundForward × up(0,1,0)
    this.groundRight.crossVectors(this.groundForward, new Vector3(0, 1, 0)).normalize();
  }

  private clampTarget(target: Vector3): void {
    target.x = Math.min(Math.max(target.x, -TARGET_MARGIN), MAP_WIDTH + TARGET_MARGIN);
    target.y = 0;
    target.z = Math.min(Math.max(target.z, -TARGET_MARGIN), MAP_HEIGHT + TARGET_MARGIN);
  }

  private updateProjection(): void {
    const halfH = this.currentFrustum / 2;
    const halfW = halfH * this.aspect;
    this.camera.left = -halfW;
    this.camera.right = halfW;
    this.camera.top = halfH;
    this.camera.bottom = -halfH;
    this.camera.updateProjectionMatrix();
  }

  private applyCameraTransform(): void {
    this.camera.position.copy(this.currentTarget).add(this.cameraOffset);
    this.camera.lookAt(this.currentTarget);
    this.updateProjection();
    this.camera.updateMatrixWorld(true);
  }

  /** 将屏幕像素拖拽位移换算为地平面平移量 */
  private panByScreenDelta(deltaX: number, deltaY: number): void {
    const rect = this.domElement.getBoundingClientRect();
    if (rect.height <= 0) return;

    // 纵向按等距俯角补偿，保证鼠标拖拽与地表移动大致跟手
    const pitchSin = this.cameraOffset.y / this.cameraOffset.length();
    const unitsPerPixelY = this.currentFrustum / rect.height;
    const unitsPerPixelX = unitsPerPixelY;

    this.tempVec.set(0, 0, 0);
    this.tempVec.addScaledVector(this.groundRight, -deltaX * unitsPerPixelX);
    this.tempVec.addScaledVector(this.groundForward, (deltaY * unitsPerPixelY) / Math.max(pitchSin, 0.35));

    this.desiredTarget.add(this.tempVec);
    this.clampTarget(this.desiredTarget);
    if (this.instantTransitions) {
      this.currentTarget.copy(this.desiredTarget);
      this.applyCameraTransform();
      this.onCameraChange?.();
    }
  }

  private isEditableTarget(target: EventTarget | null): boolean {
    if (!(target instanceof HTMLElement)) return false;
    const tag = target.tagName;
    return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || target.isContentEditable;
  }

  private releaseCaptureSafe(pointerId: number): void {
    if (pointerId < 0 || typeof this.domElement.releasePointerCapture !== "function") {
      return;
    }
    try {
      if (this.domElement.hasPointerCapture(pointerId)) {
        this.domElement.releasePointerCapture(pointerId);
      }
    } catch {
      // 忽略释放异常
    }
  }

  private readonly handlePointerDown = (event: PointerEvent): void => {
    const mode = this.getMode();
    const isLeft = event.button === 0;
    const isMiddle = event.button === 1;
    const isRight = event.button === 2;

    if (!isLeft && !isMiddle && !isRight) {
      return;
    }

    // 建造拖拽进行中按下右键：立即作废本次拖拽并退回检查模式，不触发平移
    if (this.buildDragState.active && isRight) {
      event.preventDefault();
      this.cancelActiveBuildDrag();
      this.onBuildDragCancel?.();
      return;
    }

    // 建造模式左键：进入建造/推土机拖拽会话（单格点击也由 Start -> End 统一承载）
    if (mode === "build" && isLeft) {
      this.buildDragState = {
        active: true,
        pointerId: event.pointerId,
      };
      this.onBuildDragStart?.(event.clientX, event.clientY);
      return;
    }

    // 检查模式允许左/中/右键平移；建造模式允许中/右键平移
    const canPan = mode === "inspect" ? isLeft || isMiddle || isRight : isMiddle || isRight;

    this.pointerState = {
      active: true,
      pointerId: event.pointerId,
      button: event.button,
      startX: event.clientX,
      startY: event.clientY,
      lastX: event.clientX,
      lastY: event.clientY,
      dragged: false,
      canPan,
    };

    if (canPan && typeof this.domElement.setPointerCapture === "function") {
      try {
        this.domElement.setPointerCapture(event.pointerId);
      } catch {
        // 部分无头浏览器或合成鼠标事件不支持 pointer capture，静默降级
      }
    }
  };

  /**
   * 处理和弦按键（左键建造拖拽过程中按下右键）：
   * 按 W3C Pointer Events 规范，已有按键按住时按第二键不触发 pointerdown，而是触发 mousedown + pointermove。
   */
  private readonly handleMouseDown = (event: MouseEvent): void => {
    if (this.buildDragState.active && event.button === 2) {
      event.preventDefault();
      this.cancelActiveBuildDrag();
      this.onBuildDragCancel?.();
    }
  };

  private readonly handlePointerMove = (event: PointerEvent): void => {
    if (this.buildDragState.active) {
      // 兼容指针事件流中的右键和弦取消（button === 2 或 buttons 包含右键位 2）
      if (event.button === 2 || (event.buttons & 2) !== 0) {
        this.cancelActiveBuildDrag();
        this.onBuildDragCancel?.();
        return;
      }
      this.onBuildDragMove?.(event.clientX, event.clientY);
      return;
    }

    if (!this.pointerState.active) return;

    const totalDx = event.clientX - this.pointerState.startX;
    const totalDy = event.clientY - this.pointerState.startY;
    if (!this.pointerState.dragged && Math.hypot(totalDx, totalDy) >= DRAG_THRESHOLD_PX) {
      this.pointerState.dragged = true;
    }

    const stepDx = event.clientX - this.pointerState.lastX;
    const stepDy = event.clientY - this.pointerState.lastY;
    this.pointerState.lastX = event.clientX;
    this.pointerState.lastY = event.clientY;

    if (this.pointerState.canPan && this.pointerState.dragged) {
      this.panByScreenDelta(stepDx, stepDy);
    }
  };

  private readonly handlePointerUp = (event: PointerEvent): void => {
    if (this.buildDragState.active && (event.button === 0 || event.type === "pointercancel")) {
      const pointerId = this.buildDragState.pointerId;
      this.buildDragState.active = false;
      this.buildDragState.pointerId = -1;
      this.releaseCaptureSafe(pointerId);

      if (event.type === "pointercancel") {
        this.onBuildDragCancel?.();
        return;
      }

      if (this.onBuildDragEnd) {
        this.onBuildDragEnd(event.clientX, event.clientY);
      } else {
        this.onPrimaryClick?.(event.clientX, event.clientY);
      }
      return;
    }

    if (!this.pointerState.active) return;

    const { button, dragged, pointerId } = this.pointerState;
    this.pointerState.active = false;
    this.pointerState.dragged = false;
    this.releaseCaptureSafe(pointerId);

    if (event.type === "pointercancel") {
      return;
    }

    if (!dragged) {
      if (button === 0) {
        this.onPrimaryClick?.(event.clientX, event.clientY);
      } else if (button === 2 && this.getMode() === "build") {
        this.onSecondaryCancel?.();
      }
    }
  };

  private readonly handleWheel = (event: WheelEvent): void => {
    event.preventDefault();
    const scaleFactor = Math.exp(event.deltaY * ZOOM_STEP_RATIO);
    const nextFrustum = Math.min(
      Math.max(this.desiredFrustum * scaleFactor, MIN_FRUSTUM_SIZE),
      MAX_FRUSTUM_SIZE,
    );
    if (Math.abs(nextFrustum - this.desiredFrustum) < 1e-4) {
      return;
    }
    this.desiredFrustum = nextFrustum;
    if (this.instantTransitions) {
      this.currentFrustum = this.desiredFrustum;
      this.applyCameraTransform();
      this.onCameraChange?.();
    }
  };

  private readonly handleContextMenu = (event: MouseEvent): void => {
    event.preventDefault();
  };

  private readonly handleKeyDown = (event: KeyboardEvent): void => {
    if (this.isEditableTarget(event.target) || event.metaKey || event.ctrlKey || event.altKey) {
      return;
    }

    if (event.code === "KeyH" || event.code === "Home") {
      event.preventDefault();
      this.resetView();
      return;
    }

    if (
      event.code === "KeyW" ||
      event.code === "KeyA" ||
      event.code === "KeyS" ||
      event.code === "KeyD" ||
      event.code === "ArrowUp" ||
      event.code === "ArrowDown" ||
      event.code === "ArrowLeft" ||
      event.code === "ArrowRight"
    ) {
      this.pressedKeys.add(event.code);
    }
  };

  private readonly handleKeyUp = (event: KeyboardEvent): void => {
    this.pressedKeys.delete(event.code);
  };

  private readonly handleWindowBlur = (): void => {
    this.pressedKeys.clear();
    if (this.cancelActiveBuildDrag()) {
      this.onBuildDragCancel?.();
    }
  };
}
