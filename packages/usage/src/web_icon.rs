use image::{ImageFormat, RgbaImage, imageops};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const SIZE: u32 = 72;
const CAPACITY: usize = 256;
const TTL: Duration = Duration::from_secs(60);
type Icon = (String, Arc<[u8]>);
type Cache = BTreeMap<String, (Instant, Option<Icon>)>;
static CACHE: Mutex<Cache> = Mutex::new(BTreeMap::new());

/// 按应用 ID 返回 WebP 内容的 SHA-256 和图标字节。首次加载可能涉及磁盘读取。
pub fn web_icon(id: &str) -> Option<(String, Arc<[u8]>)> {
    cached(&CACHE, id, Instant::now(), || {
        encode(&crate::detect::icon(id)?)
    })
}

fn cached(
    cache: &Mutex<Cache>,
    id: &str,
    now: Instant,
    load: impl FnOnce() -> Option<Icon>,
) -> Option<Icon> {
    if id.trim().is_empty()
        || id.len() > 512
        || id.contains(['/', '\\', ':'])
        || id.chars().any(char::is_control)
        || matches!(id, "." | "..")
    {
        return None;
    }
    {
        let cache = cache.lock().ok()?;
        if let Some((time, icon)) = cache.get(id)
            && now.duration_since(*time) < TTL
        {
            return icon.clone();
        }
    }
    let icon = load();
    let mut cache = cache.lock().ok()?;
    cache.retain(|_, (time, _)| now.duration_since(*time) < TTL);
    if cache.len() >= CAPACITY
        && let Some(oldest) = cache
            .iter()
            .min_by_key(|(_, (time, _))| *time)
            .map(|(id, _)| id.clone())
    {
        cache.remove(&oldest);
    }
    cache.insert(id.to_owned(), (now, icon.clone()));
    icon
}

fn encode(png: &[u8]) -> Option<Icon> {
    if png.len() > 128 * 1024 {
        return None;
    }
    let image = image::load_from_memory_with_format(png, ImageFormat::Png)
        .ok()?
        .resize(SIZE, SIZE, imageops::FilterType::Lanczos3)
        .into_rgba8();
    let mut canvas = RgbaImage::new(SIZE, SIZE);
    imageops::replace(
        &mut canvas,
        &image,
        ((SIZE - image.width()) / 2).into(),
        ((SIZE - image.height()) / 2).into(),
    );
    let mut bytes = Vec::new();
    image::codecs::webp::WebPEncoder::new_lossless(&mut bytes)
        .encode(&canvas, SIZE, SIZE, image::ExtendedColorType::Rgba8)
        .ok()?;
    if bytes.len() > 24576 {
        return None;
    }
    Some((format!("{:x}", Sha256::digest(&bytes)), bytes.into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context;

    #[test]
    fn transparent_webp_preserves_aspect_and_hash() -> anyhow::Result<()> {
        let mut png = std::io::Cursor::new(Vec::new());
        RgbaImage::from_pixel(20, 10, image::Rgba([100, 30, 50, 255]))
            .write_to(&mut png, ImageFormat::Png)?;
        let (hash, data) = encode(png.get_ref()).context("WebP 编码失败")?;
        assert_eq!(hash.len(), 64);
        assert_eq!(hash, format!("{:x}", Sha256::digest(&data)));
        assert!(data.len() <= 24576);
        let image = image::load_from_memory_with_format(&data, ImageFormat::WebP)?.into_rgba8();
        assert_eq!(image.dimensions(), (72, 72));
        assert_eq!(image[(36, 17)][3], 0);
        assert_eq!(image[(36, 18)][3], 255);
        assert_eq!(image[(36, 54)][3], 0);
        Ok(())
    }

    #[test]
    fn cache_bounds_and_expires_hits_and_misses() {
        let cache = Mutex::new(Cache::new());
        let now = Instant::now();
        for bad in ["", "../test", "/tmp/icon.png", "C:\\x", ".."] {
            assert!(cached(&cache, bad, now, || unreachable!()).is_none());
        }
        assert!(cached(&cache, "app", now, || None).is_none());
        assert!(cached(&cache, "app", now, || unreachable!()).is_none());
        assert!(
            cached(&cache, "app", now + TTL, || Some((
                String::new(),
                Arc::from([])
            )))
            .is_some()
        );
        assert!(cached(&cache, "app", now + TTL, || unreachable!()).is_some());
        assert!(cached(&cache, "app", now + TTL * 2, || None).is_none());
        for n in 0..=CAPACITY {
            cached(&cache, &n.to_string(), now + TTL * 2, || None);
        }
        assert_eq!(cache.into_inner().ok().map(|c| c.len()), Some(CAPACITY));
    }
}
