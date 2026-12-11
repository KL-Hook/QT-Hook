export type BundledStatus = { status: "checking" | "missing" | "unavailable" } | { status: "ready"; version: string };

export type InstallProgress = { phase: "downloading"; percent: number } | { phase: "downloading_unknown" | "verifying" | "extracting" };

export type Channel = "bundled" | "stable";
export type YtdlpStatus = Record<Channel, BundledStatus> & { selected: Channel };

export type Dependency = "ytdlp" | "ffmpeg";
export type Source = "managed" | "bundled" | "system";
export type BinaryStatus =
  | { status: "missing" }
  | { status: "unavailable"; path: string }
  | { status: "ready"; path: string; version: string };
export type SystemStatus = { source: Source; system: BinaryStatus; managed?: BinaryStatus; bundled?: BinaryStatus };
