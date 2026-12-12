import { expect, test } from "bun:test";
import { canOpenTaskFolder, createTask, isRunnable, MAX_QUEUE_TASKS, parseDownloadUrl, type DownloadTask } from "../src/features/downloads/queue";
import { legacyQueueStorageKey, loadQueue, queueSnapshotChanged, queueStorageKey, restoreQueue, saveQueue } from "../src/features/downloads/storage";

function task(overrides: Partial<DownloadTask> = {}): DownloadTask {
  return { id: "task-1", url: "https://example.com/media", host: "example.com", format: "MP4", ...overrides };
}

function memoryStorage() {
  const data = new Map<string, string>();
  const storage: Storage = {
    get length() { return data.size; },
    getItem: (key) => data.get(key) ?? null,
    setItem: (key, value) => { data.set(key, value); },
    removeItem: (key) => { data.delete(key); },
    clear: () => data.clear(),
    key: (index) => Array.from(data.keys())[index] ?? null,
  };
  return storage;
}

test("restores valid fields, deduplicates IDs, and isolates malformed rows", () => {
  const restored = restoreQueue([
    task({ status: "completed", outputAvailable: true, outputPath: "/tmp/video.mp4" }),
    null, { id: "missing-url" }, { ...task(), id: "bad-url", url: 42 },
    task({ id: "bad-format", format: "unknown" }),
    { ...task(), id: "bad-status", status: "unknown" },
    task({ id: "task-3", status: "failed", error: "download_failed", selectedHeight: -1 }),
    task({ id: "task-3", status: "waiting" }),
  ]);
  expect(restored.map((item) => item.id)).toEqual(["task-1", "task-3"]);
  expect(restored[0].outputPath).toBeUndefined();
  expect(restored[0].outputAvailable).toBe(true);
  expect(restored[1].selectedHeight).toBeUndefined();
  expect(restored[1].error).toBe("download_failed");
});

test("interrupted downloads return to the waiting state", () => {
  const restored = restoreQueue([
    task({ status: "running", progress: 42, submitted: true }),
    task({ id: "task-2", status: "waiting", submitted: true }),
  ]);
  expect(restored.map((item) => item.status)).toEqual(["waiting", "waiting"]);
  expect(restored.every((item) => !item.submitted && item.progress === undefined)).toBe(true);
});

test("restore ignores unknown schemas and caps the queue", () => {
  expect(restoreQueue(null)).toEqual([]);
  expect(restoreQueue({ version: 9, tasks: [task()] })).toEqual([]);
  const queue = Array.from({ length: MAX_QUEUE_TASKS + 5 }, (_, index) => task({ id: `task-${index}` }));
  expect(restoreQueue(queue)).toHaveLength(MAX_QUEUE_TASKS);
});

test("corrupt current queue recovers sanitized legacy data without reviving a cleared queue", () => {
  for (const broken of ["{", JSON.stringify({ version: 1, tasks: null })]) {
    const storage = memoryStorage();
    storage.setItem(queueStorageKey, broken);
    storage.setItem(legacyQueueStorageKey, JSON.stringify([task({ status: "running", url: "https://example.com/?sig=private" })]));
    const result = loadQueue(storage);
    expect(result.readFailed).toBe(true);
    expect(result.queue[0]).toMatchObject({ status: "waiting", needsLink: true, url: "" });
    expect(storage.getItem(legacyQueueStorageKey)).toBeNull();
    expect(storage.getItem(queueStorageKey)).not.toContain("private");
    expect(loadQueue(storage).queue).toEqual(result.queue);
    saveQueue([], storage);
    storage.setItem(legacyQueueStorageKey, JSON.stringify([task()]));
    expect(loadQueue(storage).queue).toEqual([]);
  }
});

test("legacy migration strips sensitive URLs and metadata before deleting old storage", () => {
  const storage = memoryStorage();
  const urls = [
    "https://user:secret@example.com/media", "https://example.com/file?X-Amz-Signature=secret",
    "https://example.com/file?unknown=secret", "https://example.com/file#secret",
    "https://example.com/token/secret", "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
  ];
  storage.setItem(legacyQueueStorageKey, JSON.stringify(urls.map((url, i) => task({
    id: `task-${i}`, url, thumbnail: "https://image.example/secret", title: "secret", error: "secret",
  }))));
  const result = loadQueue(storage);
  expect(result).toMatchObject({ readFailed: false, writeFailed: false, cleanupFailed: false });
  expect(storage.getItem(legacyQueueStorageKey)).toBeNull();
  expect(storage.getItem(queueStorageKey)).not.toContain("secret");
  expect(result.queue.slice(0, 5).every((item) => !item.url && item.needsLink && !isRunnable(item))).toBe(true);
  expect(result.queue[5].url).toBe(urls[5]);
  expect(loadQueue(storage)).toEqual(result);
});

test("saving a live signed link stores only the relink marker; failed writes are visible", () => {
  const storage = memoryStorage();
  expect(saveQueue([task({ url: "https://example.com/file?sig=private" })], storage)).toBe(true);
  expect(storage.getItem(queueStorageKey)).not.toContain("private");
  expect(loadQueue(storage).queue[0].needsLink).toBe(true);
  storage.setItem(legacyQueueStorageKey, "{bad JSON");
  storage.removeItem(queueStorageKey);
  expect(loadQueue(storage)).toEqual({ queue: [], readFailed: true, writeFailed: false, cleanupFailed: false });
  expect(storage.getItem(legacyQueueStorageKey)).toBeNull();
  storage.setItem = () => { throw new Error("quota"); };
  expect(saveQueue([task()], storage)).toBe(false);
});

test("oversized accepted URLs keep their tasks without persisting the raw link", () => {
  const storage = memoryStorage();
  const prefix = "https://example.com/";
  const atLimit = prefix.padEnd(8192, "a");
  const oversized = `${atLimit}private-path`;
  const live = createTask(parseDownloadUrl(oversized), "MP4", "best");
  expect(isRunnable(live)).toBe(true);
  const redacted = { url: "", needsLink: true, host: "example.com" };
  expect(restoreQueue([live])[0]).toMatchObject(redacted);
  const expandingUrl = `${prefix}${"é".repeat(1400)}`;
  expect(restoreQueue([task({ url: expandingUrl })])[0]).toMatchObject(redacted);
  expect(saveQueue([live, task({ url: atLimit })], storage)).toBe(true);
  expect(storage.getItem(queueStorageKey)).not.toContain("private-path");
  const { queue } = loadQueue(storage);
  expect(queue).toHaveLength(2);
  expect(queue[0]).toMatchObject({ ...redacted, id: live.id, format: "MP4", quality: "best", status: "waiting" });
  expect(isRunnable(queue[0])).toBe(false);
  expect(queue[1].url).toBe(atLimit);
  expect(isRunnable(queue[1])).toBe(true);
});

test("only the exact ID selected from valid preview options survives storage and re-saving", () => {
  const storage = memoryStorage();
  const foo = { id: "dash-1080_1.avc", height: 1080, label: "private-label", ext: "mp4" };
  const bar = { id: "137", height: 1080, label: "other-variant" };
  const unsafe = { id: "137+140", height: 1080, label: "selector" };
  const oversized = { id: "a".repeat(65), height: 1080, label: "too-long" };
  const badHeight = { id: "bad-height", height: -1, label: "bad-height" };
  const variants = [foo, bar, unsafe, oversized, badHeight];
  const first = task({ selectedHeight: 1080, selectedFormatId: foo.id, formats: variants });
  const second = { ...first, id: "task-2", selectedFormatId: bar.id };
  expect(queueSnapshotChanged([first], [{ ...second, id: first.id }])).toBe(true);
  expect(queueSnapshotChanged([first], [{ ...first, formats: [...variants] }])).toBe(false);
  expect(queueSnapshotChanged([first], [{ ...first, formats: [bar] }])).toBe(true);
  expect(queueSnapshotChanged([first], [{ ...first, selectedFormatId: undefined }])).toBe(true);

  const rejected = [unsafe.id, oversized.id, badHeight.id, "unknown-format"].map((selectedFormatId, index) => ({
    ...first, id: `invalid-${index}`, selectedFormatId,
  }));
  expect(restoreQueue([{ ...first, formats: undefined }])[0].selectedFormatId).toBeUndefined();
  expect(saveQueue([first, second, ...rejected], storage)).toBe(true);
  const saved = storage.getItem(queueStorageKey);
  for (const value of [foo.label, bar.label, ...rejected.map((item) => item.selectedFormatId)]) {
    expect(saved).not.toContain(value);
  }
  const { queue } = loadQueue(storage);
  expect(queue.map((item) => item.selectedFormatId)).toEqual([foo.id, bar.id, undefined, undefined, undefined, undefined]);
  expect(queue.every((item) => item.selectedHeight === 1080 && item.formats === undefined)).toBe(true);
  expect(saveQueue(queue, storage)).toBe(true);
  expect(loadQueue(storage).queue).toEqual(queue);
});

test("only completed tasks with literal true persist output availability, never the path", () => {
  const storage = memoryStorage();
  const completed = task({ status: "completed", outputPath: "/tmp/private.mp4" });
  expect(queueSnapshotChanged([completed], [{ ...completed, outputAvailable: true }])).toBe(true);
  expect(queueSnapshotChanged([{ ...completed, outputAvailable: true }], [completed])).toBe(true);
  expect(queueSnapshotChanged([completed], [{ ...completed, outputAvailable: false }])).toBe(false);
  expect(restoreQueue([{ ...completed, outputAvailable: "true" }])[0].outputAvailable).toBeUndefined();
  expect(saveQueue([
    { ...completed, outputAvailable: true },
    { ...completed, id: "task-2", outputAvailable: false },
    task({ id: "task-3", status: "waiting", outputAvailable: true }),
    { ...completed, id: "task-4", submitted: true, outputAvailable: true },
  ], storage)).toBe(true);
  expect(storage.getItem(queueStorageKey)).not.toContain("private.mp4");
  const { queue } = loadQueue(storage);
  expect(queue.map((item) => item.outputAvailable)).toEqual([true, undefined, undefined, undefined]);
  expect(queue.map(canOpenTaskFolder)).toEqual([true, false, false, false]);
});

test("progress and preview churn do not change persistence; terminal status and output do", () => {
  const prior = task({ status: "running", submitted: true, progress: 2 });
  expect(queueSnapshotChanged([prior], [{ ...prior, progress: 99, thumbnail: "https://cover.example/image" }])).toBe(false);
  expect(queueSnapshotChanged([prior], [{ ...prior, status: "completed", submitted: false, outputAvailable: true }])).toBe(true);
});
