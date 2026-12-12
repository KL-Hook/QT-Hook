export type PlaylistEntry = {
  index: number;
  id: string;
  title: string;
  url: string;
  duration?: number;
};

export type PlaylistPreview = {
  title: string;
  total: number;
  truncated: boolean;
  /** 下一页起始序号，缺省表示列表已取完。 */
  nextStart?: number;
  /** 当前正在观看的条目，例如 bangumi/play/ep... 中的 ep id。 */
  focusId?: string;
  /** 非致命告警，例如部分合集补全失败、条目不完整等。 */
  warnings?: string[];
  entries: PlaylistEntry[];
};

/** 首次解析的条数上限，后续「加载更多」按 PLAYLIST_PAGE_SIZE 分页追加。 */
export const PLAYLIST_LIMIT = 100;
export const PLAYLIST_PAGE_SIZE = 50;

/** Only Bilibili multi-page videos, collections and series trigger a playlist probe. */
export function isPlaylistCandidate(url: URL) {
  return /(^|\.)bilibili\.com$/i.test(url.hostname);
}

/** UP 主空间投稿：空列表/风控时不能退回单视频添加，需提示配置 Cookie。 */
export function isBilibiliSpace(url: URL) {
  if (!isPlaylistCandidate(url)) return false;
  const segments = url.pathname.split("/").filter(Boolean);
  const mid = url.hostname.startsWith("space.") ? segments[0] : segments[0] === "space" ? segments[1] : undefined;
  return Boolean(mid && /^\d+$/.test(mid));
}

/** 番剧、电影等 PGC 播放页按整季导入，包括只有一集的电影。 */
export function isBilibiliBangumi(url: URL) {
  return isPlaylistCandidate(url) && /^\/bangumi\/play\/(ss|ep)\d+/i.test(url.pathname);
}

/** 明确的列表页只允许列表导入，失败或仅一条时也不能退化成单视频任务。 */
export function requiresPlaylist(url: URL) {
  return isBilibiliSpace(url) || isBilibiliBangumi(url);
}

export function formatDuration(seconds?: number) {
  if (!seconds || !Number.isFinite(seconds) || seconds <= 0) return "";
  const total = Math.round(seconds);
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  const rest = total % 60;
  return hours > 0
    ? `${hours}:${String(minutes).padStart(2, "0")}:${String(rest).padStart(2, "0")}`
    : `${minutes}:${String(rest).padStart(2, "0")}`;
}

/** 判断一次请求是否已被更新的请求或关闭操作取代，用于丢弃旧响应。 */
export function isStaleRequest(request: number, current: number): boolean {
  return request !== current;
}

/** 合并跨页的非致命告警，保持出现顺序。 */
export function mergePlaylistWarnings(current: string[] | undefined, next: string[] | undefined): string[] {
  return [...(current ?? []), ...(next ?? [])];
}
