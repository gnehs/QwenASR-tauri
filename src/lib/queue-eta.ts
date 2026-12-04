import type { TranscriptionTask } from "@/types/transcription";

function runningRemainingMs(task: TranscriptionTask, now: number) {
  if (task.progress?.etaMs == null || task.progressUpdatedAt == null) {
    return null;
  }
  return Math.max(0, task.progress.etaMs - (now - task.progressUpdatedAt));
}

/**
 * Wall-clock time when every queued and running task should finish. Tasks run
 * one at a time, so the processing speed observed on finished and running
 * tasks (ms of work per ms of audio) prices the audio still waiting.
 */
export function estimateQueueFinishAt(
  tasks: TranscriptionTask[],
  now: number,
): number | null {
  let observedWorkMs = 0;
  let observedAudioMs = 0;
  for (const task of tasks) {
    if (!task.audioDurationMs) continue;
    if (task.status === "completed" && task.result) {
      observedWorkMs += task.result.timings.totalMs;
      observedAudioMs += task.audioDurationMs;
    } else if (task.status === "running" && task.startedAt != null) {
      const remainingMs = runningRemainingMs(task, now);
      if (remainingMs == null) continue;
      observedWorkMs += now - task.startedAt + remainingMs;
      observedAudioMs += task.audioDurationMs;
    }
  }
  const workPerAudioMs =
    observedAudioMs > 0 ? observedWorkMs / observedAudioMs : null;

  let pendingCount = 0;
  let totalRemainingMs = 0;
  for (const task of tasks) {
    if (task.status === "running") {
      pendingCount += 1;
      const remainingMs = runningRemainingMs(task, now);
      if (remainingMs != null) {
        totalRemainingMs += remainingMs;
      } else if (
        workPerAudioMs != null &&
        task.audioDurationMs &&
        task.startedAt != null
      ) {
        totalRemainingMs += Math.max(
          0,
          task.audioDurationMs * workPerAudioMs - (now - task.startedAt),
        );
      } else {
        return null;
      }
    } else if (task.status === "queued") {
      pendingCount += 1;
      if (workPerAudioMs == null || task.audioDurationMs == null) return null;
      totalRemainingMs += task.audioDurationMs * workPerAudioMs;
    }
  }

  return pendingCount > 0 ? now + totalRemainingMs : null;
}
