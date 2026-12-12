import type { TaskEvent } from "./queue";

const PROGRESS_FLUSH_MS = 50;

export type DownloadEventSink = (event: TaskEvent) => void;

/** Schedules a flush callback; returns a function that cancels it. Injectable for tests. */
export type Scheduler = (flush: () => void) => () => void;

const defaultScheduler: Scheduler = (flush) => {
  const handle = setTimeout(flush, PROGRESS_FLUSH_MS);
  return () => clearTimeout(handle);
};

/**
 * Coalesces rapid "running" progress events into a single state update per window while
 * keeping terminal events (completed / failed / cancelled) immediate. A terminal event
 * always flushes any buffered progress for the same task first, so ordering (progress
 * before completion) is preserved and the latest percentage is never lost.
 */
export function createProgressCoalescer(
  apply: DownloadEventSink,
  scheduler: Scheduler = defaultScheduler,
) {
  const latest = new Map<string, number>();
  let cancel: (() => void) | null = null;
  let disposed = false;

  function flush() {
    if (cancel !== null) {
      cancel();
      cancel = null;
    }
    if (disposed) {
      latest.clear();
      return;
    }
    for (const [id, percent] of latest) {
      apply({ id, status: "running", percent });
    }
    latest.clear();
  }

  function enqueue(event: TaskEvent) {
    if (disposed) {
      apply(event);
      return;
    }
    if (event.status === "running") {
      latest.set(event.id, event.percent);
      if (cancel === null) {
        cancel = scheduler(flush);
      }
      return;
    }
    // Terminal event: emit buffered progress first, then the terminal event itself.
    flush();
    apply(event);
  }

  function dispose() {
    disposed = true;
    if (cancel !== null) {
      cancel();
      cancel = null;
    }
    // Drop still-buffered progress: the batch is finished and terminal results already won.
    latest.clear();
  }

  return { enqueue, flush, dispose };
}
