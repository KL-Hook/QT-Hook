import { invoke } from "@tauri-apps/api/core";

const pendingCovers = new Map<string, Promise<ArrayBuffer>>();

function requestCover(videoId: string) {
  const pending = pendingCovers.get(videoId);
  if (pending) return pending;

  const request = invoke<ArrayBuffer>("get_youtube_cover", { videoId }).finally(() => {
    pendingCovers.delete(videoId);
  });
  pendingCovers.set(videoId, request);
  return request;
}

export function whenThumbnailVisible(element: Element, onVisible: () => void) {
  if (typeof IntersectionObserver === "undefined") return;

  let watching = true;
  const observer = new IntersectionObserver((entries) => {
    if (!watching || !entries[entries.length - 1]?.isIntersecting) return;
    stop();
    onVisible();
  });
  function stop() {
    if (!watching) return;
    watching = false;
    observer.disconnect();
  }
  observer.observe(element);
  return stop;
}

export function subscribeToNativeCover(videoId: string, onCover: (url: string) => void) {
  let disposed = false;
  let objectUrl: string | undefined;
  void requestCover(videoId).then((bytes) => {
    if (disposed) return;
    // Share the bytes, not the URL: each subscriber owns its own cleanup.
    objectUrl = URL.createObjectURL(new Blob([bytes], { type: "image/jpeg" }));
    onCover(objectUrl);
  }, () => {});
  return () => {
    disposed = true;
    if (objectUrl === undefined) return;
    URL.revokeObjectURL(objectUrl);
    objectUrl = undefined;
  };
}
