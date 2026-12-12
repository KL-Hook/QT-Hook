import { MAX_QUEUE_TASKS, mediaFormats, qualityOptions, queueFilters, type DownloadTask } from "./queue";

export const legacyQueueStorageKey = "qt-hook-download-queue";
export const queueStorageKey = `${legacyQueueStorageKey}-v1`;
const version = 1;
const maxStoredUrlLength = 8192;
const formats = new Set([...mediaFormats.video, ...mediaFormats.audio]);
const statuses = new Set<string>(queueFilters.filter((status) => status !== "all"));
const errors = new Set([
  "download_failed", "download_stalled", "download_auth_browser_required", "download_auth_browser_unavailable",
  "download_auth_invalid_profile", "download_auth_file_required", "download_auth_invalid_file",
  "yt_dlp_unavailable", "ffmpeg_required", "ffmpeg_or_format_unavailable", "format_unavailable", "output_unavailable",
  "download_auth_required", "download_unavailable", "download_geo_restricted", "download_rate_limited",
  "download_unsupported", "download_write_failed", "download_network_failed",
]);

function parseUrl(value: unknown) {
  if (typeof value !== "string" || value.length > maxStoredUrlLength) return;
  try {
    const url = new URL(value);
    if (["http:", "https:"].includes(url.protocol)) return url;
  } catch { /* A malformed row is not restored. */ }
}

function publicUrl(url: URL) {
  if (url.username || url.password || url.hash) return false;
  // Only retain query parameters with a known, constrained public meaning.
  for (const [key, value] of url.searchParams) {
    if (["youtube.com", "www.youtube.com", "m.youtube.com"].includes(url.hostname)
        && url.pathname === "/watch" && key === "v" && /^[\w-]{11}$/.test(value)) continue;
    if (["bilibili.com", "www.bilibili.com", "m.bilibili.com"].includes(url.hostname)
        && /^\/video\/(?:BV[\da-z]+|av\d+)\/?$/i.test(url.pathname) && key === "p" && /^\d{1,8}$/.test(value)) continue;
    return false;
  }
  try {
    // Delimiters are valid in resource names; reject credential-like keys at path boundaries.
    return !/(?:^|[\/;])(?:token|signature|signed|auth|credential|access[_-]?key|api[_-]?key|sig)(?:[=/;]|$)/i.test(decodeURIComponent(url.pathname));
  } catch {
    return false;
  }
}

function height(value: unknown): number | undefined {
  return typeof value === "number" && Number.isInteger(value) && value > 0 && value <= 16384 ? value : undefined;
}

function knownSelectedFormatId(row: Record<string, unknown>) {
  const id = row.selectedFormatId;
  // Match the native download request's format ID constraints.
  if (typeof id !== "string" || !id.length || id.length > 64 || /[^a-z\d_.-]/i.test(id)) return;
  const known = Array.isArray(row.formats)
    ? row.formats.some((option: unknown) => {
      if (!option || typeof option !== "object" || Array.isArray(option)) return false;
      const format = option as Record<string, unknown>;
      return format.id === id && height(format.height) !== undefined;
    })
    : Array.isArray(row.knownFormatIds) && row.knownFormatIds.includes(id);
  return known ? id : undefined;
}

function snapshot(entry: unknown): DownloadTask | undefined {
  if (!entry || typeof entry !== "object" || Array.isArray(entry)) return;
  const row = entry as Record<string, unknown>;
  if (typeof row.id !== "string" || !/^[a-z\d_.-]{1,128}$/i.test(row.id)
      || typeof row.format !== "string" || !formats.has(row.format)) return;
  const url = parseUrl(row.url);
  const needsLink = url ? url.href.length > maxStoredUrlLength || !publicUrl(url)
    : (row.url === "" && row.needsLink === true)
      || (typeof row.url === "string" && row.url.length > maxStoredUrlLength && /^https?:\/\//i.test(row.url));
  if (!url && !needsLink) return;
  const host = url?.hostname ?? (typeof row.host === "string" && /^[a-z\d.:[\]-]{1,253}$/i.test(row.host) ? row.host : "");
  const status = row.submitted === true || row.status === "running" || row.status === undefined
    ? "waiting"
    : typeof row.status === "string" && statuses.has(row.status) ? row.status as DownloadTask["status"] : undefined;
  if (!status) return;
  const selectedFormatId = knownSelectedFormatId(row);
  return {
    id: row.id,
    url: url && !needsLink ? url.href : "",
    host,
    needsLink: needsLink || undefined,
    format: row.format,
    quality: qualityOptions.find((quality) => quality === row.quality),
    status,
    error: status === "failed" && typeof row.error === "string" && errors.has(row.error) ? row.error : undefined,
    selectedHeight: height(row.selectedHeight),
    selectedFormatId,
    // Retain only the matched ID, not preview options or their labels/metadata.
    knownFormatIds: selectedFormatId === undefined ? undefined : [selectedFormatId],
    outputAvailable: status === "completed" && row.outputAvailable === true ? true : undefined,
    outputHeight: status === "completed" ? height(row.outputHeight) : undefined,
  };
}

export function restoreQueue(value: unknown): DownloadTask[] {
  const legacy = Array.isArray(value);
  const data = value as { version?: unknown; tasks?: unknown } | null;
  const rows = legacy ? value : data?.version === version ? data.tasks : undefined;
  if (!Array.isArray(rows)) return [];
  const seen = new Set<string>();
  const tasks: DownloadTask[] = [];
  for (const row of rows.slice(0, MAX_QUEUE_TASKS)) {
    const task = snapshot(row);
    if (task && !seen.has(task.id)) {
      seen.add(task.id);
      tasks.push(task);
    }
  }
  return tasks;
}

export function queueSnapshotChanged(previous: DownloadTask[], next: DownloadTask[]) {
  return previous.length !== next.length || next.some((task, index) => {
    const prior = previous[index];
    return task !== prior && (task.id !== prior.id || task.url !== prior.url || task.host !== prior.host
      || task.needsLink !== prior.needsLink || task.format !== prior.format || task.quality !== prior.quality
      || task.status !== prior.status || task.submitted !== prior.submitted || task.error !== prior.error
      || task.selectedHeight !== prior.selectedHeight || task.selectedFormatId !== prior.selectedFormatId
      || (task.selectedFormatId !== undefined && (task.formats !== prior.formats || task.knownFormatIds !== prior.knownFormatIds)
        && knownSelectedFormatId(task) !== knownSelectedFormatId(prior))
      || (task.status === "completed" && (task.outputAvailable === true) !== (prior.outputAvailable === true))
      || task.outputHeight !== prior.outputHeight);
  });
}

type QueueLoadResult = {
  queue: DownloadTask[];
  readFailed: boolean;
  writeFailed: boolean;
  cleanupFailed: boolean;
};

export function loadQueue(storage?: Storage): QueueLoadResult {
  const result: QueueLoadResult = { queue: [], readFailed: false, writeFailed: false, cleanupFailed: false };
  let current: string | null;
  try {
    storage ??= localStorage;
    current = storage.getItem(queueStorageKey);
  } catch {
    return { ...result, readFailed: true };
  }

  let legacy: string | null;
  try {
    legacy = storage.getItem(legacyQueueStorageKey);
  } catch {
    legacy = null;
    if (current === null) result.readFailed = true;
    else result.cleanupFailed = true;
  }

  try {
    if (current !== null) {
      const data = JSON.parse(current) as { version?: unknown; tasks?: unknown } | null;
      if (data?.version === version && Array.isArray(data.tasks)) result.queue = restoreQueue(data);
      else result.readFailed = true;
    }
  } catch {
    result.readFailed = true;
  }

  if ((current === null || result.readFailed) && legacy !== null) {
    try {
      const data: unknown = JSON.parse(legacy);
      if (Array.isArray(data)) {
        result.queue = restoreQueue(data);
        result.writeFailed = !saveQueue(result.queue, storage);
      } else result.readFailed = true;
    } catch {
      result.readFailed = true;
    }
  }

  // Do not retain the old, potentially sensitive copy even if migration fails.
  if (legacy !== null) {
    try {
      storage.removeItem(legacyQueueStorageKey);
    } catch {
      result.cleanupFailed = true;
    }
  }
  return result;
}

export function saveQueue(queue: DownloadTask[], storage?: Storage): boolean {
  try {
    (storage ?? localStorage).setItem(queueStorageKey, JSON.stringify({
      version,
      tasks: queue.slice(0, MAX_QUEUE_TASKS).map(snapshot).filter(Boolean),
    }));
    return true;
  } catch {
    return false;
  }
}
