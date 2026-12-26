use serde::{Deserialize, Serialize};

// 两端共用有限的操作和展示字段，下载地址、摘要和可执行路径只留在原生端。
#[derive(Clone, Copy, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub enum Tool {
    YtDlp,
    Ffmpeg,
}
#[derive(Clone, Copy, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub enum Action {
    Scan,
    Check,
    Install,
    System,
    Managed,
}
#[derive(Clone, Copy, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub enum Phase {
    Download(Option<u8>),
    Verify,
    Extract,
    Install,
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Row {
    pub system: Option<String>,
    pub managed: Option<String>,
    pub invalid: Option<String>,
    pub preferred_system: bool,
    pub latest: Option<String>,
    pub up_to_date: bool,
}
#[derive(Default, Serialize, Deserialize)]
pub struct Inventory {
    pub yt: Row,
    pub media: Row,
    pub probe: Option<String>,
}
