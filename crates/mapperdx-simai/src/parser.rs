//! 完整标准 Simai 与可开关 Alpha 扩展语法解析器。
//!
//! 特性：
//! - 默认仅启用标准 Simai（`ParseOptions::enable_alpha = false`）
//! - 开启 `enable_alpha = true` 后，完整支持 MajdataViewAlpha 的 `<CMD*ARGS>` 命令、
//!   噪域 `X...`、D 区外键 `1d..8d`、螺旋滑星 `<<`/`>>`、SlideCode、独立音符流 `@{}`/`@*..*@`、
//!   块注释 `|* .. *|`、拍号 `@4/4`、皮肤覆盖 `~[img]` 与地雷 `m`
//! - 保留精确字节偏移与 1-based 行列号，供编辑器诊断与时间同步使用

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::geometry::{PadId, wrap_lane};
use crate::model::*;

/// 解析配置项。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ParseOptions {
    /// 是否开启 Alpha 扩展语法（默认关闭）
    pub enable_alpha: bool,
    /// 首拍偏移秒数（对应 maidata `&first`）
    pub first_offset_sec: f64,
    /// 初始默认 BPM（若谱面开头未指定 `(bpm)` 时生效）
    pub default_bpm: f64,
}

impl Default for ParseOptions {
    fn default() -> Self {
        Self {
            enable_alpha: false,
            first_offset_sec: 0.0,
            default_bpm: 120.0,
        }
    }
}

/// 解析输出：谱面模型 + 所有诊断。
#[derive(Debug, Clone)]
pub struct ParseOutput {
    pub chart: Chart,
    pub diagnostics: Vec<Diagnostic>,
}

/// 字节偏移 -> (line, col) 快速查询索引。
struct LineIndex {
    line_starts: Vec<usize>,
}

impl LineIndex {
    fn new(src: &str) -> Self {
        let mut line_starts = vec![0];
        for (i, b) in src.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push(i + 1);
            }
        }
        Self { line_starts }
    }

    fn span(&self, src: &str, byte_start: usize, byte_end: usize) -> SourceSpan {
        let start = byte_start.min(src.len());
        let end = byte_end.clamp(start, src.len());
        let line_idx = match self.line_starts.binary_search(&start) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        };
        let line_start = self.line_starts[line_idx];
        let col = src[line_start..start].chars().count() + 1;
        SourceSpan {
            byte_start: start,
            byte_end: end,
            line: line_idx + 1,
            col,
        }
    }
}

/// 解析时的 Alpha 活动状态机。
#[derive(Debug, Clone)]
struct AlphaRuntimeState {
    global_sv: f64,
    target_sv: HashMap<String, f64>,
    target_hs: HashMap<String, f64>,
    spawn_radius: Option<f64>,
    destroy_radius: Option<f64>,
    bounce_sec: Option<f64>,
    fake_global: bool,
    color_global: Option<[f32; 4]>,
    target_color: HashMap<String, [f32; 4]>,
    scale_global: [f32; 2],
    alpha_global: f32,
    angle_global: f32,
}

impl Default for AlphaRuntimeState {
    fn default() -> Self {
        Self {
            global_sv: 1.0,
            target_sv: HashMap::new(),
            target_hs: HashMap::new(),
            spawn_radius: None,
            destroy_radius: None,
            bounce_sec: None,
            fake_global: false,
            color_global: None,
            target_color: HashMap::new(),
            scale_global: [1.0, 1.0],
            alpha_global: 1.0,
            angle_global: 0.0,
        }
    }
}

impl AlphaRuntimeState {
    fn visual_for(&self, target_key: &str) -> AlphaNoteVisual {
        let sv = self
            .target_sv
            .get(target_key)
            .copied()
            .unwrap_or(self.global_sv);
        let color = if target_key == "blockarea" {
            self.target_color.get("blockarea").copied()
        } else {
            self.target_color
                .get(target_key)
                .copied()
                .or(self.color_global)
        };
        AlphaNoteVisual {
            sv,
            spawn_radius: self.spawn_radius,
            destroy_radius: self.destroy_radius,
            bounce_sec: self.bounce_sec,
            color,
            scale: self.scale_global,
            alpha: self.alpha_global,
            angle_deg: self.angle_global,
        }
    }

    fn hs_for(&self, base_hs: f64, target_key: &str) -> f64 {
        self.target_hs
            .get(target_key)
            .copied()
            .unwrap_or(base_hs)
    }
}

/// 入口：解析一段 Simai 谱面正文。
pub fn parse_chart(source: &str, options: ParseOptions) -> ParseOutput {
    let line_idx = LineIndex::new(source);
    let mut ctx = ParserContext {
        src: source,
        line_idx: &line_idx,
        options,
        chart: Chart {
            first_offset_sec: options.first_offset_sec,
            alpha_enabled: options.enable_alpha,
            ..Default::default()
        },
        diagnostics: Vec::new(),
        alpha: AlphaRuntimeState::default(),
    };

    ctx.parse_stream(0, source.len(), options.first_offset_sec, options.default_bpm, 4.0, 1.0, false);

    // 按时间稳定排序并重编音符 ID，保证独立音符流合并后的时间单调性
    ctx.chart.notes.sort_by(|a, b| {
        a.time_sec
            .partial_cmp(&b.time_sec)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.span.byte_start.cmp(&b.span.byte_start))
    });
    for (idx, n) in ctx.chart.notes.iter_mut().enumerate() {
        n.id = idx;
    }

    ctx.chart.timing_points.sort_by(|a, b| {
        a.time_sec
            .partial_cmp(&b.time_sec)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.span.byte_start.cmp(&b.span.byte_start))
    });
    for (idx, tp) in ctx.chart.timing_points.iter_mut().enumerate() {
        tp.index = idx;
    }
    // 重建 timing_point -> note_indices 映射
    for tp in &mut ctx.chart.timing_points {
        tp.note_indices.clear();
    }
    for (ni, note) in ctx.chart.notes.iter().enumerate() {
        if let Ok(ti) = ctx.chart.timing_points.binary_search_by(|tp| {
            tp.time_sec
                .partial_cmp(&note.time_sec)
                .unwrap_or(std::cmp::Ordering::Equal)
        }) {
            ctx.chart.timing_points[ti].note_indices.push(ni);
        }
    }

    // 计算总时长
    let max_note_end = ctx
        .chart
        .notes
        .iter()
        .map(Note::end_time_sec)
        .fold(0.0_f64, f64::max);
    let max_tp = ctx
        .chart
        .timing_points
        .last()
        .map(|tp| tp.time_sec)
        .unwrap_or(0.0);
    ctx.chart.duration_sec = ctx.chart.duration_sec.max(max_note_end).max(max_tp);

    ParseOutput {
        chart: ctx.chart,
        diagnostics: ctx.diagnostics,
    }
}

struct ParserContext<'a> {
    src: &'a str,
    line_idx: &'a LineIndex,
    options: ParseOptions,
    chart: Chart,
    diagnostics: Vec<Diagnostic>,
    alpha: AlphaRuntimeState,
}

impl<'a> ParserContext<'a> {
    fn diag(&mut self, severity: DiagnosticSeverity, start: usize, end: usize, time_sec: Option<f64>, msg: impl Into<String>) {
        self.diagnostics.push(Diagnostic {
            severity,
            span: self.line_idx.span(self.src, start, end),
            message: msg.into(),
            time_sec: time_sec.map(|t| (t * 1000.0).round() as i64),
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn parse_stream(
        &mut self,
        range_start: usize,
        range_end: usize,
        start_time: f64,
        init_bpm: f64,
        init_divisor: f64,
        init_hs: f64,
        is_substream: bool,
    ) {
        let bytes = self.src.as_bytes();
        let mut i = range_start;
        let mut time = start_time;
        let mut bpm = init_bpm;
        let mut divisor = init_divisor;
        let mut custom_step_sec: Option<f64> = None;
        let mut hs = init_hs;

        let mut slot_tokens: Vec<(usize, usize)> = Vec::new();
        let mut slot_start: Option<usize> = None;

        while i < range_end {
            let b = bytes[i];

            // 跳过空白
            if b.is_ascii_whitespace() {
                i += 1;
                continue;
            }

            // 行注释 `||`
            if b == b'|' && i + 1 < range_end && bytes[i + 1] == b'|' {
                i += 2;
                while i < range_end && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }

            // Alpha 块注释 `|* ... *|`
            if b == b'|' && i + 1 < range_end && bytes[i + 1] == b'*' {
                let comment_start = i;
                i += 2;
                let mut closed = false;
                while i + 1 < range_end {
                    if bytes[i] == b'*' && bytes[i + 1] == b'|' {
                        i += 2;
                        closed = true;
                        break;
                    }
                    i += 1;
                }
                if !self.options.enable_alpha {
                    self.diag(
                        DiagnosticSeverity::Warning,
                        comment_start,
                        i,
                        Some(time),
                        "检测到 Alpha 块注释 |* ... *|，当前未开启 Alpha 语法模式",
                    );
                } else if !closed {
                    self.diag(
                        DiagnosticSeverity::Error,
                        comment_start,
                        range_end,
                        Some(time),
                        "Alpha 块注释 |* 未闭合",
                    );
                }
                continue;
            }

            // BPM 设置 `(120)`
            if b == b'(' {
                let tok_start = i;
                if let Some(close) = find_byte(bytes, i + 1, range_end, b')') {
                    let inner = self.src[i + 1..close].trim();
                    match inner.parse::<f64>() {
                        Ok(val) if val > 0.0 && val.is_finite() => {
                            bpm = val;
                            self.chart.bpm_changes.push(BpmChange {
                                time_sec: time,
                                bpm,
                                span: self.line_idx.span(self.src, tok_start, close + 1),
                            });
                        }
                        _ => {
                            self.diag(
                                DiagnosticSeverity::Error,
                                tok_start,
                                close + 1,
                                Some(time),
                                format!("无效的 BPM 数值: ({inner})"),
                            );
                        }
                    }
                    i = close + 1;
                    continue;
                } else {
                    self.diag(
                        DiagnosticSeverity::Error,
                        tok_start,
                        range_end,
                        Some(time),
                        "未闭合的 BPM 括号 '('",
                    );
                    break;
                }
            }

            // 拍子/分拍 `{8}` 或绝对步长 `{#0.5}`
            if b == b'{' {
                let tok_start = i;
                if let Some(close) = find_byte(bytes, i + 1, range_end, b'}') {
                    let inner = self.src[i + 1..close].trim();
                    if let Some(sec_str) = inner.strip_prefix('#') {
                        match sec_str.trim().parse::<f64>() {
                            Ok(sec) if sec >= 0.0 && sec.is_finite() => {
                                custom_step_sec = Some(sec);
                            }
                            _ => {
                                self.diag(
                                    DiagnosticSeverity::Error,
                                    tok_start,
                                    close + 1,
                                    Some(time),
                                    format!("无效的绝对步长: {{{inner}}}"),
                                );
                            }
                        }
                    } else {
                        match inner.parse::<f64>() {
                            Ok(val) if val > 0.0 && val.is_finite() => {
                                divisor = val;
                                custom_step_sec = None;
                            }
                            _ => {
                                self.diag(
                                    DiagnosticSeverity::Error,
                                    tok_start,
                                    close + 1,
                                    Some(time),
                                    format!("无效的节拍分母: {{{inner}}}"),
                                );
                            }
                        }
                    }
                    i = close + 1;
                    continue;
                } else {
                    self.diag(
                        DiagnosticSeverity::Error,
                        tok_start,
                        range_end,
                        Some(time),
                        "未闭合的节拍花括号 '{'",
                    );
                    break;
                }
            }

            // `<HS*rate>` 或 Alpha `<CMD*ARGS>`（首字符为字母，与 `<` / `<<` 滑星操作符区分）
            if b == b'<' && i + 1 < range_end && bytes[i + 1].is_ascii_alphabetic() {
                let tok_start = i;
                if let Some(close) = find_angle_close(self.src, i + 1, range_end) {
                    let inner = self.src[i + 1..close].trim();
                    self.handle_angle_command(inner, tok_start, close + 1, time, bpm, &mut hs);
                    i = close + 1;
                    continue;
                } else {
                    self.diag(
                        DiagnosticSeverity::Error,
                        tok_start,
                        range_end,
                        Some(time),
                        "未闭合的尖括号命令 '<'",
                    );
                    break;
                }
            }

            // Alpha `@` 标记：独立音符流 `@{...}` / `@* ... *@`、拍号 `@4/4`、分段色 `@RRGGBB` / `@NULL`
            if b == b'@' && !is_substream {
                let mark_start = i;
                if i + 1 < range_end && bytes[i + 1] == b'*' {
                    // 跨行独立音符流 `@* ... *@`
                    let body_start = i + 2;
                    if let Some(end_pos) = find_subslice(bytes, body_start, range_end, b"*@") {
                        if self.options.enable_alpha {
                            self.parse_stream(body_start, end_pos, time, bpm, divisor, hs, true);
                        } else {
                            self.diag(
                                DiagnosticSeverity::Warning,
                                mark_start,
                                end_pos + 2,
                                Some(time),
                                "检测到 Alpha 独立音符流 @* ... *@，请在设置中开启 Alpha 语法",
                            );
                        }
                        i = end_pos + 2;
                        continue;
                    } else {
                        self.diag(
                            DiagnosticSeverity::Error,
                            mark_start,
                            range_end,
                            Some(time),
                            "Alpha 独立音符流 @* 缺少结束标记 *@ ",
                        );
                        break;
                    }
                } else if i + 1 < range_end && bytes[i + 1] == b'{' {
                    // 单行独立音符流 `@{div}...` 至行尾
                    let line_end = find_byte(bytes, i + 1, range_end, b'\n').unwrap_or(range_end);
                    if self.options.enable_alpha {
                        self.parse_stream(i + 1, line_end, time, bpm, divisor, hs, true);
                    } else {
                        self.diag(
                            DiagnosticSeverity::Warning,
                            mark_start,
                            line_end,
                            Some(time),
                            "检测到 Alpha 单行独立音符流 @{...}，请在设置中开启 Alpha 语法",
                        );
                    }
                    i = line_end;
                    continue;
                } else {
                    // `@4/4` 或 `@RRGGBB` / `@NULL` / `@start` / `@end`
                    let mut end = i + 1;
                    while end < range_end && !bytes[end].is_ascii_whitespace() && bytes[end] != b',' {
                        end += 1;
                    }
                    let token = &self.src[i + 1..end];
                    if let Some((n_str, d_str)) = token.split_once('/')
                        && let (Ok(num), Ok(den)) = (n_str.parse::<u32>(), d_str.parse::<u32>())
                        && num > 0
                        && den > 0
                    {
                        if self.options.enable_alpha {
                            self.chart.time_signatures.push(TimeSignatureMark {
                                time_ms: (time * 1000.0).round() as i64,
                                numerator: num,
                                denominator: den,
                                span: self.line_idx.span(self.src, mark_start, end),
                            });
                        }
                        i = end;
                        continue;
                    }
                    // `@RRGGBB`、`@NULL`、`@start`、`@end` 等编辑器标记合法跳过
                    if token.eq_ignore_ascii_case("NULL")
                        || token.eq_ignore_ascii_case("start")
                        || token.eq_ignore_ascii_case("end")
                        || (token.len() == 6 && token.bytes().all(|c| c.is_ascii_hexdigit()))
                    {
                        i = end;
                        continue;
                    }
                }
            }

            // 谱面结束符 `E`（注意区别于 `E1`..`E8` 触控音符）
            if b == b'E' && (i + 1 >= range_end || !bytes[i + 1].is_ascii_digit()) {
                self.flush_slot(&mut slot_tokens, slot_start.take(), time, bpm, divisor, hs);
                self.chart.duration_sec = self.chart.duration_sec.max(time);
                break;
            }

            // 逗号 `,`：结算当前时间槽并推进一步
            if b == b',' {
                let s_start = slot_start.take().unwrap_or(i);
                self.flush_slot(&mut slot_tokens, Some(s_start), time, bpm, divisor, hs);
                let step = custom_step_sec.unwrap_or_else(|| 240.0 / (bpm * divisor));
                time += step;
                i += 1;
                continue;
            }

            // 读取当前音符单元（直到 `,`、`{`、`(`、`<`、空白、注释等分隔符）
            let tok_start = i;
            if slot_start.is_none() {
                slot_start = Some(tok_start);
            }
            let mut bracket_depth = 0usize;
            while i < range_end {
                let c = bytes[i];
                if c == b'[' {
                    bracket_depth += 1;
                } else if c == b']' {
                    bracket_depth = bracket_depth.saturating_sub(1);
                } else if bracket_depth == 0
                    && (c == b','
                        || c == b'('
                        || c == b'{'
                        || (c == b'<' && i + 1 < range_end && bytes[i + 1].is_ascii_alphabetic())
                        || c.is_ascii_whitespace()
                        || (c == b'|' && i + 1 < range_end && (bytes[i + 1] == b'|' || bytes[i + 1] == b'*')))
                {
                    break;
                }
                i += 1;
            }
            if i > tok_start {
                slot_tokens.push((tok_start, i));
            } else {
                // 防止意外字符导致死循环
                i += 1;
            }
        }

        // 文件末尾未写 `,` 时的残余音符
        if !slot_tokens.is_empty() {
            self.flush_slot(&mut slot_tokens, slot_start, time, bpm, divisor, hs);
        }
    }

    fn flush_slot(
        &mut self,
        tokens: &mut Vec<(usize, usize)>,
        slot_start: Option<usize>,
        time: f64,
        bpm: f64,
        divisor: f64,
        hs: f64,
    ) {
        if tokens.is_empty() {
            return;
        }
        let s_start = slot_start.unwrap_or(tokens[0].0);
        let s_end = tokens.last().map(|t| t.1).unwrap_or(s_start);

        let group_idx = self.chart.timing_points.len();
        let mut group_notes: Vec<Note> = Vec::new();

        // 将同一槽位内的 token 拼接并按 `/`（Each）和 `` ` ``（Fake Each）切分
        for &(tok_s, tok_e) in tokens.iter() {
            let chunk = &self.src[tok_s..tok_e];
            self.parse_slot_chunk(chunk, tok_s, time, bpm, hs, group_idx, &mut group_notes);
        }
        tokens.clear();

        // 如果同一槽位包含 >=2 个非噪域、非纯伪双押音符，标记 is_each
        let countable = group_notes
            .iter()
            .filter(|n| n.kind != NoteKind::NoiseZone && !n.is_fake_each)
            .count();
        if countable >= 2 {
            for n in &mut group_notes {
                if n.kind != NoteKind::NoiseZone && !n.is_fake_each {
                    n.is_each = true;
                }
            }
        }

        let mut note_indices = Vec::with_capacity(group_notes.len());
        for mut note in group_notes {
            note.id = self.chart.notes.len();
            note_indices.push(note.id);
            self.chart.notes.push(note);
        }

        self.chart.timing_points.push(TimingPoint {
            index: group_idx,
            time_sec: time,
            bpm,
            divisor,
            hs,
            span: self.line_idx.span(self.src, s_start, s_end),
            note_indices,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn parse_slot_chunk(
        &mut self,
        chunk: &str,
        base_offset: usize,
        time: f64,
        bpm: f64,
        hs: f64,
        group_idx: usize,
        out: &mut Vec<Note>,
    ) {
        // 先按 `/` 切分（不破坏 `[...]` 内内容），再按 `` ` `` 切分伪双押
        for (slash_part, slash_off) in split_top_level(chunk, b'/') {
            if slash_part.is_empty() {
                continue;
            }
            let fake_parts: Vec<(&str, usize)> = split_top_level(slash_part, b'`');
            let is_fake_each = fake_parts.len() > 1;
            for (part, rel_off) in fake_parts {
                let trimmed = part.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let abs_start = base_offset + slash_off + rel_off;
                let abs_end = abs_start + trimmed.len();
                self.parse_note_expr(
                    trimmed,
                    abs_start,
                    abs_end,
                    time,
                    bpm,
                    hs,
                    group_idx,
                    is_fake_each,
                    out,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn parse_note_expr(
        &mut self,
        expr: &str,
        abs_start: usize,
        abs_end: usize,
        time: f64,
        bpm: f64,
        hs: f64,
        group_idx: usize,
        is_fake_each: bool,
        out: &mut Vec<Note>,
    ) {
        // 检查简化双押写法：例如 `15`、`26`（恰好两个 1..=8 数字，无修饰符）
        if expr.len() == 2
            && expr.bytes().all(|b| (b'1'..=b'8').contains(&b))
        {
            let b1 = expr.as_bytes()[0] - b'0';
            let b2 = expr.as_bytes()[1] - b'0';
            if b1 != b2 {
                for (k, lane) in [b1, b2].into_iter().enumerate() {
                    let s = abs_start + k;
                    out.push(self.make_tap(lane, s, s + 1, time, hs, group_idx, is_fake_each, false, &expr[k..k + 1]));
                }
                return;
            }
        }

        // Alpha 独立皮肤覆盖 `~[img.png]`
        let (core_expr, skin_override) = if let Some(tilde_pos) = expr.find("~[") {
            if expr.ends_with(']') {
                let skin = expr[tilde_pos + 2..expr.len() - 1].trim().to_owned();
                if !self.options.enable_alpha {
                    self.diag(
                        DiagnosticSeverity::Warning,
                        abs_start + tilde_pos,
                        abs_end,
                        Some(time),
                        "检测到 Alpha 皮肤覆盖语法 ~[...]，当前未开启 Alpha 语法",
                    );
                }
                (&expr[..tilde_pos], Some(skin))
            } else {
                (expr, None)
            }
        } else {
            (expr, None)
        };

        if core_expr.is_empty() {
            return;
        }

        let first = core_expr.as_bytes()[0];

        // 1. Alpha 噪域 `X`（例如 `XD1[8:1]`、`XC[4:1]`、`XA1`）
        if first == b'X' || first == b'x' {
            if !self.options.enable_alpha {
                self.diag(
                    DiagnosticSeverity::Warning,
                    abs_start,
                    abs_end,
                    Some(time),
                    format!("检测到 Alpha 噪域语法 '{core_expr}'，请在设置中开启 Alpha 语法"),
                );
                return;
            }
            if let Some(note) = self.parse_noise_zone(core_expr, abs_start, abs_end, time, bpm, hs, group_idx) {
                out.push(note);
            }
            return;
        }

        // 2. Touch / TouchHold / Alpha TouchSlide (`A1..A8, B1..B8, C/C1/C2, D1..D8, E1..E8`)
        if matches!(first.to_ascii_uppercase(), b'A' | b'B' | b'C' | b'D' | b'E') {
            if let Some(note) = self.parse_touch_or_touch_slide(
                core_expr,
                abs_start,
                abs_end,
                time,
                bpm,
                hs,
                group_idx,
                is_fake_each,
                skin_override,
            ) {
                out.push(note);
            }
            return;
        }

        // 3. 标准外圈音符 1..=8（Tap / Hold / Slide / Alpha D-lane `1d..8d`）
        if (b'1'..=b'8').contains(&first) {
            if let Some(note) = self.parse_ring_note(
                core_expr,
                abs_start,
                abs_end,
                time,
                bpm,
                hs,
                group_idx,
                is_fake_each,
                skin_override,
            ) {
                out.push(note);
            }
            return;
        }

        self.diag(
            DiagnosticSeverity::Error,
            abs_start,
            abs_end,
            Some(time),
            format!("无法识别的音符表达式: '{core_expr}'"),
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn make_tap(
        &self,
        lane: u8,
        start: usize,
        end: usize,
        time: f64,
        hs: f64,
        group_idx: usize,
        is_fake_each: bool,
        is_d_lane: bool,
        raw: &str,
    ) -> Note {
        Note {
            id: 0,
            kind: NoteKind::Tap,
            time_sec: time,
            group_index: group_idx,
            lane,
            touch_pad: None,
            hold_sec: 0.0,
            slides: Vec::new(),
            is_break: false,
            is_ex: false,
            is_hanabi: false,
            is_each: false,
            is_fake_each,
            is_force_star: false,
            is_fake_rotate: false,
            is_slide_no_head: false,
            is_slide_sudden: false,
            is_d_lane,
            is_mine: false,
            is_fake: self.alpha.fake_global,
            skin_override: None,
            hs: self.alpha.hs_for(hs, "tap"),
            alpha_visual: self.alpha.visual_for("tap"),
            span: self.line_idx.span(self.src, start, end),
            raw: raw.to_owned(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn parse_noise_zone(
        &mut self,
        expr: &str,
        abs_start: usize,
        abs_end: usize,
        time: f64,
        bpm: f64,
        hs: f64,
        group_idx: usize,
    ) -> Option<Note> {
        let rest = &expr[1..];
        let (pad, after_pad) = parse_pad_prefix(rest)?;
        let hold_sec = if let Some(lb) = after_pad.find('[')
            && let Some(rb) = after_pad[lb + 1..].find(']')
        {
            parse_hold_duration(&after_pad[lb + 1..lb + 1 + rb], bpm).unwrap_or(0.0)
        } else {
            // 短噪域按 1 个 60fps 帧处理
            1.0 / 60.0
        };
        Some(Note {
            id: 0,
            kind: NoteKind::NoiseZone,
            time_sec: time,
            group_index: group_idx,
            lane: pad.index,
            touch_pad: Some(pad),
            hold_sec,
            slides: Vec::new(),
            is_break: false,
            is_ex: false,
            is_hanabi: false,
            is_each: false,
            is_fake_each: false,
            is_force_star: false,
            is_fake_rotate: false,
            is_slide_no_head: false,
            is_slide_sudden: false,
            is_d_lane: false,
            is_mine: false,
            is_fake: false,
            skin_override: None,
            hs: self.alpha.hs_for(hs, "blockarea"),
            alpha_visual: self.alpha.visual_for("blockarea"),
            span: self.line_idx.span(self.src, abs_start, abs_end),
            raw: expr.to_owned(),
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn parse_touch_or_touch_slide(
        &mut self,
        expr: &str,
        abs_start: usize,
        abs_end: usize,
        time: f64,
        bpm: f64,
        hs: f64,
        group_idx: usize,
        is_fake_each: bool,
        skin_override: Option<String>,
    ) -> Option<Note> {
        let Some((pad, rest)) = parse_pad_prefix(expr) else {
            self.diag(
                DiagnosticSeverity::Error,
                abs_start,
                abs_end,
                Some(time),
                format!("无效的 Touch 触控区: '{expr}'"),
            );
            return None;
        };

        // 检查 Alpha TouchSlide（如 `A1-B4[8:1]` 或 SlideCode `A1A3KB4[8:1]`）
        if self.options.enable_alpha && contains_slide_operator(rest) {
            return self.parse_slide_after_head(
                SlideEndpoint::Touch(pad),
                pad.index,
                false,
                rest,
                expr,
                abs_start,
                abs_end,
                time,
                bpm,
                hs,
                group_idx,
                is_fake_each,
                skin_override,
            );
        }

        let mut is_hanabi = false;
        let mut is_break = false;
        let mut is_ex = false;
        let mut is_mine = false;
        let mut is_hold = false;
        let mut hold_sec = 0.0;

        let mut rem = rest;
        while !rem.is_empty() {
            let b = rem.as_bytes()[0];
            match b {
                b'f' | b'F' => {
                    is_hanabi = true;
                    rem = &rem[1..];
                }
                b'b' | b'B' => {
                    is_break = true;
                    rem = &rem[1..];
                }
                b'x' | b'X' => {
                    is_ex = true;
                    rem = &rem[1..];
                }
                b'm' | b'M' => {
                    is_mine = true;
                    rem = &rem[1..];
                }
                b'h' | b'H' => {
                    is_hold = true;
                    rem = &rem[1..];
                }
                b'[' => {
                    if let Some(rb) = rem.find(']') {
                        if let Some(sec) = parse_hold_duration(&rem[1..rb], bpm) {
                            hold_sec = sec;
                        } else {
                            self.diag(
                                DiagnosticSeverity::Error,
                                abs_start,
                                abs_end,
                                Some(time),
                                format!("无效的 TouchHold 时长: '{}'", &rem[..=rb]),
                            );
                        }
                        is_hold = true;
                        rem = &rem[rb + 1..];
                    } else {
                        self.diag(
                            DiagnosticSeverity::Error,
                            abs_start,
                            abs_end,
                            Some(time),
                            "TouchHold 缺少闭合方括号 ']'",
                        );
                        break;
                    }
                }
                _ => {
                    self.diag(
                        DiagnosticSeverity::Warning,
                        abs_start,
                        abs_end,
                        Some(time),
                        format!("Touch 音符包含未识别后缀: '{rem}'"),
                    );
                    break;
                }
            }
        }

        let kind = if is_hold {
            NoteKind::TouchHold
        } else {
            NoteKind::Touch
        };
        let target_key = if is_hold { "touchhold" } else { "touch" };

        Some(Note {
            id: 0,
            kind,
            time_sec: time,
            group_index: group_idx,
            lane: pad.index,
            touch_pad: Some(pad),
            hold_sec,
            slides: Vec::new(),
            is_break,
            is_ex,
            is_hanabi,
            is_each: false,
            is_fake_each,
            is_force_star: false,
            is_fake_rotate: false,
            is_slide_no_head: false,
            is_slide_sudden: false,
            is_d_lane: false,
            is_mine,
            is_fake: self.alpha.fake_global,
            skin_override,
            hs: self.alpha.hs_for(hs, target_key),
            alpha_visual: self.alpha.visual_for(target_key),
            span: self.line_idx.span(self.src, abs_start, abs_end),
            raw: expr.to_owned(),
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn parse_ring_note(
        &mut self,
        expr: &str,
        abs_start: usize,
        abs_end: usize,
        time: f64,
        bpm: f64,
        hs: f64,
        group_idx: usize,
        is_fake_each: bool,
        skin_override: Option<String>,
    ) -> Option<Note> {
        let lane = expr.as_bytes()[0] - b'0';
        let mut rest = &expr[1..];
        let mut is_d_lane = false;

        // Alpha D 区键 `1d..8d`
        if rest.starts_with('d') {
            if self.options.enable_alpha {
                is_d_lane = true;
                rest = &rest[1..];
            } else {
                self.diag(
                    DiagnosticSeverity::Warning,
                    abs_start,
                    abs_end,
                    Some(time),
                    format!("检测到 Alpha D 区键位 '{expr}'，请在设置中开启 Alpha 语法"),
                );
            }
        }

        // 检查是否包含 Slide 操作符
        if contains_slide_operator(rest) {
            let start_ep = if is_d_lane {
                SlideEndpoint::DButton(lane)
            } else {
                SlideEndpoint::Button(lane)
            };
            return self.parse_slide_after_head(
                start_ep,
                lane,
                is_d_lane,
                rest,
                expr,
                abs_start,
                abs_end,
                time,
                bpm,
                hs,
                group_idx,
                is_fake_each,
                skin_override,
            );
        }

        // 解析 Tap / Hold
        let mut is_break = false;
        let mut is_ex = false;
        let mut is_hanabi = false;
        let mut is_force_star = false;
        let mut is_fake_rotate = false;
        let mut is_mine = false;
        let mut is_hold = false;
        let mut hold_sec = 0.0;

        let mut rem = rest;
        while !rem.is_empty() {
            let b = rem.as_bytes()[0];
            match b {
                b'b' | b'B' => {
                    is_break = true;
                    rem = &rem[1..];
                }
                b'x' | b'X' => {
                    is_ex = true;
                    rem = &rem[1..];
                }
                b'f' | b'F' => {
                    is_hanabi = true;
                    rem = &rem[1..];
                }
                b'm' | b'M' => {
                    is_mine = true;
                    rem = &rem[1..];
                }
                b'$' => {
                    if rem.starts_with("$$") {
                        is_force_star = true;
                        is_fake_rotate = true;
                        rem = &rem[2..];
                    } else {
                        is_force_star = true;
                        rem = &rem[1..];
                    }
                }
                b'@' => {
                    // 星星强制非旋转等扩展修饰
                    is_force_star = true;
                    rem = &rem[1..];
                }
                b'h' | b'H' => {
                    is_hold = true;
                    rem = &rem[1..];
                }
                b'[' => {
                    if let Some(rb) = rem.find(']') {
                        if let Some(sec) = parse_hold_duration(&rem[1..rb], bpm) {
                            hold_sec = sec;
                        } else {
                            self.diag(
                                DiagnosticSeverity::Error,
                                abs_start,
                                abs_end,
                                Some(time),
                                format!("无效的 Hold 时长: '{}'", &rem[..=rb]),
                            );
                        }
                        is_hold = true;
                        rem = &rem[rb + 1..];
                    } else {
                        self.diag(
                            DiagnosticSeverity::Error,
                            abs_start,
                            abs_end,
                            Some(time),
                            "Hold 缺少闭合方括号 ']'",
                        );
                        break;
                    }
                }
                _ => {
                    self.diag(
                        DiagnosticSeverity::Warning,
                        abs_start,
                        abs_end,
                        Some(time),
                        format!("音符 '{expr}' 包含未识别后缀 '{rem}'"),
                    );
                    break;
                }
            }
        }

        let kind = if is_hold {
            NoteKind::Hold
        } else {
            NoteKind::Tap
        };
        let target_key = if is_mine {
            "mine"
        } else if is_break {
            "break"
        } else if is_hold {
            "hold"
        } else if is_force_star {
            "star"
        } else {
            "tap"
        };

        Some(Note {
            id: 0,
            kind,
            time_sec: time,
            group_index: group_idx,
            lane,
            touch_pad: None,
            hold_sec,
            slides: Vec::new(),
            is_break,
            is_ex,
            is_hanabi,
            is_each: false,
            is_fake_each,
            is_force_star,
            is_fake_rotate,
            is_slide_no_head: false,
            is_slide_sudden: false,
            is_d_lane,
            is_mine,
            is_fake: self.alpha.fake_global,
            skin_override,
            hs: self.alpha.hs_for(hs, target_key),
            alpha_visual: self.alpha.visual_for(target_key),
            span: self.line_idx.span(self.src, abs_start, abs_end),
            raw: expr.to_owned(),
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn parse_slide_after_head(
        &mut self,
        start_ep: SlideEndpoint,
        lane: u8,
        is_d_lane: bool,
        rest: &str,
        full_expr: &str,
        abs_start: usize,
        abs_end: usize,
        time: f64,
        bpm: f64,
        hs: f64,
        group_idx: usize,
        is_fake_each: bool,
        skin_override: Option<String>,
    ) -> Option<Note> {
        let mut is_break = false;
        let mut is_ex = false;
        let mut is_mine = false;
        let mut is_slide_no_head = false;
        let mut is_slide_sudden = false;
        let mut is_force_star = true;
        let mut is_fake_rotate = false;

        // 读取星星头修饰符，直到遇到第一个 Slide 形状符号
        let mut idx = 0;
        let bytes = rest.as_bytes();
        while idx < bytes.len() && !is_slide_op_start(&rest[idx..], self.options.enable_alpha) {
            match bytes[idx] {
                b'b' | b'B' => is_break = true,
                b'x' | b'X' => is_ex = true,
                b'm' | b'M' => is_mine = true,
                b'?' => is_slide_no_head = true,
                b'!' => {
                    is_slide_no_head = true;
                    is_slide_sudden = true;
                }
                b'$' => {
                    if rest[idx..].starts_with("$$") {
                        is_fake_rotate = true;
                        idx += 1;
                    }
                    is_force_star = true;
                }
                _ => break,
            }
            idx += 1;
        }

        let slides_part = &rest[idx..];
        let mut tracks = Vec::new();
        for (branch, _) in split_top_level(slides_part, b'*') {
            if branch.is_empty() {
                continue;
            }
            if let Some(track) =
                self.parse_single_slide_branch(start_ep, branch, bpm, abs_start, abs_end, time)
            {
                tracks.push(track);
            }
        }

        if tracks.is_empty() {
            self.diag(
                DiagnosticSeverity::Error,
                abs_start,
                abs_end,
                Some(time),
                format!("无法解析 Slide 轨迹: '{full_expr}'"),
            );
            return None;
        }

        let target_key = if is_mine {
            "mine"
        } else if is_break {
            "break"
        } else {
            "slide"
        };

        Some(Note {
            id: 0,
            kind: NoteKind::Slide,
            time_sec: time,
            group_index: group_idx,
            lane,
            touch_pad: match start_ep {
                SlideEndpoint::Touch(p) => Some(p),
                _ => None,
            },
            hold_sec: 0.0,
            slides: tracks,
            is_break,
            is_ex,
            is_hanabi: false,
            is_each: false,
            is_fake_each,
            is_force_star,
            is_fake_rotate,
            is_slide_no_head,
            is_slide_sudden,
            is_d_lane,
            is_mine,
            is_fake: self.alpha.fake_global,
            skin_override,
            hs: self.alpha.hs_for(hs, target_key),
            alpha_visual: self.alpha.visual_for(target_key),
            span: self.line_idx.span(self.src, abs_start, abs_end),
            raw: full_expr.to_owned(),
        })
    }

    fn parse_single_slide_branch(
        &mut self,
        start_ep: SlideEndpoint,
        branch: &str,
        bpm: f64,
        abs_start: usize,
        abs_end: usize,
        time: f64,
    ) -> Option<SlideTrack> {
        // 先剥离尾部 `[...]` 时长与尾部修饰符（如 `b`/`x`/`m`）
        let (path_str, wait_sec, duration_sec, is_break, is_ex, is_mine) =
            self.split_slide_path_and_timing(branch, bpm, abs_start, abs_end, time);

        // Alpha SlideCode 检测：包含 `K` 终点且大写字母路径指令
        if self.options.enable_alpha
            && path_str.contains('K')
            && matches!(path_str.as_bytes().first(), Some(b'A' | b'B' | b'C' | b'P' | b'Q'))
        {
            if let Some(k_pos) = path_str.rfind('K') {
                let end_token = &path_str[k_pos + 1..];
                if let Some((end_ep, _)) = parse_slide_endpoint(end_token, true) {
                    return Some(SlideTrack {
                        segments: vec![SlideSegment {
                            shape: SlideShape::SlideCode {
                                code: path_str[..=k_pos].to_owned(),
                            },
                            start: start_ep,
                            end: end_ep,
                        }],
                        wait_sec,
                        duration_sec,
                        is_break,
                        is_ex,
                        is_mine,
                        raw: branch.to_owned(),
                    });
                }
            }
        }

        // 标准单段/链式 Slide 解析
        let mut segments = Vec::new();
        let mut cur_ep = start_ep;
        let mut rem = path_str;

        while !rem.is_empty() {
            let (shape, after_op) = if let Some(r) = rem.strip_prefix("pp") {
                (SlideShape::BigLoopP, r)
            } else if let Some(r) = rem.strip_prefix("qq") {
                (SlideShape::BigLoopQ, r)
            } else if self.options.enable_alpha && rem.starts_with("<<") {
                (SlideShape::SpiralLeft, &rem[2..])
            } else if self.options.enable_alpha && rem.starts_with(">>") {
                (SlideShape::SpiralRight, &rem[2..])
            } else if let Some(r) = rem.strip_prefix('-') {
                (SlideShape::Straight, r)
            } else if let Some(r) = rem.strip_prefix('^') {
                (SlideShape::ShortArc, r)
            } else if let Some(r) = rem.strip_prefix('<') {
                (SlideShape::ArcLeft, r)
            } else if let Some(r) = rem.strip_prefix('>') {
                (SlideShape::ArcRight, r)
            } else if let Some(r) = rem.strip_prefix('v') {
                (SlideShape::CenterV, r)
            } else if let Some(r) = rem.strip_prefix('p') {
                (SlideShape::LoopP, r)
            } else if let Some(r) = rem.strip_prefix('q') {
                (SlideShape::LoopQ, r)
            } else if let Some(r) = rem.strip_prefix('s') {
                (SlideShape::ThunderS, r)
            } else if let Some(r) = rem.strip_prefix('z') {
                (SlideShape::ThunderZ, r)
            } else if let Some(r) = rem.strip_prefix('w') {
                (SlideShape::Wifi, r)
            } else if let Some(r) = rem.strip_prefix('V') {
                // `V` 后紧跟拐点键位 1..=8
                let mid = r.as_bytes().first().copied().unwrap_or(0);
                if (b'1'..=b'8').contains(&mid) {
                    (SlideShape::GrandV { mid_lane: mid - b'0' }, &r[1..])
                } else {
                    self.diag(
                        DiagnosticSeverity::Error,
                        abs_start,
                        abs_end,
                        Some(time),
                        format!("GrandV 滑星缺少拐点键位: '{branch}'"),
                    );
                    break;
                }
            } else {
                // 跳过尾部残余修饰符（如紧贴的 `b`/`x`）
                if matches!(rem.as_bytes()[0], b'b' | b'x' | b'm') {
                    rem = &rem[1..];
                    continue;
                }
                self.diag(
                    DiagnosticSeverity::Error,
                    abs_start,
                    abs_end,
                    Some(time),
                    format!("无法识别的 Slide 形状片段: '{rem}'"),
                );
                break;
            };

            let Some((end_ep, after_end)) = parse_slide_endpoint(after_op, self.options.enable_alpha)
            else {
                self.diag(
                    DiagnosticSeverity::Error,
                    abs_start,
                    abs_end,
                    Some(time),
                    format!("Slide 缺少有效终点: '{branch}'"),
                );
                break;
            };

            // 链式 Slide 中，单段后可能各自跟一个 `[...]`，暂跳过中间括号
            let after_mid_bracket = if after_end.starts_with('[') {
                if let Some(rb) = after_end.find(']') {
                    &after_end[rb + 1..]
                } else {
                    after_end
                }
            } else {
                after_end
            };

            segments.push(SlideSegment {
                shape,
                start: cur_ep,
                end: end_ep,
            });
            cur_ep = end_ep;
            rem = after_mid_bracket;
        }

        if segments.is_empty() {
            return None;
        }

        Some(SlideTrack {
            segments,
            wait_sec,
            duration_sec,
            is_break,
            is_ex,
            is_mine,
            raw: branch.to_owned(),
        })
    }

    fn split_slide_path_and_timing<'s>(
        &mut self,
        branch: &'s str,
        bpm: f64,
        abs_start: usize,
        abs_end: usize,
        time: f64,
    ) -> (&'s str, f64, f64, bool, bool, bool) {
        let mut is_break = false;
        let mut is_ex = false;
        let mut is_mine = false;
        let default_wait = 60.0 / bpm.max(1.0);
        let mut wait_sec = default_wait;
        let mut total_dur = 0.0;
        let mut found_timing = false;

        // 收集所有 `[...]` 段落求和（支持链式 Slide 分段时长，如 `1-4[8:1]-7[8:1]`）
        let mut first_bracket: Option<usize> = None;
        let mut scan = 0usize;
        let bytes = branch.as_bytes();
        while scan < bytes.len() {
            if bytes[scan] == b'[' {
                if let Some(rel_rb) = branch[scan + 1..].find(']') {
                    let rb = scan + 1 + rel_rb;
                    let inner = &branch[scan + 1..rb];
                    if let Some((w, d)) = parse_slide_duration(inner, bpm) {
                        if !found_timing {
                            wait_sec = w;
                            found_timing = true;
                        }
                        total_dur += d;
                    } else {
                        self.diag(
                            DiagnosticSeverity::Error,
                            abs_start,
                            abs_end,
                            Some(time),
                            format!("无效的 Slide 时长表达式: '[{inner}]'"),
                        );
                    }
                    if first_bracket.is_none() {
                        first_bracket = Some(scan);
                    }
                    scan = rb + 1;
                    // 检查紧跟在 `]` 后的 `b`/`x`/`m`
                    while scan < bytes.len() && matches!(bytes[scan], b'b' | b'x' | b'm') {
                        match bytes[scan] {
                            b'b' => is_break = true,
                            b'x' => is_ex = true,
                            b'm' => is_mine = true,
                            _ => {}
                        }
                        scan += 1;
                    }
                    continue;
                }
            }
            scan += 1;
        }

        // 若路径末尾还有修饰符
        let mut path_str = if let Some(fb) = first_bracket {
            // 若是链式分段时长 `1-4[8:1]-7[8:1]`，保留完整不含尾部单括号的路径
            if branch[fb..].contains("]-")
                || branch[fb..].contains("]^")
                || branch[fb..].contains("]<")
                || branch[fb..].contains("]>")
                || branch[fb..].contains("]p")
                || branch[fb..].contains("]q")
                || branch[fb..].contains("]v")
                || branch[fb..].contains("]V")
                || branch[fb..].contains("]s")
                || branch[fb..].contains("]z")
            {
                branch
            } else {
                &branch[..fb]
            }
        } else {
            branch
        };

        while let Some(&last) = path_str.as_bytes().last() {
            if matches!(last, b'b' | b'x' | b'm') {
                match last {
                    b'b' => is_break = true,
                    b'x' => is_ex = true,
                    b'm' => is_mine = true,
                    _ => {}
                }
                path_str = &path_str[..path_str.len() - 1];
            } else {
                break;
            }
        }

        if !found_timing {
            total_dur = 60.0 / bpm.max(1.0);
        }

        (path_str, wait_sec, total_dur, is_break, is_ex, is_mine)
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_angle_command(
        &mut self,
        inner: &str,
        tok_start: usize,
        tok_end: usize,
        time: f64,
        bpm: f64,
        hs: &mut f64,
    ) {
        let Some((raw_name, raw_body)) = inner.split_once('*') else {
            self.diag(
                DiagnosticSeverity::Error,
                tok_start,
                tok_end,
                Some(time),
                format!("尖括号命令格式应为 <CMD*ARGS>: '<{inner}>'"),
            );
            return;
        };
        let cmd = raw_name.trim().to_ascii_uppercase();
        let body = raw_body.trim();

        // 标准 Simai 唯一原生命令：`<HS*rate>`
        if cmd == "HS" && !body.contains('=') {
            match body.parse::<f64>() {
                Ok(v) if v.is_finite() => {
                    *hs = v;
                    self.chart.hs_changes.push(HsChange {
                        time_sec: time,
                        hs: v,
                        span: self.line_idx.span(self.src, tok_start, tok_end),
                    });
                }
                _ => {
                    self.diag(
                        DiagnosticSeverity::Error,
                        tok_start,
                        tok_end,
                        Some(time),
                        format!("无效的 HS 倍率: '<{inner}>'"),
                    );
                }
            }
            return;
        }

        // 其余全部属于 Alpha 扩展命令
        if !self.options.enable_alpha {
            self.diag(
                DiagnosticSeverity::Warning,
                tok_start,
                tok_end,
                Some(time),
                format!("检测到 Alpha 命令 <{cmd}*...>，当前未开启 Alpha 语法模式"),
            );
            return;
        }

        let span = self.line_idx.span(self.src, tok_start, tok_end);

        // 1. 画面滤镜与特效命令（29 种完整覆盖）
        if let Some(eff_kind) = AlphaEffectKind::from_name(&cmd) {
            if let Some(ev) = parse_alpha_effect(eff_kind, body, time, bpm, span) {
                self.chart.alpha_effects.push(ev);
            } else {
                self.diag(
                    DiagnosticSeverity::Error,
                    tok_start,
                    tok_end,
                    Some(time),
                    format!("Alpha 滤镜参数格式错误: '<{inner}>'"),
                );
            }
            return;
        }

        // 2. 音符控制、显示与媒体命令
        match cmd.as_str() {
            "SV" => self.apply_alpha_sv_hs(body, true),
            "HS" => self.apply_alpha_sv_hs(body, false),
            "SPAWN" => {
                self.alpha.spawn_radius = if body.eq_ignore_ascii_case("NULL") {
                    None
                } else {
                    body.parse::<f64>().ok()
                };
            }
            "SPAWNMODE" => {
                // 接受 Once / Continuous / NULL
            }
            "BOUNCE" => {
                self.alpha.bounce_sec = if body.eq_ignore_ascii_case("NULL")
                    || body.eq_ignore_ascii_case("FALSE")
                {
                    None
                } else {
                    parse_alpha_duration(body, bpm)
                };
            }
            "DESTROY" => {
                self.alpha.destroy_radius = if body.eq_ignore_ascii_case("NULL") {
                    None
                } else {
                    body.parse::<f64>().ok()
                };
            }
            "FAKE" => {
                self.alpha.fake_global = matches!(
                    body.to_ascii_uppercase().as_str(),
                    "TRUE" | "1"
                );
            }
            "COLOR" | "COLORV" => self.apply_alpha_color(body),
            "SIZE" | "SIZEV" => self.apply_alpha_size(body),
            "ALPHA" | "ALPHAV" => {
                if body.eq_ignore_ascii_case("NULL") {
                    self.alpha.alpha_global = 1.0;
                } else if let Ok(v) = body.parse::<f32>() {
                    self.alpha.alpha_global = v.clamp(0.0, 1.0);
                }
            }
            "ANGLE" | "ANGLEV" => {
                if body.eq_ignore_ascii_case("NULL") {
                    self.alpha.angle_global = 0.0;
                } else if let Ok(v) = body.parse::<f32>() {
                    self.alpha.angle_global = v;
                }
            }
            "TEXT" => {
                if let Some(sub) = parse_alpha_subtitle(body, time, bpm, span) {
                    self.chart.alpha_subtitles.push(sub);
                } else {
                    self.diag(
                        DiagnosticSeverity::Error,
                        tok_start,
                        tok_end,
                        Some(time),
                        format!("Alpha TEXT 字幕参数格式错误: '<{inner}>'"),
                    );
                }
            }
            "JLINE" => {
                let args = split_paren_args(body);
                if let Some(first) = args.first()
                    && let Some(c) = parse_hex_color(first)
                {
                    let trans = args
                        .get(1)
                        .and_then(|s| parse_alpha_duration(s, bpm))
                        .unwrap_or(0.0);
                    self.chart.alpha_display_events.push(AlphaDisplayEvent {
                        time_sec: time,
                        kind: AlphaDisplayEventKind::JudgeLineColor {
                            color: c,
                            transition_sec: trans,
                        },
                        span,
                    });
                }
            }
            "JUDGELINE" => {
                let args = split_paren_args(body);
                let style_id = args
                    .first()
                    .map(|s| {
                        if s.eq_ignore_ascii_case("FALSE") {
                            0
                        } else if s.eq_ignore_ascii_case("TRUE") {
                            1
                        } else {
                            s.parse::<u16>().unwrap_or(1)
                        }
                    })
                    .unwrap_or(1);
                let trans = args
                    .get(1)
                    .and_then(|s| parse_alpha_duration(s, bpm))
                    .unwrap_or(0.0);
                self.chart.alpha_display_events.push(AlphaDisplayEvent {
                    time_sec: time,
                    kind: AlphaDisplayEventKind::JudgeLineStyle {
                        style_id,
                        transition_sec: trans,
                    },
                    span,
                });
            }
            "JUDGELINEEXPAND" => {
                let args = split_paren_args(body);
                let enabled = args
                    .first()
                    .map(|s| !s.eq_ignore_ascii_case("FALSE"))
                    .unwrap_or(true);
                let trans = args
                    .get(1)
                    .and_then(|s| parse_alpha_duration(s, bpm))
                    .unwrap_or(0.0);
                let cw = args
                    .get(2)
                    .map(|s| !s.eq_ignore_ascii_case("CCW") && s != "-1")
                    .unwrap_or(true);
                self.chart.alpha_display_events.push(AlphaDisplayEvent {
                    time_sec: time,
                    kind: AlphaDisplayEventKind::JudgeLineExpand {
                        enabled,
                        transition_sec: trans,
                        clockwise: cw,
                    },
                    span,
                });
            }
            "SHOWJUDGEINFO" | "SHOWCOMBOINFO" | "SHOWJUDGETEXT" => {
                let args = split_paren_args(body);
                let enabled = args
                    .first()
                    .map(|s| !s.eq_ignore_ascii_case("FALSE"))
                    .unwrap_or(true);
                let trans = args
                    .get(1)
                    .and_then(|s| parse_alpha_duration(s, bpm))
                    .unwrap_or(0.0);
                let kind = match cmd.as_str() {
                    "SHOWJUDGEINFO" => AlphaDisplayEventKind::ShowJudgeInfo {
                        enabled,
                        transition_sec: trans,
                    },
                    "SHOWCOMBOINFO" => AlphaDisplayEventKind::ShowComboInfo {
                        enabled,
                        transition_sec: trans,
                    },
                    _ => AlphaDisplayEventKind::ShowJudgeText {
                        enabled,
                        transition_sec: trans,
                    },
                };
                self.chart
                    .alpha_display_events
                    .push(AlphaDisplayEvent { time_sec: time, kind, span });
            }
            "OUTERBRIGHTNESS" | "INNERBRIGHTNESS" => {
                let args = split_paren_args(body);
                let val = args
                    .first()
                    .and_then(|s| s.parse::<f32>().ok())
                    .unwrap_or(1.0)
                    .clamp(0.0, 1.0);
                let trans = args
                    .get(1)
                    .and_then(|s| parse_alpha_duration(s, bpm))
                    .unwrap_or(0.0);
                let kind = if cmd == "OUTERBRIGHTNESS" {
                    AlphaDisplayEventKind::OuterBrightness {
                        value: val,
                        transition_sec: trans,
                    }
                } else {
                    AlphaDisplayEventKind::InnerBrightness {
                        value: val,
                        transition_sec: trans,
                    }
                };
                self.chart
                    .alpha_display_events
                    .push(AlphaDisplayEvent { time_sec: time, kind, span });
            }
            "COMBODISPLAY" => {
                let args = split_paren_args(body);
                let mode = args.first().cloned().unwrap_or_else(|| "Combo".to_owned());
                let trans = args
                    .get(1)
                    .and_then(|s| parse_alpha_duration(s, bpm))
                    .unwrap_or(0.0);
                self.chart.alpha_display_events.push(AlphaDisplayEvent {
                    time_sec: time,
                    kind: AlphaDisplayEventKind::ComboDisplay {
                        mode,
                        transition_sec: trans,
                    },
                    span,
                });
            }
            "AUDIO" | "PVOVERLAY" => {
                let args = split_paren_args(body);
                let enabled = args
                    .first()
                    .map(|s| s.eq_ignore_ascii_case("TRUE"))
                    .unwrap_or(false);
                let path = args.get(1).map(|s| s.trim_matches('"').to_owned());
                let kind = if cmd == "AUDIO" {
                    AlphaDisplayEventKind::Audio { enabled, path }
                } else {
                    let trans = args
                        .get(2)
                        .and_then(|s| parse_alpha_duration(s, bpm))
                        .unwrap_or(0.0);
                    AlphaDisplayEventKind::PvOverlay {
                        enabled,
                        path,
                        transition_sec: trans,
                    }
                };
                self.chart
                    .alpha_display_events
                    .push(AlphaDisplayEvent { time_sec: time, kind, span });
            }
            _ => {
                self.diag(
                    DiagnosticSeverity::Warning,
                    tok_start,
                    tok_end,
                    Some(time),
                    format!("未知的 Alpha 命令: '<{inner}>'"),
                );
            }
        }
    }

    fn apply_alpha_sv_hs(&mut self, body: &str, is_sv: bool) {
        for part in split_csv_top_level(body) {
            if let Some((raw_k, raw_v)) = part.split_once('=') {
                let key = normalize_alpha_target(raw_k);
                let map = if is_sv {
                    &mut self.alpha.target_sv
                } else {
                    &mut self.alpha.target_hs
                };
                if raw_v.trim().eq_ignore_ascii_case("NULL") {
                    map.remove(&key);
                } else if let Ok(v) = raw_v.trim().parse::<f64>() {
                    map.insert(key, v);
                }
            } else if is_sv {
                if part.eq_ignore_ascii_case("NULL") {
                    self.alpha.global_sv = 1.0;
                } else if let Ok(v) = part.parse::<f64>() {
                    self.alpha.global_sv = v;
                }
            }
        }
    }

    fn apply_alpha_color(&mut self, body: &str) {
        for part in split_csv_top_level(body) {
            if let Some((raw_k, raw_v)) = part.split_once('=') {
                let key = normalize_alpha_target(raw_k);
                if raw_v.trim().eq_ignore_ascii_case("NULL") {
                    self.alpha.target_color.remove(&key);
                } else if let Some(c) = parse_hex_color(raw_v) {
                    self.alpha.target_color.insert(key, c);
                }
            } else if part.eq_ignore_ascii_case("NULL") {
                self.alpha.color_global = None;
            } else if let Some(c) = parse_hex_color(part) {
                self.alpha.color_global = Some(c);
            }
        }
    }

    fn apply_alpha_size(&mut self, body: &str) {
        let trimmed = body.trim();
        if trimmed.eq_ignore_ascii_case("NULL") {
            self.alpha.scale_global = [1.0, 1.0];
        } else if trimmed.starts_with('(') && trimmed.ends_with(')') {
            let inner = &trimmed[1..trimmed.len() - 1];
            let nums: Vec<f32> = inner
                .split(',')
                .filter_map(|s| s.trim().parse::<f32>().ok())
                .collect();
            if nums.len() == 2 {
                self.alpha.scale_global = [nums[0], nums[1]];
            }
        } else if let Ok(s) = trimmed.parse::<f32>() {
            self.alpha.scale_global = [s, s];
        }
    }
}

fn normalize_alpha_target(raw: &str) -> String {
    let k = raw.trim().to_ascii_lowercase();
    if k == "noise" {
        "blockarea".to_owned()
    } else {
        k
    }
}

fn parse_pad_prefix(s: &str) -> Option<(PadId, &str)> {
    let b = s.as_bytes();
    if b.is_empty() {
        return None;
    }
    let ring = b[0].to_ascii_uppercase() as char;
    if ring == 'C' {
        if b.len() >= 2 && (b[1] == b'1' || b[1] == b'2') {
            return Some((PadId::C, &s[2..]));
        }
        return Some((PadId::C, &s[1..]));
    }
    if matches!(ring, 'A' | 'B' | 'D' | 'E') && b.len() >= 2 && (b'1'..=b'8').contains(&b[1]) {
        return Some((PadId::new(ring, b[1] - b'0')?, &s[2..]));
    }
    None
}

fn parse_slide_endpoint(s: &str, alpha: bool) -> Option<(SlideEndpoint, &str)> {
    let b = s.as_bytes();
    if b.is_empty() {
        return None;
    }
    if (b'1'..=b'8').contains(&b[0]) {
        let lane = wrap_lane((b[0] - b'0') as i32);
        if alpha && b.len() >= 2 && b[1] == b'd' {
            return Some((SlideEndpoint::DButton(lane), &s[2..]));
        }
        return Some((SlideEndpoint::Button(lane), &s[1..]));
    }
    if alpha && let Some((pad, rest)) = parse_pad_prefix(s) {
        return Some((SlideEndpoint::Touch(pad), rest));
    }
    None
}

fn is_slide_op_start(s: &str, alpha: bool) -> bool {
    let Some(&b) = s.as_bytes().first() else {
        return false;
    };
    if matches!(
        b,
        b'-' | b'^' | b'<' | b'>' | b'v' | b'p' | b'q' | b's' | b'z' | b'w' | b'V'
    ) {
        return true;
    }
    if alpha && matches!(b, b'A' | b'B' | b'C' | b'P' | b'Q') && s.contains('K') {
        return true;
    }
    false
}

fn contains_slide_operator(s: &str) -> bool {
    let mut in_brackets = false;
    for b in s.bytes() {
        if b == b'[' {
            in_brackets = true;
        } else if b == b']' {
            in_brackets = false;
        } else if !in_brackets
            && matches!(
                b,
                b'-' | b'^' | b'<' | b'>' | b'v' | b'p' | b'q' | b's' | b'z' | b'w' | b'V' | b'K'
            )
        {
            return true;
        }
    }
    false
}

/// 解析 Hold / TouchHold 方括号时长（支持 `[beat:count]`、`[bpm#beat:count]`、`[#sec]`）。
pub fn parse_hold_duration(inner: &str, current_bpm: f64) -> Option<f64> {
    let t = inner.trim();
    if let Some(sec_str) = t.strip_prefix('#') {
        return sec_str.trim().parse::<f64>().ok().filter(|v| *v >= 0.0);
    }
    if let Some((bpm_str, ratio_str)) = t.split_once('#') {
        let bpm = bpm_str.trim().parse::<f64>().ok().filter(|v| *v > 0.0)?;
        return parse_beat_ratio(ratio_str, bpm);
    }
    parse_beat_ratio(t, current_bpm)
}

/// 解析 Slide 方括号时长，返回 `(wait_sec, duration_sec)`。
/// 完整覆盖标准 Simai 写法：
/// - `[beat:count]`
/// - `[bpm#beat:count]`
/// - `[#sec]`
/// - `[wait#sec]`
/// - `[wait#bpm#beat:count]`
/// - `[wait##sec]`
/// - `[wait##beat:count]`
pub fn parse_slide_duration(inner: &str, current_bpm: f64) -> Option<(f64, f64)> {
    let t = inner.trim();
    let default_wait = 60.0 / current_bpm.max(1.0);

    if let Some((wait_str, rhs)) = t.split_once("##") {
        let wait = wait_str.trim().parse::<f64>().ok()?;
        let dur = if rhs.contains(':') {
            parse_beat_ratio(rhs, current_bpm)?
        } else {
            rhs.trim().parse::<f64>().ok()?
        };
        return Some((wait.max(0.0), dur.max(0.0)));
    }

    if let Some(sec_str) = t.strip_prefix('#') {
        let dur = sec_str.trim().parse::<f64>().ok()?;
        return Some((default_wait, dur.max(0.0)));
    }

    let parts: Vec<&str> = t.split('#').collect();
    match parts.len() {
        1 => {
            let dur = parse_beat_ratio(parts[0], current_bpm)?;
            Some((default_wait, dur))
        }
        2 => {
            let lhs = parts[0].trim().parse::<f64>().ok()?;
            if parts[1].contains(':') {
                // `[bpm#beat:count]`：等待时长与滑动时长均使用局部 BPM
                let dur = parse_beat_ratio(parts[1], lhs)?;
                Some((60.0 / lhs.max(1.0), dur))
            } else {
                // `[wait#sec]`
                let dur = parts[1].trim().parse::<f64>().ok()?;
                Some((lhs.max(0.0), dur.max(0.0)))
            }
        }
        3 => {
            // `[wait#bpm#beat:count]`
            let wait = parts[0].trim().parse::<f64>().ok()?;
            let bpm = parts[1].trim().parse::<f64>().ok().filter(|v| *v > 0.0)?;
            let dur = parse_beat_ratio(parts[2], bpm)?;
            Some((wait.max(0.0), dur))
        }
        _ => None,
    }
}

fn parse_beat_ratio(s: &str, bpm: f64) -> Option<f64> {
    let (div_s, cnt_s) = s.trim().split_once(':')?;
    let div = div_s.trim().parse::<f64>().ok().filter(|v| *v > 0.0)?;
    let cnt = cnt_s.trim().parse::<f64>().ok().filter(|v| *v >= 0.0)?;
    if bpm <= 0.0 {
        return None;
    }
    Some(cnt * 240.0 / (div * bpm))
}

fn parse_alpha_duration(s: &str, bpm: f64) -> Option<f64> {
    let t = s.trim();
    if t.contains(':') {
        parse_beat_ratio(t, bpm)
    } else {
        t.parse::<f64>().ok().filter(|v| *v >= 0.0 && v.is_finite())
    }
}

fn parse_hex_color(raw: &str) -> Option<[f32; 4]> {
    let t = raw.trim().trim_start_matches('#');
    // 支持曲线过渡 `(FF0000,00BBFF,8:1,linear)`：取起始色作为基础渲染色
    if t.starts_with('(') && t.ends_with(')') {
        let first = t[1..t.len() - 1].split(',').next()?.trim();
        return parse_hex_color(first);
    }
    if t.len() != 6 && t.len() != 8 {
        return None;
    }
    let r = u8::from_str_radix(&t[0..2], 16).ok()? as f32 / 255.0;
    let g = u8::from_str_radix(&t[2..4], 16).ok()? as f32 / 255.0;
    let b = u8::from_str_radix(&t[4..6], 16).ok()? as f32 / 255.0;
    let a = if t.len() == 8 {
        u8::from_str_radix(&t[6..8], 16).ok()? as f32 / 255.0
    } else {
        1.0
    };
    Some([r, g, b, a])
}

fn parse_alpha_effect(
    kind: AlphaEffectKind,
    body: &str,
    time_sec: f64,
    bpm: f64,
    span: SourceSpan,
) -> Option<AlphaEffectEvent> {
    let args = split_paren_args(body);
    if args.is_empty() {
        return None;
    }
    let first_upper = args[0].to_ascii_uppercase();
    let mut color = None;
    let mut secondary = 0.0_f32;
    let mut flag = matches!(kind, AlphaEffectKind::Vignette);

    if first_upper == "TRUE" {
        let intensity = if kind == AlphaEffectKind::Tint {
            color = args.get(1).and_then(|s| parse_hex_color(s));
            args.get(2).and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.5)
        } else {
            args.get(1).and_then(|s| s.parse::<f32>().ok()).unwrap_or(1.0)
        };
        if matches!(kind, AlphaEffectKind::Move | AlphaEffectKind::Shake) {
            secondary = args.get(2).and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
        }
        let trans_idx = if matches!(
            kind,
            AlphaEffectKind::Tint | AlphaEffectKind::Move | AlphaEffectKind::Shake
        ) {
            3
        } else {
            2
        };
        let transition_sec = args
            .get(trans_idx)
            .and_then(|s| parse_alpha_duration(s, bpm))
            .unwrap_or(0.0);
        if let Some(last) = args.last() {
            if last.eq_ignore_ascii_case("FALSE") {
                flag = false;
            } else if last.eq_ignore_ascii_case("TRUE") && args.len() > 2 {
                flag = true;
            }
        }
        return Some(AlphaEffectEvent {
            time_sec,
            kind,
            mode: AlphaEffectMode::StateOn { transition_sec },
            intensity,
            secondary,
            color,
            flag,
            span,
        });
    }

    if first_upper == "FALSE" {
        let transition_sec = args
            .get(1)
            .and_then(|s| parse_alpha_duration(s, bpm))
            .unwrap_or(0.0);
        return Some(AlphaEffectEvent {
            time_sec,
            kind,
            mode: AlphaEffectMode::StateOff { transition_sec },
            intensity: 0.0,
            secondary: 0.0,
            color: None,
            flag,
            span,
        });
    }

    if first_upper == "INSTANT" {
        let intensity = args.get(1).and_then(|s| s.parse::<f32>().ok()).unwrap_or(1.0);
        let duration_sec = args
            .get(2)
            .and_then(|s| parse_alpha_duration(s, bpm))
            .unwrap_or(0.25);
        return Some(AlphaEffectEvent {
            time_sec,
            kind,
            mode: AlphaEffectMode::Instant { duration_sec },
            intensity,
            secondary,
            color,
            flag,
            span,
        });
    }

    // 兼容旧版 `(duration, strength)` 和 4 参数包络 `(attack, hold, release, strength)`
    if args.len() >= 4 {
        let attack = parse_alpha_duration(&args[0], bpm)?;
        let hold = parse_alpha_duration(&args[1], bpm)?;
        let release = parse_alpha_duration(&args[2], bpm)?;
        let intensity = args[3].parse::<f32>().ok()?;
        return Some(AlphaEffectEvent {
            time_sec,
            kind,
            mode: AlphaEffectMode::Envelope {
                attack_sec: attack,
                hold_sec: hold,
                release_sec: release,
            },
            intensity,
            secondary,
            color,
            flag,
            span,
        });
    }
    if args.len() >= 2 {
        let duration_sec = parse_alpha_duration(&args[0], bpm)?;
        let intensity = args[1].parse::<f32>().ok()?;
        return Some(AlphaEffectEvent {
            time_sec,
            kind,
            mode: AlphaEffectMode::Instant { duration_sec },
            intensity,
            secondary,
            color,
            flag,
            span,
        });
    }

    None
}

fn parse_alpha_subtitle(
    body: &str,
    time_sec: f64,
    bpm: f64,
    span: SourceSpan,
) -> Option<AlphaSubtitleEvent> {
    let args = split_paren_args(body);
    let first = args.first()?;
    if first.len() < 2 || !first.starts_with('"') || !first.ends_with('"') {
        return None;
    }
    let text = first[1..first.len() - 1].to_owned();
    let mut sub = AlphaSubtitleEvent {
        time_sec,
        duration_sec: 2.0,
        text,
        x: 0.0,
        y: 0.0,
        size: 32.0,
        font: "Default".to_owned(),
        index: 0,
        style: SubtitleStyle::Fade,
        transition_sec: 0.15,
        color: [1.0, 1.0, 1.0, 1.0],
        origin_center: true,
        span,
    };

    let has_named = args.iter().skip(1).any(|a| a.contains('='));
    if has_named {
        for arg in args.iter().skip(1) {
            if let Some((k, v)) = arg.split_once('=') {
                match k.trim().to_ascii_lowercase().as_str() {
                    "x" => {
                        if let Ok(n) = v.trim().parse::<f32>() {
                            sub.x = n;
                        }
                    }
                    "y" => {
                        if let Ok(n) = v.trim().parse::<f32>() {
                            sub.y = n;
                        }
                    }
                    "size" => {
                        if let Ok(n) = v.trim().parse::<f32>() {
                            sub.size = n;
                        }
                    }
                    "font" => sub.font = v.trim().trim_matches('"').to_owned(),
                    "index" => {
                        if let Ok(n) = v.trim().parse::<u32>() {
                            sub.index = n;
                        }
                    }
                    "style" => {
                        if v.trim().eq_ignore_ascii_case("Typewriter") {
                            sub.style = SubtitleStyle::Typewriter;
                        }
                    }
                    "transition" => {
                        if let Some(d) = parse_alpha_duration(v, bpm) {
                            sub.transition_sec = d;
                        }
                    }
                    "color" => {
                        if let Some(c) = parse_hex_color(v) {
                            sub.color = c;
                        }
                    }
                    "origin" => {
                        sub.origin_center = !v.trim().eq_ignore_ascii_case("TopLeft");
                    }
                    _ => {}
                }
            } else if let Some(d) = parse_alpha_duration(arg, bpm) {
                sub.duration_sec = d;
            }
        }
    } else {
        if let Some(d) = args.get(1).and_then(|s| parse_alpha_duration(s, bpm)) {
            sub.duration_sec = d;
        }
        if let Some(x) = args.get(2).and_then(|s| s.parse::<f32>().ok()) {
            sub.x = x;
        }
        if let Some(y) = args.get(3).and_then(|s| s.parse::<f32>().ok()) {
            sub.y = y;
        }
        if let Some(sz) = args.get(4).and_then(|s| s.parse::<f32>().ok()) {
            sub.size = sz;
        }
        if let Some(f) = args.get(5).filter(|s| !s.is_empty()) {
            sub.font = f.trim_matches('"').to_owned();
        }
        if let Some(idx) = args.get(6).and_then(|s| s.parse::<u32>().ok()) {
            sub.index = idx;
        }
        if let Some(st) = args.get(7)
            && st.eq_ignore_ascii_case("Typewriter")
        {
            sub.style = SubtitleStyle::Typewriter;
        }
        if let Some(tr) = args.get(8).and_then(|s| parse_alpha_duration(s, bpm)) {
            sub.transition_sec = tr;
        }
        if let Some(c) = args.get(9).and_then(|s| parse_hex_color(s)) {
            sub.color = c;
        }
        if let Some(o) = args.get(10) {
            sub.origin_center = !o.eq_ignore_ascii_case("TopLeft");
        }
    }

    Some(sub)
}

fn split_paren_args(body: &str) -> Vec<String> {
    let t = body.trim();
    let inner = if t.starts_with('(') && t.ends_with(')') && t.len() >= 2 {
        &t[1..t.len() - 1]
    } else {
        t
    };
    split_csv_top_level(inner)
        .into_iter()
        .map(|s| s.trim().to_owned())
        .collect()
}

fn split_csv_top_level(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut in_quotes = false;
    let mut start = 0usize;
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' && (i == 0 || bytes[i - 1] != b'\\') {
            in_quotes = !in_quotes;
        } else if !in_quotes {
            if b == b'(' || b == b'[' {
                depth += 1;
            } else if b == b')' || b == b']' {
                depth = depth.saturating_sub(1);
            } else if b == b',' && depth == 0 {
                out.push(s[start..i].trim());
                start = i + 1;
            }
        }
        i += 1;
    }
    if start <= s.len() {
        let tail = s[start..].trim();
        if !tail.is_empty() || !out.is_empty() {
            out.push(tail);
        }
    }
    out
}

fn split_top_level(s: &str, sep: u8) -> Vec<(&str, usize)> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (i, &b) in s.as_bytes().iter().enumerate() {
        if b == b'[' || b == b'(' {
            depth += 1;
        } else if b == b']' || b == b')' {
            depth = depth.saturating_sub(1);
        } else if b == sep && depth == 0 {
            out.push((&s[start..i], start));
            start = i + 1;
        }
    }
    out.push((&s[start..], start));
    out
}

fn find_byte(bytes: &[u8], from: usize, to: usize, needle: u8) -> Option<usize> {
    bytes[from..to]
        .iter()
        .position(|&b| b == needle)
        .map(|off| from + off)
}

fn find_subslice(bytes: &[u8], from: usize, to: usize, needle: &[u8]) -> Option<usize> {
    bytes[from..to]
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|off| from + off)
}

/// 查找 `<...>` 结束符，支持双引号内换行与 `>` 字符（适配 Alpha 多行 `TEXT`）。
fn find_angle_close(src: &str, from: usize, to: usize) -> Option<usize> {
    let bytes = src.as_bytes();
    let mut in_quotes = false;
    let mut i = from;
    while i < to {
        let b = bytes[i];
        if b == b'"' && (i == 0 || bytes[i - 1] != b'\\') {
            in_quotes = !in_quotes;
        } else if !in_quotes && b == b'>' {
            return Some(i);
        }
        i += 1;
    }
    None
}
