import type * as React from "react";
import { cn } from "@renderer/shared/lib/utils";

export type EmptyStateProps = {
  text: string;
  hint?: string;
  /** The hint is a technical reason (mono). */
  mono?: boolean;
  /** At most one button. */
  action?: React.ReactNode;
};

/** An empty or failed panel: one sentence, an optional hint, at most one button. */
export function EmptyState({ text, hint, mono, action }: EmptyStateProps) {
  return (
    <div className="flex flex-col items-center gap-1.5 rounded-[var(--dp-radius-xl)] border border-[color:var(--dp-border)] bg-[color:var(--dp-bg-elevated)] px-5 py-12 text-center">
      <p className="m-0 text-[14px] text-[color:var(--dp-text)]">{text}</p>
      {hint && (
        <p
          className={cn(
            "m-0 max-w-[52ch] text-[color:var(--dp-text-dim)]",
            mono ? "font-mono text-[11px]" : "text-[13px] leading-snug",
          )}
        >
          {hint}
        </p>
      )}
      {action && <div className="mt-3">{action}</div>}
    </div>
  );
}
