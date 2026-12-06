// Captures the raw README screenshots. Starts Vite, opens the screenshot
// harness in headless Chrome for each locale and theme, clicks through the
// three views, and saves 2x PNGs to scripts/readme-screenshots/raw/. Run
// `pnpm screenshots:frame` afterwards (or `pnpm screenshots`) to frame them.
import { spawn } from "node:child_process";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createServer } from "vite";

const projectRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const rawDir = resolve(projectRoot, "scripts/readme-screenshots/raw");
const chrome =
  process.env.CHROME ??
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";

const WIDTH = 1180;
const HEIGHT = 760;
const locales = {
  en: { chooseFiles: "Choose files", addTask: "Add task" },
  "zh-Hant": { chooseFiles: "選擇檔案", addTask: "新增任務" },
};
const themes = ["light", "dark"];

const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

async function waitFor(check, what, timeoutMs = 15_000) {
  const start = Date.now();
  for (;;) {
    const value = await check();
    if (value) return value;
    if (Date.now() - start > timeoutMs)
      throw new Error(`Timed out waiting for ${what}`);
    await sleep(100);
  }
}

// A minimal Chrome DevTools Protocol client over the page's WebSocket.
async function connect(wsUrl) {
  const socket = new WebSocket(wsUrl);
  await new Promise((open, fail) => {
    socket.addEventListener("open", open, { once: true });
    socket.addEventListener("error", fail, { once: true });
  });
  let nextId = 0;
  const calls = new Map();
  socket.addEventListener("message", (event) => {
    const message = JSON.parse(event.data);
    const call = calls.get(message.id);
    if (!call) return;
    calls.delete(message.id);
    if (message.error) call.fail(new Error(message.error.message));
    else call.done(message.result);
  });
  const send = (method, params = {}) =>
    new Promise((done, fail) => {
      const id = ++nextId;
      calls.set(id, { done, fail });
      socket.send(JSON.stringify({ id, method, params }));
    });
  const evaluate = async (expression) => {
    const { result, exceptionDetails } = await send("Runtime.evaluate", {
      expression,
      awaitPromise: true,
      returnByValue: true,
    });
    if (exceptionDetails)
      throw new Error(
        exceptionDetails.exception?.description ?? exceptionDetails.text,
      );
    return result.value;
  };
  return { send, evaluate, close: () => socket.close() };
}

const clickButton = (scope, text) => `(() => {
  const root = ${scope};
  const button = root && [...root.querySelectorAll("button")].find((b) => b.textContent.trim() === ${JSON.stringify(text)});
  if (!button) return false;
  button.click();
  return true;
})()`;

const vite = await createServer({
  root: projectRoot,
  logLevel: "warn",
  server: { port: 1430, strictPort: false, host: "127.0.0.1" },
});
await vite.listen();
const origin = vite.resolvedUrls.local[0].replace(/\/$/, "");

const profile = await mkdtemp(join(tmpdir(), "qwenasr-capture-"));
const browser = spawn(
  chrome,
  [
    "--headless=new",
    `--user-data-dir=${profile}`,
    "--remote-debugging-port=0",
    "--hide-scrollbars",
    "--no-first-run",
    "about:blank",
  ],
  { stdio: "ignore" },
);

try {
  const port = await waitFor(async () => {
    try {
      return (
        await readFile(join(profile, "DevToolsActivePort"), "utf8")
      ).split("\n")[0];
    } catch {
      return null;
    }
  }, "Chrome to start");
  const targets = await (
    await fetch(`http://127.0.0.1:${port}/json/list`)
  ).json();
  const page = await connect(
    targets.find((t) => t.type === "page").webSocketDebuggerUrl,
  );
  await page.send("Page.enable");
  await page.send("Emulation.setDeviceMetricsOverride", {
    width: WIDTH,
    height: HEIGHT,
    deviceScaleFactor: 2,
    mobile: false,
  });

  const shoot = async (name) => {
    const { data } = await page.send("Page.captureScreenshot", {
      format: "png",
    });
    await writeFile(join(rawDir, `${name}.png`), Buffer.from(data, "base64"));
    console.log(`Captured ${name}.png`);
  };
  // Dialogs and sheets animate in; give them time to settle.
  const settle = () => sleep(800);

  for (const [locale, text] of Object.entries(locales)) {
    for (const theme of themes) {
      const suffix = `${locale}-${theme}`;
      await page.send("Emulation.setEmulatedMedia", {
        features: [{ name: "prefers-color-scheme", value: theme }],
      });
      await page.send("Page.navigate", {
        url: `${origin}/scripts/readme-screenshots/index.html?lang=${locale}`,
      });

      await waitFor(
        () => page.evaluate(clickButton("document", text.chooseFiles)),
        "the empty state",
      );
      await waitFor(
        () => page.evaluate(`!!document.querySelector('[role="dialog"]')`),
        "the new task dialog",
      );
      await settle();
      await shoot(`new-task-${suffix}`);

      await waitFor(
        () =>
          page.evaluate(
            clickButton(
              `document.querySelector('[role="dialog"]')`,
              text.addTask,
            ),
          ),
        "the add task button",
      );
      // Two mock tasks finish after 300 ms each; the third stays mid-transcription.
      await waitFor(
        () =>
          page.evaluate(
            `document.querySelectorAll("tbody tr").length >= 6 && !document.querySelector('[role="dialog"]')`,
          ),
        "the task list",
      );
      await sleep(1_200);
      await shoot(`tasks-${suffix}`);

      await page.evaluate(`document.querySelector("tbody tr").click()`);
      await waitFor(
        () => page.evaluate(`!!document.querySelector('[role="dialog"]')`),
        "the task details",
      );
      await settle();
      await shoot(`details-${suffix}`);
    }
  }
  page.close();
} finally {
  const exited = new Promise((done) => browser.once("exit", done));
  browser.kill();
  await exited;
  await rm(profile, { recursive: true, force: true });
  await vite.close();
}
