use super::{Queue, Task, download_tasks::PreviewState};
use qt_hook_download::{snapshot::JobSnapshot, video::PreviewFormat};
use serde::{Deserialize, Serialize};
use std::{fs, io, path::Path};
use tempfile::NamedTempFile;
#[derive(Serialize, Deserialize, PartialEq)]
pub(super) struct SavedTask {
    job: JobSnapshot,
    created_at: i64,
    quality: Option<u16>,
    heights: Vec<u16>,
    formats: Vec<PreviewFormat>,
    selection_fallback: bool,
    needs_auth: bool,
    #[serde(default)]
    preview_incomplete: bool,
}

pub(super) fn snapshot(tasks: &[Task]) -> Vec<SavedTask> {
    tasks
        .iter()
        .filter_map(|task| {
            Some(SavedTask {
                job: task.job.snapshot(&task.url)?,
                created_at: task.created_at,
                quality: task.quality,
                heights: task.heights.clone(),
                formats: task.formats.clone(),
                selection_fallback: task.selection_fallback,
                needs_auth: task.preview == PreviewState::NeedsAuth,
                preview_incomplete: matches!(
                    task.preview,
                    PreviewState::Probing | PreviewState::Failed
                ),
            })
        })
        .collect()
}

pub(super) fn restore(path: &Path, queue: &Queue) -> io::Result<Vec<Task>> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut saved: Vec<_> = serde_json::from_slice::<Vec<SavedTask>>(&bytes)?
        .into_iter()
        .enumerate()
        .collect();
    // 老快照没有队列位置，仍按原卡片顺序恢复。
    saved.sort_by_key(|(_, item)| (item.job.queue_order.is_none(), item.job.queue_order));
    // 先校验整批，避免坏条目之前的任务留在队列中却没有卡片。
    for (_, item) in &saved {
        if !item.job.directory.is_absolute() || qt_hook_download::parse_link(&item.job.url).is_err()
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    let mut tasks = Vec::with_capacity(saved.len());
    for (index, item) in saved {
        let media = item.job.data.media.clone();
        let url = item.job.url.clone();
        let job = queue
            .restore(item.job)
            .map_err(|_| io::ErrorKind::InvalidData)?;
        let mut task = Task::new(job, url, &media);
        task.created_at = item.created_at;
        task.quality = item.quality;
        task.selected_height = media.height.filter(|_| media.exact_height);
        task.selected_format_id = media.format_id.filter(|_| media.exact_height);
        task.selection_fallback = item.selection_fallback;
        task.heights = item.heights;
        task.formats = item.formats;
        task.preview = if item.needs_auth {
            PreviewState::NeedsAuth
        } else if item.preview_incomplete {
            PreviewState::Failed
        } else {
            PreviewState::Done
        };
        tasks.push((index, task));
    }
    tasks.sort_unstable_by_key(|(index, _)| *index);
    Ok(tasks.into_iter().map(|(_, task)| task).collect())
}

pub(super) fn save(path: &Path, tasks: &[SavedTask]) -> io::Result<()> {
    let dir = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(dir)?;
    let mut file = NamedTempFile::new_in(dir)?;
    {
        use io::Write;
        let mut buffer = io::BufWriter::new(&mut file);
        serde_json::to_writer(&mut buffer, tasks)?;
        buffer.flush()?;
    }
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use qt_hook_download::{
        Error, State,
        history::History,
        media::{Entry, Media},
        snapshot::SavedState,
    };

    fn paused_queue(dir: &Path) -> Queue {
        let queue = Queue::start(
            History::start(dir.join("history.json")),
            dir.join("tools"),
            dir.join("auth.json"),
        );
        queue.pause(true);
        queue
    }

    #[tokio::test]
    async fn restart_preserves_order_and_removal() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        let path = dir.join("tasks.json");
        let queue = paused_queue(dir);
        assert!(restore(&path, &queue)?.is_empty());
        let mut tasks = Vec::new();
        for i in 0..5 {
            let entry = Entry {
                url: format!("https://example.org/{i}"),
                title: format!("视频{i}"),
                thumbnail: None,
                duration: Some(120.0),
            };
            let media = Media {
                height: Some(1080),
                ..Media::default()
            };
            let job = queue
                .add(&entry, dir.to_owned(), 300, media.clone())
                .map_err(|_| io::ErrorKind::InvalidData)?;
            let mut task = Task::new(job, entry.url, &media);
            task.heights = vec![720, 1080];
            task.set_resolution("720p");
            tasks.push(task);
        }
        let retry = queue
            .restore(snapshot(&tasks)[0].job.clone())
            .map_err(|_| io::ErrorKind::InvalidData)?;
        tasks[0].job = retry;
        let mut saved = snapshot(&tasks);
        saved[0].job.status = SavedState::Interrupted;
        saved[0].job.percent = Some(65);
        saved[1].job.status = SavedState::Paused;
        saved[2].job.status = SavedState::Done;
        saved[3].job.status = SavedState::Failed(Error::Transfer);
        save(&path, &saved)?;
        drop(tasks);
        drop(queue);
        let queue = paused_queue(dir);
        let mut restored = restore(&path, &queue)?;
        tokio::task::yield_now().await;
        assert_eq!(
            restored.iter().map(|t| t.job.state()).collect::<Vec<_>>(),
            [
                State::Waiting,
                State::Paused,
                State::Done,
                State::Failed(Error::Transfer),
                State::Waiting
            ]
        );
        assert_eq!(restored[0].job.last_percent(), Some(65));
        assert_eq!(restored[0].selected_height, Some(720));
        assert_eq!(restored[0].quality, Some(1080));
        assert_eq!(restored[0].job.data().title, "视频0");
        let batch = snapshot(&restored);
        assert_eq!(batch[0].job.rate, 300);
        assert!(
            matches!((batch[0].job.queue_order, batch[4].job.queue_order),
            (Some(retried), Some(waiting)) if waiting < retried)
        );
        assert!(!dir.join("history.json").exists());
        restored.clear();
        save(&path, &snapshot(&restored))?;
        assert!(restore(&path, &queue)?.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn corrupt_file_is_not_replaced() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("tasks.json");
        fs::write(&path, b"[{")?;
        assert!(restore(&path, &paused_queue(dir.path())).is_err());
        assert_eq!(fs::read(path)?, b"[{");
        Ok(())
    }
}
