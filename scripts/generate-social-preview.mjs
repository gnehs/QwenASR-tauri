import { createElement as h } from "react";
import { mkdir, readFile, stat, writeFile } from "node:fs/promises";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { render } from "takumi-js";

const WIDTH = 1280;
const HEIGHT = 640;
const MAX_FILE_SIZE = 1_000_000;

const projectRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const outputPath = resolve(projectRoot, ".github/social-preview.png");

const colors = {
  background: "#fafafa",
  card: "#ffffff",
  border: "#e5e5e5",
  foreground: "#0a0a0a",
  muted: "#737373",
};

async function dataUri(path) {
  const bytes = await readFile(resolve(projectRoot, path));
  return `data:image/png;base64,${bytes.toString("base64")}`;
}

const iconSrc = await dataUri("src-tauri/icons/icon.png");
const screenshotSrc = await dataUri(
  "scripts/readme-screenshots/raw/tasks-en-light.png",
);

// The screenshot is 2360x1520 at 2x; show it at 1x so the app reads at its real size.
const SHOT_WIDTH = 1180;
const SHOT_HEIGHT = 760;

function Screenshot() {
  return h(
    "div",
    {
      style: {
        position: "absolute",
        left: 664,
        top: 112,
        width: SHOT_WIDTH,
        height: SHOT_HEIGHT,
        display: "flex",
        overflow: "hidden",
        borderRadius: 14,
        border: `1px solid ${colors.border}`,
        background: colors.card,
        boxShadow:
          "0 24px 64px rgba(10,10,10,0.10), 0 4px 12px rgba(10,10,10,0.05)",
      },
    },
    h("img", {
      src: screenshotSrc,
      width: SHOT_WIDTH,
      height: SHOT_HEIGHT,
      style: { width: SHOT_WIDTH, height: SHOT_HEIGHT },
    }),
  );
}

function Copy() {
  return h(
    "div",
    {
      style: {
        position: "absolute",
        left: 80,
        top: 0,
        bottom: 0,
        width: 500,
        display: "flex",
        flexDirection: "column",
        justifyContent: "center",
      },
    },
    h(
      "div",
      { style: { display: "flex", alignItems: "center", gap: 14 } },
      h("img", {
        src: iconSrc,
        width: 48,
        height: 48,
        style: { width: 48, height: 48 },
      }),
      h(
        "span",
        {
          style: {
            fontSize: 28,
            fontWeight: 600,
            letterSpacing: "-0.02em",
            color: colors.foreground,
          },
        },
        "QwenASR Studio",
      ),
    ),
    h(
      "h1",
      {
        style: {
          margin: "44px 0 0",
          fontSize: 56,
          lineHeight: 1.08,
          fontWeight: 700,
          letterSpacing: "-0.04em",
          color: colors.foreground,
          display: "flex",
          flexDirection: "column",
        },
      },
      ...["An hour of audio,", "transcribed in", "under a minute."].map(
        (line) =>
          h("span", { key: line, style: { whiteSpace: "nowrap" } }, line),
      ),
    ),
    h(
      "p",
      {
        style: {
          margin: "28px 0 0",
          fontSize: 26,
          lineHeight: 1.4,
          fontWeight: 500,
          letterSpacing: "-0.01em",
          color: colors.muted,
        },
      },
      "Fast, private speech-to-text for your Mac. Nothing leaves your computer.",
    ),
  );
}

function SocialPreview() {
  return h(
    "div",
    {
      style: {
        width: "100%",
        height: "100%",
        position: "relative",
        overflow: "hidden",
        display: "flex",
        background: colors.background,
        fontFamily: "sans-serif",
      },
    },
    h(Screenshot),
    h(Copy),
  );
}

await mkdir(dirname(outputPath), { recursive: true });

const png = await render(h(SocialPreview), {
  width: WIDTH,
  height: HEIGHT,
});

await writeFile(outputPath, png);

const { size } = await stat(outputPath);

if (size >= MAX_FILE_SIZE) {
  throw new Error(
    `Generated image is ${size} bytes; GitHub requires files under ${MAX_FILE_SIZE} bytes.`,
  );
}

console.log(
  `Generated ${outputPath} (${WIDTH}x${HEIGHT}, ${(size / 1024).toFixed(1)} KiB)`,
);
