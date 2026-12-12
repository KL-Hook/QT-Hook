import { useCallback, useEffect, useRef, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import type { ToolSettings, ToolStatus } from "./types";

/** 工具列表与操作状态；仅在页面可见时加载，避免后台空转。 */
export function useTools(active: boolean) {
  const native = isTauri();
  const [tools, setTools] = useState<ToolStatus[]>([]);
  const [error, setError] = useState<string>();
  const [busy, setBusy] = useState<string>();
  const [loaded, setLoaded] = useState(false);
  const [editing, setEditing] = useState<string>();
  const [settings, setSettings] = useState<ToolSettings>();
  const mounted = useRef(true);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  const load = useCallback(async (silent: boolean) => {
    if (!native) {
      setLoaded(true);
      return;
    }
    try {
      const next = await invoke<ToolStatus[]>("list_tools");
      if (!mounted.current) return;
      setTools(next);
      setError(undefined);
    } catch (reason) {
      if (mounted.current && !silent) setError(String(reason));
    } finally {
      if (mounted.current) setLoaded(true);
    }
  }, [native]);

  useEffect(() => {
    if (!active) return;
    void load(false);
    const timer = setInterval(() => void load(true), 3000);
    return () => clearInterval(timer);
  }, [active, load]);

  /** 统一包装单个工具的操作：串行执行、成功后刷新列表。 */
  const run = useCallback(async (id: string, action: () => Promise<unknown>) => {
    setBusy(id);
    try {
      await action();
      setError(undefined);
    } catch (reason) {
      setError(String(reason));
    } finally {
      if (mounted.current) {
        setBusy(undefined);
        await load(true);
      }
    }
  }, [load]);

  const install = useCallback((id: string) => run(id, () => invoke("install_tool", { id })), [run]);
  const installFromFile = useCallback((id: string) => run(id, () => invoke("install_tool_from_file", { id })), [run]);
  const uninstall = useCallback((id: string) => run(id, () => invoke("uninstall_tool", { id })), [run]);
  const launch = useCallback((id: string) => run(id, () => invoke("launch_tool", { id })), [run]);
  const stop = useCallback((id: string) => run(id, () => invoke("stop_tool", { id })), [run]);

  /** 打开设置面板时读取当前快捷键，避免编辑期间被轮询覆盖。 */
  const openSettings = useCallback(async (id: string) => {
    setBusy(id);
    try {
      const next = await invoke<ToolSettings>("get_tool_settings", { id });
      if (!mounted.current) return;
      setSettings(next);
      setEditing(id);
      setError(undefined);
    } catch (reason) {
      if (mounted.current) setError(String(reason));
    } finally {
      if (mounted.current) setBusy(undefined);
    }
  }, []);

  const closeSettings = useCallback(() => {
    setEditing(undefined);
    setSettings(undefined);
  }, []);

  const saveSettings = useCallback(async (id: string, next: ToolSettings) => {
    setBusy(id);
    try {
      const saved = await invoke<ToolSettings>("save_tool_settings", { id, settings: next });
      if (!mounted.current) return;
      setSettings(saved);
      setEditing(undefined);
      setError(undefined);
    } catch (reason) {
      if (mounted.current) setError(String(reason));
    } finally {
      if (mounted.current) setBusy(undefined);
    }
  }, []);

  return {
    native, tools, error, busy, loaded, editing, settings,
    install, installFromFile, uninstall, launch, stop,
    openSettings, closeSettings, saveSettings,
    refresh: () => load(false),
  };
}
