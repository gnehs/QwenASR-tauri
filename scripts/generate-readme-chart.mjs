import { writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const outDir = fileURLToPath(new URL("../docs/charts/", import.meta.url));

const runs = [
  {
    ours: true,
    app: "QwenASR Studio",
    model: { en: "0.6B 8-bit · Fastest", "zh-Hant": "0.6B 8-bit・最快" },
    seconds: 11,
    speed: 173,
    wer: 1.68,
  },
  {
    ours: true,
    app: "QwenASR Studio",
    model: { en: "1.7B 8-bit · Balanced", "zh-Hant": "1.7B 8-bit・均衡" },
    seconds: 16,
    speed: 121,
    wer: 1.27,
  },
  {
    ours: true,
    app: "QwenASR Studio",
    model: {
      en: "1.7B full precision · Best quality",
      "zh-Hant": "1.7B 完整精度・最高品質",
    },
    seconds: 23,
    speed: 85,
    wer: 1.34,
  },
  {
    ours: false,
    app: "mlx-qwen3-asr",
    model: { en: "Qwen3-ASR 0.6B 16-bit", "zh-Hant": "Qwen3-ASR 0.6B 16-bit" },
    seconds: 53,
    speed: 36,
    wer: 1.55,
  },
  {
    ours: false,
    app: "vllm-metal",
    model: { en: "Qwen3-ASR 0.6B 16-bit", "zh-Hant": "Qwen3-ASR 0.6B 16-bit" },
    seconds: 57,
    speed: 34,
    wer: 1.9,
  },
  {
    ours: false,
    app: "Whisper Transcription",
    model: { en: "Qwen3-ASR 1.7B ≈6-bit", "zh-Hant": "Qwen3-ASR 1.7B ≈6-bit" },
    seconds: 63,
    speed: 30,
    wer: 1.29,
  },
  {
    ours: false,
    app: "Whisper Transcription",
    model: {
      en: "Whisper Large v3 Turbo 16-bit",
      "zh-Hant": "Whisper Large v3 Turbo 16-bit",
    },
    seconds: 82,
    speed: 23,
    wer: 1.42,
  },
  {
    ours: false,
    app: "OminiX-MLX",
    model: { en: "Qwen3-ASR 1.7B 8-bit", "zh-Hant": "Qwen3-ASR 1.7B 8-bit" },
    seconds: 84,
    speed: 23,
    wer: 1.79,
  },
  {
    ours: false,
    app: "speech-swift",
    model: { en: "Qwen3-ASR 1.7B 5-bit", "zh-Hant": "Qwen3-ASR 1.7B 5-bit" },
    seconds: 85,
    speed: 23,
    wer: 1.99,
  },
  {
    ours: false,
    app: "mlx-qwen3-asr",
    model: { en: "Qwen3-ASR 1.7B 16-bit", "zh-Hant": "Qwen3-ASR 1.7B 16-bit" },
    seconds: 98,
    speed: 20,
    wer: 1.27,
  },
  {
    ours: false,
    app: "speech-swift",
    model: { en: "Qwen3-ASR 1.7B 8-bit", "zh-Hant": "Qwen3-ASR 1.7B 8-bit" },
    seconds: 103,
    speed: 19,
    wer: 1.96,
  },
  {
    ours: false,
    app: "qwen3-asr-mlx",
    model: { en: "Qwen3-ASR 1.7B 16-bit", "zh-Hant": "Qwen3-ASR 1.7B 16-bit" },
    seconds: 111,
    speed: 17,
    wer: 1.55,
  },
  {
    ours: false,
    app: "vllm-metal",
    model: { en: "Qwen3-ASR 1.7B 16-bit", "zh-Hant": "Qwen3-ASR 1.7B 16-bit" },
    seconds: 116,
    speed: 17,
    wer: 1.36,
  },
];

const copy = {
  en: {
    title: "Transcribing 32 minutes of audio, end to end",
    subtitle:
      "LibriSpeech test-clean · MacBook Pro M5 Pro, macOS 27.3 · shorter is better",
    speedHeader: "Speed",
    werHeader: "Word error rate",
    seconds: (s) => `${s} s`,
    speed: (x) => `${x}x`,
  },
  "zh-Hant": {
    title: "32 分鐘錄音，整段轉錄所需時間",
    subtitle:
      "LibriSpeech test-clean・MacBook Pro M5 Pro、macOS 27.3・越短越好",
    speedHeader: "速度",
    werHeader: "字詞錯誤率",
    seconds: (s) => `${s} 秒`,
    speed: (x) => `${x} 倍`,
  },
};

const themes = {
  light: {
    card: "#ffffff",
    border: "#e5e5e5",
    foreground: "#0a0a0a",
    muted: "#737373",
    ours: "#171717",
    others: "#a3a3a3",
  },
  dark: {
    card: "#171717",
    border: "#2e2e2e",
    foreground: "#fafafa",
    muted: "#a1a1a1",
    ours: "#e5e5e5",
    others: "#737373",
  },
};

const font = `-apple-system, BlinkMacSystemFont, 'Segoe UI', 'PingFang TC', 'Noto Sans TC', sans-serif`;

const width = 800;
const pad = 32;
const headerHeight = 112;
const rowHeight = 52;
const barX = 300;
const barMaxWidth = 220;
const barHeight = 18;
const werX = width - pad;
const speedX = werX - 120;
const height = headerHeight + runs.length * rowHeight + pad - 8;
const maxSeconds = Math.max(...runs.map((run) => run.seconds));

const escape = (text) =>
  text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");

function bar(x, y, w, h, r, fill) {
  return `<path d="M${x} ${y}h${w - r}a${r} ${r} 0 0 1 ${r} ${r}v${h - 2 * r}a${r} ${r} 0 0 1 -${r} ${r}h-${w - r}z" fill="${fill}"/>`;
}

function render(locale, themeName) {
  const t = copy[locale];
  const c = themes[themeName];
  const rows = runs.map((run, index) => {
    const top = headerHeight + index * rowHeight;
    const mid = top + rowHeight / 2;
    const w = (run.seconds / maxSeconds) * barMaxWidth;
    const valueWeight = run.ours ? 600 : 400;
    const valueColor = run.ours ? c.foreground : c.muted;
    return [
      `<text x="${pad}" y="${mid - 3}" font-size="15" font-weight="${run.ours ? 600 : 500}" fill="${c.foreground}">${escape(run.app)}</text>`,
      `<text x="${pad}" y="${mid + 15}" font-size="12.5" fill="${c.muted}">${escape(run.model[locale])}</text>`,
      bar(
        barX,
        mid - barHeight / 2,
        w,
        barHeight,
        4,
        run.ours ? c.ours : c.others,
      ),
      `<text x="${barX + w + 10}" y="${mid + 5}" font-size="14" font-weight="${valueWeight}" fill="${valueColor}">${escape(t.seconds(run.seconds))}</text>`,
      `<text x="${speedX}" y="${mid + 5}" font-size="14" text-anchor="end" fill="${c.muted}">${escape(t.speed(run.speed))}</text>`,
      `<text x="${werX}" y="${mid + 5}" font-size="14" text-anchor="end" fill="${c.muted}">${run.wer.toFixed(2)}%</text>`,
    ].join("\n    ");
  });
  const firstRowTop = headerHeight;
  const lastRowBottom = headerHeight + runs.length * rowHeight;
  const desc = runs
    .map(
      (run) => `${run.app} ${run.model.en}: ${run.seconds} s, WER ${run.wer}%`,
    )
    .join("; ");
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}" role="img" font-family="${font}">
  <title>${escape(t.title)}</title>
  <desc>${escape(desc)}</desc>
  <rect x="0.5" y="0.5" width="${width - 1}" height="${height - 1}" rx="14" fill="${c.card}" stroke="${c.border}"/>
  <text x="${pad}" y="${pad + 20}" font-size="20" font-weight="600" fill="${c.foreground}">${escape(t.title)}</text>
  <text x="${pad}" y="${pad + 46}" font-size="13" fill="${c.muted}">${escape(t.subtitle)}</text>
  <text x="${speedX}" y="${headerHeight - 4}" font-size="12.5" text-anchor="end" fill="${c.muted}">${escape(t.speedHeader)}</text>
  <text x="${werX}" y="${headerHeight - 4}" font-size="12.5" text-anchor="end" fill="${c.muted}">${escape(t.werHeader)}</text>
  <line x1="${barX}" y1="${firstRowTop + 8}" x2="${barX}" y2="${lastRowBottom - 8}" stroke="${c.border}" stroke-width="1"/>
  <g>
    ${rows.join("\n    ")}
  </g>
</svg>
`;
}

for (const locale of Object.keys(copy)) {
  for (const themeName of Object.keys(themes)) {
    const file = `${outDir}benchmark-${locale}-${themeName}.svg`;
    writeFileSync(file, render(locale, themeName));
    console.log(file);
  }
}
