import { useCallback } from "react";
import type { Language } from "@renderer/shared/i18n";
import { translate } from "@renderer/shared/i18n";
import { recordActivity } from "@renderer/shared/utils/activityFeed";
import type { ActivityEvent } from "@renderer/shared/utils/activityFeed";

type Params = {
  language: Language;
  bumpStats: (delta: { claims?: number; lastDropTitle?: string; lastGame?: string }) => void;
};

/** The alerts themselves come from Rust (`src-tauri/src/app/alerts.rs`), except the test one. */
export function useDropClaimAlerts({ language, bumpStats }: Params) {
  const handleDropClaimed = useCallback(
    ({ title, game }: { title: string; game: string }) => {
      bumpStats({ claims: 1, lastDropTitle: title, lastGame: game });
      recordActivity({ kind: "drop-claimed", at: Date.now(), title, game } as Omit<
        Extract<ActivityEvent, { kind: "drop-claimed" }>,
        "id"
      >);
    },
    [bumpStats],
  );

  const handleTestAlert = useCallback(() => {
    void window.appApi?.app?.notify?.({
      title: translate(language, "alerts.title.test"),
      body: translate(language, "alerts.body.test"),
    });
  }, [language]);

  return { handleDropClaimed, handleTestAlert };
}
