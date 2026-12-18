use serde::{Deserialize, Serialize};
use std::{
    cmp::Reverse,
    fs, io,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;
use tokio::sync::{mpsc, watch};

const LIMIT: usize = 100;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub title: String,
    pub directory: PathBuf,
    pub timestamp: i64,
    pub success: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryError {
    Loading,
    Read,
    Write,
}

enum Command {
    Record(Record),
    Clear,
}

#[derive(Clone)]
pub struct History {
    sender: mpsc::UnboundedSender<Command>,
    snapshot: watch::Receiver<Result<Vec<Record>, HistoryError>>,
}

impl History {
    pub fn start(path: PathBuf) -> Self {
        let (sender, mut incoming) = mpsc::unbounded_channel();
        let (updates, snapshot) = watch::channel(Err(HistoryError::Loading));
        tokio::spawn(async move {
            let source = path.clone();
            let Ok(Ok(mut records)) = tokio::task::spawn_blocking(move || load(&source)).await
            else {
                // 无法确认原始内容时，连已排队的清除操作也不能覆盖文件。
                let _ = updates.send_replace(Err(HistoryError::Read));
                return;
            };
            let _ = updates.send_replace(Ok(records.clone()));
            while let Some(command) = incoming.recv().await {
                match command {
                    Command::Record(record) => {
                        let index = records.partition_point(|r| r.timestamp > record.timestamp);
                        records.insert(index, record);
                        records.truncate(LIMIT);
                    }
                    Command::Clear => records.clear(),
                }
                let target = path.clone();
                let pending = records.clone();
                let result = tokio::task::spawn_blocking(move || {
                    save(&target, &pending)?;
                    Ok::<_, io::Error>(pending)
                })
                .await;
                let _ = updates.send_replace(match result {
                    Ok(Ok(saved)) => Ok(saved),
                    _ => Err(HistoryError::Write),
                });
            }
        });
        Self { sender, snapshot }
    }

    pub fn record(&self, record: Record) {
        let _ = self.sender.send(Command::Record(record));
    }

    pub fn clear(&self) {
        let _ = self.sender.send(Command::Clear);
    }

    /// 只读取后台发布的快照，不等待排队中的操作。
    pub fn snapshot(&self) -> Result<Vec<Record>, HistoryError> {
        self.snapshot.borrow().clone()
    }
}

fn load(path: &Path) -> io::Result<Vec<Record>> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut records: Vec<Record> = serde_json::from_slice(&bytes)?;
    records.sort_by_key(|record| Reverse(record.timestamp));
    records.truncate(LIMIT);
    Ok(records)
}

fn save(path: &Path, records: &[Record]) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let mut temp = NamedTempFile::new_in(parent)?;
    serde_json::to_writer(&mut temp, records)?;
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::runtime::Builder;

    fn record(timestamp: i64) -> Record {
        Record {
            title: format!("下载 {timestamp}"),
            directory: PathBuf::from("downloads"),
            timestamp,
            success: timestamp >= 0,
        }
    }

    #[test]
    fn loads_latest_and_queues_updates_during_startup() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("history.json");
        let input: Vec<_> = (0..105).map(record).collect();
        fs::write(&path, serde_json::to_vec(&input)?)?;
        let expected: Vec<_> = (5..105).rev().map(record).collect();
        assert_eq!(load(&path)?, expected);

        Builder::new_current_thread().build()?.block_on(async {
            let history = History::start(path.clone());
            history.clone().record(record(106));
            history.record(record(-1));
            let mut updates = history.snapshot.clone();
            drop(history);
            while updates.changed().await.is_ok() {}
            let mut expected = expected;
            expected.insert(0, record(106));
            expected.truncate(LIMIT);
            assert_eq!(*updates.borrow(), Ok(expected.clone()));
            let saved: Vec<Record> = serde_json::from_slice(&fs::read(path)?)?;
            assert_eq!(saved, expected);
            Ok(())
        })
    }

    #[test]
    fn snapshot_is_memory_only_and_clear_persists() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("nested/history.json");
        Builder::new_current_thread().build()?.block_on(async {
            let mut history = History::start(path.clone());
            history.snapshot.changed().await?;
            assert_eq!(history.snapshot(), Ok(Vec::new()));
            history.record(record(-1));
            history.snapshot.changed().await?;
            let json: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
            assert_eq!(json[0].as_object().map(|fields| fields.len()), Some(4));
            fs::remove_file(&path)?;
            assert_eq!(history.snapshot(), Ok(vec![record(-1)]));
            history.clear();
            history.snapshot.changed().await?;
            assert_eq!(history.snapshot(), Ok(Vec::new()));
            assert_eq!(fs::read(path)?, b"[]");
            Ok(())
        })
    }

    #[test]
    fn invalid_file_survives_record_and_clear() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("history.json");
        fs::write(&path, b"[")?;
        Builder::new_current_thread().build()?.block_on(async {
            let mut history = History::start(path.clone());
            history.record(record(1));
            history.clear();
            while history.snapshot.changed().await.is_ok() {}
            assert_eq!(history.snapshot(), Err(HistoryError::Read));
        });
        assert_eq!(fs::read(path)?, b"[");
        Ok(())
    }
}
