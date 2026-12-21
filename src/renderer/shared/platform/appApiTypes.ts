import type { SettingsSaveData } from "../../../shared/settingsSchema";
import type { ActivityEntry } from "../utils/activityFeed";

/** Answers are checked where they are used (see `shared/utils/ipc.ts`). */
// eslint-disable-next-line @typescript-eslint/no-explicit-any
type Reply = Promise<any>;
type Unsubscribe = () => void;

type UserPubSubEventFields = {
  dropId?: string;
  dropInstanceId?: string;
  currentProgressMin?: number;
  requiredProgressMin?: number;
  notificationType?: string;
};
type UserPubSubEventKind = "drop-progress" | "drop-claim" | "notification";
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
    trackerStatus: () => Reply;
    userPubSubStatus: () => Reply;
    debugEmitUserPubSubEvent: (payload: DebugUserPubSubEmitPayload) => Reply;
  };
  settings: {
    get: () => Reply;
    save: (payload: SettingsSaveData) => Reply;
    export: () => Reply;
    import: (payload: SettingsSaveData) => Reply;
  };
  stats: {
    get: () => Reply;
    reset: () => Reply;
  };
  /** The activity history (`src-tauri/src/app/activity.rs`). */
  activity: {
    list: () => Reply;
    onEntry: (handler: (entry: ActivityEntry) => void) => Unsubscribe;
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
