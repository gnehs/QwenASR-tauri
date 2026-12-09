import { Trans } from "@lingui/react/macro";
import { CoffeeIcon } from "lucide-react";

import { NoticeCard } from "@/components/transcription/NoticeCard";

const BUY_ME_A_COFFEE_URL = "https://www.buymeacoffee.com/gnehs";

export function SupportBanner({ onDismiss }: { onDismiss?: () => void }) {
  return (
    <NoticeCard
      icon={CoffeeIcon}
      title={<Trans>Has this app helped you?</Trans>}
      description={<Trans>Consider buying me a coffee!</Trans>}
      actionLabel={<Trans>Buy me a coffee</Trans>}
      actionUrl={BUY_ME_A_COFFEE_URL}
      onDismiss={onDismiss}
    />
  );
}
