import type { Dispatch, SetStateAction } from "react";
import type { FilterKey } from "@renderer/shared/types";
import { usePriorityActions } from "@renderer/shared/hooks/priority";
import { useSettingsActions } from "./useSettingsActions";
import type { AppUpdateStatus } from "./useAppBootstrap";
import { useUpdateActions } from "./useUpdateActions";
import { useWatchingActions } from "@renderer/shared/hooks/watch";
import type { UpdateChannel } from "../../../../shared/updateChannels";

type Params = {
  newGame: string;
  setNewGame: (val: string) => void;
  priorityGames: string[];
  savePriorityGames: (list: string[]) => Promise<void>;
  saveObeyPriority: (val: boolean) => Promise<void>;
  saveAutoStart: (val: boolean) => Promise<void>;
  saveAutoClaim: (val: boolean) => Promise<void>;
  saveAutoSelect: (val: boolean) => Promise<void>;
  saveAutoSwitchEnabled: (val: boolean) => Promise<void>;
  saveUpdateChannel: (val: UpdateChannel) => Promise<void>;
  saveDemoMode: (val: boolean) => Promise<void>;
  saveAlertsEnabled: (val: boolean) => Promise<void>;
  saveAlertsNotifyWhileFocused: (val: boolean) => Promise<void>;
  saveAlertsDropClaimed: (val: boolean) => Promise<void>;
  saveAlertsDropEndingSoon: (val: boolean) => Promise<void>;
  saveAlertsDropEndingMinutes: (val: number) => Promise<void>;
  saveAlertsWatchError: (val: boolean) => Promise<void>;
  saveAlertsAutoSwitch: (val: boolean) => Promise<void>;
  saveAlertsNewDrops: (val: boolean) => Promise<void>;
  saveWebhookEnabled: (val: boolean) => Promise<void>;
  saveWebhookUrl: (val: string) => Promise<void>;
  saveWebhookDropClaimed: (val: boolean) => Promise<void>;
  saveWebhookWatchError: (val: boolean) => Promise<void>;
  saveWebhookDropEndingSoon: (val: boolean) => Promise<void>;
  saveWebhookAutoSwitch: (val: boolean) => Promise<void>;
  saveWebhookNewDrops: (val: boolean) => Promise<void>;
  saveEnableBadgesEmotes: (val: boolean) => Promise<void>;
  saveAllowUnlinkedGames: (val: boolean) => Promise<void>;
  saveCloseToTray: (val: boolean) => Promise<void>;
  saveMinimizeToTray: (val: boolean) => Promise<void>;
  saveRefreshIntervals: (minMs: number, maxMs: number) => Promise<void>;
  resetAutomation: () => Promise<void>;
  fetchInventory: () => Promise<void>;
  isLinked: boolean;
  markExpired: () => Promise<void>;
  setUpdateStatus: Dispatch<SetStateAction<AppUpdateStatus>>;
  setFilter: (next: FilterKey) => void;
};

export function useAppActions({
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
}: Params) {
  const priorityActions = usePriorityActions({
    newGame,
    setNewGame,
    priorityGames,
    savePriorityGames,
  });

  const watchingActions = useWatchingActions({
    fetchInventory,
    isLinked,
    markExpired,
  });

  const settingsActions = useSettingsActions({
    setFilter,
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
  });

  const updateActions = useUpdateActions({ setUpdateStatus });

  return {
    ...priorityActions,
    ...watchingActions,
    ...updateActions,
    ...settingsActions,
  };
}
