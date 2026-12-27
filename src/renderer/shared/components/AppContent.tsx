import type { ComponentProps, ReactNode } from "react";
import { Profiler, Suspense, lazy, useCallback, useEffect } from "react";
import { OverviewView } from "@renderer/features/overview";
import type { DebugSnapshot } from "@renderer/shared/hooks/app/useDebugSnapshot";
import type { View } from "@renderer/shared/types";
import { isPerfEnabled, recordRender } from "@renderer/shared/utils/perfStore";
import { preloadAll, whenIdle } from "@renderer/shared/utils/preload";

// Non-overview views are code-split. Importing each from its own feature entry
// (not the @renderer/features barrel, which would eagerly pull every view) keeps
// @dnd-kit (priorities), Radix (settings), the stats charts and the
// diagnostics-only DebugView out of the startup chunk. Overview is the default
// landing view, so it stays eager for an instant first paint.
const loadDebug = () => import("@renderer/features/debug");
const loadInventory = () => import("@renderer/features/inventory");
const loadPriority = () => import("@renderer/features/priority");
const loadSettings = () => import("@renderer/features/settings");
const loadStats = () => import("@renderer/features/stats");

const DebugView = lazy(() => loadDebug().then((m) => ({ default: m.DebugView })));
const InventoryView = lazy(() => loadInventory().then((m) => ({ default: m.InventoryView })));
const PriorityView = lazy(() => loadPriority().then((m) => ({ default: m.PriorityView })));
const SettingsView = lazy(() => loadSettings().then((m) => ({ default: m.SettingsView })));
const StatsView = lazy(() => loadStats().then((m) => ({ default: m.StatsView })));

/** The views every user can open; the debug view only counts when it is switched on. */
const EVERYDAY_VIEW_LOADERS = [loadInventory, loadPriority, loadStats, loadSettings];

type NavProps = {
  view: View;
  setView: (next: View) => void;
};

type AppContentProps = {
  navProps: NavProps;
  overviewProps: ComponentProps<typeof OverviewView>;
  statsProps: ComponentProps<typeof StatsView>;
  inventoryProps: ComponentProps<typeof InventoryView>;
  priorityProps: ComponentProps<typeof PriorityView>;
  settingsProps: ComponentProps<typeof SettingsView>;
  /** `null` while the debug view is closed. */
  debugSnapshot: DebugSnapshot | null;
  debugEnabled: boolean;
};

export function AppContent({
  navProps,
  overviewProps,
  statsProps,
  inventoryProps,
  priorityProps,
  settingsProps,
  debugSnapshot,
  debugEnabled,
}: AppContentProps) {
  const view = navProps.view;
  // Fetch the other views' chunks once the first screen is up, so the first
  // click on a view is as fast as every later one.
  useEffect(
    () =>
      whenIdle(() =>
        preloadAll(debugEnabled ? [...EVERYDAY_VIEW_LOADERS, loadDebug] : EVERYDAY_VIEW_LOADERS),
      ),
    [debugEnabled],
  );
  const renderWithPerf = useCallback(
    (id: string, node: ReactNode) => {
      if (!debugEnabled || !isPerfEnabled()) return node;
      return (
        <Profiler id={id} onRender={(_, __, actualDuration) => recordRender(id, actualDuration)}>
          {node}
        </Profiler>
      );
    },
    [debugEnabled],
  );

  return (
    <main className="px-8 py-7 max-w-[1640px] mx-auto">
      {/* View changes are transitions (useAppModel), so the view on screen stays until the
          next one is ready. The fallback is only the safety net for a chunk that is needed
          outside a transition; it holds the space. */}
      <Suspense fallback={<div aria-busy="true" className="min-h-[480px]" />}>
        {view === "overview" && renderWithPerf("OverviewView", <OverviewView {...overviewProps} />)}
        {view === "stats" && renderWithPerf("StatsView", <StatsView {...statsProps} />)}
        {view === "inventory" &&
          renderWithPerf("InventoryView", <InventoryView {...inventoryProps} />)}
        {view === "priorities" &&
          renderWithPerf("PriorityView", <PriorityView {...priorityProps} />)}
        {view === "settings" && renderWithPerf("SettingsView", <SettingsView {...settingsProps} />)}
        {view === "debug" &&
          debugSnapshot &&
          renderWithPerf("DebugView", <DebugView snapshot={debugSnapshot} />)}
      </Suspense>
    </main>
  );
}
