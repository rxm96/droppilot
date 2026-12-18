import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useAppActions } from "./useAppActions";
import { useAppBootstrap } from "./useAppBootstrap";
import { useAuth } from "./useAuth";
import { useDropClaimAlerts, useTargetDrops } from "@renderer/shared/hooks/inventory";
import {
  buildChannelAllowlist,
  selectVisibleTargetGame,
  useWatchEngineSnapshot,
} from "@renderer/shared/hooks/watch";
import { isGameInCooldown } from "@renderer/shared/hooks/watch/gameCooldowns";
import { useActiveCampaignDebugLog } from "./useActiveCampaignDebugLog";
import { useActivityFeedWiring } from "./useActivityFeedWiring";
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
import { useSettingsStore } from "./useSettingsStore";
import {
  useEngineChannels,
  useEngineInventory,
  useEngineStats,
  useInventoryRefreshInfo,
  useWatchStats,
} from "./engineHooks";
import { sendEngineCommand, useEngineSnapshot } from "@renderer/shared/platform/engineStore";
import { useAccent, useFontPair, useTheme } from "@renderer/shared/theme";
import { useInterval } from "@renderer/shared/hooks/useInterval";
import type { ChannelEntry, FilterKey, View } from "@renderer/shared/types";

export function useAppModel() {
  const { auth, startLogin, logout, markExpired } = useAuth();
  const { theme, setTheme } = useTheme();
  const { accent, setAccent } = useAccent();
  const { fontPair, setFontPair } = useFontPair();
  const [filter, setFilter] = useState<FilterKey>("all");
  const [view, setViewState] = useState<View>("inventory");
  const {
    priorityGames,
    obeyPriority,
    language,
    autoStart,
    autoClaim,
    autoSelect,
    autoSwitchEnabled,
    updateChannel,
    refreshMinMs,
    refreshMaxMs,
    demoMode,
    debugEnabled,
    alertsEnabled,
    alertsNotifyWhileFocused,
    alertsDropClaimed,
    alertsDropEndingSoon,
    alertsDropEndingMinutes,
    alertsWatchError,
    alertsAutoSwitch,
    alertsNewDrops,
    webhookEnabled,
    webhookUrl,
    webhookDropClaimed,
    webhookWatchError,
    webhookDropEndingSoon,
    webhookAutoSwitch,
    webhookNewDrops,
    enableBadgesEmotes,
    allowUnlinkedGames,
    closeToTray,
    minimizeToTray,
    savePriorityGames,
    saveObeyPriority,
    saveLanguage,
    saveAutoStart,
    saveAutoClaim,
    saveAutoSelect,
    saveAutoSwitchEnabled,
    saveUpdateChannel,
    saveRefreshIntervals,
    saveDemoMode,
    saveDebugEnabled,
    saveAlertsEnabled,
    saveAlertsNotifyWhileFocused,
    saveAlertsDropClaimed,
    saveAlertsDropEndingSoon,
    saveAlertsDropEndingMinutes,
    saveAlertsWatchError,
    saveAlertsAutoSwitch,
    saveAlertsNewDrops,
    saveWebhookEnabled,
    saveWebhookUrl,
    saveWebhookDropClaimed,
    saveWebhookWatchError,
    saveWebhookDropEndingSoon,
    saveWebhookAutoSwitch,
    saveWebhookNewDrops,
    saveEnableBadgesEmotes,
    saveAllowUnlinkedGames,
    saveCloseToTray,
    saveMinimizeToTray,
    resetAutomation,
    newGame,
    setNewGame,
    settingsJson,
    setSettingsJson,
    exportSettings,
    importSettings,
    settingsInfo,
    settingsError,
  } = useSettingsStore();
  // Every view change goes through resolveView, so a removed view (control)
  // or debug-while-disabled can never be rendered.
  const setView = useCallback(
    (next: string) => setViewState(resolveView(next, { debugEnabled })),
    [debugEnabled],
  );
  // The engine's state: Rust's, or sample data in demo mode.
  const snap = useEngineSnapshot();
  const {
    watching,
    watchEngine: watchEngineState,
    cooldowns: stalledGameCooldownUntil,
    autoSelectEnabled,
    activeTargetGame,
    watchStartedAt,
    watchingSince,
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

  const { stats, resetStats } = useEngineStats(demoMode);
  const { handleDropClaimed, handleTestAlert } = useDropClaimAlerts({ language });

  const {
    inventory,
    inventoryItems,
    campaigns,
    inventoryRefreshing,
    inventoryChanges,
    inventoryFetchedAt,
    progressAnchorByDropId,
    fetchInventory,
    claimStatus,
    setClaimStatus,
    withCategories,
    claimNowAll,
  } = useEngineInventory({
    isLinked: isLinkedOrDemo,
    allowUnlinkedBadgeEmotes: enableBadgesEmotes,
    allowUnlinkedGames,
    onClaimed: handleDropClaimed,
  });

  const inventoryRefresh = useInventoryRefreshInfo();
  const watchStats = useWatchStats();
  const { profile, appVersion, updateStatus, setUpdateStatus, trackerStatus, userPubSubStatus } =
    useAppBootstrap({
      authStatus: auth.status,
      demoMode,
      debugEnabled,
      view,
      setView,
      fetchInventory,
      forwardAuthError,
    });

  const actions = useAppActions({
    newGame,
    setNewGame,
    priorityGames,
    savePriorityGames,
    saveObeyPriority,
    saveAutoStart,
    saveAutoClaim,
    saveAutoSelect,
    saveAutoSwitchEnabled,
    saveUpdateChannel,
    saveDemoMode,
    saveAlertsEnabled,
    saveAlertsNotifyWhileFocused,
    saveAlertsDropClaimed,
    saveAlertsDropEndingSoon,
    saveAlertsDropEndingMinutes,
    saveAlertsWatchError,
    saveAlertsAutoSwitch,
    saveAlertsNewDrops,
    saveWebhookEnabled,
    saveWebhookUrl,
    saveWebhookDropClaimed,
    saveWebhookWatchError,
    saveWebhookDropEndingSoon,
    saveWebhookAutoSwitch,
    saveWebhookNewDrops,
    saveEnableBadgesEmotes,
    saveAllowUnlinkedGames,
    saveCloseToTray,
    saveMinimizeToTray,
    saveRefreshIntervals,
    resetAutomation,
    fetchInventory,
    isLinked,
    markExpired,
    setUpdateStatus,
    setFilter,
  });

  authErrorHandlerRef.current = actions.handleAuthError;

  useEffect(() => {
    if (!claimStatus) return;
    const id = window.setTimeout(() => setClaimStatus(null), 8000);
    return () => window.clearTimeout(id);
  }, [claimStatus, setClaimStatus]);

  const targetGame = selectVisibleTargetGame(watchEngineState, activeTargetGame);
  const displayTargetGame = useMemo(() => {
    const visibleTarget = targetGame.trim();
    if (visibleTarget) return visibleTarget;
    if (watchEngineState.suppressionReason === "manual-stop") {
      return activeTargetGame.trim();
    }
    return "";
  }, [activeTargetGame, targetGame, watchEngineState.suppressionReason]);

  const { totalDrops, claimedDrops, activeDropInfo, canWatchTarget } = useTargetDrops({
    targetGame: displayTargetGame,
    inventoryItems,
    withCategories,
    allowWatching,
    allowUnlinkedGames,
    watching,
    inventoryFetchedAt,
    progressAnchorByDropId,
    watchStartedAt,
  });

  useActiveCampaignDebugLog({
    activeDropInfo,
    campaigns,
    inventoryFetchedAt,
    inventoryItems,
    targetGame,
    watching,
  });

  const channelAllowlist = useMemo(
    () =>
      buildChannelAllowlist({
        targetGame: displayTargetGame,
        withCategories,
        allowUpcoming: allowUnlinkedGames,
      }),
    [allowUnlinkedGames, displayTargetGame, withCategories],
  );

  const {
    channels,
    channelDiff,
    channelError,
    channelsGame,
    channelsLoading,
    channelsRefreshing,
    autoSwitch,
  } = useEngineChannels();

  useActivityFeedWiring({
    autoSwitch,
    inventoryChanges,
    inventoryItems,
    lastWatchError: watchStats.lastError,
    watching,
  });

  const debugSnapshot = useDebugSnapshot({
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
  });

  // --- Autopilot (nav chip + hero pause/resume) -------------------------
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
  const fallbackOrder = useMemo(
    () => computeFallbackOrder(withCategories, { allowUpcoming: allowUnlinkedGames }),
    [allowUnlinkedGames, withCategories],
  );
  // While paused or idle nothing is being earned: no "watching" row.
  const planActiveDropId = watching && activeDropInfo ? activeDropInfo.id : null;
  // The live ETA moves every second; the table only shows minutes. Floor,
  // like the hero clock, so both show the same minute.
  const planActiveEtaMinute =
    watching && activeDropInfo?.eta != null ? Math.floor(activeDropInfo.eta / 60_000) : null;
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
        allowUpcoming: allowUnlinkedGames,
        now: nowMinute * 60_000,
      }),
    [
      allowUnlinkedGames,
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
        ? { id: planActiveDropId, earnedMinutes: planActiveEarnedMinute }
        : null,
    [planActiveDropId, planActiveEarnedMinute],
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
        now: nowMinute * 60_000,
      }),
    [allowUnlinkedGames, auth.status, campaigns, inventoryItems, nowMinute, rankedGames],
  );
  const dropsNeedingYou = needsYouItems.filter((item) => item.kind !== "session-expired").length;

  const navProps = {
    view,
    setView,
    auth,
    profile,
    startLogin,
    logout,
    showDebug: debugEnabled,
    demoMode,
    autopilotState,
    toggleAutopilot,
    dropsNeedingYou,
  };
  const statsProps = { stats };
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
  const heroState = resolveHeroState({
    autopilot: autopilotState,
    watching: Boolean(watching),
    hasActiveDrop: Boolean(activeDropInfo),
    activeGame: displayTargetGame,
    channelsCount: channels.length,
    channelsLoading,
    channelsFailed: channelError !== null,
    canWatchTarget,
  });
  const overviewProps = {
    hero: {
      state: heroState,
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
      onToggleAutopilot: toggleAutopilot,
      onOpenStream: openStream,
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
    engine: {
      nextDropCheckAt: inventoryRefresh.nextAt || null,
      channelsWithDrops: watchEngineSnapshot.allowlistedLiveChannels,
      watchingSince,
      decision: watchEngineSnapshot.decision,
      suppression: watchEngineSnapshot.suppression,
      activeCooldowns: watchEngineSnapshot.activeCooldowns,
      watchError: watchStats.lastError,
    },
    plan: {
      table: planTable,
      onOpenGames: () => setView("priorities"),
    },
  };
  const statusbarProps = {
    autopilotState,
    decision: watchEngineSnapshot.decision,
    claimedDrops,
    totalDrops,
    lastWatchOk: watchStats.lastOk,
  };
  const inventoryProps = {
    inventory,
    filter,
    onFilterChange: actions.handleFilterChange,
    refreshing: inventoryRefreshing,
    onRefresh: actions.handleFetchInventory,
    campaigns,
    isLinked: isLinkedOrDemo,
    farmPlan,
    rankedGames,
    activeDrop: planActiveDrop,
    watchingChannel: watching?.name ?? null,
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
    setObeyPriority: actions.handleSetObeyPriority,
  };
  const settingsProps = {
    isLinked,
    profile,
    version: appVersion,
    onOpenGames: () => setView("priorities"),
    onLogout: logout,
    onLogin: startLogin,
    theme,
    setTheme,
    accent,
    setAccent,
    fontPair,
    setFontPair,
    autoStart,
    setAutoStart: actions.handleSetAutoStart,
    autoClaim,
    setAutoClaim: actions.handleSetAutoClaim,
    autoSelect,
    setAutoSelect: actions.handleSetAutoSelect,
    autoSwitchEnabled,
    setAutoSwitchEnabled: actions.handleSetAutoSwitchEnabled,
    updateChannel,
    setUpdateChannel: actions.handleSetUpdateChannel,
    demoMode,
    setDemoMode: actions.handleSetDemoMode,
    debugEnabled,
    setDebugEnabled: saveDebugEnabled,
    alertsEnabled,
    setAlertsEnabled: actions.handleSetAlertsEnabled,
    alertsNotifyWhileFocused,
    setAlertsNotifyWhileFocused: actions.handleSetAlertsNotifyWhileFocused,
    alertsDropClaimed,
    setAlertsDropClaimed: actions.handleSetAlertsDropClaimed,
    alertsDropEndingSoon,
    setAlertsDropEndingSoon: actions.handleSetAlertsDropEndingSoon,
    alertsDropEndingMinutes,
    setAlertsDropEndingMinutes: actions.handleSetAlertsDropEndingMinutes,
    alertsWatchError,
    setAlertsWatchError: actions.handleSetAlertsWatchError,
    alertsAutoSwitch,
    setAlertsAutoSwitch: actions.handleSetAlertsAutoSwitch,
    alertsNewDrops,
    setAlertsNewDrops: actions.handleSetAlertsNewDrops,
    webhookEnabled,
    setWebhookEnabled: actions.handleSetWebhookEnabled,
    webhookUrl,
    setWebhookUrl: actions.handleSetWebhookUrl,
    webhookDropClaimed,
    setWebhookDropClaimed: actions.handleSetWebhookDropClaimed,
    webhookWatchError,
    setWebhookWatchError: actions.handleSetWebhookWatchError,
    webhookDropEndingSoon,
    setWebhookDropEndingSoon: actions.handleSetWebhookDropEndingSoon,
    webhookAutoSwitch,
    setWebhookAutoSwitch: actions.handleSetWebhookAutoSwitch,
    webhookNewDrops,
    setWebhookNewDrops: actions.handleSetWebhookNewDrops,
    enableBadgesEmotes,
    setEnableBadgesEmotes: actions.handleSetEnableBadgesEmotes,
    allowUnlinkedGames,
    setAllowUnlinkedGames: actions.handleSetAllowUnlinkedGames,
    closeToTray,
    setCloseToTray: actions.handleSetCloseToTray,
    minimizeToTray,
    setMinimizeToTray: actions.handleSetMinimizeToTray,
    sendTestAlert: handleTestAlert,
    refreshMinMs,
    refreshMaxMs,
    setRefreshIntervals: actions.handleSetRefreshIntervals,
    resetAutomation: actions.handleResetAutomation,
    resetStats,
    language,
    setLanguage: saveLanguage,
    settingsJson,
    setSettingsJson,
    exportSettings,
    importSettings,
    settingsInfo,
    settingsError,
    updateStatus,
    checkUpdates: actions.handleCheckUpdates,
    downloadUpdate: actions.handleDownloadUpdate,
    installUpdate: actions.handleInstallUpdate,
  };
  const titleBarProps = {
    version: appVersion,
    theme,
    setTheme,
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
    debugSnapshot,
    debugEnabled,
  };
}
