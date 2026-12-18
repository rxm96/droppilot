// Pure rows for the overview's "switch channel" popover. No React imports.

import { DropChannelRestriction, type ChannelAllowlist } from "@renderer/shared/domain/dropDomain";
import type { ChannelEntry } from "@renderer/shared/types";

/** Most viewers first; ties by name. */
export const sortChannelsByViewers = (channels: ChannelEntry[]): ChannelEntry[] =>
  [...channels].sort((left, right) => {
    if (right.viewers !== left.viewers) {
      return right.viewers - left.viewers;
    }
    return left.displayName.localeCompare(right.displayName);
  });

export type ChannelPickerRow = {
  channel: ChannelEntry;
  /** False when the drop allowlist excludes the channel: watching it earns nothing. */
  countsDrops: boolean;
  isCurrent: boolean;
};

/** Live channels of the target game, most viewers first, filtered by name or login. */
export function buildChannelPickerRows(input: {
  channels: ChannelEntry[];
  allowlist: ChannelAllowlist | null;
  watchingId: string | null;
  query: string;
}): ChannelPickerRow[] {
  const restriction = DropChannelRestriction.fromAllowlist(input.allowlist);
  const allowlist = restriction.hasConstraints ? restriction : null;
  const needle = input.query.trim().toLowerCase();
  return sortChannelsByViewers(input.channels)
    .filter(
      (c) =>
        !needle ||
        c.displayName.toLowerCase().includes(needle) ||
        c.login.toLowerCase().includes(needle),
    )
    .map((channel) => ({
      channel,
      countsDrops: allowlist ? allowlist.allowsChannel(channel) : true,
      isCurrent: channel.id === input.watchingId,
    }));
}
