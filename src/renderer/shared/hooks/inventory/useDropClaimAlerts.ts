import { useCallback } from "react";
import type { Language } from "@renderer/shared/i18n";
import { translate } from "@renderer/shared/i18n";

type Params = {
  language: Language;
};

/** The alerts themselves come from Rust (`src-tauri/src/app/alerts.rs`), except the test one. */
export function useDropClaimAlerts({ language }: Params) {
  const handleTestAlert = useCallback(() => {
    void window.appApi?.app?.notify?.({
      title: translate(language, "alerts.title.test"),
      body: translate(language, "alerts.body.test"),
    });
  }, [language]);

  return { handleTestAlert };
}
