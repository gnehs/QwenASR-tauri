import { useState } from "react";
import { msg } from "@lingui/core/macro";
import { useLingui as useLinguiRuntime } from "@lingui/react";
import { Trans, useLingui as useLinguiMacro } from "@lingui/react/macro";
import {
  DownloadIcon,
  EllipsisIcon,
  FolderOpenIcon,
  HardDriveIcon,
  RefreshCwIcon,
  Trash2Icon,
} from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardAction,
  CardDescription,
  CardFooter,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import {
  Empty,
  EmptyContent,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty";
import {
  Progress,
  ProgressLabel,
  ProgressValue,
} from "@/components/ui/progress";
import { Spinner } from "@/components/ui/spinner";
import { formatBytes } from "@/lib/format";
import { SettingsSection } from "@/components/transcription/SettingsSection";
import type { DownloadProgress, ModelStatus } from "@/types/transcription";

const modelDescriptionMessages = {
  "qwen3-asr-0.6b": msg`Fast and suitable for most single-file and batch transcription tasks.`,
  "qwen3-asr-0.6b-ja-anime-galgame": msg`Fine-tuned for Japanese anime, galgame, and visual novel speech; suited for transcribing Japanese character dialogue.`,
  "qwen3-asr-1.7b": msg`Higher accuracy for important recordings or more complex acoustic environments.`,
  "qwen3-asr-1.7b-ja-anime-galgame": msg`Fine-tuned for Japanese anime, galgame, and visual novel speech; suited for Japanese character dialogue that needs higher accuracy.`,
  "qwen3-forced-aligner-0.6b": msg`Align audio and transcript to generate precise word-level subtitle timestamps.`,
  "nemotron-3-diarization": msg`Recognizes up to 8 speakers and labels who is speaking in transcripts and subtitles.`,
};

const approximateLabel = msg`Approx.`;

export function ModelPanel({
  models,
  downloadProgress,
  downloadMovingAverageSpeedBytesPerSec,
  isDownloading,
  deletingModelId,
  isTranscribing,
  onDownload,
  onDeleteModel,
  onOpenModelFolder,
  onRedownload,
  onRefresh,
}: {
  models: ModelStatus[];
  downloadProgress: DownloadProgress | null;
  downloadMovingAverageSpeedBytesPerSec: number;
  isDownloading: boolean;
  deletingModelId: string | null;
  isTranscribing: boolean;
  onDownload: (modelId?: string) => void;
  onDeleteModel: (modelId: string) => Promise<boolean>;
  onOpenModelFolder: (modelId: string) => Promise<void>;
  onRedownload: (modelId: string) => Promise<void>;
  onRefresh: () => void;
}) {
  const { _ } = useLinguiRuntime();
  const { t } = useLinguiMacro();
  const [deleteDialogModelId, setDeleteDialogModelId] = useState<string | null>(
    null,
  );
  const isDeletingModel = deletingModelId !== null;

  const renderModelCard = (model: ModelStatus) => {
    const descriptionMessage =
      modelDescriptionMessages[
        model.id as keyof typeof modelDescriptionMessages
      ];
    const activeDownloadProgress =
      isDownloading && downloadProgress?.modelId === model.id
        ? downloadProgress
        : null;
    const isActiveDownload = activeDownloadProgress !== null;
    const isDeletingThisModel = deletingModelId === model.id;
    const isDeleteDialogOpen = deleteDialogModelId === model.id;
    const canDeleteModel =
      model.installed && !isDownloading && !isDeletingModel && !isTranscribing;

    return (
      <Card key={model.id}>
        <CardHeader>
          <CardTitle className="flex min-w-0 flex-wrap items-center gap-2">
            <span>{model.title}</span>
            {model.recommended ? (
              <Badge variant="secondary">
                <Trans>Recommended</Trans>
              </Badge>
            ) : null}
          </CardTitle>
          {model.installed ? (
            <CardAction>
              <DropdownMenu>
                <DropdownMenuTrigger
                  render={
                    <Button
                      variant="ghost"
                      size="icon-sm"
                      aria-label={t`${model.title} More actions`}
                    />
                  }
                >
                  <EllipsisIcon />
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end" className="w-48">
                  <DropdownMenuItem
                    onClick={() => void onOpenModelFolder(model.id)}
                  >
                    <FolderOpenIcon />
                    <Trans>Show in Finder</Trans>
                  </DropdownMenuItem>
                  <DropdownMenuItem
                    disabled={!canDeleteModel}
                    onClick={() => void onRedownload(model.id)}
                  >
                    <RefreshCwIcon />
                    <Trans>Redownload</Trans>
                  </DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenu>
            </CardAction>
          ) : null}
          <CardDescription>
            {descriptionMessage ? _(descriptionMessage) : model.description}
          </CardDescription>
        </CardHeader>

        <CardFooter className="flex flex-col items-stretch gap-3 py-2">
          <div className="flex min-w-0 flex-wrap items-center justify-between gap-2.5">
            <div className="flex min-w-0 flex-wrap items-center gap-x-3.5 gap-y-2 text-[0.8125rem] text-muted-foreground">
              <span className="inline-flex items-center gap-1.5 whitespace-nowrap">
                <HardDriveIcon className="size-4" />
                <Trans>
                  Download size{" "}
                  {model.sizeHint.replace(/^~\s*/, `${_(approximateLabel)} `)}
                </Trans>
              </span>
              {isActiveDownload ? (
                <span className="inline-flex items-center gap-1.5 font-medium whitespace-nowrap text-foreground">
                  <Spinner />
                  <Trans>Downloading</Trans>
                </span>
              ) : null}
            </div>

            {!model.installed && !isActiveDownload ? (
              <Button
                size="sm"
                disabled={isDownloading || isDeletingModel}
                onClick={() => onDownload(model.id)}
              >
                <DownloadIcon data-icon="inline-start" />
                <Trans>Download model</Trans>
              </Button>
            ) : null}

            {model.installed ? (
              <Dialog
                open={isDeleteDialogOpen}
                onOpenChange={(open) =>
                  setDeleteDialogModelId(open ? model.id : null)
                }
                disablePointerDismissal={isDeletingThisModel}
              >
                <DialogTrigger
                  disabled={!canDeleteModel}
                  render={
                    <Button
                      variant="outline"
                      size="sm"
                      disabled={!canDeleteModel}
                    />
                  }
                >
                  <Trash2Icon data-icon="inline-start" />
                  <Trans>Remove</Trans>
                </DialogTrigger>
                <DialogContent showCloseButton={!isDeletingThisModel}>
                  <DialogHeader>
                    <DialogTitle>
                      <Trans>Remove {model.title}</Trans>
                    </DialogTitle>
                    <DialogDescription>
                      <Trans>
                        This removes the downloaded model files; you will need
                        to download them again to use this model.
                      </Trans>
                    </DialogDescription>
                  </DialogHeader>
                  <DialogFooter>
                    <DialogClose
                      render={<Button variant="outline" />}
                      disabled={isDeletingThisModel}
                    >
                      <Trans>Cancel</Trans>
                    </DialogClose>
                    <Button
                      variant="destructive"
                      disabled={isDeletingThisModel}
                      onClick={async () => {
                        const deleted = await onDeleteModel(model.id);
                        if (deleted) {
                          setDeleteDialogModelId(null);
                        }
                      }}
                    >
                      {isDeletingThisModel ? (
                        <Spinner data-icon="inline-start" />
                      ) : (
                        <Trash2Icon data-icon="inline-start" />
                      )}
                      <Trans>Remove model</Trans>
                    </Button>
                  </DialogFooter>
                </DialogContent>
              </Dialog>
            ) : null}
          </div>

          {isActiveDownload ? (
            <div className="flex min-w-0 flex-col items-stretch gap-2.5">
              <Progress
                aria-label={t`${model.title} download progress`}
                className="gap-2"
                value={activeDownloadProgress.percent}
              >
                <ProgressLabel className="min-w-0 flex-1 truncate">
                  <Trans>Downloading model files</Trans>
                </ProgressLabel>
                <ProgressValue className="shrink-0 text-foreground">
                  {() => `${activeDownloadProgress.percent.toFixed(0)}%`}
                </ProgressValue>
              </Progress>
              <div className="grid min-w-0 grid-cols-[minmax(0,1fr)_auto] items-center gap-x-3.5 gap-y-2 text-xs/relaxed text-muted-foreground tabular-nums">
                <span className="truncate">
                  {activeDownloadProgress.currentFile ?? (
                    <Trans>Preparing download</Trans>
                  )}
                </span>
                <span>
                  <Trans>
                    {activeDownloadProgress.fileIndex}/
                    {activeDownloadProgress.totalFiles} files
                  </Trans>
                </span>
                <span>
                  {formatBytes(activeDownloadProgress.fileBytesCompleted)} /{" "}
                  {formatBytes(activeDownloadProgress.fileTotalBytes)}
                </span>
                <span>
                  {formatBytes(downloadMovingAverageSpeedBytesPerSec)}
                  /s
                </span>
              </div>
            </div>
          ) : null}
        </CardFooter>
      </Card>
    );
  };

  const modelGroups = [
    {
      id: "transcription",
      title: <Trans context="model group">Transcription models</Trans>,
      description: null,
      models: models.filter((model) => model.role === "transcription"),
    },
    {
      id: "helpers",
      title: <Trans>Helper models</Trans>,
      description: (
        <Trans>
          Precise subtitle timing and speaker recognition. The app prompts you
          to download them when needed.
        </Trans>
      ),
      models: models.filter((model) => model.role !== "transcription"),
    },
  ].filter((group) => group.models.length > 0);

  return (
    <SettingsSection
      id="model-panel-title"
      title={<Trans>Model</Trans>}
      description={<Trans>Manage QwenASR models here.</Trans>}
    >
      {models.length === 0 ? (
        <Empty>
          <EmptyHeader>
            <EmptyMedia variant="icon">
              <DownloadIcon />
            </EmptyMedia>
            <EmptyTitle>
              <Trans>Model list unavailable</Trans>
            </EmptyTitle>
            <EmptyDescription>
              <Trans>
                Refresh the model and tool status; the Tauri app reads supported
                models from the backend.
              </Trans>
            </EmptyDescription>
          </EmptyHeader>
          <EmptyContent>
            <Button variant="outline" onClick={onRefresh}>
              <RefreshCwIcon data-icon="inline-start" />
              <Trans>Refresh</Trans>
            </Button>
          </EmptyContent>
        </Empty>
      ) : (
        <div className="flex flex-col gap-6">
          {modelGroups.map((group) => (
            <section
              key={group.id}
              aria-labelledby={`model-group-${group.id}`}
              className="flex flex-col gap-3"
            >
              <div className="flex flex-col gap-1">
                <h3
                  id={`model-group-${group.id}`}
                  className="text-sm font-medium"
                >
                  {group.title}
                </h3>
                {group.description ? (
                  <p className="text-sm text-muted-foreground">
                    {group.description}
                  </p>
                ) : null}
              </div>
              {group.models.map(renderModelCard)}
            </section>
          ))}
        </div>
      )}
    </SettingsSection>
  );
}
