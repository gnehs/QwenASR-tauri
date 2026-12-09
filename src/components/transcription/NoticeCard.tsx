import type { ReactNode } from "react";
import { useLingui } from "@lingui/react/macro";
import { ExternalLinkIcon, XIcon, type LucideIcon } from "lucide-react";
import { openUrl } from "@tauri-apps/plugin-opener";

import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";

export function NoticeCard({
  icon: Icon,
  tone = "muted",
  title,
  description,
  actionLabel,
  actionUrl,
  onDismiss,
}: {
  icon: LucideIcon;
  tone?: "primary" | "muted";
  title: ReactNode;
  description: ReactNode;
  actionLabel: ReactNode;
  actionUrl: string;
  onDismiss?: () => void;
}) {
  const { t } = useLingui();
  return (
    <div
      role="note"
      className="flex w-full items-center gap-3 rounded-xl border bg-card py-2.5 pr-2 pl-2.5 text-left shadow-xs"
    >
      <span
        className={cn(
          "flex size-9 shrink-0 items-center justify-center rounded-lg",
          tone === "primary"
            ? "bg-primary/10 text-primary"
            : "bg-muted text-foreground",
        )}
      >
        <Icon className="size-4" aria-hidden="true" />
      </span>
      <div className="flex min-w-0 flex-1 flex-col">
        <p className="m-0 truncate text-sm font-medium">{title}</p>
        <p className="m-0 truncate text-xs text-muted-foreground">
          {description}
        </p>
      </div>
      <Button
        size="sm"
        variant={tone === "primary" ? "default" : "outline"}
        className="shrink-0"
        onClick={() => {
          openUrl(actionUrl).catch((error) => {
            console.error("Unable to open external URL", error);
          });
        }}
      >
        {actionLabel}
        <ExternalLinkIcon data-icon="inline-end" />
      </Button>
      {onDismiss && (
        <Button
          variant="ghost"
          size="icon-sm"
          className="shrink-0 text-muted-foreground"
          aria-label={t`Close`}
          onClick={onDismiss}
        >
          <XIcon />
        </Button>
      )}
    </div>
  );
}
