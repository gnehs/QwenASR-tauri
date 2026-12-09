import type { ReactNode } from "react";
import { Trans } from "@lingui/react/macro";

import { Badge } from "@/components/ui/badge";
import { cn } from "@/lib/utils";
import type { FfmpegStatus } from "@/types/transcription";

export function AppToolbar({
  ffmpeg,
  title,
  subtitle,
  actions,
  utilities,
}: {
  ffmpeg: FfmpegStatus;
  title: string;
  subtitle?: string;
  actions?: ReactNode;
  utilities?: ReactNode;
}) {
  const isMacOS = navigator.userAgent.includes("Mac OS X");

  return (
    <header
      className="flex min-h-12 items-center gap-3 border-b bg-muted/50 px-4 select-none data-[macos=true]:pl-22 max-[720px]:grid max-[720px]:flex-none max-[720px]:grid-cols-[minmax(0,1fr)_auto] max-[720px]:flex-wrap max-[720px]:px-3 max-[720px]:py-3"
      data-macos={isMacOS || undefined}
      data-tauri-drag-region
    >
      <div className="min-w-0" data-tauri-drag-region>
        <h1
          className="truncate font-sans text-base font-medium"
          data-tauri-drag-region
        >
          {title}
        </h1>
        {subtitle ? (
          <p
            className="truncate text-sm text-muted-foreground"
            data-tauri-drag-region
          >
            {subtitle}
          </p>
        ) : null}
      </div>
      {actions || !ffmpeg.available ? (
        <div className="ml-auto flex min-w-0 flex-wrap items-center justify-end gap-2 max-[720px]:col-span-full max-[720px]:ml-0 max-[720px]:w-full max-[720px]:justify-start">
          <div className="flex min-w-0 flex-wrap items-center gap-2">
            {actions}
          </div>
          {!ffmpeg.available ? (
            <Badge variant="destructive">
              <Trans>FFmpeg missing</Trans>
            </Badge>
          ) : null}
        </div>
      ) : null}
      <div
        className={cn(
          "flex min-w-0 items-center gap-2 max-[720px]:col-start-2 max-[720px]:row-start-1",
          actions || !ffmpeg.available ? "ml-0" : "ml-auto",
        )}
      >
        {utilities}
      </div>
    </header>
  );
}
