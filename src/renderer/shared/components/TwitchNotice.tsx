import { Button } from "@renderer/shared/components/ui/button";
import { formatClockSince } from "@renderer/features/overview/formatters";
import type { TwitchNotice as Notice } from "@renderer/shared/domain/loadState";
import { useI18n } from "@renderer/shared/i18n";
import { cn } from "@renderer/shared/lib/utils";
import { resolveErrorMessage } from "@renderer/shared/utils/errors";

export type TwitchNoticeProps = {
  notice: Notice;
  onRetry: () => void;
  /** A drop check is running; the button waits for it. */
  retrying: boolean;
  className?: string;
};

/**
 * Twitch did not answer the last drop check. Amber only as dot and border: the
 * old data is still usable and the autopilot retries by itself. One button.
 */
export function TwitchNotice({ notice, onRetry, retrying, className }: TwitchNoticeProps) {
  const { t } = useI18n();
  const headline =
    notice.kind === "failed"
      ? t("twitch.failed")
      : notice.since !== null
        ? t("twitch.stale", { time: formatClockSince(notice.since, Date.now()) })
        : t("twitch.staleUnknown");
  return (
    <div
      role="status"
      className={cn(
        "flex flex-wrap items-center gap-x-3 gap-y-2 rounded-[var(--dp-radius-md)] border border-[color-mix(in_srgb,var(--dp-signal-warn)_40%,transparent)] bg-[color:var(--dp-warn-soft)] px-4 py-2.5",
        className,
      )}
    >
      <span
        aria-hidden="true"
        className="h-1.5 w-1.5 flex-none rounded-full bg-[color:var(--dp-signal-warn)]"
      />
      <div className="min-w-0 flex-1">
        <div className="text-[13px] text-[color:var(--dp-text)]">{headline}</div>
        <div className="font-mono text-[11px] text-[color:var(--dp-text-dim)]">
          {resolveErrorMessage(t, notice.error)}
        </div>
      </div>
      <Button variant="dp-outline" size="dp-sm" onClick={onRetry} disabled={retrying}>
        {retrying ? t("drops.refreshing") : t("common.tryAgain")}
      </Button>
    </div>
  );
}
