import { describe, expect, test } from "bun:test";
import { createProgressCoalescer, type Scheduler } from "../src/features/downloads/eventCoalescer";
import type { TaskEvent } from "../src/features/downloads/queue";

function harness() {
  const calls: TaskEvent[] = [];
  let pending: (() => void) | null = null;
  let cancelled = 0;
  const scheduler: Scheduler = (flush) => {
    pending = flush;
    return () => {
      cancelled += 1;
      pending = null;
    };
  };
  const coalescer = createProgressCoalescer((event) => calls.push(event), scheduler);
  return {
    calls,
    cancelled: () => cancelled,
    tick() {
      const fn = pending;
      pending = null;
      fn?.();
    },
    coalescer,
  };
}

describe("progress coalescer", () => {
  test("buffers running events and applies only the latest percent on flush", () => {
    const { calls, tick, coalescer } = harness();
    coalescer.enqueue({ id: "a", status: "running", percent: 10, speed: 512 });
    coalescer.enqueue({ id: "a", status: "running", percent: 25, speed: 1024 });
    coalescer.enqueue({ id: "b", status: "running", percent: 5 });
    expect(calls).toEqual([]);
    tick();
    expect(calls).toEqual([
      { id: "a", status: "running", percent: 25, speed: 1024 },
      { id: "b", status: "running", percent: 5 },
    ]);
  });

  test("schedules a single flush no matter how many running events arrive", () => {
    const { calls, tick, coalescer, cancelled } = harness();
    for (let percent = 0; percent < 10; percent += 1) {
      coalescer.enqueue({ id: "a", status: "running", percent });
    }
    tick();
    expect(calls).toEqual([{ id: "a", status: "running", percent: 9 }]);
    // The scheduled flush was consumed exactly once.
    expect(cancelled()).toBe(1);
    // A second tick with nothing pending stays a no-op.
    tick();
    expect(calls.length).toBe(1);
  });

  test("a completed event flushes buffered progress first, then applies immediately", () => {
    const { calls, coalescer } = harness();
    coalescer.enqueue({ id: "a", status: "running", percent: 40 });
    coalescer.enqueue({ id: "a", status: "completed", path: "/x", outputAvailable: true });
    expect(calls).toEqual([
      { id: "a", status: "running", percent: 40 },
      { id: "a", status: "completed", path: "/x", outputAvailable: true },
    ]);
  });

  test("failed and cancelled events also flush progress before applying", () => {
    const { calls, coalescer } = harness();
    coalescer.enqueue({ id: "a", status: "running", percent: 30 });
    coalescer.enqueue({ id: "a", status: "failed", error: "boom" });
    coalescer.enqueue({ id: "b", status: "running", percent: 10 });
    coalescer.enqueue({ id: "b", status: "cancelled" });
    expect(calls).toEqual([
      { id: "a", status: "running", percent: 30 },
      { id: "a", status: "failed", error: "boom" },
      { id: "b", status: "running", percent: 10 },
      { id: "b", status: "cancelled" },
    ]);
  });

  test("an explicit flush applies the latest buffered progress", () => {
    const { calls, coalescer } = harness();
    coalescer.enqueue({ id: "a", status: "running", percent: 12 });
    coalescer.flush();
    expect(calls).toEqual([{ id: "a", status: "running", percent: 12 }]);
  });

  test("dispose cancels the scheduled flush and drops buffered progress", () => {
    const { calls, coalescer, cancelled } = harness();
    coalescer.enqueue({ id: "a", status: "running", percent: 7 });
    coalescer.dispose();
    expect(calls).toEqual([]);
    expect(cancelled()).toBe(1);
    // After disposal, terminal events still pass through directly.
    coalescer.enqueue({ id: "a", status: "completed", path: "/y", outputAvailable: false });
    expect(calls).toEqual([
      { id: "a", status: "completed", path: "/y", outputAvailable: false },
    ]);
  });
});
