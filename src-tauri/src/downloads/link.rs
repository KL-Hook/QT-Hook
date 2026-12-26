pub(super) fn complete_video_link(input: String) -> String {
    let raw = input.trim();
    let address = raw
        .strip_prefix("https://")
        .or_else(|| raw.strip_prefix("http://"))
        .or_else(|| raw.strip_prefix("//"))
        .unwrap_or(raw);
    let end = address.find(['/', '?', '#']).unwrap_or(address.len());
    let host = &address[..end];
    if host.eq_ignore_ascii_case("bilibili.com") || host.eq_ignore_ascii_case("www.bilibili.com") {
        format!("https://www.bilibili.com{}", &address[end..])
    } else {
        input
    }
}
