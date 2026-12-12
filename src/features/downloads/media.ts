export function youtubeVideoId(value: string): string | undefined {
  let url: URL;
  try {
    url = new URL(value);
  } catch {
    // Tasks restored as needsLink intentionally have an empty URL and no cover.
    return undefined;
  }
  const host = url.hostname.replace(/^(www\.|m\.)/, "");
  const [, kind, pathId] = url.pathname.split("/");
  const id = host === "youtu.be" ? kind
    : host === "youtube.com" || host === "youtube-nocookie.com"
      ? kind === "watch" ? url.searchParams.get("v") : ["shorts", "live", "embed"].includes(kind) ? pathId : null
      : null;
  return id && /^[\w-]{11}$/.test(id) ? id : undefined;
}

export function youtubeCovers(value: string): string[] {
  const id = youtubeVideoId(value);
  if (!id) return [];
  return ["hqdefault", "mqdefault", "default"].map((quality) => `https://i.ytimg.com/vi/${id}/${quality}.jpg`);
}

export function effectiveQuality(requested: string | undefined, heights: number[] | undefined, selectedHeight?: number): string | undefined {
  if (!requested || !heights?.length) return requested;
  if (selectedHeight !== undefined && heights.includes(selectedHeight)) return `${selectedHeight}p`;
  const target = Number(requested.slice(0, -1));
  const available = requested === "best" || !Number.isFinite(target)
    ? heights : heights.filter((height) => height <= target);
  return available.length ? `${Math.max(...available)}p` : undefined;
}

export function completedResolution(outputHeight?: number): string | undefined {
  return outputHeight ? `${outputHeight}p` : undefined;
}

export function formatDownloadSpeed(bytesPerSecond?: number | null): string | undefined {
  if (bytesPerSecond === undefined || bytesPerSecond === null
    || !Number.isFinite(bytesPerSecond) || bytesPerSecond < 0) return undefined;
  const units = ["B/s", "KB/s", "MB/s", "GB/s"] as const;
  let value = bytesPerSecond;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const formatted = unit === 0 || value >= 100 ? String(Math.round(value)) : value.toFixed(1).replace(/\.0$/, "");
  return `${formatted} ${units[unit]}`;
}
