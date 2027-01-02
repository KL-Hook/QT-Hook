mod locales;
pub mod proxy;
pub mod updates;
use serde::{Deserialize, Serialize};
use std::{fs, io, path::Path};

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("storage error: {0}")]
    Io(#[from] io::Error),
    #[error("invalid configuration")]
    Json(#[from] serde_json::Error),
    #[error("unsupported settings version: {0}")]
    UnsupportedVersion(u64),
    #[error("invalid window size")]
    InvalidSize,
}
pub type Result<T> = std::result::Result<T, CoreError>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    Zh,
    #[serde(rename = "zh-Hant")]
    Traditional,
    Ja,
    De,
    Hi,
    Fr,
    It,
    Ru,
    #[serde(rename = "pt-BR")]
    Pt,
    #[default]
    En,
}

impl Language {
    fn from_locale(locale: &str) -> Self {
        let locale = locale.to_ascii_lowercase();
        let mut parts = locale.split(['-', '_', '.', '@']);
        match parts.next() {
            Some("ja") => Self::Ja,
            Some("de") => Self::De,
            Some("hi") => Self::Hi,
            Some("fr") => Self::Fr,
            Some("it") => Self::It,
            Some("ru") => Self::Ru,
            Some("pt") => Self::Pt,
            Some("zh") => match parts.next() {
                Some("hant" | "tw" | "hk" | "mo") => Self::Traditional,
                _ => Self::Zh,
            },
            _ => Self::En,
        }
    }

    pub fn text(self, zh: &'static str, en: &'static str) -> &'static str {
        locales::text(self, zh, en)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: Theme,
    pub language: Language,
    pub close_to_tray: bool,
    pub show_tray: bool,
    pub remember_window_size: bool,
    pub always_on_top: bool,
    pub check_updates_on_start: bool,
    pub auto_download_updates: bool,
    pub skipped_update: Option<[u64; 3]>,
    pub hardware_acceleration: bool,
    pub prevent_sleep: bool,
    pub notify_download: bool,
    pub proxy: proxy::Proxy,
    pub monitor_enabled: bool,
    pub monitor_background: bool,
    pub monitor_seconds: u8,
    pub usage_enabled: bool,
    pub usage_minutes: u8,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            language: sys_locale::get_locale()
                .as_deref()
                .map(Language::from_locale)
                .unwrap_or_default(),
            close_to_tray: true,
            show_tray: true,
            remember_window_size: false,
            always_on_top: false,
            check_updates_on_start: true,
            auto_download_updates: false,
            skipped_update: None,
            hardware_acceleration: true,
            prevent_sleep: false,
            notify_download: false,
            proxy: proxy::Proxy::Auto,
            monitor_enabled: false,
            monitor_background: true,
            monitor_seconds: 2,
            usage_enabled: false,
            usage_minutes: 1,
        }
    }
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer_pretty(&mut file, value)?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|e| e.error)?;
    Ok(())
}

const VERSION: u64 = 1;

type Exclusions = std::collections::BTreeSet<String>;

impl Settings {
    pub const USAGE_INTERVALS: [u8; 4] = [1, 5, 10, 30];
    pub const INTERVALS: [u8; 5] = [1, 2, 3, 5, 10];
    fn read(path: &Path) -> Result<Option<(Self, Option<Exclusions>)>> {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let mut fields: serde_json::Map<String, serde_json::Value> =
            serde_json::from_slice(&bytes)?;
        // 无版本配置沿用原字段，在下次保存时补齐新字段和版本。
        if let Some(raw) = fields.remove("version") {
            let version: u64 = serde_json::from_value(raw)?;
            if version != VERSION {
                return Err(CoreError::UnsupportedVersion(version));
            }
        }
        let excluded = fields
            .remove("usage_excluded")
            .map(serde_json::from_value::<Exclusions>)
            .transpose()?;
        let mut settings: Self = serde_json::from_value(fields.into())?;
        if !Self::INTERVALS.contains(&settings.monitor_seconds) {
            settings.monitor_seconds = Self::default().monitor_seconds;
        }
        if !Self::USAGE_INTERVALS.contains(&settings.usage_minutes) {
            settings.usage_minutes = Self::default().usage_minutes;
        }
        Ok(Some((settings, excluded)))
    }

    pub fn exclusions(path: &Path) -> Result<Option<Exclusions>> {
        Ok(Self::read(path)?.and_then(|(_, items)| items))
    }

    pub fn load(path: &Path) -> Result<Self> {
        if let Some((settings, _)) = Self::read(path)? {
            return Ok(settings);
        }
        let defaults = Self::default();
        defaults.save(path)?;
        Ok(defaults)
    }

    pub fn save(self, path: &Path) -> Result<()> {
        self.save_with_exclusions(path, None)
    }

    pub fn save_with_exclusions(self, path: &Path, items: Option<&Exclusions>) -> Result<()> {
        // 普通设置保存时保留排除列表；空列表与尚未迁移不同。
        let previous = Self::exclusions(path)?;
        let mut document = serde_json::to_value(self)?;
        if let Some(items) = items.or(previous.as_ref()) {
            document["usage_excluded"] = serde_json::to_value(items)?;
        }
        document["version"] = VERSION.into();
        write_json(path, &document)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowSize {
    pub width: u32,
    pub height: u32,
}

impl Default for WindowSize {
    fn default() -> Self {
        Self {
            width: 1024,
            height: 630,
        }
    }
}

impl WindowSize {
    pub const MIN: Self = Self {
        width: 630,
        height: 420,
    };
    fn validate(self) -> Result<Self> {
        if (Self::MIN.width..=16384).contains(&self.width)
            && (Self::MIN.height..=16384).contains(&self.height)
        {
            Ok(self)
        } else {
            Err(CoreError::InvalidSize)
        }
    }
    pub fn load(path: &Path) -> Result<Self> {
        serde_json::from_slice::<Self>(&fs::read(path)?)?.validate()
    }
    pub fn save(self, path: &Path) -> Result<()> {
        write_json(path, &self.validate()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn added_languages_round_trip_and_translate() -> Result<()> {
        for lang in [
            Language::De,
            Language::Fr,
            Language::Hi,
            Language::It,
            Language::Pt,
            Language::Ru,
        ] {
            let tag = lang.text("zh-CN", "en");
            assert_eq!(Language::from_locale(tag), lang);
            let serialized = serde_json::to_string(&lang)?;
            assert_eq!(serde_json::from_str::<Language>(&serialized)?, lang);
            for key in [
                "语言",
                "应用设置",
                "下载",
                "资源",
                "看板连接",
                "依赖",
                "启用监控",
            ] {
                assert_ne!(lang.text(key, ""), "", "{tag}: {key}");
            }
            assert_eq!(lang.text("未翻译的键", "Fallback"), "Fallback");
        }
        Ok(())
    }

    #[test]
    fn system_language_falls_back_to_english() {
        assert_eq!(Language::default(), Language::En);
        for (locale, expected) in [
            ("zh_CN.UTF-8", Language::Zh),
            ("zh-Hans-HK", Language::Zh),
            ("zh-Hant", Language::Traditional),
            ("zh-TW", Language::Traditional),
            ("zh_HK", Language::Traditional),
            ("zh-MO", Language::Traditional),
            ("ja-JP", Language::Ja),
            ("en-US", Language::En),
            ("fr-FR", Language::Fr),
            ("de_DE.UTF-8", Language::De),
            ("hi-IN", Language::Hi),
            ("it-IT", Language::It),
            ("ru-RU", Language::Ru),
            ("pt-BR", Language::Pt),
            ("es-ES", Language::En),
            ("", Language::En),
        ] {
            assert_eq!(Language::from_locale(locale), expected, "{locale}");
        }
    }

    #[test]
    fn legacy_upgrade_and_round_trip() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("settings.json");
        assert_eq!(Settings::load(&path)?, Settings::default());
        assert!(path.is_file());
        fs::write(
            &path,
            r#"{"theme":"dark","close_to_tray":false,"start_minimized":true}"#,
        )?;
        let mut s = Settings::load(&path)?;
        assert_eq!(
            s,
            Settings {
                theme: Theme::Dark,
                close_to_tray: false,
                ..Settings::default()
            }
        );
        s.language = Language::Ja;
        s.notify_download = true;
        s.prevent_sleep = true;
        s.hardware_acceleration = false;
        s.proxy = proxy::Proxy::Direct;
        s.show_tray = false;
        s.remember_window_size = true;
        s.save(&path)?;
        let document: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
        assert_eq!(document["version"], VERSION);
        assert!(document.get("start_minimized").is_none());
        assert_eq!(Settings::load(&path)?, s);
        Ok(())
    }

    #[test]
    fn translated_settings_labels() {
        for (language, title) in [(Language::Traditional, "設定"), (Language::Ja, "設定")] {
            assert_eq!(language.text("设置", "Settings"), title);
            assert_ne!(language.text("下载", "Downloads"), "下载");
        }
    }

    #[test]
    fn protects_unreadable_or_newer_files() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("settings.json");
        let s = Settings::load(&path)?;
        fs::write(&path, r#"{"version":2,"theme":"unknown"}"#)?;
        assert!(matches!(
            s.save(&path),
            Err(CoreError::UnsupportedVersion(2))
        ));
        for raw in [
            "{",
            "[]",
            r#"{"version":null}"#,
            r#"{"version":2}"#,
            r#"{"theme":"bad"}"#,
        ] {
            fs::write(&path, raw)?;
            assert!(Settings::load(&path).is_err());
            assert!(s.save(&path).is_err());
            assert_eq!(fs::read_to_string(&path)?, raw);
        }
        Ok(())
    }

    #[test]
    fn validates_size_on_read_and_write() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("window.json");
        WindowSize::MIN.save(&path)?;
        assert!(
            WindowSize {
                width: 0,
                height: 720
            }
            .save(&path)
            .is_err()
        );
        assert_eq!(WindowSize::load(&path)?, WindowSize::MIN);
        fs::write(&path, r#"{"width":99999,"height":600}"#)?;
        assert!(matches!(
            WindowSize::load(&path),
            Err(CoreError::InvalidSize)
        ));
        Ok(())
    }
}
