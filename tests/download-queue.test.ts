import { expect, test } from "bun:test";
import {
  acceptDownloadEvents,
  canChangeResolution,
  canRemoveTask,
  createTask,
  downloadRequests,
  isRunnable,
  parseDownloadUrl,
  summarizeQueue,
  taskStatus,
  type DownloadTask,
} from "../src/features/downloads/queue";

function task(overrides: Partial<DownloadTask> = {}): DownloadTask {
  return { id: "t1", url: "https://example.com/v", host: "example.com", format: "mp4", ...overrides };
}

test("parseDownloadUrl accepts http and https links", () => {
  expect(parseDownloadUrl("https://example.com/watch?v=1").href).toBe("https://example.com/watch?v=1");
  expect(parseDownloadUrl("  http://example.com/a  ").href).toBe("http://example.com/a");
});

test("parseDownloadUrl rejects unsupported schemes and credentials", () => {
  expect(() => parseDownloadUrl("ftp://example.com/file")).toThrow();
  expect(() => parseDownloadUrl("file:///tmp/video.mp4")).toThrow();
  expect(() => parseDownloadUrl("https://user:pass@example.com/video")).toThrow();
  expect(() => parseDownloadUrl("not a url")).toThrow();
});

test("parseDownloadUrl strips bilibili tracking parameters only", () => {
  const url = parseDownloadUrl("https://www.bilibili.com/video/BV1xx411c7mD/?spm_id_from=333&trackid=web&vd_source=abc&p=2");
  expect(url.searchParams.get("spm_id_from")).toBeNull();
  expect(url.searchParams.get("trackid")).toBeNull();
  expect(url.searchParams.get("vd_source")).toBeNull();
  expect(url.searchParams.get("p")).toBe("2");
  expect(url.pathname).toBe("/video/BV1xx411c7mD/");
});

test("bilibili parameter cleanup does not touch other hosts or non-video paths", () => {
  const otherHost = parseDownloadUrl("https://example.com/?spm_id_from=1");
  expect(otherHost.searchParams.get("spm_id_from")).toBe("1");
  const otherPath = parseDownloadUrl("https://www.bilibili.com/read/cv123?spm_id_from=1");
  expect(otherPath.searchParams.get("spm_id_from")).toBe("1");
});

test("taskStatus defaults to waiting", () => {
  expect(taskStatus(task())).toBe("waiting");
  expect(taskStatus(task({ status: "running" }))).toBe("running");
});

test("isRunnable accepts only unsubmitted waiting, failed and cancelled tasks", () => {
  expect(isRunnable(task())).toBe(true);
  expect(isRunnable(task({ status: "failed" }))).toBe(true);
  expect(isRunnable(task({ status: "cancelled" }))).toBe(true);
  expect(isRunnable(task({ status: "running" }))).toBe(false);
  expect(isRunnable(task({ status: "completed" }))).toBe(false);
  expect(isRunnable(task({ submitted: true }))).toBe(false);
});

test("downloadRequests retries only the selected task and preserves its exact format", () => {
  const queue = [
    task({ id: "waiting", quality: "1080p" }),
    task({
      id: "failed", quality: "720p", status: "failed", heights: [720, 1080],
      formats: [{ id: "30080", height: 1080, label: "1080P", ext: "mp4" }],
      selectedHeight: 1080, selectedFormatId: "30080",
    }),
    task({ id: "other", status: "failed" }),
  ];
  expect(downloadRequests(queue).map(({ id }) => id)).toEqual(["waiting", "failed", "other"]);
  expect(downloadRequests(queue, "failed")).toEqual([{
    id: "failed", url: "https://example.com/v", format: "mp4",
    quality: "1080p", exactHeight: true, formatId: "30080",
  }]);
  expect(downloadRequests(queue, "missing")).toEqual([]);
});

test("canRemoveTask blocks submitted and running tasks", () => {
  expect(canRemoveTask(task())).toBe(true);
  expect(canRemoveTask(task({ status: "completed" }))).toBe(true);
  expect(canRemoveTask(task({ status: "running" }))).toBe(false);
  expect(canRemoveTask(task({ submitted: true }))).toBe(false);
});

test("canChangeResolution requires a video task that has not started", () => {
  expect(canChangeResolution(task({ quality: "1080p" }))).toBe(true);
  expect(canChangeResolution(task({ quality: "1080p", status: "failed" }))).toBe(true);
  expect(canChangeResolution(task({ quality: "1080p", status: "running" }))).toBe(false);
  expect(canChangeResolution(task({ quality: "1080p", status: "completed" }))).toBe(false);
  expect(canChangeResolution(task({ quality: "1080p", submitted: true }))).toBe(false);
  expect(canChangeResolution(task())).toBe(false);
});

test("createTask keeps the parsed queue fields", () => {
  const url = new URL("https://www.bilibili.com/video/BV1xx411c7mD/");
  const video = createTask(url, "mp4", "1080p");
  expect(video.url).toBe(url.href);
  expect(video.host).toBe("www.bilibili.com");
  expect(video.format).toBe("mp4");
  expect(video.quality).toBe("1080p");
  expect(video.id.length).toBeGreaterThan(0);
  expect(video.status).toBeUndefined();

  const audio = createTask(url, "mp3");
  expect(audio.quality).toBeUndefined();
});

test("summarizeQueue counts every status and keeps runnable tasks out of terminal states", () => {
  const queue = [
    task({ id: "a" }),
    task({ id: "b", status: "running", submitted: true }),
    task({ id: "c", status: "completed" }),
    task({ id: "d", status: "failed" }),
    task({ id: "e", status: "cancelled" }),
    task({ id: "f", status: "waiting" }),
  ];
  const summary = summarizeQueue(queue, "all");
  expect(summary.counts).toEqual({ all: 6, waiting: 2, running: 1, completed: 1, failed: 1, cancelled: 1 });
  expect(summary.visibleTasks.map(({ id }) => id)).toEqual(["a", "b", "c", "d", "e", "f"]);
  expect(summary.runnable).toBe(4);
});

test("pause closes this batch to late events but allows a new download", () => {
  const accept = acceptDownloadEvents(new Set(["t1"]));
  expect(accept({ id: "t1", status: "waiting" })).toBe(true);
  expect(accept({ id: "t1", status: "running" })).toBe(false);
  expect(accept({ id: "t1", status: "cancelled" })).toBe(false);
  expect(downloadRequests([task({ status: "waiting", submitted: false })])).toHaveLength(1);
});

test("a download batch rejects late progress and duplicate terminal results", () => {
  const accept = acceptDownloadEvents(new Set(["a", "b"]));
  expect(accept({ id: "unknown", status: "running" })).toBe(false);
  expect(accept({ id: "a", status: "running" })).toBe(true);
  expect(accept({ id: "a", status: "completed" })).toBe(true);
  expect(accept({ id: "a", status: "running" })).toBe(false);
  expect(accept({ id: "a", status: "completed" })).toBe(false);
  expect(accept({ id: "b", status: "cancelled" })).toBe(true);
  expect(accept({ id: "b", status: "failed" })).toBe(false);
});

test("summarizeQueue filters visible tasks without changing the totals", () => {
  const queue = [task({ id: "a" }), task({ id: "b", status: "failed" }), task({ id: "c", status: "failed", submitted: true })];
  const summary = summarizeQueue(queue, "failed");
  expect(summary.counts.all).toBe(3);
  expect(summary.counts.failed).toBe(2);
  expect(summary.visibleTasks.map(({ id }) => id)).toEqual(["b", "c"]);
  expect(summary.runnable).toBe(2);
});
