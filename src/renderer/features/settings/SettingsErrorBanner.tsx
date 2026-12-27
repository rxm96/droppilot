import { Button } from "@renderer/shared/components/ui/button";
import type { SettingsError } from "@renderer/shared/hooks/app/useSettingsStore";
import { useI18n } from "@renderer/shared/i18n";
import { AlertTriangle, X } from "@renderer/shared/lib/icons";

/**
 * The last failed settings action, pinned to the top of the settings page so it
 * is visible from every section. Stays until the next successful save or until
 * the user closes it.
 */
export function SettingsErrorBanner({
  error,
  onDismiss,
}: {
  error: SettingsError | null | undefined;
  onDismiss?: () => void;
}) {
  const { t } = useI18n();
  return (
    // `contents`: the live region is always in the DOM (so screen readers announce
    // new errors) but takes no space, and no flex gap, while it is empty.
    <div role="alert" className="contents">
      {error && (
        <div className="sticky top-2 z-10 flex items-start gap-2 rounded-[var(--dp-radius-md)] border border-[color:color-mix(in_srgb,var(--dp-signal-err)_45%,var(--dp-border))] bg-[color:color-mix(in_srgb,var(--dp-signal-err)_6%,var(--dp-bg-elevated))] py-1.5 pr-1.5 pl-3 text-[12px] text-[color:var(--dp-text)] shadow-[0_4px_12px_rgba(0,0,0,0.12)]">
          <AlertTriangle
            aria-hidden
            className="mt-[5px] h-3.5 w-3.5 shrink-0 text-[color:var(--dp-signal-err)]"
          />
          <p className="m-0 min-w-0 flex-1 py-[3px]">
            <span className="font-medium">{t(error.key)}</span>
            {error.detail && (
              <span className="ml-2 break-words text-[color:var(--dp-text-dim)]">
                {error.detail}
              </span>
            )}
          </p>
          {onDismiss && (
            <Button
              variant="dp-ghost"
              size="dp-sm"
              className="h-6 w-6 shrink-0 rounded-[var(--dp-radius-xs)] px-0"
              onClick={onDismiss}
              aria-label={t("settings.error.dismiss")}
            >
              <X aria-hidden className="h-3.5 w-3.5" />
            </Button>
          )}
        </div>
      )}
    </div>
  );
}
