import type { InstallProgress } from "./types";

type ProgressRowProps = {
  progress?: InstallProgress;
  downloading: string;
  extracting: string;
  verifying: string;
  busy: string;
};

export function ProgressRow({ progress, downloading, extracting, verifying, busy }: ProgressRowProps) {
  if (progress?.phase === "downloading" || progress?.phase === "downloading_unknown") {
    const percent = progress.phase === "downloading" ? progress.percent : undefined;
    return <div className="space-y-1 text-xs text-muted-foreground">
      <div className="flex justify-between gap-2">
        <span>{downloading}</span>
        {percent !== undefined && <span className="tabular-nums">{percent}%</span>}
      </div>
      <progress aria-label={downloading} value={percent} max={100} className="block h-2 w-full accent-primary" />
    </div>;
  }
  return <div role="status" className="text-xs text-muted-foreground">
    {progress?.phase === "extracting" ? extracting : progress?.phase === "verifying" ? verifying : busy}
  </div>;
}
