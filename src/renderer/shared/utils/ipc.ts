import type { StatsData } from "@renderer/shared/types";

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
