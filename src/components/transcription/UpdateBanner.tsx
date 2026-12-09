import { Trans } from "@lingui/react/macro";
import { CircleArrowUpIcon } from "lucide-react";

import { NoticeCard } from "@/components/transcription/NoticeCard";
import type { Release } from "@/lib/update-check";

export function UpdateBanner({
  release,
  onDismiss,
}: {
  release: Release;
  onDismiss: () => void;
}) {
  const version = release.version;
  const currentVersion = __APP_VERSION__;
  return (
    <NoticeCard
      icon={CircleArrowUpIcon}
      tone="primary"
      title={<Trans>QwenASR Studio {version} is available</Trans>}
      description={<Trans>You have {currentVersion}</Trans>}
      actionLabel={<Trans>View update</Trans>}
      actionUrl={release.url}
      onDismiss={onDismiss}
    />
  );
}
