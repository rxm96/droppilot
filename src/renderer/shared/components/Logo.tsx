import * as React from "react";
import { cn } from "@renderer/shared/lib/utils";

type LogoProps = React.SVGAttributes<SVGSVGElement> & {
  size?: number;
};

const INK = "#0a0b0d";

export const Logo = React.forwardRef<SVGSVGElement, LogoProps>(
  ({ className, size = 16, ...props }, ref) => {
    return (
      <svg
        ref={ref}
        width={size}
        height={size}
        viewBox="0 0 64 64"
        fill="none"
        xmlns="http://www.w3.org/2000/svg"
        className={cn("inline-block flex-shrink-0", className)}
        aria-label="Droppilot"
        {...props}
      >
        <defs>
          <linearGradient
            id="dp-logo-grad"
            x1="0"
            y1="0"
            x2="64"
            y2="64"
            gradientUnits="userSpaceOnUse"
          >
            <stop offset="0%" stopColor="var(--dp-accent)" />
            {/* End-stop derived from the live accent so the tile follows the
                user-picked accent colour. */}
            <stop offset="100%" stopColor="color-mix(in srgb, var(--dp-accent) 80%, black)" />
          </linearGradient>
        </defs>

        {/* App tile */}
        <rect x="2" y="2" width="60" height="60" rx="15" fill="url(#dp-logo-grad)" />
        <rect
          x="2.5"
          y="2.5"
          width="59"
          height="59"
          rx="14.5"
          fill="none"
          stroke="color-mix(in srgb, var(--dp-accent) 35%, transparent)"
        />

        {/* Tilted orbit: ring + node circling the centre */}
        <g transform="rotate(-28 32 32)">
          <ellipse cx="32" cy="32" rx="21" ry="8.5" fill="none" stroke={INK} strokeWidth="4" />
          <circle cx="53" cy="32" r="3.9" fill={INK} />
        </g>

        {/* Centre node */}
        <circle cx="32" cy="32" r="5.6" fill={INK} />
      </svg>
    );
  },
);
Logo.displayName = "Logo";
