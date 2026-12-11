import { isTauri } from "@tauri-apps/api/core";
import { isPermissionGranted, requestPermission, sendNotification } from "@tauri-apps/plugin-notification";

/** Show a system notification after a batch; never block the download flow. */
export async function notifyDownloadSummary(completed: number, failed: number, labels: { completed: string; failed: string }) {
  if (!isTauri() || (completed === 0 && failed === 0)) return;
  try {
    if (!(await isPermissionGranted()) && (await requestPermission()) !== "granted") return;
    sendNotification({
      title: "QT-Hook",
      body: `${labels.completed} ${completed} · ${labels.failed} ${failed}`,
    });
  } catch {
    /* Notifications are best-effort. */
  }
}
