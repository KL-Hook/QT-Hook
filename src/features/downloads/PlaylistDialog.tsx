import { useEffect, useMemo, useRef, useState } from "react";
import { LoaderCircle } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Sheet, SheetClose, SheetContent, SheetDescription, SheetFooter, SheetHeader, SheetTitle } from "@/components/ui/sheet";
import type { getDownloadMessages } from "@/lib/i18n";
import { formatDuration, type PlaylistEntry, type PlaylistPreview } from "./playlist";
import type { PlaylistError } from "./useDownloadComposer";

type PlaylistDialogProps = {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  t: ReturnType<typeof getDownloadMessages>;
  preview: PlaylistPreview | null;
  loading: boolean;
  loadingMore: boolean;
  error?: PlaylistError;
  resetKey: number;
  onAdd: (entries: PlaylistEntry[]) => void;
  onLoadMore: () => void;
  onRetry: () => void;
};

export function PlaylistDialog({ open, onOpenChange, t, preview, loading, loadingMore, error, resetKey, onAdd, onLoadMore, onRetry }: PlaylistDialogProps) {
  const [selected, setSelected] = useState<Set<number>>(new Set());
  const [visibleCount, setVisibleCount] = useState(50);
  const entries = useMemo(() => preview?.entries ?? [], [preview]);
  const focusedEntry = useMemo(() => entries.find((entry) => entry.id === preview?.focusId), [entries, preview?.focusId]);
  const lastReset = useRef(resetKey);
  const focusedReset = useRef<number | null>(null);
  const rowRefs = useRef(new Map<number, HTMLLIElement>());

  // 当前集链接只默认选择当前集并展开到其位置；普通列表仍默认全选。
  useEffect(() => {
    if (lastReset.current === resetKey) return;
    lastReset.current = resetKey;
    if (focusedEntry) {
      setSelected(new Set([focusedEntry.index]));
      setVisibleCount(Math.max(50, Math.ceil(focusedEntry.index / 50) * 50));
    } else {
      setSelected(new Set(entries.map((entry) => entry.index)));
      setVisibleCount(50);
    }
  }, [entries, resetKey, focusedEntry]);

  // 等目标行实际渲染后再滚动，避免第 200 集之后的条目尚未挂载。
  useEffect(() => {
    if (!focusedEntry || focusedReset.current === resetKey || focusedEntry.index > visibleCount) return;
    focusedReset.current = resetKey;
    rowRefs.current.get(focusedEntry.index)?.scrollIntoView({ block: "center" });
  }, [focusedEntry, resetKey, visibleCount]);

  function toggle(index: number) {
    setSelected((current) => {
      const next = new Set(current);
      if (next.has(index)) next.delete(index);
      else next.add(index);
      return next;
    });
  }

  const chosen = entries.filter((entry) => selected.has(entry.index));
  const visibleEntries = entries.slice(0, visibleCount);

  return (
    <Sheet open={open} onOpenChange={onOpenChange}>
      <SheetContent
        side="center"
        showCloseButton={false}
        overlayClassName="bg-black/45 supports-backdrop-filter:backdrop-blur-none"
        className="inset-0 m-auto h-fit max-h-[calc(100dvh-2rem)] w-[calc(100%-2rem)] max-w-xl overflow-hidden rounded-2xl border transition-opacity data-[side=center]:top-0 data-[side=center]:left-0 data-[side=center]:translate-none"
      >
        <div className="flex min-h-0 flex-col">
          <SheetHeader className="shrink-0 text-left">
            <SheetTitle>{t.playlist}</SheetTitle>
            <SheetDescription>{preview?.title ?? t.playlistLoading}</SheetDescription>
          </SheetHeader>
          <div className="min-h-48 max-h-[55dvh] overflow-y-auto scroll-pb-3 px-4 pt-2 pb-3">
            {loading ? (
              <p className="flex items-center gap-2 px-2 py-3 text-sm text-muted-foreground">
                <LoaderCircle className="size-4 motion-safe:animate-spin" aria-hidden="true" />{t.playlistLoading}
              </p>
            ) : (
              <ul className="space-y-1">
                {visibleEntries.map((entry) => (
                  <li key={entry.index} ref={(node) => {
                    if (node) rowRefs.current.set(entry.index, node);
                    else rowRefs.current.delete(entry.index);
                  }}>
                    <label className={`flex cursor-pointer items-start gap-2 rounded-lg px-2 py-1.5 text-sm hover:bg-muted ${focusedEntry?.index === entry.index ? "bg-accent ring-1 ring-ring" : ""}`}>
                      <input type="checkbox" aria-label={entry.title} checked={selected.has(entry.index)}
                        onChange={() => toggle(entry.index)} className="mt-1 size-4 shrink-0" />
                      <span className="shrink-0 text-xs tabular-nums text-muted-foreground">{entry.index}</span>
                      <span className="min-w-0 flex-1 break-words">{entry.title}</span>
                      <span className="shrink-0 text-xs tabular-nums text-muted-foreground">{formatDuration(entry.duration)}</span>
                    </label>
                  </li>
                ))}
              </ul>
            )}
            {!loading && preview?.nextStart !== undefined && (
              <Button type="button" variant="ghost" size="sm" className="mt-1 w-full" disabled={loadingMore} onClick={onLoadMore}>
                {loadingMore && <LoaderCircle className="size-4 motion-safe:animate-spin" aria-hidden="true" />}
                {t.playlistLoadMore}
              </Button>
            )}
            {!loading && preview?.nextStart === undefined && visibleCount < entries.length && (
              <Button type="button" variant="ghost" size="sm" className="mt-1 w-full"
                onClick={() => setVisibleCount((count) => count + 50)}>
                {t.playlistMore} ({entries.length - visibleCount})
              </Button>
            )}
            {preview?.truncated && preview.nextStart === undefined && <p className="px-2 pt-2 text-xs text-muted-foreground">{t.playlistTruncated}</p>}
            {preview?.warnings?.map((warning) => (
              <p key={warning} className="px-2 pt-2 text-xs text-amber-600 dark:text-amber-400">{warning}</p>
            ))}
            {error && error !== "playlistLoadFailed" && (
              <div className="flex items-center justify-between gap-2 px-2 pt-2">
                <p role="alert" className="text-xs text-destructive">{t[error]}</p>
                <Button type="button" variant="ghost" size="sm" onClick={onRetry}>{t.playlistRetry}</Button>
              </div>
            )}
            {error === "playlistLoadFailed" && <p role="alert" className="px-2 pt-2 text-xs text-destructive">{t[error]}</p>}
          </div>
          <SheetFooter className="shrink-0 flex-row flex-wrap items-center justify-between gap-2 border-t">
            <div className="flex items-center gap-2">
              <Button type="button" variant="outline" size="sm" disabled={!entries.length}
                onClick={() => setSelected(new Set(entries.map((entry) => entry.index)))}>{t.playlistSelectAll}</Button>
              <Button type="button" variant="ghost" size="sm" disabled={!selected.size}
                onClick={() => setSelected(new Set())}>{t.playlistClear}</Button>
              <span className="text-xs text-muted-foreground">{t.playlistSelected} {selected.size}/{entries.length}</span>
            </div>
            <div className="flex items-center gap-2">
              <SheetClose render={<Button variant="outline" type="button">{t.cancel}</Button>} />
              <Button type="button" disabled={!chosen.length} onClick={() => onAdd(chosen)}>{t.playlistAdd}</Button>
            </div>
          </SheetFooter>
        </div>
      </SheetContent>
    </Sheet>
  );
}
