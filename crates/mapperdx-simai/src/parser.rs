//! 完整标准 Simai 与可开关 Alpha 扩展语法解析器。
//!
//! 特性：
//! - 默认仅启用标准 Simai（`ParseOptions::enable_alpha = false`）
//! - 开启 `enable_alpha = true` 后，完整支持 Alpha `<CMD*ARGS>` 全量命令、
//!   目标级 `<FAKE*...>`、噪域 `X...`、D 区外键 `1d..8d`、扩展滑条（Touch Slide、
//!   `P0..P9`/`Q0..Q9`、`rp`/`rq`、多圈 `<<</>>>`、`SlideCode`）、
//!   继承装饰 `~[图片]` / `~[距离]` / `~[借用轨迹]`、独立音符流 `@{}`/`@*..*@`、
//!   块注释 `|* .. *|`、拍号 `@4/4` 与地雷 `m`
//! - 保留精确字节偏移与 1-based 行列号，供编辑器诊断与时间同步使用

use serde::{Deserialize, Serialize};

use crate::alpha::{apply_fake_flags, parse_alpha_command, starts_alpha_command};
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

/// 解析输出：谱面模型 + 所有诊断 + 是否检测到 Alpha 语法。
#[derive(Debug, Clone)]
pub struct ParseOutput {
    pub chart: Chart,
    pub diagnostics: Vec<Diagnostic>,
    pub detected_alpha: bool,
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

/// `~[...]` 继承后缀提取结果。
#[derive(Debug, Default)]
struct InheritanceData {
    base_token: String,
    head_image: Option<String>,
    track_images: Vec<Option<String>>,
    touch_radius: Option<f64>,
    borrowed_expr: Option<String>,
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
        detected_alpha: false,
        current_stream: 0,
        next_stream_id: 1,
    };

    ctx.parse_stream(
        0,
        source.len(),
        options.first_offset_sec,
        options.default_bpm,
        4.0,
        1.0,
        false,
    );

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

    // 按规范化 Alpha 事件流结算全部 `<FAKE*...>` 目标级开关
    if options.enable_alpha {
        apply_fake_flags(&mut ctx.chart.notes, &ctx.chart.alpha_events);
    }

    ctx.chart.timing_points.sort_by(|a, b| {
        a.time_sec
            .partial_cmp(&b.time_sec)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.span.byte_start.cmp(&b.span.byte_start))
    });
    for (idx, tp) in ctx.chart.timing_points.iter_mut().enumerate() {
        tp.index = idx;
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

    let detected_alpha = ctx.detected_alpha || !ctx.chart.alpha_events.is_empty();
    ParseOutput {
        chart: ctx.chart,
        diagnostics: ctx.diagnostics,
        detected_alpha,
    }
}

struct ParserContext<'a> {
    src: &'a str,
    line_idx: &'a LineIndex,
    options: ParseOptions,
    chart: Chart,
    diagnostics: Vec<Diagnostic>,
    detected_alpha: bool,
    current_stream: i32,
    next_stream_id: i32,
}

impl<'a> ParserContext<'a> {
    fn flag_alpha(
        &mut self,
        start: usize,
        end: usize,
        time_sec: Option<f64>,
        msg: impl Into<String>,
    ) {
        self.detected_alpha = true;
        self.diag(DiagnosticSeverity::Warning, start, end, time_sec, msg);
    }

    fn diag(
        &mut self,
        severity: DiagnosticSeverity,
        start: usize,
        end: usize,
        time_sec: Option<f64>,
        msg: impl Into<String>,
    ) {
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
                    self.flag_alpha(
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

            // `<HS*rate>` 或 Alpha `<CMD*ARGS>`（精确区分 TouchSlide 如 `A1<A3` / `1<B2`）
            if b == b'<' && starts_alpha_command(self.src, i, range_end) {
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
                    let body_start = i + 2;
                    if let Some(end_pos) = find_subslice(bytes, body_start, range_end, b"*@") {
                        if self.options.enable_alpha {
                            let saved_stream = self.current_stream;
                            self.current_stream = self.next_stream_id;
                            self.next_stream_id += 1;
                            self.parse_stream(body_start, end_pos, time, bpm, divisor, hs, true);
                            self.current_stream = saved_stream;
                        } else {
                            self.flag_alpha(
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
                    let line_end = find_byte(bytes, i + 1, range_end, b'\n').unwrap_or(range_end);
                    if self.options.enable_alpha {
                        let saved_stream = self.current_stream;
                        self.current_stream = self.next_stream_id;
                        self.next_stream_id += 1;
                        self.parse_stream(i + 1, line_end, time, bpm, divisor, hs, true);
                        self.current_stream = saved_stream;
                    } else {
                        self.flag_alpha(
                            mark_start,
                            line_end,
                            Some(time),
                            "检测到 Alpha 单行独立音符流 @{...}，请在设置中开启 Alpha 语法",
                        );
                    }
                    i = line_end;
                    continue;
                } else {
                    let mut end = i + 1;
                    while end < range_end
                        && !bytes[end].is_ascii_whitespace()
                        && bytes[end] != b','
                    {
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

            // 谱面结束符 `E`（区分 `E1`..`E8`）
            if b == b'E' && (i + 1 >= range_end || !bytes[i + 1].is_ascii_digit()) {
                self.flush_slot(&mut slot_tokens, slot_start.take(), time, bpm, divisor, hs);
                self.chart.duration_sec = self.chart.duration_sec.max(time);
                break;
            }

            // 逗号 `,`
            if b == b',' {
                let s_start = slot_start.take().unwrap_or(i);
                self.flush_slot(&mut slot_tokens, Some(s_start), time, bpm, divisor, hs);
                let step = custom_step_sec.unwrap_or_else(|| 240.0 / (bpm * divisor));
                time += step;
                i += 1;
                continue;
            }

            // 读取当前音符单元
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
                        || (c == b'<' && starts_alpha_command(self.src, i, range_end))
                        || c.is_ascii_whitespace()
                        || (c == b'|'
                            && i + 1 < range_end
                            && (bytes[i + 1] == b'|' || bytes[i + 1] == b'*')))
                {
                    break;
                }
                i += 1;
            }
            if i > tok_start {
                slot_tokens.push((tok_start, i));
            } else {
                i += 1;
            }
        }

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
        let mut group_notes: Vec<(usize, Note)> = Vec::new();
        let mut expr_seq = 0usize;

        for &(tok_s, tok_e) in tokens.iter() {
            let chunk = &self.src[tok_s..tok_e];
            self.parse_slot_chunk(
                chunk,
                tok_s,
                time,
                bpm,
                hs,
                group_idx,
                &mut expr_seq,
                &mut group_notes,
            );
        }
        tokens.clear();

        // 统计独立非噪域、非伪双押逻辑音符表达式数量，避免 TouchSlide 拆出的头与体互相触发 Each
        let mut countable_exprs: Vec<usize> = Vec::new();
        for (seq, n) in &group_notes {
            if n.kind != NoteKind::NoiseZone && !n.is_fake_each && !countable_exprs.contains(seq) {
                countable_exprs.push(*seq);
            }
        }
        if countable_exprs.len() >= 2 {
            for (_, n) in &mut group_notes {
                if n.kind != NoteKind::NoiseZone && !n.is_fake_each {
                    n.is_each = true;
                }
            }
        }

        let mut note_indices = Vec::with_capacity(group_notes.len());
        for (_, mut note) in group_notes {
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
        expr_seq: &mut usize,
        out: &mut Vec<(usize, Note)>,
    ) {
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
                    expr_seq,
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
        expr_seq: &mut usize,
        out: &mut Vec<(usize, Note)>,
    ) {
        // 标准 Simai 空拍占位符 `0`
        if expr == "0" {
            return;
        }

        // 简化双押写法：例如 `15`、`26`（恰好两个 1..=8 数字，无修饰符）
        if expr.len() == 2 && expr.bytes().all(|b| (b'1'..=b'8').contains(&b)) {
            let b1 = expr.as_bytes()[0] - b'0';
            let b2 = expr.as_bytes()[1] - b'0';
            if b1 != b2 {
                for (k, lane) in [b1, b2].into_iter().enumerate() {
                    let s = abs_start + k;
                    *expr_seq += 1;
                    let seq = *expr_seq;
                    out.push((
                        seq,
                        self.make_tap(
                            lane,
                            s,
                            s + 1,
                            time,
                            hs,
                            group_idx,
                            is_fake_each,
                            false,
                            &expr[k..k + 1],
                        ),
                    ));
                }
                return;
            }
        }

        // 提取所有 Alpha `~[...]` 继承后缀（图片 / Touch 距离 / 借用轨迹）
        let inherit = if expr.contains("~[") {
            if !self.options.enable_alpha {
                self.flag_alpha(
                    abs_start,
                    abs_end,
                    Some(time),
                    "检测到 Alpha 继承装饰语法 ~[...]，当前未开启 Alpha 语法",
                );
            }
            match self.extract_inheritance(expr, abs_start, abs_end, time) {
                Some(data) => data,
                None => return,
            }
        } else {
            InheritanceData {
                base_token: expr.to_owned(),
                ..Default::default()
            }
        };

        let core_expr = inherit.base_token.as_str();
        if core_expr.is_empty() {
            return;
        }

        // 若存在借用轨迹 `~[slide]`，先解析该轨迹
        let borrowed_track = if let Some(b_expr) = &inherit.borrowed_expr {
            if !self.options.enable_alpha {
                None
            } else {
                self.parse_borrowed_track(b_expr, bpm, abs_start, abs_end, time)
            }
        } else {
            None
        };

        let first = core_expr.as_bytes()[0];
        *expr_seq += 1;
        let seq = *expr_seq;

        // 1. Alpha 噪域 `X`（例如 `XD1[8:1]`、`XC[4:1]`、`XA1`）
        if first == b'X' || first == b'x' {
            if !self.options.enable_alpha {
                self.flag_alpha(
                    abs_start,
                    abs_end,
                    Some(time),
                    format!("检测到 Alpha 噪域语法 '{core_expr}'，请在设置中开启 Alpha 语法"),
                );
                return;
            }
            if let Some(note) =
                self.parse_noise_zone(core_expr, abs_start, abs_end, time, bpm, hs, group_idx)
            {
                out.push((seq, note));
            }
            return;
        }

        // 2. Touch / TouchHold / Alpha TouchSlide (`A1..A8, B1..B8, C/C1/C2, D1..D8, E1..E8`)
        if matches!(first.to_ascii_uppercase(), b'A' | b'B' | b'C' | b'D' | b'E') {
            self.parse_touch_or_touch_slide(
                core_expr,
                expr,
                abs_start,
                abs_end,
                time,
                bpm,
                hs,
                group_idx,
                is_fake_each,
                &inherit,
                borrowed_track,
                seq,
                out,
            );
            return;
        }

        // 3. 外圈音符 1..=8（Tap / Hold / Slide / Alpha D-lane `1d..8d`）
        if (b'1'..=b'8').contains(&first) {
            self.parse_ring_note(
                core_expr,
                expr,
                abs_start,
                abs_end,
                time,
                bpm,
                hs,
                group_idx,
                is_fake_each,
                &inherit,
                borrowed_track,
                seq,
                out,
            );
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

    fn extract_inheritance(
        &mut self,
        expr: &str,
        abs_start: usize,
        abs_end: usize,
        time: f64,
    ) -> Option<InheritanceData> {
        let bytes = expr.as_bytes();
        let mut base = String::with_capacity(expr.len());
        let mut suffixes: Vec<(usize, String)> = Vec::new();
        let mut i = 0usize;
        let mut start = 0usize;

        while i < bytes.len() {
            if bytes[i] == b'~' {
                base.push_str(&expr[start..i]);
                if i + 1 >= bytes.len() || bytes[i + 1] != b'[' || base.is_empty() {
                    self.diag(
                        DiagnosticSeverity::Error,
                        abs_start + i,
                        abs_end,
                        Some(time),
                        format!("无效的继承修饰语法: '{expr}'"),
                    );
                    return None;
                }
                let mut depth = 1usize;
                let mut end = i + 2;
                while end < bytes.len() {
                    if bytes[end] == b'[' {
                        depth += 1;
                    } else if bytes[end] == b']' {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    end += 1;
                }
                if depth != 0 || end == i + 2 {
                    self.diag(
                        DiagnosticSeverity::Error,
                        abs_start + i,
                        abs_end,
                        Some(time),
                        format!("未闭合的继承修饰语法 ~[...]: '{expr}'"),
                    );
                    return None;
                }
                suffixes.push((base.len(), expr[i + 2..end].trim().to_owned()));
                i = end + 1;
                start = i;
                continue;
            }
            i += 1;
        }
        base.push_str(&expr[start..]);

        let mut data = InheritanceData {
            base_token: base,
            ..Default::default()
        };

        for (base_offset, body) in suffixes {
            if body.contains('[') {
                // 借用轨迹 ~[1-5[4:1]]
                if contains_slide_operator(&data.base_token, true)
                    || data.borrowed_expr.is_some()
                    || data.touch_radius.is_some()
                {
                    self.diag(
                        DiagnosticSeverity::Error,
                        abs_start,
                        abs_end,
                        Some(time),
                        format!("同一音符只能借用一条轨迹且不可作用于滑条: '{expr}'"),
                    );
                    return None;
                }
                if body.contains('w') || body.contains('W') {
                    self.diag(
                        DiagnosticSeverity::Error,
                        abs_start,
                        abs_end,
                        Some(time),
                        format!("Wi-Fi 有三条轨迹，不能借用: '~[{body}]'"),
                    );
                    return None;
                }
                data.borrowed_expr = Some(body);
                continue;
            }

            if let Ok(radius) = body.parse::<f64>() {
                if !radius.is_finite() || !(0.0..=10.0).contains(&radius) {
                    self.diag(
                        DiagnosticSeverity::Error,
                        abs_start,
                        abs_end,
                        Some(time),
                        format!("Touch 自定义距离应在 0..=10 之间: '~[{body}]'"),
                    );
                    return None;
                }
                let first_c = data
                    .base_token
                    .as_bytes()
                    .first()
                    .map(|b| b.to_ascii_uppercase());
                if data.touch_radius.is_some()
                    || !matches!(first_c, Some(b'A' | b'B' | b'D' | b'E'))
                    || data.base_token.contains('h')
                    || data.base_token.contains('H')
                    || contains_slide_operator(&data.base_token, true)
                    || data.borrowed_expr.is_some()
                {
                    self.diag(
                        DiagnosticSeverity::Error,
                        abs_start,
                        abs_end,
                        Some(time),
                        format!("距离覆写仅支持 A/B/D/E 普通 Touch: '{expr}'"),
                    );
                    return None;
                }
                data.touch_radius = Some(radius);
                continue;
            }

            // 图片覆盖 ~[xxx.png]
            let Some(clean_path) = validate_relative_image_path(&body) else {
                self.diag(
                    DiagnosticSeverity::Error,
                    abs_start,
                    abs_end,
                    Some(time),
                    format!("图片覆写应为相对 PNG/JPG/JPEG 路径且不含 '..': '~[{body}]'"),
                );
                return None;
            };
            let preceding = &data.base_token[..base_offset.min(data.base_token.len())];
            if contains_slide_operator(preceding, true) {
                let branch = preceding.bytes().filter(|&b| b == b'*').count();
                if branch >= data.track_images.len() {
                    data.track_images.resize(branch + 1, None);
                }
                data.track_images[branch] = Some(clean_path);
            } else {
                data.head_image = Some(clean_path);
            }
        }

        Some(data)
    }

    fn parse_borrowed_track(
        &mut self,
        body: &str,
        bpm: f64,
        abs_start: usize,
        abs_end: usize,
        time: f64,
    ) -> Option<SlideTrack> {
        let Some((start_ep, after_start)) = parse_slide_endpoint(body, true) else {
            self.diag(
                DiagnosticSeverity::Error,
                abs_start,
                abs_end,
                Some(time),
                format!("借用轨迹缺少有效起点: '~[{body}]'"),
            );
            return None;
        };
        let mut idx = 0usize;
        let bytes = after_start.as_bytes();
        while idx < bytes.len() && !is_slide_op_start(&after_start[idx..], true) {
            if matches!(bytes[idx], b'b' | b'B' | b'x' | b'X' | b'm' | b'M' | b'?' | b'!' | b'$') {
                idx += 1;
            } else {
                break;
            }
        }
        let branch = &after_start[idx..];
        let mut track = self.parse_single_slide_branch(
            start_ep,
            branch,
            bpm,
            abs_start,
            abs_end,
            time,
            None,
        )?;
        // 借用轨迹不含头部等待，立即出发，并且始终为假轨
        track.wait_sec = 0.0;
        track.duration_sec = track.duration_sec.max(0.01);
        track.is_fake = true;
        Some(track)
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
            is_fake: false,
            skin_override: None,
            touch_radius: None,
            borrowed_track: None,
            hs,
            stream: self.current_stream,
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
            touch_radius: None,
            borrowed_track: None,
            hs,
            stream: self.current_stream,
            span: self.line_idx.span(self.src, abs_start, abs_end),
            raw: expr.to_owned(),
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn parse_touch_or_touch_slide(
        &mut self,
        core_expr: &str,
        full_expr: &str,
        abs_start: usize,
        abs_end: usize,
        time: f64,
        bpm: f64,
        hs: f64,
        group_idx: usize,
        is_fake_each: bool,
        inherit: &InheritanceData,
        borrowed_track: Option<SlideTrack>,
        seq: usize,
        out: &mut Vec<(usize, Note)>,
    ) {
        let Some((pad, rest)) = parse_pad_prefix(core_expr) else {
            self.diag(
                DiagnosticSeverity::Error,
                abs_start,
                abs_end,
                Some(time),
                format!("无效的 Touch 触控区: '{core_expr}'"),
            );
            return;
        };

        // 检查 Alpha TouchSlide（如 `A1-B4[8:1]`、`A1<<<A5[4:1]`、`A1A3KB4[8:1]`）
        if self.options.enable_alpha && contains_slide_operator(rest, true) {
            self.parse_slide_after_head(
                SlideEndpoint::Touch(pad),
                pad.index,
                false,
                rest,
                full_expr,
                abs_start,
                abs_end,
                time,
                bpm,
                hs,
                group_idx,
                is_fake_each,
                inherit,
                seq,
                out,
            );
            return;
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
        let is_carrier = borrowed_track.is_some();

        out.push((
            seq,
            Note {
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
                is_fake: is_carrier,
                skin_override: inherit.head_image.clone(),
                touch_radius: inherit.touch_radius,
                borrowed_track,
                hs,
                stream: self.current_stream,
                span: self.line_idx.span(self.src, abs_start, abs_end),
                raw: full_expr.to_owned(),
            },
        ));
    }

    #[allow(clippy::too_many_arguments)]
    fn parse_ring_note(
        &mut self,
        core_expr: &str,
        full_expr: &str,
        abs_start: usize,
        abs_end: usize,
        time: f64,
        bpm: f64,
        hs: f64,
        group_idx: usize,
        is_fake_each: bool,
        inherit: &InheritanceData,
        borrowed_track: Option<SlideTrack>,
        seq: usize,
        out: &mut Vec<(usize, Note)>,
    ) {
        let lane = core_expr.as_bytes()[0] - b'0';
        let mut rest = &core_expr[1..];
        let mut is_d_lane = false;

        // Alpha D 区键 `1d..8d`
        if rest.starts_with('d') {
            if self.options.enable_alpha {
                is_d_lane = true;
                rest = &rest[1..];
            } else {
                self.flag_alpha(
                    abs_start,
                    abs_end,
                    Some(time),
                    format!("检测到 Alpha D 区键位 '{core_expr}'，请在设置中开启 Alpha 语法"),
                );
            }
        }

        // 检查是否包含 Slide 操作符
        if contains_slide_operator(rest, self.options.enable_alpha) {
            let start_ep = if is_d_lane {
                SlideEndpoint::DButton(lane)
            } else {
                SlideEndpoint::Button(lane)
            };
            self.parse_slide_after_head(
                start_ep,
                lane,
                is_d_lane,
                rest,
                full_expr,
                abs_start,
                abs_end,
                time,
                bpm,
                hs,
                group_idx,
                is_fake_each,
                inherit,
                seq,
                out,
            );
            return;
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
                        format!("音符 '{core_expr}' 包含未识别后缀 '{rem}'"),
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
        let is_carrier = borrowed_track.is_some();

        out.push((
            seq,
            Note {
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
                is_fake: is_carrier,
                skin_override: inherit.head_image.clone(),
                touch_radius: None,
                borrowed_track,
                hs,
                stream: self.current_stream,
                span: self.line_idx.span(self.src, abs_start, abs_end),
                raw: full_expr.to_owned(),
            },
        ));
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
        inherit: &InheritanceData,
        seq: usize,
        out: &mut Vec<(usize, Note)>,
    ) {
        let mut is_break = false;
        let mut is_ex = false;
        let mut is_mine = false;
        let mut is_hanabi = false;
        let mut is_slide_no_head = false;
        let mut is_slide_sudden = false;
        let mut is_force_star = true;
        let mut is_fake_rotate = false;

        let mut idx = 0;
        let bytes = rest.as_bytes();
        while idx < bytes.len() && !is_slide_op_start(&rest[idx..], self.options.enable_alpha) {
            match bytes[idx] {
                b'b' | b'B' => is_break = true,
                b'x' | b'X' => is_ex = true,
                b'm' | b'M' => is_mine = true,
                b'f' | b'F' => is_hanabi = true,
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
        for (branch_idx, (branch, _)) in split_top_level(slides_part, b'*').into_iter().enumerate() {
            if branch.is_empty() {
                continue;
            }
            let img_override = inherit.track_images.get(branch_idx).cloned().flatten();
            if let Some(track) = self.parse_single_slide_branch(
                start_ep,
                branch,
                bpm,
                abs_start,
                abs_end,
                time,
                img_override,
            ) {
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
            return;
        }

        // Touch 起点的非无头 Slide：生成真实的 Touch 头部音符，滑条本身设为无头以避免绘制外圈星星
        let mut slide_no_head = is_slide_no_head;
        if let SlideEndpoint::Touch(pad) = start_ep
            && !is_slide_no_head
        {
            out.push((
                seq,
                Note {
                    id: 0,
                    kind: NoteKind::Touch,
                    time_sec: time,
                    group_index: group_idx,
                    lane: pad.index,
                    touch_pad: Some(pad),
                    hold_sec: 0.0,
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
                    is_fake: false,
                    skin_override: inherit.head_image.clone(),
                    touch_radius: None,
                    borrowed_track: None,
                    hs,
                    stream: self.current_stream,
                    span: self.line_idx.span(self.src, abs_start, abs_end),
                    raw: full_expr.to_owned(),
                },
            ));
            slide_no_head = true;
        }

        out.push((
            seq,
            Note {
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
                is_hanabi,
                is_each: false,
                is_fake_each,
                is_force_star,
                is_fake_rotate,
                is_slide_no_head: slide_no_head,
                is_slide_sudden,
                is_d_lane,
                is_mine,
                is_fake: false,
                skin_override: inherit.head_image.clone(),
                touch_radius: None,
                borrowed_track: None,
                hs,
                stream: self.current_stream,
                span: self.line_idx.span(self.src, abs_start, abs_end),
                raw: full_expr.to_owned(),
            },
        ));
    }

    #[allow(clippy::too_many_arguments)]
    fn parse_single_slide_branch(
        &mut self,
        start_ep: SlideEndpoint,
        branch: &str,
        bpm: f64,
        abs_start: usize,
        abs_end: usize,
        time: f64,
        image_override: Option<String>,
    ) -> Option<SlideTrack> {
        let alpha = self.options.enable_alpha;
        let default_wait = 60.0 / bpm.max(1.0);
        let mut wait_sec = default_wait;
        let mut total_dur = 0.0;
        let mut found_timing = false;
        let mut is_break = false;
        let mut is_ex = false;
        let mut is_mine = false;

        let mut segments = Vec::new();
        let mut cur_ep = start_ep;
        let mut rem = branch;

        while !rem.is_empty() {
            // 消费末尾可能附带的轨迹修饰符
            if rem
                .bytes()
                .all(|b| matches!(b, b'b' | b'B' | b'x' | b'X' | b'm' | b'M'))
            {
                for b in rem.bytes() {
                    match b {
                        b'b' | b'B' => is_break = true,
                        b'x' | b'X' => is_ex = true,
                        b'm' | b'M' => is_mine = true,
                        _ => {}
                    }
                }
                break;
            }

            // 1. 优先识别 Alpha SlideCode 段落：`[ABCPQ0-9]+K`
            let (shape, after_op) = if alpha
                && let Some((code_str, rest_after_k)) = try_take_slidecode_prefix(rem)
            {
                (
                    SlideShape::SlideCode {
                        code: code_str.to_owned(),
                    },
                    rest_after_k,
                )
            } else if let Some(r) = rem.strip_prefix("pp") {
                (SlideShape::BigLoopP, r)
            } else if let Some(r) = rem.strip_prefix("qq") {
                (SlideShape::BigLoopQ, r)
            } else if alpha && let Some(r) = rem.strip_prefix("rp") {
                (SlideShape::RevLoopP, r)
            } else if alpha && let Some(r) = rem.strip_prefix("rq") {
                (SlideShape::RevLoopQ, r)
            } else if alpha && rem.starts_with("<<") {
                let loops = rem.bytes().take_while(|&b| b == b'<').count();
                (
                    SlideShape::SpiralLeft {
                        loops: loops.min(u8::MAX as usize) as u8,
                    },
                    &rem[loops..],
                )
            } else if alpha && rem.starts_with(">>") {
                let loops = rem.bytes().take_while(|&b| b == b'>').count();
                (
                    SlideShape::SpiralRight {
                        loops: loops.min(u8::MAX as usize) as u8,
                    },
                    &rem[loops..],
                )
            } else if alpha
                && rem.len() >= 2
                && matches!(rem.as_bytes()[0], b'P' | b'Q')
                && rem.as_bytes()[1].is_ascii_digit()
            {
                let orbit = rem.as_bytes()[1] - b'0';
                let shape = if rem.as_bytes()[0] == b'P' {
                    SlideShape::OrbitP { orbit }
                } else {
                    SlideShape::OrbitQ { orbit }
                };
                (shape, &rem[2..])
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
                if let Some((mid_ep, after_mid)) = parse_slide_endpoint(r, alpha) {
                    (SlideShape::GrandV { mid: mid_ep }, after_mid)
                } else {
                    self.diag(
                        DiagnosticSeverity::Error,
                        abs_start,
                        abs_end,
                        Some(time),
                        format!("GrandV 滑星缺少拐点位置: '{branch}'"),
                    );
                    break;
                }
            } else {
                self.diag(
                    DiagnosticSeverity::Error,
                    abs_start,
                    abs_end,
                    Some(time),
                    format!("无法识别的 Slide 形状片段: '{rem}'"),
                );
                break;
            };

            let Some((end_ep, mut after_end)) = parse_slide_endpoint(after_op, alpha) else {
                self.diag(
                    DiagnosticSeverity::Error,
                    abs_start,
                    abs_end,
                    Some(time),
                    format!("Slide 缺少有效终点: '{branch}'"),
                );
                break;
            };

            // 修饰符可写在 `[timing]` 前或后
            while let Some(&b) = after_end.as_bytes().first() {
                match b {
                    b'b' | b'B' => {
                        is_break = true;
                        after_end = &after_end[1..];
                    }
                    b'x' | b'X' => {
                        is_ex = true;
                        after_end = &after_end[1..];
                    }
                    b'm' | b'M' => {
                        is_mine = true;
                        after_end = &after_end[1..];
                    }
                    _ => break,
                }
            }

            let mut seg_dur = None;
            if after_end.starts_with('[')
                && let Some(rb) = after_end.find(']')
            {
                let inner = &after_end[1..rb];
                if let Some((w, d)) = parse_slide_duration(inner, bpm) {
                    if !found_timing {
                        wait_sec = w;
                        found_timing = true;
                    }
                    total_dur += d;
                    seg_dur = Some(d);
                } else {
                    self.diag(
                        DiagnosticSeverity::Error,
                        abs_start,
                        abs_end,
                        Some(time),
                        format!("无效的 Slide 时长表达式: '[{inner}]'"),
                    );
                }
                after_end = &after_end[rb + 1..];
            }

            while let Some(&b) = after_end.as_bytes().first() {
                match b {
                    b'b' | b'B' => {
                        is_break = true;
                        after_end = &after_end[1..];
                    }
                    b'x' | b'X' => {
                        is_ex = true;
                        after_end = &after_end[1..];
                    }
                    b'm' | b'M' => {
                        is_mine = true;
                        after_end = &after_end[1..];
                    }
                    _ => break,
                }
            }

            segments.push(SlideSegment {
                shape,
                start: cur_ep,
                end: end_ep,
                duration_sec: seg_dur,
            });
            cur_ep = end_ep;
            rem = after_end;
        }

        if segments.is_empty() {
            return None;
        }
        if !found_timing {
            total_dur = default_wait;
        }
        // 若仅末段写了总时长，清除单段 duration_sec 以示“按总弧长均分”
        let timed_count = segments.iter().filter(|s| s.duration_sec.is_some()).count();
        if timed_count != segments.len() {
            for s in &mut segments {
                s.duration_sec = None;
            }
        }

        Some(SlideTrack {
            segments,
            wait_sec,
            duration_sec: total_dur,
            is_break,
            is_ex,
            is_mine,
            is_fake: false,
            image_override,
            raw: branch.to_owned(),
        })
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
        if cmd == "HS" && !body.contains('=') && !body.starts_with('(') {
            match body.parse::<f64>() {
                Ok(v) if v.is_finite() => {
                    *hs = v;
                    let span = self.line_idx.span(self.src, tok_start, tok_end);
                    self.chart.hs_changes.push(HsChange {
                        time_sec: time,
                        hs: v,
                        span,
                    });
                    if self.options.enable_alpha
                        && let Ok(evs) =
                            parse_alpha_command(inner, time, bpm, self.current_stream, span)
                    {
                        self.chart.alpha_events.extend(evs);
                    }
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
            self.flag_alpha(
                tok_start,
                tok_end,
                Some(time),
                format!("检测到 Alpha 命令 <{cmd}*...>，当前未开启 Alpha 语法模式"),
            );
            return;
        }

        let span = self.line_idx.span(self.src, tok_start, tok_end);
        match parse_alpha_command(inner, time, bpm, self.current_stream, span) {
            Ok(evs) => self.chart.alpha_events.extend(evs),
            Err(err) => {
                self.diag(
                    DiagnosticSeverity::Error,
                    tok_start,
                    tok_end,
                    Some(time),
                    format!("Alpha 命令解析失败: {err} ('<{inner}>')"),
                );
            }
        }
    }
}

fn validate_relative_image_path(raw: &str) -> Option<String> {
    let cleaned = raw.trim().replace('\\', "/");
    if cleaned.is_empty()
        || cleaned.contains(':')
        || cleaned.starts_with('/')
        || cleaned.contains("//")
        || cleaned.contains('\n')
        || cleaned.contains('\r')
        || cleaned.contains('\0')
    {
        return None;
    }
    let lower = cleaned.to_ascii_lowercase();
    if !(lower.ends_with(".png") || lower.ends_with(".jpg") || lower.ends_with(".jpeg")) {
        return None;
    }
    for part in cleaned.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return None;
        }
    }
    Some(cleaned)
}

/// 识别以 `[ABCPQ0-9]*K` 开头的 SlideCode 片段（含终止符 `K`）。
fn try_take_slidecode_prefix(s: &str) -> Option<(&str, &str)> {
    let bytes = s.as_bytes();
    let mut end = 0usize;
    while end < bytes.len()
        && (matches!(bytes[end], b'A' | b'B' | b'C' | b'P' | b'Q')
            || bytes[end].is_ascii_digit())
    {
        end += 1;
    }
    if end < bytes.len() && bytes[end] == b'K' {
        Some((&s[..=end], &s[end + 1..]))
    } else {
        None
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
    let bytes = s.as_bytes();
    let Some(&b) = bytes.first() else {
        return false;
    };
    if matches!(
        b,
        b'-' | b'^' | b'<' | b'>' | b'v' | b'p' | b'q' | b's' | b'z' | b'w' | b'V'
    ) {
        return true;
    }
    if alpha {
        if b == b'r' && bytes.get(1).is_some_and(|&n| n == b'p' || n == b'q') {
            return true;
        }
        if matches!(b, b'P' | b'Q') && bytes.get(1).is_some_and(|n| n.is_ascii_digit()) {
            return true;
        }
        if try_take_slidecode_prefix(s).is_some() {
            return true;
        }
    }
    false
}

fn contains_slide_operator(s: &str, alpha: bool) -> bool {
    let bytes = s.as_bytes();
    let mut in_brackets = false;
    for i in 0..bytes.len() {
        let b = bytes[i];
        if b == b'[' {
            in_brackets = true;
        } else if b == b']' {
            in_brackets = false;
        } else if !in_brackets {
            if matches!(
                b,
                b'-' | b'^' | b'<' | b'>' | b'v' | b'p' | b'q' | b's' | b'z' | b'w' | b'V'
            ) {
                return true;
            }
            if alpha
                && (b == b'K'
                    || (b == b'r' && bytes.get(i + 1).is_some_and(|&n| n == b'p' || n == b'q'))
                    || (matches!(b, b'P' | b'Q')
                        && bytes.get(i + 1).is_some_and(|n| n.is_ascii_digit())))
            {
                return true;
            }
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
                let dur = parse_beat_ratio(parts[1], lhs)?;
                Some((60.0 / lhs.max(1.0), dur))
            } else {
                let dur = parts[1].trim().parse::<f64>().ok()?;
                Some((lhs.max(0.0), dur.max(0.0)))
            }
        }
        3 => {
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
