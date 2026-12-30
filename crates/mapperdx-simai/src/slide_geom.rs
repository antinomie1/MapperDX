//! 街机精确 Slide / Wifi 几何查找库（覆盖 608 种 Slide + 8 种 Wifi）。
//!
//! 通过 8 重旋转对称性，仅嵌入 76.5 KB 的 `assets/slide_geom.bin`（76 个 `lane-1` 规范 Slide + `1w5` Wifi），
//! 运行时 0ms 加载、0.00007px 精度还原全部 608 种 Slide 箭头坐标/角度/分区与星星轨迹。

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::geometry::{arc_is_cw, wrap_lane};
use crate::{SlideSegment, SlideShape, SlideTrack};

static SLIDE_GEOM_BYTES: &[u8] = include_bytes!("../../../assets/slide_geom.bin");

#[derive(Debug, Clone, Copy)]
pub struct StarSample {
    /// 相对盘面中心的逻辑坐标（540 画布，中心 0,0，Y 向下）
    pub x: f32,
    pub y: f32,
    /// 原始星星角度（绘制时使用 `360.0 - angle`）
    pub angle_deg: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct TrackArrow {
    /// 相对盘面中心的逻辑坐标（540 画布，中心 0,0，Y 向下）
    pub x: f32,
    pub y: f32,
    /// 原始箭头旋转角（绘制时使用 `-rotation_deg`）
    pub rotation_deg: f32,
    /// Wifi 专用纹理序号 `0..=10`（普通 Slide 为 0）
    pub image_index: u8,
}

#[derive(Debug, Clone)]
pub struct TrackArea {
    pub threshold: f32,
    pub arrows: Vec<TrackArrow>,
}

#[derive(Debug, Clone)]
pub struct CanonicalSlide {
    pub end_lane: u8,
    pub critical_proportion: f32,
    pub samples: Vec<StarSample>,
    pub areas: Vec<TrackArea>,
}

#[derive(Debug, Clone)]
pub struct CanonicalWifi {
    pub critical_proportion: f32,
    pub lane_samples: [Vec<StarSample>; 3],
    pub areas: Vec<TrackArea>,
}

pub struct SlideGeomTable {
    pub slides: HashMap<String, CanonicalSlide>,
    pub wifi_1w5: CanonicalWifi,
}

struct BinReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> BinReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }
    fn read_u8(&mut self) -> u8 {
        let v = self.data[self.pos];
        self.pos += 1;
        v
    }
    fn read_u16(&mut self) -> u16 {
        let v = u16::from_le_bytes([self.data[self.pos], self.data[self.pos + 1]]);
        self.pos += 2;
        v
    }
    fn read_f32(&mut self) -> f32 {
        let v = f32::from_le_bytes([
            self.data[self.pos],
            self.data[self.pos + 1],
            self.data[self.pos + 2],
            self.data[self.pos + 3],
        ]);
        self.pos += 4;
        v
    }
    fn read_str(&mut self, len: usize) -> String {
        let s = std::str::from_utf8(&self.data[self.pos..self.pos + len])
            .unwrap_or("")
            .to_owned();
        self.pos += len;
        s
    }
}

pub fn slide_geom_table() -> &'static SlideGeomTable {
    static TABLE: OnceLock<SlideGeomTable> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut r = BinReader::new(SLIDE_GEOM_BYTES);
        assert_eq!(&r.data[0..4], b"MDSG", "invalid slide_geom.bin magic");
        r.pos = 4;
        let slide_count = r.read_u16() as usize;
        let _ver = r.read_u16();
        let mut slides = HashMap::with_capacity(slide_count);

        for _ in 0..slide_count {
            let klen = r.read_u8() as usize;
            let key = r.read_str(klen);
            let end_lane = r.read_u8();
            let critical_proportion = r.read_f32();
            let sample_count = r.read_u16() as usize;
            let mut samples = Vec::with_capacity(sample_count);
            for _ in 0..sample_count {
                samples.push(StarSample {
                    x: r.read_f32(),
                    y: r.read_f32(),
                    angle_deg: r.read_f32(),
                });
            }
            let area_count = r.read_u8() as usize;
            let mut areas = Vec::with_capacity(area_count);
            for _ in 0..area_count {
                let threshold = r.read_f32();
                let arrow_count = r.read_u16() as usize;
                let mut arrows = Vec::with_capacity(arrow_count);
                for _ in 0..arrow_count {
                    arrows.push(TrackArrow {
                        x: r.read_f32(),
                        y: r.read_f32(),
                        rotation_deg: r.read_f32(),
                        image_index: 0,
                    });
                }
                areas.push(TrackArea { threshold, arrows });
            }
            slides.insert(
                key,
                CanonicalSlide {
                    end_lane,
                    critical_proportion,
                    samples,
                    areas,
                },
            );
        }

        let w_crit = r.read_f32();
        let lane_cnt = r.read_u8() as usize;
        let mut lane_samples_vec: Vec<Vec<StarSample>> = Vec::with_capacity(lane_cnt);
        for _ in 0..lane_cnt {
            let sc = r.read_u16() as usize;
            let mut ls = Vec::with_capacity(sc);
            for _ in 0..sc {
                ls.push(StarSample {
                    x: r.read_f32(),
                    y: r.read_f32(),
                    angle_deg: r.read_f32(),
                });
            }
            lane_samples_vec.push(ls);
        }
        let w_area_cnt = r.read_u8() as usize;
        let mut w_areas = Vec::with_capacity(w_area_cnt);
        for _ in 0..w_area_cnt {
            let threshold = r.read_f32();
            let ac = r.read_u16() as usize;
            let mut arrows = Vec::with_capacity(ac);
            for _ in 0..ac {
                arrows.push(TrackArrow {
                    x: r.read_f32(),
                    y: r.read_f32(),
                    rotation_deg: r.read_f32(),
                    image_index: r.read_u8(),
                });
            }
            w_areas.push(TrackArea { threshold, arrows });
        }

        let l0 = lane_samples_vec.first().cloned().unwrap_or_default();
        let l1 = lane_samples_vec.get(1).cloned().unwrap_or_default();
        let l2 = lane_samples_vec.get(2).cloned().unwrap_or_default();

        SlideGeomTable {
            slides,
            wifi_1w5: CanonicalWifi {
                critical_proportion: w_crit,
                lane_samples: [l0, l1, l2],
                areas: w_areas,
            },
        }
    })
}

/// 将标准滑轨旋转到 1 号键起始的规范轨迹。
pub fn canonical_slide(seg: &SlideSegment) -> Option<&'static CanonicalSlide> {
    let step = i32::from(seg.start.as_button()?) - 1;
    let end = wrap_lane(i32::from(seg.end.as_button()?) - step);
    let op = match &seg.shape {
        SlideShape::Straight => "-",
        SlideShape::ShortArc => "^",
        SlideShape::ArcLeft | SlideShape::ArcRight => {
            if arc_is_cw(seg.start, matches!(seg.shape, SlideShape::ArcRight)) {
                ">"
            } else {
                "<"
            }
        }
        SlideShape::CenterV => "v",
        SlideShape::LoopP => "p",
        SlideShape::LoopQ => "q",
        SlideShape::BigLoopP => "pp",
        SlideShape::BigLoopQ => "qq",
        SlideShape::ThunderS => "s",
        SlideShape::ThunderZ => "z",
        SlideShape::GrandV { mid } => {
            let mid = wrap_lane(i32::from(mid.as_button()?) - step);
            return slide_geom_table().slides.get(&format!("1V{mid}{end}"));
        }
        _ => return None,
    };
    slide_geom_table().slides.get(&format!("1{op}{end}"))
}

/// 连锁滑轨各段的起始比例和时长比例。未逐段指定时长时按轨迹长度分配。
pub fn segment_fractions<'a>(
    track: &SlideTrack,
    samples: impl Iterator<Item = &'a [StarSample]>,
) -> Vec<(f64, f64)> {
    let timed = track.segments.iter().all(|seg| seg.duration_sec.is_some());
    let mut parts: Vec<_> = track
        .segments
        .iter()
        .zip(samples)
        .map(|(seg, path)| {
            let weight = if timed {
                seg.duration_sec.unwrap_or_default().max(1e-4)
            } else {
                path.windows(2)
                    .map(|p| (p[1].x - p[0].x).hypot(p[1].y - p[0].y) as f64)
                    .sum::<f64>()
                    .max(1.0)
            };
            (0.0, weight)
        })
        .collect();
    let total = parts.iter().map(|p| p.1).sum::<f64>();
    let mut acc = 0.0;
    for (start, duration) in &mut parts {
        *start = acc;
        *duration /= total;
        acc += *duration;
    }
    parts
}
