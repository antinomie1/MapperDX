//! 制谱常用文本变换（镜像、旋转、拍子整理、去 Alpha 特效、光标与时间双向定位）。

use crate::geometry::wrap_lane;
use crate::model::Chart;

/// 盘面镜像轴。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MirrorAxis {
    /// 左右镜像（1<->8, 2<->7, 3<->6, 4<->5；p<->q, s<->z, `<`<->`>`）
    Horizontal,
    /// 上下镜像（1<->4, 2<->3, 5<->8, 6<->7；p<->q, s<->z）
    Vertical,
    /// 中心对称 180° 旋转（1<->5, 2<->6, 3<->7, 4<->8）
    Rotate180,
}

fn map_button_lane(lane: u8, axis: MirrorAxis) -> u8 {
    match axis {
        MirrorAxis::Horizontal => 9 - lane,
        MirrorAxis::Vertical => match lane {
            1 => 4,
            2 => 3,
            3 => 2,
            4 => 1,
            5 => 8,
            6 => 7,
            7 => 6,
            8 => 5,
            _ => lane,
        },
        MirrorAxis::Rotate180 => wrap_lane(lane as i32 + 4),
    }
}

fn map_de_lane(lane: u8, axis: MirrorAxis) -> u8 {
    match axis {
        MirrorAxis::Horizontal => match lane {
            1 => 1,
            5 => 5,
            _ => 10 - lane,
        },
        MirrorAxis::Vertical => match lane {
            3 => 3,
            7 => 7,
            1 => 5,
            5 => 1,
            2 => 4,
            4 => 2,
            6 => 8,
            8 => 6,
            _ => lane,
        },
        MirrorAxis::Rotate180 => wrap_lane(lane as i32 + 4),
    }
}

/// 对选定或全段 Simai 文本执行盘面镜像变换（自动跳过括号内时长/BPM/尖括号命令/注释）。
pub fn mirror_chart_text(input: &str, axis: MirrorAxis) -> String {
    let flip_handedness = matches!(axis, MirrorAxis::Horizontal | MirrorAxis::Vertical);
    transform_lanes(
        input,
        |lane, is_de| {
            if is_de {
                map_de_lane(lane, axis)
            } else {
                map_button_lane(lane, axis)
            }
        },
        flip_handedness,
    )
}

/// 将 Simai 文本顺时针旋转 `steps` 个键位（负数为逆时针）。
pub fn rotate_chart_text(input: &str, steps: i32) -> String {
    transform_lanes(input, |lane, _| wrap_lane(lane as i32 + steps), false)
}

fn transform_lanes(
    input: &str,
    map_lane: impl Fn(u8, bool) -> u8,
    flip_handedness: bool,
) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    let mut paren = 0usize;
    let mut brace = 0usize;
    let mut bracket = 0usize;
    let mut angle = 0usize;

    while i < chars.len() {
        let c = chars[i];
        // 行注释原样保留
        if c == '|' && i + 1 < chars.len() && chars[i + 1] == '|' {
            while i < chars.len() && chars[i] != '\n' {
                out.push(chars[i]);
                i += 1;
            }
            continue;
        }
        if c == '(' {
            paren += 1;
            out.push(c);
            i += 1;
            continue;
        } else if c == ')' {
            paren = paren.saturating_sub(1);
            out.push(c);
            i += 1;
            continue;
        } else if c == '{' {
            brace += 1;
            out.push(c);
            i += 1;
            continue;
        } else if c == '}' {
            brace = brace.saturating_sub(1);
            out.push(c);
            i += 1;
            continue;
        } else if c == '[' {
            bracket += 1;
            out.push(c);
            i += 1;
            continue;
        } else if c == ']' {
            bracket = bracket.saturating_sub(1);
            out.push(c);
            i += 1;
            continue;
        } else if c == '<' && (i + 1 < chars.len() && chars[i + 1].is_ascii_alphabetic()) {
            angle += 1;
            out.push(c);
            i += 1;
            continue;
        } else if c == '>' && angle > 0 {
            angle -= 1;
            out.push(c);
            i += 1;
            continue;
        }

        if paren == 0 && brace == 0 && bracket == 0 && angle == 0 {
            if matches!(c, 'D' | 'E')
                && i + 1 < chars.len()
                && ('1'..='8').contains(&chars[i + 1])
            {
                let lane = (chars[i + 1] as u8) - b'0';
                let mapped = map_lane(lane, true);
                out.push(c);
                out.push((b'0' + mapped) as char);
                i += 2;
                continue;
            }
            if ('1'..='8').contains(&c) {
                let lane = (c as u8) - b'0';
                let mapped = map_lane(lane, false);
                out.push((b'0' + mapped) as char);
                i += 1;
                continue;
            }
            if flip_handedness {
                let swapped = match c {
                    'p' => 'q',
                    'q' => 'p',
                    's' => 'z',
                    'z' => 's',
                    '<' => '>',
                    '>' => '<',
                    other => other,
                };
                out.push(swapped);
                i += 1;
                continue;
            }
        }

        out.push(c);
        i += 1;
    }
    out
}

/// 去除 Alpha 专属命令、块注释与独立音符流，导出纯净标准 Simai 文本。
pub fn strip_alpha_syntax(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        // 块注释 `|* ... *|`
        if bytes[i] == b'|' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            if let Some(rel) = input[i + 2..].find("*|") {
                i += 2 + rel + 2;
                continue;
            }
            break;
        }
        // 跨行独立音符流 `@* ... *@`
        if bytes[i] == b'@' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            if let Some(rel) = input[i + 2..].find("*@") {
                i += 2 + rel + 2;
                continue;
            }
            break;
        }
        // 单行独立音符流 `@{...}`
        if bytes[i] == b'@' && i + 1 < bytes.len() && bytes[i + 1] == b'{' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // 尖括号命令：保留标准 `<HS*num>`，移除其余 Alpha 命令
        if bytes[i] == b'<'
            && i + 1 < bytes.len()
            && bytes[i + 1].is_ascii_alphabetic()
            && let Some(rel_end) = input[i + 1..].find('>')
        {
            let inner = &input[i + 1..i + 1 + rel_end];
            if let Some((cmd, val)) = inner.split_once('*')
                && cmd.trim().eq_ignore_ascii_case("HS")
                && !val.contains('=')
            {
                out.push_str(&input[i..=i + 1 + rel_end]);
            }
            i += 1 + rel_end + 1;
            continue;
        }
        // 皮肤覆盖 `~[...]`
        if bytes[i] == b'~'
            && i + 1 < bytes.len()
            && bytes[i + 1] == b'['
            && let Some(rel) = input[i + 2..].find(']')
        {
            i += 2 + rel + 1;
            continue;
        }

        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// 按小节自动规整排版 Simai 文本（每满 1 小节自动换行，方便阅读与对齐）。
pub fn format_chart_beats(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 64);
    let mut divisor = 4usize;
    let mut commas_in_bar = 0usize;
    let bytes = input.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        let ch = input[i..].chars().next().unwrap();
        if ch == '\r' || ch == '\n' {
            i += ch.len_utf8();
            continue;
        }
        if ch == '{'
            && let Some(rel) = input[i + 1..].find('}')
        {
            if let Ok(d) = input[i + 1..i + 1 + rel].trim().parse::<usize>()
                && d > 0
            {
                divisor = d;
            }
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(&input[i..=i + 1 + rel]);
            commas_in_bar = 0;
            i += 1 + rel + 1;
            continue;
        }
        out.push(ch);
        if ch == ',' {
            commas_in_bar += 1;
            if commas_in_bar >= divisor {
                out.push('\n');
                commas_in_bar = 0;
            }
        }
        i += ch.len_utf8();
    }
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// 根据编辑器字节偏移定位对应谱面时间（秒）。
pub fn cursor_to_time(chart: &Chart, byte_offset: usize) -> f64 {
    let mut best_time = chart.first_offset_sec;
    for tp in &chart.timing_points {
        if tp.span.byte_start <= byte_offset {
            best_time = tp.time_sec;
        } else {
            break;
        }
    }
    best_time
}

/// 根据谱面时间（秒）反向查找最近的源码位置（字节偏移、1-based 行号）。
pub fn time_to_cursor(chart: &Chart, time_sec: f64) -> Option<(usize, usize)> {
    if chart.timing_points.is_empty() {
        return None;
    }
    let idx = match chart.timing_points.binary_search_by(|tp| {
        tp.time_sec
            .partial_cmp(&time_sec)
            .unwrap_or(std::cmp::Ordering::Equal)
    }) {
        Ok(i) => i,
        Err(i) => i.saturating_sub(1),
    };
    let tp = &chart.timing_points[idx];
    Some((tp.span.byte_start, tp.span.line))
}

/// 收集每个含音符时刻在编辑器中的 0-based 范围：`[time_sec, start_line, start_col, end_line, end_col]`。
///
/// 供播放跟随高亮与自动滚动复用（单次 O(N) 扫描，桌面与 Web 共享单一真源）。
pub fn collect_follow_spans(text: &str, chart: &Chart) -> Vec<[f64; 5]> {
    let mut out = Vec::with_capacity(chart.timing_points.len());
    let len = text.len();
    let mut byte_cursor = 0usize;
    let mut line = 0usize;
    let mut col = 0usize;

    let advance = |target: usize, byte_cursor: &mut usize, line: &mut usize, col: &mut usize| {
        if target <= *byte_cursor {
            return;
        }
        let end = target.min(len);
        for ch in text[*byte_cursor..end].chars() {
            if ch == '\n' {
                *line += 1;
                *col = 0;
            } else {
                *col += 1;
            }
        }
        *byte_cursor = end;
    };

    for tp in &chart.timing_points {
        if tp.note_indices.is_empty() || tp.span.byte_end <= tp.span.byte_start {
            continue;
        }
        let mut s = tp.span.byte_start.min(len);
        let mut e = tp.span.byte_end.min(len);
        while s < len && !text.is_char_boundary(s) {
            s += 1;
        }
        while e > s && !text.is_char_boundary(e) {
            e -= 1;
        }
        if e <= s {
            continue;
        }
        // 回退时重置游标（通常按字节递增，不会触发）
        if s < byte_cursor {
            byte_cursor = 0;
            line = 0;
            col = 0;
        }
        advance(s, &mut byte_cursor, &mut line, &mut col);
        let (sl, sc) = (line, col);
        advance(e, &mut byte_cursor, &mut line, &mut col);
        let (el, ec) = (line, col);
        out.push([tp.time_sec, sl as f64, sc as f64, el as f64, ec as f64]);
    }
    out
}

/// 书签条目（从 `|| #名称` 或 `|| @名称` 注释行提取）。
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChartBookmark {
    pub title: String,
    pub line: u32,
    pub time_sec: f64,
}

/// 将全角数字、字母与常见标点归一化为标准 ASCII 半角（防止中文输入法导致语法报错）。
pub fn normalize_fullwidth(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        let mapped = match ch {
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(ch as u32 - 0xFEE0).unwrap_or(ch),
            '\u{3000}' => ' ',
            '、' => ',',
            '。' => '.',
            '【' | '「' => '[',
            '】' | '」' => ']',
            '—' | '–' => '-',
            other => other,
        };
        out.push(mapped);
    }
    out
}

/// 将谱面（或选区）中的第一个外键定位并整体旋转，使其落在 1 号键位置（重置摆键到 1 号）。
pub fn reset_to_lane_one(input: &str) -> String {
    let mut paren = 0usize;
    let mut brace = 0usize;
    let mut bracket = 0usize;
    let mut angle = 0usize;
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    let mut first_lane: Option<u8> = None;

    while i < chars.len() {
        let c = chars[i];
        if c == '|' && i + 1 < chars.len() && chars[i + 1] == '|' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        match c {
            '(' => paren += 1,
            ')' => paren = paren.saturating_sub(1),
            '{' => brace += 1,
            '}' => brace = brace.saturating_sub(1),
            '[' => bracket += 1,
            ']' => bracket = bracket.saturating_sub(1),
            '<' if i + 1 < chars.len() && chars[i + 1].is_ascii_alphabetic() => angle += 1,
            '>' if angle > 0 => angle -= 1,
            _ if paren == 0 && brace == 0 && bracket == 0 && angle == 0 => {
                if matches!(c, 'A' | 'B' | 'C' | 'D' | 'E') {
                    if i + 1 < chars.len() && ('1'..='8').contains(&chars[i + 1]) {
                        i += 2;
                        continue;
                    }
                } else if ('1'..='8').contains(&c) {
                    first_lane = Some((c as u8) - b'0');
                    break;
                }
            }
            _ => {}
        }
        i += 1;
    }

    match first_lane {
        Some(lane) if lane != 1 => rotate_chart_text(input, 1 - lane as i32),
        _ => input.to_owned(),
    }
}

/// 一键谱面整理：全角转半角 + 保留注释与 BPM 标记的按小节规整排版。
pub fn normalize_chart_text(input: &str) -> String {
    let ascii = normalize_fullwidth(input);
    let mut out = String::with_capacity(ascii.len() + 64);
    let mut divisor = 4usize;
    let mut commas_in_bar = 0usize;

    for raw_line in ascii.split('\n') {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with("||") {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(trimmed);
            out.push('\n');
            commas_in_bar = 0;
            continue;
        }
        let bytes = trimmed.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'|' && i + 1 < bytes.len() && bytes[i + 1] == b'|' {
                out.push_str(&trimmed[i..]);
                out.push('\n');
                commas_in_bar = 0;
                break;
            }
            let ch = trimmed[i..].chars().next().unwrap();
            if ch == '{'
                && let Some(rel) = trimmed[i + 1..].find('}')
            {
                if let Ok(d) = trimmed[i + 1..i + 1 + rel].trim().parse::<usize>()
                    && d > 0
                {
                    divisor = d;
                }
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str(&trimmed[i..=i + 1 + rel]);
                commas_in_bar = 0;
                i += 1 + rel + 1;
                continue;
            }
            if ch == '('
                && let Some(rel) = trimmed[i + 1..].find(')')
            {
                if !out.is_empty() && !out.ends_with('\n') && commas_in_bar == 0 {
                    out.push('\n');
                }
                out.push_str(&trimmed[i..=i + 1 + rel]);
                i += 1 + rel + 1;
                continue;
            }
            out.push(ch);
            if ch == ',' {
                commas_in_bar += 1;
                if commas_in_bar >= divisor {
                    out.push('\n');
                    commas_in_bar = 0;
                }
            }
            i += ch.len_utf8();
        }
    }
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// 为缺省时值的长条（`1h` / `Ch`）或滑星（`1-5` 等）按当前分拍 `{n}` 自动补全 `[n:1]`。
pub fn auto_complete_durations(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 32);
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    let mut div = 4usize;

    while i < chars.len() {
        let c = chars[i];
        if c == '|' && i + 1 < chars.len() && chars[i + 1] == '|' {
            while i < chars.len() && chars[i] != '\n' {
                out.push(chars[i]);
                i += 1;
            }
            continue;
        }
        if c == '{' {
            let start = i;
            let mut j = i + 1;
            while j < chars.len() && chars[j] != '}' {
                j += 1;
            }
            if j < chars.len() {
                let inner: String = chars[start + 1..j].iter().collect();
                if let Ok(d) = inner.trim().parse::<usize>()
                    && d > 0
                {
                    div = d;
                }
                for ch in &chars[start..=j] {
                    out.push(*ch);
                }
                i = j + 1;
                continue;
            }
        }
        out.push(c);
        // 识别 Hold (`1h`, `Ch`, `C1h`) 后紧跟分隔符但未带 `[`
        if c == 'h' {
            let next = chars.get(i + 1).copied();
            if matches!(next, None | Some(',' | '/' | '\n' | '\r' | ' ')) {
                out.push_str(&format!("[{div}:1]"));
            }
        }
        i += 1;
    }
    out
}

/// 从谱面文本提取书签（支持 `|| #书签名` 或 `|| @书签名`）。
pub fn extract_bookmarks(input: &str, chart: &Chart) -> Vec<ChartBookmark> {
    let mut out = Vec::new();
    let mut byte_off = 0usize;
    for (idx, line) in input.split('\n').enumerate() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("||") {
            let body = rest.trim();
            if let Some(title) = body
                .strip_prefix('#')
                .or_else(|| body.strip_prefix('@'))
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                out.push(ChartBookmark {
                    title: title.to_owned(),
                    line: (idx + 1) as u32,
                    time_sec: cursor_to_time(chart, byte_off),
                });
            }
        }
        byte_off += line.len() + 1;
    }
    out
}

/// 计算选区文本包含的逗号步数与折算四分拍数（用于状态栏实时显示选区拍数）。
pub fn selection_beat_summary(text: &str, fallback_divisor: f64) -> (usize, f64) {
    let mut div = if fallback_divisor > 0.0 {
        fallback_divisor
    } else {
        4.0
    };
    let mut commas = 0usize;
    let mut beats = 0.0_f64;
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'|' && i + 1 < bytes.len() && bytes[i + 1] == b'|' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if bytes[i] == b'{'
            && let Some(rel) = text[i + 1..].find('}')
        {
            if let Ok(d) = text[i + 1..i + 1 + rel].trim().parse::<f64>()
                && d > 0.0
            {
                div = d;
            }
            i += 1 + rel + 1;
            continue;
        }
        if bytes[i] == b',' {
            commas += 1;
            beats += 4.0 / div;
        }
        i += 1;
    }
    (commas, beats)
}
