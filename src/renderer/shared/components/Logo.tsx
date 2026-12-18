import * as React from "react";
import { cn } from "@renderer/shared/lib/utils";

type LogoProps = React.SVGAttributes<SVGSVGElement> & {
  size?: number;
};

// The DropPilot mark, drawn for small sizes: the same drop split into two
// wings around an arrow as icons/logo.svg, but with thicker wings, a solid
// arrow and less empty space around it. The wings follow the user-picked accent.
const WINGS =
  "M466 100L466 258C412 350 285 510 296 654L243 749C192 650 195.2 535 245 455Z" +
  "M534 100L534 258C588 350 715 510 704 654L757 749C808 650 804.8 535 755 455Z" +
  "M265 780L315 738C345 810 400 868 466 900C370 886 305 842 265 780Z" +
  "M735 780L685 738C655 810 600 868 534 900C630 886 695 842 735 780Z";
const ARROW = "M500 340L752 790L500 586L248 790Z";
const ARROW_TIP = "M500 340L645 600L500 482L355 600Z";

export const Logo = React.forwardRef<SVGSVGElement, LogoProps>(
  ({ className, size = 16, ...props }, ref) => {
    return (
      <svg
        ref={ref}
        width={size}
        height={size}
        viewBox="170 80 660 840"
        fill="none"
        xmlns="http://www.w3.org/2000/svg"
        className={cn("inline-block flex-shrink-0", className)}
        aria-label="Droppilot"
        {...props}
      >
        <path
          d={WINGS}
          fill="var(--dp-accent)"
          stroke="var(--dp-accent)"
          strokeWidth="34"
          strokeLinejoin="round"
        />
        <path d={ARROW} fill="#5b5cf6" />
        <path d={ARROW_TIP} fill="#00e070" />
      </svg>
    );
  },
);
Logo.displayName = "Logo";
