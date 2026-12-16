import * as React from "react";

/** Rows shown at once: more than any window is high. */
export const FIRST_ROWS = 40;
/** Rows added per step afterwards, few enough to keep the window responsive. */
export const ROWS_PER_STEP = 60;

/** The leading groups that hold at least `rows` rows (a group is never split). */
export function leadingGroups<T extends { rows: readonly unknown[] }>(
  groups: readonly T[],
  rows: number,
): T[] {
  const shown: T[] = [];
  let count = 0;
  for (const group of groups) {
    if (count >= rows) break;
    shown.push(group);
    count += group.rows.length;
  }
  return shown;
}

/**
 * Renders a long list in steps. Hundreds of drops at once froze the view for up to
 * 0.2 s on every visit; now the first screen is there at once and the rest follows.
 */
export function useProgressiveGroups<T extends { rows: readonly unknown[] }>(groups: T[]): T[] {
  const [limit, setLimit] = React.useState(FIRST_ROWS);
  const shown = React.useMemo(() => leadingGroups(groups, limit), [groups, limit]);
  const complete = shown.length === groups.length;
  React.useEffect(() => {
    if (complete) return;
    const timer = setTimeout(() => {
      React.startTransition(() => setLimit((n) => n + ROWS_PER_STEP));
    }, 0);
    return () => clearTimeout(timer);
  }, [complete, limit]);
  return shown;
}
