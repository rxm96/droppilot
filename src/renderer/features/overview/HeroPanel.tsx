import { Button } from "@renderer/shared/components/ui/button";
import { Skeleton } from "@renderer/shared/components/ui/skeleton";
import { ExternalLink } from "@renderer/shared/lib/icons";
import { cn } from "@renderer/shared/lib/utils";
import { useI18n } from "@renderer/shared/i18n";
import { TimeText } from "@renderer/shared/components/TimeText";
import type { ClaimStatus, WatchingState } from "@renderer/shared/types";
import { resolveErrorMessage } from "@renderer/shared/utils/errors";
import {
  formatEndsIn,
  formatReadyAt,
  formatRelative,
  heroMinutesLeft,
  resolveHeroProgress,
} from "./formatters";
import { narrateClaim } from "./claimNarration";
import { narrateHold, type EngineHold } from "./engineVoice";
import {
  channelInitials,
  heroTimeLeft,
  resolveHeroHeadline,
  type HeroState,
} from "./overviewModel";
import { ChannelPicker, type ChannelPickerProps } from "./ChannelPicker";

export type HeroPanelProps = {
  state: HeroState;
  /** The stall tracker is recovering: minutes stopped counting. */
  recovering: boolean;
  /** The game the engine holds back, with its countdown (resolveEngineHold). */
  hold: EngineHold | null;
  activeGame: string;
  campaignName?: string;
  campaignEndsAt?: string;
  dropTitle?: string;
  /** Live ETA of the active drop; null while paused/idle or when unpredictable. */
  dropEta: number | null;
  dropEarned: number | null;
  dropRequired: number | null;
  /** The active drop's own percent (never the game aggregate). */
  dropProgress: number | null;
  autoClaim: boolean;
  watching: WatchingState;
  watchingViewers: number | null;
  isManualPick: boolean;
  lastWatchOk: number;
  claimStatus: ClaimStatus | null;
  onOpenStream: (login: string) => void;
  /** A sign-in window is open. */
  signingIn: boolean;
  /** Why the last sign-in failed (i18n key or message); null when it did not. */
  signInError: string | null;
  onSignIn: () => void;
  picker: ChannelPickerProps;
};

const KICKER_TONE: Record<HeroState, string> = {
  loading: "text-[color:var(--dp-text-dimmer)]",
  earning: "text-[color:var(--dp-accent)]",
  paused: "text-[color:var(--dp-signal-warn)]",
  "watching-no-drop": "text-[color:var(--dp-signal-warn)]",
  "idle-hold": "text-[color:var(--dp-signal-warn)]",
  "idle-drops-failed": "text-[color:var(--dp-signal-warn)]",
  off: "text-[color:var(--dp-text-dimmer)]",
  "idle-no-target": "text-[color:var(--dp-text-dimmer)]",
  "idle-nothing-to-farm": "text-[color:var(--dp-text-dimmer)]",
  "idle-no-channels": "text-[color:var(--dp-text-dimmer)]",
  "idle-channels-error": "text-[color:var(--dp-signal-warn)]",
  "idle-starting": "text-[color:var(--dp-text-dimmer)]",
};

const KICKER_KEY: Record<HeroState, string> = {
  loading: "overview.hero.kicker.starting",
  earning: "overview.hero.kicker.earning",
  paused: "overview.hero.kicker.paused",
  "watching-no-drop": "overview.hero.kicker.noDrop",
  "idle-hold": "overview.hero.kicker.hold",
  "idle-drops-failed": "overview.hero.kicker.dropsError",
  off: "overview.hero.kicker.off",
  "idle-no-target": "overview.hero.kicker.waiting",
  "idle-nothing-to-farm": "overview.hero.kicker.nothingToFarm",
  "idle-no-channels": "overview.hero.kicker.waiting",
  "idle-channels-error": "overview.hero.kicker.channelsError",
  "idle-starting": "overview.hero.kicker.waiting",
};

const SECTION =
  "flex flex-col gap-4 rounded-[var(--dp-radius-xl)] border bg-[color:var(--dp-bg-elevated)] px-[26px] pt-6 pb-[22px]";

/**
 * Session or first drops still loading: the real layout with placeholders, so
 * nothing jumps when the data arrives. The buttons stay, disabled.
 */
function HeroLoading({ picker }: { picker: ChannelPickerProps }) {
  const { t } = useI18n();
  return (
    <section
      aria-label={t("overview.hero.loadingSr")}
      aria-busy="true"
      className={cn(SECTION, "border-[color:var(--dp-border)]")}
    >
      <span role="status" className="sr-only">
        {t("overview.hero.loadingSr")}
      </span>
      <div className="flex justify-between gap-4 font-mono text-[11px]">
        <span className={KICKER_TONE.loading}>{t(KICKER_KEY.loading)}</span>
        <Skeleton className="h-[11px] w-[150px]" />
      </div>
      <div className="flex flex-wrap items-end justify-between gap-6">
        <div className="min-w-[200px] flex-1">
          <div className="flex h-[35px] items-center">
            <Skeleton className="h-[26px] w-[62%]" />
          </div>
          <div className="mt-1.5 flex h-[21px] items-center">
            <Skeleton className="h-[14px] w-[44%]" />
          </div>
        </div>
        <div className="text-right">
          <div className="font-mono text-[30px] font-medium leading-none text-[color:var(--dp-text-dimmer)]">
            —
          </div>
          <div className="mt-1.5 font-mono text-[11px] text-[color:var(--dp-text-dim)]">
            {t("overview.hero.loadingLine")}
          </div>
        </div>
      </div>
      <div>
        <div className="h-1 rounded-[2px] bg-[color:var(--dp-border)]" />
        <div className="mt-2 flex font-mono text-[11px]">
          <Skeleton className="h-[11px] w-[120px]" />
          {"\u00a0"}
        </div>
      </div>
      <div className="flex flex-wrap items-center gap-3 border-t border-[color:var(--dp-border)] pt-3.5">
        <div className="flex min-w-[200px] flex-1 items-center gap-2.5">
          <Skeleton className="h-7 w-7 rounded-full" />
          <Skeleton className="h-3 w-[110px]" />
        </div>
        <ChannelPicker {...picker} disabled />
      </div>
    </section>
  );
}

/** Signed out (or the sign-in failed): one sentence and one way in. */
function HeroSignedOut({
  signingIn,
  signInError,
  onSignIn,
}: Pick<HeroPanelProps, "signingIn" | "signInError" | "onSignIn">) {
  const { t } = useI18n();
  const failed = signInError !== null && !signingIn;
  return (
    <section
      aria-labelledby="hero-title"
      className={cn(SECTION, "border-[color:var(--dp-border)]")}
    >
      <div className="font-mono text-[11px]">
        <span className={KICKER_TONE.off}>{t(KICKER_KEY.off)}</span>
      </div>
      <div className="min-w-0">
        <h1
          id="hero-title"
          className="m-0 text-[28px] font-semibold leading-tight tracking-[-0.01em] text-[color:var(--dp-text)]"
        >
          {t("overview.hero.title.off")}
        </h1>
        <p className="mt-1.5 mb-0 text-[14px] text-[color:var(--dp-text-dim)]">
          {failed ? t("overview.hero.loginFailed") : t("overview.hero.sub.off")}
        </p>
      </div>
      <div className="flex flex-wrap items-center gap-3 border-t border-[color:var(--dp-border)] pt-3.5">
        <div
          className={cn(
            "min-w-[200px] flex-1 text-[color:var(--dp-text-dim)]",
            failed ? "font-mono text-[11px]" : "text-[13px]",
          )}
        >
          {failed ? resolveErrorMessage(t, { message: signInError }) : t("overview.hero.offHint")}
        </div>
        <Button variant="dp-primary" size="dp-lg" onClick={onSignIn} disabled={signingIn}>
          {signingIn
            ? t("session.login")
            : failed
              ? t("common.tryAgain")
              : t("overview.hero.signIn")}
        </Button>
      </div>
    </section>
  );
}

export function HeroPanel(props: HeroPanelProps) {
  if (props.state === "loading") return <HeroLoading picker={props.picker} />;
  if (props.state === "off") return <HeroSignedOut {...props} />;
  return <HeroActive {...props} state={props.state} />;
}

function HeroActive({
  state,
  recovering: stalled,
  hold,
  activeGame,
  campaignName,
  campaignEndsAt,
  dropTitle,
  dropEta,
  dropEarned,
  dropRequired,
  dropProgress,
  autoClaim,
  watching,
  watchingViewers,
  isManualPick,
  lastWatchOk,
  claimStatus,
  onOpenStream,
  picker,
}: HeroPanelProps & { state: Exclude<HeroState, "loading" | "off"> }) {
  const { t, language } = useI18n();
  const paused = state === "paused";
  const channelName = watching?.name || watching?.login || "";
  const progressPct = resolveHeroProgress(dropProgress);
  const hasDrop = dropRequired !== null && dropEarned !== null && dropRequired > 0;
  const hasEta = typeof dropEta === "number" && Number.isFinite(dropEta);
  const drop = dropTitle?.trim() ?? "";
  const title =
    state === "idle-drops-failed"
      ? t("twitch.failed")
      : drop || activeGame || hold?.game || t("overview.hero.title.nothing");
  const headline = resolveHeroHeadline({
    state,
    recovering: stalled,
    hasEta,
    hasDrop: drop.length > 0,
  });

  // A finished drop waiting for its claim: "no ready time yet" would be wrong.
  const noMinutesLeft =
    heroMinutesLeft({ eta: null, earned: dropEarned, required: dropRequired, now: 0 }) === 0;

  // The clock sits inside a translated sentence whose word order differs per
  // language: translate with a sentinel, split on it, render the clock in mono.
  const headlineText = (() => {
    switch (headline) {
      case "ready-around": {
        const clock = formatReadyAt(dropEta, Date.now())?.clock ?? "";
        const [before, after = ""] = t("overview.hero.headline.readyAround", {
          drop,
          clock: "\u0000",
        }).split("\u0000");
        return (
          <>
            {before}
            <span className="font-mono font-medium tabular-nums">{clock}</span>
            {after}
          </>
        );
      }
      case "being-earned":
        return t("overview.hero.headline.beingEarned", { drop });
      case "recovering":
        return t("overview.hero.headline.recovering", { drop });
      case "paused":
        return t("overview.hero.headline.paused", { drop });
      case "title":
        return title;
    }
  })();

  const sentence = (() => {
    switch (state) {
      case "earning":
        if (headline === "recovering") return t("overview.hero.sub.recovering");
        return autoClaim
          ? t("overview.hero.sub.earningAutoClaim", { channel: channelName })
          : t("overview.hero.sub.earningManualClaim", { channel: channelName });
      case "paused":
        return t("overview.hero.sub.paused");
      case "watching-no-drop":
        return t("overview.hero.sub.noDrop", { channel: channelName });
      case "idle-hold":
        return hold ? (
          <TimeText intervalMs={15_000} render={(now) => narrateHold(hold, now, t)} />
        ) : null;
      case "idle-drops-failed":
        return t("overview.hero.sub.dropsError");
      case "idle-no-target":
        return t("overview.hero.sub.noTarget");
      case "idle-nothing-to-farm":
        return t("overview.hero.sub.nothingToFarm", { game: activeGame });
      case "idle-no-channels":
        return t("overview.hero.sub.noChannels", { game: activeGame });
      case "idle-channels-error":
        return t("overview.hero.sub.channelsError", { game: activeGame });
      case "idle-starting":
        return t("overview.hero.sub.starting", { game: activeGame });
    }
  })();

  const meta = [activeGame, campaignName?.trim()].filter(Boolean).join(" · ");

  return (
    <section
      aria-labelledby="hero-title"
      className={cn(
        SECTION,
        paused
          ? "border-[color-mix(in_srgb,var(--dp-signal-warn)_25%,transparent)]"
          : "border-[color:var(--dp-border)]",
      )}
    >
      <div className="flex justify-between gap-4 font-mono text-[11px]">
        <span className={headline === "recovering" ? KICKER_TONE.paused : KICKER_TONE[state]}>
          {headline === "recovering" ? t("overview.hero.kicker.recovering") : t(KICKER_KEY[state])}
        </span>
        {meta && (
          <span className="truncate text-[color:var(--dp-text-dimmer)]">
            {meta}
            <TimeText
              intervalMs={60_000}
              render={(now) => {
                const endsIn = formatEndsIn(campaignEndsAt, now);
                return endsIn ? ` · ${t("overview.hero.endsIn", { time: endsIn })}` : null;
              }}
            />
          </span>
        )}
      </div>

      <div className="flex flex-wrap items-end justify-between gap-6">
        <div className="min-w-0 flex-1">
          <h1
            id="hero-title"
            className="m-0 text-[28px] font-semibold leading-tight tracking-[-0.01em] text-[color:var(--dp-text)]"
          >
            {headlineText}
          </h1>
          <p className="mt-1.5 mb-0 text-[14px] text-[color:var(--dp-text-dim)]">{sentence}</p>
        </div>
        <div className="text-right">
          <div className="whitespace-nowrap font-mono text-[30px] font-medium leading-none tabular-nums text-[color:var(--dp-text)]">
            <TimeText
              active={headline === "ready-around"}
              render={(now) => {
                const min = heroMinutesLeft({
                  // Only a shown clock counts down; otherwise the drop's minutes.
                  eta: headline === "ready-around" ? dropEta : null,
                  earned: dropEarned,
                  required: dropRequired,
                  now,
                });
                if (min === null) return "—";
                const left = heroTimeLeft(min);
                return t(left.key, left.vars);
              }}
            />
          </div>
          {headline !== "ready-around" && (paused || !noMinutesLeft) && (
            <div className="mt-1.5 font-mono text-[11px] text-[color:var(--dp-text-dimmer)]">
              {paused ? t("overview.hero.readyPaused") : t("overview.hero.readyUnknown")}
            </div>
          )}
        </div>
      </div>

      <div>
        <div
          role="progressbar"
          aria-label={t("overview.hero.progressAria", { title })}
          aria-valuemin={0}
          aria-valuemax={hasDrop ? dropRequired : 100}
          aria-valuenow={hasDrop ? Math.floor(dropEarned) : 0}
          className="h-1 overflow-hidden rounded-[2px] bg-[color:var(--dp-border)]"
        >
          <div
            className="h-full rounded-[2px]"
            style={{
              width: `${progressPct ?? 0}%`,
              background: paused
                ? "var(--dp-text-dimmer)"
                : "linear-gradient(90deg, color-mix(in srgb, var(--dp-accent) 80%, black), var(--dp-accent))",
            }}
          />
        </div>
        <div className="mt-2 flex justify-between font-mono text-[11px] text-[color:var(--dp-text-dimmer)]">
          <span>
            {hasDrop
              ? t("overview.hero.watched", {
                  watched: Math.floor(dropEarned),
                  required: dropRequired,
                })
              : t("hero.stat.noActiveDrop")}
          </span>
          <span>{progressPct === null ? "" : `${progressPct}%`}</span>
        </div>
      </div>

      <div className="flex flex-wrap items-center gap-3 border-t border-[color:var(--dp-border)] pt-3.5">
        {watching ? (
          <>
            <span
              aria-hidden="true"
              className="grid h-7 w-7 flex-none place-items-center rounded-full bg-[color:var(--dp-accent-soft)] text-[11px] font-semibold text-[color:var(--dp-accent)]"
            >
              {channelInitials(channelName)}
            </span>
            <div className="min-w-[200px] flex-1">
              <div className="flex items-center gap-2 text-[13px] font-medium text-[color:var(--dp-text)]">
                {channelName}
                {isManualPick && (
                  <span
                    title={t("overview.picker.footer")}
                    className="rounded-[var(--dp-radius-xs)] border border-[color:var(--dp-border)] px-1.5 py-px font-mono text-[10px] font-normal text-[color:var(--dp-text-dim)]"
                  >
                    {t("overview.hero.yourPick")}
                  </span>
                )}
              </div>
              <div className="font-mono text-[11px] text-[color:var(--dp-text-dimmer)]">
                {watchingViewers !== null &&
                  `${t("overview.hero.viewers", { count: watchingViewers.toLocaleString(language) })} · `}
                <TimeText
                  render={(now) =>
                    t("overview.hero.lastPing", {
                      time: formatRelative(lastWatchOk, now, language),
                    })
                  }
                />
              </div>
            </div>
          </>
        ) : (
          <div className="min-w-[200px] flex-1 text-[13px] text-[color:var(--dp-text-dim)]">
            {t("overview.hero.noChannel")}
          </div>
        )}
        <ChannelPicker {...picker} />
        {watching?.login && (
          <Button
            variant="dp-outline"
            size="dp-lg"
            onClick={() => onOpenStream(watching.login as string)}
            aria-label={t("overview.hero.openStream")}
            title={t("overview.hero.openStream")}
          >
            <ExternalLink size={14} strokeWidth={1.7} />
          </Button>
        )}
      </div>

      {claimStatus && (
        <div className="-mt-1 font-mono text-[11px]">
          <TimeText
            active={claimStatus.kind === "error" && typeof claimStatus.nextRetryAt === "number"}
            render={(now) => {
              const narration = narrateClaim(claimStatus, now, t);
              if (!narration) return null;
              const toneClass =
                narration.tone === "ok"
                  ? "text-[color:var(--dp-signal-ok)]"
                  : narration.tone === "warn"
                    ? "text-[color:var(--dp-signal-warn)]"
                    : "text-[color:var(--dp-signal-err)]";
              return <span className={toneClass}>{narration.text}</span>;
            }}
          />
        </div>
      )}
    </section>
  );
}
