import { useCallback, useRef, useState, type Dispatch, type SubmitEvent, type SetStateAction } from "react";
import { invoke } from "@tauri-apps/api/core";
import { createTask, MAX_QUEUE_TASKS, parseDownloadUrl, type DownloadTask, type MediaType, type QualityKey } from "./queue";
import { isPlaylistCandidate, isStaleRequest, mergePlaylistWarnings, PLAYLIST_LIMIT, PLAYLIST_PAGE_SIZE, requiresPlaylist, type PlaylistEntry, type PlaylistPreview } from "./playlist";

export type LinkError = "invalidLink" | "duplicateLink" | "clipboardUnavailable" | "queueFull";

export type PlaylistError = "playlistAuth" | "playlistEmpty" | "playlistUnavailable" | "playlistLoadFailed";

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
  const [playlist, setPlaylist] = useState<PlaylistPreview | null>(null);
  const [playlistOpenState, setPlaylistOpenState] = useState(false);
  const [playlistLoading, setPlaylistLoading] = useState(false);
  const [playlistLoadingMore, setPlaylistLoadingMore] = useState(false);
  const [playlistError, setPlaylistError] = useState<PlaylistError>();
  const [playlistUrl, setPlaylistUrl] = useState<string>();
  // 每次重新解析时递增，弹窗据此重置选择；分页追加时保持不变。
  const [playlistKey, setPlaylistKey] = useState(0);
  // 单调递增的请求版本号：旧请求返回时若版本不匹配则丢弃，避免关闭弹窗或切换链接后旧结果回写。
  const playlistRequestRef = useRef(0);
  const loadMoreRequestRef = useRef(0);

  // 关闭弹窗时使进行中的解析/分页失效，并清理加载态，避免旧请求回来后重新打开或残留 spinner。
  const setPlaylistOpen = useCallback((open: boolean) => {
    setPlaylistOpenState(open);
    if (!open) {
      playlistRequestRef.current += 1;
      loadMoreRequestRef.current += 1;
      setPlaylistLoading(false);
      setPlaylistLoadingMore(false);
    }
  }, []);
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

  // 空间与 PGC 播放页是明确的列表页；普通视频只有多 P/合集时才弹窗。
  const probePlaylist = useCallback(async (url: URL) => {
    const required = requiresPlaylist(url);
    const request = playlistRequestRef.current + 1;
    playlistRequestRef.current = request;
    // 切换到新列表后，旧列表的「加载更多」结果也应丢弃。
    loadMoreRequestRef.current += 1;
    setPlaylist(null);
    setPlaylistError(undefined);
    setPlaylistUrl(url.href);
    setPlaylistLoading(true);
    setPlaylistOpen(true);
    try {
      const preview = await invoke<PlaylistPreview>("get_playlist_preview", { url: url.href, limit: PLAYLIST_LIMIT, start: 1 });
      if (isStaleRequest(request, playlistRequestRef.current)) return;
      if (required || preview.entries.length > 1 || preview.truncated) {
        setPlaylist(preview);
        setPlaylistKey((key) => key + 1);
        return;
      }
    } catch (error) {
      if (isStaleRequest(request, playlistRequestRef.current)) return;
      if (required) {
        // 明确列表页只在原弹窗显示错误，绝不静默加入单视频任务。
        const message = typeof error === "string" ? error : "";
        setPlaylistError(
          message === "playlist_empty" ? "playlistEmpty"
            : message === "playlist_empty_anonymous" || message.startsWith("download_auth_") ? "playlistAuth"
              : "playlistUnavailable",
        );
        return;
      }
      // Fall through to a single-video add.
    } finally {
      if (!isStaleRequest(request, playlistRequestRef.current)) {
        setPlaylistLoading(false);
      }
    }
    if (isStaleRequest(request, playlistRequestRef.current)) return;
    setPlaylistOpen(false);
    enqueue([url]);
    setLink("");
  }, [enqueue, setPlaylistOpen]);

  // 「加载更多」按页追加，而不是只放大前端的渲染条数。
  const loadMorePlaylist = useCallback(async () => {
    const start = playlist?.nextStart;
    if (!playlistUrl || !start || playlistLoadingMore) return;
    const request = loadMoreRequestRef.current + 1;
    loadMoreRequestRef.current = request;
    setPlaylistLoadingMore(true);
    setPlaylistError(undefined);
    try {
      const next = await invoke<PlaylistPreview>("get_playlist_preview", { url: playlistUrl, limit: PLAYLIST_PAGE_SIZE, start });
      if (isStaleRequest(request, loadMoreRequestRef.current)) return;
      setPlaylist((current) => {
        if (!current) return current;
        const seen = new Set(current.entries.map((entry) => entry.url));
        const added = next.entries.filter((entry) => {
          if (seen.has(entry.url)) return false;
          seen.add(entry.url);
          return true;
        });
        return {
          ...next,
          title: current.title,
          total: Math.max(current.total, next.total),
          warnings: mergePlaylistWarnings(current.warnings, next.warnings),
          entries: [...current.entries, ...added],
        };
      });
    } catch {
      if (isStaleRequest(request, loadMoreRequestRef.current)) return;
      setPlaylistError("playlistLoadFailed");
    } finally {
      if (!isStaleRequest(request, loadMoreRequestRef.current)) {
        setPlaylistLoadingMore(false);
      }
    }
  }, [playlist, playlistLoadingMore, playlistUrl]);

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
    if (native && isPlaylistCandidate(url)) {
      void probePlaylist(url);
      return;
    }
    enqueue([url]);
    setLink("");
  }, [enqueue, link, queue, native, probePlaylist]);

  const addPlaylistEntries = useCallback((entries: PlaylistEntry[]) => {
    const existing = new Set(queue.map((task) => task.url));
    const urls: URL[] = [];
    for (const entry of entries) {
      try {
        const url = parseDownloadUrl(entry.url);
        if (existing.has(url.href)) continue;
        existing.add(url.href);
        urls.push(url);
      } catch {
        continue;
      }
    }
    if (queue.length + urls.length > MAX_QUEUE_TASKS) {
      setLinkError("queueFull");
      return;
    }
    if (!urls.length) {
      setLinkError("duplicateLink");
      return;
    }
    enqueue(urls);
    setLink("");
    setPlaylistOpen(false);
  }, [enqueue, queue]);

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

  const retryPlaylist = useCallback(() => {
    if (!playlistUrl) return;
    try {
      void probePlaylist(parseDownloadUrl(playlistUrl));
    } catch {
      setPlaylistError("playlistUnavailable");
    }
  }, [playlistUrl, probePlaylist]);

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
    playlist,
    playlistOpen: playlistOpenState,
    setPlaylistOpen,
    playlistLoading,
    playlistLoadingMore,
    playlistError,
    playlistKey,
    loadMorePlaylist,
    retryPlaylist,
    addPlaylistEntries,
    pasteLink,
  };
}
