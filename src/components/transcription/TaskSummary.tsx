import type { ReactNode } from "react";

import { cn } from "@/lib/utils";

export function SummaryHeader({
  eyebrow,
  title,
  value,
  caption,
}: {
  eyebrow: ReactNode;
  title: string;
  value: ReactNode;
  caption: ReactNode;
}) {
  return (
    <div className="flex min-w-0 items-end justify-between gap-3">
      <div className="min-w-0">
        <div className="text-xs text-muted-foreground">{eyebrow}</div>
        <div className="truncate text-sm font-medium" title={title}>
          {title}
        </div>
      </div>
      <div className="flex shrink-0 flex-col items-end">
        <strong className="text-2xl leading-none font-medium tabular-nums">
          {value}
        </strong>
        <span className="mt-1 text-xs text-muted-foreground">{caption}</span>
      </div>
    </div>
  );
}

export type Metric = {
  label: ReactNode;
  value: string;
};

export function MetricGrid({
  metrics,
  className,
}: {
  metrics: Metric[];
  className?: string;
}) {
  return (
    <dl
      className={cn(
        "grid grid-cols-4 gap-px overflow-hidden rounded-lg border bg-border max-[720px]:grid-cols-2",
        className,
      )}
    >
      {metrics.map((metric, index) => (
        <div
          className="flex min-w-0 flex-col gap-0.5 bg-background px-3 py-2"
          key={index}
        >
          <dt className="truncate text-xs text-muted-foreground">
            {metric.label}
          </dt>
          <dd
            className="truncate text-sm font-medium tabular-nums"
            title={metric.value}
          >
            {metric.value}
          </dd>
        </div>
      ))}
    </dl>
  );
}
