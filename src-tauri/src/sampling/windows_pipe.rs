use std::io;
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};

const PIPE: &str = r"\\.\pipe\qt-hook-dev-monitor-window-v1";

pub(super) struct Listener {
    name: String,
    server: NamedPipeServer,
}

fn create(name: &str, first: bool) -> io::Result<NamedPipeServer> {
    ServerOptions::new()
        .first_pipe_instance(first)
        .reject_remote_clients(true)
        .create(name)
}

pub(super) fn bind() -> io::Result<Listener> {
    Ok(Listener {
        name: PIPE.into(),
        server: create(PIPE, true)?,
    })
}

pub(super) async fn accept(listener: &mut Listener) -> io::Result<NamedPipeServer> {
    if let Err(error) = listener.server.connect().await {
        let _ = listener.server.disconnect();
        return Err(error);
    }
    // 先准备下一实例，保证客户端重连时管道名一直存在。
    let next = create(&listener.name, false)?;
    Ok(std::mem::replace(&mut listener.server, next))
}

#[cfg(test)]
#[tokio::test]
async fn reconnect_and_read_frame() -> io::Result<()> {
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::windows::named_pipe::ClientOptions,
    };
    let name = format!(r"\\.\pipe\qt-hook-test-{}", std::process::id());
    let mut listener = Listener {
        server: create(&name, true)?,
        name: name.clone(),
    };
    assert!(create(&name, true).is_err());
    for _ in 0..2 {
        let mut client = ClientOptions::new().open(&name)?;
        let mut server = accept(&mut listener).await?;
        client.write_all(&[0; 16]).await?;
        assert!(matches!(
            super::read_request(&mut server).await?,
            super::LocalRequest::Window(0, 0)
        ));
        let reader = async move {
            assert_eq!(client.read_u32_le().await?, 2);
            let mut data = [0; 2];
            client.read_exact(&mut data).await?;
            assert_eq!(&data, b"{}");
            Ok::<_, io::Error>(())
        };
        tokio::try_join!(reader, super::write_response(&mut server, b"{}"))?;
    }
    Ok(())
}
