import { useCallback, useEffect, useState } from "react";

import {
  fetchLatestRelease,
  isCheckDue,
  isNewerVersion,
  type Release,
} from "@/lib/update-check";

const ENABLED_KEY = "update-check-enabled";
const LAST_CHECKED_KEY = "update-check-last-checked-at";
const AVAILABLE_KEY = "update-check-available-release";
const DISMISSED_VERSION_KEY = "update-check-dismissed-version";
// The app often stays open for days, so it looks again every hour whether a
// day has passed since the last check.
const POLL_MS = 60 * 60 * 1000;

function readLastCheckedAt(): number | null {
  const value = Number(window.localStorage.getItem(LAST_CHECKED_KEY));
  return Number.isFinite(value) && value > 0 ? value : null;
}

// The release a check found, kept until a newer check replaces it so the
// banner survives restarts between daily checks.
function readAvailableRelease(): Release | null {
  try {
    const release = JSON.parse(
      window.localStorage.getItem(AVAILABLE_KEY) ?? "null",
    ) as Partial<Release> | null;
    if (
      typeof release?.version !== "string" ||
      typeof release.url !== "string" ||
      !isNewerVersion(release.version, __APP_VERSION__) ||
      window.localStorage.getItem(DISMISSED_VERSION_KEY) === release.version
    ) {
      return null;
    }
    return { version: release.version, url: release.url };
  } catch {
    return null;
  }
}

export function useUpdateCheck() {
  const [enabled, setEnabledState] = useState(
    () => window.localStorage.getItem(ENABLED_KEY) !== "false",
  );
  const [availableRelease, setAvailableRelease] =
    useState(readAvailableRelease);

  const setEnabled = useCallback((value: boolean) => {
    window.localStorage.setItem(ENABLED_KEY, String(value));
    setEnabledState(value);
  }, []);

  const dismissRelease = useCallback(() => {
    setAvailableRelease((release) => {
      if (release) {
        window.localStorage.setItem(DISMISSED_VERSION_KEY, release.version);
      }
      return null;
    });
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
        if (isNewerVersion(release.version, __APP_VERSION__)) {
          window.localStorage.setItem(AVAILABLE_KEY, JSON.stringify(release));
        } else {
          window.localStorage.removeItem(AVAILABLE_KEY);
        }
        setAvailableRelease(readAvailableRelease());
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
  }, [enabled]);

  return {
    enabled,
    setEnabled,
    availableRelease: enabled ? availableRelease : null,
    dismissRelease,
  };
}
