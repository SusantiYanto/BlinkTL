//! Spatial & textual layout analyzer that automatically detects tables, key-value panels,
//! and bulleted/numbered lists from OCR word bounding boxes (or Markdown/TSV text) so
//! translations stay neatly aligned to the original screenshot structure.

use crate::capture::preprocess::smart_merge_ocr_lines;
use crate::ocr::OcrLineBox;

/// A single item inside a detected bulleted or numbered list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListItem {
    /// Display marker such as `"•"`, `"1."`, `"2."`, or `""` for a lead header line.
    pub marker: String,
    pub text: String,
}

/// Structured content attached to a `TranslationResult` for clean visual rendering
/// in the Floating Popup and Dashboard, as well as neat plain-text clipboard copying.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum FormattedContent {
    #[default]
    Plain,
    Table {
        has_header: bool,
        rows: Vec<Vec<String>>,
    },
    List {
        items: Vec<ListItem>,
    },
}

impl FormattedContent {
    /// Short telemetry badge shown in the popup header (`TABLE` / `LIST`).
    pub fn kind_tag(&self) -> Option<&'static str> {
        match self {
            Self::Plain => None,
            Self::Table { .. } => Some("TABLE"),
            Self::List { .. } => Some("LIST"),
        }
    }
}

/// Result of analyzing OCR bounding boxes before translation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DetectedLayout {
    Table {
        has_header: bool,
        rows: Vec<Vec<String>>,
    },
    List {
        items: Vec<ListItem>,
    },
    Prose(String),
}

#[derive(Debug, Clone)]
struct Segment {
    text: String,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Segment {
    fn right(&self) -> f32 {
        self.x + self.w
    }

    fn bottom(&self) -> f32 {
        self.y + self.h
    }

    fn center_y(&self) -> f32 {
        self.y + self.h * 0.5
    }

    fn center_x(&self) -> f32 {
        self.x + self.w * 0.5
    }
}

#[derive(Debug, Clone)]
struct VisualRow {
    segments: Vec<Segment>,
    y_min: f32,
    y_max: f32,
}

impl VisualRow {
    fn new(seg: Segment) -> Self {
        let y_min = seg.y;
        let y_max = seg.bottom();
        Self {
            segments: vec![seg],
            y_min,
            y_max,
        }
    }

    fn height(&self) -> f32 {
        (self.y_max - self.y_min).max(1.0)
    }

    fn center_y(&self) -> f32 {
        (self.y_min + self.y_max) * 0.5
    }

    fn matches_y(&self, seg: &Segment) -> bool {
        let overlap = self.y_max.min(seg.bottom()) - self.y_min.max(seg.y);
        let min_h = self.height().min(seg.h).max(1.0);
        if overlap >= min_h * 0.42 {
            return true;
        }
        (self.center_y() - seg.center_y()).abs() <= min_h * 0.50
    }

    fn push(&mut self, seg: Segment) {
        self.y_min = self.y_min.min(seg.y);
        self.y_max = self.y_max.max(seg.bottom());
        self.segments.push(seg);
    }
}

/// Analyze OCR word bounding boxes to reconstruct a Table, List, or normal Prose.
pub fn analyze_ocr_layout(
    line_boxes: &[OcrLineBox],
    is_cjk: bool,
    smart_merge: bool,
) -> DetectedLayout {
    if line_boxes.is_empty() {
        return DetectedLayout::Prose(String::new());
    }

    // 1. Split OCR lines on large horizontal gaps into individual horizontal segments
    let mut segments = Vec::new();
    for line in line_boxes {
        if line.words.is_empty() {
            let trimmed = line.text.trim();
            if !trimmed.is_empty() {
                segments.push(Segment {
                    text: trimmed.to_string(),
                    x: line.x,
                    y: line.y,
                    w: line.w.max(1.0),
                    h: line.h.max(1.0),
                });
            }
            continue;
        }

        let mut words = line.words.clone();
        words.sort_by(|a, b| a.x.total_cmp(&b.x));

        let mut heights: Vec<f32> = words.iter().map(|w| w.h).collect();
        heights.sort_by(|a, b| a.total_cmp(b));
        let line_h = heights[heights.len() / 2].max(8.0);

        let total_w: f32 = words.iter().map(|w| w.w).sum();
        let total_chars: usize = words
            .iter()
            .map(|w| w.text.chars().count().max(1))
            .sum();
        let char_w = (total_w / (total_chars.max(1) as f32)).clamp(line_h * 0.32, line_h * 0.90);
        // Column gap threshold: clearly wider than normal word space (~0.3x line_h)
        let gap_threshold = (line_h * 1.60).max(char_w * 3.0);

        let mut cur_text = String::new();
        let mut cur_x = 0.0_f32;
        let mut cur_y = 0.0_f32;
        let mut cur_r = 0.0_f32;
        let mut cur_b = 0.0_f32;
        let mut has_cur = false;

        for w in words {
            if !has_cur {
                cur_text.push_str(&w.text);
                cur_x = w.x;
                cur_y = w.y;
                cur_r = w.x + w.w;
                cur_b = w.y + w.h;
                has_cur = true;
                continue;
            }

            let gap = w.x - cur_r;
            if gap > gap_threshold {
                segments.push(Segment {
                    text: cur_text.trim().to_string(),
                    x: cur_x,
                    y: cur_y,
                    w: (cur_r - cur_x).max(1.0),
                    h: (cur_b - cur_y).max(1.0),
                });
                cur_text.clear();
                cur_text.push_str(&w.text);
                cur_x = w.x;
                cur_y = w.y;
                cur_r = w.x + w.w;
                cur_b = w.y + w.h;
            } else {
                append_word(&mut cur_text, &w.text, is_cjk);
                cur_x = cur_x.min(w.x);
                cur_y = cur_y.min(w.y);
                cur_r = cur_r.max(w.x + w.w);
                cur_b = cur_b.max(w.y + w.h);
            }
        }
        if has_cur && !cur_text.trim().is_empty() {
            segments.push(Segment {
                text: cur_text.trim().to_string(),
                x: cur_x,
                y: cur_y,
                w: (cur_r - cur_x).max(1.0),
                h: (cur_b - cur_y).max(1.0),
            });
        }
    }

    if segments.is_empty() {
        return DetectedLayout::Prose(String::new());
    }

    // 2. Group segments into visual rows by vertical alignment
    segments.sort_by(|a, b| a.center_y().total_cmp(&b.center_y()));
    let mut rows: Vec<VisualRow> = Vec::new();
    for seg in segments {
        if let Some(target) = rows.iter_mut().find(|r| r.matches_y(&seg)) {
            target.push(seg);
        } else {
            rows.push(VisualRow::new(seg));
        }
    }
    rows.sort_by(|a, b| a.center_y().total_cmp(&b.center_y()));
    for row in &mut rows {
        row.segments.sort_by(|a, b| a.x.total_cmp(&b.x));
    }

    let mut all_h: Vec<f32> = rows.iter().map(|r| r.height()).collect();
    all_h.sort_by(|a, b| a.total_cmp(b));
    let med_h = all_h[all_h.len() / 2].max(8.0);

    // 3. Check for TABLE layout (>= 2 rows, >= 2 multi-column rows, >= 50% of rows multi-column)
    let multi_col_rows = rows.iter().filter(|r| r.segments.len() >= 2).count();
    if rows.len() >= 2 && multi_col_rows >= 2 && multi_col_rows * 2 >= rows.len() {
        if let Some((has_header, table_rows)) = build_table_from_visual_rows(&rows, med_h, is_cjk) {
            return DetectedLayout::Table {
                has_header,
                rows: table_rows,
            };
        }
    }

    // 4. Reconstruct reading-order lines for List / Prose detection
    let ordered_lines: Vec<String> = rows
        .iter()
        .map(|r| {
            let mut s = String::new();
            for seg in &r.segments {
                append_word(&mut s, &seg.text, is_cjk);
            }
            s.trim().to_string()
        })
        .filter(|s| !s.is_empty())
        .collect();

    if let Some(list_items) = detect_list_from_lines(&ordered_lines, is_cjk, smart_merge) {
        return DetectedLayout::List { items: list_items };
    }

    // 5. Fallback: normal prose (preserving smart_merge_ocr_lines behavior)
    let joined = ordered_lines.join("\n");
    let prose = if smart_merge {
        smart_merge_ocr_lines(&joined, is_cjk)
    } else {
        joined
    };
    DetectedLayout::Prose(prose)
}

/// Cluster visual row segments into aligned columns matching the screenshot's column structure.
fn build_table_from_visual_rows(
    rows: &[VisualRow],
    med_h: f32,
    is_cjk: bool,
) -> Option<(bool, Vec<Vec<String>>)> {
    // Seed column intervals from multi-column rows (most columns first)
    let mut row_order: Vec<usize> = (0..rows.len())
        .filter(|&i| rows[i].segments.len() >= 2)
        .collect();
    row_order.sort_by(|&a, &b| rows[b].segments.len().cmp(&rows[a].segments.len()));

    // Each column is tracked as (min_x, max_right)
    let mut cols: Vec<(f32, f32)> = Vec::new();
    let merge_pad = med_h * 0.65;

    for r_idx in row_order {
        let mut used_cols = vec![false; cols.len()];
        for seg in &rows[r_idx].segments {
            let seg_l = seg.x;
            let seg_r = seg.right();

            // Find best unused column with horizontal overlap (or close within merge_pad)
            let mut best_col: Option<(usize, f32)> = None;
            for (ci, &(cl, cr)) in cols.iter().enumerate() {
                if used_cols[ci] {
                    continue;
                }
                let overlap = (cr + merge_pad).min(seg_r) - (cl - merge_pad).max(seg_l);
                if overlap > 0.0 && best_col.is_none_or(|(_, best_ov)| overlap > best_ov) {
                    best_col = Some((ci, overlap));
                }
            }

            if let Some((ci, _)) = best_col {
                used_cols[ci] = true;
                cols[ci].0 = cols[ci].0.min(seg_l);
                cols[ci].1 = cols[ci].1.max(seg_r);
            } else {
                cols.push((seg_l, seg_r));
                used_cols.push(true);
            }
        }
        // Keep columns sorted left-to-right
        cols.sort_by(|a, b| a.0.total_cmp(&b.0));
    }

    if cols.len() < 2 || cols.len() > 8 {
        return None;
    }

    // Assign every segment in every visual row to its best-matching column
    let num_cols = cols.len();
    let mut grid: Vec<Vec<String>> = Vec::with_capacity(rows.len());

    for row in rows {
        let mut cells = vec![String::new(); num_cols];
        for seg in &row.segments {
            let seg_l = seg.x;
            let seg_r = seg.right();
            let seg_cx = seg.center_x();

            // Prefer maximum horizontal overlap; fallback to nearest column center
            let mut best_ci = 0usize;
            let mut best_overlap = f32::NEG_INFINITY;
            for (ci, &(cl, cr)) in cols.iter().enumerate() {
                let ov = cr.min(seg_r) - cl.max(seg_l);
                if ov > best_overlap {
                    best_overlap = ov;
                    best_ci = ci;
                }
            }
            if best_overlap <= 0.0 {
                let mut min_dist = f32::MAX;
                for (ci, &(cl, cr)) in cols.iter().enumerate() {
                    let ccx = (cl + cr) * 0.5;
                    let d = (seg_cx - ccx).abs();
                    if d < min_dist {
                        min_dist = d;
                        best_ci = ci;
                    }
                }
            }

            append_word(&mut cells[best_ci], &seg.text, is_cjk);
        }
        if cells.iter().any(|c| !c.trim().is_empty()) {
            grid.push(cells);
        }
    }

    // Strip any completely empty columns
    let non_empty_cols: Vec<usize> = (0..num_cols)
        .filter(|&c| grid.iter().any(|r| !r[c].trim().is_empty()))
        .collect();
    if non_empty_cols.len() < 2 {
        return None;
    }

    let cleaned: Vec<Vec<String>> = grid
        .into_iter()
        .map(|r| {
            non_empty_cols
                .iter()
                .map(|&c| r[c].trim().to_string())
                .collect()
        })
        .collect();

    if cleaned.len() < 2 {
        return None;
    }

    let has_header = infer_table_has_header(&cleaned, Some(rows));
    Some((has_header, cleaned))
}

/// Heuristic: determine if Row 0 acts as a column header vs a regular data/key-value row.
fn infer_table_has_header(grid: &[Vec<String>], visual_rows: Option<&[VisualRow]>) -> bool {
    if grid.len() < 3 {
        return false;
    }
    let row0 = &grid[0];
    let row0_non_empty = row0.iter().filter(|c| !c.is_empty()).count();
    if row0_non_empty < 2 {
        return false;
    }

    // Classic table pattern: Row 0 contains pure text labels (no digits),
    // while subsequent rows contain numeric values (quantities, prices, percentages, levels).
    let row0_has_digits = row0
        .iter()
        .any(|c| c.chars().any(|ch| ch.is_ascii_digit()));
    let body_has_digits = grid[1..]
        .iter()
        .any(|r| r.iter().any(|c| c.chars().any(|ch| ch.is_ascii_digit())));
    if !row0_has_digits && body_has_digits {
        return true;
    }

    // Or there is a noticeably larger visual gap right below Row 0 (header underline/divider)
    if let Some(vrows) = visual_rows {
        if vrows.len() >= 3 {
            let gap0 = (vrows[1].y_min - vrows[0].y_max).max(0.0);
            let mut body_gaps: Vec<f32> = vrows
                .windows(2)
                .skip(1)
                .map(|w| (w[1].y_min - w[0].y_max).max(0.0))
                .collect();
            if !body_gaps.is_empty() {
                body_gaps.sort_by(|a, b| a.total_cmp(b));
                let med_gap = body_gaps[body_gaps.len() / 2];
                if gap0 > med_gap * 1.35 + 3.0 {
                    return true;
                }
            }
        }
    }

    false
}

/// Parse plain text (e.g. from Vision LLM, Clipboard Translate, or Dashboard Sandbox)
/// into a `FormattedContent::Table`, `FormattedContent::List`, or `FormattedContent::Plain`.
pub fn parse_structured_text(text: &str) -> FormattedContent {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.len() < 2 {
        return FormattedContent::Plain;
    }

    // 1. Markdown pipe table (`| Col1 | Col2 |`)
    if let Some(table) = parse_markdown_table(&lines) {
        return table;
    }

    // 2. Tab-separated table (e.g. copied from Excel / Google Sheets / web tables)
    let tab_rows: Vec<Vec<String>> = lines
        .iter()
        .map(|l| l.split('\t').map(|c| c.trim().to_string()).collect())
        .collect();
    let tab_multi = tab_rows.iter().filter(|r| r.len() >= 2).count();
    if tab_multi >= 2 && tab_multi * 2 >= tab_rows.len() {
        let max_cols = tab_rows.iter().map(|r| r.len()).max().unwrap_or(0);
        if (2..=8).contains(&max_cols) {
            let norm: Vec<Vec<String>> = tab_rows
                .into_iter()
                .map(|mut r| {
                    r.resize(max_cols, String::new());
                    r
                })
                .collect();
            let has_header = infer_table_has_header(&norm, None);
            return FormattedContent::Table {
                has_header,
                rows: norm,
            };
        }
    }

    // 3. Multi-space aligned table (`Item   Qty   Price` with >= 2 spaces between columns)
    let space_rows: Vec<Vec<String>> = lines
        .iter()
        .map(|l| split_multi_spaces(l))
        .collect();
    let space_multi = space_rows.iter().filter(|r| r.len() >= 2).count();
    if space_multi >= 2 && space_multi == space_rows.len() {
        let first_len = space_rows[0].len();
        if (2..=6).contains(&first_len) && space_rows.iter().all(|r| r.len() == first_len) {
            let has_header = infer_table_has_header(&space_rows, None);
            return FormattedContent::Table {
                has_header,
                rows: space_rows,
            };
        }
    }

    // 4. Bulleted or numbered list
    let owned_lines: Vec<String> = lines.iter().map(|s| (*s).to_string()).collect();
    if let Some(items) = detect_list_from_lines(&owned_lines, false, true) {
        return FormattedContent::List { items };
    }

    FormattedContent::Plain
}

fn parse_markdown_table(lines: &[&str]) -> Option<FormattedContent> {
    let pipe_lines: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|l| l.contains('|'))
        .collect();
    if pipe_lines.len() < 2 || pipe_lines.len() * 2 < lines.len() {
        return None;
    }

    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut saw_separator = false;

    for (idx, line) in pipe_lines.iter().enumerate() {
        let stripped = line.trim().trim_start_matches('|').trim_end_matches('|');
        let cells: Vec<String> = stripped.split('|').map(|c| c.trim().to_string()).collect();
        if cells.len() < 2 {
            continue;
        }
        // Detect Markdown separator row like `--- | :---: | ---:`
        let is_sep = cells.iter().all(|c| {
            !c.is_empty()
                && c.chars()
                    .all(|ch| ch == '-' || ch == ':' || ch == '=' || ch.is_whitespace())
        });
        if is_sep {
            if idx == 1 {
                saw_separator = true;
            }
            continue;
        }
        rows.push(cells);
    }

    if rows.len() < 2 {
        return None;
    }
    let max_cols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    if !(2..=8).contains(&max_cols) {
        return None;
    }
    for r in &mut rows {
        r.resize(max_cols, String::new());
    }
    let has_header = saw_separator || infer_table_has_header(&rows, None);
    Some(FormattedContent::Table { has_header, rows })
}

fn split_multi_spaces(line: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut space_run = 0usize;

    for ch in line.chars() {
        if ch == ' ' {
            space_run += 1;
        } else {
            if space_run >= 2 && !cur.trim().is_empty() {
                parts.push(cur.trim().to_string());
                cur.clear();
            } else if space_run == 1 && !cur.is_empty() {
                cur.push(' ');
            }
            space_run = 0;
            cur.push(ch);
        }
    }
    if !cur.trim().is_empty() {
        parts.push(cur.trim().to_string());
    }
    parts
}

/// Detect a bulleted or numbered list from ordered lines, merging wrapped continuation lines cleanly.
fn detect_list_from_lines(
    lines: &[String],
    is_cjk: bool,
    merge_wrapped: bool,
) -> Option<Vec<ListItem>> {
    if lines.len() < 2 {
        return None;
    }

    let parsed: Vec<Option<(String, String)>> =
        lines.iter().map(|l| extract_list_marker(l)).collect();
    let marker_count = parsed.iter().filter(|p| p.is_some()).count();

    if marker_count < 2 {
        return None;
    }

    let mut items: Vec<ListItem> = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        if let Some((marker, body)) = &parsed[idx] {
            items.push(ListItem {
                marker: marker.clone(),
                text: body.clone(),
            });
        } else if items.is_empty() {
            // Optional lead title right above a list (e.g. "Quest Objectives:")
            items.push(ListItem {
                marker: String::new(),
                text: line.trim().to_string(),
            });
        } else if merge_wrapped {
            // Continuation of previous list item
            if let Some(last) = items.last_mut() {
                append_word(&mut last.text, line.trim(), is_cjk);
            }
        } else {
            items.push(ListItem {
                marker: String::new(),
                text: line.trim().to_string(),
            });
        }
    }

    if items.len() >= 2 {
        Some(items)
    } else {
        None
    }
}

/// Extract a leading bullet or numbered list marker, returning `(normalized_marker, remaining_text)`.
pub fn extract_list_marker(line: &str) -> Option<(String, String)> {
    let s = line.trim();
    if s.is_empty() {
        return None;
    }

    // 1. Unordered symbolic bullets (e.g. "• Item", "▪ Item", "► Item", "✓ Item", "→ Item")
    const UNICODE_BULLETS: &[char] = &[
        '•', '·', '▪', '▫', '▸', '▹', '►', '‣', '◦', '○', '●', '■', '□', '☑', '☐', '✓', '✔',
        '→', '➤', '➢', '★', '☆', '◆', '◇', '※',
    ];
    let mut chars = s.chars();
    let first = chars.next()?;
    if UNICODE_BULLETS.contains(&first) {
        let rest = chars.as_str().trim();
        if !rest.is_empty() {
            let marker = if matches!(first, '✓' | '✔' | '☑' | '☐' | '□' | '★' | '→') {
                first.to_string()
            } else {
                "•".to_string()
            };
            return Some((marker, rest.to_string()));
        }
    }

    // 2. ASCII dash / star / plus bullets (`- item`, `* item`, `+ item` — must be followed by space)
    if matches!(first, '-' | '*' | '+') {
        let after = chars.as_str();
        if after.starts_with(' ') || after.starts_with('\t') {
            let rest = after.trim();
            if !rest.is_empty() {
                return Some(("•".to_string(), rest.to_string()));
            }
        }
    }

    // 3. Circled numbers ①..⑳
    if ('①'..='⑳').contains(&first) {
        let rest = chars.as_str().trim();
        if !rest.is_empty() {
            let num = (first as u32) - ('①' as u32) + 1;
            return Some((format!("{num}."), rest.to_string()));
        }
    }

    // 4. Numbered markers: `1. text`, `12) text`, `(1) text`
    if let Some(after_open) = s.strip_prefix('(') {
        if let Some(close_idx) = after_open.find(')') {
            let inside = &after_open[..close_idx];
            if !inside.is_empty()
                && inside.len() <= 3
                && inside.chars().all(|c| c.is_ascii_digit())
            {
                let rest = after_open[close_idx + 1..].trim();
                if !rest.is_empty() {
                    return Some((format!("{inside}."), rest.to_string()));
                }
            }
        }
    }

    let digit_len = s.bytes().take_while(|b| b.is_ascii_digit()).count();
    if (1..=3).contains(&digit_len) {
        let after_digits = &s[digit_len..];
        if let Some(delim) = after_digits.chars().next() {
            if matches!(delim, '.' | ')' | '、' | '．') {
                let after_delim = &after_digits[delim.len_utf8()..];
                if after_delim.starts_with(' ')
                    || after_delim.starts_with('\t')
                    || matches!(delim, '、' | '．')
                {
                    let rest = after_delim.trim();
                    if !rest.is_empty() {
                        return Some((format!("{}.", &s[..digit_len]), rest.to_string()));
                    }
                }
            }
        }
    }

    None
}

/// Format a table into a cleanly aligned plain-text representation for clipboard & history.
pub fn format_table_plain(rows: &[Vec<String>]) -> String {
    if rows.is_empty() {
        return String::new();
    }
    let num_cols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    let mut col_widths = vec![0usize; num_cols];
    for row in rows {
        for (c, cell) in row.iter().enumerate() {
            col_widths[c] = col_widths[c].max(cell.chars().count().min(32));
        }
    }

    let mut out = String::new();
    for (r_idx, row) in rows.iter().enumerate() {
        if r_idx > 0 {
            out.push('\n');
        }
        for (c, &col_w) in col_widths.iter().enumerate().take(num_cols) {
            let cell = row.get(c).map(|s| s.as_str()).unwrap_or("");
            if c > 0 {
                out.push_str("  |  ");
            }
            out.push_str(cell);
            if c + 1 < num_cols {
                let len = cell.chars().count();
                if len < col_w {
                    for _ in 0..(col_w - len) {
                        out.push(' ');
                    }
                }
            }
        }
    }
    out
}

/// Format a list into clean plain-text lines for clipboard & history.
pub fn format_list_plain(items: &[ListItem]) -> String {
    let mut out = String::new();
    for (idx, item) in items.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        if item.marker.is_empty() {
            out.push_str(&item.text);
        } else {
            out.push_str(&item.marker);
            out.push(' ');
            out.push_str(&item.text);
        }
    }
    out
}

/// Check if a table column is predominantly numeric (for crisp right-alignment in UI).
pub fn is_numeric_column(rows: &[Vec<String>], col_idx: usize, skip_first_row: bool) -> bool {
    let start = if skip_first_row { 1 } else { 0 };
    let mut non_empty = 0usize;
    let mut numeric = 0usize;
    for row in rows.iter().skip(start) {
        if let Some(cell) = row.get(col_idx) {
            let t = cell.trim();
            if t.is_empty() {
                continue;
            }
            non_empty += 1;
            let has_digit = t.chars().any(|c| c.is_ascii_digit());
            let mostly_num = t.chars().all(|c| {
                c.is_ascii_digit()
                    || matches!(
                        c,
                        '.' | ',' | '%' | '$' | '€' | '¥' | '£' | '+' | '-' | '/' | ':' | 'x' | 'X' | 'G' | 'g' | 'k' | 'K' | 'M' | ' '
                    )
            });
            if has_digit && mostly_num {
                numeric += 1;
            }
        }
    }
    non_empty > 0 && numeric * 2 >= non_empty
}

fn append_word(buf: &mut String, word: &str, is_cjk: bool) {
    let trimmed = word.trim();
    if trimmed.is_empty() {
        return;
    }
    if buf.is_empty() {
        buf.push_str(trimmed);
        return;
    }
    if is_cjk {
        let prev_ascii = buf.chars().last().is_some_and(|c| c.is_ascii_alphanumeric());
        let next_ascii = trimmed
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric());
        if prev_ascii && next_ascii {
            buf.push(' ');
        }
        buf.push_str(trimmed);
    } else {
        buf.push(' ');
        buf.push_str(trimmed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ocr::OcrWordBox;

    fn mk_word(text: &str, x: f32, y: f32, w: f32, h: f32) -> OcrWordBox {
        OcrWordBox {
            text: text.into(),
            x,
            y,
            w,
            h,
        }
    }

    fn mk_line(words: Vec<OcrWordBox>) -> OcrLineBox {
        let text = words
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let x = words.iter().map(|w| w.x).fold(f32::MAX, f32::min);
        let y = words.iter().map(|w| w.y).fold(f32::MAX, f32::min);
        let r = words.iter().map(|w| w.x + w.w).fold(0.0_f32, f32::max);
        let b = words.iter().map(|w| w.y + w.h).fold(0.0_f32, f32::max);
        OcrLineBox {
            text,
            words,
            x,
            y,
            w: (r - x).max(1.0),
            h: (b - y).max(1.0),
        }
    }

    #[test]
    fn test_ocr_table_detection_separate_and_split_lines() {
        // Simulates a 3-column RPG shop screenshot:
        // Row 0: Item          Qty    Price
        // Row 1: Iron Sword    2      150G
        // Row 2: Health Potion 5      40G
        let lines = vec![
            mk_line(vec![
                mk_word("Item", 10.0, 10.0, 40.0, 16.0),
                mk_word("Qty", 180.0, 10.0, 30.0, 16.0),
                mk_word("Price", 260.0, 10.0, 44.0, 16.0),
            ]),
            mk_line(vec![
                mk_word("Iron", 10.0, 38.0, 34.0, 16.0),
                mk_word("Sword", 49.0, 38.0, 48.0, 16.0),
            ]),
            mk_line(vec![mk_word("2", 190.0, 38.0, 12.0, 16.0)]),
            mk_line(vec![mk_word("150G", 265.0, 38.0, 40.0, 16.0)]),
            mk_line(vec![
                mk_word("Health", 10.0, 66.0, 50.0, 16.0),
                mk_word("Potion", 65.0, 66.0, 50.0, 16.0),
                mk_word("5", 190.0, 66.0, 12.0, 16.0),
                mk_word("40G", 272.0, 66.0, 32.0, 16.0),
            ]),
        ];

        let layout = analyze_ocr_layout(&lines, false, true);
        match layout {
            DetectedLayout::Table { has_header, rows } => {
                assert!(has_header);
                assert_eq!(rows.len(), 3);
                assert_eq!(rows[0], vec!["Item", "Qty", "Price"]);
                assert_eq!(rows[1], vec!["Iron Sword", "2", "150G"]);
                assert_eq!(rows[2], vec!["Health Potion", "5", "40G"]);
                assert!(!is_numeric_column(&rows, 0, true));
                assert!(is_numeric_column(&rows, 1, true));
                assert!(is_numeric_column(&rows, 2, true));
            }
            other => panic!("Expected Table layout, got: {other:?}"),
        }
    }

    #[test]
    fn test_ocr_list_detection_with_wrapped_lines() {
        let lines = vec![
            mk_line(vec![
                mk_word("•", 10.0, 10.0, 8.0, 16.0),
                mk_word("Unlock", 24.0, 10.0, 50.0, 16.0),
                mk_word("the", 78.0, 10.0, 24.0, 16.0),
                mk_word("gate", 106.0, 10.0, 34.0, 16.0),
            ]),
            mk_line(vec![
                mk_word("in", 24.0, 30.0, 16.0, 16.0),
                mk_word("the", 44.0, 30.0, 24.0, 16.0),
                mk_word("tower", 72.0, 30.0, 42.0, 16.0),
            ]),
            mk_line(vec![
                mk_word("•", 10.0, 56.0, 8.0, 16.0),
                mk_word("Defeat", 24.0, 56.0, 48.0, 16.0),
                mk_word("the", 76.0, 56.0, 24.0, 16.0),
                mk_word("boss", 104.0, 56.0, 34.0, 16.0),
            ]),
        ];

        let layout = analyze_ocr_layout(&lines, false, true);
        match layout {
            DetectedLayout::List { items } => {
                assert_eq!(items.len(), 2);
                assert_eq!(items[0].marker, "•");
                assert_eq!(items[0].text, "Unlock the gate in the tower");
                assert_eq!(items[1].marker, "•");
                assert_eq!(items[1].text, "Defeat the boss");
            }
            other => panic!("Expected List layout, got: {other:?}"),
        }
    }

    #[test]
    fn test_parse_markdown_and_tsv_tables() {
        let md = "| Item | Qty | Price |\n| --- | :---: | ---: |\n| Iron Sword | 2 | 150G |\n| Potion | 5 | 40G |";
        assert_eq!(
            parse_structured_text(md),
            FormattedContent::Table {
                has_header: true,
                rows: vec![
                    vec!["Item".into(), "Qty".into(), "Price".into()],
                    vec!["Iron Sword".into(), "2".into(), "150G".into()],
                    vec!["Potion".into(), "5".into(), "40G".into()],
                ],
            }
        );

        let tsv = "HP\t1200\nAttack\t340\nDefense\t215";
        assert_eq!(
            parse_structured_text(tsv),
            FormattedContent::Table {
                has_header: false,
                rows: vec![
                    vec!["HP".into(), "1200".into()],
                    vec!["Attack".into(), "340".into()],
                    vec!["Defense".into(), "215".into()],
                ],
            }
        );
    }

    #[test]
    fn test_normal_prose_stays_prose() {
        let lines = vec![
            mk_line(vec![
                mk_word("The", 10.0, 10.0, 28.0, 16.0),
                mk_word("ancient", 42.0, 10.0, 52.0, 16.0),
                mk_word("dragon", 98.0, 10.0, 48.0, 16.0),
            ]),
            mk_line(vec![
                mk_word("sleeps", 10.0, 32.0, 44.0, 16.0),
                mk_word("beneath", 58.0, 32.0, 56.0, 16.0),
                mk_word("the", 118.0, 32.0, 24.0, 16.0),
                mk_word("mountain.", 146.0, 32.0, 68.0, 16.0),
            ]),
        ];

        assert_eq!(
            analyze_ocr_layout(&lines, false, true),
            DetectedLayout::Prose("The ancient dragon sleeps beneath the mountain.".into())
        );
    }
}
