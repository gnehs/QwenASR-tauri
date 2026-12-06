import type { ComponentProps } from "react";
import { CoffeeIcon, ExternalLinkIcon, ScrollTextIcon } from "lucide-react";
import { Trans } from "@lingui/react/macro";
import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";

import { SettingsSection } from "@/components/transcription/SettingsSection";
import { Button } from "@/components/ui/button";

const GITHUB_URL = "https://github.com/gnehs/QwenASR-tauri";
const BUY_ME_A_COFFEE_URL = "https://www.buymeacoffee.com/gnehs";

async function openExternalUrl(url: string): Promise<void> {
  try {
    await openUrl(url);
  } catch (error) {
    console.error("Unable to open external URL", error);
  }
}

async function openThirdPartyLicenses(): Promise<void> {
  try {
    await invoke("open_third_party_licenses");
  } catch (error) {
    console.error("Unable to open third-party licenses", error);
  }
}

function GitHubMark(props: ComponentProps<"svg">) {
  return (
    <svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true" {...props}>
      <path d="M8 0c4.42 0 8 3.58 8 8a8.013 8.013 0 0 1-5.45 7.59c-.4.08-.55-.17-.55-.38 0-.27.01-1.13.01-2.2 0-.75-.25-1.23-.54-1.48 1.78-.2 3.65-.88 3.65-3.95 0-.88-.31-1.59-.82-2.15.08-.2.36-1.02-.08-2.12 0 0-.67-.22-2.2.82-.64-.18-1.32-.27-2-.27-.68 0-1.36.09-2 .27-1.53-1.03-2.2-.82-2.2-.82-.44 1.1-.16 1.92-.08 2.12-.51.56-.82 1.28-.82 2.15 0 3.06 1.86 3.75 3.64 3.95-.23.2-.44.55-.51 1.07-.46.21-1.61.55-2.33-.66-.15-.24-.6-.83-1.23-.82-.67.01-.27.38.01.53.34.19.73.9.82 1.13.16.45.68 1.31 2.69.94 0 .67.01 1.3.01 1.49 0 .21-.15.45-.55.38A7.995 7.995 0 0 1 0 8c0-4.42 3.58-8 8-8Z" />
    </svg>
  );
}

export function AboutPanel() {
  return (
    <SettingsSection
      id="about-panel-title"
      title={<Trans>關於</Trans>}
      description={<Trans>查看專案連結與建置資訊。</Trans>}
    >
      <dl className="divide-y rounded-lg border">
        <div className="flex items-center justify-between gap-4 p-3">
          <dt className="text-sm font-medium">
            <Trans>版本</Trans>
          </dt>
          <dd className="font-mono text-sm text-muted-foreground">
            {__APP_VERSION__}
          </dd>
        </div>
        <div className="flex items-center justify-between gap-4 p-3">
          <dt className="text-sm font-medium">
            <Trans>Commit SHA</Trans>
          </dt>
          <dd className="font-mono text-sm text-muted-foreground">
            {__COMMIT_SHA__}
          </dd>
        </div>
      </dl>
      <div className="flex flex-col gap-3">
        <aside className="flex items-center justify-between gap-3 rounded-lg border border-primary/20 bg-primary/5 px-3 py-3">
          <div className="flex min-w-0 items-center gap-2.5">
            <div className="flex shrink-0 items-center justify-center text-primary">
              <CoffeeIcon aria-hidden="true" />
            </div>
            <p className="min-w-0 text-sm font-medium text-foreground">
              <Trans>這個 APP 有幫到你嗎？考慮請我喝杯咖啡吧！</Trans>
            </p>
          </div>
          <Button
            size="sm"
            className="shrink-0"
            onClick={() => void openExternalUrl(BUY_ME_A_COFFEE_URL)}
          >
            <Trans>請我喝杯咖啡</Trans>
            <ExternalLinkIcon data-icon="inline-end" />
          </Button>
        </aside>
        <div className="flex flex-wrap gap-2">
          <Button
            variant="outline"
            size="sm"
            onClick={() => void openExternalUrl(GITHUB_URL)}
          >
            <GitHubMark data-icon="inline-start" />
            <Trans>GitHub</Trans>
            <ExternalLinkIcon data-icon="inline-end" />
          </Button>
          <Button
            variant="outline"
            size="sm"
            onClick={() => void openThirdPartyLicenses()}
          >
            <ScrollTextIcon data-icon="inline-start" />
            <Trans>第三方授權</Trans>
          </Button>
        </div>
      </div>
    </SettingsSection>
  );
}
