import type { ChannelTrackerStatus, StatsData, UserPubSubStatus } from "@renderer/shared/types";

type UnknownRecord = Record<string, unknown>;

export type IpcErrorResponse = {
  error: string;
  code?: string;
  message?: string;
  status?: number;
};

export type IpcAuthErrorResponse = IpcErrorResponse & {
  error: "auth";
};

export type TwitchProfile = {
  id?: string;
  login: string;
  displayName: string;
  profileImageUrl?: string;
  email?: string;
};

const isRecord = (value: unknown): value is UnknownRecord =>
  typeof value === "object" && value !== null && !Array.isArray(value);

const isString = (value: unknown): value is string => typeof value === "string";

const isFiniteNumber = (value: unknown): value is number =>
  typeof value === "number" && Number.isFinite(value);

const isNullableFiniteNumber = (value: unknown): value is number | null =>
  value === null || isFiniteNumber(value);

const isTrackerConnectionStateValue = (value: unknown): boolean =>
  value === "disconnected" || value === "connecting" || value === "connected";

const isTrackerConnectionState = (value: unknown): boolean =>
  value === undefined || isTrackerConnectionStateValue(value);

const isTrackerEffectiveMode = (value: unknown): boolean =>
  value === undefined || value === "polling" || value === "ws";

const isUserPubSubState = (value: unknown): boolean =>
  value === "idle" || value === "ok" || value === "error";

const isUserPubSubConnectionState = (value: unknown): boolean =>
  value === "disconnected" || value === "connecting" || value === "connected";

const isTrackerShardStatus = (value: unknown): boolean => {
  if (!isRecord(value)) return false;
  return (
    isFiniteNumber(value.id) &&
    isTrackerConnectionStateValue(value.connectionState) &&
    isFiniteNumber(value.subscriptions) &&
    isFiniteNumber(value.desiredSubscriptions) &&
    isFiniteNumber(value.reconnectAttempts) &&
    typeof value.socketOpen === "boolean"
  );
};

export const isArrayOf = <T>(value: unknown, guard: (item: unknown) => item is T): value is T[] =>
  Array.isArray(value) && value.every((item) => guard(item));

export const isIpcErrorResponse = (value: unknown): value is IpcErrorResponse =>
  isRecord(value) && isString(value.error);

export const isIpcAuthErrorResponse = (value: unknown): value is IpcAuthErrorResponse =>
  isIpcErrorResponse(value) && value.error === "auth";

export const isTwitchProfile = (value: unknown): value is TwitchProfile => {
  if (!isRecord(value)) return false;
  return isString(value.login) && isString(value.displayName);
};

export const isChannelTrackerStatus = (value: unknown): value is ChannelTrackerStatus => {
  if (!isRecord(value)) return false;
  const mode = value.mode;
  const state = value.state;
  const validMode = mode === "polling" || mode === "ws" || mode === "hybrid";
  const validState = state === "idle" || state === "ok" || state === "error";
  const validMessage = value.lastErrorMessage === undefined || isString(value.lastErrorMessage);
  const validSubscriptions =
    value.subscriptions === undefined || isFiniteNumber(value.subscriptions);
  const validDesiredSubscriptions =
    value.desiredSubscriptions === undefined || isFiniteNumber(value.desiredSubscriptions);
  const validTopicLimit = value.topicLimit === undefined || isFiniteNumber(value.topicLimit);
  const validReconnectAttempts =
    value.reconnectAttempts === undefined || isFiniteNumber(value.reconnectAttempts);
  const validEffectiveMode = isTrackerEffectiveMode(value.effectiveMode);
  const validFallbackActive =
    value.fallbackActive === undefined || typeof value.fallbackActive === "boolean";
  const validFallbackUntil =
    value.fallbackUntil === undefined || isNullableFiniteNumber(value.fallbackUntil);
  const validShards =
    value.shards === undefined ||
    (Array.isArray(value.shards) && value.shards.every(isTrackerShardStatus));
  return (
    validMode &&
    validEffectiveMode &&
    validState &&
    isNullableFiniteNumber(value.lastRequestAt) &&
    isNullableFiniteNumber(value.lastSuccessAt) &&
    isNullableFiniteNumber(value.lastErrorAt) &&
    validMessage &&
    isTrackerConnectionState(value.connectionState) &&
    isFiniteNumber(value.requests) &&
    isFiniteNumber(value.failures) &&
    validSubscriptions &&
    validDesiredSubscriptions &&
    validTopicLimit &&
    validReconnectAttempts &&
    validFallbackActive &&
    validFallbackUntil &&
    validShards
  );
};

export const isUserPubSubStatus = (value: unknown): value is UserPubSubStatus => {
  if (!isRecord(value)) return false;
  return (
    isUserPubSubState(value.state) &&
    isUserPubSubConnectionState(value.connectionState) &&
    typeof value.listening === "boolean" &&
    isFiniteNumber(value.reconnectAttempts) &&
    isNullableFiniteNumber(value.lastMessageAt) &&
    isNullableFiniteNumber(value.lastErrorAt) &&
    (value.lastErrorMessage === undefined || isString(value.lastErrorMessage)) &&
    isFiniteNumber(value.events) &&
    (value.currentUserId === undefined || isString(value.currentUserId))
  );
};

export const isStatsData = (value: unknown): value is StatsData => {
  if (!isRecord(value)) return false;
  if (!isFiniteNumber(value.totalMinutes)) return false;
  if (!isFiniteNumber(value.totalClaims)) return false;
  if (!isFiniteNumber(value.lastReset)) return false;
  if (!isRecord(value.claimsByGame)) return false;
  const claimsByGame = value.claimsByGame as UnknownRecord;
  if (!Object.values(claimsByGame).every((entry) => isFiniteNumber(entry))) return false;
  if (!isRecord(value.daily)) return false;
  const daily = value.daily as UnknownRecord;
  return Object.values(daily).every(
    (entry) => isRecord(entry) && isFiniteNumber(entry.minutes) && isFiniteNumber(entry.claims),
  );
};
