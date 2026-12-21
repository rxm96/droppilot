import * as React from "react";
import { ChevronDown } from "@renderer/shared/lib/icons";
import { cn } from "@renderer/shared/lib/utils";
import { useI18n } from "@renderer/shared/i18n";
import { TimeText } from "@renderer/shared/components/TimeText";
import { TwitchNotice } from "@renderer/shared/components/TwitchNotice";
import type { TwitchNotice as TwitchNoticeState } from "@renderer/shared/domain/loadState";
import type { ErrorInfo } from "@renderer/shared/types";
import { resolveErrorMessage } from "@renderer/shared/utils/errors";
import {
  mapWatchEngineDecisionDetails,
  mapWatchEngineDecisionLabel,
  narrateHoldNext,
  watchEngineTone,
  type EngineHold,
  type WatchEngineDecision,
  type WatchEngineSuppressionReason,
} from "./engineVoice";

export type EngineWhyProps = {
  decision: WatchEngineDecision;
  suppressionReason: WatchEngineSuppressionReason | null;
  /** The game the engine holds back, with its countdown (resolveEngineHold). */
  hold: EngineHold | null;
  /** The stall tracker is recovering: minutes stopped counting. */
  recovering: boolean;
  watchError: ErrorInfo | null;
  /** The last drop check failed (resolveTwitchNotice); null when it did not. */
  twitchNotice: TwitchNoticeState | null;
  onRetryTwitch: () => void;
  retryingTwitch: boolean;
};

const TONE_DOT: Record<ReturnType<typeof watchEngineTone>, string> = {
  ok: "var(--dp-signal-ok)",
  warn: "var(--dp-signal-warn)",
  hold: "var(--dp-signal-warn)",
  neutral: "var(--dp-text-dimmer)",
};

/**
 * The line under the hero: why the engine does what it does (Engine Voice),
 * open by default while it holds a game back or recovers from a stall, plus
 * the Twitch-unreachable notice with Retry and the last watch error.
 */
export const EngineWhy = React.memo(function EngineWhy({
  decision,
  suppressionReason,
  hold,
  recovering,
  watchError,
  twitchNotice,
  onRetryTwitch,
  retryingTwitch,
}: EngineWhyProps) {
  const { t } = useI18n();
  const openByDefault = hold !== null || recovering;
  // A toggle holds only until the state flips, so a new hold always opens.
  const [toggled, setToggled] = React.useState<{ when: boolean; open: boolean } | null>(null);
  const expanded = toggled?.when === openByDefault ? toggled.open : openByDefault;
  const detailsId = React.useId();
  const tone = recovering ? "warn" : watchEngineTone(decision);
  const label = recovering
    ? mapWatchEngineDecisionLabel("watching-recover", null, t)
    : mapWatchEngineDecisionLabel(decision, suppressionReason, t);
  const details = recovering
    ? mapWatchEngineDecisionDetails("watching-recover", null, t)
    : mapWatchEngineDecisionDetails(decision, suppressionReason, t);
  const errorText = watchError ? resolveErrorMessage(t, watchError) : null;

  return (
    <section
      aria-label={t("overview.engine.why")}
      className="rounded-[var(--dp-radius-xl)] border border-[color:var(--dp-border)] bg-[color:var(--dp-bg-elevated)] px-5 py-3"
    >
      {twitchNotice && (
        <TwitchNotice
          notice={twitchNotice}
          onRetry={onRetryTwitch}
          retrying={retryingTwitch}
          className="mb-3"
        />
      )}
      <button
        type="button"
        onClick={() => setToggled({ when: openByDefault, open: !expanded })}
        aria-expanded={expanded}
        aria-controls={detailsId}
        className="flex w-full items-center gap-2.5 text-left"
      >
        <span
          aria-hidden="true"
          className="h-1.5 w-1.5 flex-none rounded-full"
          style={{ background: TONE_DOT[tone] }}
        />
        <span className="min-w-0 flex-1 truncate text-[13px] text-[color:var(--dp-text)]">
          {label}
        </span>
        <span className="font-mono text-[11px] text-[color:var(--dp-text-dimmer)]">
          {t("overview.engine.why")}
        </span>
        <ChevronDown
          size={14}
          strokeWidth={1.7}
          className={cn(
            "flex-none text-[color:var(--dp-text-dimmer)] transition-transform",
            expanded && "rotate-180",
          )}
        />
      </button>
      {expanded && (
        <div id={detailsId} className="mt-2.5 grid gap-1.5 pl-4 text-[12px] leading-snug">
          <div className="flex gap-3">
            <span className="w-14 flex-none font-mono text-[11px] text-[color:var(--dp-text-dimmer)]">
              {t("control.engineStatus.why")}
            </span>
            <span className="flex-1 text-[color:var(--dp-text-dim)]">{details.why}</span>
          </div>
          <div className="flex gap-3">
            <span className="w-14 flex-none font-mono text-[11px] text-[color:var(--dp-text-dimmer)]">
              {t("control.engineStatus.next")}
            </span>
            <span className="flex-1 text-[color:var(--dp-text-dim)]">
              {hold ? (
                <TimeText intervalMs={15_000} render={(now) => narrateHoldNext(hold, now, t)} />
              ) : (
                details.next
              )}
            </span>
          </div>
        </div>
      )}
      {errorText && (
        <div className="mt-2.5 flex gap-3 border-t border-[color:var(--dp-border)] pt-2.5 font-mono text-[11px]">
          <span className="flex-none text-[color:var(--dp-text-dimmer)]">
            {t("overview.engine.lastError")}
          </span>
          <span
            className="min-w-0 flex-1 truncate text-[color:var(--dp-signal-warn)]"
            title={errorText}
          >
            {errorText}
          </span>
        </div>
      )}
    </section>
  );
});
