import type { LanguageCode } from "@/lib/i18n";

export function toolLabels(language: LanguageCode) {
  const labels = language === "zh-Hans"
    ? {
        heading: "工具", hint: "工具是独立的小程序，安装后可直接从 QT-Hook 启动。",
        install: "安装", reinstall: "重新安装", uninstall: "卸载", launch: "启动", stop: "停止",
        installFromFile: "从本地文件安装", update: "更新", settings: "设置",
        save: "保存", cancel: "取消",
        running: "运行中", installed: "已安装", notInstalled: "未安装",
        unsupported: "当前平台不支持",
        hotkeysHint: "设置工具运行时注册的全局快捷键。",
        toggleKey: "开关", invertKey: "反色", pauseKey: "暂停", exitKey: "退出",
        unsupportedHint: "该工具目前仅提供 Windows 版本。", loading: "正在读取工具…", empty: "暂无工具",
        pickTitle: "选择工具文件",
      }
    : language === "zh-Hant"
      ? {
          heading: "工具", hint: "工具是獨立的小程式，安裝後可直接從 QT-Hook 啟動。",
          install: "安裝", reinstall: "重新安裝", uninstall: "解除安裝", launch: "啟動", stop: "停止",
          installFromFile: "從本機檔案安裝", update: "更新", settings: "設定",
          save: "儲存", cancel: "取消",
          running: "執行中", installed: "已安裝", notInstalled: "未安裝",
          unsupported: "目前平台不支援",
          hotkeysHint: "設定工具執行時註冊的全域快速鍵。",
          toggleKey: "開關", invertKey: "反色", pauseKey: "暫停", exitKey: "結束",
          unsupportedHint: "此工具目前僅提供 Windows 版本。", loading: "正在讀取工具…", empty: "尚無工具",
          pickTitle: "選擇工具檔案",
        }
      : {
          heading: "Tools", hint: "Tools are small standalone programs you can install and launch from QT-Hook.",
          install: "Install", reinstall: "Reinstall", uninstall: "Uninstall", launch: "Launch", stop: "Stop",
          installFromFile: "Install from file", update: "Update", settings: "Settings",
          save: "Save", cancel: "Cancel",
          running: "Running", installed: "Installed", notInstalled: "Not installed",
          unsupported: "Not available on this platform",
          hotkeysHint: "Choose the global hotkeys the tool registers while it runs.",
          toggleKey: "Toggle", invertKey: "Invert", pauseKey: "Pause", exitKey: "Exit",
          unsupportedHint: "This tool is currently Windows only.", loading: "Loading tools…", empty: "No tools",
          pickTitle: "Select a tool file",
        };
  const errors: Record<string, string> = language === "zh-Hans"
    ? {
        tool_not_found: "未找到该工具。", tool_unsupported: "该工具不支持当前平台。",
        tool_source_unavailable: "无法读取所选文件，请重新选择。", tool_not_installed: "请先安装该工具。",
        tool_install_failed: "安装失败，请检查目标目录权限。", tool_state_unavailable: "工具状态暂不可用，请重试。",
        tool_url_invalid: "工具下载地址无效。", tool_checksum_missing: "工具缺少校验摘要，无法安全安装。",
        tool_download_failed: "工具下载失败，请检查网络后重试。",
        tool_settings_invalid: "快捷键无效，仅支持 F1–F24 与 Esc。",
      }
    : language === "zh-Hant"
      ? {
          tool_not_found: "找不到此工具。", tool_unsupported: "此工具不支援目前平台。",
          tool_source_unavailable: "無法讀取所選檔案，請重新選擇。", tool_not_installed: "請先安裝此工具。",
          tool_install_failed: "安裝失敗，請檢查目標目錄權限。", tool_state_unavailable: "工具狀態暫不可用，請重試。",
          tool_url_invalid: "工具下載位址無效。", tool_checksum_missing: "工具缺少校驗摘要，無法安全安裝。",
          tool_download_failed: "工具下載失敗，請檢查網路後重試。",
          tool_settings_invalid: "快速鍵無效，僅支援 F1–F24 與 Esc。",
        }
      : {
          tool_not_found: "This tool was not found.", tool_unsupported: "This tool does not support the current platform.",
          tool_source_unavailable: "Could not read the selected file. Choose it again.", tool_not_installed: "Install the tool first.",
          tool_install_failed: "Installation failed. Check permissions on the target folder.", tool_state_unavailable: "Tool state is unavailable. Try again.",
          tool_url_invalid: "The tool download URL is invalid.", tool_checksum_missing: "The tool has no checksum, so it cannot be installed safely.",
          tool_download_failed: "The tool download failed. Check your connection and retry.",
          tool_settings_invalid: "Invalid hotkey. Only F1–F24 and Esc are supported.",
        };
  return {
    ...labels,
    errors,
    describe: (code: string) => errors[code] ?? code,
    /** 清单里的描述按界面语言取，缺失时回退英文。 */
    describeTool: (tool: { description: Record<string, string> }) =>
      tool.description[language] ?? tool.description.en ?? "",
  };
}
