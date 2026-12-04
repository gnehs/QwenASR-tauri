import { shouldUseForcedAligner } from "@/lib/forced-aligner";
import type { TranscriptionTask } from "@/types/transcription";

// Priors until this machine has its own history, from pipeline_bench on
// 16m55s of speech (1.7B int8, M-series Mac): aligning took 11.6 s and loading
// the aligner about 0.5 s.
const ALIGNER_LOAD_MS = 500;
const ALIGNMENT_MS_PER_AUDIO_MS = 0.0115;
// Overall percent where the backend starts loading the aligner.
const ALIGN_PHASE_START_PERCENT = 8 + (99 - 8) * 0.96;
const SPEED_HISTORY_STORAGE_KEY = "qwenasr:processing-speed";
// Weight of the newest finished task in the stored moving average.
const SPEED_HISTORY_WEIGHT = 0.3;

/**
 * Processing speed on this machine as ms of work per ms of audio. `base` is
 * everything except forced alignment, keyed by model and precision since they
 * dominate ASR speed; `align` uses one model, so it has a single rate.
 */
export type SpeedHistory = {
  base: Record<string, number>;
  align: number | null;
};

type TaskWork = {
  key: string;
  audioMs: number;
  baseMs: number;
  alignMs: number | null;
};

function speedKey(task: TranscriptionTask) {
  return `${task.modelId}:${task.options.asrPrecision}`;
}

function finishedTaskWork(task: TranscriptionTask): TaskWork | null {
  if (task.status !== "completed" || !task.result || !task.audioDurationMs) {
    return null;
  }
  const { totalMs, alignmentMs } = task.result.timings;
  const aligned = shouldUseForcedAligner(task.options);
  return {
    key: speedKey(task),
    audioMs: task.audioDurationMs,
    baseMs: Math.max(
      0,
      totalMs - (aligned ? alignmentMs + ALIGNER_LOAD_MS : 0),
    ),
    alignMs: aligned ? alignmentMs : null,
  };
}

function isFiniteRate(value: unknown): value is number {
  return typeof value === "number" && Number.isFinite(value) && value >= 0;
}

export function readSpeedHistory(): SpeedHistory {
  const empty: SpeedHistory = { base: {}, align: null };
  try {
    const raw = window.localStorage.getItem(SPEED_HISTORY_STORAGE_KEY);
    if (!raw) return empty;
    const parsed = JSON.parse(raw) as Partial<SpeedHistory>;
    const base = Object.fromEntries(
      Object.entries(parsed.base ?? {}).filter(([, rate]) =>
        isFiniteRate(rate),
      ),
    );
    return { base, align: isFiniteRate(parsed.align) ? parsed.align : null };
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
export function recordTaskSpeed(task: TranscriptionTask) {
  const work = finishedTaskWork(task);
  if (!work) return;

  const history = readSpeedHistory();
  history.base[work.key] = blend(
    history.base[work.key],
    work.baseMs / work.audioMs,
  );
  if (work.alignMs != null) {
    history.align = blend(history.align, work.alignMs / work.audioMs);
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
 * this machine's stored history, then the benchmark priors.
 */
function buildRates(
  tasks: TranscriptionTask[],
  now: number,
  history: SpeedHistory,
) {
  const base = new Map<string, Totals>();
  const align = new Map<string, Totals>();
  for (const task of tasks) {
    const work = finishedTaskWork(task);
    if (work) {
      addTo(base, work.key, work.baseMs, work.audioMs);
      addTo(base, "*", work.baseMs, work.audioMs);
      if (work.alignMs != null) addTo(align, "*", work.alignMs, work.audioMs);
    } else if (
      task.status === "running" &&
      task.audioDurationMs &&
      task.startedAt != null &&
      task.progress?.phase === "transcribingSegments"
    ) {
      const remainingMs = stageRemainingMs(task, now);
      if (remainingMs == null) continue;
      const workMs = now - task.startedAt + remainingMs;
      addTo(base, speedKey(task), workMs, task.audioDurationMs);
      addTo(base, "*", workMs, task.audioDurationMs);
    }
  }

  const alignRate =
    rateOf(align.get("*")) ?? history.align ?? ALIGNMENT_MS_PER_AUDIO_MS;
  return {
    base: (task: TranscriptionTask) =>
      rateOf(base.get(speedKey(task))) ??
      history.base[speedKey(task)] ??
      rateOf(base.get("*")),
    alignmentMs: (audioMs: number) => ALIGNER_LOAD_MS + audioMs * alignRate,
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

  if (phase === "aligningTimestamps" && stageMs != null) return stageMs;
  if (
    phase === "loadingModel" &&
    (task.progress?.percent ?? 0) >= ALIGN_PHASE_START_PERCENT
  ) {
    return pendingAlignmentMs;
  }
  if (phase === "transcribingSegments" && stageMs != null) {
    return stageMs + pendingAlignmentMs;
  }
  const baseRate = rates.base(task);
  if (baseRate == null || !audioMs || task.startedAt == null) return null;
  return Math.max(
    0,
    audioMs * baseRate + pendingAlignmentMs - (now - task.startedAt),
  );
}

/**
 * Wall-clock time when every queued and running task should finish. Tasks run
 * one at a time, so each one's audio length is priced at the processing speed
 * for its model, plus forced alignment for tasks that write SRT or JSON.
 */
export function estimateQueueFinishAt(
  tasks: TranscriptionTask[],
  now: number,
  history: SpeedHistory,
): number | null {
  const rates = buildRates(tasks, now, history);
  let pendingCount = 0;
  let totalRemainingMs = 0;
  for (const task of tasks) {
    if (task.status === "running") {
      const remainingMs = runningRemainingMs(task, now, rates);
      if (remainingMs == null) return null;
      pendingCount += 1;
      totalRemainingMs += remainingMs;
    } else if (task.status === "queued") {
      const baseRate = rates.base(task);
      if (baseRate == null || task.audioDurationMs == null) return null;
      pendingCount += 1;
      totalRemainingMs += task.audioDurationMs * baseRate;
      if (shouldUseForcedAligner(task.options)) {
        totalRemainingMs += rates.alignmentMs(task.audioDurationMs);
      }
    }
  }

  return pendingCount > 0 ? now + totalRemainingMs : null;
}
