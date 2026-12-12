import { useCallback, useLayoutEffect, useMemo, useRef, useState, type Dispatch, type SetStateAction } from "react";
import { FolderOpen, LoaderCircle, Pause, Play, Settings2 } from "lucide-react";
import { isTauri } from "@tauri-apps/api/core";
import { Button } from "@/components/ui/button";
import { getDownloadMessages, type LanguageCode } from "@/lib/i18n";
import { DownloadComposer } from "./DownloadComposer";
import { PlaylistDialog } from "./PlaylistDialog";
import { DownloadQueue } from "./DownloadQueue";
import { DownloadSettings } from "./DownloadSettings";
import { downloadLabels } from "./messages";
import { selectedQualityIds, type DownloadTask } from "./queue";
import { TaskCard } from "./TaskCard";
import { useDownloadComposer } from "./useDownloadComposer";
import { useDownloadQueue } from "./useDownloadQueue";

type DownloadPageProps = {
  language: LanguageCode;
  active: boolean;
  queue: DownloadTask[];
  setQueue: Dispatch<SetStateAction<DownloadTask[]>>;
  downloading: boolean;
  onStartDownloads: (targetId?: string) => Promise<void>;
  onPauseDownloads: () => Promise<void>;
  pausing: boolean;
  speedLimitMb: number | null;
  onSpeedLimitChange: (value: number | null) => void;
};

export function DownloadPage({ language, active, queue, setQueue, downloading, onStartDownloads, onPauseDownloads, pausing, speedLimitMb, onSpeedLimitChange }: DownloadPageProps) {
  const native = isTauri();
  const t = useMemo(() => getDownloadMessages(language), [language]);
  const labels = useMemo(() => downloadLabels(language), [language]);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const downloads = useDownloadQueue({ queue, setQueue, downloading });
  const changeFilter = downloads.changeFilter;
  const onEnqueued = useCallback(() => changeFilter("all"), [changeFilter]);
  const composer = useDownloadComposer({ queue, setQueue, native, onEnqueued });
  const openAuth = useCallback(() => setSettingsOpen(true), []);
  const { visibleTasks, selecting, selectedIds, cancelling, cancelError, folderError, selectTask,
    changeResolution, retryPreview, openFolder, cancelTask, removeTask, prepareForStart, replaceLink } = downloads;
  const qualityIds = useMemo(() => selecting ? selectedQualityIds(visibleTasks, selectedIds) : [],
    [selecting, visibleTasks, selectedIds]);

  // 两个操作依赖最新队列，保持传给 memo 卡片的函数引用不变。
  const actions = useRef({ onStartDownloads, replaceLink });
  useLayoutEffect(() => {
    actions.current = { onStartDownloads, replaceLink };
  }, [onStartDownloads, replaceLink]);
  const retry = useCallback((id: string) => {
    prepareForStart();
    void actions.current.onStartDownloads(id);
  }, [prepareForStart]);
  const relink = useCallback((id: string, url: URL) => actions.current.replaceLink(id, url), []);
  const cards = useMemo(() => visibleTasks.map((task) => (
    <TaskCard key={task.id} task={task} t={t} labels={labels} native={native}
      selecting={selecting} selected={selectedIds.has(task.id)}
      cancelling={Boolean(task.submitted && cancelling.has(task.id))}
      actionError={task.submitted && cancelError === task.id ? labels.cancelErrorText
        : folderError === task.id ? labels.folderError : undefined}
      onSelect={selectTask} onResolution={changeResolution} onRetryPreview={retryPreview}
      onAuth={openAuth} onOpenFolder={openFolder} onReplaceLink={task.needsLink ? relink : undefined}
      onRetry={retry} onCancel={cancelTask} onRemove={removeTask} />
  )), [visibleTasks, t, labels, native, selecting, selectedIds, cancelling, cancelError, folderError,
    selectTask, changeResolution, retryPreview, openAuth, openFolder, relink, retry, cancelTask, removeTask]);

  return (
    <main aria-label={t.download} hidden={!active} className="@container min-h-0 min-w-0 flex-1 flex-col data-[active=true]:flex" data-active={active}>
      <div className="min-h-0 flex-1 overflow-x-hidden overflow-y-auto">
        <div className="mx-auto w-full max-w-5xl space-y-4 px-3 py-3 @lg:space-y-5 @lg:px-6 @lg:py-5">
          <DownloadComposer t={t} workspace={labels.workspace} link={composer.link}
            error={composer.linkError === "queueFull" ? labels.queueFull : composer.linkError && t[composer.linkError]}
            canPaste={native || Boolean(navigator.clipboard?.readText)} mode={composer.mode} quality={composer.quality}
            format={composer.format} onLinkChange={composer.changeLink} onSubmit={composer.addLink} onPaste={composer.pasteLink}
            onModeChange={composer.setMode} onQualityChange={composer.changeQuality}
            onFormatChange={composer.mode === "video" ? composer.setVideoFormat : composer.setAudioFormat} />
          <DownloadQueue t={t} labels={labels} counts={downloads.counts} filter={downloads.filter}
            selecting={downloads.selecting} selectable={downloads.selectable} selectedIds={downloads.visibleSelectedIds}
            hasTasks={queue.length > 0} native={native}
            onAddTask={() => document.getElementById("download-link")?.focus()} onShowAll={() => changeFilter("all")}
            onFilter={changeFilter} onToggleSelection={downloads.toggleSelection}
            onSelectAll={downloads.selectAll} onRemoveSelected={() => downloads.removeTasks(downloads.visibleSelectedIds)}
            canApplyQuality={qualityIds.length > 0}
            onApplyQuality={(quality) => downloads.changeQualityForTasks(qualityIds, quality)}>
            {cards}
          </DownloadQueue>
        </div>
      </div>
      <footer className="shrink-0 border-t bg-background">
        <div className="mx-auto w-full max-w-5xl px-3 py-2.5 @lg:px-6">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-1.5">
              <Button type="button" variant="ghost" size="sm" aria-label={labels.directory.open} title={native ? labels.directory.open : t.unavailable}
                disabled={!native || downloads.openingDirectory} onClick={() => void downloads.openDirectory()}>
                <FolderOpen aria-hidden="true" />
                <span className="hidden @md:inline">{labels.directory.name}</span>
              </Button>
              <Button type="button" variant="ghost" size="sm" aria-label={labels.settings} title={native ? labels.settings : t.unavailable}
                disabled={!native} onClick={openAuth}>
                <Settings2 aria-hidden="true" />
                <span className="hidden @2xl:inline">{labels.settings}</span>
              </Button>
            </div>
            <Button type="button" className="h-9" disabled={!native || downloading || !downloads.runnable} title={!native ? t.unavailable : undefined}
              onClick={() => {
                downloads.prepareForStart();
                void onStartDownloads();
              }}>
              {downloading ? <LoaderCircle className="motion-safe:animate-spin" aria-hidden="true" /> : <Play aria-hidden="true" />}
              {downloading ? t.running : t.start}
              {!downloading && downloads.runnable > 0 && <span className="rounded bg-primary-foreground/10 px-1.5 text-xs tabular-nums">{downloads.runnable}</span>}
            </Button>
            {downloading && <Button type="button" variant="outline" className="h-9" disabled={pausing}
              onClick={() => void onPauseDownloads()}>
              <Pause aria-hidden="true" />{t.pauseAll}
            </Button>}
          </div>
          {downloads.directoryError && <p role="alert" className="mt-1 text-xs text-destructive">{labels.directory.failed}</p>}
        </div>
      </footer>
      <PlaylistDialog open={active && composer.playlistOpen} onOpenChange={composer.setPlaylistOpen} t={t}
        preview={composer.playlist} loading={composer.playlistLoading} loadingMore={composer.playlistLoadingMore}
        error={composer.playlistError} resetKey={composer.playlistKey}
        onAdd={composer.addPlaylistEntries} onLoadMore={composer.loadMorePlaylist} onRetry={composer.retryPlaylist} />
      <DownloadSettings language={language} open={active && settingsOpen} onOpenChange={setSettingsOpen}
        speedLimitMb={speedLimitMb} onSpeedLimitChange={onSpeedLimitChange}
        onSaved={downloads.invalidatePreviews} />
    </main>
  );
}
