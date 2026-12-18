import type { Dispatch, SetStateAction } from "react";
import { usePriorityActions } from "@renderer/shared/hooks/priority";
import type { AppUpdateStatus } from "./useAppBootstrap";
import { useUpdateActions } from "./useUpdateActions";
import { useWatchingActions } from "@renderer/shared/hooks/watch";

type Params = {
  newGame: string;
  setNewGame: (val: string) => void;
  priorityGames: string[];
  savePriorityGames: (list: string[]) => Promise<void>;
  fetchInventory: () => Promise<void>;
  isLinked: boolean;
  markExpired: () => Promise<void>;
  setUpdateStatus: Dispatch<SetStateAction<AppUpdateStatus>>;
};

export function useAppActions({
  newGame,
  setNewGame,
  priorityGames,
  savePriorityGames,
  fetchInventory,
  isLinked,
  markExpired,
  setUpdateStatus,
}: Params) {
  const priorityActions = usePriorityActions({
    newGame,
    setNewGame,
    priorityGames,
    savePriorityGames,
  });
  const watchingActions = useWatchingActions({ fetchInventory, isLinked, markExpired });
  const updateActions = useUpdateActions({ setUpdateStatus });
  return { ...priorityActions, ...watchingActions, ...updateActions };
}
