/**
 * The minutes a typed draft stands for, held inside `min`..`max`. `null` when
 * the draft holds no number (an emptied field): the field then keeps its value.
 */
export function minutesFromDraft(draft: string, min: number, max = Infinity): number | null {
  if (draft.trim() === "") return null;
  const typed = Number(draft);
  if (!Number.isFinite(typed)) return null;
  return Math.min(max, Math.max(min, typed));
}
