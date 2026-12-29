import * as React from "react";
import { Input } from "@renderer/shared/components/ui/input";
import { minutesFromDraft } from "./minutesDraft";

type MinutesFieldProps = {
  /** The saved value in whole minutes. */
  value: number;
  min: number;
  max?: number;
  disabled?: boolean;
  ariaLabel: string;
  className?: string;
  /** Receives the typed minutes, held inside `min`..`max`. */
  onCommit: (minutes: number) => void;
};

/**
 * Number input for a value in minutes. While it is edited it holds a local
 * draft, so typing is never clamped mid-entry: the leading "1" of "120" must
 * not snap to a 60-minute floor, and "30" must not turn into "130" behind a "1"
 * the field put back. The limits apply on blur or Enter, and only then the
 * value is saved. An emptied field keeps the saved value.
 */
export function MinutesField({
  value,
  min,
  max,
  disabled,
  ariaLabel,
  className,
  onCommit,
}: MinutesFieldProps) {
  const [draft, setDraft] = React.useState<string | null>(null);
  const commit = () => {
    if (draft === null) return;
    const minutes = minutesFromDraft(draft, min, max);
    if (minutes !== null && minutes !== value) onCommit(minutes);
    setDraft(null);
  };
  return (
    <Input
      tone="dp"
      type="number"
      min={min}
      max={max}
      value={draft ?? String(value)}
      onChange={(e) => setDraft(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === "Enter") e.currentTarget.blur();
      }}
      disabled={disabled}
      aria-label={ariaLabel}
      className={className}
    />
  );
}
