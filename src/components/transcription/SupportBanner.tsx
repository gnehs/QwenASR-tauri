import { Trans } from "@lingui/react/macro";
import { CoffeeIcon } from "lucide-react";

import { NoticeCard } from "@/components/transcription/NoticeCard";

const BUY_ME_A_COFFEE_URL = "https://www.buymeacoffee.com/gnehs";

export function SupportBanner({ onDismiss }: { onDismiss?: () => void }) {
  return (
    <NoticeCard
      icon={CoffeeIcon}
      title={<Trans>這個 APP 有幫到你嗎？</Trans>}
      description={<Trans>考慮請我喝杯咖啡吧！</Trans>}
      actionLabel={<Trans>請我喝杯咖啡</Trans>}
      actionUrl={BUY_ME_A_COFFEE_URL}
      onDismiss={onDismiss}
    />
  );
}
