/** game name (trimmed) → epoch ms until which the game is blocked. */
export type GameCooldownMap = Record<string, number>;

export const isGameInCooldown = (map: GameCooldownMap, rawGame: string, now: number): boolean => {
  const game = rawGame.trim();
  if (!game) return false;
  const until = map[game];
  return typeof until === "number" && Number.isFinite(until) && until > now;
};
