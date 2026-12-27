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

export const isIpcErrorResponse = (value: unknown): value is IpcErrorResponse =>
  isRecord(value) && isString(value.error);

export const isIpcAuthErrorResponse = (value: unknown): value is IpcAuthErrorResponse =>
  isIpcErrorResponse(value) && value.error === "auth";

export const isTwitchProfile = (value: unknown): value is TwitchProfile => {
  if (!isRecord(value)) return false;
  return isString(value.login) && isString(value.displayName);
};
