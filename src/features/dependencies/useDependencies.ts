import { useEffect, useState } from "react";
import { Channel as IpcChannel, invoke } from "@tauri-apps/api/core";
import type {
  Channel,
  Dependency,
  InstallProgress,
  Source,
  SystemStatus,
  YtdlpStatus,
} from "./types";
import { signatureUnavailableError } from "./messages";

export function useDependencies(native: boolean) {
  const [ffmpegBusy, setFfmpegBusy] = useState(false);
  const [ffmpegProgress, setFfmpegProgress] = useState<InstallProgress>();
  const [ffmpegError, setFfmpegError] = useState<string>();
  const [checkingFfmpegUpdate, setCheckingFfmpegUpdate] = useState(false);
  const [ffmpegUpdate, setFfmpegUpdate] = useState<boolean>();
  const [sources, setSources] = useState<Partial<Record<Dependency, SystemStatus>>>({});
  const [sourceError, setSourceError] = useState<Partial<Record<Dependency, boolean>>>({});
  const [sourceBusy, setSourceBusy] = useState(false);
  useEffect(() => {
    if (!native) return;
    let active = true;
    for (const dependency of ["ytdlp", "ffmpeg"] as const) {
      void invoke<SystemStatus>("get_dependency_source", { dependency }).then((status) => {
        if (active) setSources((previous) => ({ ...previous, [dependency]: status }));
      }).catch(() => {
        if (active) setSourceError((previous) => ({ ...previous, [dependency]: true }));
      });
    }
    return () => { active = false; };
  }, [native]);

  async function refreshSource(dependency: Dependency, source?: Source) {
    setSourceBusy(true);
    setSourceError((previous) => ({ ...previous, [dependency]: false }));
    try {
      const status = await invoke<SystemStatus>(source ? "set_dependency_source" : "get_dependency_source", { dependency, source });
      setSources((previous) => ({ ...previous, [dependency]: status }));
    } catch {
      setSourceError((previous) => ({ ...previous, [dependency]: true }));
      if (source === "system") {
        try {
          const status = await invoke<SystemStatus>("get_dependency_source", { dependency });
          setSources((previous) => ({ ...previous, [dependency]: status }));
        } catch { /* Keep the previous result while showing the error. */ }
      }
    } finally {
      setSourceBusy(false);
    }
  }

  const [snapshot, setSnapshot] = useState<YtdlpStatus>();
  const [operation, setOperation] = useState<Channel>();
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [latestVersion, setLatestVersion] = useState<string>();
  const [updateError, setUpdateError] = useState<string>();
  const [refreshing, setRefreshing] = useState<Dependency>();
  const [progress, setProgress] = useState<InstallProgress>();
  const [installFailed, setInstallFailed] = useState(false);
  const [error, setError] = useState<string>();
  useEffect(() => {
    if (!native) return;
    let active = true;
    void invoke<YtdlpStatus>("get_ytdlp_status").then((status) => {
      if (active) setSnapshot(status);
    }).catch((reason: unknown) => {
      if (active) setError(typeof reason === "string" ? reason : "");
    });
    return () => { active = false; };
  }, [native]);

  async function refreshDependency(dependency: Dependency) {
    setRefreshing(dependency);
    const refresh = refreshSource(dependency);
    try {
      if (dependency === "ytdlp") {
        setError(undefined);
        setSnapshot(await invoke<YtdlpStatus>("get_ytdlp_status"));
      }
    } catch (reason) {
      setError(typeof reason === "string" ? reason : "");
    } finally {
      await refresh;
      setRefreshing(undefined);
    }
  }

  async function checkUpdate() {
    setCheckingUpdate(true);
    setUpdateError(undefined);
    setLatestVersion(undefined);
    try {
      setLatestVersion(await invoke<string>("check_ytdlp_stable_update"));
    } catch (reason) {
      if (reason === signatureUnavailableError) {
        setUpdateError(reason);
      } else {
        setUpdateError(typeof reason === "string" ? reason : "");
      }
    } finally {
      setCheckingUpdate(false);
    }
  }

  async function run(command: "install_ytdlp_stable" | "set_ytdlp_channel", selected?: Channel) {
    setOperation(selected ?? "stable");
    setError(undefined);
    try {
      if (command === "install_ytdlp_stable") {
        setInstallFailed(false);
        const channel = new IpcChannel<InstallProgress>(setProgress);
        try {
          const status = await invoke<YtdlpStatus>(command, { progress: channel });
          setSnapshot(status);
          if (status.stable.status === "ready") {
            setLatestVersion(status.stable.version);
            setUpdateError(undefined);
          }
        } finally {
          channel.onmessage = () => {};
        }
      } else {
        setSnapshot(await invoke<YtdlpStatus>(command, { selected }));
      }
      if (sources.ytdlp?.source !== "managed") {
        const status = await invoke<SystemStatus>("set_dependency_source", { dependency: "ytdlp", source: "managed" });
        setSources((previous) => ({ ...previous, ytdlp: status }));
      }
    } catch (error) {
      if (command === "install_ytdlp_stable") setInstallFailed(true);
      setError(typeof error === "string" ? error : "");
    } finally {
      setProgress(undefined);
      setOperation(undefined);
    }
  }

  async function checkFfmpegUpdate() {
    setCheckingFfmpegUpdate(true);
    setFfmpegError(undefined);
    try {
      setFfmpegUpdate(await invoke<boolean>("check_ffmpeg_update"));
    } catch (reason) {
      setFfmpegError(typeof reason === "string" ? reason : "");
    } finally {
      setCheckingFfmpegUpdate(false);
    }
  }

  async function installFfmpeg(fallback: string) {
    setFfmpegBusy(true);
    setFfmpegError(undefined);
    setFfmpegProgress({ phase: "downloading_unknown" });
    const progress = new IpcChannel<InstallProgress>(setFfmpegProgress);
    try {
      const status = await invoke<SystemStatus>("install_ffmpeg", { progress });
      setSources((previous) => ({ ...previous, ffmpeg: status }));
      setFfmpegUpdate(false);
    } catch (reason) {
      setFfmpegError(typeof reason === "string" ? reason : fallback);
    } finally {
      progress.onmessage = () => {};
      setFfmpegProgress(undefined);
      setFfmpegBusy(false);
    }
  }

  return {
    sources,
    sourceError,
    sourceBusy,
    snapshot,
    operation,
    checkingUpdate,
    latestVersion,
    updateError,
    refreshing,
    progress,
    installFailed,
    error,
    ffmpegBusy,
    ffmpegProgress,
    ffmpegError,
    checkingFfmpegUpdate,
    ffmpegUpdate,
    refreshSource,
    refreshDependency,
    checkUpdate,
    checkFfmpegUpdate,
    run,
    installFfmpeg,
  };
}
