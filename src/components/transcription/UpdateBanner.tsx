import { Trans } from "@lingui/react/macro";
import { CircleArrowUpIcon, ExternalLinkIcon, XIcon } from "lucide-react";
import { openUrl } from "@tauri-apps/plugin-opener";

import { Alert } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import type { Release } from "@/lib/update-check";

export function UpdateBanner({
  release,
  onDismiss,
}: {
  release: Release;
  onDismiss: () => void;
}) {
  const version = release.version;
  return (
    <Alert
      className="flex w-full max-w-md items-center gap-2.5 border-primary/20 bg-primary/5 px-3 py-2.5 text-left"
      role="note"
    >
      <CircleArrowUpIcon
        className="size-4 shrink-0 text-primary"
        aria-hidden="true"
      />
      <p className="min-w-0 flex-1 text-xs leading-relaxed text-foreground">
        <Trans>QwenASR Studio {version} 已推出</Trans>
      </p>
      <div className="flex shrink-0 items-center gap-1">
        <Button
          variant="ghost"
          size="sm"
          className="h-7 px-2"
          onClick={() => {
            openUrl(release.url).catch((error) => {
              console.error("Unable to open the release page", error);
            });
          }}
        >
          <Trans>查看更新</Trans>
          <ExternalLinkIcon data-icon="inline-end" />
        </Button>
        <Button
          variant="ghost"
          size="icon-sm"
          aria-label="Close"
          onClick={onDismiss}
        >
          <XIcon />
          <span className="sr-only">Close</span>
        </Button>
      </div>
    </Alert>
  );
}
