use super::*;
use history::{History, Record};
use snapshot::{JobSnapshot, SavedState};

#[derive(Clone, Copy)]
pub(super) struct JobState {
    pub(super) state: State,
    pub(super) percent: Option<u8>,
    pub(super) queue_order: Option<u64>,
}

fn enqueue(
    sender: &mpsc::UnboundedSender<Request>,
    order: &Mutex<u64>,
    req: Request,
    initial: State,
) -> Result<(), Error> {
    // 序号分配与发送串行化，重入队也必须经过这里。
    let mut order = order.lock().map_err(|_| Error::Queue)?;
    *order += 1;
    req.state.send_modify(|current| {
        current.state = initial;
        current.queue_order = Some(*order);
    });
    sender.send(req).map_err(|_| Error::Queue)
}

impl Request {
    pub(super) fn publish(&self, state: State) {
        self.state.send_modify(|current| {
            if let State::Running(Some(progress)) = state {
                current.percent = progress.percent.or(current.percent);
            }
            current.state = state;
            if !matches!(state, State::Waiting | State::Running(_)) {
                current.queue_order = None;
            }
        });
    }
}

impl Queue {
    pub fn start(history: History, tools: PathBuf, auth_path: PathBuf) -> Self {
        let (sender, mut incoming) = mpsc::unbounded_channel::<Request>();
        let (paused, mut gate) = watch::channel(false);
        let weak = sender.downgrade();
        let order = Arc::new(Mutex::new(0));
        let worker_order = Arc::clone(&order);
        tokio::spawn(async move {
            while let Some(mut req) = incoming.recv().await {
                // 让子进程句柄活过 select，暂停或取消后先回收再取下一项。
                let result = loop {
                    let mut child = None;
                    let outcome = {
                        let work = async {
                            if gate.wait_for(|p| !*p).await.is_err() {
                                return Some(Err(Error::Queue));
                            }
                            let percent = req.state.borrow().percent.or(Some(0));
                            req.publish(State::Running(Some(Progress {
                                percent,
                                speed: None,
                            })));
                            let media = req
                                .data
                                .lock()
                                .map(|data| data.media.clone())
                                .unwrap_or_else(|error| error.into_inner().media.clone());
                            let transfer = download(&tools, &auth_path, &req, media, &mut child);
                            match select(Box::pin(transfer), Box::pin(gate.wait_for(|p| *p))).await
                            {
                                Either::Left((result, _)) => Some(result),
                                Either::Right((Ok(_), _)) => None,
                                Either::Right((Err(_), _)) => Some(Err(Error::Queue)),
                            }
                        };
                        let mut control = req.control.clone();
                        let stop = control.wait_for(|c| *c != Control::Run);
                        match select(Box::pin(stop), Box::pin(work)).await {
                            Either::Left((Ok(c), _)) if *c == Control::Pause => State::Paused,
                            Either::Left(_) => State::Cancelled,
                            Either::Right((Some(Ok(())), _)) => State::Done,
                            Either::Right((Some(Err(e)), _)) => State::Failed(e),
                            Either::Right((None, _)) => State::Waiting,
                        }
                    };
                    if let Some(mut child) = child
                        && child.id().is_some()
                    {
                        let _ = child.kill().await;
                    }
                    if outcome != State::Waiting {
                        break outcome;
                    }
                    // 全局暂停保留队首位置，单项暂停与取消仍由控制通道处理。
                    req.publish(State::Waiting);
                };
                req.publish(result);
                if result == State::Paused {
                    let back = weak.clone();
                    let order = Arc::clone(&worker_order);
                    tokio::spawn(async move {
                        let resume = req
                            .control
                            .wait_for(|c| *c != Control::Pause)
                            .await
                            .is_ok_and(|v| *v == Control::Run);
                        if resume && let Some(tx) = back.upgrade() {
                            let _ = enqueue(&tx, &order, req, State::Waiting);
                        } else {
                            req.publish(State::Cancelled);
                        }
                    });
                } else if result != State::Cancelled {
                    history.record(Record {
                        title: req
                            .data
                            .lock()
                            .map(|data| data.title.clone())
                            .unwrap_or_default(),
                        directory: req.directory,
                        timestamp: std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_secs() as i64,
                        success: result == State::Done,
                    });
                }
            }
        });
        Self {
            sender,
            paused,
            order,
        }
    }
    pub fn pause(&self, value: bool) {
        self.paused.send_replace(value);
    }
    pub fn add(
        &self,
        entry: &Entry,
        directory: PathBuf,
        rate: u32,
        media: Media,
    ) -> Result<Job, Error> {
        self.restore(JobSnapshot {
            url: entry.url.clone(),
            directory,
            rate,
            data: JobData {
                media,
                title: entry.title.clone(),
                thumbnail: entry.thumbnail.clone(),
                duration: entry.duration,
            },
            resolution: None,
            status: SavedState::Waiting,
            percent: None,
            queue_order: None,
        })
    }

    /// 批量恢复前由调用方暂停队列。终态任务仅构造句柄，不进入下载循环。
    pub fn restore(&self, snapshot: JobSnapshot) -> Result<Job, Error> {
        let JobSnapshot {
            url,
            directory,
            rate,
            mut data,
            resolution,
            status,
            percent,
            ..
        } = snapshot;
        let url = parse_link(&url)?;
        if !directory.is_absolute() {
            return Err(Error::Folder);
        }
        data.title = if data.title.is_empty() || data.title.contains("://") {
            url.host_str().ok_or(Error::Link)?.to_owned()
        } else {
            data.title.chars().take(200).collect()
        };
        let initial = match status {
            SavedState::Waiting | SavedState::Interrupted => State::Waiting,
            SavedState::Paused => State::Paused,
            SavedState::Done => State::Done,
            SavedState::Failed(error) => State::Failed(error),
        };
        let (state, rx) = watch::channel(JobState {
            state: initial,
            percent,
            queue_order: None,
        });
        let (control, stop) = watch::channel(if initial == State::Paused {
            Control::Pause
        } else {
            Control::Run
        });
        let job = Job {
            directory: directory.clone(),
            rate,
            data: Arc::new(Mutex::new(data)),
            resolution: Arc::new(resolution.map(OnceLock::from).unwrap_or_default()),
            logs: Arc::default(),
            state: rx,
            control,
        };
        if initial.is_queued() {
            enqueue(
                &self.sender,
                &self.order,
                Request {
                    url,
                    directory,
                    rate,
                    data: Arc::clone(&job.data),
                    state,
                    resolution: Arc::clone(&job.resolution),
                    logs: Arc::clone(&job.logs),
                    control: stop,
                },
                initial,
            )?;
        }
        Ok(job)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const URL: &str = "https://example.org";

    fn queue() -> (Queue, mpsc::UnboundedReceiver<Request>) {
        let (sender, incoming) = mpsc::unbounded_channel();
        (
            Queue {
                sender,
                paused: watch::channel(true).0,
                order: Arc::default(),
            },
            incoming,
        )
    }

    fn saved(status: SavedState) -> JobSnapshot {
        JobSnapshot {
            url: URL.into(),
            directory: std::env::temp_dir(),
            rate: 3,
            data: JobData {
                title: "标题".into(),
                media: Media::default(),
                thumbnail: None,
                duration: Some(12.5),
            },
            resolution: Some((1920, 1080)),
            status,
            percent: Some(42),
            queue_order: None,
        }
    }

    #[tokio::test]
    async fn resumed_request_gets_a_new_tail_position() -> Result<(), Error> {
        let temp = tempfile::tempdir().map_err(|_| Error::Folder)?;
        let dir = temp.path().to_owned();
        let q = Queue::start(History::start(dir.join("history.json")), dir.clone(), dir);
        q.pause(true);
        let first = q.restore(saved(SavedState::Paused))?;
        let second = q.restore(saved(SavedState::Waiting))?;
        let mut updates = first.subscribe();
        timeout(Duration::from_secs(2), async {
            while first
                .snapshot(URL)
                .is_some_and(|job| job.queue_order.is_some())
            {
                updates.changed().await;
            }
        })
        .await
        .map_err(|_| Error::Queue)?;
        first.pause(false);
        timeout(Duration::from_secs(2), async {
            loop {
                if let Some(order) = first.snapshot(URL).and_then(|job| job.queue_order) {
                    assert_eq!(
                        second.snapshot(URL).and_then(|job| job.queue_order),
                        Some(order - 1)
                    );
                    break;
                }
                updates.changed().await;
            }
        })
        .await
        .map_err(|_| Error::Queue)?;
        Ok(())
    }

    #[test]
    fn terminal_snapshots_never_enqueue() -> Result<(), Error> {
        let (q, mut incoming) = queue();
        for status in [SavedState::Done, SavedState::Failed(Error::Transfer)] {
            let snapshot = saved(status);
            let job = q.restore(snapshot.clone())?;
            assert_eq!(job.snapshot(URL), Some(snapshot));
            assert_eq!(job.subscribe().current(), job.state());
            assert!(incoming.is_empty());
        }
        incoming.close();
        assert!(q.restore(saved(SavedState::Done)).is_ok());
        assert!(matches!(
            q.restore(saved(SavedState::Waiting)),
            Err(Error::Queue)
        ));
        Ok(())
    }

    #[test]
    fn restore_validates_link_and_folder() {
        let (q, _incoming) = queue();
        let mut snapshot = saved(SavedState::Paused);
        snapshot.directory = "relative".into();
        assert!(matches!(q.restore(snapshot.clone()), Err(Error::Folder)));
        snapshot.url = "file:///tmp/file".into();
        assert!(matches!(q.restore(snapshot), Err(Error::Link)));
    }

    #[test]
    fn progress_survives_merge_pause_and_interruption() -> Result<(), Error> {
        let (q, mut incoming) = queue();
        let job = q.restore(saved(SavedState::Interrupted))?;
        assert_eq!(job.state(), State::Waiting);
        assert_eq!(job.last_percent(), Some(42));
        let req = incoming.try_recv().map_err(|_| Error::Queue)?;
        req.publish(State::Running(progress("QT: 57%|120")));
        req.publish(State::Running(progress("QT: NA|120")));
        req.publish(State::Running(None));
        let mut expected = saved(SavedState::Interrupted);
        expected.percent = Some(57);
        expected.queue_order = Some(1);
        assert_eq!(job.snapshot(URL), Some(expected.clone()));
        req.publish(State::Paused);
        job.pause(true);
        expected.status = SavedState::Paused;
        expected.queue_order = None;
        assert_eq!(job.snapshot(URL), Some(expected));
        assert_eq!(job.last_percent(), Some(57));
        req.publish(State::Running(None));
        job.cancel();
        assert_eq!(job.snapshot(URL), None);
        Ok(())
    }

    #[test]
    fn closed_state_preserves_terminal_value() -> Result<(), Error> {
        let (q, mut incoming) = queue();
        for (state, expected) in [
            (State::Done, State::Done),
            (State::Running(None), State::Cancelled),
        ] {
            let job = q.restore(saved(SavedState::Waiting))?;
            let req = incoming.try_recv().map_err(|_| Error::Queue)?;
            req.publish(state);
            drop(req);
            assert_eq!(job.state(), expected);
        }
        Ok(())
    }

    #[test]
    fn paused_queue_skips_cancelled() -> std::io::Result<()> {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let tmp = tempfile::tempdir()?;
                let q = Queue::start(
                    History::start(tmp.path().join("history.json")),
                    tmp.path().join("tools"),
                    tmp.path().join("download-auth.json"),
                );
                q.pause(true);
                let job = q
                    .add(
                        &Entry {
                            title: String::new(),
                            url: URL.into(),
                            thumbnail: None,
                            duration: None,
                        },
                        tmp.path().into(),
                        7,
                        Media::default(),
                    )
                    .map_err(|_| std::io::Error::other("enqueue"))?;
                tokio::task::yield_now().await;
                assert_eq!(job.state(), State::Waiting);
                job.pause(true);
                tokio::task::yield_now().await;
                assert_eq!(job.state(), State::Paused);
                let snapshot = job
                    .snapshot(URL)
                    .ok_or_else(|| std::io::Error::other("snapshot"))?;
                assert_eq!(snapshot.rate, 7);
                assert_eq!(snapshot.data.title, "example.org");
                let json = serde_json::to_string(&snapshot)?;
                let restored = q
                    .restore(serde_json::from_str(&json)?)
                    .map_err(|_| std::io::Error::other("restore"))?;
                assert_eq!(restored.state(), State::Paused);
                job.pause(false);
                assert_eq!(job.state(), State::Waiting);
                job.cancel();
                tokio::task::yield_now().await;
                assert_eq!(job.state(), State::Cancelled);
                assert_eq!(job.snapshot(URL), None);
                q.pause(false);
                tokio::task::yield_now().await;
                assert_eq!(restored.state(), State::Paused);
                restored.cancel();
                Ok(())
            })
    }
}
