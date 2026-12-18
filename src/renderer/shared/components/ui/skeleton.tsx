import type { CSSProperties } from "react";
import { cn } from "@renderer/shared/lib/utils";

export type SkeletonProps = {
  /** Size and shape via utilities (`h-3 w-24`, `block`, `rounded-full`). */
  className?: string;
  style?: CSSProperties;
};

/**
 * A placeholder bar for content that is still loading (`.sk` in app.css:
 * appears after 150 ms, slow pulse, static under reduced motion). Hidden from
 * screen readers; the loading container says what is loading.
 */
export function Skeleton({ className, style }: SkeletonProps) {
  return <span aria-hidden="true" className={cn("sk", className)} style={style} />;
}
