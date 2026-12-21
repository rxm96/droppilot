import * as React from "react";
import { FeedItem } from "@renderer/shared/components/ui/feed-item";
import { Check, RotateCw, Plus, AlertTriangle } from "@renderer/shared/lib/icons";
import { formatRelative } from "./formatters";
import { useI18n, type Language } from "@renderer/shared/i18n";
import { resolveErrorMessage } from "@renderer/shared/utils/errors";
import { useActivityFeed, type ActivityEntry } from "@renderer/shared/utils/activityFeed";

export type ActivityPanelProps = {
  maxItems?: number;
};

type EventVisual = {
  icon: React.ReactNode;
  tone: "ok" | "accent" | "warn" | "info";
};

/** Icon + tone per event kind. Keeps the render switch concise. */
function visualFor(kind: ActivityEntry["kind"]): EventVisual {
  switch (kind) {
    case "drop-claimed":
      return { icon: <Check />, tone: "ok" };
    case "auto-switch":
      return { icon: <RotateCw />, tone: "accent" };
    case "new-drops":
      return { icon: <Plus />, tone: "info" };
    case "watch-error":
      return { icon: <AlertTriangle />, tone: "warn" };
  }
}

/** The headline of an entry, translated (Rust sends raw fields only). */
function renderMessage(event: ActivityEntry, t: ReturnType<typeof useI18n>["t"]): React.ReactNode {
  switch (event.kind) {
    case "drop-claimed":
      return (
        <>
          {t("activity.event.dropClaimed")} <strong>{event.title}</strong>
        </>
      );
    case "auto-switch":
      return t("activity.event.autoSwitch", { from: event.from || "—", to: event.to || "—" });
    case "new-drops": {
      const key =
        event.count === 1 ? "activity.event.newDrops.one" : "activity.event.newDrops.other";
      return t(key, { count: event.count });
    }
    case "watch-error":
      return t("activity.event.watchErrorWithMessage", {
        message: resolveErrorMessage(t, { code: event.code ?? undefined, message: event.message }),
      });
  }
}

/** Renders the meta line under the headline (subtitle + relative time). */
function renderMeta(
  event: ActivityEntry,
  t: ReturnType<typeof useI18n>["t"],
  language: Language,
): React.ReactNode {
  const time = formatRelative(event.at, Date.now(), language);
  switch (event.kind) {
    case "drop-claimed":
      return (
        <>
          <span style={{ color: "var(--dp-accent)" }}>{event.game}</span>
          {" · "}
          {time}
        </>
      );
    case "auto-switch":
      return (
        <>
          {t(`activity.event.autoSwitch.reason.${event.reason}`)}
          {" · "}
          {time}
        </>
      );
    case "new-drops":
      return event.games.length > 0 ? (
        <>
          {event.games.join(", ")}
          {" · "}
          {time}
        </>
      ) : (
        time
      );
    case "watch-error":
      return time;
  }
}

export function ActivityPanel({ maxItems = 5 }: ActivityPanelProps) {
  const { t, language } = useI18n();
  const titleId = React.useId();
  const events = useActivityFeed();
  const slice = React.useMemo(() => events.slice(0, maxItems), [events, maxItems]);

  return (
    <section
      aria-labelledby={titleId}
      className="rounded-[var(--dp-radius-xl)] border border-[color:var(--dp-border)] bg-[color:var(--dp-bg-elevated)] px-5 py-[18px]"
    >
      <h2
        id={titleId}
        className="m-0 mb-3.5 font-mono text-[11px] font-normal text-[color:var(--dp-text-dimmer)]"
      >
        {t("activity.header")}
      </h2>
      {slice.length === 0 ? (
        <div>
          <p className="m-0 text-[13px] text-[color:var(--dp-text)]">{t("activity.empty")}</p>
          <p className="mt-1 mb-0 text-[12px] leading-snug text-[color:var(--dp-text-dim)]">
            {t("activity.emptyHint")}
          </p>
        </div>
      ) : (
        <ul className="m-0 flex list-none flex-col gap-3.5 p-0">
          {slice.map((event) => {
            const { icon, tone } = visualFor(event.kind);
            return (
              <li key={event.id}>
                <FeedItem
                  tone={tone}
                  icon={icon}
                  msg={renderMessage(event, t)}
                  meta={renderMeta(event, t, language)}
                />
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}
