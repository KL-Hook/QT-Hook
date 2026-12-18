use serde::{Deserialize, Serialize};
use url::Url;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Proxy {
    #[default]
    Auto,
    Direct,
    Manual(Address),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Address([u8; 192]);

#[derive(Debug, thiserror::Error)]
#[error("invalid proxy address")]
pub struct InvalidProxy;

impl Proxy {
    pub fn manual(input: &str) -> Result<Self, InvalidProxy> {
        Address::parse(input).map(Self::Manual)
    }

    pub fn address(&self) -> Option<&str> {
        match self {
            Self::Manual(address) => Some(address.as_str()),
            _ => None,
        }
    }
}

impl Address {
    fn parse(input: &str) -> Result<Self, InvalidProxy> {
        let input = input.trim_matches(' ');
        let (_, authority) = input.split_once("://").ok_or(InvalidProxy)?;
        let authority = authority.strip_suffix('/').unwrap_or(authority);
        if input.len() > 192
            || input.chars().any(|c| c.is_control() || c.is_whitespace())
            || authority.contains(['@', '/', '\\', '?', '#', '%'])
            || authority.ends_with(':')
        {
            return Err(InvalidProxy);
        }
        let url = Url::parse(input).map_err(|_| InvalidProxy)?;
        if !matches!(url.scheme(), "http" | "https") || url.port() == Some(0) {
            return Err(InvalidProxy);
        }
        if let Some(domain) = url.domain()
            && domain.trim_end_matches('.').split('.').any(|label| {
                label.is_empty()
                    || label.len() > 63
                    || label.starts_with('-')
                    || label.ends_with('-')
                    || !label
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
        {
            return Err(InvalidProxy);
        }
        let host = url.host_str().ok_or(InvalidProxy)?;
        let mut normalized = format!("{}://{host}", url.scheme());
        if let Some((_, port)) = authority.rsplit_once(':')
            && !port.contains(']')
        {
            normalized.push(':');
            normalized.push_str(&port.parse::<u16>().map_err(|_| InvalidProxy)?.to_string());
        }
        let mut bytes = [0; 192];
        bytes
            .get_mut(..normalized.len())
            .ok_or(InvalidProxy)?
            .copy_from_slice(normalized.as_bytes());
        Ok(Self(bytes))
    }

    fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0)
            .unwrap_or_default()
            .trim_end_matches('\0')
    }
}

impl TryFrom<String> for Address {
    type Error = InvalidProxy;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value)
    }
}

impl From<Address> for String {
    fn from(value: Address) -> Self {
        value.as_str().to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(Proxy::default(), Proxy::Auto);
        assert_eq!(Proxy::Direct.address(), None);
        for value in [
            "http://localhost:80",
            "https://[::1]:8443",
            "http://127.0.0.1:7890",
            "https://proxy.example",
        ] {
            let proxy = Proxy::manual(value)?;
            assert_eq!(proxy.address(), Some(value));
            assert_eq!(
                serde_json::from_str::<Proxy>(&serde_json::to_string(&proxy)?)?,
                proxy
            );
        }
        Ok(())
    }

    #[test]
    fn rejects_invalid_input_including_saved_settings() {
        for value in [
            "localhost:80",
            "socks5://localhost",
            "http://@host",
            "https://a:b@host",
            "http://host/%2e",
            "http://host?",
            "http://host#",
            "http://host:0",
            "http://host:",
            "http://host:65536",
            "http://ho\nst",
            "http://host\\other",
            "http:///host",
            &format!("http://{}", "a".repeat(200)),
        ] {
            assert!(Proxy::manual(value).is_err());
            assert!(serde_json::from_value::<Proxy>(serde_json::json!({"manual": value})).is_err());
        }
    }
}
