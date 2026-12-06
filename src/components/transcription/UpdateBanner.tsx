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
      title={<Trans>QwenASR Studio {version} 已推出</Trans>}
      description={<Trans>目前使用 {currentVersion}</Trans>}
      actionLabel={<Trans>查看更新</Trans>}
      actionUrl={release.url}
      onDismiss={onDismiss}
    />
  );
}
