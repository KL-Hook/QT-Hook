import { useEffect, useRef, useState, type Dispatch, type SetStateAction } from "react";
import { Channel, invoke, isTauri } from "@tauri-apps/api/core";
import { getDownloadMessages, type LanguageCode } from "@/lib/i18n";
import type { Preferences } from "@/features/settings/model";
import { notifyDownloadSummary } from "./notify";
import {
  acceptDownloadEvents,
  isRunnable,
  nextPreviewTasks,
  type DownloadTask,
  type PreviewFormat,
  type TaskEvent,
} from "./queue";
import { createProgressCoalescer } from "./eventCoalescer";

const PREVIEW_CONCURRENCY = 3;

type Preview = { title?: string | null; thumbnail?: string | null; duration?: number | null; heights?: number[]; formats?: PreviewFormat[] };

/** Keep a manual pick across preview refreshes, preferring the exact format id. */
function previewSelection(task: DownloadTask, preview?: { heights?: number[]; formats?: PreviewFormat[] }) {
  const selected = task.selectedFormatId
    ? preview?.formats?.find((format) => format.id === task.selectedFormatId)
    : undefined;
  const heightKept = task.selectedHeight !== undefined && preview?.heights?.includes(task.selectedHeight)
    ? task.selectedHeight
    : undefined;
  const byHeight = heightKept === undefined
    ? undefined
    : preview?.formats?.find((format) => format.height === heightKept
      && (task.format.toLowerCase() === "mkv" || !format.ext || format.ext === task.format.toLowerCase()));
  const picked = selected ?? byHeight;
  return {
    heights: preview?.heights,
    formats: preview?.formats,
    selectedHeight: picked?.height ?? heightKept,
    selectedFormatId: picked?.id,
  };
}

/** Queue previews and the native download batch that turns runnable tasks into requests. */
export function useDownloadRunner(
  queue: DownloadTask[],
  setQueue: Dispatch<SetStateAction<DownloadTask[]>>,
  preferences: Preferences,
  language: LanguageCode,
) {
  const [downloading, setDownloading] = useState(false);
  const [pausing, setPausing] = useState(false);

  // Previews run a few at a time instead of one per queue pass; in-flight keys stop a batch
  // refresh from re-issuing requests for tasks that are still being resolved.
  const inFlight = useRef(new Set<string>());
  const previewBatch = nextPreviewTasks(queue, PREVIEW_CONCURRENCY);
  const previewKey = previewBatch.map((task) => `${task.id}:${task.url}:${task.previewRevision ?? 0}`).join("|");
  useEffect(() => {
    if (!isTauri()) return;
    function applyPreview(task: DownloadTask, preview?: Preview, error?: unknown) {
      setQueue((current) => current.map((candidate) => candidate.id === task.id && candidate.url === task.url
        && candidate.previewRevision === task.previewRevision && candidate.status !== "completed" && !candidate.needsLink ? {
        ...candidate,
        ...previewSelection(candidate, preview),
        title: preview?.title || undefined,
        thumbnail: preview?.thumbnail || undefined,
        duration: preview?.duration ?? undefined,
        previewResolved: true,
        previewNeedsAuth: error === "preview_youtube_auth_required",
      } : candidate));
    }
    for (const task of previewBatch) {
      const key = `${task.id}:${task.url}:${task.previewRevision ?? 0}`;
      if (inFlight.current.has(key)) continue;
      inFlight.current.add(key);
      void invoke<Preview>("get_download_preview", { url: task.url })
        .then((preview) => applyPreview(task, preview), (error: unknown) => applyPreview(task, undefined, error))
        .finally(() => { inFlight.current.delete(key); });
    }
  }, [previewKey, setQueue]);

  async function startDownloads() {
    if (!isTauri() || downloading) return;
    const requests = queue
      .filter(isRunnable)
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
    if (!requests.length) return;

    const ids = new Set(requests.map(({ id }) => id));
    const accept = acceptDownloadEvents(ids);
    function apply(event: TaskEvent) {
      if (!accept(event)) return;
      setQueue((current) => current.map((task) => task.id === event.id ? {
        ...task,
        status: event.status,
        error: event.status === "failed" ? event.error : undefined,
        progress: event.status === "running" ? event.percent : undefined,
        outputPath: event.status === "completed" ? event.path : undefined,
        outputAvailable: event.status === "completed" && event.outputAvailable === true ? true : undefined,
        outputHeight: event.status === "completed" ? event.height ?? undefined : undefined,
        submitted: event.status === "running",
      } : task));
    }
    // High-frequency "running" progress events are coalesced into one state update per
    // window to avoid re-rendering the whole queue on every percentage tick; terminal
    // events flush buffered progress first and apply immediately.
    const { enqueue, flush, dispose } = createProgressCoalescer(apply);

    setDownloading(true);
    setQueue((current) => current.map((task) => ids.has(task.id) ? { ...task, submitted: true } : task));
    const events = new Channel<TaskEvent>(enqueue);
    try {
      const results = await invoke<TaskEvent[]>("run_download_queue", {
        requests,
        events,
        options: {
          speedLimitMb: preferences.speedLimitMb,
          subtitles: preferences.embedSubtitles,
          subtitleLanguages: preferences.subtitleLanguages.replace(/\s+/g, ""),
          embedMetadata: preferences.embedMetadata,
        },
      });
      flush();
      results.forEach(enqueue);
      if (preferences.notifyOnComplete) {
        const messages = getDownloadMessages(language);
        void notifyDownloadSummary(
          results.filter((result) => result.status === "completed").length,
          results.filter((result) => result.status === "failed").length,
          { completed: messages.completed, failed: messages.failed },
        );
      }
    } catch (error) {
      if (error !== "download_busy") {
        for (const { id } of requests) enqueue({ id, status: "failed", error: typeof error === "string" ? error : "download_failed" });
      }
    } finally {
      events.onmessage = () => {};
      dispose();
      setDownloading(false);
      setQueue((current) => current.map((task) => ids.has(task.id) && task.submitted ? { ...task, submitted: false } : task));
    }
  }

  async function pauseDownloads() {
    if (!isTauri() || !downloading) return;
    setPausing(true);
    try {
      const ids = await invoke<string[]>("pause_downloads");
      const paused = new Set(ids);
      setQueue((current) => current.map((task) => paused.has(task.id) && task.status !== "completed"
        ? { ...task, status: "cancelled", progress: undefined, submitted: false }
        : task));
    } catch {
      // 暂停失败时不阻断界面，状态仍由下载事件推进。
    } finally {
      setPausing(false);
    }
  }

  return { downloading, startDownloads, pauseDownloads, pausing };
}
