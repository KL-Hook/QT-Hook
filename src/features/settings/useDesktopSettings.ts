import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  defaultDesktop,
  getInitialPreferences,
  preferenceKey,
  type DesktopSettings,
  type DesktopSnapshot,
  type Preferences,
  type ProxySettings,
} from "./model";

export type ConnectionResult =
  | { status: "idle" }
  | { status: "testing" }
  | { status: "success"; latency: number }
  | { status: "error"; error: unknown };

/** Desktop settings, proxy drafts and connection test state for the settings page. */
export function useDesktopSettings(native: boolean) {
  const [preferences, setPreferences] = useState<Preferences>(getInitialPreferences);
  const [connection, setConnection] = useState<ConnectionResult>({ status: "idle" });
  const [proxyDraft, setProxyDraft] = useState<ProxySettings>();
  const [invalidProxy, setInvalidProxy] = useState(false);
  const [desktop, setDesktop] = useState<DesktopSnapshot>();
  const [settingsLoading, setSettingsLoading] = useState(false);
  const [settingsLoadFailed, setSettingsLoadFailed] = useState(false);
  const [settingsLoadAttempt, setSettingsLoadAttempt] = useState(0);
  const [saving, setSaving] = useState(false);
  const settingsWriteInFlight = useRef(false);
  const [saveError, setSaveError] = useState(false);
  const [saveConfirmed, setSaveConfirmed] = useState(false);
  const [proxyUrlDraft, setProxyUrlDraft] = useState("");

  useEffect(() => {
    try {
      localStorage.setItem(preferenceKey, JSON.stringify(preferences));
    } catch {
      /* Window-scoped settings remain active. */
    }
  }, [preferences]);

  useEffect(() => {
    if (!native) return;
    let active = true;
    setSettingsLoading(true);
    setSettingsLoadFailed(false);
    void invoke<DesktopSnapshot>("desktop_settings")
      .then((snapshot) => {
        if (!active) return;
        setDesktop(snapshot);
        setProxyUrlDraft(snapshot.settings.proxy.mode === "manual" ? snapshot.settings.proxy.url : "");
      })
      .catch(() => {
        if (active) setSettingsLoadFailed(true);
      })
      .finally(() => {
        if (active) setSettingsLoading(false);
      });
    return () => {
      active = false;
    };
  }, [native, settingsLoadAttempt]);

  function patchPreferences(patch: Partial<Preferences>) {
    setPreferences((current) => ({ ...current, ...patch }));
  }

  async function updateDesktop(update: Partial<DesktopSettings>) {
    if (!desktop || settingsWriteInFlight.current) return false;
    const settings = { ...desktop.settings, ...update };
    settingsWriteInFlight.current = true;
    setSaving(true);
    setSaveError(false);
    setSaveConfirmed(false);
    try {
      const saved = await invoke<DesktopSettings>("save_desktop_settings", { settings });
      setDesktop((current) => current ? { ...current, settings: saved } : current);
      if (update.proxy && saved.proxy.mode === "manual") setProxyUrlDraft(saved.proxy.url);
      setSaveConfirmed(true);
      return true;
    } catch (error) {
      if (error === "invalidProxy" && update.proxy) setInvalidProxy(true);
      else setSaveError(true);
      return false;
    } finally {
      settingsWriteInFlight.current = false;
      setSaving(false);
    }
  }

  async function toggleAutostart(enabled: boolean) {
    if (!desktop || settingsWriteInFlight.current) return;
    settingsWriteInFlight.current = true;
    setSaving(true);
    setSaveError(false);
    setSaveConfirmed(false);
    try {
      const actual = await invoke<boolean>("set_launch_at_startup", { enabled });
      setDesktop((current) => current ? { ...current, launchAtStartup: actual } : current);
      setSaveError(actual !== enabled);
      setSaveConfirmed(actual === enabled);
    } catch {
      setSaveError(true);
      // The OS operation can succeed before its status query fails.
      const snapshot = await invoke<DesktopSnapshot>("desktop_settings").catch(() => undefined);
      setDesktop((current) => current ? { ...current, launchAtStartup: snapshot?.launchAtStartup ?? null } : current);
    } finally {
      settingsWriteInFlight.current = false;
      setSaving(false);
    }
  }

  function changeProxyDraft(draft: ProxySettings) {
    if (draft.mode === "manual") setProxyUrlDraft(draft.url);
    setProxyDraft(draft);
    setSaveConfirmed(false);
    setSaveError(false);
    setInvalidProxy(false);
    setConnection({ status: "idle" });
  }

  const desktopValues = desktop?.settings ?? defaultDesktop;
  const desktopDisabled = !desktop || settingsLoading || settingsLoadFailed || saving;
  const trayDisabled = desktopDisabled || !desktop?.trayAvailable;
  const trayBehaviorDisabled = trayDisabled || !desktopValues.showTrayIcon;
  const testing = connection.status === "testing";
  const savedProxy = desktopValues.proxy;
  const proxy = proxyDraft ?? savedProxy;
  const proxyChanged = proxy.mode !== savedProxy.mode || (
    proxy.mode === "manual" && savedProxy.mode === "manual" &&
    proxy.url.trim() !== savedProxy.url
  );

  async function saveProxy() {
    if (proxyChanged && !testing && await updateDesktop({ proxy })) {
      setProxyDraft(undefined);
      setSaveError(false);
    }
  }

  async function testConnection() {
    if (desktopDisabled || testing || proxyChanged || settingsWriteInFlight.current) return;
    setConnection({ status: "testing" });
    try {
      const latency = await invoke<number>("test_connection", {
        allowLocalNetwork: preferences.allowLocalNetwork,
        keepAwake: preferences.keepAwakeWhileRunning,
      });
      setConnection({ status: "success", latency });
    } catch (error) {
      setConnection({ status: "error", error });
    }
  }

  return {
    preferences,
    patchPreferences,
    desktop,
    desktopValues,
    desktopDisabled,
    trayDisabled,
    trayBehaviorDisabled,
    settingsLoading,
    settingsLoadFailed,
    saving,
    saveError,
    saveConfirmed,
    proxy,
    proxyChanged,
    proxyUrlDraft,
    invalidProxy,
    connection,
    testing,
    updateDesktop,
    toggleAutostart,
    changeProxyDraft,
    saveProxy,
    testConnection,
    resetConnection: () => setConnection({ status: "idle" }),
    retryLoad: () => setSettingsLoadAttempt((attempt) => attempt + 1),
  };
}
