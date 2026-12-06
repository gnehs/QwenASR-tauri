import { useCallback, useEffect, useState } from "react";
import { useLingui } from "@lingui/react/macro";
import { openUrl } from "@tauri-apps/plugin-opener";
import { toast } from "sonner";

import {
  fetchLatestRelease,
  isCheckDue,
  isNewerVersion,
} from "@/lib/update-check";

const ENABLED_KEY = "update-check-enabled";
const LAST_CHECKED_KEY = "update-check-last-checked-at";
const NOTIFIED_VERSION_KEY = "update-check-notified-version";
// The app often stays open for days, so it looks again every hour whether a
// day has passed since the last check.
const POLL_MS = 60 * 60 * 1000;

function readLastCheckedAt(): number | null {
  const value = Number(window.localStorage.getItem(LAST_CHECKED_KEY));
  return Number.isFinite(value) && value > 0 ? value : null;
}

export function useUpdateCheck() {
  const { t } = useLingui();
  const [enabled, setEnabledState] = useState(
    () => window.localStorage.getItem(ENABLED_KEY) !== "false",
  );

  const setEnabled = useCallback((value: boolean) => {
    window.localStorage.setItem(ENABLED_KEY, String(value));
    setEnabledState(value);
  }, []);

  useEffect(() => {
    // Dev builds carry the placeholder version from package.json.
    if (!enabled || import.meta.env.DEV) return;
    const controller = new AbortController();

    async function checkIfDue() {
      const now = Date.now();
      if (!isCheckDue(readLastCheckedAt(), now)) return;
      // Recorded before the request so a failing network still counts as
      // the day's check.
      window.localStorage.setItem(LAST_CHECKED_KEY, String(now));
      try {
        const release = await fetchLatestRelease(controller.signal);
        if (
          !isNewerVersion(release.version, __APP_VERSION__) ||
          window.localStorage.getItem(NOTIFIED_VERSION_KEY) === release.version
        ) {
          return;
        }
        window.localStorage.setItem(NOTIFIED_VERSION_KEY, release.version);
        const version = release.version;
        const currentVersion = __APP_VERSION__;
        toast.info(t`QwenASR Studio ${version} 已推出`, {
          description: t`目前版本是 ${currentVersion}。`,
          duration: Infinity,
          action: {
            label: t`查看更新`,
            onClick: () => {
              openUrl(release.url).catch((error) => {
                console.error("Unable to open the release page", error);
              });
            },
          },
        });
      } catch (error) {
        if (!controller.signal.aborted) {
          console.warn("Update check failed", error);
        }
      }
    }

    void checkIfDue();
    const timer = window.setInterval(() => void checkIfDue(), POLL_MS);
    return () => {
      controller.abort();
      window.clearInterval(timer);
    };
  }, [enabled, t]);

  return { enabled, setEnabled };
}
