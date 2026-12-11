import { useState, type SubmitEvent } from "react";
import { Button } from "@/components/ui/button";
import { Sheet, SheetClose, SheetContent, SheetDescription, SheetFooter, SheetHeader, SheetTitle } from "@/components/ui/sheet";
import type { getDownloadMessages } from "@/lib/i18n";
import { MAX_QUEUE_TASKS, parseDownloadUrl, type DownloadTask } from "./queue";

type BatchLinksProps = {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  t: ReturnType<typeof getDownloadMessages>;
  queue: DownloadTask[];
  queueFull: string;
  onAdd: (urls: URL[]) => void;
};

export function BatchLinksDialog({ open, onOpenChange, t, queue, queueFull, onAdd }: BatchLinksProps) {
  const [input, setInput] = useState("");
  const [error, setError] = useState<string>();

  function changeOpen(next: boolean) {
    if (!next) setError(undefined);
    onOpenChange(next);
  }

  function addBatch(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault();
    const links = input.trim().split(/\s+/).filter(Boolean);
    if (!links.length) {
      setError(t.batchEmpty);
      return;
    }
    const existing = new Set(queue.map((task) => task.url));
    const urls: URL[] = [];
    for (const link of links) {
      try {
        const url = parseDownloadUrl(link);
        if (existing.has(url.href)) continue;
        existing.add(url.href);
        urls.push(url);
      } catch {
        continue;
      }
    }
    if (queue.length + urls.length > MAX_QUEUE_TASKS) {
      setError(queueFull);
      return;
    }
    if (urls.length) {
      onAdd(urls);
      setInput("");
    }
    if (urls.length === links.length) changeOpen(false);
    else setError(t.batchSomeInvalid);
  }

  return (
    <Sheet open={open} onOpenChange={changeOpen}>
      <SheetContent side="center" showCloseButton={false} className="max-h-[calc(100dvh-2rem)] w-[calc(100%-2rem)] max-w-xl overflow-hidden rounded-xl border">
        <form onSubmit={addBatch} className="flex min-h-0 flex-col">
          <SheetHeader className="shrink-0 text-left">
            <SheetTitle>{t.batch}</SheetTitle>
            <SheetDescription>{t.batchDescription}</SheetDescription>
          </SheetHeader>
          <div className="min-h-0 flex-1 space-y-2 overflow-y-auto px-4 py-2">
            <textarea aria-label={t.link} value={input} onChange={(event) => { setInput(event.target.value); setError(undefined); }}
              placeholder={t.batchPlaceholder} rows={6} autoFocus
              className="w-full resize-y rounded-lg border border-input bg-background px-3 py-2.5 text-sm outline-none placeholder:text-muted-foreground focus-visible:ring-2 focus-visible:ring-ring" />
            {error && <p role="alert" className="text-sm text-destructive">{error}</p>}
          </div>
          <SheetFooter className="shrink-0 flex-row justify-end gap-2 border-t">
            <SheetClose render={<Button variant="outline" type="button">{t.cancel}</Button>} />
            <Button type="submit">{t.addBatch}</Button>
          </SheetFooter>
        </form>
      </SheetContent>
    </Sheet>
  );
}
