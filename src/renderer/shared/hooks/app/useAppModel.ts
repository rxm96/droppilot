import { startTransition, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useAppActions } from "./useAppActions";
import { useAppBootstrap } from "./useAppBootstrap";
import { useAuth } from "./useAuth";
import { useTargetDrops } from "@renderer/shared/hooks/inventory";
import { translate } from "@renderer/shared/i18n";
import { useWatchEngineSnapshot } from "@renderer/shared/hooks/watch";
import { isGameInCooldown } from "@renderer/shared/hooks/watch/gameCooldowns";
import { reloadActivity } from "@renderer/shared/utils/activityFeed";
import { useDebugSnapshot } from "./useDebugSnapshot";
import { computeFallbackOrder, resolvePriorityGameNames } from "@renderer/shared/hooks/priority";
import { buildFarmPlan } from "@renderer/shared/domain/farmPlan";
import { resolveView } from "@renderer/shared/navigation";
import {
  buildNeedsYouItems,
  resolveAutopilotState,
  resolveHeroState,
} from "@renderer/features/overview/overviewModel";
import { buildPlanTable } from "@renderer/features/overview/planTable";
import { resolveEngineHold, resolveWhyVoice } from "@renderer/features/overview/engineVoice";
import { useSettingsStore } from "./useSettingsStore";
import type { AppSettings, SettingKey } from "../../../../shared/settingsSchema";
import {
  useEngineChannels,
  useEngineInventory,
  useEngineStats,
  useInventoryRefreshInfo,
  useWatchStats,
} from "./engineHooks";
import {
  sendEngineCommand,
  useEngineSnapshot,
  useSnapshotReceived,
} from "@renderer/shared/platform/engineStore";
import {
  resolveInventoryPhase,
  resolveNavAccount,
  resolveTwitchNotice,
} from "@renderer/shared/domain/loadState";
import { applyUiPrefs, uiPrefsFrom } from "@renderer/shared/theme";
import { useInterval } from "@renderer/shared/hooks/useInterval";
import type { ChannelEntry, FilterKey, View } from "@renderer/shared/types";

export function useAppModel() {
  const { auth, startLogin, cancelLogin, showLoginWindow, logout, markExpired } = useAuth();
  const [filter, setFilter] = useState<FilterKey>("all");
  const [view, setViewState] = useState<View>("overview");
  const {
    settings,
    saveSetting,
    saveSettings,
    resetAutomation,
    newGame,
    setNewGame,
    settingsJson,
    setSettingsJson,
    exportSettings,
    importSettings,
    settingsInfo,
    settingsError,
    dismissSettingsError,
  } = useSettingsStore();
  const {
    priorityGames,
    obeyPriority,
    language,
    autoClaim,
    autoSwitch: autoSwitchEnabled,
    refreshMinMs,
    refreshMaxMs,
    demoMode,
    debugEnabled,
    enableBadgesEmotes,
    allowUnlinkedGames,
  } = settings;
  // Follows every way the settings change: the pickers, an import, a reload.
  const { theme, accent, fontPair } = uiPrefsFrom(settings);
  useEffect(() => applyUiPrefs({ theme, accent, fontPair }), [theme, accent, fontPair]);
  /** The settings view's `setX` for a key. */
  const setter =
    <K extends SettingKey>(key: K) =>
    (value: AppSettings[K]) =>
      void saveSetting(key, value);
  // Every view change goes through resolveView, so a removed view (control)
  // or debug-while-disabled can never be rendered. It is a transition: while a
  // view's chunk loads, React keeps the current view instead of showing the
  // empty Suspense fallback, which it would then hold for 300 ms.
  const setView = useCallback(
    (next: string) => startTransition(() => setViewState(resolveView(next, { debugEnabled }))),
    [debugEnabled],
  );
  // The engine's state: Rust's, or sample data in demo mode.
  const snap = useEngineSnapshot();
  const snapshotReceived = useSnapshotReceived();
  const {
    watching,
    watchEngine: watchEngineState,
    cooldowns: stalledGameCooldownUntil,
    autoSelectEnabled,
    activeTargetGame,
    targetGame,
    displayTargetGame,
    channelAllowlist,
    stallTracker,
  } = snap;
  // The overview's "switch channel" popover; the engine keeps channels tracked while open.
  const [channelPickerOpen, setChannelPickerOpenLocal] = useState(false);
  const setChannelPickerOpen = useCallback((open: boolean) => {
    setChannelPickerOpenLocal(open);
    sendEngineCommand({ type: "setChannelPickerOpen", open });
  }, []);
  const isGameInStallCooldown = useCallback(
    (rawGame: string, now = Date.now()) => isGameInCooldown(stalledGameCooldownUntil, rawGame, now),
    [stalledGameCooldownUntil],
  );

  const isLinked = auth.status === "ok";
  const isLinkedOrDemo = isLinked || demoMode;
  const allowWatching = isLinkedOrDemo;

  const authErrorHandlerRef = useRef<(message?: string) => void>(() => {});
  const forwardAuthError = useCallback((message?: string) => {
    authErrorHandlerRef.current?.(message);
  }, []);
  const openAccountLink = useCallback((rawUrl?: string) => {
    const fallbackUrl = "https://www.twitch.tv/settings/connections";
    const url = typeof rawUrl === "string" && rawUrl.trim() ? rawUrl.trim() : fallbackUrl;
    void window.appApi.openExternal(url);
  }, []);

  const { stats, loadStats, resetStats } = useEngineStats(demoMode);
  // The real alerts come from Rust (`src-tauri/src/app/alerts.rs`); only the test one is sent here.
  const handleTestAlert = useCallback(() => {
    void window.appApi?.app?.notify?.({
      title: translate(language, "alerts.title.test"),
      body: translate(language, "alerts.body.test"),
    });
  }, [language]);

  const {
    inventory,
    inventoryItems,
    campaigns,
    inventoryRefreshing,
    inventoryFetchedAt,
    fetchInventory,
    claimStatus,
    setClaimStatus,
    withCategories,
    claimNowAll,
  } = useEngineInventory({
    isLinked: isLinkedOrDemo,
    allowUnlinkedBadgeEmotes: enableBadgesEmotes,
    allowUnlinkedGames,
  });

  // "idle" means both "not fetched yet" and "signed out"; the auth state and
  // the first snapshot tell them apart.
  const inventoryPhase = resolveInventoryPhase({
    snapshotReceived,
    authStatus: auth.status,
    demoMode,
    inventoryStatus: inventory.status,
  });
  const inventoryLoading = inventoryPhase === "loading";
  const signingIn = auth.status === "pending";
  const twitchNotice = useMemo(
    () => resolveTwitchNotice(inventory, inventoryFetchedAt),
    [inventory, inventoryFetchedAt],
  );

  const inventoryRefresh = useInventoryRefreshInfo();
  const watchStats = useWatchStats();
  const { profile, appVersion, updateStatus, setUpdateStatus, trackerStatus, userPubSubStatus } =
    useAppBootstrap({
      authStatus: auth.status,
      demoMode,
      debugEnabled,
      view,
      setView,
      forwardAuthError,
    });

  const actions = useAppActions({
    newGame,
    setNewGame,
    priorityGames,
    savePriorityGames: (list) => saveSetting("priorityGames", list),
    fetchInventory,
    isLinked,
    markExpired,
    setUpdateStatus,
  });

  authErrorHandlerRef.current = actions.handleAuthError;

  useEffect(() => {
    if (!claimStatus) return;
    const id = window.setTimeout(() => setClaimStatus(null), 8000);
    return () => window.clearTimeout(id);
  }, [claimStatus, setClaimStatus]);

  const { totalDrops, claimedDrops, activeDropInfo, canWatchTarget, stalled } = useTargetDrops(
    snap.targetDrops,
    watching ? stallTracker : null,
  );

  const { channels, channelDiff, channelError, channelsGame, channelsLoading, channelsRefreshing } =
    useEngineChannels();

  // Sign-out clears the history in Rust; a new sign-in starts from what is stored.
  useEffect(() => {
    reloadActivity();
  }, [isLinked]);

  const debugSnapshot = useDebugSnapshot({
    enabled: view === "debug",
    appVersion,
    authStatus: auth.status,
    isLinked,
    demoMode,
    profile,
    watching,
    targetGame,
    inventory,
    inventoryItemsCount: inventoryItems.length,
    inventoryRefreshing,
    inventoryFetchedAt,
    inventoryRefresh,
    channelsCount: channels.length,
    channelsLoading,
    channelsRefreshing,
    channelDiff,
    channelError,
    autoClaim,
    autoSelectEnabled,
    autoSwitchEnabled,
    obeyPriority,
    allowWatching,
    refreshMinMs,
    refreshMaxMs,
    watchStats,
    activeDropInfo,
    activeTargetGame,
    stats,
    trackerStatus,
    userPubSubStatus,
  });
  const watchEngineSnapshot = useWatchEngineSnapshot({
    watchEngineState,
    suppressionHoldUntil: snap.suppressionHoldUntil,
    stalledGameCooldownUntil,
    isInCooldown: isGameInStallCooldown,
    channelAllowlist,
    channels,
    channelsLoading,
    channelsRefreshing,
    targetGame,
    activeTargetGame,
    activeDropInfo,
    canWatchTarget,
    watching,
    stallTracker,
    stalled,
  });

  // --- Autopilot (nav chip: the one pause/resume) ------------------------
  const autopilotState = resolveAutopilotState({
    allowWatching,
    watching: Boolean(watching),
    autoSelectEnabled,
  });
  const toggleAutopilot = useCallback(() => {
    if (autopilotState === "running") sendEngineCommand({ type: "pause" });
    else if (autopilotState === "paused") sendEngineCommand({ type: "resume" });
  }, [autopilotState]);

  // --- Switch channel popover --------------------------------------------
  const pickChannel = useCallback((channel: ChannelEntry) => {
    setChannelPickerOpenLocal(false);
    sendEngineCommand({ type: "pickChannel", channel });
  }, []);
  // "your pick" shows only while this exact channel is still the one being
  // watched, so it disappears as soon as the engine switches away (offline,
  // stall recovery, new target game).
  const isManualPick = Boolean(watching && snap.manualPickChannelId === watching.id);
  // "auto": drop the manual pick and move to the channel auto-select would start.
  const returnToAuto = useCallback(() => {
    setChannelPickerOpenLocal(false);
    sendEngineCommand({ type: "returnToAuto" });
  }, []);
  const watchingChannel = watching
    ? (channels.find(
        (c) => c.id === watching.id || (Boolean(watching.login) && c.login === watching.login),
      ) ?? null)
    : null;
  const openStream = useCallback(
    (login: string) => openAccountLink(`https://www.twitch.tv/${encodeURIComponent(login)}`),
    [openAccountLink],
  );

  // --- Plan · today ---------------------------------------------------------
  // The plan and needs-you memos read the clock. While paused, idle or
  // watching without an ETA nothing else re-runs them for an hour (inventory
  // refresh), so ready times and expiries would stay anchored to the last
  // run. Tick once a minute (minute resolution, like the games view).
  const [nowMinute, setNowMinute] = useState(() => Math.floor(Date.now() / 60_000));
  useInterval(() => setNowMinute(Math.floor(Date.now() / 60_000)), 60_000);
  const rankedGames = useMemo(
    () => resolvePriorityGameNames(priorityGames, inventoryItems),
    [inventoryItems, priorityGames],
  );
  const fallbackOrder = useMemo(() => computeFallbackOrder(withCategories), [withCategories]);
  // While paused or idle nothing is being earned: no "watching" row.
  const planActiveDropId = watching && activeDropInfo ? activeDropInfo.id : null;
  // The live ETA moves every second; the table only shows minutes. Floor,
  // like the hero clock, so both show the same minute.
  const planActiveEtaMinute =
    watching && activeDropInfo?.eta != null ? Math.floor(activeDropInfo.eta / 60_000) : null;
  // Games the engine skips when it picks the next one: stall cooldowns and the
  // stall-stopped game.
  const stallStoppedGame =
    watchEngineState.suppressionReason === "stall-stop"
      ? watchEngineState.suppressedTargetGame
      : "";
  const planHolds = useMemo(
    () =>
      stallStoppedGame
        ? { ...stalledGameCooldownUntil, [stallStoppedGame]: Infinity }
        : stalledGameCooldownUntil,
    [stallStoppedGame, stalledGameCooldownUntil],
  );
  const farmPlan = useMemo(
    () =>
      buildFarmPlan({
        withCategories,
        gameOrder: rankedGames,
        fallbackOrder,
        obeyPriority,
        activeTargetGame: displayTargetGame,
        activeDrop: planActiveDropId
          ? {
              id: planActiveDropId,
              eta: planActiveEtaMinute === null ? null : planActiveEtaMinute * 60_000,
            }
          : null,
        now: nowMinute * 60_000,
        holds: planHolds,
      }),
    [
      planHolds,
      displayTargetGame,
      fallbackOrder,
      nowMinute,
      obeyPriority,
      planActiveDropId,
      planActiveEtaMinute,
      rankedGames,
      withCategories,
    ],
  );
  // The watched drop with its live minutes (plan table + drops view). Whole
  // minutes only, so the drops view's memo does not rebuild every second.
  const planActiveEarnedMinute =
    watching && activeDropInfo ? Math.floor(activeDropInfo.virtualEarned) : null;
  const planActiveDrop = useMemo(
    () =>
      planActiveDropId !== null && planActiveEarnedMinute !== null
        ? {
            id: planActiveDropId,
            earnedMinutes: planActiveEarnedMinute,
            hasEta: planActiveEtaMinute !== null,
          }
        : null,
    [planActiveDropId, planActiveEarnedMinute, planActiveEtaMinute],
  );
  const planTable = buildPlanTable(farmPlan, {
    items: inventoryItems,
    gameOrder: rankedGames,
    activeDrop: planActiveDrop,
    now: Date.now(),
    limit: 8,
  });

  // --- Needs you ----------------------------------------------------------
  const needsYouItems = useMemo(
    () =>
      buildNeedsYouItems({
        authExpired: auth.status === "expired",
        items: inventoryItems,
        rankedGames,
        campaigns,
        allowUnlinkedGames,
        allowUnlinkedBadgeEmotes: enableBadgesEmotes,
        now: nowMinute * 60_000,
      }),
    [
      allowUnlinkedGames,
      auth.status,
      campaigns,
      enableBadgesEmotes,
      inventoryItems,
      nowMinute,
      rankedGames,
    ],
  );
  const dropsNeedingYou = needsYouItems.filter((item) => item.kind !== "session-expired").length;

  const navProps = {
    view,
    setView,
    auth,
    profile,
    startLogin,
    cancelLogin,
    showLoginWindow,
    logout,
    showDebug: debugEnabled,
    demoMode,
    autopilotState,
    toggleAutopilot,
    dropsNeedingYou,
    account: resolveNavAccount({
      authStatus: auth.status,
      demoMode,
      profileStatus: profile.status,
    }),
  };
  const statsProps = { stats, onRetry: loadStats };
  // The active drop's own live completion %, so the hero's percent matches its
  // title + ETA. Null when there is no active drop; the hero then says so
  // instead of showing the game-wide aggregate.
  const activeDropProgress =
    activeDropInfo && activeDropInfo.requiredMinutes > 0
      ? Math.max(
          0,
          Math.min(
            100,
            Math.round((activeDropInfo.virtualEarned / activeDropInfo.requiredMinutes) * 100),
          ),
        )
      : null;
  const activeDropItem = activeDropInfo
    ? (inventoryItems.find((item) => item.id === activeDropInfo.id) ?? null)
    : null;
  const engineHold = resolveEngineHold({
    decision: watchEngineSnapshot.decision,
    suppression: watchEngineSnapshot.suppression,
    activeCooldowns: watchEngineSnapshot.activeCooldowns,
    targetGame,
  });
  const heroState = resolveHeroState({
    autopilot: autopilotState,
    watching: Boolean(watching),
    hasActiveDrop: Boolean(activeDropInfo),
    activeGame: displayTargetGame,
    channelsCount: channels.length,
    channelsLoading,
    channelsFailed: channelError !== null,
    canWatchTarget,
    loading: inventoryLoading,
    holding: engineHold !== null,
    dropsFailed: twitchNotice?.kind === "failed",
  });
  const overviewProps = {
    hero: {
      state: heroState,
      recovering: stalled,
      hold: engineHold,
      activeGame: displayTargetGame,
      campaignName: activeDropItem?.campaignName,
      campaignEndsAt: activeDropItem?.endsAt,
      dropTitle: activeDropInfo?.title,
      dropEta: watching ? (activeDropInfo?.eta ?? null) : null,
      dropEarned: activeDropInfo?.virtualEarned ?? null,
      dropRequired: activeDropInfo?.requiredMinutes ?? null,
      dropProgress: activeDropProgress,
      autoClaim,
      watching,
      watchingViewers: watchingChannel?.viewers ?? null,
      isManualPick,
      lastWatchOk: watchStats.lastOk,
      claimStatus,
      onOpenStream: openStream,
      signingIn,
      signInError: auth.status === "error" ? auth.message : null,
      onSignIn: startLogin,
    },
    picker: {
      // Nothing watchable and nothing watched: no channels are fetched, so
      // the list would only ever be empty.
      disabled: !canWatchTarget && !watching,
      open: channelPickerOpen,
      onOpenChange: setChannelPickerOpen,
      targetGame: displayTargetGame,
      channels,
      channelsLoading,
      channelError,
      channelAllowlist,
      watchingId: watching?.id ?? null,
      isManualPick,
      onPick: pickChannel,
      onBackToAuto: returnToAuto,
    },
    needsYou: {
      items: needsYouItems,
      onClaimNow: claimNowAll,
      onRelogin: startLogin,
      onOpenLink: openAccountLink,
    },
    why: {
      ...resolveWhyVoice({
        autopilot: autopilotState,
        decision: watchEngineSnapshot.decision,
        suppressionReason: watchEngineSnapshot.suppression?.reason ?? null,
      }),
      recovering: stalled,
      watchError: watchStats.lastError,
      twitchNotice,
      onRetryTwitch: actions.handleFetchInventory,
      retryingTwitch: inventoryRefreshing,
    },
    plan: {
      table: planTable,
      loading: inventoryLoading,
      signedOut: inventoryPhase === "signed-out",
      onOpenGames: () => setView("priorities"),
    },
  };
  const statusbarProps = {
    autopilotState,
    decision: watchEngineSnapshot.decision,
    dropsGame: displayTargetGame,
    claimedDrops,
    totalDrops,
    lastWatchOk: watchStats.lastOk,
    loading: inventoryLoading,
    inventoryFetchedAt,
    inventoryFailed: inventory.status === "error",
    watchFailed: watchStats.lastError !== null,
  };
  const inventoryProps = {
    inventory,
    filter,
    onFilterChange: setFilter,
    refreshing: inventoryRefreshing,
    onRefresh: actions.handleFetchInventory,
    campaigns,
    phase: inventoryPhase,
    twitchNotice,
    signingIn,
    onSignIn: startLogin,
    farmPlan,
    rankedGames,
    activeDrop: planActiveDrop,
    watchingChannel: watching?.name ?? null,
    obeyPriority,
    allowUnlinkedGames,
    autoClaim,
    onAddPriorityGame: actions.addGameByName,
    onOpenAccountLink: openAccountLink,
  };
  // Live channels with drops are only known for the game whose channel list
  // is loaded (the target); the games view shows the count for that game only.
  const channelsWithDrops = watchEngineSnapshot.allowlistedLiveChannels;
  const gamesLiveChannels = useMemo(
    () =>
      !channelsLoading && channelsGame.trim()
        ? { game: channelsGame, count: channelsWithDrops }
        : null,
    [channelsGame, channelsLoading, channelsWithDrops],
  );
  const priorityProps = {
    priorityGames,
    items: inventoryItems,
    farmPlan,
    farmingGame: watching?.game ?? "",
    liveChannels: gamesLiveChannels,
    newGame,
    setNewGame,
    addGame: actions.addGame,
    addGameByName: actions.addGameByName,
    removeGame: actions.removeGame,
    movePriorityGame: actions.movePriorityGame,
    obeyPriority,
    setObeyPriority: setter("obeyPriority"),
    phase: inventoryPhase,
    onRefresh: actions.handleFetchInventory,
    refreshing: inventoryRefreshing,
  };
  const settingsProps = {
    // Every stored setting; the setters below save one key each.
    ...settings,
    isLinked,
    profile,
    version: appVersion,
    onOpenGames: () => setView("priorities"),
    onLogout: logout,
    onLogin: startLogin,
    theme,
    setTheme: setter("theme"),
    accent,
    setAccent: setter("accent"),
    fontPair,
    setFontPair: setter("fontPair"),
    autoSwitchEnabled,
    setAutoSwitchEnabled: setter("autoSwitch"),
    setAutoStart: setter("autoStart"),
    setAutoClaim: setter("autoClaim"),
    setAutoSelect: setter("autoSelect"),
    setUpdateChannel: setter("updateChannel"),
    setDemoMode: setter("demoMode"),
    setDebugEnabled: setter("debugEnabled"),
    setAlertsEnabled: setter("alertsEnabled"),
    setAlertsNotifyWhileFocused: setter("alertsNotifyWhileFocused"),
    setAlertsDropClaimed: setter("alertsDropClaimed"),
    setAlertsDropEndingSoon: setter("alertsDropEndingSoon"),
    setAlertsDropEndingMinutes: (minutes: number) =>
      void saveSetting("alertsDropEndingMinutes", Math.round(minutes) || 1),
    setAlertsWatchError: setter("alertsWatchError"),
    setAlertsAutoSwitch: setter("alertsAutoSwitch"),
    setAlertsNewDrops: setter("alertsNewDrops"),
    setWebhookEnabled: setter("webhookEnabled"),
    setWebhookUrl: (url: string) => void saveSetting("webhookUrl", url.trim()),
    setWebhookDropClaimed: setter("webhookDropClaimed"),
    setWebhookWatchError: setter("webhookWatchError"),
    setWebhookDropEndingSoon: setter("webhookDropEndingSoon"),
    setWebhookAutoSwitch: setter("webhookAutoSwitch"),
    setWebhookNewDrops: setter("webhookNewDrops"),
    setEnableBadgesEmotes: setter("enableBadgesEmotes"),
    setAllowUnlinkedGames: setter("allowUnlinkedGames"),
    setCloseToTray: setter("closeToTray"),
    setMinimizeToTray: setter("minimizeToTray"),
    sendTestAlert: handleTestAlert,
    setRefreshIntervals: (minMs: number, maxMs: number) =>
      void saveSettings({ refreshMinMs: minMs, refreshMaxMs: maxMs }),
    resetAutomation: () => void resetAutomation(),
    resetStats,
    setLanguage: setter("language"),
    settingsJson,
    setSettingsJson,
    exportSettings,
    importSettings,
    settingsInfo,
    updateStatus,
    checkUpdates: actions.handleCheckUpdates,
    downloadUpdate: actions.handleDownloadUpdate,
    installUpdate: actions.handleInstallUpdate,
  };
  const titleBarProps = {
    version: appVersion,
    updateStatus,
    onDownloadUpdate: actions.handleDownloadUpdate,
  };

  const updateDialogProps = {
    updateStatus,
    currentVersion: appVersion,
    onInstall: actions.handleInstallUpdate,
  };

  return {
    language,
    titleBarProps,
    updateDialogProps,
    navProps,
    overviewProps,
    statusbarProps,
    statsProps,
    inventoryProps,
    priorityProps,
    settingsProps,
    settingsErrorProps: { error: settingsError, onDismiss: dismissSettingsError },
    debugSnapshot,
    debugEnabled,
  };
}
