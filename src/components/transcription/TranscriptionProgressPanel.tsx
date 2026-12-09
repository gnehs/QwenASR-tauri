import { Progress } from "@/components/ui/progress";
import { Trans, useLingui } from "@lingui/react/macro";
import { formatDuration, formatTimestamp } from "@/lib/format";
import { cn } from "@/lib/utils";
import {
  MetricGrid,
  SummaryHeader,
} from "@/components/transcription/TaskSummary";
import type { TranscriptionProgress } from "@/types/transcription";

function phaseLabel(phase: string, t: ReturnType<typeof useLingui>["t"]) {
  switch (phase) {
    case "preparing":
      return t`Preparing audio`;
    case "loadingModel":
      return t`Loading model`;
    case "loadingAudio":
      return t`Reading audio`;
    case "analyzingAudio":
      return t`Analyzing speech segments`;
    case "transcribing":
      return t`Running speech recognition`;
    case "transcribingSegments":
      return t`Transcribing segments`;
    case "aligningTimestamps":
      return t`Aligning timestamps`;
    case "writingSrt":
      return t`Writing subtitle file`;
    case "finalizing":
      return t`Finalizing transcript`;
    case "complete":
      return t`Transcription complete`;
    case "error":
      return t`Transcription failed`;
    default:
      return null;
  }
}

function activeStageIndex(progress: TranscriptionProgress) {
  switch (progress.phase) {
    case "analyzingAudio":
      return 1;
    case "transcribing":
    case "transcribingSegments":
      return 2;
    case "aligningTimestamps":
    case "writingSrt":
    case "finalizing":
    case "complete":
      return 3;
    case "loadingModel":
      return progress.processedAudioMs != null ? 3 : 0;
    default:
      return 0;
  }
}

export function TranscriptionProgressPanel({
  now,
  progress,
  progressUpdatedAt,
  audioDurationMs,
  segmentCount,
}: {
  now?: number;
  progress: TranscriptionProgress | null;
  progressUpdatedAt?: number | null;
  audioDurationMs?: number | null;
  segmentCount?: number;
}) {
  const { t } = useLingui();
  if (!progress) return null;

  const percent = Math.max(0, Math.min(100, progress.percent));
  const stages = [t`Prepare`, t`Analyze`, t`Transcribe`, t`Finalize`];
  const elapsedSinceProgress =
    now != null && progressUpdatedAt != null
      ? Math.max(0, now - progressUpdatedAt)
      : 0;
  const elapsedMs = progress.elapsedMs + elapsedSinceProgress;
  const etaMs =
    progress.etaMs == null
      ? null
      : Math.max(0, progress.etaMs - elapsedSinceProgress);
  const etaLabel = etaMs == null ? t`Estimating` : formatDuration(etaMs);
  const activeStage = activeStageIndex(progress);
  const currentMessage =
    progress.message?.trim() ||
    phaseLabel(progress.phase, t) ||
    t`Transcribing`;
  const processedSpeech =
    progress.processedAudioMs != null && progress.totalSpeechMs != null
      ? `${formatTimestamp(progress.processedAudioMs)} / ${formatTimestamp(
          progress.totalSpeechMs,
        )}`
      : t`Estimating`;

  return (
    <section
      className="flex w-full min-w-0 flex-col gap-3 text-left"
      aria-label={t`Transcription progress summary`}
    >
      <SummaryHeader
        eyebrow={<Trans>Current progress</Trans>}
        title={currentMessage}
        value={`${percent.toFixed(0)}%`}
        caption={<Trans>Remaining {etaLabel}</Trans>}
      />

      <Progress
        aria-label={t`Transcription progress ${percent.toFixed(0)}%`}
        className="gap-3 [&_[data-slot=progress-indicator]]:bg-primary [&_[data-slot=progress-track]]:h-2"
        value={percent}
      />

      <div
        className="grid grid-cols-4 gap-2"
        aria-label={t`Processing stages`}
        role="list"
      >
        {stages.map((stage, index) => (
          <div
            aria-current={index === activeStage ? "step" : undefined}
            className={cn(
              "flex min-w-0 items-center gap-1.5 text-xs text-muted-foreground",
              index <= activeStage && "text-foreground",
              index === activeStage && "font-medium",
            )}
            key={stage}
            role="listitem"
          >
            <span
              className={cn(
                "block size-2 shrink-0 rounded-full border border-border bg-background",
                index < activeStage && "border-foreground bg-foreground",
                index === activeStage &&
                  "border-primary bg-primary ring-4 ring-primary/20",
              )}
              aria-hidden="true"
            />
            <span>{stage}</span>
          </div>
        ))}
      </div>

      <MetricGrid
        metrics={[
          { label: <Trans>Elapsed</Trans>, value: formatDuration(elapsedMs) },
          {
            label: <Trans>Audio length</Trans>,
            value: audioDurationMs ? formatTimestamp(audioDurationMs) : "--",
          },
          { label: <Trans>Speech processed</Trans>, value: processedSpeech },
          {
            label: <Trans>Segments</Trans>,
            value: segmentCount == null ? "--" : String(segmentCount),
          },
        ]}
      />
    </section>
  );
}
