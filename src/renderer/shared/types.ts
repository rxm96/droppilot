/** The code of a running login, as Rust sends it (`auth/login-code`). */
export type LoginCode = {
  userCode: string;
  /** Unix ms. */
  expiresAt: number;
};

export type AuthState =
  /** At start, until the stored session is checked. */
  | { status: "checking" }
  | { status: "idle" }
  /**
   * A login runs. `attempt` tells this window's logins apart (0: one this
   * window found running); `code` arrives once the Twitch window is open.
   */
  | { status: "pending"; attempt: number; code: LoginCode | null }
  | { status: "ok" }
  | { status: "expired" }
  | { status: "error"; message: string };

export type ProfileState =
  | { status: "idle" }
  | { status: "loading" }
  | { status: "ready"; displayName: string; login: string; avatar?: string }
  | { status: "error"; message: string; code?: string };

export type ErrorInfo = {
  code?: string;
  message?: string;
};

export type InventoryItem = {
  id: string;
  game: string;
  title: string;
  requiredMinutes: number;
  earnedMinutes: number;
  status: "locked" | "progress" | "claimed";
  imageUrl?: string;
  campaignImageUrl?: string;
  linked?: boolean;
  campaignHasBadgeOrEmote?: boolean;
  /** The drop itself gives a badge or an emote (no linked game account needed). */
  hasBadgeOrEmote?: boolean;
  campaignStatus?: string;
  campaignName?: string;
  startsAt?: string;
  endsAt?: string;
  excluded?: boolean;
  dropInstanceId?: string;
  campaignId?: string;
  isClaimable?: boolean;
  blocked?: boolean;
  blockingReasonHints?: string[];
  allowedChannelIds?: string[];
  allowedChannelLogins?: string[];
};

export type CampaignDropSummary = {
  id: string;
  name?: string;
  requiredMinutes?: number;
  earnedMinutes?: number;
  status?: InventoryItem["status"];
  imageUrl?: string;
};

export type CampaignSummary = {
  id: string;
  name: string;
  game: string;
  imageUrl?: string;
  accountLinkUrl?: string;
  drops?: CampaignDropSummary[];
  isAccountConnected?: boolean;
  startsAt?: string;
  endsAt?: string;
  isActive?: boolean;
  status?: string;
  hasUnclaimedDrops?: boolean;
};

export type InventoryState =
  | { status: "idle" }
  | { status: "loading" }
  | { status: "ready"; items: InventoryItem[] }
  | { status: "error"; message: string; code?: string; items?: InventoryItem[] };

/** The drops view's filter: every drop is in exactly one bucket (see classifyDrop). */
export type FilterKey = "all" | "farming" | "needs-you" | "claimed" | "not-farmed";

export type View = "overview" | "stats" | "inventory" | "priorities" | "settings" | "debug";

export type ChannelEntry = {
  id: string;
  login: string;
  displayName: string;
  streamId?: string;
  title: string;
  viewers: number;
  language?: string;
  thumbnail?: string;
  game: string;
};

export type ChannelDiff = {
  at: number;
  addedIds: string[];
  removedIds: string[];
  updatedIds: string[];
  titleChangedIds: string[];
  viewerDeltaById: Record<string, number>;
};

export type ChannelTrackerState = "idle" | "ok" | "error";
export type ChannelTrackerConnectionState = "disconnected" | "connecting" | "connected";
export type ChannelTrackerShardStatus = {
  id: number;
  connectionState: ChannelTrackerConnectionState;
  subscriptions: number;
  desiredSubscriptions: number;
  reconnectAttempts: number;
  socketOpen: boolean;
};
export type ChannelTrackerStatus = {
  state: ChannelTrackerState;
  lastRequestAt: number | null;
  lastSuccessAt: number | null;
  lastErrorAt: number | null;
  lastErrorMessage?: string;
  requests: number;
  failures: number;
  connectionState: ChannelTrackerConnectionState;
  subscriptions: number;
  desiredSubscriptions: number;
  topicLimit: number;
  reconnectAttempts: number;
  fallbackActive: boolean;
  fallbackUntil: number | null;
  shards: ChannelTrackerShardStatus[];
};

export type UserPubSubState = "idle" | "ok" | "error";
export type UserPubSubConnectionState = "disconnected" | "connecting" | "connected";
export type UserPubSubStatus = {
  state: UserPubSubState;
  connectionState: UserPubSubConnectionState;
  listening: boolean;
  reconnectAttempts: number;
  lastMessageAt: number | null;
  lastErrorAt: number | null;
  lastErrorMessage?: string;
  events: number;
  currentUserId?: string;
};

export type WatchingState = {
  id: string;
  name: string;
  game: string;
  login?: string;
  channelId?: string;
  streamId?: string;
} | null;

export type AutoSwitchInfo = {
  at: number;
  reason: "offline" | "priority";
  from?: { id: string; name: string };
  to: { id: string; name: string };
};

export type StatsData = {
  totalMinutes: number;
  totalClaims: number;
  lastReset: number;
  lastMinuteAt?: number;
  lastClaimAt?: number;
  lastDropTitle?: string;
  lastGame?: string;
  claimsByGame: Record<string, number>;
  daily: Record<string, { minutes: number; claims: number }>;
};

export type StatsState =
  | { status: "idle" }
  | { status: "loading" }
  | { status: "ready"; data: StatsData }
  | { status: "error"; message: string; code?: string };

export type ClaimStatus = {
  kind: "success" | "error";
  message?: string;
  code?: string;
  title?: string;
  at: number;
  /** Absolute ms; present on an error the engine scheduled a retry for (transient). */
  nextRetryAt?: number;
  /** Retry attempt count for the failing drop (1-based). */
  attempts?: number;
};
