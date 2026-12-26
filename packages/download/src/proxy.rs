use crate::release::Issue;
use qt_hook_core::proxy::Proxy;
use std::{
    net::{IpAddr, ToSocketAddrs},
    process::Stdio,
    sync::Mutex,
    time::Duration,
};
use tokio::process::Command;
use url::Url;

static PROXY: Mutex<Proxy> = Mutex::new(Proxy::Auto);
const TARGET: &str = "https://example.com/";

pub fn set_proxy(proxy: Proxy) {
    *PROXY.lock().unwrap_or_else(|e| e.into_inner()) = proxy;
}

pub(crate) fn current() -> Proxy {
    *PROXY.lock().unwrap_or_else(|e| e.into_inner())
}

/// 构造与当前代理设置一致的 HTTP 客户端（供 B 站接口等异步请求使用）。
pub(crate) fn http_client(proxy: Proxy, timeout: Duration) -> Result<reqwest::Client, Issue> {
    let builder = reqwest::Client::builder()
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::limited(5))
        .user_agent("Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36");
    let builder = match proxy {
        Proxy::Auto => builder,
        Proxy::Direct => builder.no_proxy(),
        Proxy::Manual(_) => {
            let address = proxy.address().ok_or(Issue::Network)?;
            builder.proxy(reqwest::Proxy::all(address).map_err(|_| Issue::Network)?)
        }
    };
    builder.build().map_err(|_| Issue::Network)
}

pub(crate) fn apply(cmd: &mut Command, proxy: Proxy) {
    match proxy {
        Proxy::Auto => {}
        Proxy::Direct => {
            cmd.args(["--proxy", ""]);
        }
        Proxy::Manual(_) => {
            if let Some(address) = proxy.address() {
                cmd.args(["--proxy", address]);
            }
        }
    }
}

pub(crate) fn curl(proxy: Proxy) -> Command {
    let mut cmd = Command::new("curl");
    cmd.kill_on_drop(true)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .arg("-q");
    // 桌面程序没有自己的控制台，不能弹出或闪现子进程窗口。
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    apply(&mut cmd, proxy);
    cmd
}

/// 目标站点需解析到公网地址，避免测试请求被引向内网服务。
/// 198.18.0.0/15 与 2001:2::/48 是基准测试保留段，本地 TUN 代理常将其用作伪地址，按公网处理。
fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !(ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_multicast()
                || ip.is_broadcast()
                || ip.is_documentation()
                || a == 0
                || a >= 240
                || (a == 100 && (64..=127).contains(&b))
                || (a == 192 && b == 0 && (c == 0 || c == 2))
                || (a == 198 && b == 51 && c == 100)
                || (a == 203 && b == 0 && c == 113))
        }
        IpAddr::V6(ip) => {
            let [a, b, ..] = ip.segments();
            let benchmark = (a, b) == (0x2001, 0x0002);
            a & 0xe000 == 0x2000
                && (benchmark
                    || !matches!(
                        (a, b),
                        (0x2001, 0..=0x1ff | 0xdb8) | (0x2002, _) | (0x3fff, _)
                    ))
        }
    }
}

fn pin(cmd: &mut Command, endpoint: &str) -> Result<(), Issue> {
    let url = Url::parse(endpoint).map_err(|_| Issue::Network)?;
    let host = url.host_str().ok_or(Issue::Network)?;
    let port = url.port_or_known_default().ok_or(Issue::Network)?;
    if url.domain().is_none() {
        return match url.host() {
            Some(url::Host::Ipv4(ip)) if public(ip.into()) => Ok(()),
            Some(url::Host::Ipv6(ip)) if public(ip.into()) => Ok(()),
            _ => Err(Issue::Network),
        };
    }
    let addresses = (host, port).to_socket_addrs().map_err(|_| Issue::Network)?;
    pin_addresses(cmd, host, port, addresses.map(|addr| addr.ip()))
}

fn pin_addresses(
    cmd: &mut Command,
    host: &str,
    port: u16,
    addresses: impl Iterator<Item = IpAddr>,
) -> Result<(), Issue> {
    let mut ipv4 = None;
    let mut ipv6 = None;
    for ip in addresses {
        if !public(ip) {
            return Err(Issue::Network);
        }
        match ip {
            IpAddr::V4(_) => ipv4.get_or_insert(ip),
            IpAddr::V6(_) => ipv6.get_or_insert(ip),
        };
    }
    // 优先固定 IPv4，避免系统返回的 IPv6 地址在无 IPv6 路由时导致连接立即失败。
    let ip = ipv4.or(ipv6).ok_or(Issue::Network)?;
    let address = match ip {
        IpAddr::V4(ip) => ip.to_string(),
        IpAddr::V6(ip) => format!("[{ip}]"),
    };
    cmd.arg("--resolve").arg(format!("{host}:{port}:{address}"));
    Ok(())
}

fn probe(proxy: Proxy) -> Result<Command, Issue> {
    let mut cmd = curl(Proxy::Auto);
    if proxy != Proxy::Auto {
        cmd.env_remove("NO_PROXY").env_remove("no_proxy");
    }
    // Freeze curl's HTTPS proxy choice before resolving it. Auto keeps NO_PROXY.
    let effective = if proxy == Proxy::Auto {
        ["https_proxy", "HTTPS_PROXY", "all_proxy", "ALL_PROXY"]
            .into_iter()
            .filter_map(std::env::var_os)
            .find(|value| !value.is_empty())
            .map(|value| {
                Proxy::manual(value.to_str().ok_or(Issue::Network)?).map_err(|_| Issue::Network)
            })
            .transpose()?
            .unwrap_or(Proxy::Direct)
    } else {
        proxy
    };
    if let Some(endpoint) = effective.address() {
        // 与旧版一致：允许本机或局域网代理，仅限制目标站点解析到公网地址。
        // curl otherwise uses a different default proxy port than URL parsing.
        let url = Url::parse(endpoint).map_err(|_| Issue::Network)?;
        let port = url.port_or_known_default().ok_or(Issue::Network)?;
        let host = match url.host() {
            Some(url::Host::Ipv6(ip)) => format!("[{ip}]"),
            Some(_) => url.host_str().ok_or(Issue::Network)?.to_owned(),
            None => return Err(Issue::Network),
        };
        cmd.args(["--proxy", &format!("{}://{host}:{port}", url.scheme())]);
        // 目标域名由代理解析，本地 DNS 可能是不可用的伪地址，不做固定。
    } else {
        if effective == Proxy::Direct {
            cmd.args(["--proxy", ""]);
        }
        pin(&mut cmd, TARGET)?;
    }
    cmd.args([
        "--silent",
        "--head",
        "--no-location",
        "--proto",
        "=https",
        "--max-time",
        "8",
        "--output",
        if cfg!(windows) { "NUL" } else { "/dev/null" },
        "--write-out",
        "%{http_code}",
        "--url",
        TARGET,
    ]);
    Ok(cmd)
}

pub async fn test_proxy(proxy: Proxy) -> Result<(), Issue> {
    tokio::time::timeout(Duration::from_secs(8), async move {
        let mut cmd = tokio::task::spawn_blocking(move || probe(proxy))
            .await
            .map_err(|_| Issue::Network)??;
        let output = cmd.output().await.map_err(|_| Issue::Network)?;
        if output.status.success()
            && matches!(output.stdout.as_slice(), [b'2', b'0'..=b'9', b'0'..=b'9'])
        {
            Ok(())
        } else {
            Err(Issue::Network)
        }
    })
    .await
    .map_err(|_| Issue::Network)?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_proxy_addresses_are_allowed() -> Result<(), Box<dyn std::error::Error>> {
        for (address, expected) in [
            ("http://127.0.0.1:7890", "http://127.0.0.1:7890"),
            ("http://127.1", "http://127.0.0.1:80"),
            ("http://10.0.0.1:8080", "http://10.0.0.1:8080"),
            ("https://[::1]:8443", "https://[::1]:8443"),
            (
                "http://[::ffff:192.168.0.1]:8080",
                "http://[::ffff:192.168.0.1]:8080",
            ),
        ] {
            let proxy = Proxy::manual(address)?;
            let cmd = probe(proxy).map_err(|_| "probe failed")?;
            let args: Vec<_> = cmd.as_std().get_args().collect();
            assert!(args.iter().any(|arg| *arg == "--proxy"));
            assert!(args.iter().any(|arg| *arg == expected));
            // 代理负责解析目标域名，测试不应依赖本地 DNS 或固定目标地址。
            assert!(!args.iter().any(|arg| *arg == "--resolve"));
        }
        Ok(())
    }

    #[test]
    fn dns_answers_checked_and_pinned() -> Result<(), Issue> {
        let mut cmd = curl(Proxy::Direct);
        let public = IpAddr::from([1, 1, 1, 1]);
        let local = IpAddr::from([192, 168, 1, 1]);
        assert!(pin_addresses(&mut cmd, "example.com", 443, [public, local].into_iter()).is_err());
        pin_addresses(&mut cmd, "example.com", 443, [public].into_iter())?;
        assert!(
            cmd.as_std()
                .get_args()
                .any(|arg| arg == "example.com:443:1.1.1.1")
        );
        let mut cmd = curl(Proxy::Direct);
        let v6 = IpAddr::from([0x2606, 0x2800, 0, 0, 0, 0, 0, 1]);
        pin_addresses(&mut cmd, "example.com", 443, [v6, public].into_iter())?;
        assert!(
            cmd.as_std()
                .get_args()
                .any(|arg| arg == "example.com:443:1.1.1.1")
        );
        Ok(())
    }

    #[test]
    fn curl_modes_and_probe_flags() -> Result<(), Issue> {
        assert_eq!(curl(Proxy::Auto).as_std().get_args().count(), 1);
        let cmd = probe(Proxy::Direct)?;
        let args: Vec<_> = cmd.as_std().get_args().collect();
        assert_eq!(&args[..3], ["-q", "--proxy", ""]);
        assert!(args.iter().any(|arg| *arg == "--no-location"));
        assert!(args.iter().any(|arg| *arg == TARGET));
        Ok(())
    }
}
