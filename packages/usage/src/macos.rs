use anyhow::{Context, Result, ensure};
use std::{collections::BTreeMap, process::Command, sync::Mutex};

static ICONS: Mutex<BTreeMap<String, Vec<u8>>> = Mutex::new(BTreeMap::new());

const SCRIPT: &str = r#"
ObjC.import('AppKit');

function smallPNG(image) {
    const size = 48;
    const bitmap = $.NSBitmapImageRep.alloc
        .initWithBitmapDataPlanesPixelsWidePixelsHighBitsPerSampleSamplesPerPixelHasAlphaIsPlanarColorSpaceNameBytesPerRowBitsPerPixel(
            null, size, size, 8, 4, true, false, $.NSDeviceRGBColorSpace, 0, 0);
    const context = $.NSGraphicsContext.graphicsContextWithBitmapImageRep(bitmap);
    $.NSGraphicsContext.saveGraphicsState;
    try {
        $.NSGraphicsContext.currentContext = context;
        image.drawInRectFromRectOperationFraction(
            $.NSMakeRect(0, 0, size, size), $.NSZeroRect, $.NSCompositeCopy, 1);
    } finally {
        $.NSGraphicsContext.restoreGraphicsState;
    }
    const png = bitmap.representationUsingTypeProperties($.NSPNGFileType, $({}));
    return ObjC.unwrap(png.base64EncodedStringWithOptions(0));
}

function run(argv) {
    const cached = new Set(JSON.parse(argv[0]));
    const apps = $.NSWorkspace.sharedWorkspace.runningApplications;
    const result = [];
    for (let i = 0; i < apps.count; i++) {
        const app = apps.objectAtIndex(i);
        if (app.activationPolicy !== $.NSApplicationActivationPolicyRegular) continue;
        const id = ObjC.unwrap(app.bundleIdentifier);
        const name = ObjC.unwrap(app.localizedName);
        if (!id || !name) continue;
        let icon = null;
        if (!cached.has(id)) {
            try { icon = smallPNG(app.icon); } catch (_) { /* 图标不可用不影响统计 */ }
            cached.add(id);
        }
        result.push([id, name, icon]);
    }
    return JSON.stringify(result);
}
"#;

/// 仅在用户开启统计后由采样线程调用。
pub fn running() -> Result<BTreeMap<String, String>> {
    let cached = {
        let icons = ICONS.lock().unwrap_or_else(|e| e.into_inner());
        serde_json::to_string(&icons.keys().collect::<Vec<_>>())?
    };
    let output = Command::new("/usr/bin/osascript")
        .args(["-l", "JavaScript", "-e", SCRIPT, &cached])
        .output()
        .context("无法启动 macOS 应用查询")?;
    ensure!(output.status.success(), "macOS 应用查询失败");
    parse(&output.stdout)
}

pub fn icon(id: &str) -> Option<Vec<u8>> {
    ICONS.lock().ok()?.get(id).cloned()
}

fn parse(data: &[u8]) -> Result<BTreeMap<String, String>> {
    let rows: Vec<(String, String, Option<String>)> =
        serde_json::from_slice(data).context("无法解析 macOS 应用列表")?;
    let mut apps = BTreeMap::new();
    for (id, name, encoded) in rows {
        if id.trim().is_empty() || name.trim().is_empty() {
            continue;
        }
        if let Some(png) = encoded.as_deref().and_then(decode_icon) {
            let mut icons = ICONS.lock().unwrap_or_else(|e| e.into_inner());
            if icons.len() >= 512 {
                icons.clear();
            }
            icons.insert(id.clone(), png);
        }
        apps.entry(id).or_insert(name);
    }
    Ok(apps)
}

fn decode_icon(encoded: &str) -> Option<Vec<u8>> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let png = STANDARD.decode(encoded).ok()?;
    png.starts_with(b"\x89PNG\r\n\x1a\n").then_some(png)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_names_and_deduplicates_by_bundle_id() -> Result<()> {
        let rows = r#"[
            ["org.example.editor", "编辑器 \"A\"", null],
            ["org.example.editor", "副本", null],
            ["org.example.other", "编辑器 \"A\"", "!"],
            ["", "无标识", null], ["org.example.empty", "  ", null]
        ]"#;
        let apps = parse(rows.as_bytes())?;
        assert_eq!(apps.len(), 2);
        assert_eq!(apps["org.example.editor"], "编辑器 \"A\"");
        assert!(icon("org.example.other").is_none());
        Ok(())
    }

    #[test]
    fn retains_cached_png_across_samples() -> Result<()> {
        parse(br#"[["org.example.png","Example","iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="]]"#)?;
        parse(br#"[["org.example.png","Example",null]]"#)?;
        assert!(icon("org.example.png").is_some());
        Ok(())
    }

    #[test]
    fn distinguishes_empty_and_invalid_output() -> Result<()> {
        assert!(parse(b"[]\n")?.is_empty());
        assert!(parse(b"not json").is_err());
        assert!(parse(b"[[1,2,null]]").is_err());
        let _: fn() -> Result<BTreeMap<String, String>> = running;
        Ok(())
    }
}
