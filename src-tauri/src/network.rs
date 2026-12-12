use serde::{Deserialize, Serialize};
use std::{net::Ipv4Addr, time::Duration};

const TEST_URL: &str = "https://example.com/";

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ConnectionError {
    InvalidProxy,
    Client,
    Timeout,
    Connect,
    Request,
    Http(u16),
    KeepAwake,
    Unavailable,
}

#[derive(Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub(crate) enum ProxySettings {
    #[default]
    Auto,
    Direct,
    Manual {
        url: String,
    },
}

impl ProxySettings {
    pub(crate) fn validate(&mut self) -> Result<(), ConnectionError> {
        if let Self::Manual { url } = self {
            let parsed =
                reqwest::Url::parse(url.trim()).map_err(|_| ConnectionError::InvalidProxy)?;
            if !matches!(parsed.scheme(), "http" | "https")
                || parsed.host().is_none()
                || !parsed.username().is_empty()
                || parsed.password().is_some()
                || parsed.path() != "/"
                || parsed.query().is_some()
                || parsed.fragment().is_some()
            {
                return Err(ConnectionError::InvalidProxy);
            }
            *url = parsed.to_string();
        }
        Ok(())
    }
}

// Desktop launchers do not necessarily export the proxy environment variables.
#[cfg(target_os = "linux")]
fn desktop_proxy() -> Option<String> {
    use gtk::gio::{self, prelude::*};
    let schemas = gio::SettingsSchemaSource::default()?;
    let settings = |id| {
        Some(gio::Settings::new_full(
            &schemas.lookup(id, true)?,
            None::<&gio::SettingsBackend>,
            None,
        ))
    };
    let root = settings("org.gnome.system.proxy")?;
    if root.string("mode").as_str() != "manual" {
        return None;
    }
    let http = settings("org.gnome.system.proxy.http")?;
    let https = settings("org.gnome.system.proxy.https")?;
    if http.boolean("use-authentication") {
        return None;
    }
    for entry in [https, http] {
        let host = entry.string("host");
        let port = entry.int("port");
        if host.is_empty() || !(1..=65535).contains(&port) {
            continue;
        }
        let mut url = reqwest::Url::parse("http://localhost").ok()?;
        url.set_host(Some(&host)).ok()?;
        url.set_port(Some(port as u16)).ok()?;
        return Some(url.to_string());
    }
    None
}

pub(crate) fn effective_proxy(proxy: ProxySettings) -> ProxySettings {
    #[cfg(target_os = "linux")]
    if matches!(proxy, ProxySettings::Auto)
        && ![
            "HTTPS_PROXY",
            "https_proxy",
            "HTTP_PROXY",
            "http_proxy",
            "ALL_PROXY",
            "all_proxy",
        ]
        .iter()
        .any(|key| std::env::var_os(key).is_some_and(|value| !value.is_empty()))
        && let Some(url) = desktop_proxy()
    {
        return ProxySettings::Manual { url };
    }
    proxy
}

pub(crate) fn apply_proxy(
    builder: reqwest::ClientBuilder,
    proxy: ProxySettings,
) -> Result<reqwest::ClientBuilder, ConnectionError> {
    Ok(match effective_proxy(proxy) {
        ProxySettings::Auto => builder,
        ProxySettings::Direct => builder.no_proxy(),
        ProxySettings::Manual { url } => {
            builder.proxy(reqwest::Proxy::all(&url).map_err(|_| ConnectionError::InvalidProxy)?)
        }
    })
}

pub(crate) fn apply_download_proxy(command: &mut std::process::Command, proxy: &ProxySettings) {
    match proxy {
        ProxySettings::Auto => {}
        ProxySettings::Direct => {
            command.args(["--proxy", ""]);
        }
        ProxySettings::Manual { url } => {
            command.args(["--proxy", url]);
        }
    }
}

fn client(
    proxy: ProxySettings,
    allow_local_network: bool,
) -> Result<reqwest::Client, ConnectionError> {
    let mut builder = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::none());
    if !allow_local_network {
        builder = builder.dns_resolver(std::sync::Arc::new(PublicDns));
    }
    let builder = apply_proxy(builder, proxy)?;
    builder.build().map_err(|_| ConnectionError::Client)
}

pub(crate) async fn test_connection(
    mut proxy: ProxySettings,
    allow_local_network: bool,
    keep_awake: bool,
) -> Result<u64, ConnectionError> {
    proxy.validate()?;
    let client = client(proxy, allow_local_network)?;
    let _awake = if keep_awake {
        Some(
            keepawake::Builder::default()
                .idle(true)
                .app_name("QT-Hook")
                .reason("Testing network connectivity")
                .create()
                .map_err(|_| ConnectionError::KeepAwake)?,
        )
    } else {
        None
    };
    let started = std::time::Instant::now();
    let response = client.head(TEST_URL).send().await.map_err(|error| {
        if error.is_timeout() {
            ConnectionError::Timeout
        } else if error.is_connect() {
            ConnectionError::Connect
        } else {
            ConnectionError::Request
        }
    })?;
    if !response.status().is_success() {
        return Err(ConnectionError::Http(response.status().as_u16()));
    }
    Ok(started.elapsed().as_millis() as u64)
}

struct PublicDns;

impl reqwest::dns::Resolve for PublicDns {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        Box::pin(async move {
            let addresses: Vec<_> = tauri::async_runtime::spawn_blocking(move || {
                use std::net::ToSocketAddrs;
                (name.as_str(), 0).to_socket_addrs().map(|addresses| {
                    addresses
                        .filter(|address| match address.ip() {
                            std::net::IpAddr::V4(ip) => public_ipv4(ip),
                            std::net::IpAddr::V6(ip) => ip
                                .to_ipv4_mapped()
                                .map_or_else(|| ip.segments()[0] & 0xe000 == 0x2000, public_ipv4),
                        })
                        .collect::<Vec<_>>()
                })
            })
            .await??;
            if addresses.is_empty() {
                return Err(std::io::Error::other("Local network access is disabled").into());
            }
            Ok(Box::new(addresses.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

fn public_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_multicast()
        || a == 0
        || a >= 240
        || (a == 100 && (64..=127).contains(&b)))
}

#[cfg(test)]
mod tests {
    use super::{ConnectionError, ProxySettings, client};
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        time::Duration,
    };

    #[test]
    fn manual_proxy_accepts_http_endpoints_without_credentials() {
        for endpoint in ["http://127.0.0.1:8080", " https://[::1]:8443 "] {
            let mut proxy = ProxySettings::Manual {
                url: endpoint.into(),
            };
            assert!(proxy.validate().is_ok());
        }
        for endpoint in [
            "localhost:8080",
            "socks5://localhost:1080",
            "http://user:password@localhost:8080",
            "http://localhost:8080/path",
        ] {
            let mut proxy = ProxySettings::Manual {
                url: endpoint.into(),
            };
            assert!(matches!(
                proxy.validate(),
                Err(ConnectionError::InvalidProxy)
            ));
        }
    }

    #[test]
    fn direct_and_manual_modes_use_different_routes() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}/test", listener.local_addr().unwrap());
        let proxy_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let proxy = format!("http://{}", proxy_listener.local_addr().unwrap());

        let serve = |listener: TcpListener| {
            std::thread::spawn(move || {
                let (stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut connection = BufReader::new(stream);
                let mut request_line = String::new();
                connection.read_line(&mut request_line).unwrap();
                loop {
                    let mut header = String::new();
                    if connection.read_line(&mut header).unwrap() == 0 || header == "\r\n" {
                        break;
                    }
                }
                connection
                    .get_mut()
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .unwrap();
                request_line
            })
        };
        let endpoint = serve(listener);
        let proxy_endpoint = serve(proxy_listener);
        tauri::async_runtime::block_on(async {
            let direct = client(ProxySettings::Direct, true).ok().unwrap();
            assert!(
                direct
                    .head(&origin)
                    .send()
                    .await
                    .unwrap()
                    .status()
                    .is_success()
            );
            let manual = client(ProxySettings::Manual { url: proxy }, true)
                .ok()
                .unwrap();
            assert!(
                manual
                    .head(&origin)
                    .send()
                    .await
                    .unwrap()
                    .status()
                    .is_success()
            );
        });
        assert_eq!(endpoint.join().unwrap(), "HEAD /test HTTP/1.1\r\n");
        assert_eq!(
            proxy_endpoint.join().unwrap(),
            format!("HEAD {origin} HTTP/1.1\r\n")
        );
    }
}
