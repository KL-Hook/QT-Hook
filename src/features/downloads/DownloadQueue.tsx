import { ArrowRight, Ban, CircleAlert, CircleCheck, Clock3, Download, Layers, ListChecks, Trash2, X } from "lucide-react";
import { Button } from "@/components/ui/button";
import type { getDownloadMessages } from "@/lib/i18n";
import type { DownloadLabels } from "./messages";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { qualityOptions, queueFilters, type DownloadTask, type QualityKey, type QueueFilter } from "./queue";

const icons = { all: Layers, waiting: Clock3, running: Download, completed: CircleCheck, failed: CircleAlert, cancelled: Ban };

type QueueProps = {
  t: ReturnType<typeof getDownloadMessages>;
  labels: DownloadLabels;
  counts: Record<QueueFilter, number>;
  filter: QueueFilter;
  selecting: boolean;
  selectable: DownloadTask[];
  selectedIds: string[];
  onFilter: (filter: QueueFilter) => void;
  onToggleSelection: () => void;
  onSelectAll: (checked: boolean) => void;
  onRemoveSelected: () => void;
  canApplyQuality: boolean;
  onApplyQuality: (quality: QualityKey) => void;
  children: React.ReactNode;
  hasTasks: boolean;
  native: boolean;
  onAddTask: () => void;
  onShowAll: () => void;
};

export function DownloadQueue({ t, labels, counts, filter, selecting, selectable, selectedIds,
  onFilter, onToggleSelection, onSelectAll, onRemoveSelected, canApplyQuality, onApplyQuality, children, hasTasks, native, onAddTask, onShowAll }: QueueProps) {
  const allSelected = selectedIds.length > 0 && selectable.length === selectedIds.length;
  return (
    <section aria-label={t.queue} className="space-y-3">
      <div className="sticky top-0 z-10 flex items-center gap-2 bg-background/95 py-1 backdrop-blur supports-[backdrop-filter]:bg-background/85">
        <div role="group" aria-label={t.filter} className="flex min-w-0 flex-1 gap-1.5 overflow-x-auto [scrollbar-width:none] [&::-webkit-scrollbar]:hidden">
          {queueFilters.map((value) => {
            const Icon = icons[value];
            const label = value === "all" ? t.all : t[value];
            return (
              <button key={value} type="button" aria-pressed={filter === value} onClick={() => onFilter(value)} title={label}
                className="inline-flex shrink-0 items-center gap-1.5 rounded-full border bg-card px-2.5 py-1.5 text-xs text-muted-foreground hover:bg-accent focus-visible:outline-2 focus-visible:outline-ring aria-pressed:border-primary/45 aria-pressed:bg-accent aria-pressed:text-foreground">
                <Icon aria-hidden="true" className="size-3.5 shrink-0" />
                <span className="whitespace-nowrap">{label}</span>
                <span className="shrink-0 tabular-nums">{counts[value]}</span>
              </button>
            );
          })}
        </div>
        <Button type="button" variant={selecting ? "secondary" : "outline"} size="sm" aria-pressed={selecting}
          disabled={!counts.all && !selecting} onClick={onToggleSelection} className="shrink-0">
          {selecting ? <X aria-hidden="true" /> : <ListChecks aria-hidden="true" />}
          {selecting ? labels.exitSelection : labels.select}
        </Button>
      </div>
      {selecting && counts[filter] > 0 && <div className="flex flex-wrap items-center justify-between gap-2 rounded-md border bg-muted/45 px-3 py-2">
        <label className="flex items-center gap-2 text-xs">
          <input type="checkbox" className="size-4 accent-primary" checked={allSelected}
            ref={(input) => { if (input) input.indeterminate = selectedIds.length > 0 && !allSelected; }}
            disabled={!selectable.length} onChange={(event) => onSelectAll(event.target.checked)} />
          {labels.selectAll}
        </label>
        <div className="flex flex-wrap items-center gap-2">
          <Select disabled={!canApplyQuality} value={null} onValueChange={(value) => { if (value) onApplyQuality(value as QualityKey); }}>
            <SelectTrigger aria-label={t.bulkQuality} className="h-8 w-36 bg-background">
              <SelectValue placeholder={t.bulkQuality} />
            </SelectTrigger>
            <SelectContent>
              {qualityOptions.map((option) => <SelectItem key={option} value={option}>{t.qualityOptions[option]}</SelectItem>)}
            </SelectContent>
          </Select>
          <Button type="button" variant="destructive" size="sm" disabled={!selectedIds.length} onClick={onRemoveSelected}>
            <Trash2 aria-hidden="true" />{labels.deleteSelected}{selectedIds.length > 0 && ` (${selectedIds.length})`}
          </Button>
        </div>
      </div>}
      {counts[filter] > 0 ? <ul className="grid gap-2">{children}</ul> : (
        <div className="flex min-h-36 flex-col items-center justify-center gap-2 rounded-xl border border-dashed bg-card/40 p-5 text-center">
          <span className="grid size-10 place-items-center rounded-full bg-muted text-muted-foreground">
            {hasTasks ? <Layers aria-hidden="true" className="size-4" /> : <Download aria-hidden="true" className="size-4" />}
          </span>
          <p className="text-sm font-medium">{hasTasks ? labels.workspace.filterEmpty : labels.workspace.emptyHint}</p>
          {!hasTasks ? <button type="button" onClick={onAddTask} className="inline-flex items-center gap-1 text-xs font-medium text-sky-300 hover:text-sky-200 focus-visible:outline-2 focus-visible:outline-ring">
            {labels.workspace.addTask}<ArrowRight aria-hidden="true" className="size-3" />
          </button> : filter !== "all" && <button type="button" onClick={onShowAll} className="text-xs font-medium text-sky-300 hover:text-sky-200 focus-visible:outline-2 focus-visible:outline-ring">
            {labels.workspace.showAll}
          </button>}
          {!native && <p className="max-w-xs text-xs text-muted-foreground">{labels.workspace.desktopOnly}</p>}
        </div>
      )}
    </section>
  );
}
