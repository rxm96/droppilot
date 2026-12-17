import type { AppApi } from "@renderer/shared/platform/appApiTypes";

declare global {
  interface Window {
    appApi: AppApi;
  }
}

export {};
