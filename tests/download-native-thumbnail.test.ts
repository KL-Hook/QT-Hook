import { afterEach, beforeEach, expect, mock, spyOn, test } from "bun:test";
import { mockIPC } from "@tauri-apps/api/mocks";
import { subscribeToNativeCover, whenThumbnailVisible } from "../src/features/downloads/nativeThumbnail";

const videoId = "dQw4w9WgXcQ";
const otherVideoId = "abcdefghijk";
const bytes = new ArrayBuffer(4);
const element = {} as Element;
const windowDescriptor = Object.getOwnPropertyDescriptor(globalThis, "window");
const observerDescriptor = Object.getOwnPropertyDescriptor(globalThis, "IntersectionObserver");

class ObservedThumbnail {
  static current: ObservedThumbnail;
  observe = mock((_element: Element) => {});
  disconnect = mock(() => {});

  constructor(private callback: IntersectionObserverCallback) {
    ObservedThumbnail.current = this;
  }

  emit(...intersections: boolean[]) {
    this.callback(intersections.map((isIntersecting) => ({ isIntersecting }) as IntersectionObserverEntry),
      this as unknown as IntersectionObserver);
  }
}

function deferredCover() {
  let resolve!: (value: ArrayBuffer) => void;
  let reject!: (reason: Error) => void;
  const result = new Promise<ArrayBuffer>((accept, fail) => {
    resolve = accept;
    reject = fail;
  });
  return { result, resolve, reject };
}

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

function restoreGlobal(name: string, descriptor?: PropertyDescriptor) {
  if (descriptor) Object.defineProperty(globalThis, name, descriptor);
  else Reflect.deleteProperty(globalThis, name);
}

beforeEach(() => {
  Object.defineProperty(globalThis, "window", { configurable: true, value: {} });
  Object.defineProperty(globalThis, "IntersectionObserver", { configurable: true, value: ObservedThumbnail });
});

afterEach(() => {
  restoreGlobal("window", windowDescriptor);
  restoreGlobal("IntersectionObserver", observerDescriptor);
  mock.restore();
});

test("gates native requests on intersection, then stops observing", async () => {
  const command = mock(() => bytes);
  mockIPC(command);
  const onCover = mock((_url: string) => {});
  let unsubscribe: (() => void) | undefined;
  const stop = whenThumbnailVisible(element, () => {
    unsubscribe = subscribeToNativeCover(videoId, onCover);
  });
  const observer = ObservedThumbnail.current;
  expect(observer.observe).toHaveBeenCalledWith(element);
  observer.emit(false);
  observer.emit(true, false);
  expect(command).not.toHaveBeenCalled();
  observer.emit(true);
  observer.emit(true);
  expect(observer.disconnect).toHaveBeenCalledTimes(1);
  expect(command).toHaveBeenCalledTimes(1);
  expect(command).toHaveBeenCalledWith("get_youtube_cover", { videoId });
  await flush();
  expect(onCover).toHaveBeenCalledTimes(1);
  unsubscribe?.();
  stop?.();
});

test("ignores stale observer callbacks and does not request without observer support", () => {
  const onVisible = mock(() => {});
  const stop = whenThumbnailVisible(element, onVisible);
  const observer = ObservedThumbnail.current;
  stop?.();
  observer.emit(true);
  expect(observer.disconnect).toHaveBeenCalledTimes(1);
  Reflect.deleteProperty(globalThis, "IntersectionObserver");
  expect(whenThumbnailVisible(element, onVisible)).toBeUndefined();
  expect(onVisible).not.toHaveBeenCalled();
});

test("shares pending bytes by video ID and gives each subscriber its own Blob URL", async () => {
  const pending = deferredCover();
  const command = mock(() => pending.result);
  mockIPC(command);
  const createUrl = spyOn(URL, "createObjectURL");
  const revokeUrl = spyOn(URL, "revokeObjectURL");
  const first = mock((_url: string) => {});
  const second = mock((_url: string) => {});
  const other = mock((_url: string) => {});
  const unsubscribeFirst = subscribeToNativeCover(videoId, first);
  const unsubscribeSecond = subscribeToNativeCover(videoId, second);
  const unsubscribeOther = subscribeToNativeCover(otherVideoId, other);
  expect(command).toHaveBeenCalledTimes(2);
  expect(command).toHaveBeenNthCalledWith(1, "get_youtube_cover", { videoId });
  expect(command).toHaveBeenNthCalledWith(2, "get_youtube_cover", { videoId: otherVideoId });
  pending.resolve(bytes);
  await flush();
  expect(createUrl).toHaveBeenCalledTimes(3);
  const firstUrl = first.mock.calls[0][0];
  const secondUrl = second.mock.calls[0][0];
  expect(firstUrl).not.toBe(secondUrl);
  unsubscribeFirst();
  unsubscribeFirst();
  expect(revokeUrl.mock.calls).toEqual([[firstUrl]]);
  unsubscribeSecond();
  unsubscribeOther();
  expect(revokeUrl.mock.calls).toEqual([[firstUrl], [secondUrl], [other.mock.calls[0][0]]]);

  const unsubscribeNext = subscribeToNativeCover(videoId, first);
  expect(command).toHaveBeenCalledTimes(3);
  unsubscribeNext();
  await flush();
});

test("does not create a Blob URL for a disposed subscriber, even if another subscriber remains", async () => {
  const pending = deferredCover();
  const command = mock(() => pending.result);
  mockIPC(command);
  const createUrl = spyOn(URL, "createObjectURL");
  const disposed = mock((_url: string) => {});
  const active = mock((_url: string) => {});
  const unsubscribeDisposed = subscribeToNativeCover(videoId, disposed);
  unsubscribeDisposed();
  const unsubscribeActive = subscribeToNativeCover(videoId, active);
  expect(command).toHaveBeenCalledTimes(1);
  pending.resolve(bytes);
  await flush();
  expect(disposed).not.toHaveBeenCalled();
  expect(active).toHaveBeenCalledTimes(1);
  expect(createUrl).toHaveBeenCalledTimes(1);
  unsubscribeActive();
});

test("evicts rejected requests so a later subscriber can retry", async () => {
  const pending = deferredCover();
  const command = mock(() => pending.result).mockImplementationOnce(() => Promise.reject(new Error("failed")));
  mockIPC(command);
  const onCover = mock((_url: string) => {});
  const unsubscribeFailed = subscribeToNativeCover(videoId, onCover);
  await flush();
  expect(onCover).not.toHaveBeenCalled();
  unsubscribeFailed();

  const unsubscribeRetry = subscribeToNativeCover(videoId, onCover);
  expect(command).toHaveBeenCalledTimes(2);
  pending.resolve(bytes);
  await flush();
  expect(onCover).toHaveBeenCalledTimes(1);
  unsubscribeRetry();
});
