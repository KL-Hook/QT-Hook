pub mod payload;

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
    };

    #[test]
    fn origins_and_settings() {
        for bad in [
            "http://example.com",
            "https://a/b",
            "https://user@host",
            "https://a?b",
            "http://localhost:0",
        ] {
            assert!(origin(bad).is_err());
        }
        for good in [
            "http://[::1]:3000",
            "https://example.com/",
            "http://localhost",
        ] {
            assert!(origin(good).is_ok());
        }
        assert!(validate("abc", 3).is_err());
        assert!(validate(&"𠀀".repeat(129), 5).is_err());
    }

    #[test]
    fn local_pair_report_and_remove() -> Result<(), Box<dyn std::error::Error>> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let url = format!("http://{}", listener.local_addr()?);
        let server = std::thread::spawn(move || -> std::io::Result<()> {
            for (action, status) in [
                ("pair", 200),
                ("report", 200),
                ("report", 403),
                ("unpair", 500),
                ("unpair", 401),
            ] {
                let (mut socket, _) = listener.accept()?;
                let mut reader = BufReader::new(&socket);
                let mut headers = String::new();
                while !headers.ends_with("\r\n\r\n") {
                    assert!(reader.read_line(&mut headers)? > 0);
                }
                let headers = headers.to_ascii_lowercase();
                assert!(headers.starts_with(&format!("post /api/dashboard/{action} ")));
                assert_eq!(
                    headers.contains("authorization: bearer test-token"),
                    action != "pair"
                );
                let n = headers
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length: ")?.parse().ok())
                    .unwrap_or_default();
                let mut body = vec![0; n];
                reader.read_exact(&mut body)?;
                let data: Value = serde_json::from_slice(&body)?;
                match action {
                    "pair" => assert_eq!(data["code"], "test"),
                    "report" => {
                        assert_eq!(data["apps"], json!([]));
                        assert_eq!(data["intervalSeconds"], 10);
                        if status == 200 {
                            assert_eq!(data["device"]["name"], "new");
                            assert!(data["sample"].is_null());
                        } else {
                            assert!(data.get("device").is_none());
                            assert_eq!(data["sample"]["time"], 123);
                        }
                    }
                    _ => assert_eq!(data, json!({"id":"test-id"})),
                }
                write!(
                    socket,
                    "HTTP/1.1 {status} Mock\r\nConnection: close\r\n\r\n{{\"id\":\"test-id\",\"token\":\"test-token\"}}"
                )?;
            }
            Ok(())
        });
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let Ok(mut session) = Session::pair(&url, "old", "test", 5).await else {
                    panic!("mock pair failed")
                };
                assert_eq!(session.configure("  ", 10), Ok(()));
                assert_eq!(session.name(), "mock-host");
                assert_eq!(session.configure("new", 10), Ok(()));
                assert_eq!(session.configure("", 1), Err(Error::Input));
                assert_eq!(session.configure("invalid", 1), Err(Error::Input));
                assert_eq!(session.report(None, None, true).await, Ok(()));
                assert_eq!(
                    session
                        .report(Some((123, Default::default())), None, false)
                        .await,
                    Err(Error::Forbidden)
                );
                assert_eq!(session.unpair().await, Err(Error::Rejected));
                assert_eq!(session.unpair().await, Ok(()));
            });
        server.join().map_err(|_| "mock server failed")??;
        Ok(())
    }
}
use reqwest::{Client, Url, redirect::Policy};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{net::IpAddr, time::Duration};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Origin,
    Input,
    Network,
    Rejected,
    Unauthorized,
    Forbidden,
    InvalidResponse,
}

fn origin(input: &str) -> Result<Url, Error> {
    let input = input.trim();
    let authority = input.split_once("://").ok_or(Error::Origin)?.1;
    let url = Url::parse(input).map_err(|_| Error::Origin)?;
    let host = url.host_str().ok_or(Error::Origin)?;
    let local = host == "localhost"
        || host
            .trim_matches(['[', ']'])
            .parse::<IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    if authority
        .strip_suffix('/')
        .unwrap_or(authority)
        .contains(['/', '@', '\\', '?', '#'])
        || input.chars().any(char::is_control)
        || url.port() == Some(0)
        || !(url.scheme() == "https" || (local && url.scheme() == "http"))
    {
        return Err(Error::Origin);
    }
    Ok(url)
}

fn validate(name: &str, interval: u64) -> Result<(), Error> {
    if !matches!(interval, 5 | 10 | 30)
        || name.chars().any(char::is_control)
        || name.encode_utf16().count() > 256
    {
        return Err(Error::Input);
    }
    Ok(())
}

#[derive(Deserialize)]
struct Credentials {
    id: String,
    token: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Saved {
    url: String,
    device: Value,
    id: String,
    token: String,
    interval: u64,
}

pub struct Session {
    client: Client,
    url: String,
    device: Value,
    credentials: Credentials,
    interval: u64,
}

async fn post(
    client: &Client,
    url: &str,
    action: &str,
    body: Value,
    token: Option<&str>,
) -> Result<reqwest::Response, Error> {
    let mut request = client
        .post(format!("{url}/api/dashboard/{action}"))
        .json(&body);
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let response = request.send().await.map_err(|_| Error::Network)?;
    match response.status().as_u16() {
        200..=299 => Ok(response),
        401 => Err(Error::Unauthorized),
        403 => Err(Error::Forbidden),
        _ => Err(Error::Rejected),
    }
}

impl Session {
    pub async fn pair(input: &str, name: &str, code: &str, interval: u64) -> Result<Self, Error> {
        let origin = origin(input)?;
        let code = code.trim();
        if code.is_empty() {
            return Err(Error::Input);
        }
        let name = name.trim().to_owned();
        validate(&name, interval)?;
        let mut builder = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(8));
        if origin.host_str() == Some("localhost") {
            builder = builder.resolve(
                "localhost",
                (
                    [127, 0, 0, 1],
                    origin.port_or_known_default().ok_or(Error::Origin)?,
                )
                    .into(),
            );
        }
        let client = builder.build().map_err(|_| Error::Network)?;
        let url = origin.origin().ascii_serialization();
        let device = tokio::task::spawn_blocking(move || payload::device(&name))
            .await
            .map_err(|_| Error::Input)?;
        validate(device["name"].as_str().ok_or(Error::Input)?, interval)?;
        let mut response = post(
            &client,
            &url,
            "pair",
            json!({"code":code,"device":device}),
            None,
        )
        .await?;
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| Error::Network)? {
            if bytes.len() + chunk.len() > 16384 {
                return Err(Error::InvalidResponse);
            }
            bytes.extend_from_slice(&chunk);
        }
        let credentials: Credentials =
            serde_json::from_slice(&bytes).map_err(|_| Error::InvalidResponse)?;
        if credentials.id.trim().is_empty()
            || credentials.token.is_empty()
            || !credentials.token.bytes().all(|b| b.is_ascii_graphic())
        {
            return Err(Error::InvalidResponse);
        }
        Ok(Self {
            client,
            url,
            device,
            credentials,
            interval,
        })
    }
    pub fn url(&self) -> &str {
        &self.url
    }
    pub fn name(&self) -> &str {
        self.device["name"].as_str().unwrap_or_default()
    }
    pub fn interval(&self) -> u64 {
        self.interval
    }
    pub fn saved(&self) -> Saved {
        Saved {
            url: self.url.clone(),
            device: self.device.clone(),
            id: self.credentials.id.clone(),
            token: self.credentials.token.clone(),
            interval: self.interval,
        }
    }
    pub fn restore(saved: Saved) -> Result<Self, Error> {
        let origin = origin(&saved.url)?;
        validate(
            saved.device["name"].as_str().ok_or(Error::Input)?,
            saved.interval,
        )?;
        if saved.id.trim().is_empty()
            || saved.token.is_empty()
            || !saved.token.bytes().all(|b| b.is_ascii_graphic())
        {
            return Err(Error::Input);
        }
        let mut builder = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(8));
        if origin.host_str() == Some("localhost") {
            builder = builder.resolve(
                "localhost",
                (
                    [127, 0, 0, 1],
                    origin.port_or_known_default().ok_or(Error::Origin)?,
                )
                    .into(),
            );
        }
        let client = builder.build().map_err(|_| Error::Network)?;
        Ok(Self {
            client,
            url: origin.origin().ascii_serialization(),
            device: saved.device,
            credentials: Credentials {
                id: saved.id,
                token: saved.token,
            },
            interval: saved.interval,
        })
    }
    pub fn configure(&mut self, name: &str, interval: u64) -> Result<(), Error> {
        let name = name.trim();
        // 清空别名时沿用配对时的主机名，不重新采集设备信息。
        let name = if name.is_empty() {
            self.device["hostname"].as_str().ok_or(Error::Input)?
        } else {
            name
        };
        validate(name, interval)?;
        self.device["name"] = json!(name);
        self.interval = interval;
        Ok(())
    }
    pub async fn report(
        &self,
        point: Option<(i64, qt_hook_monitor::Metrics)>,
        usage: Option<qt_hook_usage::Usage>,
        include_device: bool,
    ) -> Result<(), Error> {
        let sample = point.map(|(time, metrics)| payload::sample(&metrics, time));
        let apps = match usage {
            Some(data) => tokio::task::spawn_blocking(move || payload::apps(&data))
                .await
                .map_err(|_| Error::Input)?,
            None => json!([]),
        };
        let mut body = json!({"id":self.credentials.id,"intervalSeconds":self.interval,"sample":sample,"apps":apps});
        if include_device {
            body["device"] = self.device.clone();
        }
        post(
            &self.client,
            &self.url,
            "report",
            body,
            Some(&self.credentials.token),
        )
        .await
        .map(|_| ())
    }
    pub async fn unpair(&self) -> Result<(), Error> {
        match post(
            &self.client,
            &self.url,
            "unpair",
            json!({"id":self.credentials.id}),
            Some(&self.credentials.token),
        )
        .await
        {
            Ok(_) | Err(Error::Unauthorized) => Ok(()),
            Err(e) => Err(e),
        }
    }
}
