import { expect, test } from "bun:test";
import { completedResolution, effectiveQuality, formatDownloadSpeed, youtubeCovers, youtubeVideoId } from "../src/features/downloads/media";

test("the preview respects the resolution limit", () => {
  expect(effectiveQuality("720p", [1080, 360, 480])).toBe("480p");
  expect(effectiveQuality("720p", [1080])).toBeUndefined();
});

test("best quality and explicit resolution are supported", () => {
  expect(effectiveQuality("best", [360, 1080, 720])).toBe("1080p");
  expect(effectiveQuality("720p", [1080, 480], 1080)).toBe("1080p");
  expect(effectiveQuality("720p", [1080, 480], 2160)).toBe("480p");
});

test("youtubeVideoId recognizes the common youtube link shapes", () => {
  expect(youtubeVideoId("https://www.youtube.com/watch?v=dQw4w9WgXcQ")).toBe("dQw4w9WgXcQ");
  expect(youtubeVideoId("https://youtu.be/dQw4w9WgXcQ")).toBe("dQw4w9WgXcQ");
  expect(youtubeVideoId("https://m.youtube.com/shorts/dQw4w9WgXcQ")).toBe("dQw4w9WgXcQ");
  expect(youtubeVideoId("https://www.youtube.com/live/dQw4w9WgXcQ")).toBe("dQw4w9WgXcQ");
  expect(youtubeVideoId("https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ")).toBe("dQw4w9WgXcQ");
});

test("youtubeVideoId rejects non-video and malformed links", () => {
  expect(youtubeVideoId("https://www.youtube.com/feed/subscriptions")).toBeUndefined();
  expect(youtubeVideoId("https://example.com/watch?v=dQw4w9WgXcQ")).toBeUndefined();
  expect(youtubeVideoId("https://www.youtube.com/watch?v=short")).toBeUndefined();
  expect(youtubeVideoId("https://youtu.be/")).toBeUndefined();
  expect(youtubeVideoId("")).toBeUndefined();
  expect(youtubeVideoId("not a url")).toBeUndefined();
  expect(youtubeCovers("")).toEqual([]);
});

test("youtubeCovers builds fallback thumbnail URLs in order", () => {
  expect(youtubeCovers("https://youtu.be/dQw4w9WgXcQ")).toEqual([
    "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg",
    "https://i.ytimg.com/vi/dQw4w9WgXcQ/mqdefault.jpg",
    "https://i.ytimg.com/vi/dQw4w9WgXcQ/default.jpg",
  ]);
  expect(youtubeCovers("https://example.com/video")).toEqual([]);
});

test("completedResolution labels a known output height", () => {
  expect(completedResolution(720)).toBe("720p");
  expect(completedResolution(undefined)).toBeUndefined();
});

test("formatDownloadSpeed uses readable binary units and rejects invalid samples", () => {
  expect(formatDownloadSpeed(0)).toBe("0 B/s");
  expect(formatDownloadSpeed(512)).toBe("512 B/s");
  expect(formatDownloadSpeed(1536)).toBe("1.5 KB/s");
  expect(formatDownloadSpeed(5 * 1024 * 1024)).toBe("5 MB/s");
  expect(formatDownloadSpeed(2 * 1024 ** 3)).toBe("2 GB/s");
  expect(formatDownloadSpeed(null)).toBeUndefined();
  expect(formatDownloadSpeed(-1)).toBeUndefined();
  expect(formatDownloadSpeed(Number.NaN)).toBeUndefined();
});
