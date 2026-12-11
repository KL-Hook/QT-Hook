import { Clapperboard, Download, RefreshCw } from "lucide-react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { Button } from "@/components/ui/button";
import type { LanguageCode } from "@/lib/i18n";
import { getDependencyMessages } from "./messages";
import { ProgressRow } from "./ProgressRow";
import type { Channel } from "./types";
import { useDependencies } from "./useDependencies";

export function DependenciesPage({ language, active }: { language: LanguageCode; active: boolean }) {
  const { t, ff, sys, signatureUnavailable } = getDependencyMessages(language);
  const native = isTauri();
  const {
    sources, sourceError, sourceBusy, snapshot, operation, checkingUpdate, latestVersion,
    updateError, refreshing, progress, installFailed, error, ffmpegBusy, ffmpegProgress,
    ffmpegError, refreshSource, refreshDependency, checkUpdate, run, installFfmpeg,
    checkingFfmpegUpdate, ffmpegUpdate, checkFfmpegUpdate,
  } = useDependencies(native);

  function label(channel: Channel) {
    const status = snapshot?.[channel];
    if (!status) return !native ? t.pending : error !== undefined ? t.unavailable : t.checking;
    if (status.status === "ready") return status.version;
    if (channel === "stable" && status.status === "missing") return t.notInstalled;
    return t[status.status];
  }

  const locked = Boolean(operation || checkingUpdate || refreshing || sourceBusy || ffmpegBusy);
  const stable = snapshot?.stable;
  const bundledYtdlp = snapshot?.bundled.status;
  const ytdlpChannels: Channel[] = bundledYtdlp === "ready" || bundledYtdlp === "unavailable"
    ? ["bundled", "stable"]
    : ["stable"];
  const upToDate = stable?.status === "ready" && stable.version === latestVersion;
  const rowClass = "grid gap-2 px-2 py-3";
  const rowHeaderClass = "flex min-h-7 flex-wrap items-center justify-between gap-x-4 gap-y-2";
  const actionsClass = "ml-auto flex flex-wrap items-center justify-end gap-2";
  const inUse = <span className="rounded-full bg-primary/10 px-2 py-0.5 text-xs font-medium text-foreground">{t.selected}</span>;
  const dependencies = [
    { id: "ytdlp", name: "yt-dlp", description: t.engine, icon: Download, color: "bg-orange-600" },
    { id: "ffmpeg", name: "FFmpeg", description: t.media, icon: Clapperboard, color: "bg-emerald-700" },
  ] as const;
  const githubLinks = {
    ytdlp: "https://github.com/yt-dlp/yt-dlp",
    ffmpeg: "https://github.com/FFmpeg-Builds/FFmpeg-Builds",
  } as const;

  function openGithub(url: string) {
    if (native) void invoke("open_external", { url });
    else window.open(url, "_blank", "noopener,noreferrer");
  }

  return (
    <main hidden={!active} className="@container min-h-0 flex-1 overflow-y-auto p-3 sm:p-4">
      <div className="mx-auto grid max-w-7xl gap-4 @3xl:grid-cols-2 @3xl:items-start">
        {dependencies.map(({ id, name, description, icon: Icon, color }) => {
          const current = sources[id];
          const system = current?.system;
          const managed = current?.managed;
          const bundled = current?.bundled;
          const selectedSystem = current?.source === "system";
          const systemLabel = !system ? (native && !sourceError[id] ? t.checking : t.pending)
            : system.status === "ready" ? system.version : sys[system.status];
          const managedLabel = !managed ? (native && !sourceError[id] ? t.checking : t.pending)
            : managed.status === "ready" ? managed.version : managed.status === "missing" ? t.notInstalled : t.unavailable;
          const selectedChannel = snapshot?.selected ?? "bundled";
          const ffmpegVersion = selectedSystem
            ? system?.status === "ready" ? system.version : undefined
            : current?.source === "bundled"
              ? bundled?.status === "ready" ? bundled.version : undefined
              : managed?.status === "ready" ? managed.version : undefined;
          const activeVersion = id === "ytdlp" ? label(selectedChannel) : ffmpegVersion;
          const hasVersion = id === "ytdlp" ? snapshot?.[selectedChannel]?.status === "ready" : ffmpegVersion !== undefined;
          return (
            <section key={name} aria-label={name} className="rounded-2xl border bg-card p-4 text-card-foreground">
              <header className="flex items-center gap-3 border-b pb-3">
                <span className={`grid size-11 shrink-0 place-items-center rounded-xl text-white ${color}`}>
                  <Icon className="size-5" aria-hidden="true" />
                </span>
                <div className="min-w-0">
                  <div className="flex flex-wrap items-center gap-2">
                    <h2 className="font-semibold">{name}</h2>
                    {hasVersion && <span className="rounded-lg bg-muted px-2 py-0.5 text-xs text-muted-foreground">{activeVersion}</span>}
                  </div>
                  <p className="mt-0.5 text-xs text-muted-foreground">{description}</p>
                </div>
                <Button
                  size="icon-sm"
                  variant="ghost"
                  className="ml-auto self-start text-muted-foreground"
                  aria-label={sys.refresh}
                  title={sys.refresh}
                  disabled={!native || locked}
                  onClick={() => void refreshDependency(id)}
                >
                  <RefreshCw aria-hidden="true" className={refreshing === id ? "motion-safe:animate-spin" : undefined} />
                </Button>
              </header>
              <ul className="divide-y divide-border/70">
                {id === "ytdlp" && ytdlpChannels.map((channel) => {
                  const ready = snapshot?.[channel].status === "ready";
                  const selected = ready && !selectedSystem && snapshot?.selected === channel;
                  return (
                    <li key={channel} className={rowClass}>
                      <div className={rowHeaderClass}>
                        <div className="flex flex-wrap items-center gap-2 text-sm">
                          <span className="font-medium">{t.versions[channel]}</span>
                          <span className="text-xs tabular-nums text-muted-foreground">{label(channel)}</span>
                          {selected && inUse}
                        </div>
                        <div className={actionsClass}>
                          {ready && !selected && (
                            <Button size="sm" variant="outline" disabled={locked} onClick={() => void run("set_ytdlp_channel", channel)}>{t.select}</Button>
                          )}
                          {channel === "stable" && native && (
                            <>
                              {ready && (
                                <Button size="sm" variant="ghost" disabled={locked} onClick={() => void checkUpdate()}>
                                  {checkingUpdate ? t.checking : t.checkUpdate}
                                </Button>
                              )}
                              <Button
                                size="sm"
                                variant={upToDate ? "secondary" : "default"}
                                disabled={locked || upToDate || (ready && !latestVersion) || (!snapshot && error === undefined)}
                                onClick={() => void run("install_ytdlp_stable")}
                              >
                                {upToDate ? t.update : installFailed ? t.retry : ready ? t.update : t.install}
                              </Button>
                            </>
                          )}
                        </div>
                      </div>
                      {channel === "stable" && ready && latestVersion && (
                        <div role="status" className="text-xs tabular-nums text-muted-foreground">
                          {upToDate ? t.latest : `${t.updateAvailable} ${latestVersion}`}
                        </div>
                      )}
                      {channel === "stable" && updateError !== undefined && (
                        <div role="alert" className="break-words text-xs text-destructive">
                          {updateError === "dependency_signature_verification_unavailable" ? signatureUnavailable : `${t.checkFailed}${updateError && ` · ${updateError}`}`}
                        </div>
                      )}
                      {operation === channel && (channel === "stable" ? (
                        <ProgressRow progress={progress} downloading={t.downloading} extracting={ff.extracting} verifying={t.verifying} busy={t.busy} />
                      ) : (
                        <div role="status" className="text-xs text-muted-foreground">{t.busy}</div>
                      ))}
                    </li>
                  );
                })}
                {id === "ffmpeg" && bundled?.status === "ready" && (
                  <li className={rowClass}>
                    <div className={rowHeaderClass}>
                      <div className="flex flex-wrap items-center gap-2 text-sm">
                        <span className="font-medium">{ff.bundled}</span>
                        <span className="text-xs tabular-nums text-muted-foreground">{bundled.version}</span>
                        {current?.source === "bundled" && inUse}
                      </div>
                      {current?.source !== "bundled" && (
                        <Button className="ml-auto" size="sm" variant="outline" disabled={locked} onClick={() => void refreshSource(id, "bundled")}>{t.select}</Button>
                      )}
                    </div>
                  </li>
                )}
                {id === "ffmpeg" && (
                  <li className={rowClass}>
                    <div className={rowHeaderClass}>
                      <div className="flex flex-wrap items-center gap-2 text-sm">
                        <span className="font-medium">{ff.managed}</span>
                        <span className="text-xs tabular-nums text-muted-foreground">{managedLabel}</span>
                        {managed?.status === "ready" && current?.source === "managed" && inUse}
                      </div>
                      <div className={actionsClass}>
                        {managed?.status === "ready" && current?.source !== "managed" ? (
                          <Button size="sm" variant="outline" disabled={locked} onClick={() => void refreshSource(id, "managed")}>{t.select}</Button>
                        ) : (
                          <>
                            {managed?.status === "ready" && native && (
                              <Button size="sm" variant="ghost" disabled={locked} onClick={() => void checkFfmpegUpdate()}>
                                {checkingFfmpegUpdate ? t.checking : t.checkUpdate}
                              </Button>
                            )}
                            <Button
                              size="sm"
                              variant={ffmpegUpdate === false ? "secondary" : "default"}
                              disabled={!native || locked || (managed?.status === "ready" && ffmpegUpdate === false)}
                              onClick={() => void installFfmpeg(ff.error)}
                            >
                              {ffmpegError ? t.retry : managed?.status !== "ready" ? t.install : ffmpegUpdate === false ? t.latest : t.update}
                            </Button>
                          </>
                        )}
                      </div>
                    </div>
                    {managed?.status === "ready" && ffmpegUpdate === true && (
                      <div role="status" className="text-xs text-muted-foreground">{t.buildAvailable}</div>
                    )}
                    {managed?.status === "ready" && ffmpegUpdate === false && (
                      <div role="status" className="text-xs text-muted-foreground">{t.latest}</div>
                    )}
                    {ffmpegBusy && <ProgressRow progress={ffmpegProgress} downloading={ff.downloading} extracting={ff.extracting} verifying={t.verifying} busy={t.busy} />}
                    {ffmpegError && (
                      <div role="alert" className="break-words text-xs text-destructive">
                        {ffmpegError === "dependency_signature_verification_unavailable" ? signatureUnavailable : <>{ff.error} · {ffmpegError}</>}
                        {ffmpegError.startsWith("GitHub") && <p className="mt-1 text-muted-foreground">{ff.networkHint}</p>}
                      </div>
                    )}
                  </li>
                )}
                <li className={rowClass}>
                  <div className={rowHeaderClass}>
                    <div className="flex flex-wrap items-center gap-2 text-sm">
                      <span className="font-medium">{sys.name}</span>
                      <span className="text-xs tabular-nums text-muted-foreground">{systemLabel}</span>
                      {selectedSystem && system?.status === "ready" && inUse}
                    </div>
                    {system?.status === "ready" && current?.source !== "system" && !selectedSystem && (
                      <Button className="ml-auto" size="sm" variant="outline" disabled={locked} onClick={() => void refreshSource(id, "system")}>{sys.use}</Button>
                    )}
                  </div>
                  {system?.status === "ready" && (
                    <button
                      type="button"
                      onClick={() => openGithub(githubLinks[id])}
                      title={system.path}
                      className="w-fit truncate text-left text-xs text-muted-foreground underline-offset-2 hover:text-foreground hover:underline"
                    >
                      {githubLinks[id]}
                    </button>
                  )}
                  {sourceError[id] && <p role="alert" className="text-xs text-destructive">{sys.failed}</p>}
                </li>
                {id === "ytdlp" && error !== undefined && (
                  <li role="alert" className="break-words p-2 text-xs text-destructive">
                    {t.error}{error && ` · ${error}`}
                  </li>
                )}
              </ul>
            </section>
          );
        })}
      </div>
    </main>
  );
}
