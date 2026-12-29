import type { Announcements, ScreenReaderInstructions } from "@dnd-kit/core";

type Translate = (key: string, vars?: Record<string, string | number>) => string;

/**
 * What a screen reader hears while a game is dragged with the keyboard, in the
 * app's language. dnd-kit's own texts are English only.
 */
export function gameDragAccessibility(
  t: Translate,
  games: string[],
): { announcements: Announcements; screenReaderInstructions: ScreenReaderInstructions } {
  /** "position 2 of 5" for the slot of the game the dragged one is over. */
  const place = (overId: string | number) => ({
    position: games.indexOf(String(overId)) + 1,
    count: games.length,
  });
  return {
    screenReaderInstructions: { draggable: t("games.drag.instructions") },
    announcements: {
      onDragStart: ({ active }) => t("games.drag.picked", { game: String(active.id) }),
      onDragOver: ({ active, over }) =>
        over ? t("games.drag.over", { game: String(active.id), ...place(over.id) }) : undefined,
      onDragEnd: ({ active, over }) =>
        over
          ? t("games.drag.dropped", { game: String(active.id), ...place(over.id) })
          : t("games.drag.cancelled", { game: String(active.id) }),
      onDragCancel: ({ active }) => t("games.drag.cancelled", { game: String(active.id) }),
    },
  };
}
