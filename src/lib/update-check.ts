export const UPDATE_CHECK_INTERVAL_MS = 24 * 60 * 60 * 1000;

const LATEST_RELEASE_API =
  "https://api.github.com/repos/gnehs/QwenASR-tauri/releases/latest";

export type Release = {
  version: string;
  url: string;
};

function parseVersion(version: string): number[] | null {
  const match = version
    .trim()
    .replace(/^v/, "")
    .match(/^(\d+)\.(\d+)\.(\d+)$/);
  return match ? match.slice(1).map(Number) : null;
}

export function isNewerVersion(candidate: string, current: string): boolean {
  const next = parseVersion(candidate);
  const installed = parseVersion(current);
  if (!next || !installed) return false;
  for (let index = 0; index < 3; index += 1) {
    if (next[index] !== installed[index]) {
      return next[index] > installed[index];
    }
  }
  return false;
}

// A clock set back past the last check counts as due, so a wrong clock
// cannot stop checks for good.
export function isCheckDue(lastCheckedAt: number | null, now: number): boolean {
  return (
    lastCheckedAt === null ||
    now < lastCheckedAt ||
    now - lastCheckedAt >= UPDATE_CHECK_INTERVAL_MS
  );
}

export async function fetchLatestRelease(
  signal?: AbortSignal,
): Promise<Release> {
  const response = await fetch(LATEST_RELEASE_API, {
    headers: { Accept: "application/vnd.github+json" },
    signal,
  });
  if (!response.ok) {
    throw new Error(`GitHub returned ${response.status}`);
  }
  const body = (await response.json()) as {
    tag_name?: unknown;
    html_url?: unknown;
  };
  if (typeof body.tag_name !== "string" || typeof body.html_url !== "string") {
    throw new Error("GitHub returned an unexpected release");
  }
  return { version: body.tag_name.replace(/^v/, ""), url: body.html_url };
}
