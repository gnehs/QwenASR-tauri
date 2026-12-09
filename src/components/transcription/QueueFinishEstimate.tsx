import { useEffect, useState } from "react";
import { Trans, useLingui } from "@lingui/react/macro";

import {
  estimateQueueFinishAt,
  readSpeedHistory,
  type TaskWork,
} from "@/lib/queue-eta";
import type { TranscriptionTask } from "@/types/transcription";

export function QueueFinishEstimate({
  tasks,
  finishedWork,
}: {
  tasks: TranscriptionTask[];
  finishedWork: TaskWork[];
}) {
  const { i18n } = useLingui();
  const [now, setNow] = useState(() => Date.now());
  const hasPendingTasks = tasks.some(
    (task) => task.status === "running" || task.status === "queued",
  );

  useEffect(() => {
    if (!hasPendingTasks) return;

    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), 5000);
    return () => window.clearInterval(timer);
  }, [hasPendingTasks]);

  if (!hasPendingTasks) return null;

  const finishAt = estimateQueueFinishAt(
    tasks,
    finishedWork,
    now,
    readSpeedHistory(),
  );
  if (finishAt == null) {
    return (
      <span className="text-sm text-muted-foreground tabular-nums">
        <Trans>Estimating finish time</Trans>
      </span>
    );
  }

  const finishDate = new Date(finishAt);
  const isSameDay = finishDate.toDateString() === new Date(now).toDateString();
  const finishLabel = new Intl.DateTimeFormat(i18n.locale, {
    ...(isSameDay ? {} : { month: "numeric", day: "numeric" }),
    hour: "2-digit",
    minute: "2-digit",
    hourCycle: "h23",
  }).format(finishDate);

  return (
    <span className="text-sm text-muted-foreground tabular-nums">
      <Trans>All transcriptions expected to finish by {finishLabel}</Trans>
    </span>
  );
}
