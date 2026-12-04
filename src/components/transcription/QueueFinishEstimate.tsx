import { useEffect, useState } from "react";
import { Trans, useLingui } from "@lingui/react/macro";

import { estimateQueueFinishAt, readSpeedHistory } from "@/lib/queue-eta";
import type { TranscriptionTask } from "@/types/transcription";

export function QueueFinishEstimate({ tasks }: { tasks: TranscriptionTask[] }) {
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

  const finishAt = estimateQueueFinishAt(tasks, now, readSpeedHistory());
  if (finishAt == null) {
    return (
      <span className="text-sm text-muted-foreground tabular-nums">
        <Trans>正在估算完成時間</Trans>
      </span>
    );
  }

  const finishDate = new Date(finishAt);
  const isSameDay = finishDate.toDateString() === new Date(now).toDateString();
  const finishLabel = new Intl.DateTimeFormat(i18n.locale, {
    ...(isSameDay ? {} : { month: "numeric", day: "numeric" }),
    hour: "2-digit",
    minute: "2-digit",
  }).format(finishDate);

  return (
    <span className="text-sm text-muted-foreground tabular-nums">
      <Trans>預計於 {finishLabel} 全數轉錄完成</Trans>
    </span>
  );
}
