// Browser-only harness for README screenshots. It replaces the Tauri IPC
// layer with canned data so the real UI renders outside the native app.
// `pnpm screenshots` drives it in headless Chrome, saves 2x captures to
// scripts/readme-screenshots/raw/, and frames them into docs/screenshots/.
// To drive it by hand, run `pnpm dev` and open
// http://127.0.0.1:1420/scripts/readme-screenshots/index.html?lang=en
// (or ?lang=zh-Hant) at 1180x760, click "Choose files", then "Add task".
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";

type Args = Record<string, unknown> & {
  request?: { audioPath: string };
  onProgress?: { id: number };
};

const params = new URLSearchParams(window.location.search);
const locale = params.get("lang") ?? "zh-Hant";
window.localStorage.clear();
window.localStorage.setItem("qwenasr.locale", locale);
window.localStorage.setItem("qwenasr:transcribed-file-count", "0");

const sampleFiles = [
  "/Users/demo/Movies/podcast-episode-12.mp3",
  "/Users/demo/Movies/product-demo.mov",
  "/Users/demo/Movies/weekly-meeting.m4a",
  "/Users/demo/Movies/lecture-intro.mp4",
  "/Users/demo/Movies/interview-raw.wav",
  "/Users/demo/Movies/vlog-tokyo-day3.mkv",
];

const models = [
  {
    id: "qwen3-asr-0.6b",
    title: "Qwen3-ASR 0.6B",
    repo: "Qwen/Qwen3-ASR-0.6B",
    description: "快速、適合大多數單次與批次轉錄工作。",
    sizeHint: "~1.9 GB",
    recommended: true,
    role: "transcription",
    installed: true,
  },
  {
    id: "qwen3-asr-0.6b-ja-anime-galgame",
    title: "Qwen3-ASR 0.6B JA Anime/Galgame",
    repo: "jaykwok/Qwen3-ASR-0.6B-JA-Anime-Galgame",
    description:
      "針對日本動畫、Galgame 與視覺小說語音微調，適合日語角色對白轉錄。",
    sizeHint: "~1.6 GB",
    recommended: false,
    role: "transcription",
    installed: false,
  },
  {
    id: "qwen3-asr-1.7b",
    title: "Qwen3-ASR 1.7B",
    repo: "Qwen/Qwen3-ASR-1.7B",
    description: "較高準確度，適合重要錄音或較複雜的聲學環境。",
    sizeHint: "~4.7 GB",
    recommended: false,
    role: "transcription",
    installed: true,
  },
  {
    id: "qwen3-asr-1.7b-ja-anime-galgame",
    title: "Qwen3-ASR 1.7B JA Anime/Galgame",
    repo: "jaykwok/Qwen3-ASR-1.7B-JA-Anime-Galgame",
    description:
      "針對日本動畫、Galgame 與視覺小說語音微調，適合需要較高準確度的日語角色對白。",
    sizeHint: "~4.1 GB",
    recommended: false,
    role: "transcription",
    installed: false,
  },
  {
    id: "qwen3-forced-aligner-0.6b",
    title: "Qwen3 ForcedAligner 0.6B",
    repo: "Qwen/Qwen3-ForcedAligner-0.6B",
    description: "對齊音訊與逐字稿，產生精準的字詞級字幕時間戳。",
    sizeHint: "~1.8 GB",
    recommended: false,
    role: "forcedAlignment",
    installed: true,
  },
].map((model) => ({
  ...model,
  path: `/Users/demo/Library/Application Support/models/${model.id}`,
  files: [],
  missingFiles: [],
}));

const transcripts: Record<string, string[]> = {
  en: [
    "Welcome back to the show.",
    "Today we're talking about running speech recognition entirely on your own Mac.",
    "No uploads, no waiting in a queue, just drop a file in and get a transcript.",
    "Let's start with how the models are downloaded and stored.",
    "The first time you pick a model, the app fetches it from Hugging Face.",
    "After that, everything runs offline on Apple Silicon.",
    "You can queue up a whole folder of recordings and walk away.",
    "When a file finishes, you get a plain-text transcript right next to it.",
    "Turn on subtitles and you'll also get an SRT file with word-level timing.",
    "If a name keeps coming out wrong, add it to the recognition prompt.",
  ],
  "zh-Hant": [
    "歡迎回到我們的節目。",
    "今天要聊的是怎麼在自己的 Mac 上完成語音辨識。",
    "不用上傳、不用排隊，把檔案拖進來就能拿到逐字稿。",
    "先從模型怎麼下載、存放在哪裡開始說起。",
    "第一次選擇模型時，程式會從 Hugging Face 下載。",
    "之後的辨識都在 Apple Silicon 上離線完成。",
    "你可以一次把整個資料夾的錄音丟進佇列，然後去忙別的事。",
    "每個檔案完成後，旁邊就會多一份純文字逐字稿。",
    "打開字幕輸出，還會得到帶有精準時間軸的 SRT 檔。",
    "如果某個人名老是辨識錯，就把它加進辨識提示詞。",
  ],
};

const timings = {
  audioPrepareMs: 420,
  vadMs: 310,
  asrMs: 18_400,
  asrMelMs: 600,
  asrEncoderMs: 4_100,
  asrPromptMs: 90,
  asrPrefillMs: 1_200,
  asrDecodeMs: 12_100,
  asrPostprocessMs: 310,
  alignmentMs: 3_900,
  finalizeMs: 120,
  asrChunkCount: 12,
  asrGeneratedTokens: 2_480,
  totalMs: 23_150,
};

function buildResult(audioPath: string) {
  const lines = transcripts[locale] ?? transcripts.en;
  const segments = lines.map((text, index) => ({
    startMs: index * 4_200,
    endMs: index * 4_200 + 3_900,
    text,
  }));
  const stem = audioPath.replace(/\.[^.]+$/, "");
  return {
    audioPath,
    text: lines.join("\n"),
    segments,
    detectedLanguage: locale === "en" ? "English" : "Chinese",
    languageSource: "detected",
    alignmentStatus: "forced",
    alignmentCoverage: 1,
    txtPath: `${stem}.txt`,
    srtPath: `${stem}.srt`,
    jsonPath: null,
    durationMs: 1_284_000,
    timings,
  };
}

function sendProgress(channelId: number, audioPath: string) {
  const lines = transcripts[locale] ?? transcripts.en;
  window.__TAURI_INTERNALS__.runCallback(channelId, {
    index: 0,
    message: {
      state: "running",
      phase: "asr",
      message: "",
      audioPath,
      currentFile: audioPath,
      fileIndex: 0,
      totalFiles: 1,
      percent: 62,
      elapsedMs: 14_200,
      etaMs: 8_600,
      chunkIndex: 7,
      totalChunks: 12,
      chunkStartMs: 420_000,
      chunkEndMs: 480_000,
      processedAudioMs: 480_000,
      totalSpeechMs: 780_000,
      skippedSilenceMs: 12_000,
      partialSegments: lines.slice(0, 3).map((text, index) => ({
        startMs: index * 4_200,
        endMs: index * 4_200 + 3_900,
        text,
      })),
      partialSegmentsStart: 0,
      timings: null,
    },
  });
}

let transcribeCalls = 0;

// The native window draws macOS traffic lights over the toolbar and the app
// leaves room for them; draw stand-ins so screenshots look like the real app.
// Toasts are hidden so they don't cover the content.
const style = document.createElement("style");
style.textContent = `
  [data-sonner-toaster] { display: none !important; }
  #readme-traffic-lights {
    position: fixed; top: 18px; left: 18px; z-index: 2147483647;
    display: flex; gap: 8px; pointer-events: none;
  }
  #readme-traffic-lights span {
    width: 12px; height: 12px; border-radius: 50%;
    box-shadow: inset 0 0 0 0.5px rgb(0 0 0 / 0.18);
  }
`;
document.head.append(style);
const lights = document.createElement("div");
lights.id = "readme-traffic-lights";
for (const color of ["#ff5f57", "#febc2e", "#28c840"]) {
  const dot = document.createElement("span");
  dot.style.background = color;
  lights.append(dot);
}
document.body.append(lights);

mockWindows("main");
mockIPC(
  async (cmd, rawArgs) => {
    const args = (rawArgs ?? {}) as Args;
    switch (cmd) {
      case "list_available_models":
        return models;
      case "get_ffmpeg_status":
        return { available: true, version: "8.0" };
      case "collect_input_files":
        return { files: args.paths, skipped: 0 };
      case "probe_audio_durations":
        return (args.paths as string[]).map(() => 3_108_000);
      case "plugin:dialog|open":
        return sampleFiles;
      case "plugin:notification|is_permission_granted":
        return false;
      case "plugin:notification|request_permission":
        return "denied";
      case "transcribe_file": {
        transcribeCalls += 1;
        const audioPath = args.request?.audioPath ?? "";
        if (transcribeCalls <= 2) {
          await new Promise((resolve) => setTimeout(resolve, 300));
          return buildResult(audioPath);
        }
        if (args.onProgress) sendProgress(args.onProgress.id, audioPath);
        return new Promise(() => {});
      }
      default:
        return null;
    }
  },
  { shouldMockEvents: true },
);
