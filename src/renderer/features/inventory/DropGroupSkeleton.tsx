import { Skeleton } from "@renderer/shared/components/ui/skeleton";

/** Placeholder for one game group, with the real group's header and row heights. */
export function DropGroupSkeleton({ rows }: { rows: number }) {
  return (
    <div className="overflow-hidden rounded-[var(--dp-radius-xl)] border border-[color:var(--dp-border)] bg-[color:var(--dp-bg-elevated)]">
      <div className="flex items-center gap-3 border-b border-[color:var(--dp-border)] px-[18px] py-3">
        <Skeleton className="h-[30px] w-[30px] rounded-[var(--dp-radius-sm)]" />
        <Skeleton className="h-3.5 w-[120px]" />
        <Skeleton className="h-[11px] w-[160px]" />
      </div>
      {Array.from({ length: rows }, (_, i) => (
        <div
          key={i}
          className="flex items-center gap-3 border-t border-[color:var(--dp-border)] py-2.5 pr-[18px] pl-[18px] first:border-t-0"
        >
          <Skeleton className="h-[34px] w-[34px] flex-none rounded-[var(--dp-radius-sm)]" />
          <Skeleton className="h-3 w-[38%]" />
          <span className="flex-1" />
          <Skeleton className="h-1 w-[22%]" />
          <Skeleton className="ml-6 h-[18px] w-[64px]" />
        </div>
      ))}
    </div>
  );
}
