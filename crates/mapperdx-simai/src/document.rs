//! `maidata.txt` 完整文档解析与序列化。

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// maimai 谱面标准 7 难度槽位（对应 `&inote_1` .. `&inote_7`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Difficulty {
    Easy = 1,
    Basic = 2,
    Advanced = 3,
    Expert = 4,
    Master = 5,
    ReMaster = 6,
    Utage = 7,
}

impl Difficulty {
    pub const ALL: [Difficulty; 7] = [
        Difficulty::Easy,
        Difficulty::Basic,
        Difficulty::Advanced,
        Difficulty::Expert,
        Difficulty::Master,
        Difficulty::ReMaster,
        Difficulty::Utage,
    ];

    pub fn slot(self) -> usize {
        self as usize
    }

    pub fn from_slot(slot: usize) -> Option<Self> {
        match slot {
            1 => Some(Self::Easy),
            2 => Some(Self::Basic),
            3 => Some(Self::Advanced),
            4 => Some(Self::Expert),
            5 => Some(Self::Master),
            6 => Some(Self::ReMaster),
            7 => Some(Self::Utage),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Easy => "EASY",
            Self::Basic => "BASIC",
            Self::Advanced => "ADVANCED",
            Self::Expert => "EXPERT",
            Self::Master => "MASTER",
            Self::ReMaster => "Re:MASTER",
            Self::Utage => "UTAGE",
        }
    }
}

impl fmt::Display for Difficulty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// 单个难度槽位的数据。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DifficultySlot {
    pub level: String,
    pub designer: String,
    pub chart_text: String,
}

#[derive(Debug, Error)]
pub enum DocumentError {
    #[error("读取 maidata 文件失败: {0}")]
    Io(#[from] std::io::Error),
}

/// 完整的 `maidata.txt` 文档模型。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaidataDocument {
    pub title: String,
    pub artist: String,
    pub designer: String,
    pub first_offset_sec: f64,
    pub whole_bpm: Option<f64>,
    pub short_id: String,
    pub smsg: String,
    pub difficulties: [DifficultySlot; 7],
    /// 保留未识别的自定义 `&key=value` 字段，确保无损写回
    pub extra_fields: BTreeMap<String, String>,
}

impl Default for MaidataDocument {
    fn default() -> Self {
        Self {
            title: String::new(),
            artist: String::new(),
            designer: String::new(),
            first_offset_sec: 0.0,
            whole_bpm: None,
            short_id: String::new(),
            smsg: String::new(),
            difficulties: std::array::from_fn(|_| DifficultySlot::default()),
            extra_fields: BTreeMap::new(),
        }
    }
}

impl MaidataDocument {
    pub fn slot(&self, diff: Difficulty) -> &DifficultySlot {
        &self.difficulties[diff.slot() - 1]
    }

    pub fn slot_mut(&mut self, diff: Difficulty) -> &mut DifficultySlot {
        &mut self.difficulties[diff.slot() - 1]
    }

    /// 返回第一个非空谱面难度，否则默认 Master。
    pub fn first_non_empty_difficulty(&self) -> Difficulty {
        for diff in [
            Difficulty::Master,
            Difficulty::ReMaster,
            Difficulty::Expert,
            Difficulty::Advanced,
            Difficulty::Basic,
            Difficulty::Easy,
            Difficulty::Utage,
        ] {
            if !self.slot(diff).chart_text.trim().is_empty() {
                return diff;
            }
        }
        Difficulty::Master
    }

    /// 从磁盘读取 `maidata.txt`（自动去除 UTF-8 BOM 并归一化换行）。
    pub fn load_from_path(path: &Path) -> Result<Self, DocumentError> {
        let raw = std::fs::read_to_string(path)?;
        Ok(Self::parse(&raw))
    }

    /// 写回 `maidata.txt`。
    pub fn save_to_path(&self, path: &Path) -> Result<(), DocumentError> {
        std::fs::write(path, self.serialize())?;
        Ok(())
    }

    /// 解析 `maidata.txt` 原文。
    pub fn parse(input: &str) -> Self {
        let text = input.strip_prefix('\u{feff}').unwrap_or(input);
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");

        let mut doc = Self {
            title: String::new(),
            artist: String::new(),
            designer: String::new(),
            first_offset_sec: 0.0,
            whole_bpm: None,
            short_id: String::new(),
            smsg: String::new(),
            difficulties: std::array::from_fn(|_| DifficultySlot::default()),
            extra_fields: BTreeMap::new(),
        };

        let mut current_key: Option<String> = None;
        let mut current_val = String::new();

        let flush = |doc: &mut Self, key: Option<String>, val: &str| {
            let Some(k) = key else { return };
            let trimmed = val.trim();
            match k.as_str() {
                "title" => doc.title = trimmed.to_owned(),
                "artist" => doc.artist = trimmed.to_owned(),
                "des" => doc.designer = trimmed.to_owned(),
                "first" => {
                    doc.first_offset_sec = trimmed.parse::<f64>().unwrap_or(0.0);
                }
                "wholebpm" => {
                    doc.whole_bpm = trimmed.parse::<f64>().ok().filter(|v| *v > 0.0);
                }
                "shortid" => doc.short_id = trimmed.to_owned(),
                "smsg" => doc.smsg = trimmed.to_owned(),
                other => {
                    if let Some(rest) = other.strip_prefix("lv_")
                        && let Ok(slot) = rest.parse::<usize>()
                        && let Some(diff) = Difficulty::from_slot(slot)
                    {
                        doc.slot_mut(diff).level = trimmed.to_owned();
                        return;
                    }
                    if let Some(rest) = other.strip_prefix("des_")
                        && let Ok(slot) = rest.parse::<usize>()
                        && let Some(diff) = Difficulty::from_slot(slot)
                    {
                        doc.slot_mut(diff).designer = trimmed.to_owned();
                        return;
                    }
                    if let Some(rest) = other.strip_prefix("inote_")
                        && let Ok(slot) = rest.parse::<usize>()
                        && let Some(diff) = Difficulty::from_slot(slot)
                    {
                        // 谱面正文保留内部缩进和空行，仅去除首尾多余换行
                        doc.slot_mut(diff).chart_text = val.trim_matches('\n').to_owned();
                        return;
                    }
                    doc.extra_fields.insert(k, trimmed.to_owned());
                }
            }
        };

        for line in normalized.split('\n') {
            if let Some(rest) = line.strip_prefix('&')
                && let Some(eq_idx) = rest.find('=')
            {
                let key = rest[..eq_idx].trim().to_ascii_lowercase();
                if !key.is_empty()
                    && key
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    flush(&mut doc, current_key.take(), &current_val);
                    current_key = Some(key);
                    current_val.clear();
                    current_val.push_str(&rest[eq_idx + 1..]);
                    continue;
                }
            }
            if current_key.is_some() {
                current_val.push('\n');
                current_val.push_str(line);
            }
        }
        flush(&mut doc, current_key, &current_val);

        doc
    }

    /// 序列化为规范的 `maidata.txt` 文本。
    pub fn serialize(&self) -> String {
        let mut out = String::with_capacity(4096);
        out.push_str(&format!("&title={}\n", self.title));
        out.push_str(&format!("&artist={}\n", self.artist));
        if !self.designer.is_empty() {
            out.push_str(&format!("&des={}\n", self.designer));
        }
        if let Some(bpm) = self.whole_bpm {
            out.push_str(&format!("&wholebpm={}\n", format_float(bpm)));
        }
        out.push_str(&format!("&first={}\n", format_float(self.first_offset_sec)));
        if !self.short_id.is_empty() {
            out.push_str(&format!("&shortid={}\n", self.short_id));
        }
        if !self.smsg.is_empty() {
            out.push_str(&format!("&smsg={}\n", self.smsg));
        }
        for (k, v) in &self.extra_fields {
            out.push_str(&format!("&{k}={v}\n"));
        }

        for diff in Difficulty::ALL {
            let slot = self.slot(diff);
            if !slot.level.is_empty() {
                out.push_str(&format!("&lv_{}={}\n", diff.slot(), slot.level));
            }
            if !slot.designer.is_empty() {
                out.push_str(&format!("&des_{}={}\n", diff.slot(), slot.designer));
            }
        }
        out.push('\n');

        for diff in Difficulty::ALL {
            let slot = self.slot(diff);
            if !slot.chart_text.trim().is_empty() {
                out.push_str(&format!("&inote_{}=\n", diff.slot()));
                out.push_str(slot.chart_text.trim_matches('\n'));
                out.push_str("\n\n");
            }
        }
        out
    }
}

fn format_float(v: f64) -> String {
    if (v - v.round()).abs() < 1e-6 {
        format!("{}", v.round() as i64)
    } else {
        let s = format!("{v:.6}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

/// 谱面目录内自动探测到的关联媒体文件路径。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChartMediaPaths {
    pub bgm: Option<std::path::PathBuf>,
    pub bg_image: Option<std::path::PathBuf>,
    pub pv_video: Option<std::path::PathBuf>,
}

/// 扫描谱面所在目录的标准媒体文件（`track.*`、`bg.*`、`pv.mp4`）。
pub fn discover_chart_media(dir: &Path) -> ChartMediaPaths {
    let bgm = ["track.mp3", "track.ogg", "track.wav", "track.flac"]
        .into_iter()
        .map(|name| dir.join(name))
        .find(|p| p.is_file());
    let bg_image = ["bg.jpg", "bg.png", "bg.jpeg", "bg.webp"]
        .into_iter()
        .map(|name| dir.join(name))
        .find(|p| p.is_file());
    let pv = dir.join("pv.mp4");
    ChartMediaPaths {
        bgm,
        bg_image,
        pv_video: pv.is_file().then_some(pv),
    }
}
