import {
  memo,
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
} from "react";
import type { Dispatch, ReactNode, SetStateAction } from "react";
import type { MessageDescriptor } from "@lingui/core";
import { msg } from "@lingui/core/macro";
import { useLingui as useLinguiRuntime } from "@lingui/react";
import { Trans, useLingui } from "@lingui/react/macro";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { toast } from "sonner";
import {
  ArchiveIcon,
  AudioWaveformIcon,
  BracesIcon,
  CaptionsIcon,
  CircleStopIcon,
  DownloadIcon,
  FileAudioIcon,
  FileTextIcon,
  FolderOpenIcon,
  PilcrowIcon,
  PlusIcon,
  RotateCcwIcon,
  Trash2Icon,
  TriangleAlertIcon,
  UsersRoundIcon,
  type LucideIcon,
} from "lucide-react";

import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  Empty,
  EmptyContent,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty";
import {
  Field,
  FieldGroup,
  FieldLabel,
  FieldLegend,
  FieldSet,
} from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import {
  Progress,
  ProgressLabel,
  ProgressValue,
} from "@/components/ui/progress";
import { ScrollArea } from "@/components/ui/scroll-area";
import { Separator } from "@/components/ui/separator";
import { Spinner } from "@/components/ui/spinner";
import {
  Sheet,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
} from "@/components/ui/sheet";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectLabel,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { Textarea } from "@/components/ui/textarea";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { TranscriptionProgressPanel } from "@/components/transcription/TranscriptionProgressPanel";
import { QualityField } from "@/components/transcription/QualityField";
import {
  MetricGrid,
  SummaryHeader,
} from "@/components/transcription/TaskSummary";
import { SupportBanner } from "@/components/transcription/SupportBanner";
import { UpdateBanner } from "@/components/transcription/UpdateBanner";
import type { Release } from "@/lib/update-check";
import { localizeLanguageGroups } from "@/lib/app-constants";
import {
  basename,
  formatBytes,
  formatDuration,
  formatInvokeError,
  formatTimestamp,
  formatTiming,
} from "@/lib/format";
import type {
  DownloadProgress,
  ModelStatus,
  OptionsState,
  SelectOption,
  TaskDraft,
  TaskStatus,
  TranscriptSegment,
  TranscriptionTask,
  TranscriptionTimings,
} from "@/types/transcription";

const statusMeta: Record<
  TaskStatus,
  {
    badge: "default" | "secondary" | "destructive" | "outline";
  }
> = {
  queued: { badge: "outline" },
  running: { badge: "default" },
  completed: { badge: "secondary" },
  failed: { badge: "destructive" },
  cancelled: { badge: "secondary" },
};

const statusMessages: Record<TaskStatus, MessageDescriptor> = {
  queued: msg`Queued`,
  running: msg`Transcribing`,
  completed: msg`Complete`,
  failed: msg`Failed`,
  cancelled: msg`Cancelled`,
};

type Translate = ReturnType<typeof useLingui>["t"];
type RuntimeTranslate = ReturnType<typeof useLinguiRuntime>["_"];

function statusLabel(status: TaskStatus, translate: RuntimeTranslate) {
  return translate(statusMessages[status]);
}

function taskPercent(task: TranscriptionTask) {
  if (task.status === "completed") return 100;
  if (task.status === "queued") return 0;
  return Math.max(0, Math.min(100, task.progress?.percent ?? 0));
}

function taskEtaLabel(task: TranscriptionTask, now: number) {
  if (task.status !== "running") return "";
  if (task.progress?.etaMs == null || task.progressUpdatedAt == null) {
    return "ETA --";
  }

  const elapsedSinceProgress = Math.max(0, now - task.progressUpdatedAt);
  const etaMs = Math.max(0, task.progress.etaMs - elapsedSinceProgress);

  return `ETA ${formatDuration(etaMs)}`;
}

function taskLanguageLabel(
  task: TranscriptionTask,
  t: Translate,
  localizedLanguageItems: SelectOption[],
) {
  if (task.options.language === "auto") return t`Auto-detect`;

  return (
    localizedLanguageItems.find((item) => item.value === task.options.language)
      ?.label ?? t`Auto-detect`
  );
}

function formatSpeedFactor(
  audioDurationMs: number | null | undefined,
  processingMs: number,
) {
  if (!audioDurationMs || !(processingMs > 0)) return null;
  const factor = audioDurationMs / processingMs;
  return `${factor.toFixed(factor < 10 ? 1 : 0)}x`;
}

const detailTabsListClass = "w-full justify-start border-b";
const detailTabClass = "flex-none px-2.5";

function SegmentTable({
  segments,
  durationMs,
}: {
  segments: TranscriptSegment[];
  durationMs?: number | null;
}) {
  const hasSpeakers = segments.some((segment) => segment.speaker);
  const longestMs = Math.max(
    durationMs ?? 0,
    segments[segments.length - 1]?.startMs ?? 0,
  );
  const timestampPlaceholder = formatTimestamp(longestMs).replace(/\d/g, "0");

  return (
    <Table>
      <TableBody>
        {segments.map((segment, index) => (
          <TableRow key={`${segment.startMs}-${index}`}>
            <TableCell className="w-0 align-top whitespace-nowrap text-muted-foreground tabular-nums">
              <span className="grid">
                <span className="invisible col-start-1 row-start-1" aria-hidden>
                  {timestampPlaceholder}
                </span>
                <span className="col-start-1 row-start-1">
                  {formatTimestamp(segment.startMs)}
                </span>
              </span>
            </TableCell>
            {hasSpeakers ? (
              <TableCell className="w-0 align-top whitespace-nowrap text-muted-foreground">
                {segment.speaker ? (
                  <Trans>Speaker {segment.speaker}</Trans>
                ) : null}
              </TableCell>
            ) : null}
            <TableCell className="align-top leading-relaxed break-words whitespace-pre-wrap">
              {segment.text}
            </TableCell>
          </TableRow>
        ))}
      </TableBody>
    </Table>
  );
}

function OutputFiles({ paths }: { paths: [string, string][] }) {
  if (paths.length === 0) return null;

  return (
    <div className="flex min-w-0 items-center gap-1.5">
      <span className="mr-1 text-xs text-muted-foreground">
        <Trans>Output files</Trans>
      </span>
      {paths.map(([format, path]) => (
        <Button
          key={format}
          size="xs"
          variant="outline"
          title={path}
          onClick={() => {
            revealItemInDir(path).catch((error: unknown) =>
              toast.error(formatInvokeError(error)),
            );
          }}
        >
          <FolderOpenIcon data-icon="inline-start" />
          {format}
        </Button>
      ))}
    </div>
  );
}

function timingRows(
  timings: TranscriptionTimings,
  translate: RuntimeTranslate,
) {
  return [
    [
      translate(msg`Total time`),
      formatTiming(timings.totalMs),
      translate(msg`ASR`),
      formatTiming(timings.asrMs),
    ],
    [
      translate(msg`Decode`),
      formatTiming(timings.asrDecodeMs),
      translate(msg`Encoder`),
      formatTiming(timings.asrEncoderMs),
    ],
    [
      translate(msg`VAD`),
      formatTiming(timings.vadMs),
      translate(msg`Alignment`),
      formatTiming(timings.alignmentMs),
    ],
    [
      translate(msg`Audio preparation`),
      formatTiming(timings.audioPrepareMs),
      translate(msg`Finalization`),
      formatTiming(timings.finalizeMs),
    ],
    [
      translate(msg`Mel features`),
      formatTiming(timings.asrMelMs),
      translate(msg`Prompt`),
      formatTiming(timings.asrPromptMs),
    ],
    [
      translate(msg`Prefill`),
      formatTiming(timings.asrPrefillMs),
      translate(msg`Post-processing`),
      formatTiming(timings.asrPostprocessMs),
    ],
    [
      translate(msg`ASR chunks`),
      String(timings.asrChunkCount),
      translate(msg`Generated tokens`),
      String(timings.asrGeneratedTokens),
    ],
    ...(timings.diarizationMs
      ? ([
          [
            translate(msg`Speaker recognition`),
            formatTiming(timings.diarizationMs),
            "",
            "",
          ],
        ] as const)
      : []),
  ] as const;
}

const TaskTableRow = memo(function TaskTableRow({
  task,
  isSelected,
  etaTick,
  isCancelling,
  t,
  translate,
  localizedLanguageItems,
  onSelect,
  onRetry,
  onCancel,
  onRemove,
}: {
  task: TranscriptionTask;
  isSelected: boolean;
  etaTick: number | null;
  isCancelling: boolean;
  t: Translate;
  translate: RuntimeTranslate;
  localizedLanguageItems: SelectOption[];
  onSelect: (taskId: string) => void;
  onRetry: (taskId: string) => void;
  onCancel: (taskId: string) => void;
  onRemove: (taskId: string) => void;
}) {
  const meta = statusMeta[task.status];
  const percent = taskPercent(task);

  return (
    <TableRow
      className="cursor-pointer data-[selected=true]:bg-primary/5"
      data-selected={isSelected}
      onClick={() => onSelect(task.id)}
    >
      <TableCell className="w-[42%] max-w-0 max-[720px]:min-w-[180px]">
        <div className="min-w-0">
          <div className="truncate font-medium">{basename(task.audioPath)}</div>
          <div className="truncate text-xs text-muted-foreground">
            {task.outputDir || <Trans>Source folder</Trans>}
          </div>
        </div>
      </TableCell>
      <TableCell>
        <Badge variant={meta.badge}>
          {statusLabel(task.status, translate)}
        </Badge>
      </TableCell>
      <TableCell className="min-w-[170px]">
        <div className="flex min-w-0 flex-col gap-1.5">
          <Progress
            value={percent}
            aria-label={t`${basename(task.audioPath)} progress`}
          />
          <div className="flex min-w-0 items-center justify-between gap-2.5 text-xs/none text-muted-foreground tabular-nums">
            <span>{percent.toFixed(0)}%</span>
            <span>{taskEtaLabel(task, etaTick ?? 0)}</span>
          </div>
        </div>
      </TableCell>
      <TableCell className="max-w-[180px] max-[720px]:min-w-[180px]">
        <div className="truncate">{task.modelTitle}</div>
        <div className="truncate text-xs text-muted-foreground">
          {taskLanguageLabel(task, t, localizedLanguageItems)}
        </div>
      </TableCell>
      <TableCell className="text-right">
        <div className="flex items-center justify-end gap-2">
          {task.status === "failed" ? (
            <Button
              variant="ghost"
              size="icon-sm"
              onClick={(event) => {
                event.stopPropagation();
                onRetry(task.id);
              }}
            >
              <RotateCcwIcon data-icon="inline-start" />
              <span className="sr-only">{t`Retry ${basename(task.audioPath)}`}</span>
            </Button>
          ) : null}
          {task.status === "running" ? (
            <Button
              variant="ghost"
              size="icon-sm"
              disabled={isCancelling}
              onClick={(event) => {
                event.stopPropagation();
                onCancel(task.id);
              }}
            >
              {isCancelling ? (
                <Spinner />
              ) : (
                <CircleStopIcon data-icon="inline-start" />
              )}
              <span className="sr-only">
                {isCancelling
                  ? t`Cancelling ${basename(task.audioPath)}`
                  : t`Cancel ${basename(task.audioPath)}`}
              </span>
            </Button>
          ) : (
            <Button
              variant="ghost"
              size="icon-sm"
              onClick={(event) => {
                event.stopPropagation();
                onRemove(task.id);
              }}
            >
              <Trash2Icon data-icon="inline-start" />
              <span className="sr-only">{t`Remove ${basename(task.audioPath)}`}</span>
            </Button>
          )}
        </div>
      </TableCell>
    </TableRow>
  );
});

export function TaskManagerPanel({
  tasks,
  transcribedFileCount,
  availableRelease,
  onDismissRelease,
  models,
  taskDraft,
  downloadModelTitles,
  canConfirmTasks,
  isConfirmingTasks,
  isDownloading,
  isTaskDialogOpen,
  isModelDownloadDialogOpen,
  modelDownloadError,
  downloadProgress,
  downloadMovingAverageSpeedBytesPerSec,
  isDraggingFiles,
  onPickFiles,
  onPickOutputDir,
  onTaskDraftChange,
  onTaskDialogOpenChange,
  onModelDownloadDialogOpenChange,
  onConfirmTaskDraft,
  onCancelTask,
  onRemoveTask,
  onRetryTask,
  cancellingTaskId,
}: {
  tasks: TranscriptionTask[];
  transcribedFileCount: number;
  availableRelease: Release | null;
  onDismissRelease: () => void;
  models: ModelStatus[];
  taskDraft: TaskDraft;
  downloadModelTitles: string[];
  canConfirmTasks: boolean;
  isConfirmingTasks: boolean;
  isDownloading: boolean;
  isTaskDialogOpen: boolean;
  isModelDownloadDialogOpen: boolean;
  modelDownloadError: string | null;
  downloadProgress: DownloadProgress | null;
  downloadMovingAverageSpeedBytesPerSec: number;
  isDraggingFiles: boolean;
  onPickFiles: () => void;
  onPickOutputDir: () => void;
  onTaskDraftChange: Dispatch<SetStateAction<TaskDraft>>;
  onTaskDialogOpenChange: (open: boolean) => void;
  onModelDownloadDialogOpenChange: (open: boolean) => void;
  onConfirmTaskDraft: () => void;
  onCancelTask: (taskId: string) => void;
  onRemoveTask: (taskId: string) => void;
  onRetryTask: (taskId: string) => void;
  cancellingTaskId: string | null;
}) {
  const { t, i18n } = useLingui();
  const { _ } = useLinguiRuntime();
  const downloadModelNames = new Intl.ListFormat(i18n.locale, {
    type: "conjunction",
  }).format(downloadModelTitles);
  const setDraftOption = <K extends keyof OptionsState>(
    key: K,
    value: OptionsState[K],
  ) =>
    onTaskDraftChange((current) => ({
      ...current,
      options: { ...current.options, [key]: value },
    }));
  const [selectedTaskId, setSelectedTaskId] = useState<string | null>(null);
  const [isSupportBannerDismissed, setIsSupportBannerDismissed] =
    useState(false);
  const [etaTick, setEtaTick] = useState(() => Date.now());
  const onCancelTaskRef = useRef(onCancelTask);
  const onRemoveTaskRef = useRef(onRemoveTask);
  const onRetryTaskRef = useRef(onRetryTask);
  onCancelTaskRef.current = onCancelTask;
  onRemoveTaskRef.current = onRemoveTask;
  onRetryTaskRef.current = onRetryTask;
  const selectTask = useCallback((taskId: string) => {
    setSelectedTaskId(taskId);
  }, []);
  const cancelTask = useCallback((taskId: string) => {
    onCancelTaskRef.current(taskId);
  }, []);
  const removeTask = useCallback((taskId: string) => {
    onRemoveTaskRef.current(taskId);
  }, []);
  const retryTask = useCallback((taskId: string) => {
    onRetryTaskRef.current(taskId);
  }, []);
  const selectedTask = tasks.find((task) => task.id === selectedTaskId) ?? null;
  const hasRunningTasks = tasks.some((task) => task.status === "running");
  const shouldShowSupportBanner =
    transcribedFileCount > 10 && !isSupportBannerDismissed;
  const localizedLanguageGroups = useMemo(() => localizeLanguageGroups(_), [_]);
  const localizedLanguageItems = useMemo(
    () => localizedLanguageGroups.flatMap((group) => group.items),
    [localizedLanguageGroups],
  );
  const selectedLanguage =
    localizedLanguageItems.find(
      (item) => item.value === taskDraft.options.language,
    ) ?? localizedLanguageItems[0];
  const taskModelDownloadProgress = downloadProgress;
  const taskModelDownloadPercent = Math.max(
    0,
    Math.min(100, taskModelDownloadProgress?.percent ?? 0),
  );
  const taskModelDownloadSpeed = taskModelDownloadProgress
    ? `${formatBytes(downloadMovingAverageSpeedBytesPerSec)}/s`
    : t`Waiting`;

  useEffect(() => {
    if (!hasRunningTasks) return;

    setEtaTick(Date.now());
    const timer = window.setInterval(() => {
      setEtaTick(Date.now());
    }, 1000);

    return () => window.clearInterval(timer);
  }, [hasRunningTasks]);

  useEffect(() => {
    if (!selectedTaskId || tasks.some((task) => task.id === selectedTaskId)) {
      return;
    }

    setSelectedTaskId(tasks[0]?.id ?? null);
  }, [selectedTaskId, tasks]);

  return (
    <>
      <div className="flex h-full min-h-0 flex-col gap-3">
        <section
          className="flex min-h-0 flex-1 flex-col gap-3"
          aria-label={t`Transcription tasks`}
        >
          <div className="flex min-h-0 flex-1 flex-col gap-3">
            <ScrollArea className="relative min-h-0 flex-1">
              {tasks.length > 0 ? (
                <Table className="[&_td:first-child]:pl-4 [&_td:last-child]:pr-4 [&_th:first-child]:pl-4 [&_th:last-child]:pr-4">
                  <TableHeader>
                    <TableRow>
                      <TableHead>
                        <Trans>File</Trans>
                      </TableHead>
                      <TableHead>
                        <Trans>Status</Trans>
                      </TableHead>
                      <TableHead>
                        <Trans>Progress</Trans>
                      </TableHead>
                      <TableHead>
                        <Trans>Settings</Trans>
                      </TableHead>
                      <TableHead className="text-right">
                        <Trans>Actions</Trans>
                      </TableHead>
                    </TableRow>
                  </TableHeader>
                  <TableBody>
                    {tasks.map((task) => (
                      <TaskTableRow
                        key={task.id}
                        task={task}
                        isSelected={selectedTask?.id === task.id}
                        etaTick={task.status === "running" ? etaTick : null}
                        isCancelling={cancellingTaskId === task.id}
                        t={t}
                        translate={_}
                        localizedLanguageItems={localizedLanguageItems}
                        onSelect={selectTask}
                        onRetry={retryTask}
                        onCancel={cancelTask}
                        onRemove={removeTask}
                      />
                    ))}
                  </TableBody>
                </Table>
              ) : (
                <Empty className="h-full min-h-[360px] justify-between gap-6 px-6 pb-6">
                  <div className="flex min-h-0 flex-1 flex-col items-center justify-center gap-4">
                    <EmptyHeader>
                      <EmptyMedia variant="icon" className="size-14 rounded-xl">
                        <ArchiveIcon className="size-8" />
                      </EmptyMedia>
                      <EmptyTitle className="text-2xl leading-tight font-semibold">
                        <Trans>No tasks yet</Trans>
                      </EmptyTitle>
                      <EmptyDescription>
                        <Trans>
                          Drop files or folders here to create a task
                        </Trans>
                      </EmptyDescription>
                    </EmptyHeader>
                    <EmptyContent>
                      <Button
                        variant={isDraggingFiles ? "default" : "outline"}
                        onClick={onPickFiles}
                      >
                        <FileAudioIcon data-icon="inline-start" />
                        {isDraggingFiles ? (
                          <Trans>Release to add tasks</Trans>
                        ) : (
                          <Trans>Choose files</Trans>
                        )}
                      </Button>
                    </EmptyContent>
                  </div>
                  {availableRelease || shouldShowSupportBanner ? (
                    <div className="flex w-full max-w-md flex-col gap-2">
                      {availableRelease ? (
                        <UpdateBanner
                          release={availableRelease}
                          onDismiss={onDismissRelease}
                        />
                      ) : null}
                      {shouldShowSupportBanner ? (
                        <SupportBanner
                          onDismiss={() => setIsSupportBannerDismissed(true)}
                        />
                      ) : null}
                    </div>
                  ) : null}
                </Empty>
              )}
            </ScrollArea>
          </div>
        </section>
      </div>

      <Sheet
        open={Boolean(selectedTask)}
        onOpenChange={(open) => {
          if (!open) setSelectedTaskId(null);
        }}
      >
        <SheetContent
          side="right"
          className="gap-0 data-[side=right]:w-[min(720px,100vw)] data-[side=right]:sm:max-w-[min(720px,100vw)]"
        >
          <SheetHeader className="pr-12">
            <div className="flex items-center gap-2">
              <SheetTitle>
                <Trans>Task details</Trans>
              </SheetTitle>
              {selectedTask ? (
                <Badge variant={statusMeta[selectedTask.status].badge}>
                  {statusLabel(selectedTask.status, _)}
                </Badge>
              ) : null}
            </div>
            <SheetDescription
              className="truncate"
              title={
                selectedTask ? basename(selectedTask.audioPath) : undefined
              }
            >
              {selectedTask ? (
                basename(selectedTask.audioPath)
              ) : (
                <Trans>No task selected</Trans>
              )}
            </SheetDescription>
          </SheetHeader>
          <Separator />
          <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-hidden p-3.5 px-4 pb-4">
            {selectedTask ? (
              <TaskDetail
                now={etaTick}
                task={selectedTask}
                localizedLanguageItems={localizedLanguageItems}
              />
            ) : null}
          </div>
        </SheetContent>
      </Sheet>

      <Dialog
        open={isTaskDialogOpen}
        disablePointerDismissal
        onOpenChange={(open, { reason, cancel }) => {
          if (reason === "escape-key") {
            cancel();
            return;
          }
          onTaskDialogOpenChange(open);
        }}
      >
        <DialogContent className="w-[min(920px,calc(100vw-2rem))] !max-w-[min(920px,calc(100vw-2rem))]">
          <DialogHeader>
            <DialogTitle>
              <Trans>Add transcription task</Trans>
            </DialogTitle>
          </DialogHeader>

          <div className="flex max-h-[min(640px,calc(100vh-220px))] min-h-0 scroll-fade flex-col gap-6 overflow-x-hidden overflow-y-auto p-1">
            <TaskDraftSection
              id="task-draft-files"
              title={<Trans>File</Trans>}
              description={
                <Trans>{taskDraft.files.length} files selected</Trans>
              }
            >
              <ScrollArea
                className="max-h-32 max-w-full min-w-0 rounded-lg border"
                viewportClassName="max-h-32 overflow-x-hidden"
              >
                {isTaskDialogOpen
                  ? taskDraft.files.map((file) => (
                      <div
                        key={file}
                        className="flex w-full max-w-full min-w-0 items-center gap-2 overflow-hidden border-b px-3 py-2 text-sm last:border-b-0"
                      >
                        <FileAudioIcon className="shrink-0 text-muted-foreground" />
                        <span className="truncate">{basename(file)}</span>
                      </div>
                    ))
                  : null}
              </ScrollArea>
            </TaskDraftSection>

            <Separator />

            <div className="grid min-w-0 grid-cols-1 gap-y-6 md:grid-cols-2 md:divide-x md:[&>*]:px-6 md:[&>*:first-child]:pl-0 md:[&>*:last-child]:pr-0">
              <TaskDraftSection
                id="task-draft-recognition"
                title={<Trans>Recognition</Trans>}
              >
                <FieldGroup className="min-w-0">
                  <QualityField
                    models={models}
                    modelId={taskDraft.modelId}
                    precision={taskDraft.options.asrPrecision}
                    onTaskDraftChange={onTaskDraftChange}
                  />

                  <Field>
                    <FieldLabel>
                      <Trans>Transcription language</Trans>
                    </FieldLabel>
                    <Select
                      items={localizedLanguageItems}
                      value={taskDraft.options.language}
                      onValueChange={(value) =>
                        setDraftOption("language", String(value))
                      }
                    >
                      <SelectTrigger
                        className="w-full"
                        aria-label={t`Transcription language`}
                      >
                        <SelectValue>{selectedLanguage.label}</SelectValue>
                      </SelectTrigger>
                      <SelectContent alignItemWithTrigger={false}>
                        {localizedLanguageGroups.map((group) => (
                          <SelectGroup key={group.id}>
                            <SelectLabel>{group.label}</SelectLabel>
                            {group.items.map((item) => (
                              <SelectItem key={item.value} value={item.value}>
                                {item.label}
                              </SelectItem>
                            ))}
                          </SelectGroup>
                        ))}
                      </SelectContent>
                    </Select>
                  </Field>

                  <Field>
                    <FieldLabel htmlFor="task-context">
                      <Trans>Recognition prompt</Trans>
                    </FieldLabel>
                    <Textarea
                      id="task-context"
                      className="min-h-20 resize-y"
                      value={taskDraft.options.context}
                      placeholder={t`Names or terms, e.g. AI, LLM, Taiwan`}
                      onChange={(event) =>
                        setDraftOption("context", event.target.value)
                      }
                    />
                  </Field>

                  <OptionList>
                    <OptionRow
                      icon={AudioWaveformIcon}
                      title={
                        <Trans>Automatically skip non-speech segments</Trans>
                      }
                      description={
                        <Trans>Skips silence and music; may miss a line</Trans>
                      }
                      checked={taskDraft.options.autoSkipNonSpeech}
                      onCheckedChange={(checked) =>
                        setDraftOption("autoSkipNonSpeech", checked)
                      }
                    />
                    <OptionRow
                      icon={UsersRoundIcon}
                      title={<Trans>Recognize speakers</Trans>}
                      description={
                        <Trans>Labels who is talking, up to 8 people</Trans>
                      }
                      checked={taskDraft.options.diarizeSpeakers}
                      onCheckedChange={(checked) =>
                        setDraftOption("diarizeSpeakers", checked)
                      }
                    />
                  </OptionList>
                </FieldGroup>
              </TaskDraftSection>

              <TaskDraftSection
                id="task-draft-output"
                title={<Trans>Output</Trans>}
              >
                <FieldGroup className="min-w-0">
                  <FieldSet>
                    <FieldLegend variant="label">
                      <Trans>Output formats</Trans>
                    </FieldLegend>
                    <div className="grid grid-cols-3 gap-2">
                      <FormatTile
                        icon={FileTextIcon}
                        name="TXT"
                        caption={<Trans>Plain text</Trans>}
                        checked={taskDraft.options.writeTxt}
                        onCheckedChange={(checked) =>
                          setDraftOption("writeTxt", checked)
                        }
                      />
                      <FormatTile
                        icon={CaptionsIcon}
                        name="SRT"
                        caption={<Trans>Subtitles</Trans>}
                        checked={taskDraft.options.writeSrt}
                        onCheckedChange={(checked) =>
                          setDraftOption("writeSrt", checked)
                        }
                      />
                      <FormatTile
                        icon={BracesIcon}
                        name="JSON"
                        caption={<Trans>Timestamps</Trans>}
                        checked={taskDraft.options.writeJson}
                        onCheckedChange={(checked) =>
                          setDraftOption("writeJson", checked)
                        }
                      />
                    </div>
                  </FieldSet>

                  <OptionList>
                    <OptionRow
                      icon={PilcrowIcon}
                      title={<Trans>Segment by punctuation</Trans>}
                      description={
                        <Trans>Breaks subtitles at periods and commas</Trans>
                      }
                      checked={taskDraft.options.segmentByPunctuation}
                      onCheckedChange={(checked) =>
                        setDraftOption("segmentByPunctuation", checked)
                      }
                    />
                  </OptionList>

                  <Field>
                    <div className="flex items-center justify-between gap-3">
                      <FieldLabel htmlFor="task-output-dir">
                        <Trans>Output folder</Trans>
                      </FieldLabel>
                      {taskDraft.outputDir ? (
                        <Button
                          variant="ghost"
                          size="sm"
                          type="button"
                          onClick={() =>
                            onTaskDraftChange((current) => ({
                              ...current,
                              outputDir: "",
                            }))
                          }
                        >
                          <RotateCcwIcon data-icon="inline-start" />
                          <Trans>Reset</Trans>
                        </Button>
                      ) : null}
                    </div>
                    <div className="flex gap-2">
                      <Input
                        id="task-output-dir"
                        readOnly
                        value={taskDraft.outputDir}
                        placeholder={t`Default to the source file folder`}
                      />
                      <Button variant="outline" onClick={onPickOutputDir}>
                        <FolderOpenIcon data-icon="inline-start" />
                        <Trans>Select</Trans>
                      </Button>
                    </div>
                  </Field>
                </FieldGroup>
              </TaskDraftSection>
            </div>
          </div>

          <DialogFooter>
            <Button
              variant="outline"
              onClick={() => onTaskDialogOpenChange(false)}
            >
              <Trans>Cancel</Trans>
            </Button>
            <Button disabled={!canConfirmTasks} onClick={onConfirmTaskDraft}>
              {isConfirmingTasks ? (
                <Spinner data-icon="inline-start" />
              ) : (
                <PlusIcon data-icon="inline-start" />
              )}
              {isConfirmingTasks ? (
                <Trans>Adding</Trans>
              ) : (
                <Trans>Add task</Trans>
              )}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog
        open={isModelDownloadDialogOpen}
        onOpenChange={(open) => {
          if (isConfirmingTasks || isDownloading) return;
          onModelDownloadDialogOpenChange(open);
        }}
        disablePointerDismissal={isConfirmingTasks || isDownloading}
      >
        <DialogContent
          className="w-[min(460px,calc(100vw-2rem))] max-w-[min(460px,calc(100vw-2rem))]"
          showCloseButton={!isConfirmingTasks && !isDownloading}
        >
          <DialogHeader>
            <DialogTitle>
              <Trans>Download model</Trans>
            </DialogTitle>
            <DialogDescription>
              {downloadModelTitles.length > 0 ? (
                <Trans>
                  Adding a task requires downloading {downloadModelNames} first;
                  it will be queued automatically when finished.
                </Trans>
              ) : (
                <Trans>
                  Adding a task requires downloading a model first; it will be
                  queued automatically when finished.
                </Trans>
              )}
            </DialogDescription>
          </DialogHeader>

          {modelDownloadError ? (
            <Alert variant="destructive">
              <TriangleAlertIcon />
              <AlertTitle>
                <Trans>Model download failed</Trans>
              </AlertTitle>
              <AlertDescription>{modelDownloadError}</AlertDescription>
            </Alert>
          ) : (
            <div className="flex min-w-0 flex-col gap-3.5 py-1">
              <Progress
                aria-label={t`Overall model download progress`}
                className="gap-3"
                value={taskModelDownloadPercent}
              >
                <ProgressLabel className="min-w-0 flex-1 truncate font-normal text-muted-foreground">
                  <Trans>Download speed {taskModelDownloadSpeed}</Trans>
                </ProgressLabel>
                <ProgressValue className="shrink-0 text-base font-medium text-foreground">
                  {() => `${taskModelDownloadPercent.toFixed(0)}%`}
                </ProgressValue>
              </Progress>
            </div>
          )}

          <DialogFooter>
            <Button
              variant="outline"
              disabled={isConfirmingTasks || isDownloading}
              onClick={() => onModelDownloadDialogOpenChange(false)}
            >
              <Trans>Back to task settings</Trans>
            </Button>
            <Button
              disabled={
                isConfirmingTasks ||
                isDownloading ||
                !modelDownloadError ||
                !canConfirmTasks
              }
              onClick={onConfirmTaskDraft}
            >
              {isConfirmingTasks || isDownloading ? (
                <Spinner data-icon="inline-start" />
              ) : (
                <DownloadIcon data-icon="inline-start" />
              )}
              {modelDownloadError ? (
                <Trans>Download again and add to queue</Trans>
              ) : (
                <Trans>Downloading</Trans>
              )}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </>
  );
}

function TaskDraftSection({
  id,
  title,
  description,
  children,
}: {
  id: string;
  title: ReactNode;
  description?: ReactNode;
  children: ReactNode;
}) {
  return (
    <section className="flex min-w-0 flex-col gap-4" aria-labelledby={id}>
      <div className="flex min-w-0 flex-col gap-0.5">
        <h3 id={id} className="font-sans text-base font-semibold">
          {title}
        </h3>
        {description ? (
          <p className="text-sm text-muted-foreground">{description}</p>
        ) : null}
      </div>
      {children}
    </section>
  );
}

function OptionList({ children }: { children: ReactNode }) {
  return (
    <div className="flex min-w-0 flex-col divide-y rounded-xl border bg-card">
      {children}
    </div>
  );
}

function OptionRow({
  icon: Icon,
  title,
  description,
  checked,
  onCheckedChange,
}: {
  icon: LucideIcon;
  title: ReactNode;
  description: ReactNode;
  checked: boolean;
  onCheckedChange: (checked: boolean) => void;
}) {
  const id = useId();
  return (
    <div className="flex min-w-0 items-center gap-3 px-3 py-2.5">
      <span className="flex size-8 shrink-0 items-center justify-center rounded-lg bg-muted text-foreground">
        <Icon className="size-4" />
      </span>
      <div className="flex min-w-0 flex-1 flex-col">
        <span id={`${id}-label`} className="text-sm font-medium">
          {title}
        </span>
        <span
          id={`${id}-description`}
          className="text-xs text-muted-foreground"
        >
          {description}
        </span>
      </div>
      <Switch
        aria-labelledby={`${id}-label`}
        aria-describedby={`${id}-description`}
        checked={checked}
        onCheckedChange={onCheckedChange}
      />
    </div>
  );
}

function FormatTile({
  icon: Icon,
  name,
  caption,
  checked,
  onCheckedChange,
}: {
  icon: LucideIcon;
  name: string;
  caption: ReactNode;
  checked: boolean;
  onCheckedChange: (checked: boolean) => void;
}) {
  const id = useId();
  return (
    <label
      htmlFor={id}
      className="flex min-w-0 cursor-pointer flex-col gap-3 rounded-xl border bg-card p-3 transition-colors hover:bg-muted has-data-checked:border-primary has-data-checked:bg-muted"
    >
      <div className="flex items-start justify-between gap-2">
        <Icon className="size-5" />
        <Checkbox
          id={id}
          checked={checked}
          onCheckedChange={(next) => onCheckedChange(next === true)}
        />
      </div>
      <div className="flex min-w-0 flex-col">
        <span className="text-sm font-medium">{name}</span>
        <span className="truncate text-xs text-muted-foreground">
          {caption}
        </span>
      </div>
    </label>
  );
}

function TaskDetail({
  now,
  task,
  localizedLanguageItems,
}: {
  now: number;
  task: TranscriptionTask;
  localizedLanguageItems: SelectOption[];
}) {
  const { t } = useLingui();
  const { _ } = useLinguiRuntime();
  const progress = task.progress;
  const result = task.result;
  const partialSegments = progress?.partialSegments ?? [];
  const liveTranscriptViewportRef = useRef<HTMLDivElement>(null);
  const latestPartialSegment =
    partialSegments.length > 0
      ? partialSegments[partialSegments.length - 1]
      : null;
  const latestPartialSegmentFingerprint = latestPartialSegment
    ? `${latestPartialSegment.startMs}-${latestPartialSegment.text}-${latestPartialSegment.endMs}`
    : "";

  useEffect(() => {
    if (partialSegments.length === 0) return;
    const viewport = liveTranscriptViewportRef.current;
    if (!viewport) return;

    const animationFrameId = requestAnimationFrame(() => {
      viewport.scrollTop = viewport.scrollHeight;
    });

    return () => window.cancelAnimationFrame(animationFrameId);
  }, [partialSegments.length, latestPartialSegmentFingerprint]);

  if (task.status === "failed") {
    return (
      <Alert variant="destructive">
        <TriangleAlertIcon />
        <AlertTitle>
          <Trans>Transcription failed</Trans>
        </AlertTitle>
        <AlertDescription>
          {task.error ?? <Trans>Unknown error</Trans>}
        </AlertDescription>
      </Alert>
    );
  }

  if (task.status === "cancelled") {
    return (
      <Alert>
        <CircleStopIcon />
        <AlertTitle>
          <Trans>Transcription cancelled</Trans>
        </AlertTitle>
        <AlertDescription>
          <Trans>
            This task was stopped without producing a new transcription result.
          </Trans>
        </AlertDescription>
      </Alert>
    );
  }

  if (task.status === "queued") {
    return (
      <Empty>
        <EmptyHeader>
          <EmptyMedia variant="icon">
            <ArchiveIcon />
          </EmptyMedia>
          <EmptyTitle>
            <Trans>Waiting to process</Trans>
          </EmptyTitle>
          <EmptyDescription>
            {task.modelTitle} ·{" "}
            {taskLanguageLabel(task, t, localizedLanguageItems)}
          </EmptyDescription>
        </EmptyHeader>
      </Empty>
    );
  }

  if (task.status === "running") {
    return (
      <div className="flex min-h-0 w-full min-w-0 flex-1 flex-col gap-3">
        <TranscriptionProgressPanel
          now={now}
          progress={progress}
          progressUpdatedAt={task.progressUpdatedAt}
          audioDurationMs={task.audioDurationMs}
          segmentCount={partialSegments.length}
        />
        <Tabs key="live" value="live" className="flex min-h-0 flex-1 flex-col">
          <TabsList className={detailTabsListClass} variant="line">
            <TabsTrigger className={detailTabClass} value="live">
              <Trans>Live transcript</Trans>
            </TabsTrigger>
          </TabsList>
          <TabsContent value="live" className="flex min-h-0 flex-1 flex-col">
            {partialSegments.length > 0 ? (
              <ScrollArea
                className="min-h-0 flex-1 overflow-auto scroll-auto"
                viewportClassName="overflow-x-hidden"
                viewportRef={liveTranscriptViewportRef}
              >
                <SegmentTable
                  segments={partialSegments}
                  durationMs={task.audioDurationMs}
                />
              </ScrollArea>
            ) : (
              <div className="grid min-h-36 place-items-center text-sm text-muted-foreground">
                <Trans>
                  The transcript appears here after speech is detected.
                </Trans>
              </div>
            )}
          </TabsContent>
        </Tabs>
      </div>
    );
  }

  if (!result) return null;

  const resultTimingRows = timingRows(result.timings, _);
  const speedFactor = formatSpeedFactor(
    task.audioDurationMs,
    result.durationMs,
  );
  const detectedLanguage = result.detectedLanguage
    ? (localizedLanguageItems.find(
        (item) => item.value === result.detectedLanguage,
      )?.label ?? result.detectedLanguage)
    : t`Unavailable`;
  const languageSource =
    result.languageSource === "specified"
      ? t`Specified language`
      : result.languageSource === "detected"
        ? t`Model detected`
        : t`Unknown source`;
  const alignmentStatus =
    result.alignmentStatus === "forced"
      ? t`Forced alignment`
      : result.alignmentStatus === "partial"
        ? t`Partial alignment`
        : t`Estimated timing`;
  const alignmentCoverage =
    typeof result.alignmentCoverage === "number"
      ? Math.max(0, Math.min(1, result.alignmentCoverage))
      : 0;
  const outputPaths = [
    ["TXT", result.txtPath],
    ["SRT", result.srtPath],
    ["JSON", result.jsonPath],
  ].filter(([, path]) => path) as [string, string][];

  return (
    <div className="flex min-h-0 w-full min-w-0 flex-1 flex-col gap-3">
      <section
        className="flex w-full min-w-0 flex-col gap-3"
        aria-label={t`Transcription summary`}
      >
        <SummaryHeader
          eyebrow={<Trans>Transcription complete</Trans>}
          title={`${detectedLanguage} · ${languageSource}`}
          value={speedFactor ?? formatDuration(result.durationMs)}
          caption={
            speedFactor ? (
              <Trans>Realtime speed</Trans>
            ) : (
              <Trans>Processing time</Trans>
            )
          }
        />
        <MetricGrid
          metrics={[
            {
              label: <Trans>Processing time</Trans>,
              value: formatDuration(result.durationMs),
            },
            {
              label: <Trans>Audio length</Trans>,
              value: task.audioDurationMs
                ? formatTimestamp(task.audioDurationMs)
                : "--",
            },
            {
              label: <Trans>Timing alignment</Trans>,
              value: `${alignmentStatus} · ${(alignmentCoverage * 100).toFixed(0)}%`,
            },
            {
              label: <Trans>Segments</Trans>,
              value: String(result.segments.length),
            },
          ]}
        />
        <OutputFiles paths={outputPaths} />
      </section>

      <Tabs
        key="result"
        defaultValue="transcript"
        className="flex min-h-0 flex-1 flex-col"
      >
        <TabsList className={detailTabsListClass} variant="line">
          <TabsTrigger className={detailTabClass} value="transcript">
            <Trans>Transcript</Trans>
          </TabsTrigger>
          <TabsTrigger className={detailTabClass} value="subtitles">
            <Trans>Subtitles</Trans>
          </TabsTrigger>
          <TabsTrigger className={detailTabClass} value="stats">
            <Trans>Statistics</Trans>
          </TabsTrigger>
        </TabsList>

        <TabsContent
          value="transcript"
          className="flex min-h-0 flex-1 flex-col"
        >
          <ScrollArea className="min-h-0 flex-1">
            <div className="p-0.5 pr-2 text-sm leading-7 break-words whitespace-pre-wrap">
              {result.text}
            </div>
          </ScrollArea>
        </TabsContent>

        <TabsContent value="subtitles" className="flex min-h-0 flex-1 flex-col">
          <ScrollArea
            className="min-h-0 flex-1"
            viewportClassName="overflow-x-hidden"
          >
            <SegmentTable
              segments={result.segments}
              durationMs={task.audioDurationMs}
            />
          </ScrollArea>
        </TabsContent>

        <TabsContent value="stats" className="flex min-h-0 flex-1 flex-col">
          <ScrollArea className="min-h-0 flex-1">
            <Table className="table-fixed">
              <TableBody>
                {resultTimingRows.map(
                  ([leftLabel, leftValue, rightLabel, rightValue]) => (
                    <TableRow key={leftLabel}>
                      <TableCell
                        className="max-w-0 truncate text-muted-foreground"
                        title={leftLabel}
                      >
                        {leftLabel}
                      </TableCell>
                      <TableCell className="max-w-0 truncate text-right tabular-nums">
                        {leftValue}
                      </TableCell>
                      <TableCell
                        className="max-w-0 truncate text-muted-foreground"
                        title={rightLabel}
                      >
                        {rightLabel}
                      </TableCell>
                      <TableCell className="max-w-0 truncate text-right tabular-nums">
                        {rightValue}
                      </TableCell>
                    </TableRow>
                  ),
                )}
              </TableBody>
            </Table>
          </ScrollArea>
        </TabsContent>
      </Tabs>
    </div>
  );
}
