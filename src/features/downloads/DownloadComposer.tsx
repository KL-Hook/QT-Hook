import { useRef, type SubmitEvent } from "react";
import { ClipboardPaste, FileVideo, Link2, ListPlus, Music2, Plus } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import type { getDownloadMessages } from "@/lib/i18n";
import { mediaFormats, qualityOptions, type MediaType, type QualityKey } from "./queue";
import type { DownloadLabels } from "./messages";

const formats = mediaFormats;

type ComposerProps = {
  t: ReturnType<typeof getDownloadMessages>;
  workspace: DownloadLabels["workspace"];
  link: string;
  error?: string;
  canPaste: boolean;
  mode: MediaType;
  quality: QualityKey;
  format: string;
  onLinkChange: (link: string) => void;
  onSubmit: (event: SubmitEvent<HTMLFormElement>) => void;
  onPaste: () => Promise<boolean>;
  onBatch: () => void;
  onModeChange: (mode: MediaType) => void;
  onQualityChange: (quality: QualityKey) => void;
  onFormatChange: (format: string) => void;
};

function PresetSelect<T extends string>({ label, value, options, labels, onChange }: {
  label: string;
  value: T;
  options: readonly T[];
  labels?: Record<T, string>;
  onChange: (value: T) => void;
}) {
  return (
    <div className="flex min-w-0 flex-col gap-1.5">
      <Select value={value} onValueChange={(next) => { if (next) onChange(next); }}>
        <SelectTrigger aria-label={label} className="h-9 w-full min-w-0 bg-background">
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          {options.map((option) => <SelectItem key={option} value={option}>{labels?.[option] ?? option}</SelectItem>)}
        </SelectContent>
      </Select>
    </div>
  );
}

export function DownloadComposer({
  t, workspace, link, error, canPaste, mode, quality, format, onLinkChange, onSubmit, onPaste,
  onBatch, onModeChange, onQualityChange, onFormatChange,
}: ComposerProps) {
  const input = useRef<HTMLInputElement>(null);
  return (
    <section aria-labelledby="download-composer-heading" className="rounded-2xl border bg-card p-3.5 @lg:p-4">
      <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
        <h2 id="download-composer-heading" className="flex items-center gap-2 text-sm font-semibold">
          <Link2 aria-hidden="true" className="size-4 text-sky-300" />{workspace.addTask}
        </h2>
        <Button type="button" variant="outline" size="sm" onClick={onBatch}>
          <ListPlus aria-hidden="true" />{t.batch}
        </Button>
      </div>
      <form className="flex min-w-0 items-start gap-2" onSubmit={onSubmit} noValidate>
        <div className="relative min-w-0 flex-1">
          <Input id="download-link" ref={input} type="url" value={link} onChange={(event) => onLinkChange(event.target.value)}
            aria-label={t.link} aria-invalid={!!error} aria-describedby={error ? "download-link-error" : undefined}
            placeholder={t.pasteLink} spellCheck={false} autoComplete="off" className="h-10 bg-background pr-11" />
          <Button type="button" variant="ghost" size="icon-sm" aria-label={t.paste} title={t.paste}
            className="absolute top-1/2 right-1.5 -translate-y-1/2 text-muted-foreground" disabled={!canPaste}
            onClick={async () => { if (await onPaste()) input.current?.focus(); }}>
            <ClipboardPaste aria-hidden="true" />
          </Button>
        </div>
        <Button type="submit" className="h-10 shrink-0 px-3" disabled={!link.trim()}>
          <Plus aria-hidden="true" />{t.add}
        </Button>
      </form>
      {error && <p id="download-link-error" role="alert" className="mt-2 text-xs text-destructive">{error}</p>}
      <div className="mt-3 border-t pt-3">
        <div className={`grid gap-x-3 gap-y-2 ${mode === "video" ? "grid-cols-2 @lg:grid-cols-[auto_minmax(0,1fr)_minmax(0,1fr)]" : "grid-cols-2"}`}>
          <div className={`flex min-w-0 items-center gap-1.5 ${mode === "video" ? "col-span-2 @lg:col-span-1" : ""}`}>
            <ToggleGroup aria-label={t.mediaType} value={[mode]} deselectable={false}
              onValueChange={([value]) => { if (value === "video" || value === "audio") onModeChange(value); }}
              spacing={0} className="flex h-9 w-fit max-w-full rounded-lg border bg-background p-0.5">
              <ToggleGroupItem value="video" className="h-full min-w-0 rounded-md px-2.5"><FileVideo aria-hidden="true" /><span className="truncate">{t.video}</span></ToggleGroupItem>
              <ToggleGroupItem value="audio" className="h-full min-w-0 rounded-md px-2.5"><Music2 aria-hidden="true" /><span className="truncate">{t.audio}</span></ToggleGroupItem>
            </ToggleGroup>
          </div>
          {mode === "video" && <PresetSelect label={workspace.qualityLimit} value={quality} options={qualityOptions} labels={t.qualityOptions} onChange={onQualityChange} />}
          <PresetSelect label={t.format} value={format} options={formats[mode]} onChange={onFormatChange} />
        </div>
      </div>
    </section>
  );
}
