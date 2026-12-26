use super::{Entry, Error, Queue, State, Task};
use qt_hook_download::Job;

pub(super) fn retry(
    tasks: &mut [Task],
    id: u64,
    queue: &Queue,
    rate: &str,
) -> Result<Option<Job>, Error> {
    let Some(index) = tasks.iter().position(|task| task.id == id) else {
        return Ok(None);
    };
    let task = &tasks[index];
    if !matches!(task.job.state(), State::Failed(_))
        || tasks.iter().any(|other| {
            other.url == task.url
                && other.job.directory == task.job.directory
                && other.format == task.format
                && other.job.state().is_active()
        })
    {
        return Ok(None);
    }
    let data = task.job.data();
    let entry = Entry {
        url: task.url.clone(),
        title: data.title,
        thumbnail: data.thumbnail,
        duration: data.duration,
    };
    let job = queue.add(
        &entry,
        task.job.directory.clone(),
        rate.parse().map_err(|_| Error::Folder)?,
        task.media(),
    )?;
    let task = &mut tasks[index];
    if task.preview == super::download_tasks::PreviewState::Probing {
        task.cancel_probe();
        task.preview = super::download_tasks::PreviewState::Failed;
    }
    task.job = job.clone();
    Ok(Some(job))
}

#[cfg(test)]
mod tests {
    use super::super::download_tasks::PreviewState;
    use super::*;
    use qt_hook_download::{
        history::History,
        media::{Format, Media},
        video::{PreviewFormat, VideoPreview},
    };

    #[tokio::test]
    async fn retry_failed_job_once_with_latest_selection() -> Result<(), String> {
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        let path = dir.path();
        let queue = Queue::start(
            History::start(path.join("history.json")),
            path.join("tools"),
            path.join("auth.json"),
        );
        let entry = Entry {
            url: "https://example.org/video".into(),
            title: "demo".into(),
            thumbnail: None,
            duration: Some(10.0),
        };
        let media = Media {
            format: Format::Mp4,
            height: Some(1080),
            format_id: None,
            exact_height: false,
        };
        // 文件不能作为下载目录，稳定触发真实队列失败且不访问网络。
        let folder = path.join("file");
        std::fs::write(&folder, []).map_err(|e| e.to_string())?;
        let job = queue
            .add(&entry, folder.clone(), 0, media.clone())
            .map_err(|e| format!("{e:?}"))?;
        let mut updates = job.subscribe();
        while updates.current().is_active() {
            updates.changed().await;
        }
        assert_eq!(job.state(), State::Failed(Error::Folder));
        queue.pause(true);
        let mut tasks = [Task::new(job, entry.url, &media)];
        let task = &mut tasks[0];
        let id = task.id;
        let mut preview = VideoPreview {
            title: None,
            thumbnail: None,
            duration: None,
            heights: vec![720],
            formats: vec![PreviewFormat {
                id: "64".into(),
                height: 720,
                ext: "mp4".into(),
                label: "720P".into(),
            }],
            cookie_issue: None,
        };
        task.apply_preview(preview.clone());
        task.set_resolution("id:64");
        assert!(retry(&mut tasks, id, &queue, "invalid").is_err());
        assert_eq!(tasks[0].job.state(), State::Failed(Error::Folder));
        let job = retry(&mut tasks, id, &queue, "5")
            .map_err(|e| format!("{e:?}"))?
            .ok_or("retry skipped")?;
        assert_eq!(job.directory, folder);
        assert_eq!(job.state(), State::Waiting);
        assert_eq!(job.data().title, "demo");
        let selected = job.data().media;
        assert_eq!(selected.format, Format::Mp4);
        assert_eq!(selected.height, Some(720));
        assert!(selected.exact_height);
        assert_eq!(selected.format_id.as_deref(), Some("64"));
        assert!(matches!(retry(&mut tasks, id, &queue, "5"), Ok(None)));
        assert_eq!(tasks[0].preview, PreviewState::Done);
        preview.formats[0].id = "65".into();
        tasks[0].apply_preview(preview.clone());
        assert!(tasks[0].selection_fallback);
        assert_eq!(job.data().media.format_id.as_deref(), Some("65"));
        tasks[0].set_resolution("id:65");
        assert!(!tasks[0].selection_fallback);
        preview.formats[0].ext = "webm".into();
        tasks[0].apply_preview(preview);
        assert!(tasks[0].selection_fallback);
        assert_eq!(job.data().media.height, Some(1080));
        assert!(!job.data().media.exact_height);
        Ok(())
    }
}
