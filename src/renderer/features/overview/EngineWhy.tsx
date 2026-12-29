import * as React from "react";
import { ChevronDown } from "@renderer/shared/lib/icons";
import { cn } from "@renderer/shared/lib/utils";
import { useI18n } from "@renderer/shared/i18n";
import { TwitchNotice } from "@renderer/shared/components/TwitchNotice";
import type { TwitchNotice as TwitchNoticeState } from "@renderer/shared/domain/loadState";
import type { ErrorInfo } from "@renderer/shared/types";
import { resolveErrorMessage } from "@renderer/shared/utils/errors";
import {
  mapWatchEngineDecisionDetails,
  mapWatchEngineDecisionLabel,
  watchEngineTone,
  type WatchEngineDecision,
  type WatchEngineSuppressionReason,
} from "./engineVoice";

export type EngineWhyProps = {
  decision: WatchEngineDecision;
  suppressionReason: WatchEngineSuppressionReason | null;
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
 * closed until opened, plus the Twitch-unreachable notice with Retry and the
 * last watch error.
 */
export const EngineWhy = React.memo(function EngineWhy({
  decision,
  suppressionReason,
  recovering,
  watchError,
  twitchNotice,
  onRetryTwitch,
  retryingTwitch,
}: EngineWhyProps) {
  const { t } = useI18n();
  const [expanded, setExpanded] = React.useState(false);
  const detailsId = React.useId();
  const tone = recovering ? "warn" : watchEngineTone(decision);
  const label = recovering
    ? mapWatchEngineDecisionLabel("watching-recover", null, t)
    : mapWatchEngineDecisionLabel(decision, suppressionReason, t);
  const details = recovering
    ? mapWatchEngineDecisionDetails("watching-recover", null, t)
    : mapWatchEngineDecisionDetails(decision, suppressionReason, t);
  const errorText = watchError ? resolveErrorMessage(t, watchError) : null;
  // The drops never loaded: "none of your games has a drop" would be a guess.
  // The notice above says what is known.
  const unknown = twitchNotice?.kind === "failed" && decision === "no-target";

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
          className={unknown ? undefined : "mb-3"}
        />
      )}
      {!unknown && (
        <>
          <button
            type="button"
            onClick={() => setExpanded((open) => !open)}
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
            <dl
              id={detailsId}
              className="mt-2.5 grid grid-cols-[auto_1fr] gap-x-3 gap-y-1.5 pl-4 text-[12px] leading-snug"
            >
              <dt className="font-mono text-[11px] text-[color:var(--dp-text-dimmer)]">
                {t("control.engineStatus.why")}
              </dt>
              <dd className="text-[color:var(--dp-text-dim)]">{details.why}</dd>
              <dt className="font-mono text-[11px] text-[color:var(--dp-text-dimmer)]">
                {t("control.engineStatus.next")}
              </dt>
              <dd className="text-[color:var(--dp-text-dim)]">{details.next}</dd>
            </dl>
          )}
        </>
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
