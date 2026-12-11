import type { LanguageCode } from "@/lib/i18n";

export function downloadLabels(language: LanguageCode) {
  const cancelErrorText = language === "zh-Hans" ? "无法取消下载，请重试。"
    : language === "zh-Hant" ? "無法取消下載，請重試。" : "Could not cancel the download. Try again.";
  const labels = language === "zh-Hans"
    ? { settings: "下载设置", select: "选择", exitSelection: "取消选择", folder: "打开所在文件夹", folderError: "无法打开所在文件夹", remove: "删除任务", close: "关闭已完成任务", cancelDownload: "取消下载", selectAll: "全选", selectTask: "选择任务", deleteSelected: "删除所选", retryQuality: "重试读取分辨率", checkingQuality: "正在读取分辨率…", qualityUnavailable: "未获取到分辨率", qualityNeedsAuth: "YouTube 要求登录验证" }
    : language === "zh-Hant"
      ? { settings: "下載設定", select: "選擇", exitSelection: "取消選擇", folder: "開啟所在資料夾", folderError: "無法開啟所在資料夾", remove: "刪除工作", close: "關閉已完成工作", cancelDownload: "取消下載", selectAll: "全選", selectTask: "選擇工作", deleteSelected: "刪除所選", retryQuality: "重試讀取解析度", checkingQuality: "正在讀取解析度…", qualityUnavailable: "未取得解析度", qualityNeedsAuth: "YouTube 要求登入驗證" }
      : { settings: "Download settings", select: "Select", exitSelection: "Exit selection", folder: "Open containing folder", folderError: "Could not open the containing folder", remove: "Remove task", close: "Dismiss completed task", cancelDownload: "Cancel download", selectAll: "Select all", selectTask: "Select task", deleteSelected: "Delete selected", retryQuality: "Retry resolution check", checkingQuality: "Checking resolutions…", qualityUnavailable: "Resolutions unavailable", qualityNeedsAuth: "YouTube requires sign-in verification" };
  const queueFull = language === "zh-Hans" ? "队列最多可添加 1000 项。" : language === "zh-Hant" ? "佇列最多可新增 1000 項。" : "The queue can hold up to 1000 tasks.";
  const errors = language === "zh-Hans" ? {
    cookieBrowser: "所选浏览器或配置文件已不可用，请在「下载设置」中重新选择。",
    cookieFile: "无法读取 Cookie 文件，请在「下载设置」中重新选择。",
    yt_dlp_unavailable: "请在依赖页选择可用的 yt-dlp。", ffmpeg_required: "此任务需要 FFmpeg。请在依赖页安装后重试。",
    ffmpeg_or_format_unavailable: "找不到符合设置的单文件。安装 FFmpeg 后可合并音视频，也可调整格式或分辨率。",
    format_unavailable: "没有符合所选格式或分辨率的资源。", output_unavailable: "无法访问下载目录。", download_failed: "下载未完成，请检查链接、网络或所选格式。",
  } : language === "zh-Hant" ? {
    cookieBrowser: "所選瀏覽器或設定檔已無法使用，請在「下載設定」中重新選擇。",
    cookieFile: "無法讀取 Cookie 檔案，請在「下載設定」中重新選擇。",
    yt_dlp_unavailable: "請在依賴頁選擇可用的 yt-dlp。", ffmpeg_required: "此工作需要 FFmpeg。請在依賴頁安裝後重試。",
    ffmpeg_or_format_unavailable: "找不到符合設定的單一檔案。安裝 FFmpeg 後可合併影音，也可調整格式或解析度。",
    format_unavailable: "沒有符合所選格式或解析度的資源。", output_unavailable: "無法存取下載目錄。", download_failed: "下載未完成，請檢查連結、網路或所選格式。",
  } : {
    cookieBrowser: "The selected browser or profile is unavailable. Select it again in Download settings.",
    cookieFile: "Could not read the cookie file. Select it again in Download settings.",
    yt_dlp_unavailable: "Select an available yt-dlp version in Dependencies.", ffmpeg_required: "This task needs FFmpeg. Install it in Dependencies and retry.",
    ffmpeg_or_format_unavailable: "No single file matches these settings. Install FFmpeg to merge video and audio, or change the format or resolution.",
    format_unavailable: "No media matches the selected format or resolution.", output_unavailable: "The Downloads folder is unavailable.", download_failed: "Download failed. Check the link, connection, or selected format.",
  };
  const downloadError = (code: string) => {
    switch (code) {
      case "download_stalled":
        return language === "zh-Hans" ? "下载长时间无响应，已停止。请检查网络后重试。"
          : language === "zh-Hant" ? "下載長時間無回應，已停止。請檢查網路後重試。"
          : "The download stopped responding. Check your connection and retry.";
      case "download_auth_browser_required":
      case "download_auth_browser_unavailable":
      case "download_auth_invalid_profile":
        return errors.cookieBrowser;
      case "download_auth_file_required":
      case "download_auth_invalid_file":
        return errors.cookieFile;
      default:
        return Object.prototype.hasOwnProperty.call(errors, code) ? errors[code as keyof typeof errors] : errors.download_failed;
    }
  };

  const directory = language === "zh-Hans"
    ? { open: "打开下载目录", failed: "无法打开下载目录。", name: "下载目录" }
    : language === "zh-Hant"
      ? { open: "開啟下載目錄", failed: "無法開啟下載目錄。", name: "下載目錄" }
      : { open: "Open downloads folder", failed: "Could not open the downloads folder.", name: "Downloads folder" };
  const cancelling = language === "zh-Hans" ? "正在取消" : language === "zh-Hant" ? "正在取消" : "Cancelling";
  const workspace = language === "zh-Hans" ? {
    addTask: "添加下载任务",
    emptyHint: "粘贴链接或批量添加，任务会显示在这里。", filterEmpty: "当前状态没有任务。",
    showAll: "查看全部任务", desktopOnly: "浏览器预览可编辑队列，下载和目录操作需要桌面应用。",
    qualityLimit: "分辨率上限", autoQuality: "自动",
  } : language === "zh-Hant" ? {
    addTask: "新增下載工作",
    emptyHint: "貼上連結或批次新增，工作會顯示在這裡。", filterEmpty: "目前狀態沒有工作。",
    showAll: "查看全部工作", desktopOnly: "瀏覽器預覽可編輯佇列，下載及目錄操作需要桌面應用程式。",
    qualityLimit: "解析度上限", autoQuality: "自動",
  } : {
    addTask: "Add a download",
    emptyHint: "Paste a link or add a batch to build your queue.", filterEmpty: "No tasks match this status.",
    showAll: "Show all tasks", desktopOnly: "You can edit the queue in this preview. Downloads and folders require the desktop app.",
    qualityLimit: "Resolution limit", autoQuality: "Automatic",
  };
  const relink = language === "zh-Hans"
    ? { label: "补录下载链接", save: "保存链接", invalid: "请输入有效且未重复的下载链接。" }
    : language === "zh-Hant"
      ? { label: "補錄下載連結", save: "儲存連結", invalid: "請輸入有效且未重複的下載連結。" }
      : { label: "Re-enter download link", save: "Save link", invalid: "Enter a valid download link that is not already in the queue." };
  const storageErrors = language === "zh-Hans"
    ? { read: "无法恢复上次保存的下载队列。", write: "无法保存下载队列，重启后可能丢失修改。", cleanup: "无法清理旧版下载队列。" }
    : language === "zh-Hant"
      ? { read: "無法還原上次儲存的下載佇列。", write: "無法儲存下載佇列，重新啟動後可能遺失變更。", cleanup: "無法清除舊版下載佇列。" }
      : { read: "Could not restore the previously saved download queue.", write: "Could not save the download queue. Changes may be lost after restart.", cleanup: "Could not remove the old download queue." };
  return { ...labels, directory, cancelling, workspace, queueFull, cancelErrorText, downloadError, relink, storageErrors };
}

export type DownloadLabels = ReturnType<typeof downloadLabels>;
