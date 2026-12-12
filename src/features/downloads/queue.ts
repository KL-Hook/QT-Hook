export const queueFilters = ["all", "waiting", "running", "completed", "failed", "cancelled"] as const;
export type QueueFilter = (typeof queueFilters)[number];
type QueueStatus = Exclude<QueueFilter, "all">;
export const qualityOptions = ["best", "4320p", "2160p", "1440p", "1080p", "720p", "480p", "360p"] as const;
export type QualityKey = (typeof qualityOptions)[number];
export const MAX_QUEUE_TASKS = 1000;

export type MediaType = "video" | "audio";
export const mediaFormats: Record<MediaType, readonly string[]> = {
  video: ["MP4", "WebM", "MKV"],
  audio: ["MP3", "M4A", "Opus"],
};

export type PreviewFormat = {
  id: string;
  height: number;
  label: string;
  ext?: string;
};

export type TaskEvent =
  | { id: string; status: "running"; percent: number; speed?: number | null }
  | { id: string; status: "completed"; path: string; outputAvailable: boolean; height?: number | null }
  | { id: string; status: "cancelled" | "waiting" }
  | { id: string; status: "failed"; error: string };

export type DownloadTask = {
  id: string;
  url: string;
  host: string;
  needsLink?: boolean;
  outputAvailable?: boolean;
  quality?: string;
  format: string;
  status?: QueueStatus;
  error?: string;
  progress?: number;
  speed?: number;
  outputPath?: string;
  title?: string;
  thumbnail?: string;
  duration?: number;
  previewResolved?: boolean;
  previewNeedsAuth?: boolean;
  previewRevision?: number;
  heights?: number[];
  formats?: PreviewFormat[];
  selectedHeight?: number;
  selectedFormatId?: string;
  knownFormatIds?: string[];
  outputHeight?: number;
  submitted?: boolean;
};

export function canRemoveTask(task: DownloadTask) {
  return !task.submitted && task.status !== "running";
}

export function canChangeResolution(task: DownloadTask) {
  return Boolean(task.quality) && !task.needsLink && !task.submitted
    && (!task.status || task.status === "waiting" || task.status === "failed");
}

export function selectedQualityIds(visibleTasks: DownloadTask[], selected: ReadonlySet<string>) {
  const ids: string[] = [];
  if (!selected.size) return ids;
  for (const task of visibleTasks) {
    if (selected.has(task.id) && canChangeResolution(task)) ids.push(task.id);
  }
  return ids;
}

export function parseDownloadUrl(value: string): URL {
  const url = new URL(value.trim());
  if (!["https:", "http:"].includes(url.protocol) || url.username || url.password) throw new Error();
  if (["www.bilibili.com", "bilibili.com", "m.bilibili.com"].includes(url.hostname)
    && /^\/video\/(?:BV[\da-z]+|av\d+)\/?$/i.test(url.pathname)) {
    for (const key of ["spm_id_from", "trackid", "vd_source"]) url.searchParams.delete(key);
  }
  return url;
}

export function taskStatus(task: DownloadTask): QueueStatus {
  return task.status ?? "waiting";
}

export function isRunnable(task: DownloadTask): boolean {
  const status = taskStatus(task);
  return !task.needsLink && !task.submitted && (status === "waiting" || status === "failed" || status === "cancelled");
}

export function downloadRequests(queue: DownloadTask[], targetId?: string) {
  return queue
    .filter((task) => isRunnable(task) && (targetId === undefined || task.id === targetId))
    .map(({ id, url, quality, heights, formats, selectedHeight, selectedFormatId, format }) => {
      const exactFormat = formats?.find((item) => item.id === selectedFormatId);
      const exactHeight = exactFormat?.height
        ?? (selectedHeight !== undefined && heights?.includes(selectedHeight) ? selectedHeight : undefined);
      return {
        id, url, format,
        quality: exactHeight !== undefined ? `${exactHeight}p` : quality,
        exactHeight: exactHeight !== undefined,
        formatId: exactFormat?.id,
      };
    });
}

export const PREVIEW_CONCURRENCY = 3;

export function previewKey(task: DownloadTask) {
  return JSON.stringify([task.id, task.url, task.previewRevision ?? 0]);
}

export function nextPreviewTasks(queue: DownloadTask[], limit: number, inFlight: ReadonlySet<string> = new Set()) {
  const available = Math.min(limit, PREVIEW_CONCURRENCY - inFlight.size);
  const batch: DownloadTask[] = [];
  for (const task of queue) {
    if (batch.length >= available) break;
    if (!task.url || task.needsLink || task.previewResolved || task.status === "completed") continue;
    if (!inFlight.has(previewKey(task))) batch.push(task);
  }
  return batch;
}

export function canOpenTaskFolder(task: DownloadTask) {
  return task.status === "completed" && task.outputAvailable === true;
}

export function createTask(url: URL, format: string, quality?: QualityKey): DownloadTask {
  return {
    id: globalThis.crypto?.randomUUID?.() ?? `${Date.now()}-${Math.random()}`,
    url: url.href,
    host: url.hostname,
    quality,
    format,
  };
}

export function acceptDownloadEvents(ids: Set<string>) {
  const terminal = new Set<string>();
  return (event: { id: string; status: QueueStatus }) => {
    if (!ids.has(event.id) || terminal.has(event.id)) return false;
    if (event.status !== "running") terminal.add(event.id);
    return true;
  };
}

export function withoutId(current: Set<string>, id: string) {
  if (!current.has(id)) return current;
  const next = new Set(current);
  next.delete(id);
  return next;
}

export type QueueSummary = {
  counts: Record<QueueFilter, number>;
  visibleTasks: DownloadTask[];
  runnable: number;
};

export function summarizeQueue(queue: DownloadTask[], filter: QueueFilter): QueueSummary {
  const counts: Record<QueueFilter, number> = { all: queue.length, waiting: 0, running: 0, completed: 0, failed: 0, cancelled: 0 };
  const visibleTasks: DownloadTask[] = [];
  let runnable = 0;
  for (const task of queue) {
    const status = taskStatus(task);
    counts[status]++;
    if (filter === "all" || filter === status) visibleTasks.push(task);
    if (isRunnable(task)) runnable++;
  }
  return { counts, visibleTasks, runnable };
}
