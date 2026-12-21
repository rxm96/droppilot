/**
 * The activity history (`src-tauri/src/app/activity.rs`): what the autopilot did,
 * also while the window was closed. Rust keeps the last 50 entries on disk and
 * sends each new one; this store holds them for the panels. In demo mode it holds
 * sample entries (`demoEngine.ts`).
 */

import { useSyncExternalStore } from "react";

export const MAX_ACTIVITY = 50;

/** Entries carry raw fields; the UI writes the text. */
export type ActivityEntry = { id: number; at: number } & (
  | { kind: "drop-claimed"; title: string; game: string }
  | {
      kind: "auto-switch";
      reason: "priority" | "offline" | "recovery";
      from: string | null;
      to: string;
    }
  | { kind: "new-drops"; count: number; games: string[] }
  | { kind: "watch-error"; code: string | null; message: string }
);

/** Adds `incoming` to `list`: one entry per id, newest first, capped. */
export function mergeActivity(list: ActivityEntry[], incoming: ActivityEntry[]): ActivityEntry[] {
  const byId = new Map(list.map((e) => [e.id, e]));
  for (const e of incoming) byId.set(e.id, e);
  return [...byId.values()].sort((a, b) => b.id - a.id).slice(0, MAX_ACTIVITY);
}

let entries: ActivityEntry[] = [];
const listeners = new Set<() => void>();
let reload: () => void = () => {};

function set(next: ActivityEntry[]) {
  entries = next;
  for (const l of listeners) l();
}

type ActivityApi = {
  list: () => Promise<unknown>;
  onEntry: (handler: (entry: ActivityEntry) => void) => () => void;
};

/** Connects the store to Rust: listens first, then loads, so nothing is lost in between. */
export function startActivityFeed(api: ActivityApi): void {
  api.onEntry((entry) => set(mergeActivity(entries, [entry])));
  // Loads replace the list: after a sign-out Rust has cleared it.
  reload = () =>
    void api
      .list()
      .then((list) => set(Array.isArray(list) ? mergeActivity([], list as ActivityEntry[]) : []))
      .catch(() => {});
  reload();
}

/** Demo mode: shows the sample entries, without Rust. */
export function startLocalActivityFeed(sample: ActivityEntry[]): void {
  set(mergeActivity([], sample));
}

/** Loads the list again (sign-in, sign-out). */
export function reloadActivity(): void {
  reload();
}

const subscribe = (l: () => void) => {
  listeners.add(l);
  return () => {
    listeners.delete(l);
  };
};
const get = () => entries;

/** The history, newest first. */
export function useActivityFeed(): ActivityEntry[] {
  return useSyncExternalStore(subscribe, get, get);
}
