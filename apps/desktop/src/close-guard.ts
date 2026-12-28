export interface ProgressPosition {
  cityEpoch: number;
  stateSeq: number;
}

export function progressPositionsEqual(left: ProgressPosition, right: ProgressPosition): boolean {
  return left.cityEpoch === right.cityEpoch && left.stateSeq === right.stateSeq;
}

export function hasUnsavedProgress(
  current: ProgressPosition | null,
  baseline: ProgressPosition | null,
): boolean {
  if (current === null || baseline === null) return false;
  // HTTP 增量帧可能在保存响应之后到达。相同城市中，落后于保存响应的本地帧
  // 仍然是已保存状态，只有当前序号超过基线才代表保存之后产生了新进度。
  if (current.cityEpoch < baseline.cityEpoch) return false;
  if (current.cityEpoch > baseline.cityEpoch) return true;
  return current.stateSeq > baseline.stateSeq;
}

export function shouldBlockClose(hasUnsaved: boolean): boolean {
  return hasUnsaved;
}

export interface BeforeUnloadLikeEvent {
  preventDefault: () => void;
  returnValue?: string;
}

export function handleBeforeUnload(event: BeforeUnloadLikeEvent, hasUnsaved: boolean): boolean {
  if (!shouldBlockClose(hasUnsaved)) return false;
  event.preventDefault();
  event.returnValue = "";
  return true;
}

export interface CloseGuardController {
  getCachedUnsavedProgress(): boolean;
  getCurrentPosition(): ProgressPosition | null;
  getBaselinePosition(): ProgressPosition | null;
  initialize(position: ProgressPosition): void;
  updateCurrent(position: ProgressPosition): void;
  setBaseline(position: ProgressPosition): void;
  subscribe(listener: () => void): () => void;
}

export function createCloseGuard(): CloseGuardController {
  let current: ProgressPosition | null = null;
  let baseline: ProgressPosition | null = null;
  let cachedUnsavedProgress = false;
  const listeners = new Set<() => void>();

  const notifyIfChanged = () => {
    const next = hasUnsavedProgress(current, baseline);
    if (next === cachedUnsavedProgress) return;
    cachedUnsavedProgress = next;
    for (const listener of listeners) listener();
  };

  return {
    getCachedUnsavedProgress: () => cachedUnsavedProgress,
    getCurrentPosition: () => current,
    getBaselinePosition: () => baseline,
    initialize: (position) => {
      current = { ...position };
      baseline = { ...position };
      notifyIfChanged();
    },
    updateCurrent: (position) => {
      current = { ...position };
      notifyIfChanged();
    },
    setBaseline: (position) => {
      baseline = { ...position };
      notifyIfChanged();
    },
    subscribe: (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
  };
}
