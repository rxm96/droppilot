import * as React from "react";
import type { AuthState } from "@renderer/shared/types";
import { Button } from "@renderer/shared/components/ui/button";
import { Check, Copy } from "@renderer/shared/lib/icons";
import { useI18n } from "@renderer/shared/i18n";

export type LoginCodePanelProps = {
  auth: AuthState;
  onShowWindow: () => void;
  onCancel: () => void;
};

const pad = (n: number) => String(n).padStart(2, "0");

/**
 * While a login runs: the code the Twitch window asks for, on every view, so
 * the user can check it there. No "open in browser": the session needs the
 * login window's own cookies.
 */
export function LoginCodePanel({ auth, onShowWindow, onCancel }: LoginCodePanelProps) {
  const { t } = useI18n();
  const [copied, setCopied] = React.useState(false);
  const code = auth.status === "pending" ? auth.code : null;

  React.useEffect(() => {
    if (!copied) return;
    const timer = setTimeout(() => setCopied(false), 1500);
    return () => clearTimeout(timer);
  }, [copied]);

  if (auth.status !== "pending") return null;

  const copy = () => {
    if (!code) return;
    navigator.clipboard.writeText(code.userCode).then(
      () => setCopied(true),
      () => undefined,
    );
  };
  const expires = code && code.expiresAt > 0 ? new Date(code.expiresAt) : null;

  return (
    <section
      aria-label={t("login.title")}
      className="flex flex-wrap items-center gap-x-8 gap-y-4 border-b border-[color:var(--dp-border)] bg-[color:var(--dp-bg-elevated)] px-5 py-4"
    >
      <div className="min-w-[200px]">
        <div className="font-mono text-[11px] text-[color:var(--dp-accent)]">
          {t("login.kicker")}
        </div>
        {code ? (
          <>
            <div className="mt-1.5 flex items-center gap-2">
              <span
                aria-live="polite"
                className="select-all font-mono text-[30px] font-medium leading-none tracking-[0.12em] text-[color:var(--dp-text)]"
              >
                {code.userCode}
              </span>
              <Button variant="dp-ghost" size="dp-sm" onClick={copy}>
                {copied ? <Check size={13} /> : <Copy size={13} />}
                {copied ? t("login.copied") : t("login.copy")}
              </Button>
            </div>
            {expires && (
              <div className="mt-1.5 font-mono text-[11px] text-[color:var(--dp-text-dim)]">
                {t("login.validUntil", {
                  clock: `${pad(expires.getHours())}:${pad(expires.getMinutes())}`,
                })}
              </div>
            )}
          </>
        ) : (
          <div role="status" className="mt-1.5 text-[13px] text-[color:var(--dp-text-dim)]">
            {t("login.opening")}
          </div>
        )}
      </div>
      <ol className="m-0 min-w-[240px] flex-1 list-decimal space-y-1 pl-5 text-[13px] text-[color:var(--dp-text-dim)]">
        <li>{t("login.step1")}</li>
        <li>{t("login.step2")}</li>
        <li>{t("login.step3")}</li>
      </ol>
      <div className="flex items-center gap-2">
        <Button variant="dp-secondary" size="dp-md" onClick={onShowWindow} disabled={!code}>
          {t("login.show")}
        </Button>
        <Button variant="dp-ghost" size="dp-md" onClick={onCancel}>
          {t("login.cancel")}
        </Button>
      </div>
    </section>
  );
}
