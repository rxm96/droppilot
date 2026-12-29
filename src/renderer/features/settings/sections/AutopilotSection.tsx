import { useI18n } from "@renderer/shared/i18n";
import { MinutesField } from "../MinutesField";
import { SettingRow } from "../SettingRow";
import { SettingsPanel } from "../SettingsPanel";
import { SettingsToggle } from "../SettingsToggle";
import {
  MIN_REFRESH_MINUTES,
  msToMinutes,
  refreshFromMaxMinutes,
  refreshFromMinMinutes,
} from "./refreshIntervalField";

export type AutopilotSectionProps = {
  id: string;
  autoClaim: boolean;
  setAutoClaim: (val: boolean) => void;
  autoSelect: boolean;
  setAutoSelect: (val: boolean) => void;
  autoSwitchEnabled: boolean;
  setAutoSwitchEnabled: (val: boolean) => void;
  refreshMinMs: number;
  refreshMaxMs: number;
  setRefreshIntervals: (minMs: number, maxMs: number) => void;
  allowUnlinkedGames: boolean;
  setAllowUnlinkedGames: (val: boolean) => void;
  enableBadgesEmotes: boolean;
  setEnableBadgesEmotes: (val: boolean) => void;
  onOpenGames: () => void;
};

/** What the autopilot does on its own: claiming, picking and leaving streams, drop checks. */
export function AutopilotSection(props: AutopilotSectionProps) {
  const { t } = useI18n();
  const toggle = (label: string, checked: boolean, onChange: (v: boolean) => void) => (
    <SettingsToggle checked={checked} onChange={onChange} ariaLabel={label} />
  );
  return (
    <SettingsPanel
      id={props.id}
      title={t("settings.section.autopilot")}
      footer={
        <p className="m-0 mt-2 font-mono text-[11px] text-[color:var(--dp-text-dimmer)]">
          {t("settings.autopilot.gamesHint")}{" "}
          <button
            type="button"
            onClick={props.onOpenGames}
            className="text-[color:var(--dp-accent)] hover:text-[color:var(--dp-text)]"
          >
            {t("settings.autopilot.gamesLink")}
          </button>
        </p>
      }
    >
      <SettingRow
        label={t("settings.row.autoClaim.label")}
        description={t("settings.row.autoClaim.description")}
        control={toggle(t("settings.row.autoClaim.label"), props.autoClaim, props.setAutoClaim)}
      />
      <SettingRow
        label={t("settings.row.autoSelect.label")}
        description={t("settings.row.autoSelect.description")}
        control={toggle(t("settings.row.autoSelect.label"), props.autoSelect, props.setAutoSelect)}
      />
      <SettingRow
        label={t("settings.row.autoSwitch.label")}
        description={t("settings.row.autoSwitch.description")}
        control={toggle(
          t("settings.row.autoSwitch.label"),
          props.autoSwitchEnabled,
          props.setAutoSwitchEnabled,
        )}
      />
      <SettingRow
        label={t("settings.row.refreshInterval.label")}
        description={t("settings.row.refreshInterval.description")}
        control={
          <div className="flex items-center gap-2 font-mono text-[11px] text-[color:var(--dp-text-dimmer)]">
            <span>{t("settings.unit.every")}</span>
            <MinutesField
              value={msToMinutes(props.refreshMinMs)}
              min={MIN_REFRESH_MINUTES}
              className="w-20"
              ariaLabel={t("settings.aria.minIntervalMinutes")}
              onCommit={(minutes) => {
                const { minMs, maxMs } = refreshFromMinMinutes(minutes, props.refreshMaxMs);
                props.setRefreshIntervals(minMs, maxMs);
              }}
            />
            <span>{t("settings.unit.to")}</span>
            <MinutesField
              value={msToMinutes(props.refreshMaxMs)}
              min={MIN_REFRESH_MINUTES}
              className="w-20"
              ariaLabel={t("settings.aria.maxIntervalMinutes")}
              onCommit={(minutes) => {
                const { minMs, maxMs } = refreshFromMaxMinutes(minutes, props.refreshMinMs);
                props.setRefreshIntervals(minMs, maxMs);
              }}
            />
            <span>{t("settings.unit.min")}</span>
          </div>
        }
      />
      <SettingRow
        label={t("settings.row.allowUnlinked.label")}
        description={t("settings.row.allowUnlinked.description")}
        control={toggle(
          t("settings.row.allowUnlinked.label"),
          props.allowUnlinkedGames,
          props.setAllowUnlinkedGames,
        )}
      />
      <SettingRow
        label={t("settings.row.badgesEmotes.label")}
        description={t("settings.row.badgesEmotes.description")}
        control={toggle(
          t("settings.row.badgesEmotes.label"),
          props.enableBadgesEmotes,
          props.setEnableBadgesEmotes,
        )}
      />
    </SettingsPanel>
  );
}
