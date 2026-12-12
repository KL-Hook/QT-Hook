import { memo, useState } from "react";
import { Ban, FolderOpen, RotateCw, Trash2, X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import type { getDownloadMessages } from "@/lib/i18n";
import { completedResolution, effectiveQuality, formatDownloadSpeed } from "./media";
import type { DownloadLabels } from "./messages";
import { canChangeResolution, canOpenTaskFolder, canRemoveTask, parseDownloadUrl, taskStatus, type DownloadTask } from "./queue";
import { TaskThumbnail } from "./TaskThumbnail";

const statusColors = {
  waiting: "text-muted-foreground",
  running: "text-sky-300",
  completed: "text-emerald-300",
  failed: "text-destructive",
  cancelled: "text-muted-foreground",
};

type TaskCardProps = {
  task: DownloadTask;
  t: ReturnType<typeof getDownloadMessages>;
  labels: DownloadLabels;
  native: boolean;
  selecting: boolean;
  selected: boolean;
  cancelling: boolean;
  actionError?: string;
  onSelect: (id: string, checked: boolean) => void;
  onResolution: (id: string, height: number | undefined, formatId?: string) => void;
  onRetryPreview: (id: string) => void;
  onRetry: (id: string) => void;
  onAuth: () => void;
  onOpenFolder: (task: DownloadTask) => void;
  onReplaceLink?: (id: string, url: URL) => boolean;
  onCancel: (id: string) => void;
  onRemove: (id: string) => void;
};

export const TaskCard = memo(function TaskCard({
  task, t, labels, native, selecting, selected, cancelling, actionError,
  onSelect, onResolution, onRetryPreview, onRetry, onAuth, onOpenFolder, onReplaceLink, onCancel, onRemove,
}: TaskCardProps) {
  const [linkError, setLinkError] = useState(false);
  const status = taskStatus(task);
  const removable = canRemoveTask(task);
  const title = task.title ?? (task.url || task.host || labels.relink.label);
  const progress = task.progress ?? 0;
  const downloadSpeed = formatDownloadSpeed(task.speed);
  const formatOptions = task.formats?.filter((format) => task.format.toLowerCase() === "mkv"
    || !format.ext || format.ext === task.format.toLowerCase());
  const options = formatOptions?.length ? formatOptions : undefined;
  const selectedFormat = task.selectedFormatId
    ? task.formats?.find((format) => format.id === task.selectedFormatId)
    : task.formats?.find((format) => format.height === task.selectedHeight);
  const resolution = status === "completed" ? completedResolution(task.outputHeight)
    : selectedFormat?.label ?? (task.heights?.length ? effectiveQuality(task.quality, task.heights, task.selectedHeight) : undefined);
  const canChooseResolution = canChangeResolution(task) && Boolean(options?.length || task.heights?.length);
  const resolutionValue = selectedFormat && options ? `id:${selectedFormat.id}`
    : options ? "auto" : task.selectedHeight !== undefined ? `${task.selectedHeight}p` : "auto";
  const canPreview = native && canChangeResolution(task) && !task.heights?.length;
  const preset = task.quality === "best" ? t.qualityOptions.best : task.quality && `≤ ${task.quality}`;
  const removeLabel = status === "completed" ? labels.close : labels.remove;
  const cancelLabel = cancelling ? labels.cancelling : labels.cancelDownload;

  return (
    <li className="[content-visibility:auto] [contain-intrinsic-block-size:auto_64px] flex min-w-0 flex-col rounded-lg border bg-card px-2.5 py-3 data-[selected=true]:border-primary/55 @md:px-3" data-selected={selected && removable}>
      <div className="flex min-w-0 items-start gap-2.5 @md:gap-3">
        {selecting && <input type="checkbox" className="mt-2 size-4 shrink-0 accent-primary disabled:opacity-40"
          aria-label={`${labels.selectTask} · ${title}`} checked={selected && removable} disabled={!removable}
          onChange={(event) => onSelect(task.id, event.target.checked)} />}
        <TaskThumbnail task={task} />
        <div className="min-w-0 flex-1">
          <div className="flex min-w-0 items-start gap-2">
            <p className="min-w-0 flex-1 truncate text-sm font-medium" title={title}>{title}</p>
            <span className={`inline-flex shrink-0 items-center gap-1 rounded-full bg-muted/70 px-1.5 py-0.5 text-xs font-medium ${statusColors[status]}`}>
              <span className="size-1.5 shrink-0 rounded-full bg-current" aria-hidden="true" />
              {cancelling ? labels.cancelling : t[status]}
            </span>
          </div>
          {task.outputPath && <p className="mt-0.5 truncate text-xs text-muted-foreground" title={task.outputPath}>{task.outputPath.split(/[\\/]/).pop()}</p>}
          <div className="mt-1.5 flex flex-wrap items-center gap-x-2.5 gap-y-1 text-xs text-muted-foreground">
            <span className="min-w-0 truncate" title={task.host}>{task.host.replace(/^www\./, "")}</span>
            <span className="rounded bg-muted px-1.5 py-0.5 text-foreground/80">{task.format}</span>
            {canChooseResolution ? (
              <Select value={resolutionValue} onValueChange={(value) => {
                if (!value) return;
                if (value === "auto") onResolution(task.id, undefined, undefined);
                else if (value.startsWith("id:")) {
                  const format = options?.find((item) => `id:${item.id}` === value);
                  if (format) onResolution(task.id, format.height, format.id);
                } else onResolution(task.id, Number(value.slice(0, -1)), undefined);
              }}>
                <SelectTrigger aria-label={`${t.quality} · ${title}`} className="h-6 min-w-16 px-1.5 text-xs tabular-nums"><SelectValue /></SelectTrigger>
                <SelectContent>
                  <SelectItem value="auto">{!selectedFormat && resolution && task.selectedHeight === undefined ? `${labels.workspace.autoQuality} · ${resolution}` : labels.workspace.autoQuality}</SelectItem>
                  {options
                    ? options.map((format) => <SelectItem key={format.id} value={`id:${format.id}`}>{format.label}</SelectItem>)
                    : task.heights?.map((height) => <SelectItem key={height} value={`${height}p`}>{height}p</SelectItem>)}
                </SelectContent>
              </Select>
            ) : resolution ? <span className="tabular-nums">{resolution}</span>
              : status !== "completed" && preset && <span className="tabular-nums" title={labels.workspace.qualityLimit}>{preset}</span>}
            {canPreview && (task.previewResolved ? (
              <Button type="button" variant="ghost" size="xs" className="max-w-full px-1.5" onClick={() => task.previewNeedsAuth ? onAuth() : onRetryPreview(task.id)}
                title={task.previewNeedsAuth ? labels.qualityNeedsAuth : labels.qualityUnavailable}>
                <span className="truncate">{task.previewNeedsAuth ? labels.qualityNeedsAuth : labels.retryQuality}</span>
              </Button>
            ) : <span>{labels.checkingQuality}</span>)}
          </div>
          {status === "failed" && <p className="mt-1.5 text-xs text-destructive">{labels.downloadError(task.error ?? "download_failed")}</p>}
          {actionError && <p role="alert" className="mt-1.5 text-xs text-destructive">{actionError}</p>}
        </div>
        <div className="flex shrink-0 flex-col items-center gap-1 @md:flex-row">
          {native && status === "failed" && !task.submitted && (
            <Button type="button" variant="ghost" size="icon-sm" title={labels.retryDownload} aria-label={labels.retryDownload}
              onClick={() => onRetry(task.id)}><RotateCw aria-hidden="true" /></Button>
          )}
          {native && canOpenTaskFolder(task) && (
            <Button type="button" variant="ghost" size="icon-sm" title={labels.folder} aria-label={labels.folder} onClick={() => onOpenFolder(task)}>
              <FolderOpen aria-hidden="true" />
            </Button>
          )}
          {task.submitted && native && (
            <Button type="button" variant="ghost" size="icon-sm" title={cancelLabel} aria-label={cancelLabel}
              disabled={cancelling} onClick={() => onCancel(task.id)}><Ban aria-hidden="true" /></Button>
          )}
          {removable && !selecting && (
            <Button type="button" variant="ghost" size="icon-sm" title={removeLabel} aria-label={removeLabel} onClick={() => onRemove(task.id)}>
              {status === "completed" ? <X aria-hidden="true" /> : <Trash2 aria-hidden="true" />}
            </Button>
          )}
        </div>
      </div>
      {task.needsLink && status !== "completed" && onReplaceLink && (
        <form className="mt-2 flex flex-wrap items-center gap-2" onSubmit={(event) => {
          event.preventDefault();
          const value = new FormData(event.currentTarget).get("link");
          try {
            setLinkError(!onReplaceLink(task.id, parseDownloadUrl(String(value ?? ""))));
          } catch {
            setLinkError(true);
          }
        }}>
          <input name="link" aria-label={labels.relink.label} placeholder={labels.relink.label}
            aria-invalid={linkError} autoComplete="off" required className="min-w-0 flex-1 rounded border bg-background px-2 py-1 text-xs" />
          <Button type="submit" size="xs" variant="outline">{labels.relink.save}</Button>
          {linkError && <p role="alert" className="basis-full text-xs text-destructive">{labels.relink.invalid}</p>}
        </form>
      )}
      {status === "running" && (
        <div className="mt-2.5 flex items-center gap-2">
          <div role="progressbar" aria-label={title} aria-valuenow={progress} className="h-1.5 min-w-0 flex-1 overflow-hidden rounded-full bg-muted">
            <div className="h-full rounded-full bg-sky-400 motion-safe:transition-[width]" style={{ width: `${progress}%` }} />
          </div>
          <span className="text-xs tabular-nums text-muted-foreground" aria-hidden="true">{progress}%</span>
          {downloadSpeed && <span className="w-20 text-right text-xs tabular-nums text-muted-foreground" title={labels.downloadSpeed}>{downloadSpeed}</span>}
        </div>
      )}
    </li>
  );
});
