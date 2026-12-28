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
