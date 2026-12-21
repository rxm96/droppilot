import { cn } from "@renderer/shared/lib/utils";
import { useI18n } from "@renderer/shared/i18n";
import { Pause, Play } from "@renderer/shared/lib/icons";
import type { AutopilotState } from "@renderer/features/overview/overviewModel";

export type AutopilotChipProps = {
  state: AutopilotState;
  /** The session is still being checked: no state yet, so no "off" flash. */
  checking?: boolean;
  onToggle: () => void;
};

/**
 * `● autopilot · running  ❚❚` in the nav's right slot: the app's one pause /
 * resume control. The icon shows what a click does.
 */
export function AutopilotChip({ state, checking = false, onToggle }: AutopilotChipProps) {
  const { t } = useI18n();
  const paused = !checking && state === "paused";
  const off = checking || state === "off";
  const label = checking
    ? t("autopilot.chip.checking")
    : off
      ? t("autopilot.chip.off")
      : paused
        ? t("autopilot.chip.paused")
        : t("autopilot.chip.running");
  const action = checking
    ? t("nav.account.checking")
    : off
      ? t("autopilot.title.off")
      : paused
        ? t("autopilot.title.resume")
        : t("autopilot.title.pause");
  const ActionIcon = paused ? Play : Pause;
  return (
    <button
      type="button"
      onClick={onToggle}
      disabled={off}
      // Visible text first (label in name), then what the click does.
      aria-label={`${label}, ${action}`}
      title={action}
      className={cn(
        "inline-flex h-[30px] items-center gap-2 rounded-[var(--dp-radius-md)] border pl-2.5 pr-2 font-mono text-[12px] text-[color:var(--dp-text)] transition-colors hover:bg-[color:var(--dp-bg-elevated-2)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[color:var(--dp-accent)] disabled:pointer-events-none disabled:opacity-60",
        paused
          ? "border-[color-mix(in_srgb,var(--dp-signal-warn)_40%,transparent)]"
          : "border-[color:var(--dp-border)]",
      )}
    >
      <span
        aria-hidden="true"
        className="h-[7px] w-[7px] rounded-full"
        style={{
          background: paused
            ? "var(--dp-signal-warn)"
            : off
              ? "var(--dp-text-dimmer)"
              : "var(--dp-signal-ok)",
        }}
      />
      {label}
      {!off && (
        <span
          aria-hidden="true"
          className={cn(
            "ml-0.5 flex h-4 items-center border-l pl-2",
            paused
              ? "border-[color-mix(in_srgb,var(--dp-signal-warn)_40%,transparent)] text-[color:var(--dp-signal-warn)]"
              : "border-[color:var(--dp-border)] text-[color:var(--dp-text-dim)]",
          )}
        >
          <ActionIcon size={12} strokeWidth={2} fill="currentColor" />
        </span>
      )}
    </button>
  );
}
