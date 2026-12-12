import { useId } from "react";
import { FolderOpenIcon } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Sheet, SheetContent, SheetFooter, SheetTitle } from "@/components/ui/sheet";
import type { LanguageCode } from "@/lib/i18n";
import { getSettingsMessages } from "@/lib/i18n/settings";
import { speedLimits } from "@/features/settings/model";
import { browsers, getAuthMessages, modes, type Browser } from "./authMessages";
import { useDownloadAuthSettings } from "./useDownloadAuthSettings";

const browserSelectClass = "h-9 w-full rounded-2xl border border-border bg-background px-2.5 text-sm text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring [&>option]:bg-popover";

type DownloadSettingsProps = {
  language: LanguageCode;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onSaved?: () => void;
  speedLimitMb: number | null;
  onSpeedLimitChange: (value: number | null) => void;
};

export function DownloadSettings({ language, open, onOpenChange, onSaved, speedLimitMb, onSpeedLimitChange }: DownloadSettingsProps) {
  const messages = getAuthMessages(language);
  const settingsMessages = getSettingsMessages(language);
  const id = useId();
  const {
    settings, detected, browserEntry, browserProfiles, selectedProfile, profileUnavailable,
    browserMode, error, busy, update, pickPath, save, reset, retryLoad, retryDetect,
  } = useDownloadAuthSettings({ open, onOpenChange, onSaved });

  return (
    <Sheet open={open} onOpenChange={(next) => { if (!busy) onOpenChange(next); }}>
      <SheetContent
        side="center"
        showCloseButton={false}
        overlayClassName="bg-black/45 supports-backdrop-filter:backdrop-blur-none"
        className="inset-0 m-auto h-fit max-h-[calc(100dvh-2rem)] w-[calc(100%-2rem)] max-w-xl overflow-hidden rounded-2xl border transition-opacity data-[side=center]:top-0 data-[side=center]:left-0 data-[side=center]:translate-none"
      >
        <SheetTitle className="sr-only">{messages.title}</SheetTitle>
        <form onSubmit={save} className="flex min-h-0 flex-col">
          <div className="min-h-0 overflow-y-auto px-4 py-4 sm:px-5">
            {!settings && !error && <p role="status">{messages.loading}</p>}
            {settings && (
              <fieldset disabled={!!busy} className="min-w-0 space-y-4">
                <div className="grid min-w-0 grid-cols-2 items-start gap-3 sm:gap-4">
                  <div className="min-w-0 space-y-1.5">
                    <label htmlFor={`${id}-directory`} className="block font-medium">{messages.directory}</label>
                    <div className="flex items-center gap-1.5">
                      <Input id={`${id}-directory`} className="h-9 truncate" readOnly value={settings.downloadDirectory ?? ""}
                        placeholder={messages.defaultDirectory} title={settings.downloadDirectory ?? undefined} />
                      <Button type="button" size="icon" variant="outline" className="size-9 shrink-0"
                        aria-label={messages.directory} title={messages.directory} onClick={() => void pickPath("directory")}>
                        <FolderOpenIcon aria-hidden="true" />
                      </Button>
                    </div>
                    {settings.downloadDirectory && (
                      <Button type="button" size="xs" variant="ghost" onClick={() => update({ downloadDirectory: null })}>
                        {messages.resetDirectory}
                      </Button>
                    )}
                  </div>
                  <div className="min-w-0 space-y-1.5">
                    <label htmlFor={`${id}-mode`} className="block font-medium">{messages.source}</label>
                    <Select value={settings.mode} onValueChange={(mode) => { if (mode) update({ mode }); }}>
                      <SelectTrigger id={`${id}-mode`} disabled={!!busy} className="h-9 w-full min-w-0 px-2 sm:px-3">
                        <SelectValue>{messages[settings.mode]}</SelectValue>
                      </SelectTrigger>
                      <SelectContent>
                        {modes.map((mode) => (
                          <SelectItem key={mode} value={mode} label={messages[mode]}>{messages[mode]}</SelectItem>
                        ))}
                      </SelectContent>
                    </Select>
                  </div>
                </div>
                <div className="grid min-w-0 grid-cols-2 items-start gap-3 sm:gap-4">
                  <div className="min-w-0 space-y-1.5">
                    <label htmlFor={`${id}-speed`} className="block font-medium">{settingsMessages.speedLimit}</label>
                    <Select value={speedLimitMb === null ? "off" : String(speedLimitMb)}
                      onValueChange={(value) => onSpeedLimitChange(!value || value === "off" ? null : Number(value))}>
                      <SelectTrigger id={`${id}-speed`} disabled={!!busy} className="h-9 w-full min-w-0 px-2 sm:px-3">
                        <SelectValue>{speedLimitMb === null ? settingsMessages.speedUnlimited : `${speedLimitMb} MB/s`}</SelectValue>
                      </SelectTrigger>
                      <SelectContent>
                        <SelectItem value="off" label={settingsMessages.speedUnlimited}>{settingsMessages.speedUnlimited}</SelectItem>
                        {speedLimits.map((limit) => (
                          <SelectItem key={limit} value={String(limit)} label={`${limit} MB/s`}>{limit} MB/s</SelectItem>
                        ))}
                      </SelectContent>
                    </Select>
                  </div>
                </div>
                {settings.mode === "browser" && (
                  <div className="grid gap-3 sm:grid-cols-2">
                    <label className="grid min-w-0 content-start gap-1.5">
                      <span className="font-medium">{messages.browserLabel}</span>
                      <select
                        value={browserEntry?.browser ?? ""}
                        disabled={!Array.isArray(detected) || detected.length === 0}
                        onChange={(event) => update({ browser: (event.target.value as Browser) || null, profile: null })}
                        className={browserSelectClass}
                      >
                        <option value="" disabled>{detected === undefined ? messages.detectingBrowsers : detected === "failed" ? messages.browserDetectionFailed : detected.length ? messages.selectBrowser : messages.noBrowsers}</option>
                        {browsers.filter(([value]) => Array.isArray(detected) && detected.some((item) => item.browser === value))
                          .map(([value, label]) => <option key={value} value={value}>{label}</option>)}
                      </select>
                    </label>
                    {browserEntry && browserEntry.browser !== "safari" && (
                      <label className="grid min-w-0 gap-1.5">
                        <span className="font-medium">{messages.profile}</span>
                        <select value={profileUnavailable ? "__unavailable__" : selectedProfile ?? ""} className={browserSelectClass}
                          onChange={(event) => update({ profile: event.target.value || null })}>
                          <option value="">{messages.automaticProfile}</option>
                          {profileUnavailable && <option value="__unavailable__" disabled>{messages.selectProfile}</option>}
                          {browserProfiles.map(({ value, label }) => <option key={value} value={value}>{label}</option>)}
                        </select>
                      </label>
                    )}
                  </div>
                )}
                {settings.mode === "file" && (
                  <div className="space-y-1.5">
                    <label htmlFor={`${id}-file`} className="font-medium">{messages.fileLabel}</label>
                    <div className="flex items-center gap-2">
                      <Input id={`${id}-file`} readOnly value={settings.cookieFile ?? ""} placeholder={messages.noFile} title={settings.cookieFile ?? undefined} />
                      <Button type="button" variant="outline" onClick={() => void pickPath("cookie")}>
                        <FolderOpenIcon aria-hidden="true" /> {messages.browse}
                      </Button>
                    </div>
                  </div>
                )}
              </fieldset>
            )}
            {error && <p role="alert" className="mt-3 text-sm text-destructive">{messages[error]}</p>}
            {browserMode && detected === "failed" && (
              <Button type="button" variant="outline" className="mt-2" onClick={retryDetect}>{messages.retry}</Button>
            )}
            {!settings && error && (
              <div className="mt-2 flex flex-wrap gap-2">
                <Button type="button" variant="outline" onClick={retryLoad}>{messages.retry}</Button>
                <Button type="button" variant="outline" disabled={!!busy} onClick={() => void reset()}>{messages.resetSettings}</Button>
              </div>
            )}
          </div>
          <SheetFooter className="shrink-0 flex-row justify-end gap-2 border-t px-5 py-3">
            <Button type="button" variant="outline" disabled={!!busy} onClick={() => onOpenChange(false)}>{messages.cancel}</Button>
            <Button type="submit" disabled={!settings || !!busy || (browserMode && (!browserEntry || profileUnavailable))}>{busy === "save" ? messages.saving : messages.save}</Button>
          </SheetFooter>
        </form>
      </SheetContent>
    </Sheet>
  );
}
