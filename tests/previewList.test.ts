import { expect, test } from "bun:test";
import { nextPreviewTasks, previewKey, selectedQualityIds, type DownloadTask } from "../src/features/downloads/queue";

function task(id: string, overrides: Partial<DownloadTask> = {}): DownloadTask {
  return { id, host: "example.com", url: `https://example.com/${id}`, format: "MP4", quality: "720p", ...overrides };
}

test("stale previews occupy slots until settlement, then refill from the latest queue", () => {
  const original = [task("removed"), task("retry"), task("relinked"), task("next")];
  const active = new Set(nextPreviewTasks(original, 10).map(previewKey));
  expect(active.size).toBe(3);
  const revised = task("retry", { previewRevision: 1 });
  const relinked = task("relinked", { url: "https://example.com/new" });
  const queue = [revised, relinked, original[3]];
  expect(nextPreviewTasks(queue, 3, active)).toEqual([]);
  active.delete(previewKey(original[0]));
  expect(nextPreviewTasks(queue, 3, active)).toEqual([revised]);
  active.add(previewKey(revised));
  active.delete(previewKey(original[1]));
  expect(nextPreviewTasks(queue, 3, active)).toEqual([relinked]);
});

test("preview selection skips in-flight and unavailable rows before filling slots", () => {
  const active = task("active");
  const queue = [active, task("empty", { url: "" }), task("missing", { needsLink: true }),
    task("done", { status: "completed" }), task("resolved", { previewResolved: true }), task("a"), task("b"), task("c")];
  expect(nextPreviewTasks(queue, 3, new Set([previewKey(active)]))).toEqual([task("a"), task("b")]);
});

test("bulk quality targets only visible selected editable videos", () => {
  const rows = [task("waiting"), task("failed", { status: "failed" }), task("audio", { format: "MP3", quality: undefined }),
    task("missing", { needsLink: true }), task("submitted", { submitted: true }), task("running", { status: "running" }),
    task("done", { status: "completed" }), task("cancelled", { status: "cancelled" })];
  const selected = new Set([...rows.map(({ id }) => id), "hidden"]);
  expect(selectedQualityIds([...rows, task("unselected")], selected)).toEqual(["waiting", "failed"]);
  expect(selectedQualityIds(rows.slice(2), selected)).toEqual([]);
  expect(selectedQualityIds(rows, new Set())).toEqual([]);
});
