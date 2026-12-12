import { describe, expect, test } from "bun:test";
import {
  isBilibiliBangumi,
  isBilibiliSpace,
  isPlaylistCandidate,
  isStaleRequest,
  mergePlaylistWarnings,
  requiresPlaylist,
} from "../src/features/downloads/playlist";

describe("playlist request staleness", () => {
  test("discards an older response after a newer request starts", () => {
    expect(isStaleRequest(1, 2)).toBe(true);
  });

  test("keeps the matching request", () => {
    expect(isStaleRequest(2, 2)).toBe(false);
  });

  test("closing the dialog bumps the current version and invalidates in-flight work", () => {
    expect(isStaleRequest(3, 4)).toBe(true);
  });
});

describe("playlist warning merge", () => {
  test("preserves order across pages and tolerates undefined sides", () => {
    expect(mergePlaylistWarnings(["a"], ["b"])).toEqual(["a", "b"]);
    expect(mergePlaylistWarnings(undefined, ["b"])).toEqual(["b"]);
    expect(mergePlaylistWarnings(["a"], undefined)).toEqual(["a"]);
    expect(mergePlaylistWarnings(undefined, undefined)).toEqual([]);
  });
});

describe("playlist url classification", () => {
  test("requires playlist import for space and PGC pages", () => {
    expect(requiresPlaylist(new URL("https://space.bilibili.com/8019404/lists"))).toBe(true);
    expect(requiresPlaylist(new URL("https://www.bilibili.com/bangumi/play/ep3854827"))).toBe(true);
    expect(requiresPlaylist(new URL("https://www.bilibili.com/video/BV1aeyjzFEkp"))).toBe(false);
  });

  test("classifies bilibili candidates", () => {
    expect(isBilibiliSpace(new URL("https://space.bilibili.com/8019404/video"))).toBe(true);
    expect(isBilibiliBangumi(new URL("https://www.bilibili.com/bangumi/play/ss28747"))).toBe(true);
    expect(isPlaylistCandidate(new URL("https://www.youtube.com/watch?v=x"))).toBe(false);
  });
});
