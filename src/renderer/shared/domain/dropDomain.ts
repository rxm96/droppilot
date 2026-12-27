const normalizeId = (value: unknown): string => String(value ?? "").trim();

const normalizeLogin = (value: unknown): string =>
  String(value ?? "")
    .trim()
    .toLowerCase();

export type ChannelAllowlist = {
  ids: string[];
  logins: string[];
};

type ChannelLike = {
  id?: string;
  login?: string;
};

/**
 * Normalized channel restriction for drops/campaigns.
 * Handles both id-based and login-based allowlists.
 */
export class DropChannelRestriction {
  readonly ids: ReadonlySet<string>;
  readonly logins: ReadonlySet<string>;

  constructor(input?: { ids?: string[]; logins?: string[] }) {
    this.ids = new Set(
      (input?.ids ?? []).map((value) => normalizeId(value)).filter((value) => value.length > 0),
    );
    this.logins = new Set(
      (input?.logins ?? [])
        .map((value) => normalizeLogin(value))
        .filter((value) => value.length > 0),
    );
  }

  static fromAllowlist(allowlist?: ChannelAllowlist | null): DropChannelRestriction {
    return new DropChannelRestriction({
      ids: allowlist?.ids,
      logins: allowlist?.logins,
    });
  }

  get hasConstraints(): boolean {
    return this.ids.size > 0 || this.logins.size > 0;
  }

  matchesId(channelId: unknown): boolean {
    const normalized = normalizeId(channelId);
    return normalized.length > 0 && this.ids.has(normalized);
  }

  matchesLogin(channelLogin: unknown): boolean {
    const normalized = normalizeLogin(channelLogin);
    return normalized.length > 0 && this.logins.has(normalized);
  }

  allowsChannel(channel: ChannelLike): boolean {
    if (!this.hasConstraints) return true;
    if (this.matchesId(channel.id)) return true;
    if (this.matchesLogin(channel.login)) return true;
    return false;
  }
}
