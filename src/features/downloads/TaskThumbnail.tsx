import { useEffect, useRef, useState } from "react";
import { FileVideo, Music2 } from "lucide-react";
import { isTauri } from "@tauri-apps/api/core";
import { youtubeCovers, youtubeVideoId } from "./media";
import { subscribeToNativeCover, whenThumbnailVisible } from "./nativeThumbnail";
import type { DownloadTask } from "./queue";

export function TaskThumbnail({ task }: { task: DownloadTask }) {
  const videoId = youtubeVideoId(task.url);
  return <Thumbnail key={JSON.stringify([task.id, videoId ?? task.url])} task={task} videoId={videoId} />;
}

function Thumbnail({ task, videoId }: { task: DownloadTask; videoId?: string }) {
  const element = useRef<HTMLDivElement>(null);
  const nativeSubscription = useRef<() => void>(undefined);
  const [loadedCover, setLoadedCover] = useState<string>();
  const [failedCovers, setFailedCovers] = useState<string[]>([]);
  const [nativeCover, setNativeCover] = useState<string>();
  const hasLoadedCover = !!loadedCover && !failedCovers.includes(loadedCover);
  const needsNativeCover = !hasLoadedCover && (!task.thumbnail || failedCovers.includes(task.thumbnail));

  useEffect(() => () => {
    nativeSubscription.current?.();
    nativeSubscription.current = undefined;
  }, []);

  useEffect(() => {
    if (!videoId || !needsNativeCover || nativeSubscription.current || !element.current || !isTauri()) return;
    return whenThumbnailVisible(element.current, () => {
      nativeSubscription.current = subscribeToNativeCover(videoId, setNativeCover);
    });
  }, [videoId, needsNativeCover]);

  // Keep a successfully displayed image when metadata or task state changes.
  const cover = [loadedCover, task.thumbnail, nativeCover, ...youtubeCovers(task.url)]
    .find((candidate) => candidate && !failedCovers.includes(candidate));
  let duration: string | undefined;
  if (task.duration && Number.isFinite(task.duration) && task.duration > 0) {
    const seconds = Math.floor(task.duration);
    const minutes = Math.floor(seconds / 60);
    duration = `${minutes}:${String(seconds % 60).padStart(2, "0")}`;
  }
  return (
    <div ref={element} className="relative grid aspect-video w-16 @md:w-24 shrink-0 place-items-center overflow-hidden rounded-lg bg-muted text-muted-foreground">
      {cover ? (
        <img src={cover} alt="" className="size-full object-cover" loading="lazy"
          referrerPolicy="no-referrer"
          onLoad={() => setLoadedCover(cover)}
          onError={() => setFailedCovers((current) => current.includes(cover) ? current : [...current, cover])} />
      ) : task.quality ? <FileVideo aria-hidden="true" className="size-6" /> : <Music2 aria-hidden="true" className="size-6" />}
      {duration && <span className="absolute right-1 bottom-1 rounded bg-black/75 px-1 text-xs text-white tabular-nums">{duration}</span>}
    </div>
  );
}
