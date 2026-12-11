import { useCallback, useState, type Dispatch, type SubmitEvent, type SetStateAction } from "react";
import { invoke } from "@tauri-apps/api/core";
import { createTask, MAX_QUEUE_TASKS, parseDownloadUrl, type DownloadTask, type MediaType, type QualityKey } from "./queue";

export type LinkError = "invalidLink" | "duplicateLink" | "clipboardUnavailable" | "queueFull";

type UseDownloadComposerOptions = {
  queue: DownloadTask[];
  setQueue: Dispatch<SetStateAction<DownloadTask[]>>;
  native: boolean;
  onEnqueued: () => void;
};

/** 链接输入、媒体预设与入队逻辑。 */
export function useDownloadComposer({ queue, setQueue, native, onEnqueued }: UseDownloadComposerOptions) {
  const [link, setLink] = useState("");
  const [linkError, setLinkError] = useState<LinkError>();
  const [mode, setMode] = useState<MediaType>("video");
  const [quality, setQuality] = useState<QualityKey>("1080p");
  const [videoFormat, setVideoFormat] = useState("MP4");
  const [audioFormat, setAudioFormat] = useState("MP3");
  const format = mode === "video" ? videoFormat : audioFormat;

  const enqueue = useCallback((urls: URL[]) => {
    const tasks = urls.map((url) => createTask(url, format, mode === "video" ? quality : undefined));
    setQueue((current) => [...current, ...tasks]);
    setLinkError(undefined);
    onEnqueued();
  }, [format, mode, quality, setQueue, onEnqueued]);

  const changeLink = useCallback((value: string) => {
    setLink(value);
    setLinkError(undefined);
  }, []);

  // 预设只影响之后添加的链接，已入队任务保留各自的分辨率选择。
  const changeQuality = useCallback((value: QualityKey) => {
    setQuality(value);
  }, []);

  const addLink = useCallback((event: SubmitEvent<HTMLFormElement>) => {
    event.preventDefault();
    let url: URL;
    try {
      url = parseDownloadUrl(link);
    } catch {
      setLinkError("invalidLink");
      return;
    }
    if (queue.some((task) => task.url === url.href)) {
      setLinkError("duplicateLink");
      return;
    }
    if (queue.length >= MAX_QUEUE_TASKS) {
      setLinkError("queueFull");
      return;
    }
    enqueue([url]);
    setLink("");
  }, [enqueue, link, queue]);

  const pasteLink = useCallback(async () => {
    try {
      const value = native ? await invoke<string>("paste_download_link") : await navigator.clipboard.readText();
      if (!value.trim()) return false;
      setLink(value.trim());
      setLinkError(undefined);
      return true;
    } catch {
      setLinkError("clipboardUnavailable");
      return false;
    }
  }, [native]);

  return {
    link,
    linkError,
    mode,
    quality,
    format,
    videoFormat,
    audioFormat,
    setMode,
    setVideoFormat,
    setAudioFormat,
    changeLink,
    changeQuality,
    addLink,
    enqueue,
    pasteLink,
  };
}
