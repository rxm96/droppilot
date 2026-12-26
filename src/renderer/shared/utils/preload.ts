type Loader = () => Promise<unknown>;

type IdleHost = {
  requestIdleCallback?: (task: () => void, options?: { timeout: number }) => number;
  cancelIdleCallback?: (handle: number) => void;
  setTimeout: (task: () => void, ms: number) => number;
  clearTimeout: (handle: number) => void;
};

/** Longest wait for a free moment, so a busy window still gets its turn. */
export const IDLE_TIMEOUT_MS = 2000;

/** Starts every loader. A failed one is left alone: the real use loads it again and reports. */
export function preloadAll(loaders: readonly Loader[]): void {
  for (const load of loaders) {
    void Promise.resolve()
      .then(load)
      .catch(() => undefined);
  }
}

/** Runs the task when the window has nothing else to do. Returns a cancel function. */
export function whenIdle(task: () => void, host: IdleHost = window): () => void {
  if (host.requestIdleCallback && host.cancelIdleCallback) {
    const handle = host.requestIdleCallback(task, { timeout: IDLE_TIMEOUT_MS });
    return () => host.cancelIdleCallback?.(handle);
  }
  const handle = host.setTimeout(task, 0);
  return () => host.clearTimeout(handle);
}
