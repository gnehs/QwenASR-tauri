// Places the raw README captures on a desktop wallpaper so they read as a
// window on a Mac. Raw captures live in scripts/readme-screenshots/raw/; the
// framed results go to docs/screenshots/ as lossless WebP under the same names.
import { createElement as h } from "react";
import { mkdir, readFile, readdir, writeFile } from "node:fs/promises";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { render } from "takumi-js";

const projectRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const rawDir = resolve(projectRoot, "scripts/readme-screenshots/raw");
const outDir = resolve(projectRoot, "docs/screenshots");

// Raw captures are 1180x760 at 2x.
const SHOT_WIDTH = 2360;
const SHOT_HEIGHT = 1520;
const PAD_X = 200;
const PAD_TOP = 160;
const PAD_BOTTOM = 220;
const WIDTH = SHOT_WIDTH + PAD_X * 2;
const HEIGHT = SHOT_HEIGHT + PAD_TOP + PAD_BOTTOM;
// Corners outside this radius stay transparent, so the image itself has rounded edges.
const OUTER_RADIUS = 56;

const wallpapers = {
  light: {
    base: "linear-gradient(160deg, #dce6ff 0%, #ece4fb 50%, #fbe3ec 100%)",
    blobs: [
      { x: -0.15, y: -0.3, size: 1.0, color: "rgba(110,160,255,0.55)" },
      { x: 0.55, y: -0.25, size: 0.8, color: "rgba(170,140,255,0.45)" },
      { x: 0.6, y: 0.45, size: 0.95, color: "rgba(255,150,190,0.45)" },
      { x: -0.2, y: 0.55, size: 0.8, color: "rgba(120,215,240,0.4)" },
    ],
    windowBorder: "rgba(0,0,0,0.12)",
    shadow: "0 48px 120px rgba(40,40,90,0.28), 0 12px 32px rgba(40,40,90,0.16)",
  },
  dark: {
    base: "linear-gradient(160deg, #0a1230 0%, #151036 50%, #250d2e 100%)",
    blobs: [
      { x: -0.15, y: -0.3, size: 1.0, color: "rgba(45,90,230,0.55)" },
      { x: 0.55, y: -0.25, size: 0.8, color: "rgba(110,60,210,0.45)" },
      { x: 0.6, y: 0.45, size: 0.95, color: "rgba(190,50,140,0.38)" },
      { x: -0.2, y: 0.55, size: 0.8, color: "rgba(20,130,170,0.38)" },
    ],
    windowBorder: "rgba(255,255,255,0.14)",
    shadow: "0 48px 120px rgba(0,0,0,0.6), 0 12px 32px rgba(0,0,0,0.4)",
  },
};

function Wallpaper({ theme }) {
  const w = wallpapers[theme];
  return h(
    "div",
    {
      style: {
        position: "absolute",
        inset: 0,
        display: "flex",
        background: w.base,
        overflow: "hidden",
        borderRadius: OUTER_RADIUS,
      },
    },
    ...w.blobs.map((blob, index) => {
      const size = blob.size * WIDTH;
      return h("div", {
        key: index,
        style: {
          position: "absolute",
          left: blob.x * WIDTH,
          top: blob.y * HEIGHT,
          width: size,
          height: size,
          borderRadius: size / 2,
          background: `radial-gradient(circle, ${blob.color} 0%, rgba(0,0,0,0) 70%)`,
        },
      });
    }),
  );
}

function Framed({ theme, src }) {
  const w = wallpapers[theme];
  return h(
    "div",
    {
      style: {
        width: "100%",
        height: "100%",
        position: "relative",
        display: "flex",
      },
    },
    h(Wallpaper, { theme }),
    h(
      "div",
      {
        style: {
          position: "absolute",
          left: PAD_X,
          top: PAD_TOP,
          width: SHOT_WIDTH,
          height: SHOT_HEIGHT,
          display: "flex",
          overflow: "hidden",
          borderRadius: 24,
          border: `2px solid ${w.windowBorder}`,
          boxShadow: w.shadow,
        },
      },
      h("img", {
        src,
        width: SHOT_WIDTH,
        height: SHOT_HEIGHT,
        style: { width: SHOT_WIDTH, height: SHOT_HEIGHT },
      }),
    ),
  );
}

await mkdir(outDir, { recursive: true });

const names = (await readdir(rawDir)).filter((name) => name.endsWith(".png"));

for (const name of names) {
  const theme = name.endsWith("-dark.png") ? "dark" : "light";
  const bytes = await readFile(resolve(rawDir, name));
  const src = `data:image/png;base64,${bytes.toString("base64")}`;
  const webp = await render(h(Framed, { theme, src }), {
    width: WIDTH,
    height: HEIGHT,
    format: "webp",
    lossless: true,
  });
  await writeFile(resolve(outDir, name.replace(/\.png$/, ".webp")), webp);
  console.log(`Framed ${name.replace(/\.png$/, ".webp")}`);
}
