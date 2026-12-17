import type { SettingsSaveData } from "../../../shared/settingsSchema";
import type { ChannelEntry } from "@renderer/shared/types";

/** Answers are checked where they are used (see `shared/utils/ipc.ts`). */
// eslint-disable-next-line @typescript-eslint/no-explicit-any
type Reply = Promise<any>;
type Unsubscribe = () => void;

type ChannelsDiffPayload = {
  game: string;
  at: number;
  source: "ws" | "fetch";
  reason: "snapshot" | "stream-up" | "stream-down" | "viewers";
  added: ChannelEntry[];
  removedIds: string[];
  updated: ChannelEntry[];
};

type UserPubSubEventFields = {
  dropId?: string;
  dropInstanceId?: string;
  currentProgressMin?: number;
  requiredProgressMin?: number;
  notificationType?: string;
};
type UserPubSubEventKind = "drop-progress" | "drop-claim" | "notification";
type UserPubSubEventPayload = UserPubSubEventFields & {
  kind: UserPubSubEventKind;
  at: number;
  topic: string;
  messageType: string;
};
type DebugUserPubSubEmitPayload = UserPubSubEventFields & {
  kind: UserPubSubEventKind;
  messageType?: string;
};

/**
 * `window.appApi`: what the UI can ask the Rust side for. Built in `appApi.ts`;
 * the commands live in `src-tauri/src/app/commands.rs`.
 */
export type AppApi = {
  openExternal: (url: string) => Reply;
  auth: {
    login: () => Reply;
    revalidate: () => Reply;
    session: () => Reply;
    /**
     * `forgetWebLogin` also signs the login window out of twitch.tv (explicit
     * logout / account switch). Omit it when only the token died, so re-login
     * stays one click.
     */
    logout: (opts?: { forgetWebLogin?: boolean }) => Reply;
  };
  twitch: {
    profile: () => Reply;
    inventory: () => Reply;
    campaigns: () => Reply;
    priorityPlan: (payload: { priorityGames?: string[] }) => Reply;
    channels: (payload: { game: string }) => Reply;
    trackerStatus: () => Reply;
    trackerClearChannels: () => Reply;
    userPubSubStatus: () => Reply;
    debugEmitUserPubSubEvent: (payload: DebugUserPubSubEmitPayload) => Reply;
    watch: (payload: { channelId: string; login: string; streamId?: string }) => Reply;
    dropProgress: (payload: { channelId: string }) => Reply;
    claimDrop: (payload: {
      dropInstanceId?: string;
      dropId?: string;
      campaignId?: string;
    }) => Reply;
    onChannelsDiff: (handler: (payload: ChannelsDiffPayload) => void) => Unsubscribe;
    onUserPubSubEvent: (handler: (payload: UserPubSubEventPayload) => void) => Unsubscribe;
  };
  settings: {
    get: () => Reply;
    save: (payload: SettingsSaveData) => Reply;
    export: () => Reply;
    import: (payload: SettingsSaveData) => Reply;
  };
  stats: {
    get: () => Reply;
    save: (payload: {
      totalMinutes?: number;
      totalClaims?: number;
      lastReset?: number;
      claimsByGame?: Record<string, number>;
    }) => Reply;
    bump: (payload: {
      minutes?: number;
      claims?: number;
      lastDropTitle?: string;
      lastGame?: string;
    }) => Reply;
    reset: () => Reply;
  };
  app: {
    windowControl: (
      action: "minimize" | "maximize" | "restore" | "close" | "hide-to-tray",
    ) => Reply;
    isMaximized: () => Reply;
    onMaximizedChange: (handler: (payload: { isMaximized: boolean }) => void) => Unsubscribe;
    checkUpdates: () => Reply;
    downloadUpdate: () => Reply;
    installUpdate: () => Reply;
    onUpdateStatus: (
      handler: (payload: { status: string; [key: string]: unknown }) => void,
    ) => Unsubscribe;
    getVersion: () => Reply;
    releaseHistory: () => Reply;
    notify: (payload: { title: string; body?: string }) => Reply;
  };
  logs: {
    onMainLog: (handler: (payload: { scope: string; args: unknown[] }) => void) => Unsubscribe;
  };
  webhook: {
    send: (url: string, body: unknown) => Promise<{ ok: boolean; status: number; error?: string }>;
  };
};
