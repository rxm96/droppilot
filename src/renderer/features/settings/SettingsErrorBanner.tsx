import { useI18n } from "@renderer/shared/i18n";
import type { SettingsError } from "@renderer/shared/hooks/app/useSettingsStore";

/**
 * The last failed settings action, pinned to the top of the settings page so it
 * is visible from every section. Stays until the next successful save.
 */
export function SettingsErrorBanner({ error }: { error: SettingsError | null | undefined }) {
  const { t } = useI18n();
  return (
    // `contents`: the live region is always in the DOM (so screen readers announce
    // new errors) but takes no space, and no flex gap, while it is empty.
    <div role="alert" className="contents">
      {error && (
        <div className="sticky top-0 z-10 rounded-[var(--dp-radius-md)] border border-[color:color-mix(in_srgb,var(--dp-signal-err)_35%,var(--dp-border))] bg-[color:color-mix(in_srgb,var(--dp-signal-err)_10%,var(--dp-bg-elevated))] px-3 py-2 text-[12px] text-[color:var(--dp-signal-err)]">
          <span className="font-medium">{t(error.key)}</span>
          {error.detail && (
            <span className="ml-2 break-words text-[color:var(--dp-text-dim)]">{error.detail}</span>
          )}
        </div>
      )}
    </div>
  );
}
