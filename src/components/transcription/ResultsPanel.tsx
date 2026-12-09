import { FileTextIcon, Settings2Icon, SubtitlesIcon } from "lucide-react";
import { Trans } from "@lingui/react/macro";

import { Badge } from "@/components/ui/badge";
import {
  Card,
  CardAction,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import {
  Empty,
  EmptyContent,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty";
import { ScrollArea } from "@/components/ui/scroll-area";
import { Separator } from "@/components/ui/separator";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { Textarea } from "@/components/ui/textarea";
import { TranscriptionProgressPanel } from "@/components/transcription/TranscriptionProgressPanel";
import { basename, formatTimestamp } from "@/lib/format";
import type {
  TranscriptionProgress,
  TranscriptionResult,
} from "@/types/transcription";

export function ResultsPanel({
  results,
  isTranscribing,
  progress,
}: {
  results: TranscriptionResult[];
  isTranscribing: boolean;
  progress: TranscriptionProgress | null;
}) {
  const latest = results[0];

  return (
    <Card className="h-full">
      <CardHeader>
        <CardTitle>
          <Trans>Output results</Trans>
        </CardTitle>
        <CardDescription>
          <Trans>
            Review the transcript, detected language, output paths, and timed
            segments when complete.
          </Trans>
        </CardDescription>
        {latest ? (
          <CardAction>
            <Badge variant="secondary">
              {(latest.durationMs / 1000).toFixed(1)} 秒
            </Badge>
          </CardAction>
        ) : null}
      </CardHeader>
      <CardContent className="min-h-0 flex-1 max-[1120px]:min-h-[520px]">
        {isTranscribing ? (
          <Empty>
            <EmptyHeader>
              <EmptyMedia variant="icon">
                <Settings2Icon />
              </EmptyMedia>
              <EmptyTitle>轉錄中</EmptyTitle>
              <EmptyDescription>模型載入與推論需要一些時間。</EmptyDescription>
            </EmptyHeader>
            <EmptyContent>
              <TranscriptionProgressPanel progress={progress} />
            </EmptyContent>
          </Empty>
        ) : results.length === 0 ? (
          <Empty>
            <EmptyHeader>
              <EmptyMedia variant="icon">
                <SubtitlesIcon />
              </EmptyMedia>
              <EmptyTitle>尚無結果</EmptyTitle>
              <EmptyDescription>完成轉錄後會在這裡顯示。</EmptyDescription>
            </EmptyHeader>
          </Empty>
        ) : (
          <ScrollArea className="h-full">
            <div className="flex flex-col gap-4 pr-3">
              <div className="flex min-w-0 items-center gap-3">
                <FileTextIcon className="shrink-0 text-primary" />
                <div className="min-w-0">
                  <div className="truncate text-sm font-medium">
                    {basename(latest.audioPath)}
                  </div>
                  <div className="truncate text-sm text-muted-foreground">
                    <div className="truncate">
                      {latest.languageSource === "specified" ? (
                        <Trans>Transcription language</Trans>
                      ) : (
                        <Trans>Detected language</Trans>
                      )}
                      ：{latest.detectedLanguage ?? <Trans>Unavailable</Trans>}
                    </div>
                    <div className="truncate text-xs">
                      <Trans>Language source</Trans>：
                      {latest.languageSource === "specified" ? (
                        <Trans>Specified language</Trans>
                      ) : latest.languageSource === "detected" ? (
                        <Trans>Model detected</Trans>
                      ) : (
                        <Trans>Unknown source</Trans>
                      )}
                    </div>
                    <div className="truncate text-xs">
                      <Trans>Timing alignment</Trans>：
                      {latest.alignmentStatus === "forced" ? (
                        <Trans>Forced alignment</Trans>
                      ) : latest.alignmentStatus === "partial" ? (
                        <Trans>Partial alignment</Trans>
                      ) : (
                        <Trans>Estimated timing</Trans>
                      )}
                      {typeof latest.alignmentCoverage === "number"
                        ? ` · ${(Math.max(0, Math.min(1, latest.alignmentCoverage)) * 100).toFixed(0)}%`
                        : null}
                    </div>
                    <div className="flex flex-col gap-0.5 truncate text-xs">
                      {latest.txtPath ? (
                        <span>TXT: {latest.txtPath}</span>
                      ) : null}
                      {latest.srtPath ? (
                        <span>SRT: {latest.srtPath}</span>
                      ) : null}
                      {latest.jsonPath ? (
                        <span>JSON: {latest.jsonPath}</span>
                      ) : null}
                      {!latest.txtPath &&
                      !latest.srtPath &&
                      !latest.jsonPath ? (
                        <Trans>No files exported</Trans>
                      ) : null}
                    </div>
                  </div>
                </div>
              </div>
              <Separator />
              <Textarea
                readOnly
                value={latest.text}
                className="min-h-40 resize-none"
              />
              <Table>
                <TableHeader>
                  <TableRow>
                    <TableHead>
                      <Trans>Time</Trans>
                    </TableHead>
                    <TableHead>
                      <Trans>Text</Trans>
                    </TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {latest.segments.map((segment, index) => (
                    <TableRow key={`${segment.startMs}-${index}`}>
                      <TableCell className="whitespace-nowrap text-muted-foreground">
                        {formatTimestamp(segment.startMs)}
                      </TableCell>
                      <TableCell className="leading-relaxed break-words whitespace-pre-wrap">
                        {segment.text}
                      </TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
              {results.length > 1 ? (
                <>
                  <Separator />
                  <div className="text-sm font-medium">
                    <Trans>Batch results</Trans>
                  </div>
                  {results.map((result) => (
                    <div
                      key={result.audioPath}
                      className="flex min-w-0 items-center justify-between gap-3 rounded-md bg-muted px-2.5 py-2 text-sm"
                    >
                      <span className="truncate">
                        {basename(result.audioPath)}
                      </span>
                      <Badge
                        variant={
                          result.srtPath || result.txtPath || result.jsonPath
                            ? "secondary"
                            : "outline"
                        }
                      >
                        {result.srtPath || result.txtPath || result.jsonPath ? (
                          <Trans>Exported</Trans>
                        ) : (
                          <Trans>Not exported</Trans>
                        )}
                      </Badge>
                    </div>
                  ))}
                </>
              ) : null}
            </div>
          </ScrollArea>
        )}
      </CardContent>
    </Card>
  );
}
