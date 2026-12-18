use dioxus::prelude::*;
use futures_util::StreamExt;
use qt_hook_core::{Language, Settings};
use qt_hook_download::{Job, State, StateUpdates};
use std::{io, process::Stdio, time::Duration};
use tokio::{process::Command, time};

#[derive(Clone, Copy)]
pub(super) struct Effects {
    pending: Coroutine<StateUpdates>,
    pub(super) changes: Signal<()>,
    sleep_error: Signal<bool>,
    notify_error: Signal<bool>,
}

impl Effects {
    pub(super) fn track(self, job: &Job) {
        self.pending.send(job.subscribe());
    }

    pub(super) fn feedback(self, lang: Language) -> Element {
        rsx! {
            if (self.sleep_error)() {
                p { role: "alert", {lang.text("无法阻止系统休眠，请检查电源设置。", "Cannot prevent sleep. Check power settings.")} }
            }
            if (self.notify_error)() {
                p { role: "alert", {lang.text("无法发送下载完成通知，请检查系统通知服务与权限。", "Cannot send download notifications. Check notification services and permissions.")} }
            }
        }
    }
}

// 仅合并连续进度，状态切换直接返回。
async fn next_state(updates: &mut StateUpdates, previous: State) -> State {
    let deadline = time::Instant::now() + Duration::from_millis(150);
    let mut next = updates.changed().await;
    if matches!(previous, State::Running(_)) {
        while matches!(next, State::Running(_)) {
            if time::Instant::now() >= deadline {
                break;
            }
            match time::timeout_at(deadline, updates.changed()).await {
                Ok(state) => next = state,
                Err(_) => return updates.current(),
            }
        }
    }
    next
}

pub(super) fn use_effects(current: Signal<Settings>) -> Effects {
    let mut changes = use_signal(|| ());
    let mut running = use_signal(|| 0usize);
    let mut sleep_error = use_signal(|| false);
    let mut notify_error = use_signal(|| false);
    // 监听归导航层所有，不持有任务控制端。
    let pending = use_coroutine(
        move |mut jobs: UnboundedReceiver<StateUpdates>| async move {
            while let Some(mut updates) = jobs.next().await {
                spawn(async move {
                    let mut was_running = false;
                    let mut state = updates.current();
                    loop {
                        let active = matches!(state, State::Running(_));
                        if active != was_running {
                            if active {
                                *running.write() += 1;
                            } else {
                                *running.write() -= 1;
                            }
                            was_running = active;
                        }
                        changes.set(());
                        if !state.is_active() {
                            break;
                        }
                        state = next_state(&mut updates, state).await;
                    }
                    if state == State::Done && current.peek().notify_download {
                        let lang = current.peek().language;
                        let result =
                            time::timeout(Duration::from_secs(10), notification(lang)).await;
                        let failed = !matches!(result, Ok(Ok(status)) if status.success());
                        notify_error.set(failed);
                        if failed {
                            tracing::warn!("下载完成通知发送失败");
                        }
                    }
                });
            }
        },
    );
    let prevent = use_memo(move || running() > 0 && current.read().prevent_sleep);
    use_resource(move || async move {
        if !prevent() {
            sleep_error.set(false);
            return;
        }
        loop {
            if let Ok(mut child) = inhibit().await {
                sleep_error.set(false);
                // 心跳只检查防休眠子进程。
                loop {
                    time::sleep(Duration::from_secs(1)).await;
                    if !matches!(child.try_wait(), Ok(None)) {
                        break;
                    }
                }
                tracing::warn!("防休眠服务意外退出");
            } else {
                tracing::warn!("无法启动防休眠服务");
            }
            sleep_error.set(true);
            time::sleep(Duration::from_secs(10)).await;
        }
    });
    Effects {
        pending,
        changes,
        sleep_error,
        notify_error,
    }
}

fn command(name: &str) -> Command {
    let mut cmd = Command::new(name);
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    cmd.kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd
}

// Closing stdin also releases the assertion when the desktop process exits abruptly.
pub(super) async fn inhibit() -> io::Result<tokio::process::Child> {
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut cmd = command("caffeinate");
        cmd.args(["-i", "-w", &std::process::id().to_string()]);
        cmd
    };
    #[cfg(windows)]
    let mut cmd = {
        let mut cmd = command("powershell.exe");
        cmd.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            r#"
            $ErrorActionPreference = 'Stop'
            Add-Type -Name Power -Namespace QT -MemberDefinition '
                [System.Runtime.InteropServices.DllImport("kernel32.dll")]
                public static extern uint SetThreadExecutionState(uint flags);'
            if ([QT.Power]::SetThreadExecutionState(2147483649) -eq 0) { exit 1 }
            [Console]::Write('1')
            [Console]::ReadLine()"#,
        ]);
        cmd
    };
    #[cfg(not(any(windows, target_os = "macos")))]
    let mut cmd = {
        let mut cmd = command("systemd-inhibit");
        cmd.args([
            "--what=sleep",
            "--mode=block",
            "--who=QT-Hook",
            "--why=Downloading",
            "sh",
            "-c",
            "printf 1; exec cat",
        ]);
        cmd
    };
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
    #[cfg(not(target_os = "macos"))]
    {
        use tokio::io::AsyncReadExt;
        let mut output = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("missing pipe"))?;
        if time::timeout(Duration::from_secs(5), output.read_u8()).await?? != b'1' {
            return Err(io::Error::other("inhibitor not ready"));
        }
    }
    #[cfg(target_os = "macos")]
    time::sleep(Duration::from_millis(100)).await;
    if child.try_wait()?.is_some() {
        return Err(io::Error::other("inhibitor exited"));
    }
    Ok(child)
}

async fn notification(lang: Language) -> io::Result<std::process::ExitStatus> {
    let message = lang.text("下载完成", "Download complete");
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut cmd = command("osascript");
        cmd.args([
            "-e",
            &format!(r#"display notification "{message}" with title "QT-Hook""#),
        ]);
        cmd
    };
    #[cfg(windows)]
    let mut cmd = {
        let mut cmd = command("powershell.exe");
        cmd.env("QT_HOOK_MESSAGE", message).args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            r#"
            $ErrorActionPreference = 'Stop'
            Add-Type -AssemblyName System.Windows.Forms
            Add-Type -AssemblyName System.Drawing
            $icon = New-Object System.Windows.Forms.NotifyIcon
            $icon.Icon = [System.Drawing.SystemIcons]::Information
            $icon.Visible = $true
            $icon.ShowBalloonTip(3000, 'QT-Hook', $env:QT_HOOK_MESSAGE, 'Info')
            Start-Sleep -Seconds 4
            $icon.Dispose()"#,
        ]);
        cmd
    };
    #[cfg(not(any(windows, target_os = "macos")))]
    let mut cmd = {
        let mut cmd = command("notify-send");
        cmd.args(["--app-name=QT-Hook", "QT-Hook", message]);
        cmd
    };
    cmd.status().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use qt_hook_download::{Queue, history::History, media::Entry};

    #[tokio::test]
    async fn tracks_control_until_removal() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let queue = Queue::start(
            History::start(root.join("history.json")),
            root.join("tools"),
            root.join("auth.json"),
        );
        queue.pause(true);
        let entry = Entry {
            title: String::new(),
            url: "https://example.org".into(),
            thumbnail: None,
            duration: None,
        };
        let job = queue
            .add(&entry, root.into(), 0, Default::default())
            .map_err(|_| io::Error::other("enqueue"))?;
        let mut updates = job.subscribe();
        assert_eq!(updates.current(), State::Waiting);
        job.pause(true);
        let limit = Duration::from_secs(1);
        assert_eq!(
            time::timeout(limit, next_state(&mut updates, State::Waiting)).await?,
            State::Paused
        );
        job.pause(false);
        assert_eq!(
            time::timeout(limit, next_state(&mut updates, State::Paused)).await?,
            State::Waiting
        );
        job.cancel();
        drop(job);
        assert_eq!(
            time::timeout(limit, next_state(&mut updates, State::Waiting)).await?,
            State::Cancelled
        );
        Ok(())
    }
}
