//! Alpha 扩展指令结构与解析器。

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::model::{Note, NoteKind, SourceSpan};

/// Alpha 指令大类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum AlphaKind {
    Sv,
    Hs,
    Spawn,
    SpawnMode,
    Destroy,
    Bounce,
    Fake,
    Color,
    ColorV,
    Size,
    SizeV,
    Alpha,
    AlphaV,
    Angle,
    AngleV,
    Text,
    JLine,
    JudgeLine,
    Expand,
    Outer,
    Inner,
    Toggle,
    Combo,
    Filter,
    Media,
}

/// Alpha 音符作用目标。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum AlphaTarget {
    Global = 0,
    Tap = 1,
    Each = 2,
    Hold = 3,
    Slide = 4,
    Star = 5,
    Break = 6,
    Mine = 7,
    Touch = 8,
    TouchHold = 9,
    SlideStar = 10,
    BlockArea = 11,
}

impl AlphaTarget {
    pub fn from_name(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "tap" => Some(Self::Tap),
            "each" => Some(Self::Each),
            "hold" => Some(Self::Hold),
            "slide" => Some(Self::Slide),
            "star" => Some(Self::Star),
            "break" => Some(Self::Break),
            "mine" => Some(Self::Mine),
            "touch" => Some(Self::Touch),
            "touchhold" => Some(Self::TouchHold),
            "slidestar" => Some(Self::SlideStar),
            "blockarea" | "noise" => Some(Self::BlockArea),
            _ => None,
        }
    }
}

/// 标量/二维缩放/RGB 颜色三元组值。
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct AlphaValue {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

/// 音符属性或显示属性的缓动过渡曲线。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AlphaCurve {
    pub from: AlphaValue,
    pub to: AlphaValue,
    pub duration: f64,
    pub easing: String,
    pub power: f64,
}

impl Default for AlphaCurve {
    fn default() -> Self {
        Self {
            from: AlphaValue::default(),
            to: AlphaValue::default(),
            duration: 0.0,
            easing: String::new(),
            power: 2.0,
        }
    }
}

/// Alpha 字幕（`<TEXT*(...)>`）完整描述。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AlphaSubtitle {
    pub text: String,
    pub font: String,
    pub index: i32,
    pub duration: f64,
    pub transition: f64,
    pub x: f64,
    pub y: f64,
    pub size: f64,
    pub typewriter: bool,
    pub centered: bool,
    pub rgb: u32,
}

impl Default for AlphaSubtitle {
    fn default() -> Self {
        Self {
            text: String::new(),
            font: String::new(),
            index: 0,
            duration: -1.0,
            transition: 0.0,
            x: 0.0,
            y: 0.0,
            size: 0.0,
            typewriter: false,
            centered: false,
            rgb: 0xFFFFFF,
        }
    }
}

/// 单条规范化后的 Alpha 事件（每个目标赋值对应一条，按源码顺序保存）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AlphaEvent {
    pub kind: AlphaKind,
    pub stream: i32,
    pub bpm: f64,
    pub name: String,
    pub arguments: Vec<String>,
    pub target: AlphaTarget,
    pub second: f64,
    pub reset: bool,
    pub curve: AlphaCurve,
    pub subtitle: AlphaSubtitle,
    pub span: SourceSpan,
}

const EASING_NAMES: &[&str] = &[
    "linear",
    "easein",
    "easeout",
    "easeinout",
    "sinein",
    "sineout",
    "sineinout",
    "expoin",
    "expoout",
    "expoinout",
    "circin",
    "circout",
    "circinout",
    "smoothstep",
    "smootherstep",
    "backin",
    "backout",
    "backinout",
    "elasticin",
    "elasticout",
    "elasticinout",
    "bouncein",
    "bounceout",
    "bounceinout",
];

fn command_kind(name: &str) -> Option<AlphaKind> {
    match name {
        "SV" => Some(AlphaKind::Sv),
        "HS" => Some(AlphaKind::Hs),
        "SPAWN" => Some(AlphaKind::Spawn),
        "SPAWNMODE" => Some(AlphaKind::SpawnMode),
        "DESTROY" => Some(AlphaKind::Destroy),
        "BOUNCE" => Some(AlphaKind::Bounce),
        "FAKE" => Some(AlphaKind::Fake),
        "COLOR" => Some(AlphaKind::Color),
        "COLORV" => Some(AlphaKind::ColorV),
        "SIZE" => Some(AlphaKind::Size),
        "SIZEV" => Some(AlphaKind::SizeV),
        "ALPHA" => Some(AlphaKind::Alpha),
        "ALPHAV" => Some(AlphaKind::AlphaV),
        "ANGLE" => Some(AlphaKind::Angle),
        "ANGLEV" => Some(AlphaKind::AngleV),
        "JLINE" => Some(AlphaKind::JLine),
        "TEXT" => Some(AlphaKind::Text),
        "JUDGELINEEXPAND" => Some(AlphaKind::Expand),
        "JUDGELINE" => Some(AlphaKind::JudgeLine),
        "SHOWJUDGETEXT" | "SHOWJUDGEINFO" | "SHOWCOMBOINFO" => Some(AlphaKind::Toggle),
        "COMBODISPLAY" => Some(AlphaKind::Combo),
        "OUTERBRIGHTNESS" => Some(AlphaKind::Outer),
        "INNERBRIGHTNESS" => Some(AlphaKind::Inner),
        "GAUSSIAN" | "NEON" | "TRAIL" | "FADE" | "FLASH" | "BRIGHTNESS" | "SATURATION"
        | "CONTRAST" | "RAINBOW" | "VIGNETTE" | "ZOOM" | "GLITCH" | "TVNOISE" | "SHATTER"
        | "RADIALBLUR" | "RIPPLE" | "PIXELATE" | "LENSDISTORT" | "SPLIT" | "KALEIDOSCOPE"
        | "BLOOM" | "INVERT" | "POSTERIZE" | "HUE" | "TINT" | "FLIP" | "MOVE" | "ROTATE"
        | "SHAKE" => Some(AlphaKind::Filter),
        "AUDIO" | "PVOVERLAY" => Some(AlphaKind::Media),
        _ => None,
    }
}

/// 精确判定源码位置 `pos` 是否为 `<CMD*...>` 命令起点（区分 TouchSlide 如 `A1<A3` / `A1<C[4:1]`）。
pub fn starts_alpha_command(src: &str, mut pos: usize, limit: usize) -> bool {
    let bytes = src.as_bytes();
    if pos + 1 >= limit || bytes[pos] != b'<' {
        return false;
    }
    while pos + 1 < limit && matches!(bytes[pos + 1], b' ' | b'\t') {
        pos += 1;
    }
    if pos + 1 >= limit {
        return false;
    }
    let c = bytes[pos + 1];
    if matches!(c, b'A'..=b'E' | b'a'..=b'e') {
        if pos + 2 >= limit {
            return false;
        }
        let next = bytes[pos + 2];
        if (b'1'..=b'8').contains(&next) || matches!(next, b'[' | b'<' | b'>') {
            return false;
        }
        if c == b'C' {
            for &ch in &bytes[(pos + 2)..limit] {
                if ch == b'[' {
                    return false;
                }
                if matches!(ch, b'*' | b'>' | b'<' | b',' | b'\n' | b'\r') {
                    break;
                }
            }
        }
    }
    c.is_ascii_alphabetic() || c == b'*'
}

/// 按顶层逗号分割参数（支持嵌套圆括号与双引号转义）。
pub fn split_alpha_arguments(text: &str) -> Result<Vec<&str>, &'static str> {
    let bytes = text.as_bytes();
    let mut depth: i32 = 0;
    let mut start = 0usize;
    let mut in_quote = false;
    let mut i = 0usize;
    let mut out = Vec::new();
    while i < bytes.len() {
        let b = bytes[i];
        if in_quote && b == b'\\' {
            i += 2;
            continue;
        }
        if b == b'"' {
            in_quote = !in_quote;
        } else if !in_quote {
            if b == b'(' {
                depth += 1;
            } else if b == b')' {
                depth -= 1;
                if depth < 0 {
                    return Err("参数圆括号不匹配");
                }
            } else if b == b',' && depth == 0 {
                out.push(text[start..i].trim());
                start = i + 1;
            }
        }
        i += 1;
    }
    if in_quote {
        return Err("双引号未闭合");
    }
    if depth != 0 {
        return Err("参数圆括号未闭合");
    }
    out.push(text[start..].trim());
    Ok(out)
}

fn parse_number(s: &str) -> Result<f64, String> {
    let v = s
        .trim()
        .parse::<f64>()
        .map_err(|_| format!("期望有限数值: '{s}'"))?;
    if !v.is_finite() {
        return Err(format!("期望有限数值: '{s}'"));
    }
    Ok(v)
}

fn parse_time(s: &str, bpm: f64) -> Result<f64, String> {
    let t = s.trim();
    let out = if let Some((div_s, beats_s)) = t.split_once(':') {
        let div = parse_number(div_s)?;
        if div <= 0.0 || bpm <= 0.0 {
            return Err(format!("无效拍长: '{s}'"));
        }
        let beats = parse_number(beats_s)?;
        240.0 / bpm / div * beats
    } else {
        parse_number(t)?
    };
    if out < 0.0 || !out.is_finite() {
        return Err(format!("时长必须为非负数: '{s}'"));
    }
    Ok(out)
}

fn parse_hex(s: &str, allow_alpha: bool) -> Result<u32, String> {
    let t = s.trim();
    let ok_len = t.len() == 6 || (allow_alpha && t.len() == 8);
    if !ok_len || !t.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("无效十六进制颜色: '{s}'"));
    }
    let mut v = u32::from_str_radix(t, 16).map_err(|_| format!("无效十六进制颜色: '{s}'"))?;
    if allow_alpha && t.len() == 6 {
        v = (v << 8) | 0xFF;
    }
    Ok(v)
}

fn parse_endpoint(kind: AlphaKind, s: &str) -> Result<AlphaValue, String> {
    let t = s.trim();
    if matches!(kind, AlphaKind::Color | AlphaKind::ColorV) {
        let packed = parse_hex(t, false)?;
        return Ok(AlphaValue {
            x: ((packed >> 16) & 0xFF) as f64,
            y: ((packed >> 8) & 0xFF) as f64,
            z: (packed & 0xFF) as f64,
        });
    }
    if matches!(kind, AlphaKind::Size | AlphaKind::SizeV) {
        if t.starts_with('(') && t.ends_with(')') {
            let pair = split_alpha_arguments(&t[1..t.len() - 1]).map_err(|e| e.to_owned())?;
            if pair.len() != 2 {
                return Err(format!("二维缩放需要 2 个数值: '{s}'"));
            }
            return Ok(AlphaValue {
                x: parse_number(pair[0])?,
                y: parse_number(pair[1])?,
                z: 0.0,
            });
        }
        let v = parse_number(t)?;
        return Ok(AlphaValue { x: v, y: v, z: 0.0 });
    }
    let v = parse_number(t)?;
    if matches!(kind, AlphaKind::Alpha | AlphaKind::AlphaV) && !(0.0..=1.0).contains(&v) {
        return Err(format!("透明度应在 0..=1 之间: '{s}'"));
    }
    Ok(AlphaValue { x: v, y: 0.0, z: 0.0 })
}

fn parse_note_value(raw: &str, bpm: f64, event: &mut AlphaEvent) -> Result<(), String> {
    let mut s = raw.trim();
    let kind = event.kind;
    let mut parts: Vec<&str> = Vec::new();
    if s.starts_with('(') && s.ends_with(')') {
        parts = split_alpha_arguments(&s[1..s.len() - 1]).map_err(|e| e.to_owned())?;
        if parts.len() == 1 {
            s = parts[0];
        }
    }

    if kind == AlphaKind::Fake {
        if s.eq_ignore_ascii_case("true") || s == "1" {
            event.curve.to.x = 1.0;
        } else if s.eq_ignore_ascii_case("false") || s == "0" {
            event.curve.to.x = 0.0;
        } else {
            return Err(format!("FAKE 期望 True/False: '{s}'"));
        }
    } else if (s.eq_ignore_ascii_case("null")
        && !(kind == AlphaKind::Hs && event.target == AlphaTarget::Global))
        || (kind == AlphaKind::Bounce && s.eq_ignore_ascii_case("false"))
    {
        event.reset = true;
    } else if kind == AlphaKind::SpawnMode {
        if s.eq_ignore_ascii_case("once") {
            event.curve.to.x = 1.0;
        } else if s.eq_ignore_ascii_case("rewind") || s.eq_ignore_ascii_case("continuous") {
            event.curve.to.x = 0.0;
        } else {
            return Err(format!("SPAWNMODE 期望 Once/Rewind/NULL: '{s}'"));
        }
    } else if kind == AlphaKind::Bounce {
        let dur = parse_time(s, bpm)?;
        if dur <= 0.0 {
            return Err(format!("BOUNCE 时长必须大于 0: '{s}'"));
        }
        event.curve.to.x = dur;
    } else if parts.len() > 1
        && !(matches!(kind, AlphaKind::Size | AlphaKind::SizeV) && parts.len() == 2)
    {
        if matches!(kind, AlphaKind::Spawn | AlphaKind::Destroy) {
            return Err(format!("SPAWN/DESTROY 不支持过渡曲线: '{s}'"));
        }
        if parts.len() < 4 || parts.len() > 5 {
            return Err(format!("曲线参数应为 (from,to,dur,easing[,power]): '{s}'"));
        }
        event.curve.from = parse_endpoint(kind, parts[0])?;
        event.curve.to = parse_endpoint(kind, parts[1])?;
        event.curve.duration = parse_time(parts[2], bpm)?;
        let easing = parts[3].trim().to_ascii_lowercase();
        if !EASING_NAMES.contains(&easing.as_str()) {
            return Err(format!("未知缓动函数: '{}'", parts[3]));
        }
        if parts.len() == 5 {
            let power = parse_number(parts[4])?;
            if !easing.starts_with("ease") || !(0.1..=100.0).contains(&power) {
                return Err(format!("仅 ease* 支持 0.1..=100 幂次: '{}'", parts[4]));
            }
            event.curve.power = power;
        }
        event.curve.easing = easing;
        return Ok(());
    } else {
        event.curve.to = parse_endpoint(kind, s)?;
    }

    event.curve.from = event.curve.to;
    Ok(())
}

fn parse_subtitle(args: &[&str], bpm: f64) -> Result<AlphaSubtitle, String> {
    if args.is_empty() || args.len() > 11 {
        return Err("TEXT 参数数量错误".to_owned());
    }
    let raw_text = args[0];
    if raw_text.len() < 2 || !raw_text.starts_with('"') || !raw_text.ends_with('"') {
        return Err("TEXT 字幕内容需要双引号包围".to_owned());
    }
    let mut sub = AlphaSubtitle::default();
    let inner = &raw_text[1..raw_text.len() - 1];
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(next) = chars.next() {
                match next {
                    '"' | '\\' => sub.text.push(next),
                    'n' => sub.text.push('\n'),
                    _ => {
                        sub.text.push('\\');
                        sub.text.push(next);
                    }
                }
            }
        } else {
            sub.text.push(c);
        }
    }

    let named = args[1..]
        .iter()
        .any(|s| !s.starts_with('"') && s.contains('='));
    let keys = [
        "",
        "",
        "x",
        "y",
        "size",
        "font",
        "index",
        "style",
        "transition",
        "color",
        "origin",
    ];
    for (i, &arg) in args.iter().enumerate().skip(1) {
        let mut s = arg;
        let field = if named {
            if let Some((k, v)) = s.split_once('=') {
                let kl = k.trim().to_ascii_lowercase();
                let pos = keys
                    .iter()
                    .position(|&x| x == kl)
                    .ok_or_else(|| format!("未知 TEXT 参数名: '{k}'"))?;
                if pos < 2 {
                    return Err(format!("无效 TEXT 参数名: '{k}'"));
                }
                s = v.trim();
                pos
            } else {
                1
            }
        } else {
            if s.is_empty() {
                continue;
            }
            i
        };
        match field {
            1 => sub.duration = parse_time(s, bpm)?,
            2 => sub.x = parse_number(s)?,
            3 => sub.y = parse_number(s)?,
            4 => sub.size = parse_number(s)?,
            5 => {
                let unq = if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
                    &s[1..s.len() - 1]
                } else {
                    s
                };
                sub.font = unq.to_owned();
            }
            6 => {
                let idx: i32 = s.parse().map_err(|_| format!("无效 TEXT index: '{s}'"))?;
                if idx < 0 {
                    return Err(format!("TEXT index 必须非负: '{s}'"));
                }
                sub.index = idx;
            }
            7 => sub.typewriter = s.eq_ignore_ascii_case("typewriter"),
            8 => sub.transition = parse_time(s, bpm)?,
            9 => sub.rgb = parse_hex(s, false)?,
            10 => sub.centered = s.eq_ignore_ascii_case("center"),
            _ => {}
        }
    }
    Ok(sub)
}

/// 解析完整的 `<CMD*BODY>` 内部文本（不含外层 `<` `>`），返回规范化的 `AlphaEvent` 列表。
pub fn parse_alpha_command(
    inner: &str,
    second: f64,
    bpm: f64,
    stream: i32,
    span: SourceSpan,
) -> Result<Vec<AlphaEvent>, String> {
    let Some((raw_name, raw_body)) = inner.split_once('*') else {
        return Err(format!("期望 <CMD*ARGS> 格式: '<{inner}>'"));
    };
    let name = raw_name.trim().to_ascii_uppercase();
    if name.is_empty() {
        return Err(format!("命令名为空: '<{inner}>'"));
    }
    let kind = command_kind(&name).ok_or_else(|| format!("未知的 Alpha 命令: '{name}'"))?;
    let body = raw_body.trim();

    // 1. 音符类命令：SV..=AngleV
    if kind <= AlphaKind::AngleV {
        let assignments = split_alpha_arguments(body).map_err(|e| e.to_owned())?;
        let mut events = Vec::with_capacity(assignments.len());
        let mut seen = Vec::new();
        for raw_assign in &assignments {
            let mut ev = AlphaEvent {
                kind,
                stream,
                bpm,
                name: name.clone(),
                arguments: Vec::new(),
                target: AlphaTarget::Global,
                second,
                reset: false,
                curve: AlphaCurve::default(),
                subtitle: AlphaSubtitle::default(),
                span,
            };
            let val_str = if let Some((raw_k, raw_v)) = raw_assign.split_once('=') {
                let target = AlphaTarget::from_name(raw_k)
                    .ok_or_else(|| format!("不支持的目标类型: '{raw_k}'"))?;
                let is_ring = matches!(
                    kind,
                    AlphaKind::Spawn | AlphaKind::SpawnMode | AlphaKind::Destroy | AlphaKind::Bounce
                );
                if (is_ring && (target == AlphaTarget::Slide || target >= AlphaTarget::Touch))
                    || (target == AlphaTarget::SlideStar && kind < AlphaKind::Color)
                    || (target == AlphaTarget::BlockArea
                        && matches!(kind, AlphaKind::Fake | AlphaKind::Angle | AlphaKind::AngleV))
                {
                    return Err(format!("命令 {name} 不支持目标 {raw_k}"));
                }
                if seen.contains(&target) {
                    return Err(format!("目标重复: '{raw_k}'"));
                }
                seen.push(target);
                ev.target = target;
                raw_v.trim()
            } else {
                if assignments.len() != 1 {
                    return Err(format!("多目标赋值缺少 '=': '{raw_assign}'"));
                }
                raw_assign.trim()
            };
            parse_note_value(val_str, bpm, &mut ev)?;
            events.push(ev);
        }
        return Ok(events);
    }

    // 2. 括号参数类命令：TEXT / Display / Filter / Media
    if !body.starts_with('(') || !body.ends_with(')') {
        return Err(format!("命令 {name} 的参数需要圆括号包围"));
    }
    let args = split_alpha_arguments(&body[1..body.len() - 1]).map_err(|e| e.to_owned())?;
    if args.is_empty() {
        return Err(format!("命令 {name} 缺少参数"));
    }

    let mut ev = AlphaEvent {
        kind,
        stream,
        bpm,
        name: name.clone(),
        arguments: args.iter().map(|s| (*s).to_owned()).collect(),
        target: AlphaTarget::Global,
        second,
        reset: false,
        curve: AlphaCurve::default(),
        subtitle: AlphaSubtitle::default(),
        span,
    };

    match kind {
        AlphaKind::Text => {
            ev.subtitle = parse_subtitle(&args, bpm)?;
        }
        AlphaKind::JLine
        | AlphaKind::JudgeLine
        | AlphaKind::Expand
        | AlphaKind::Outer
        | AlphaKind::Inner
        | AlphaKind::Toggle
        | AlphaKind::Combo => {
            let s = args[0];
            if args.len() >= 2 && !args[1].is_empty() {
                ev.curve.duration = parse_time(args[1], bpm)?;
            }
            match kind {
                AlphaKind::JLine => {
                    if s.eq_ignore_ascii_case("null") {
                        ev.reset = true;
                    } else {
                        ev.curve.to.x = parse_hex(s, true)? as f64;
                    }
                }
                AlphaKind::JudgeLine => {
                    if s.eq_ignore_ascii_case("default") {
                        ev.reset = true;
                    } else if s.eq_ignore_ascii_case("false") {
                        ev.curve.to.x = 0.0;
                    } else if s.eq_ignore_ascii_case("true") {
                        ev.curve.to.x = 1.0;
                    } else {
                        ev.curve.to.x = parse_number(s)?;
                    }
                }
                AlphaKind::Inner | AlphaKind::Outer => {
                    if s.eq_ignore_ascii_case("default") {
                        ev.reset = true;
                    } else {
                        let v = parse_number(s)?;
                        if !(0.0..=1.0).contains(&v) {
                            return Err(format!("亮度值应在 0..=1 之间: '{s}'"));
                        }
                        ev.curve.to.x = v;
                    }
                }
                AlphaKind::Combo => {
                    if s.eq_ignore_ascii_case("default") {
                        ev.reset = true;
                    }
                }
                AlphaKind::Expand | AlphaKind::Toggle => {
                    if kind == AlphaKind::Toggle && s.eq_ignore_ascii_case("default") {
                        ev.reset = true;
                    } else if s.eq_ignore_ascii_case("true") {
                        ev.curve.to.x = 1.0;
                    } else if s.eq_ignore_ascii_case("false") {
                        ev.curve.to.x = 0.0;
                    } else {
                        return Err(format!("期望 True/False: '{s}'"));
                    }
                    if kind == AlphaKind::Expand && args.len() > 2 {
                        let dir = args[2];
                        if dir.eq_ignore_ascii_case("ccw") || dir == "-1" {
                            ev.curve.to.x = -1.0;
                        }
                    }
                }
                _ => {}
            }
        }
        AlphaKind::Media => {
            if args.len() >= 2 && args[0].eq_ignore_ascii_case("true") {
                let raw_path = args[1];
                let unq = if raw_path.len() >= 2
                    && raw_path.starts_with('"')
                    && raw_path.ends_with('"')
                {
                    &raw_path[1..raw_path.len() - 1]
                } else {
                    raw_path
                };
                ev.arguments[1] = unq.to_owned();
                if args.len() >= 3 && name == "PVOVERLAY" {
                    ev.curve.duration = parse_time(args[2], bpm)?;
                }
            } else if args.len() >= 2 && name == "PVOVERLAY" {
                ev.curve.duration = parse_time(args[1], bpm)?;
            }
        }
        AlphaKind::Filter => {
            // 保留原始 arguments 与 bpm 交由 AlphaFilterTimeline 精确求值
        }
        _ => {}
    }

    Ok(vec![ev])
}

/// 按时间轴与音符流将 `<FAKE*...>` 开关精确结算至每个音符头与每条滑条轨。
///
/// 目标优先级：`Mine` > `Break` > `Each`（非 Break）> 音符本类 > `Global`。
pub fn apply_fake_flags(notes: &mut [Note], events: &[AlphaEvent]) {
    if !events.iter().any(|e| e.kind == AlphaKind::Fake) {
        return;
    }

    // 事件流按时间稳定排序索引
    let mut order: Vec<usize> = events
        .iter()
        .enumerate()
        .filter(|(_, e)| e.kind == AlphaKind::Fake)
        .map(|(i, _)| i)
        .collect();
    order.sort_by(|&a, &b| {
        events[a]
            .second
            .total_cmp(&events[b].second)
            .then_with(|| a.cmp(&b))
    });

    type Switches = [Option<bool>; 12];
    let mut streams: HashMap<i32, Switches> = HashMap::new();

    let enabled = |streams: &HashMap<i32, Switches>,
                   stream: i32,
                   kind: AlphaTarget,
                   is_each: bool,
                   is_break: bool,
                   is_mine: bool|
     -> bool {
        let Some(state) = streams.get(&stream) else {
            return false;
        };
        if is_mine
            && let Some(v) = state[AlphaTarget::Mine as usize]
        {
            return v;
        }
        if is_break
            && let Some(v) = state[AlphaTarget::Break as usize]
        {
            return v;
        }
        if !is_break
            && is_each
            && let Some(v) = state[AlphaTarget::Each as usize]
        {
            return v;
        }
        state[kind as usize]
            .or(state[AlphaTarget::Global as usize])
            .unwrap_or(false)
    };

    let mut next = 0usize;
    for note in notes.iter_mut() {
        while next < order.len() && events[order[next]].second <= note.time_sec + 1e-7 {
            let ev = &events[order[next]];
            next += 1;
            let sw = streams.entry(ev.stream).or_insert([None; 12]);
            sw[ev.target as usize] = Some(ev.curve.to.x != 0.0);
        }
        let head_target = match note.kind {
            NoteKind::Tap => {
                if note.is_force_star {
                    AlphaTarget::Star
                } else {
                    AlphaTarget::Tap
                }
            }
            NoteKind::Hold => AlphaTarget::Hold,
            NoteKind::Slide => AlphaTarget::Star,
            NoteKind::Touch => AlphaTarget::Touch,
            NoteKind::TouchHold => AlphaTarget::TouchHold,
            NoteKind::NoiseZone => AlphaTarget::BlockArea,
        };
        if enabled(
            &streams,
            note.stream,
            head_target,
            note.is_each,
            note.is_break,
            note.is_mine,
        ) {
            note.is_fake = true;
        }
        if note.kind == NoteKind::Slide {
            for tr in &mut note.slides {
                if enabled(
                    &streams,
                    note.stream,
                    AlphaTarget::Slide,
                    note.is_each,
                    tr.is_break,
                    tr.is_mine,
                ) {
                    tr.is_fake = true;
                }
            }
        }
    }
}
