import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useLingui } from "@lingui/react/macro";
import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import {
  isPermissionGranted,
  requestPermission,
  sendNotification,
} from "@tauri-apps/plugin-notification";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { toast } from "sonner";

import { defaultOptions, languageItems } from "@/lib/app-constants";
import { basename, formatInvokeError, uniquePaths } from "@/lib/format";
import { shouldUseForcedAligner } from "@/lib/forced-aligner";
import {
  finishedTaskWork,
  recordTaskSpeed,
  type TaskWork,
} from "@/lib/queue-eta";
import type {
  DownloadProgress,
  FfmpegStatus,
  ModelStatus,
  OptionsState,
  TaskDraft,
  TranscriptionProgress,
  TranscriptionResult,
  TranscriptionResultPayload,
  TranscriptionTask,
} from "@/types/transcription";

const selectedModelStorageKey = "qwenasr:selected-model-id";
const transcriptionOptionsStorageKey = "qwenasr:transcription-options";
const transcribedFileCountStorageKey = "qwenasr:transcribed-file-count";
const forcedAlignerModelId = "qwen3-forced-aligner-0.6b";
const speakerDiarizationModelId = "nemotron-3-diarization";
let notificationPermissionRequested = false;
const downloadSpeedWindowMs = 5000;
const progressUpdateIntervalMs = 200;

type DownloadSpeedSample = {
  timestamp: number;
  completedBytes: number;
};

type DownloadSpeedMovingAverageTracker = {
  modelId: string;
  currentFile: string | null;
  completedBeforeCurrentFile: number;
  currentFileCompleted: number;
  samples: DownloadSpeedSample[];
};

type PendingTranscriptionProgress = {
  progress: TranscriptionProgress;
  updatedAt: number;
};

function readStoredSelectedModelId() {
  try {
    return window.localStorage.getItem(selectedModelStorageKey) ?? "";
  } catch {
    return "";
  }
}

function writeStoredSelectedModelId(modelId: string) {
  try {
    window.localStorage.setItem(selectedModelStorageKey, modelId);
  } catch {
    // Ignore storage failures so model selection still works in restricted webviews.
  }
}

function readStoredTranscriptionOptions(): OptionsState {
  try {
    const raw = window.localStorage.getItem(transcriptionOptionsStorageKey);
    if (!raw) return { ...defaultOptions };

    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
      return { ...defaultOptions };
    }

    const stored = parsed as Record<string, unknown>;
    const language =
      typeof stored.language === "string" &&
      languageItems.some((item) => item.value === stored.language)
        ? stored.language
        : defaultOptions.language;
    const writeSrt =
      typeof stored.writeSrt === "boolean"
        ? stored.writeSrt
        : defaultOptions.writeSrt;
    const context =
      typeof stored.context === "string"
        ? stored.context
        : defaultOptions.context;
    const writeTxt =
      typeof stored.writeTxt === "boolean" ? stored.writeTxt : false;
    const segmentByPunctuation =
      typeof stored.segmentByPunctuation === "boolean"
        ? stored.segmentByPunctuation
        : defaultOptions.segmentByPunctuation;
    const writeJson =
      typeof stored.writeJson === "boolean"
        ? stored.writeJson
        : defaultOptions.writeJson;
    const autoSkipNonSpeech =
      typeof stored.autoSkipNonSpeech === "boolean"
        ? stored.autoSkipNonSpeech
        : defaultOptions.autoSkipNonSpeech;
    const asrPrecision =
      stored.asrPrecision === "full" ||
      stored.asrPrecision === "int8" ||
      stored.asrPrecision === "int4"
        ? stored.asrPrecision
        : defaultOptions.asrPrecision;
    const diarizeSpeakers =
      typeof stored.diarizeSpeakers === "boolean"
        ? stored.diarizeSpeakers
        : defaultOptions.diarizeSpeakers;

    return {
      language,
      context,
      writeTxt,
      writeSrt,
      writeJson,
      segmentByPunctuation,
      autoSkipNonSpeech,
      asrPrecision,
      diarizeSpeakers,
    };
  } catch {
    return { ...defaultOptions };
  }
}

function writeStoredTranscriptionOptions(options: OptionsState) {
  try {
    window.localStorage.setItem(
      transcriptionOptionsStorageKey,
      JSON.stringify(options),
    );
  } catch {
    // Ignore storage failures so task creation still works in restricted webviews.
  }
}

function readStoredTranscribedFileCount() {
  try {
    const raw = window.localStorage.getItem(transcribedFileCountStorageKey);
    if (raw === null) return 0;

    const count = Number(raw);
    return Number.isSafeInteger(count) && count >= 0 ? count : 0;
  } catch {
    return 0;
  }
}

function writeStoredTranscribedFileCount(count: number) {
  try {
    window.localStorage.setItem(transcribedFileCountStorageKey, String(count));
  } catch {
    // Ignore storage failures so transcription still works in restricted webviews.
  }
}

function createTaskId() {
  return window.crypto?.randomUUID?.() ?? `${Date.now()}-${Math.random()}`;
}

function pathsFromDialogSelection(selected: string | string[] | null) {
  if (typeof selected === "string") return [selected];
  if (Array.isArray(selected)) return selected;
  return [];
}

function buildOptionsPayload(task: TranscriptionTask, speakerLabel: string) {
  return {
    modelId: task.modelId,
    language: task.options.language,
    context: task.options.context.trim(),
    writeTxt: task.options.writeTxt,
    writeSrt: task.options.writeSrt,
    writeJson: task.options.writeJson,
    segmentByPunctuation: task.options.segmentByPunctuation,
    autoSkipNonSpeech: task.options.autoSkipNonSpeech,
    asrPrecision: task.options.asrPrecision,
    diarizeSpeakers: task.options.diarizeSpeakers,
    speakerLabel,
    outputDir: task.outputDir || null,
  };
}

function isInvokeErrorKind(error: unknown, kind: string) {
  return Boolean(
    error &&
    typeof error === "object" &&
    (error as { kind?: unknown }).kind === kind,
  );
}

function movingAverageDownloadSpeed(
  progress: DownloadProgress,
  now: number,
  previous: DownloadSpeedMovingAverageTracker | null,
) {
  let tracker = previous;
  const completedBytes = Math.max(0, progress.fileBytesCompleted);

  if (
    !tracker ||
    tracker.modelId !== progress.modelId ||
    progress.state === "starting"
  ) {
    tracker = {
      modelId: progress.modelId,
      currentFile: progress.currentFile,
      completedBeforeCurrentFile: 0,
      currentFileCompleted: completedBytes,
      samples: [],
    };
  } else {
    const nextFile = progress.currentFile;

    if (nextFile && tracker.currentFile && nextFile !== tracker.currentFile) {
      tracker = {
        ...tracker,
        currentFile: nextFile,
        completedBeforeCurrentFile:
          tracker.completedBeforeCurrentFile + tracker.currentFileCompleted,
        currentFileCompleted: completedBytes,
      };
    } else {
      tracker = {
        ...tracker,
        currentFile: tracker.currentFile ?? nextFile,
        currentFileCompleted: Math.max(
          tracker.currentFileCompleted,
          completedBytes,
        ),
      };
    }
  }

  const totalCompletedBytes =
    tracker.completedBeforeCurrentFile + tracker.currentFileCompleted;
  const windowStart = now - downloadSpeedWindowMs;
  const samples = [
    ...tracker.samples.filter((sample) => sample.timestamp >= windowStart),
    { timestamp: now, completedBytes: totalCompletedBytes },
  ];
  const firstSample = samples[0];
  const lastSample = samples[samples.length - 1];
  const elapsedSeconds =
    firstSample && lastSample
      ? Math.max((lastSample.timestamp - firstSample.timestamp) / 1000, 0)
      : 0;
  const speedBytesPerSec =
    elapsedSeconds > 0
      ? Math.max(
          0,
          (lastSample.completedBytes - firstSample.completedBytes) /
            elapsedSeconds,
        )
      : 0;

  return { tracker: { ...tracker, samples }, speedBytesPerSec };
}

async function sendTaskNotification(
  task: TranscriptionTask,
  result: TranscriptionResult,
  title: string,
  completedMessage: string,
  outputMessagePrefix: string,
) {
  try {
    let permissionGranted = await isPermissionGranted();

    if (!permissionGranted) {
      if (notificationPermissionRequested) return;

      notificationPermissionRequested = true;
      const permission = await requestPermission();
      permissionGranted = permission === "granted";
    }

    if (permissionGranted) {
      const outputFormats = [
        result.txtPath ? "TXT" : null,
        result.srtPath ? "SRT" : null,
        result.jsonPath ? "JSON" : null,
      ].filter(Boolean);
      sendNotification({
        title,
        body: `${basename(task.audioPath)} ${completedMessage}${
          outputFormats.length > 0
            ? `${outputMessagePrefix} ${outputFormats.join("、")}`
            : ""
        }`,
      });
    }
  } catch {
    // Notification failure should not affect transcription state.
  }
}

export function useTranscriptionWorkspace() {
  const { t } = useLingui();
  const [models, setModels] = useState<ModelStatus[]>([]);
  const [ffmpeg, setFfmpeg] = useState<FfmpegStatus>({
    available: false,
    version: null,
  });
  const [selectedModelId, setSelectedModelId] = useState(
    readStoredSelectedModelId,
  );
  const [outputDir, setOutputDir] = useState("");
  const [options, setOptions] = useState<OptionsState>(
    readStoredTranscriptionOptions,
  );
  const [taskDraft, setTaskDraft] = useState<TaskDraft>(() => ({
    files: [],
    modelId: "",
    outputDir: "",
    options: readStoredTranscriptionOptions(),
  }));
  const [isTaskDialogOpen, setTaskDialogOpen] = useState(false);
  const [isDraggingFiles, setIsDraggingFiles] = useState(false);
  const [tasks, setTasks] = useState<TranscriptionTask[]>([]);
  const speedRecordedTaskIdsRef = useRef(new Set<string>());
  // Measured speed of every task finished this session, kept after the task
  // leaves the list so the queue estimate does not lose its weight.
  const [finishedWorkById, setFinishedWorkById] = useState<
    Record<string, TaskWork>
  >({});
  const finishedWork = useMemo(
    () => Object.values(finishedWorkById),
    [finishedWorkById],
  );

  useEffect(() => {
    const recorded = speedRecordedTaskIdsRef.current;
    const newWork: Record<string, TaskWork> = {};
    for (const task of tasks) {
      if (task.status !== "completed") {
        recorded.delete(task.id);
      } else if (!recorded.has(task.id)) {
        recorded.add(task.id);
        const work = finishedTaskWork(task);
        if (work) {
          recordTaskSpeed(work);
          newWork[task.id] = work;
        }
      }
    }
    if (Object.keys(newWork).length > 0) {
      setFinishedWorkById((current) => ({ ...current, ...newWork }));
    }
  }, [tasks]);
  const [transcribedFileCount, setTranscribedFileCount] = useState(
    readStoredTranscribedFileCount,
  );
  const [downloadProgress, setDownloadProgress] =
    useState<DownloadProgress | null>(null);
  const [
    downloadMovingAverageSpeedBytesPerSec,
    setDownloadMovingAverageSpeedBytesPerSec,
  ] = useState(0);
  const [isDownloading, setIsDownloading] = useState(false);
  const [isConfirmingTasks, setIsConfirmingTasks] = useState(false);
  const [isTaskModelDownloadDialogOpen, setTaskModelDownloadDialogOpen] =
    useState(false);
  const [taskDownloadModelTitles, setTaskDownloadModelTitles] = useState<
    string[]
  >([]);
  const [taskModelDownloadError, setTaskModelDownloadError] = useState<
    string | null
  >(null);
  const [deletingModelId, setDeletingModelId] = useState<string | null>(null);
  const [cancellingTaskId, setCancellingTaskId] = useState<string | null>(null);
  const runningTaskIdRef = useRef<string | null>(null);
  const queueHasRunRef = useRef(false);
  const cancellingTaskIdRef = useRef<string | null>(null);
  const pendingTranscriptionProgressRef =
    useRef<PendingTranscriptionProgress | null>(null);
  const lastTranscriptionProgressRef = useRef<TranscriptionProgress | null>(
    null,
  );
  const progressFlushTimerRef = useRef<number | null>(null);
  const lastProgressCommitAtRef = useRef(0);
  const openTaskDialogRef = useRef<(paths: string[]) => Promise<void>>(
    async () => {},
  );
  const downloadSpeedMovingAverageRef =
    useRef<DownloadSpeedMovingAverageTracker | null>(null);

  const transcriptionModels = useMemo(
    () => models.filter((model) => model.role === "transcription"),
    [models],
  );
  const selectedModel = transcriptionModels.find(
    (model) => model.id === selectedModelId,
  );
  const draftModel = transcriptionModels.find(
    (model) => model.id === taskDraft.modelId,
  );
  const hasReadyModel = Boolean(selectedModel?.installed);
  const runningTask = tasks.find((task) => task.status === "running") ?? null;
  const isTranscribing = Boolean(runningTask);
  const canConfirmTasks =
    taskDraft.files.length > 0 &&
    Boolean(draftModel) &&
    !isConfirmingTasks &&
    (Boolean(draftModel?.installed) || !isDownloading);

  const defaultModelId = useCallback(() => {
    const installedSelected = transcriptionModels.find(
      (model) => model.id === selectedModelId && model.installed,
    );
    if (installedSelected) return installedSelected.id;

    return (
      transcriptionModels.find((model) => model.recommended && model.installed)
        ?.id ??
      transcriptionModels.find((model) => model.installed)?.id ??
      selectedModelId ??
      ""
    );
  }, [transcriptionModels, selectedModelId]);

  const openTaskDialog = useCallback(
    async (paths: string[]) => {
      const uniqueSelectedPaths = uniquePaths(paths);
      let acceptedPaths: string[];
      let rejectedCount: number;
      try {
        const collected = await invoke<{ files: string[]; skipped: number }>(
          "collect_input_files",
          { paths: uniqueSelectedPaths },
        );
        acceptedPaths = uniquePaths(collected.files);
        rejectedCount = collected.skipped;
      } catch (error) {
        toast.error(formatInvokeError(error));
        return;
      }

      if (acceptedPaths.length === 0) {
        toast.error(t`No files can be added`);
        return;
      }

      if (rejectedCount > 0) {
        toast.warning(t`Skipped ${rejectedCount} items that are not files`);
      }

      setTaskDraft({
        files: acceptedPaths,
        modelId: defaultModelId(),
        outputDir,
        options,
      });
      setTaskDialogOpen(true);
    },
    [defaultModelId, options, outputDir, t],
  );

  const clearPendingTranscriptionProgress = useCallback(() => {
    if (progressFlushTimerRef.current !== null) {
      window.clearTimeout(progressFlushTimerRef.current);
      progressFlushTimerRef.current = null;
    }
    pendingTranscriptionProgressRef.current = null;
  }, []);

  const flushTranscriptionProgress = useCallback((taskId: string) => {
    progressFlushTimerRef.current = null;
    const pending = pendingTranscriptionProgressRef.current;
    pendingTranscriptionProgressRef.current = null;
    if (!pending || runningTaskIdRef.current !== taskId) return;

    lastTranscriptionProgressRef.current = pending.progress;
    lastProgressCommitAtRef.current = Date.now();
    setTasks((current) => {
      const index = current.findIndex((item) => item.id === taskId);
      if (index === -1) return current;

      const task = current[index];
      const nextTasks = current.slice();
      nextTasks[index] = {
        ...task,
        progress: pending.progress,
        progressUpdatedAt: pending.updatedAt,
      };
      return nextTasks;
    });
  }, []);

  const queueTranscriptionProgress = useCallback(
    (taskId: string, progress: TranscriptionProgress) => {
      if (runningTaskIdRef.current !== taskId) return;

      const previous =
        pendingTranscriptionProgressRef.current?.progress ??
        lastTranscriptionProgressRef.current;
      const previousSegments = previous?.partialSegments ?? [];
      const partialSegments =
        progress.partialSegmentsStart === null
          ? (previous?.partialSegments ?? null)
          : [
              ...previousSegments.slice(
                0,
                Math.max(
                  0,
                  Math.min(
                    progress.partialSegmentsStart,
                    previousSegments.length,
                  ),
                ),
              ),
              ...(progress.partialSegments ?? []),
            ];
      pendingTranscriptionProgressRef.current = {
        progress: {
          ...progress,
          partialSegments,
        },
        updatedAt: Date.now(),
      };

      if (progressFlushTimerRef.current !== null) return;

      const remainingMs = Math.max(
        0,
        progressUpdateIntervalMs -
          (Date.now() - lastProgressCommitAtRef.current),
      );
      if (remainingMs === 0) {
        flushTranscriptionProgress(taskId);
        return;
      }

      progressFlushTimerRef.current = window.setTimeout(() => {
        flushTranscriptionProgress(taskId);
      }, remainingMs);
    },
    [flushTranscriptionProgress],
  );

  const runQueuedTask = useCallback(
    async (task: TranscriptionTask) => {
      runningTaskIdRef.current = task.id;
      clearPendingTranscriptionProgress();
      lastTranscriptionProgressRef.current = null;
      lastProgressCommitAtRef.current = 0;
      setTasks((current) =>
        current.map((item) =>
          item.id === task.id
            ? {
                ...item,
                status: "running",
                error: null,
                progress: null,
                progressUpdatedAt: null,
                result: null,
                startedAt: Date.now(),
                completedAt: null,
              }
            : item,
        ),
      );

      try {
        const onProgress = new Channel<TranscriptionProgress>();
        onProgress.onmessage = (progress) => {
          queueTranscriptionProgress(task.id, progress);
        };

        // A queued task owns the worker until its complete command response arrives.
        // The batch command intentionally runs ASR for later files before it finalizes
        // the current file, which does not match the task queue's end-to-end ordering.
        const result = await invoke<TranscriptionResultPayload>(
          "transcribe_file",
          {
            request: {
              taskId: task.id,
              audioPath: task.audioPath,
              options: buildOptionsPayload(task, t`Speaker`),
            },
            onProgress,
          },
        );
        const { words: _unusedWords, ...storedResult } = result;

        setTasks((current) =>
          current.map((item) =>
            item.id === task.id
              ? {
                  ...item,
                  status: "completed",
                  progress: null,
                  progressUpdatedAt: null,
                  result: storedResult,
                  completedAt: Date.now(),
                }
              : item,
          ),
        );
        setTranscribedFileCount((current) => {
          const next = current + 1;
          writeStoredTranscribedFileCount(next);
          return next;
        });
        toast.success(t`${basename(task.audioPath)} transcription completed`);
        void sendTaskNotification(
          task,
          storedResult,
          t`Transcription complete`,
          t`completed`,
          t`, exported`,
        );
      } catch (error) {
        if (isInvokeErrorKind(error, "cancelled")) {
          setTasks((current) =>
            current.map((item) =>
              item.id === task.id
                ? {
                    ...item,
                    status: "cancelled",
                    progress: null,
                    progressUpdatedAt: null,
                    error: null,
                    completedAt: Date.now(),
                  }
                : item,
            ),
          );
          toast.info(t`${basename(task.audioPath)} cancelled`);
        } else {
          const message = formatInvokeError(error);
          setTasks((current) =>
            current.map((item) =>
              item.id === task.id
                ? {
                    ...item,
                    status: "failed",
                    error: message,
                    progressUpdatedAt: null,
                    completedAt: Date.now(),
                  }
                : item,
            ),
          );
          toast.error(t`${basename(task.audioPath)} transcription failed`, {
            description: message,
          });
        }
      } finally {
        clearPendingTranscriptionProgress();
        runningTaskIdRef.current = null;
        if (cancellingTaskIdRef.current === task.id) {
          cancellingTaskIdRef.current = null;
          setCancellingTaskId(null);
        }
        lastTranscriptionProgressRef.current = null;
        lastProgressCommitAtRef.current = 0;
      }
    },
    [clearPendingTranscriptionProgress, queueTranscriptionProgress, t],
  );

  useEffect(
    () => () => {
      clearPendingTranscriptionProgress();
    },
    [clearPendingTranscriptionProgress],
  );

  useEffect(() => {
    refreshRuntime();

    const unlisteners = Promise.all([
      listen<DownloadProgress>("model-download-progress", (event) => {
        const averaged = movingAverageDownloadSpeed(
          event.payload,
          Date.now(),
          downloadSpeedMovingAverageRef.current,
        );
        downloadSpeedMovingAverageRef.current = averaged.tracker;
        setDownloadMovingAverageSpeedBytesPerSec(averaged.speedBytesPerSec);
        setDownloadProgress(event.payload);
        if (event.payload.state === "complete") {
          setIsDownloading(false);
          refreshModels();
        }
      }),
    ]);

    return () => {
      unlisteners.then((items) => items.forEach((unlisten) => unlisten()));
    };
  }, []);

  useEffect(() => {
    openTaskDialogRef.current = openTaskDialog;
  }, [openTaskDialog]);

  const hasLoadedModels = models.length > 0;
  useEffect(() => {
    if (!hasLoadedModels) return;
    let active = true;
    const takeOpenedFiles = () =>
      invoke<string[]>("take_opened_files")
        .then((paths) => {
          if (active && paths.length > 0) {
            void openTaskDialogRef.current(paths);
          }
        })
        .catch(() => {
          // Ignore failures when running outside the Tauri runtime.
        });

    const unlisten = listen("files-opened", () => void takeOpenedFiles());
    void takeOpenedFiles();
    return () => {
      active = false;
      void unlisten.then((stopListening) => stopListening()).catch(() => {});
    };
  }, [hasLoadedModels]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let active = true;

    getCurrentWebview()
      .onDragDropEvent((event) => {
        if (event.payload.type === "enter" || event.payload.type === "over") {
          setIsDraggingFiles(true);
          return;
        }

        setIsDraggingFiles(false);
        if (event.payload.type === "drop") {
          void openTaskDialogRef.current(event.payload.paths);
        }
      })
      .then((handler) => {
        if (active) {
          unlisten = handler;
        } else {
          handler();
        }
      })
      .catch(() => {
        setIsDraggingFiles(false);
      });

    return () => {
      active = false;
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    if (transcriptionModels.length === 0) return;

    const hasSelectedModel = transcriptionModels.some(
      (model) => model.id === selectedModelId,
    );

    if (!hasSelectedModel) {
      setSelectedModelId(
        transcriptionModels.find((model) => model.recommended)?.id ??
          transcriptionModels[0].id,
      );
    }
  }, [selectedModelId, transcriptionModels]);

  useEffect(() => {
    if (transcriptionModels.length === 0 || !selectedModelId) return;

    const hasSelectedModel = transcriptionModels.some(
      (model) => model.id === selectedModelId,
    );

    if (hasSelectedModel) {
      writeStoredSelectedModelId(selectedModelId);
    }
  }, [selectedModelId, transcriptionModels]);

  useEffect(() => {
    if (!isTaskDialogOpen || taskDraft.modelId) return;

    setTaskDraft((current) => ({
      ...current,
      modelId: defaultModelId(),
    }));
  }, [defaultModelId, isTaskDialogOpen, taskDraft.modelId]);

  useEffect(() => {
    if (runningTaskIdRef.current) return;

    const queuedTasks = tasks.filter((task) => task.status === "queued");
    const firstTask = queuedTasks[0];
    if (firstTask) {
      void runQueuedTask(firstTask);
    }
  }, [runQueuedTask, tasks]);

  useEffect(() => {
    const hasActiveTask = tasks.some(
      (task) => task.status === "queued" || task.status === "running",
    );
    if (hasActiveTask) {
      queueHasRunRef.current = true;
      return;
    }

    if (!queueHasRunRef.current) return;
    queueHasRunRef.current = false;
    void invoke<boolean>("release_cached_engine").catch(() => {});
  }, [tasks]);

  async function refreshRuntime() {
    await Promise.all([refreshModels(), refreshFfmpeg()]);
  }

  async function refreshModels() {
    try {
      setModels(await invoke<ModelStatus[]>("list_available_models"));
    } catch (error) {
      toast.error(formatInvokeError(error));
    }
  }

  async function refreshFfmpeg() {
    try {
      setFfmpeg(await invoke<FfmpegStatus>("get_ffmpeg_status"));
    } catch (error) {
      toast.error(formatInvokeError(error));
    }
  }

  async function pickFilesForTasks() {
    const selected = await open({
      multiple: true,
    });
    const selectedPaths = pathsFromDialogSelection(selected);
    if (selectedPaths.length > 0) {
      await openTaskDialog(selectedPaths);
    }
  }

  async function pickTaskOutputDir() {
    const selected = await open({
      directory: true,
      multiple: false,
    });
    if (typeof selected === "string") {
      setTaskDraft((current) => ({ ...current, outputDir: selected }));
    }
  }

  async function downloadModel(modelId: string) {
    setIsDownloading(true);
    setDownloadProgress(null);
    setDownloadMovingAverageSpeedBytesPerSec(0);
    downloadSpeedMovingAverageRef.current = null;
    try {
      const downloadedModel = await invoke<ModelStatus>("download_model", {
        modelId,
      });
      setModels((current) =>
        current.map((model) =>
          model.id === downloadedModel.id ? downloadedModel : model,
        ),
      );
      await refreshModels();
      setIsDownloading(false);
      toast.success(t`Model is ready`);
      return downloadedModel;
    } catch (error) {
      setIsDownloading(false);
      const message = formatInvokeError(error);
      toast.error(message);
      throw new Error(message);
    }
  }

  async function downloadSelectedModel(modelId = selectedModelId) {
    if (!modelId) return;

    try {
      await downloadModel(modelId);
    } catch {
      // Error toast is emitted by downloadModel.
    }
  }

  async function deleteModel(modelId: string) {
    const modelInQueue = tasks.some(
      (task) =>
        (task.modelId === modelId ||
          (modelId === forcedAlignerModelId &&
            shouldUseForcedAligner(task.options)) ||
          (modelId === speakerDiarizationModelId &&
            task.options.diarizeSpeakers)) &&
        (task.status === "queued" || task.status === "running"),
    );

    if (modelInQueue) {
      toast.error(t`The model is being used by a queued task`);
      return false;
    }

    if (!modelId || isDownloading || isTranscribing || deletingModelId) {
      return false;
    }

    setDeletingModelId(modelId);
    try {
      const deletedModel = await invoke<ModelStatus>("delete_model", {
        modelId,
      });
      setModels((current) =>
        current.map((model) =>
          model.id === deletedModel.id ? deletedModel : model,
        ),
      );
      await refreshModels();
      setDownloadProgress(null);
      setDownloadMovingAverageSpeedBytesPerSec(0);
      downloadSpeedMovingAverageRef.current = null;
      toast.success(t`Model deleted`);
      return true;
    } catch (error) {
      toast.error(formatInvokeError(error));
      return false;
    } finally {
      setDeletingModelId(null);
    }
  }

  async function redownloadModel(modelId: string) {
    const deleted = await deleteModel(modelId);
    if (deleted) {
      await downloadModel(modelId);
    }
  }

  async function openModelFolder(modelId: string) {
    const model = models.find((item) => item.id === modelId);
    if (!model?.installed) return;

    try {
      await revealItemInDir(model.path);
    } catch (error) {
      toast.error(formatInvokeError(error));
    }
  }

  async function confirmTaskDraft() {
    if (!canConfirmTasks || !draftModel) return;

    const forcedAligner = models.find(
      (model) => model.id === forcedAlignerModelId,
    );
    const needsForcedAligner = shouldUseForcedAligner(taskDraft.options);
    const speakerDiarizer = models.find(
      (model) => model.id === speakerDiarizationModelId,
    );
    const needsSpeakerDiarizer =
      taskDraft.options.diarizeSpeakers && !speakerDiarizer?.installed;
    const missingModels = [
      draftModel.installed ? undefined : draftModel,
      needsForcedAligner && !forcedAligner?.installed
        ? forcedAligner
        : undefined,
      needsSpeakerDiarizer ? speakerDiarizer : undefined,
    ].filter((model) => model !== undefined);
    const needsDownload =
      !draftModel.installed ||
      (needsForcedAligner && !forcedAligner?.installed) ||
      needsSpeakerDiarizer;
    setIsConfirmingTasks(true);
    setTaskModelDownloadError(null);
    if (needsDownload) {
      setTaskDownloadModelTitles(missingModels.map((model) => model.title));
      setTaskModelDownloadDialogOpen(true);
    }

    try {
      let readyModel = draftModel;

      if (needsDownload) {
        if (!readyModel.installed) {
          readyModel = await downloadModel(draftModel.id);
        }
        if (needsForcedAligner && !forcedAligner?.installed) {
          if (!forcedAligner) {
            throw new Error(
              t`Qwen3 ForcedAligner model configuration not found`,
            );
          }
          await downloadModel(forcedAligner.id);
        }
        if (needsSpeakerDiarizer) {
          if (!speakerDiarizer) {
            throw new Error(t`Speaker recognition model settings not found`);
          }
          await downloadModel(speakerDiarizer.id);
        }
      }

      const createdAt = Date.now();
      const nextTasks: TranscriptionTask[] = taskDraft.files.map(
        (audioPath, index) => ({
          id: createTaskId(),
          audioPath,
          audioDurationMs: null,
          modelId: readyModel.id,
          modelTitle: readyModel.title,
          outputDir: taskDraft.outputDir,
          options: taskDraft.options,
          status: "queued",
          progress: null,
          progressUpdatedAt: null,
          result: null,
          error: null,
          createdAt: createdAt + index,
          startedAt: null,
          completedAt: null,
        }),
      );

      setTasks((current) => [...current, ...nextTasks]);
      void probeTaskDurations(nextTasks);
      setSelectedModelId(readyModel.id);
      setOptions(taskDraft.options);
      writeStoredTranscriptionOptions(taskDraft.options);
      setOutputDir(taskDraft.outputDir);
      setTaskDraft((current) => ({ ...current, files: [] }));
      setTaskDialogOpen(false);
      setTaskModelDownloadDialogOpen(false);
      toast.success(t`Added ${nextTasks.length} transcription tasks`);
    } catch (error) {
      setTaskModelDownloadError(
        error instanceof Error ? error.message : formatInvokeError(error),
      );
      // Error toast is emitted by downloadModel.
    } finally {
      setIsConfirmingTasks(false);
    }
  }

  async function probeTaskDurations(probedTasks: TranscriptionTask[]) {
    const durations = await invoke<(number | null)[]>("probe_audio_durations", {
      paths: probedTasks.map((task) => task.audioPath),
    }).catch(() => null);
    if (!durations) return;

    const durationById = new Map(
      probedTasks.map((task, index) => [task.id, durations[index] ?? null]),
    );
    setTasks((current) =>
      current.map((task) =>
        durationById.has(task.id)
          ? { ...task, audioDurationMs: durationById.get(task.id) ?? null }
          : task,
      ),
    );
  }

  async function cancelTask(taskId: string) {
    const task = tasks.find((item) => item.id === taskId);
    if (task?.status !== "running" || cancellingTaskIdRef.current) return;

    cancellingTaskIdRef.current = taskId;
    setCancellingTaskId(taskId);

    try {
      const accepted = await invoke<boolean>("cancel_transcription", {
        taskId,
      });
      if (!accepted) {
        cancellingTaskIdRef.current = null;
        setCancellingTaskId(null);
        toast.error(t`Task has already ended and cannot be cancelled`);
      }
    } catch (error) {
      cancellingTaskIdRef.current = null;
      setCancellingTaskId(null);
      toast.error(formatInvokeError(error));
    }
  }

  function removeTask(taskId: string) {
    const task = tasks.find((item) => item.id === taskId);
    if (task?.status === "running") {
      toast.error(t`Running tasks cannot be removed`);
      return;
    }

    setTasks((current) => current.filter((item) => item.id !== taskId));
  }

  function retryTask(taskId: string) {
    setTasks((current) =>
      current.map((task) =>
        task.id === taskId && task.status !== "running"
          ? {
              ...task,
              status: "queued",
              progress: null,
              progressUpdatedAt: null,
              result: null,
              error: null,
              startedAt: null,
              completedAt: null,
            }
          : task,
      ),
    );
  }

  function clearFinishedTasks() {
    setTasks((current) =>
      current.filter(
        (task) => task.status === "queued" || task.status === "running",
      ),
    );
  }

  return {
    models,
    transcriptionModels,
    ffmpeg,
    selectedModel,
    selectedModelId,
    taskDraft,
    draftModel,
    tasks,
    finishedWork,
    transcribedFileCount,
    outputDir,
    options,
    downloadProgress,
    downloadMovingAverageSpeedBytesPerSec,
    isDownloading,
    isConfirmingTasks,
    isTaskModelDownloadDialogOpen,
    taskModelDownloadError,
    taskDownloadModelTitles,
    deletingModelId,
    cancellingTaskId,
    isTranscribing,
    isTaskDialogOpen,
    isDraggingFiles,
    runningTask,
    hasReadyModel,
    canConfirmTasks,
    setSelectedModelId,
    setTaskDraft,
    setTaskDialogOpen,
    setTaskModelDownloadDialogOpen,
    pickFilesForTasks,
    pickTaskOutputDir,
    confirmTaskDraft,
    cancelTask,
    removeTask,
    retryTask,
    clearFinishedTasks,
    downloadSelectedModel,
    deleteModel,
    redownloadModel,
    openModelFolder,
    refreshRuntime,
  };
}
