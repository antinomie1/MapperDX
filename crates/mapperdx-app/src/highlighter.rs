//! 自定义 Simai / Alpha 语法语言定义与零依赖增量高亮器（接入 `nsh_base::editor`）。

use std::time::{Duration, Instant};

use nsh_base::editor::{
    EditorHighlighter, EditorLanguage, EditorText, EditorTextEdit, EditorToken, EditorTokens,
    register_highlighter, register_language,
};

static SIMAI_LANG: EditorLanguage = EditorLanguage::new("Simai")
    .aliases(&["simai", "maidata"])
    .extensions(&["simai", "txt"])
    .line_comment("||");

/// 向当前 `nsh` 引擎注册 Simai 语言与高亮器（无需启用重型 `syntect` 特性）。
pub fn register_simai_language() {
    register_language(&SIMAI_LANG);
    register_highlighter("simai", || Box::new(SimaiHighlighter::default()));
}

#[derive(Default)]
struct SimaiHighlighter {
    frontier: usize,
}

impl EditorHighlighter for SimaiHighlighter {
    fn edited(&mut self, edit: &EditorTextEdit) {
        self.frontier = self.frontier.min(edit.first_line);
    }

    fn highlight(
        &mut self,
        text: &EditorText,
        last_line: usize,
        budget: Duration,
        tokens: &mut EditorTokens,
    ) -> bool {
        let total_lines = text.rope().len_lines();
        let target = last_line.min(total_lines.saturating_sub(1));
        let start = Instant::now();
        let mut buf = String::new();

        while self.frontier <= target && self.frontier < total_lines {
            let line_idx = self.frontier;
            let byte_off = text.rope().line_to_byte(line_idx);
            text.read_line(byte_off, &mut buf);
            let line_str = buf.trim_end_matches('\n');
            tokens.line(line_idx, tokenize_simai_line(line_str));
            self.frontier += 1;

            if start.elapsed() >= budget {
                break;
            }
        }
        self.frontier > target || self.frontier >= total_lines
    }

    fn frontier(&self) -> usize {
        self.frontier
    }

    fn guess(
        &mut self,
        text: &EditorText,
        first_line: usize,
        mut offset: usize,
        last_line: usize,
        tokens: &mut EditorTokens,
    ) -> bool {
        let mut buf = String::new();
        for line_idx in first_line..=last_line {
            if !text.read_line(offset, &mut buf) && buf.is_empty() {
                break;
            }
            offset += buf.len();
            let line_str = buf.trim_end_matches('\n');
            tokens.line(line_idx, tokenize_simai_line(line_str));
        }
        true
    }
}

fn tokenize_simai_line(line: &str) -> Vec<(std::ops::Range<usize>, EditorToken)> {
    let mut out = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        let b = bytes[i];
        // 行注释 `||`
        if b == b'|' && i + 1 < bytes.len() && bytes[i + 1] == b'|' {
            out.push((i..bytes.len(), EditorToken::Comment));
            break;
        }
        // Alpha 块注释 `|* ... *|`
        if b == b'|' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            let end = line[i + 2..]
                .find("*|")
                .map(|r| i + 2 + r + 2)
                .unwrap_or(bytes.len());
            out.push((i..end, EditorToken::Comment));
            i = end;
            continue;
        }
        // BPM `(120)`
        if b == b'(' {
            let end = line[i + 1..]
                .find(')')
                .map(|r| i + 1 + r + 1)
                .unwrap_or(bytes.len());
            out.push((i..end, EditorToken::Keyword));
            i = end;
            continue;
        }
        // 拍子 `{8}`
        if b == b'{' {
            let end = line[i + 1..]
                .find('}')
                .map(|r| i + 1 + r + 1)
                .unwrap_or(bytes.len());
            out.push((i..end, EditorToken::Keyword));
            i = end;
            continue;
        }
        // 时长 `[8:1]`
        if b == b'[' {
            let end = line[i + 1..]
                .find(']')
                .map(|r| i + 1 + r + 1)
                .unwrap_or(bytes.len());
            out.push((i..end, EditorToken::Number));
            i = end;
            continue;
        }
        // `<HS*...>` / Alpha `<CMD*...>`
        if b == b'<' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_alphabetic() {
            let end = line[i + 1..]
                .find('>')
                .map(|r| i + 1 + r + 1)
                .unwrap_or(bytes.len());
            out.push((i..end, EditorToken::Attr));
            i = end;
            continue;
        }
        // Alpha `@` 独立流/拍号
        if b == b'@' {
            let mut end = i + 1;
            while end < bytes.len() && !bytes[end].is_ascii_whitespace() && bytes[end] != b',' {
                end += 1;
            }
            out.push((i..end, EditorToken::Title));
            i = end;
            continue;
        }
        // Break / EX / Hanabi / Mine 修饰符
        if matches!(b, b'b' | b'x' | b'f' | b'm') {
            out.push((i..i + 1, EditorToken::Built));
            i += 1;
            continue;
        }
        // Touch / NoiseZone 字母
        if matches!(b, b'A' | b'B' | b'C' | b'D' | b'E' | b'X') {
            let mut end = i + 1;
            if end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            out.push((i..end, EditorToken::String));
            i = end;
            continue;
        }
        // Slide 形状操作符
        if matches!(
            b,
            b'-' | b'^' | b'<' | b'>' | b'v' | b'V' | b'p' | b'q' | b's' | b'z' | b'w' | b'*' | b'/'
        ) {
            out.push((i..i + 1, EditorToken::Keyword));
            i += 1;
            continue;
        }

        let ch = line[i..].chars().next().unwrap();
        i += ch.len_utf8();
    }
    out
}
