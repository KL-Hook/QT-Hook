import { useCallback, useEffect, useMemo, useState, type Dispatch, type SetStateAction } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  canChangeResolution,
  canOpenTaskFolder,
  canRemoveTask,
  isRunnable,
  summarizeQueue,
  withoutId,
  type DownloadTask,
  type QualityKey,
  type QueueFilter,
} from "./queue";

type UseDownloadQueueOptions = {
  queue: DownloadTask[];
  setQueue: Dispatch<SetStateAction<DownloadTask[]>>;
  downloading: boolean;
};

/** 队列视图状态（筛选、选择、取消）与任务状态转换。 */
export function useDownloadQueue({ queue, setQueue, downloading }: UseDownloadQueueOptions) {
  const [filter, setFilter] = useState<QueueFilter>("all");
  const [selecting, setSelecting] = useState(false);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(() => new Set());
  const [cancelling, setCancelling] = useState<Set<string>>(() => new Set());
  const [cancelError, setCancelError] = useState<string>();
  const [folderError, setFolderError] = useState<string>();
  const [directoryError, setDirectoryError] = useState(false);
  const [openingDirectory, setOpeningDirectory] = useState(false);

  const { counts, visibleTasks, runnable } = useMemo(() => summarizeQueue(queue, filter), [queue, filter]);
  const selectable = selecting ? visibleTasks.filter(canRemoveTask) : [];
  const visibleSelectedIds = selectable.filter(({ id }) => selectedIds.has(id)).map(({ id }) => id);

  useEffect(() => {
    if (!downloading) setCancelling((current) => current.size ? new Set() : current);
  }, [downloading]);

  const changeFilter = useCallback((next: QueueFilter) => {
    setFilter(next);
    setSelectedIds(new Set());
  }, []);

  const selectTask = useCallback((id: string, checked: boolean) => {
    setSelectedIds((current) => checked ? new Set(current).add(id) : withoutId(current, id));
  }, []);

  const toggleSelection = useCallback(() => {
    setSelecting((current) => !current);
    setSelectedIds(new Set());
  }, []);

  const selectAll = useCallback((checked: boolean) => {
    setSelectedIds(new Set(checked ? selectable.map(({ id }) => id) : []));
  }, [selectable]);

  const removeTasks = useCallback((ids: string[]) => {
    const removing = new Set(ids);
    setQueue((current) => current.filter((task) => !removing.has(task.id) || !canRemoveTask(task)));
    setSelectedIds((current) => new Set([...current].filter((id) => !removing.has(id))));
    setFolderError((current) => current && removing.has(current) ? undefined : current);
  }, [setQueue]);

  const removeTask = useCallback((id: string) => removeTasks([id]), [removeTasks]);

  const changeResolution = useCallback((id: string, height: number | undefined, formatId?: string) => {
    setQueue((current) => current.map((task) => task.id === id && canChangeResolution(task)
      && (height === undefined || task.heights?.includes(height))
      && (formatId === undefined || task.formats?.some((format) => format.id === formatId))
      ? { ...task, selectedHeight: height, selectedFormatId: formatId } : task));
  }, [setQueue]);

  const changeQualityForTasks = useCallback((ids: string[], quality: QualityKey) => {
    const targets = new Set(ids);
    // 批量修改后清掉逐任务的手动选择，让新的分辨率预设重新参与计算。
    setQueue((current) => current.map((task) => targets.has(task.id) && canChangeResolution(task)
      ? { ...task, quality, selectedHeight: undefined, selectedFormatId: undefined }
      : task));
  }, [setQueue]);

  const replaceLink = useCallback((id: string, url: URL) => {
    if (queue.some((task) => task.id !== id && task.url === url.href)) return false;
    setQueue((current) => current.map((task) => task.id === id && task.needsLink && task.status !== "completed"
      ? { ...task, url: url.href, host: url.hostname, needsLink: undefined, status: "waiting", error: undefined }
      : task));
    return true;
  }, [queue, setQueue]);

  const retryPreview = useCallback((id: string) => {
    setQueue((current) => current.map((task) => task.id === id && canChangeResolution(task)
      ? { ...task, previewResolved: false, previewRevision: (task.previewRevision ?? 0) + 1 } : task));
  }, [setQueue]);

  const invalidatePreviews = useCallback(() => {
    setQueue((current) => current.map((task) => isRunnable(task)
      ? {
        ...task,
        previewResolved: false,
        previewRevision: (task.previewRevision ?? 0) + 1,
        heights: undefined,
        formats: undefined,
        // The old list is gone, so a manual pick can no longer be honored.
        selectedHeight: undefined,
        selectedFormatId: undefined,
      } : task));
  }, [setQueue]);

  const openFolder = useCallback((task: DownloadTask) => {
    if (!canOpenTaskFolder(task)) return;
    setFolderError(undefined);
    void invoke("open_download_folder", { id: task.id }).catch(() => setFolderError(task.id));
  }, []);

  const cancelTask = useCallback(async (id: string) => {
    setCancelError(undefined);
    setCancelling((current) => new Set(current).add(id));
    try {
      if (await invoke<boolean>("cancel_download", { id })) return;
      setCancelError(id);
    } catch {
      setCancelError(id);
    }
    setCancelling((current) => withoutId(current, id));
  }, []);

  const openDirectory = useCallback(async () => {
    setDirectoryError(false);
    setOpeningDirectory(true);
    try {
      await invoke("open_download_directory");
    } catch {
      setDirectoryError(true);
    } finally {
      setOpeningDirectory(false);
    }
  }, []);

  const prepareForStart = useCallback(() => {
    changeFilter("all");
    setSelecting(false);
    setCancelError(undefined);
    setCancelling(new Set());
  }, [changeFilter]);

  return {
    filter,
    selecting,
    selectedIds,
    cancelling,
    cancelError,
    folderError,
    directoryError,
    openingDirectory,
    counts,
    visibleTasks,
    runnable,
    selectable,
    visibleSelectedIds,
    changeFilter,
    selectTask,
    toggleSelection,
    selectAll,
    removeTasks,
    removeTask,
    changeResolution,
    changeQualityForTasks,
    retryPreview,
    replaceLink,
    invalidatePreviews,
    openFolder,
    cancelTask,
    openDirectory,
    prepareForStart,
  };
}
