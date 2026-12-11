import { useEffect, useState, type SubmitEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getErrorMessage, type AuthMessageKey, type AuthSettings, type DetectedBrowser } from "./authMessages";

type UseDownloadAuthSettingsOptions = {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onSaved?: () => void;
};

/** 下载设置弹窗的加载、浏览器检测与保存流程。 */
export function useDownloadAuthSettings({ open, onOpenChange, onSaved }: UseDownloadAuthSettingsOptions) {
  const [settings, setSettings] = useState<AuthSettings>();
  const [detected, setDetected] = useState<DetectedBrowser[] | "failed">();
  const [error, setError] = useState<AuthMessageKey>();
  const [busy, setBusy] = useState<"save" | "pick">();
  const [loadAttempt, setLoadAttempt] = useState(0);
  const [detectAttempt, setDetectAttempt] = useState(0);

  const browserEntry = Array.isArray(detected) ? detected.find((item) => item.browser === settings?.browser) : undefined;
  const browserProfiles = browserEntry?.profiles ?? [];
  const savedProfile = settings?.profile;
  const matchingProfiles = savedProfile ? browserProfiles.filter(({ value }) => (
    value === savedProfile || value.split(/[\\/]/).pop() === savedProfile
  )) : [];
  const selectedProfile = matchingProfiles.length === 1 ? matchingProfiles[0].value : undefined;
  const profileUnavailable = Boolean(savedProfile && !selectedProfile);
  const browserMode = settings?.mode === "browser";

  useEffect(() => {
    if (!open) return;
    let active = true;
    setSettings(undefined);
    setDetected(undefined);
    setError(undefined);
    void invoke<AuthSettings>("get_download_auth_settings").then(
      (saved) => { if (active) setSettings(saved); },
      () => { if (active) setError("loadError"); },
    );
    return () => { active = false; };
  }, [open, loadAttempt]);

  useEffect(() => {
    if (!open || !browserMode) return;
    let active = true;
    setDetected(undefined);
    void invoke<DetectedBrowser[]>("detect_download_browsers").then(
      (items) => { if (active) setDetected(items); },
      () => { if (active) setDetected("failed"); },
    );
    return () => { active = false; };
  }, [open, browserMode, detectAttempt]);

  function update(changes: Partial<AuthSettings>) {
    setError(undefined);
    setSettings((current) => current && { ...current, ...changes });
  }

  async function pickPath(kind: "directory" | "cookie") {
    setBusy("pick");
    setError(undefined);
    try {
      const path = await invoke<string | null>(kind === "directory" ? "pick_download_directory" : "pick_download_cookie_file");
      if (path) update(kind === "directory" ? { downloadDirectory: path } : { cookieFile: path });
    } catch (error) {
      setError(getErrorMessage(error, kind === "directory" ? "directoryError" : "pickerError"));
    } finally {
      setBusy(undefined);
    }
  }

  async function save(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!settings || busy || (browserMode && (!browserEntry || profileUnavailable))) return;
    setBusy("save");
    setError(undefined);
    try {
      const saved = await invoke<AuthSettings>("save_download_auth_settings", {
        settings: browserMode ? { ...settings, profile: selectedProfile ?? null } : settings,
      });
      setSettings(saved);
    } catch (error) {
      const message = getErrorMessage(error, "saveError");
      setError(message);
      // The chosen browser or profile disappeared after detection, so refresh the candidates.
      if (browserMode && (message === "noBrowsers" || message === "invalidProfile")) {
        setDetectAttempt((attempt) => attempt + 1);
      }
      return;
    } finally {
      setBusy(undefined);
    }
    onOpenChange(false);
    onSaved?.();
  }

  async function reset() {
    setBusy("save");
    setError(undefined);
    try {
      setSettings(await invoke<AuthSettings>("reset_download_auth_settings"));
    } catch (error) {
      setError(getErrorMessage(error, "saveError"));
    } finally {
      setBusy(undefined);
    }
  }

  return {
    settings,
    detected,
    browserEntry,
    browserProfiles,
    selectedProfile,
    profileUnavailable,
    browserMode,
    error,
    busy,
    update,
    pickPath,
    save,
    reset,
    retryLoad: () => setLoadAttempt((attempt) => attempt + 1),
    retryDetect: () => setDetectAttempt((attempt) => attempt + 1),
  };
}
