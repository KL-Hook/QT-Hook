use std::io;

use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};

const PIPE: &str = r"\\.\pipe\qt-hook-dev-monitor-window-v1";

/// 为命名管道构造仅包含当前用户的 DACL，避免同机其他本地用户连接。
#[allow(unsafe_code)]
mod current_user_security {
    use std::io;
    use std::mem::size_of;
    use std::ptr;

    use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
    use windows_sys::Win32::Security::{
        ACCESS_ALLOWED_ACE, ACL, ACL_REVISION, AddAccessAllowedAce, GetLengthSid,
        GetTokenInformation, InitializeAcl, InitializeSecurityDescriptor, SECURITY_ATTRIBUTES,
        SECURITY_DESCRIPTOR, SetSecurityDescriptorDacl, TOKEN_QUERY, TOKEN_USER, TokenUser,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    /// 持有 ACL 与安全描述符缓冲，生命周期必须覆盖管道创建调用。
    pub(super) struct UserSecurity {
        _acl: Vec<u8>,
        _descriptor: Vec<u8>,
        attributes: SECURITY_ATTRIBUTES,
    }

    impl UserSecurity {
        pub(super) fn as_ptr(&self) -> *const SECURITY_ATTRIBUTES {
            &self.attributes
        }
    }

    pub(super) fn build() -> io::Result<UserSecurity> {
        // SAFETY: 仅调用 Win32 令牌与安全描述符 API；缓冲在整个函数内有效。
        unsafe {
            let mut token: HANDLE = ptr::null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return Err(io::Error::last_os_error());
            }
            let result = build_with_token(token);
            let _ = CloseHandle(token);
            result
        }
    }

    fn build_with_token(token: HANDLE) -> io::Result<UserSecurity> {
        // SAFETY: 所有 Win32 调用的句柄与缓冲均在本函数内分配并保持有效。
        unsafe {
            let mut needed = 0u32;
            let _ = GetTokenInformation(token, TokenUser, ptr::null_mut(), 0, &mut needed);
            if needed == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut token_user = vec![0u8; needed as usize];
            if GetTokenInformation(
                token,
                TokenUser,
                token_user.as_mut_ptr().cast(),
                needed,
                &mut needed,
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let sid = (*token_user.as_ptr().cast::<TOKEN_USER>()).User.Sid;
            let sid_len = GetLengthSid(sid) as usize;
            if sid_len == 0 {
                return Err(io::Error::last_os_error());
            }

            // sizeof(ACL) + sizeof(ACCESS_ALLOWED_ACE) + SID 长度 - SidStart(DWORD)。
            let acl_len =
                size_of::<ACL>() + size_of::<ACCESS_ALLOWED_ACE>() + sid_len - size_of::<u32>();
            let mut acl = vec![0u8; acl_len];
            let acl_ptr = acl.as_mut_ptr() as *mut ACL;
            if InitializeAcl(acl_ptr, acl_len as u32, ACL_REVISION) == 0
                || AddAccessAllowedAce(acl_ptr, ACL_REVISION, GENERIC_READ | GENERIC_WRITE, sid)
                    == 0
            {
                return Err(io::Error::last_os_error());
            }

            let mut descriptor = vec![0u8; size_of::<SECURITY_DESCRIPTOR>()];
            let descriptor_ptr = descriptor.as_mut_ptr() as *mut SECURITY_DESCRIPTOR;
            // SECURITY_DESCRIPTOR_REVISION 固定为 1。
            if InitializeSecurityDescriptor(descriptor_ptr.cast(), 1) == 0
                || SetSecurityDescriptorDacl(descriptor_ptr.cast(), 1, acl_ptr.cast_const(), 0) == 0
            {
                return Err(io::Error::last_os_error());
            }

            let mut attributes: SECURITY_ATTRIBUTES = std::mem::zeroed();
            attributes.nLength = size_of::<SECURITY_ATTRIBUTES>() as u32;
            attributes.lpSecurityDescriptor = descriptor_ptr.cast();
            attributes.bInheritHandle = 0;
            Ok(UserSecurity {
                _acl: acl,
                _descriptor: descriptor,
                attributes,
            })
        }
    }
}

pub(super) struct Listener {
    name: String,
    server: NamedPipeServer,
}

#[allow(unsafe_code)]
fn create(name: &str, first: bool) -> io::Result<NamedPipeServer> {
    let security = current_user_security::build()?;
    let mut options = ServerOptions::new();
    options
        .first_pipe_instance(first)
        .reject_remote_clients(true);
    // SAFETY: security 的 SD/DACL 缓冲在本次调用返回前始终有效，
    // 且 attributes 已由 Win32 初始化为合法结构。
    unsafe {
        options
            .create_with_security_attributes_raw(name, security.as_ptr() as *mut std::ffi::c_void)
    }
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
