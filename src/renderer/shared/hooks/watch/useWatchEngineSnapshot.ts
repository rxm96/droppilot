import { useMemo } from "react";
import { DropChannelRestriction, type ChannelAllowlist } from "@renderer/shared/domain/dropDomain";
import type { ChannelEntry, WatchingState } from "@renderer/shared/types";
import type { ActiveDropInfo } from "@renderer/shared/hooks/inventory";
import type { GameCooldownMap } from "./gameCooldowns";
import { deriveWatchDecision } from "./watchDecision";
import type { WatchEngineState } from "./watchEngine";
import type { WatchStallTracker } from "@renderer/shared/platform/engineStore";

type Params = {
  watchEngineState: WatchEngineState;
  /** When the engine's hold on the suppressed game ends; null without one. */
  suppressionHoldUntil: number | null;
  stalledGameCooldownUntil: GameCooldownMap;
  isInCooldown: (game: string, now?: number) => boolean;
  channelAllowlist: ChannelAllowlist | null;
  channels: ChannelEntry[];
  channelsLoading: boolean;
  channelsRefreshing: boolean;
  targetGame: string;
  activeTargetGame: string;
  activeDropInfo: ActiveDropInfo | null;
  canWatchTarget: boolean;
  watching: WatchingState;
  stallTracker: WatchStallTracker | null;
  /** Twitch credits no minutes for the active drop right now (isDropStalled). */
  stalled: boolean;
};

export function useWatchEngineSnapshot({
  watchEngineState,
  suppressionHoldUntil,
  stalledGameCooldownUntil,
  isInCooldown,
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
}: Params) {
  return useMemo(() => {
    const now = Date.now();
    const suppressionGame = watchEngineState.suppressedTargetGame.trim();
    const suppressionReason = watchEngineState.suppressionReason;
    const suppressionAt = watchEngineState.suppressedAt;
    const activeCooldowns = Object.entries(stalledGameCooldownUntil)
      .map(([rawGame, until]) => ({ game: rawGame.trim(), until }))
      .filter(
        ({ game, until }) =>
          game.length > 0 && typeof until === "number" && Number.isFinite(until) && until > now,
      )
      .sort((a, b) => a.until - b.until)
      .map(({ game, until }) => ({
        game,
        until,
        remainingMs: Math.max(0, until - now),
      }));
    const allowlistRestriction = DropChannelRestriction.fromAllowlist(channelAllowlist);
    const allowlistedLiveChannels = allowlistRestriction.hasConstraints
      ? channels.filter((channel) => allowlistRestriction.allowsChannel(channel)).length
      : channels.length;
    const noProgressTracker =
      stallTracker && watching
        ? {
            recoveryCount: stallTracker.recoveryCount,
            sinceProgressAt: stallTracker.lastProgressAt,
          }
        : null;
    const hasPredictiveProgress = Boolean(
      activeDropInfo &&
      typeof activeDropInfo.eta === "number" &&
      Number.isFinite(activeDropInfo.eta),
    );
    const hasFarmableActiveDrop = Boolean(activeDropInfo);
    const isRecoveringNoProgress = Boolean(noProgressTracker) && stalled;

    const decision = deriveWatchDecision({
      suppressionGame,
      activeTargetGame,
      targetGame,
      isTargetInCooldown: Boolean(targetGame) && isInCooldown(targetGame, now),
      hasActiveCooldown: activeCooldowns.length > 0,
      isWatching: Boolean(watching),
      canWatchTarget,
      isRecoveringNoProgress,
      hasPredictiveProgress,
      hasFarmableActiveDrop,
      channelsLoading,
      channelsRefreshing,
      allowlistedLiveChannels,
    });

    return {
      decision,
      targetGame,
      activeTargetGame,
      suppression:
        suppressionGame && suppressionReason
          ? {
              game: suppressionGame,
              reason: suppressionReason,
              sinceAt: suppressionAt,
              holdUntil: suppressionHoldUntil,
            }
          : null,
      activeCooldowns,
      allowlistActive: allowlistRestriction.hasConstraints,
      allowlistedLiveChannels,
      totalLiveChannels: channels.length,
      noProgressTracker,
    };
  }, [
    activeDropInfo,
    activeTargetGame,
    canWatchTarget,
    channelAllowlist,
    channels,
    channelsLoading,
    channelsRefreshing,
    isInCooldown,
    stalled,
    stalledGameCooldownUntil,
    stallTracker,
    suppressionHoldUntil,
    targetGame,
    watchEngineState.suppressedAt,
    watchEngineState.suppressedTargetGame,
    watchEngineState.suppressionReason,
    watching,
  ]);
}
