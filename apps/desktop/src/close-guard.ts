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
  return current !== null && baseline !== null && !progressPositionsEqual(current, baseline);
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
