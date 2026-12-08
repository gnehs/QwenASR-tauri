import { shouldUseForcedAligner } from "@/lib/forced-aligner";
import type { TranscriptionTask } from "@/types/transcription";

// Priors until this machine has its own history, fitted on a queue of 55
// podcast episodes (2 to 68 min, 1.7B, forced alignment and diarization on,
// M-series Mac). Each task costs a fixed part plus a part that scales with
// audio length: the ASR side spent about 2 s per task before scaling, and
// alignment about 1 s plus 6.9 ms per second of audio, after the aligner had
// loaded. Pricing a task by audio length alone undercharges short files.
const TASK_OVERHEAD_MS = 2000;
const ALIGNER_LOAD_MS = 500;
const ALIGNMENT_OVERHEAD_MS = 1000;
const ALIGNMENT_MS_PER_AUDIO_MS = 0.0069;
// Diarization runs alongside ASR, and a task waits only for the part that
// outlasts ASR. In the same queue it outlasted ASR on a quarter of the tasks,
// for an average wait of 1.1 ms per second of audio.
const DIARIZATION_WAIT_MS_PER_AUDIO_MS = 0.0011;
// Overall percent where the backend starts loading the aligner.
const ALIGN_PHASE_START_PERCENT = 8 + (99 - 8) * 0.96;
const SPEED_HISTORY_STORAGE_KEY = "qwenasr:processing-speed";
// Weight of the newest finished task in the stored moving average.
const SPEED_HISTORY_WEIGHT = 0.3;

/**
 * Processing speed on this machine as ms of work per ms of audio, after the
 * fixed per-task costs above are taken off. `base` is everything except
 * forced alignment, keyed by model and precision since they dominate ASR
 * speed; `align` uses one model, so it has a single rate, as does `diarize`,
 * the wait for speaker diarization after ASR.
 */
export type SpeedHistory = {
  base: Record<string, number>;
  align: number | null;
  diarize: number | null;
};

export type TaskWork = {
  key: string;
  audioMs: number;
  baseMs: number;
  alignMs: number | null;
  diarizeMs: number | null;
};

function speedKey(task: TranscriptionTask) {
  return `${task.modelId}:${task.options.asrPrecision}`;
}

export function finishedTaskWork(task: TranscriptionTask): TaskWork | null {
  if (task.status !== "completed" || !task.result || !task.audioDurationMs) {
    return null;
  }
  const { totalMs, alignmentMs, diarizationWaitMs } = task.result.timings;
  const aligned = shouldUseForcedAligner(task.options);
  const diarizeMs = task.options.diarizeSpeakers
    ? (diarizationWaitMs ?? null)
    : null;
  return {
    key: speedKey(task),
    audioMs: task.audioDurationMs,
    baseMs: Math.max(
      0,
      totalMs -
        TASK_OVERHEAD_MS -
        (aligned ? alignmentMs + ALIGNER_LOAD_MS : 0) -
        (diarizeMs ?? 0),
    ),
    alignMs: aligned ? Math.max(0, alignmentMs - ALIGNMENT_OVERHEAD_MS) : null,
    diarizeMs,
  };
}

function isFiniteRate(value: unknown): value is number {
  return typeof value === "number" && Number.isFinite(value) && value >= 0;
}

export function readSpeedHistory(): SpeedHistory {
  const empty: SpeedHistory = { base: {}, align: null, diarize: null };
  try {
    const raw = window.localStorage.getItem(SPEED_HISTORY_STORAGE_KEY);
    if (!raw) return empty;
    const parsed = JSON.parse(raw) as Partial<SpeedHistory>;
    const base = Object.fromEntries(
      Object.entries(parsed.base ?? {}).filter(([, rate]) =>
        isFiniteRate(rate),
      ),
    );
    return {
      base,
      align: isFiniteRate(parsed.align) ? parsed.align : null,
      diarize: isFiniteRate(parsed.diarize) ? parsed.diarize : null,
    };
  } catch {
    return empty;
  }
}

function blend(previous: number | null | undefined, next: number) {
  return previous == null
    ? next
    : previous + SPEED_HISTORY_WEIGHT * (next - previous);
}

/** Folds a finished task's measured speed into this machine's history. */
export function recordTaskSpeed(work: TaskWork) {
  const history = readSpeedHistory();
  history.base[work.key] = blend(
    history.base[work.key],
    work.baseMs / work.audioMs,
  );
  if (work.alignMs != null) {
    history.align = blend(history.align, work.alignMs / work.audioMs);
  }
  if (work.diarizeMs != null) {
    history.diarize = blend(history.diarize, work.diarizeMs / work.audioMs);
  }
  try {
    window.localStorage.setItem(
      SPEED_HISTORY_STORAGE_KEY,
      JSON.stringify(history),
    );
  } catch {
    // Storage may be unavailable; the estimate falls back to priors.
  }
}

function stageRemainingMs(task: TranscriptionTask, now: number) {
  if (task.progress?.etaMs == null || task.progressUpdatedAt == null) {
    return null;
  }
  return Math.max(0, task.progress.etaMs - (now - task.progressUpdatedAt));
}

type Totals = { workMs: number; audioMs: number };

function addTo(
  totals: Map<string, Totals>,
  key: string,
  workMs: number,
  audioMs: number,
) {
  const current = totals.get(key) ?? { workMs: 0, audioMs: 0 };
  totals.set(key, {
    workMs: current.workMs + workMs,
    audioMs: current.audioMs + audioMs,
  });
}

function rateOf(totals: Totals | undefined) {
  return totals && totals.audioMs > 0 ? totals.workMs / totals.audioMs : null;
}

/**
 * Rates for this queue: speed measured on this session's tasks first, then
 * this machine's stored history, then the benchmark priors. `finishedWork`
 * holds every task finished this session, including ones since cleared from
 * the list, so clearing finished tasks keeps their weight in the estimate.
 */
function buildRates(
  tasks: TranscriptionTask[],
  finishedWork: TaskWork[],
  now: number,
  history: SpeedHistory,
) {
  const base = new Map<string, Totals>();
  const align = new Map<string, Totals>();
  const diarize = new Map<string, Totals>();
  for (const work of finishedWork) {
    addTo(base, work.key, work.baseMs, work.audioMs);
    addTo(base, "*", work.baseMs, work.audioMs);
    if (work.alignMs != null) addTo(align, "*", work.alignMs, work.audioMs);
    if (work.diarizeMs != null) {
      addTo(diarize, "*", work.diarizeMs, work.audioMs);
    }
  }
  for (const task of tasks) {
    if (
      task.status === "running" &&
      task.audioDurationMs &&
      task.startedAt != null &&
      task.progress?.phase === "transcribingSegments"
    ) {
      const remainingMs = stageRemainingMs(task, now);
      if (remainingMs == null) continue;
      const workMs = Math.max(
        0,
        now - task.startedAt + remainingMs - TASK_OVERHEAD_MS,
      );
      addTo(base, speedKey(task), workMs, task.audioDurationMs);
      addTo(base, "*", workMs, task.audioDurationMs);
    }
  }

  const alignRate =
    rateOf(align.get("*")) ?? history.align ?? ALIGNMENT_MS_PER_AUDIO_MS;
  const diarizeRate =
    rateOf(diarize.get("*")) ??
    history.diarize ??
    DIARIZATION_WAIT_MS_PER_AUDIO_MS;
  const baseRate = (task: TranscriptionTask) =>
    rateOf(base.get(speedKey(task))) ??
    history.base[speedKey(task)] ??
    rateOf(base.get("*"));
  return {
    baseMs: (task: TranscriptionTask, audioMs: number) => {
      const rate = baseRate(task);
      return rate == null ? null : TASK_OVERHEAD_MS + audioMs * rate;
    },
    alignmentMs: (audioMs: number) =>
      ALIGNER_LOAD_MS + ALIGNMENT_OVERHEAD_MS + audioMs * alignRate,
    diarizationWaitMs: (audioMs: number) => audioMs * diarizeRate,
  };
}

type Rates = ReturnType<typeof buildRates>;

function runningRemainingMs(
  task: TranscriptionTask,
  now: number,
  rates: Rates,
): number | null {
  const audioMs = task.audioDurationMs;
  const stageMs = stageRemainingMs(task, now);
  const phase = task.progress?.phase;
  const pendingAlignmentMs =
    shouldUseForcedAligner(task.options) && audioMs
      ? rates.alignmentMs(audioMs)
      : 0;
  const pendingDiarizationMs =
    task.options.diarizeSpeakers && audioMs
      ? rates.diarizationWaitMs(audioMs)
      : 0;

  if (phase === "aligningTimestamps" && stageMs != null) return stageMs;
  if (
    phase === "loadingModel" &&
    (task.progress?.percent ?? 0) >= ALIGN_PHASE_START_PERCENT
  ) {
    return pendingAlignmentMs;
  }
  if (phase === "transcribingSegments" && stageMs != null) {
    return stageMs + pendingDiarizationMs + pendingAlignmentMs;
  }
  if (!audioMs || task.startedAt == null) return null;
  const baseMs = rates.baseMs(task, audioMs);
  if (baseMs == null) return null;
  return Math.max(
    0,
    baseMs + pendingDiarizationMs + pendingAlignmentMs - (now - task.startedAt),
  );
}

/**
 * Wall-clock time when every queued and running task should finish. Tasks run
 * one at a time, so each one costs a fixed overhead plus its audio length
 * priced at the processing speed for its model, plus forced alignment for
 * tasks that write SRT or JSON and the diarization wait for tasks that label
 * speakers.
 */
export function estimateQueueFinishAt(
  tasks: TranscriptionTask[],
  finishedWork: TaskWork[],
  now: number,
  history: SpeedHistory,
): number | null {
  const rates = buildRates(tasks, finishedWork, now, history);
  let pendingCount = 0;
  let totalRemainingMs = 0;
  for (const task of tasks) {
    if (task.status === "running") {
      const remainingMs = runningRemainingMs(task, now, rates);
      if (remainingMs == null) return null;
      pendingCount += 1;
      totalRemainingMs += remainingMs;
    } else if (task.status === "queued") {
      if (task.audioDurationMs == null) return null;
      const baseMs = rates.baseMs(task, task.audioDurationMs);
      if (baseMs == null) return null;
      pendingCount += 1;
      totalRemainingMs += baseMs;
      if (shouldUseForcedAligner(task.options)) {
        totalRemainingMs += rates.alignmentMs(task.audioDurationMs);
      }
      if (task.options.diarizeSpeakers) {
        totalRemainingMs += rates.diarizationWaitMs(task.audioDurationMs);
      }
    }
  }

  return pendingCount > 0 ? now + totalRemainingMs : null;
}
