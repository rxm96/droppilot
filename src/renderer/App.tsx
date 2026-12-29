import * as React from "react";
import { AppContent, UpdateDialog } from "@renderer/shared/components";
import { dismissKey } from "@renderer/shared/components/updateDialogModel";
import { Titlebar } from "@renderer/shared/components/chrome/Titlebar";
import { AppNav, type AppNavItem } from "@renderer/shared/components/chrome/AppNav";
import { AutopilotChip } from "@renderer/shared/components/chrome/AutopilotChip";
import { SessionExpiredBanner } from "@renderer/shared/components/chrome/SessionExpiredBanner";
import { SettingsErrorBanner } from "@renderer/shared/components/chrome/SettingsErrorBanner";
import { LoginCodePanel } from "@renderer/shared/components/chrome/LoginCodePanel";
import { Statusbar } from "@renderer/shared/components/chrome/Statusbar";
import {
  resolveStatusbarDrops,
  resolveStatusbarEngine,
  resolveStatusbarSync,
} from "@renderer/shared/components/chrome/statusbarModel";
import { Skeleton } from "@renderer/shared/components/ui/skeleton";
import { Button } from "@renderer/shared/components/ui/button";
import { Settings } from "@renderer/shared/lib/icons";
import { cn } from "@renderer/shared/lib/utils";
import { useAppModel } from "@renderer/shared/hooks";
import { I18nProvider, useI18n } from "@renderer/shared/i18n";
import { formatClockSince, formatRelative } from "@renderer/features/overview/formatters";
import { TimeText } from "@renderer/shared/components/TimeText";

function App() {
  const model = useAppModel();

  return (
    <I18nProvider language={model.language}>
      <AppShell model={model} />
    </I18nProvider>
  );
}

type Model = ReturnType<typeof useAppModel>;

/** Height of the custom titlebar (h-9); the update dialog's backdrop starts
 *  below it so the window controls stay usable. */
const TITLEBAR_HEIGHT = 36;

function AppShell({ model }: { model: Model }) {
  const { t, language } = useI18n();
  const {
    titleBarProps,
    navProps,
    overviewProps,
    statusbarProps,
    statsProps,
    inventoryProps,
    priorityProps,
    settingsProps,
    settingsErrorProps,
    debugSnapshot,
    debugEnabled,
    updateDialogProps,
  } = model;

  // "later" hides the update dialog for that version; the titlebar's
  // "restart to update" chip clears it to reopen the dialog.
  const [dismissedUpdate, setDismissedUpdate] = React.useState<string | null>(null);
  const updateVersion = updateDialogProps.updateStatus.version;
  const dismissUpdate = React.useCallback(
    () => setDismissedUpdate(dismissKey(updateVersion)),
    [updateVersion],
  );
  const reopenUpdate = React.useCallback(() => setDismissedUpdate(null), []);

  const { version: titleBarVersion } = titleBarProps;

  const { setView, dropsNeedingYou } = navProps;

  // All views share one scroll container: a new view starts at its top, not
  // at the scroll position of the one before. Before paint, so it never shows
  // the old position.
  const scrollRef = React.useRef<HTMLDivElement>(null);
  const currentView = navProps.view;
  React.useLayoutEffect(() => {
    if (scrollRef.current) scrollRef.current.scrollTop = 0;
  }, [currentView]);
  const openSettings = React.useCallback(() => setView("settings"), [setView]);

  // Tabs: overview · drops · games · stats (+ debug when enabled). The view
  // keys stay inventory/priorities; only the labels changed. Settings is the
  // gear in the right slot.
  const navItems: AppNavItem[] = React.useMemo(() => {
    const base: AppNavItem[] = [
      { key: "overview", label: t("nav.overview") },
      {
        key: "inventory",
        label: t("nav.drops"),
        badge: dropsNeedingYou,
        badgeLabel: t("nav.dropsNeedYou", { count: dropsNeedingYou }),
      },
      { key: "priorities", label: t("nav.games") },
      { key: "stats", label: t("nav.stats") },
    ];
    if (debugEnabled) base.push({ key: "debug", label: t("nav.debug") });
    return base;
  }, [debugEnabled, dropsNeedingYou, t]);

  // Right slot: autopilot chip, settings gear, account.
  const navRight = React.useMemo(() => {
    const ready = navProps.profile.status === "ready" ? navProps.profile : null;
    const settingsActive = navProps.view === "settings";
    const checking = navProps.auth.status === "checking";
    return (
      <>
        <AutopilotChip
          state={navProps.autopilotState}
          checking={checking}
          onToggle={navProps.toggleAutopilot}
        />
        <button
          type="button"
          onClick={openSettings}
          aria-label={t("chrome.window.openSettings")}
          aria-current={settingsActive ? "page" : undefined}
          title={t("chrome.window.openSettings")}
          className={cn(
            "grid h-[30px] w-[30px] place-items-center rounded-[var(--dp-radius-md)] border transition-colors hover:bg-[color:var(--dp-bg-elevated-2)]",
            settingsActive
              ? "border-[color:var(--dp-accent)] text-[color:var(--dp-accent)]"
              : "border-[color:var(--dp-border)] text-[color:var(--dp-text-dim)] hover:text-[color:var(--dp-text)]",
          )}
        >
          <Settings size={14} strokeWidth={1.7} />
        </button>
        {navProps.account === "checking" ? (
          // Holds the slot while the session or profile loads: no "sign in" flash.
          <span className="flex w-[70px] justify-end">
            <span className="sr-only">{t("nav.account.checking")}</span>
            <Skeleton className="h-3 w-16" />
          </span>
        ) : navProps.account === "name" && ready ? (
          <span className="pl-1.5 font-mono text-[11px] text-[color:var(--dp-text-dimmer)]">
            {ready.displayName}
          </span>
        ) : navProps.account === "sign-in" ? (
          <Button
            variant="dp-primary"
            size="dp-sm"
            onClick={navProps.startLogin}
            disabled={navProps.auth.status === "pending"}
          >
            {navProps.auth.status === "pending" ? t("session.login") : t("session.loginBrowser")}
          </Button>
        ) : null}
      </>
    );
  }, [navProps, openSettings, t]);

  const engineStatus = resolveStatusbarEngine({
    autopilotState: statusbarProps.autopilotState,
    decision: statusbarProps.decision,
    loading: statusbarProps.loading,
  });
  const drops = resolveStatusbarDrops({
    loading: statusbarProps.loading,
    game: statusbarProps.dropsGame,
    claimed: statusbarProps.claimedDrops,
    total: statusbarProps.totalDrops,
  });
  const sync = resolveStatusbarSync({
    lastWatchOk: statusbarProps.lastWatchOk,
    inventoryFetchedAt: statusbarProps.inventoryFetchedAt,
    inventoryFailed: statusbarProps.inventoryFailed,
    watchFailed: statusbarProps.watchFailed,
  });

  return (
    // h-screen + overflow-hidden locks the outer shell to the viewport so the
    // chrome strips (Titlebar / AppNav / Statusbar) stay fixed in place.
    // The middle content area is the actual scroll container (see below).
    <div
      className="h-screen overflow-hidden flex flex-col"
      style={{ background: "var(--dp-bg-app)", color: "var(--dp-text)" }}
    >
      <Titlebar
        updateStatus={titleBarProps.updateStatus}
        onDownloadUpdate={titleBarProps.onDownloadUpdate}
        onShowUpdate={reopenUpdate}
      />
      <UpdateDialog
        {...updateDialogProps}
        dismissedVersion={dismissedUpdate}
        onLater={dismissUpdate}
        topInset={TITLEBAR_HEIGHT}
      />
      <AppNav view={navProps.view} onChange={setView} items={navItems} right={navRight} />
      <LoginCodePanel
        auth={navProps.auth}
        onShowWindow={navProps.showLoginWindow}
        onCancel={navProps.cancelLogin}
      />
      {/* On overview the needs-you panel carries the re-login prompt. */}
      {navProps.view !== "overview" && (
        <SessionExpiredBanner auth={navProps.auth} onRelogin={navProps.startLogin} />
      )}
      {/* min-h-0 is critical: flex children default to min-height:auto which
          would prevent the inner content from shrinking below its intrinsic
          height, so overflow-y-auto would never engage.
          relative makes this the containing block of everything positioned
          inside a view. Without it an absolute element with no positioned
          parent (every sr-only label) is laid out against the window: it is
          not clipped here, and a long view makes the whole window scroll. */}
      <div ref={scrollRef} className="relative flex-1 min-h-0 overflow-y-auto">
        {/* Above every view: the games and drops views save settings too. */}
        <SettingsErrorBanner {...settingsErrorProps} />
        <AppContent
          navProps={navProps}
          overviewProps={overviewProps}
          statsProps={statsProps}
          inventoryProps={inventoryProps}
          priorityProps={priorityProps}
          settingsProps={settingsProps}
          debugSnapshot={debugSnapshot}
          debugEnabled={debugEnabled}
        />
      </div>
      <Statusbar
        left={[
          { tone: engineStatus.tone, label: t(engineStatus.key) },
          ...(drops
            ? [
                {
                  label:
                    drops.kind === "loading"
                      ? t("statusbar.dropsLoading")
                      : t("statusbar.drops", {
                          game: drops.game,
                          claimed: drops.claimed,
                          total: drops.total,
                        }),
                },
              ]
            : []),
          {
            tone: sync.warn ? "warn" : undefined,
            label: (
              <TimeText
                intervalMs={5000}
                render={(now) => {
                  const time =
                    sync.at === null
                      ? "–"
                      : sync.warn
                        ? formatClockSince(sync.at, now)
                        : formatRelative(sync.at, now, language);
                  return t(sync.warn ? "statusbar.syncWarn" : "statusbar.sync", { time });
                }}
              />
            ),
          },
        ]}
        right={[{ label: `v${titleBarVersion ?? "—"}` }]}
      />
    </div>
  );
}

export default App;
