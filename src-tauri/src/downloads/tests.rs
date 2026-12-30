use super::*;
use std::error::Error as StdError;

#[tokio::test]
async fn invalid_batch_does_not_leave_hidden_jobs() -> Result<(), Box<dyn StdError>> {
    let dir = tempfile::tempdir()?;
    let mut service = Downloads::new(dir.path().to_owned());
    service.destination.folder = dir.path().display().to_string();
    let item = |url: &str| Item {
        url: url.into(),
        title: String::new(),
        duration: None,
    };
    assert_eq!(
        service.apply(Action::Add {
            items: vec![
                item("https://example.org/video.mp4"),
                item("file:///etc/example")
            ],
            format: Format::Mp4,
            height: None
        }),
        Err(Error::Link)
    );
    service.sync();
    assert_eq!(service.view["tasks"], json!([]));
    Ok(())
}

#[tokio::test]
async fn invalid_pasted_cookie_reports_specific_reason_code() -> Result<(), Box<dyn StdError>> {
    let dir = tempfile::tempdir()?;
    let mut service = Downloads::new(dir.path().to_owned());
    let settings = qt_hook_download::auth::DownloadAuthSettings {
        mode: qt_hook_download::auth::CookieMode::File,
        ..Default::default()
    };
    let error = service
        .apply(Action::Options {
            folder: dir.path().display().to_string(),
            rate: 0,
            settings,
            // HotCleaner 风格备份对象不是 Cookie JSON 数组，也不是 Netscape。
            pasted_cookie: Some(
                r#"{"url":"https://example.com","version":2,"data":"opaque"}"#.to_owned(),
            ),
        })
        .unwrap_err();
    assert_eq!(error, Error::Auth);
    assert_eq!(service.auth_error, Some("download_auth_invalid_file"));
    Ok(())
}

#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires ffmpeg, yt-dlp and a loopback TCP listener"]
async fn local_video_survives_pause_and_restart() -> Result<(), Box<dyn StdError>> {
    use std::{
        io::{self, BufRead, BufReader, Write},
        net::{TcpListener, TcpStream},
        process::Command,
        sync::atomic::{AtomicBool, Ordering},
    };
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("synthetic.mp4");
    assert!(
        Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=256x144:rate=30",
                "-t",
                "12",
                "-c:v",
                "mpeg4",
                "-q:v",
                "2"
            ])
            .arg(&source)
            .status()?
            .success()
    );
    let bytes = Arc::new(std::fs::read(source)?);
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}/video.mp4", listener.local_addr()?);
    let range = Arc::new(AtomicBool::new(false));
    struct Server(std::net::SocketAddr);
    impl Drop for Server {
        fn drop(&mut self) {
            if let Ok(mut stream) = TcpStream::connect(self.0) {
                let _ = stream.write_all(b"STOP / HTTP/1.0\r\n\r\n");
            }
        }
    }
    fn serve(mut stream: TcpStream, media: &[u8], range: &AtomicBool) -> io::Result<bool> {
        let mut r = BufReader::new(&mut stream);
        let mut line = String::new();
        r.read_line(&mut line)?;
        if line.starts_with("STOP ") {
            return Ok(false);
        }
        let head = line.starts_with("HEAD ");
        let mut offset = 0;
        loop {
            line.clear();
            if r.read_line(&mut line)? == 0 || line == "\r\n" {
                break;
            }
            if let Some(value) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                offset = value
                    .split('-')
                    .next()
                    .and_then(|x| x.parse::<usize>().ok())
                    .unwrap_or_default()
                    .min(media.len());
            }
        }
        if offset > 0 && offset < media.len() {
            write!(
                stream,
                "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {}-{}/{}\r\n",
                offset,
                media.len() - 1,
                media.len()
            )?;
            range.store(true, Ordering::Relaxed);
        } else {
            write!(stream, "HTTP/1.1 200 OK\r\n")?;
            offset = 0;
        }
        write!(
            stream,
            "Content-Type: video/mp4\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
            media.len() - offset
        )?;
        if !head {
            for chunk in media[offset..].chunks(8192) {
                if stream.write_all(chunk).is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
        }
        Ok(true)
    }
    let _server = Server(listener.local_addr()?);
    std::thread::spawn({
        let media = bytes.clone();
        let range = range.clone();
        move || {
            for stream in listener.incoming().flatten() {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                if matches!(serve(stream, &media, &range), Ok(false)) {
                    break;
                }
            }
        }
    });
    let mut service = Downloads::new(dir.path().to_owned());
    service.destination.folder = dir.path().join("output").display().to_string();
    let err = |e: Error| io::Error::other(format!("{e:?}"));
    service
        .apply(Action::Add {
            items: vec![Item {
                url,
                title: "Synthetic".into(),
                duration: Some(12.0),
            }],
            format: Format::Mp4,
            height: None,
        })
        .map_err(err)?;
    let (id, job) = {
        let tasks = service.tasks.lock().map_err(|_| io::Error::other("lock"))?;
        (tasks[0].id, tasks[0].job.clone())
    };
    service.sync();
    assert_eq!(job.state(), State::Waiting);
    service
        .apply(Action::Pause { paused: false })
        .map_err(err)?;
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            assert!(
                !matches!(job.state(), State::Failed(_) | State::Done),
                "{:?}",
                job.logs()
            );
            let partial = std::fs::read_dir(dir.path().join("output"))
                .into_iter()
                .flatten()
                .flatten()
                .any(|entry| {
                    entry.path().extension().is_some_and(|e| e == "part")
                        && entry.metadata().is_ok_and(|m| m.len() >= 64 * 1024)
                });
            if partial && job.last_percent().unwrap_or_default() > 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    })
    .await?;
    service
        .apply(Action::Tasks {
            ids: vec![id],
            operation: Operation::Pause,
        })
        .map_err(err)?;
    tokio::time::timeout(Duration::from_secs(5), async {
        while job.state() != State::Paused {
            tokio::time::sleep(Duration::from_millis(30)).await
        }
    })
    .await?;
    service.sync();
    let previous = job.last_percent();
    drop(job);
    drop(service);
    let mut service = Downloads::new(dir.path().to_owned());
    let (id, job) = {
        let tasks = service.tasks.lock().map_err(|_| io::Error::other("lock"))?;
        (tasks[0].id, tasks[0].job.clone())
    };
    assert_eq!(job.state(), State::Paused);
    assert_eq!(job.last_percent(), previous);
    service
        .apply(Action::Tasks {
            ids: vec![id],
            operation: Operation::Resume,
        })
        .map_err(err)?;
    service
        .apply(Action::Pause { paused: false })
        .map_err(err)?;
    tokio::time::timeout(Duration::from_secs(30), async {
        while job.state() != State::Done {
            assert!(!matches!(job.state(), State::Failed(_)), "{:?}", job.logs());
            tokio::time::sleep(Duration::from_millis(30)).await
        }
    })
    .await?;
    assert!(
        range.load(Ordering::Relaxed),
        "resume did not issue an HTTP byte range"
    );
    assert!(
        std::fs::read_dir(dir.path().join("output"))?
            .flatten()
            .any(|p| p.path().extension().is_some_and(|s| s == "mp4"))
    );
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            service.sync();
            if service.view["history"][0]["success"] == true {
                break;
            }
            tokio::time::sleep(Duration::from_millis(30)).await
        }
    })
    .await?;
    service
        .apply(Action::Tasks {
            ids: vec![id],
            operation: Operation::Remove,
        })
        .map_err(err)?;
    service.sync();
    assert_eq!(service.view["tasks"], json!([]));
    assert_eq!(service.view["history"][0]["success"], true);
    Ok(())
}
