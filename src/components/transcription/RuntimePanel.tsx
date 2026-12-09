import { Badge } from "@/components/ui/badge";
import { Trans } from "@lingui/react/macro";
import {
  Card,
  CardAction,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { Separator } from "@/components/ui/separator";
import { SettingsSection } from "@/components/transcription/SettingsSection";
import type { FfmpegStatus } from "@/types/transcription";

export function RuntimePanel({ ffmpeg }: { ffmpeg: FfmpegStatus }) {
  return (
    <SettingsSection
      id="runtime-panel-title"
      title={<Trans>Tool status</Trans>}
      description={<Trans>Convert audio to supported formats.</Trans>}
    >
      <Card size="sm">
        <CardHeader>
          <CardTitle>FFmpeg</CardTitle>
          <CardDescription className="truncate">
            {ffmpeg.version ?? <Trans>FFmpeg not detected</Trans>}
          </CardDescription>
          <CardAction>
            <Badge variant={ffmpeg.available ? "secondary" : "destructive"}>
              {ffmpeg.available ? (
                <Trans>Available</Trans>
              ) : (
                <Trans>Missing</Trans>
              )}
            </Badge>
          </CardAction>
        </CardHeader>
        <CardContent className="flex flex-col gap-3">
          <Separator />
          <p className="text-sm text-muted-foreground">
            <Trans>
              Non-WAV audio, video files, or WAV files that are not 16 kHz mono
              are normalized with FFmpeg before being sent to QwenASR.
            </Trans>
          </p>
          {!ffmpeg.available ? (
            <div className="flex min-w-0 flex-wrap items-center gap-2 rounded-md bg-muted p-2 text-sm text-muted-foreground">
              <span>
                <Trans>Install in terminal:</Trans>
              </span>
              <code className="rounded-sm bg-background px-1.5 py-0.5 font-mono text-xs text-foreground">
                brew install ffmpeg
              </code>
            </div>
          ) : null}
        </CardContent>
      </Card>
    </SettingsSection>
  );
}
