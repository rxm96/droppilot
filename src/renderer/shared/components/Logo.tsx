import * as React from "react";
import { cn } from "@renderer/shared/lib/utils";

type LogoProps = React.SVGAttributes<SVGSVGElement> & {
  size?: number;
};

// The DropPilot mark: a drop split into two wings around an arrow.
// Same shapes as icons/logo.svg. The wings follow the user-picked accent.
const WINGS =
  "M466 100L466 258C412 350 285 510 296 654L243 749C192 650 195.2 535 245 455Z" +
  "M534 100L534 258C588 350 715 510 704 654L757 749C808 650 804.8 535 755 455Z" +
  "M265 780L315 738C345 810 400 868 466 900C370 886 305 842 265 780Z" +
  "M735 780L685 738C655 810 600 868 534 900C630 886 695 842 735 780Z";
// Each half of the arrow is drawn on its own, so one side can sit in shade.
const TIP_LEFT = "M500 355L500 482L361 606Z";
const TIP_RIGHT = "M500 355L639 606L500 482Z";
const CHEVRON_LEFT = "M500 482L500 586L265 780L361 606Z";
const CHEVRON_RIGHT = "M500 482L639 606L735 780L500 586Z";

export const Logo = React.forwardRef<SVGSVGElement, LogoProps>(
  ({ className, size = 16, ...props }, ref) => {
    // Gradient ids must be unique per instance and safe inside url(#...).
    const wings = `dp-logo-${React.useId().replace(/[^\w-]/g, "")}`;
    return (
      <svg
        ref={ref}
        width={size}
        height={size}
        viewBox="100 100 800 800"
        fill="none"
        xmlns="http://www.w3.org/2000/svg"
        className={cn("inline-block flex-shrink-0", className)}
        aria-label="Droppilot"
        {...props}
      >
        <defs>
          <linearGradient id={wings} x1="0" y1="100" x2="0" y2="900" gradientUnits="userSpaceOnUse">
            <stop offset="0%" stopColor="var(--dp-accent)" />
            <stop offset="100%" stopColor="color-mix(in srgb, var(--dp-accent) 60%, black)" />
          </linearGradient>
        </defs>
        <path d={WINGS} fill={`url(#${wings})`} />
        <path d={TIP_LEFT} fill="#00c462" />
        <path d={TIP_RIGHT} fill="#00f278" />
        <path d={CHEVRON_LEFT} fill="#4c42db" />
        <path d={CHEVRON_RIGHT} fill="#6a72ff" />
      </svg>
    );
  },
);
Logo.displayName = "Logo";
