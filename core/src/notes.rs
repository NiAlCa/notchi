//! Notas rápidas en Markdown: modelo de `notes.json`, parser ligero de
//! bloques e inline spans (`**negrita**`, `*cursiva*`, `` `código` ``,
//! `~~tachado~~`, `[enlace](url)`, encabezados, listas, casillas `- [ ]` y
//! citas `> `), y alternado de casillas por línea.

use serde::{Deserialize, Serialize};

pub const VERSION: u32 = 1;
pub const MAX_NOTES: usize = 50;
pub const MAX_BODY: usize = 8_000;
pub const MAX_TITLE: usize = 60;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub id: u64,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub updated_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notes {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub items: Vec<Note>,
    #[serde(default)]
    pub next_id: u64,
}

impl Default for Notes {
    fn default() -> Self {
        Self {
            version: VERSION,
            items: Vec::new(),
            next_id: 1,
        }
    }
}

/// Título corto derivado de la primera línea no vacía del cuerpo.
pub fn derive_title(body: &str) -> String {
    let first = body
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let stripped = first
        .trim_start_matches('#')
        .trim_start_matches('>')
        .trim_start_matches("- [ ] ")
        .trim_start_matches("- [x] ")
        .trim_start_matches("- [X] ")
        .trim_start_matches("- ")
        .trim_start_matches("* ")
        .trim();
    if stripped.is_empty() {
        return crate::t!("Nota", "Note").to_string();
    }
    stripped.chars().take(MAX_TITLE).collect()
}

fn clamp_body(s: &str) -> String {
    match s.char_indices().nth(MAX_BODY) {
        Some((at, _)) => s[..at].to_string(),
        None => s.to_string(),
    }
}

impl Notes {
    pub fn add(&mut self, body: &str, now: i64) -> Option<u64> {
        if self.items.len() >= MAX_NOTES {
            return None;
        }
        let body = clamp_body(body);
        let id = self.next_id.max(1);
        self.next_id = id + 1;
        let title = derive_title(&body);
        self.items.insert(
            0,
            Note {
                id,
                title,
                body,
                updated_at: now,
            },
        );
        Some(id)
    }

    pub fn get(&self, id: u64) -> Option<&Note> {
        self.items.iter().find(|n| n.id == id)
    }

    pub fn update_body(&mut self, id: u64, body: &str, now: i64) -> bool {
        let Some(n) = self.items.iter_mut().find(|n| n.id == id) else {
            return false;
        };
        n.body = clamp_body(body);
        n.title = derive_title(&n.body);
        n.updated_at = now;
        true
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let before = self.items.len();
        self.items.retain(|n| n.id != id);
        self.items.len() != before
    }

    /// Alterna `- [ ]` ↔ `- [x]` en la línea `line_idx` de la nota `id`.
    pub fn toggle_checkbox(&mut self, id: u64, line_idx: usize, now: i64) -> bool {
        let Some(n) = self.items.iter_mut().find(|n| n.id == id) else {
            return false;
        };
        let Some(updated) = toggle_checkbox_in_text(&n.body, line_idx) else {
            return false;
        };
        n.body = updated;
        n.title = derive_title(&n.body);
        n.updated_at = now;
        true
    }

    pub fn sanitize(&mut self) {
        let mut ids = std::collections::HashSet::new();
        let mut next = self.next_id.max(1);
        for n in &self.items {
            next = next.max(n.id.saturating_add(1));
        }
        self.items.truncate(MAX_NOTES);
        for n in &mut self.items {
            n.body = clamp_body(&n.body);
            n.title = derive_title(&n.body);
            if n.id == 0 || !ids.insert(n.id) {
                n.id = next;
                next += 1;
                ids.insert(n.id);
            }
        }
        self.next_id = next;
        self.version = VERSION;
    }
}

/// Alterna una casilla Markdown en la línea indicada (0-indexada).
pub fn toggle_checkbox_in_text(src: &str, line_idx: usize) -> Option<String> {
    let mut lines: Vec<String> = src.split('\n').map(str::to_string).collect();
    let line = lines.get_mut(line_idx)?;
    let trimmed = line.trim_start();
    let indent_len = line.len() - trimmed.len();
    let replaced = if let Some(rest) = trimmed.strip_prefix("- [ ] ").or_else(|| trimmed.strip_prefix("* [ ] ")) {
        format!("{}- [x] {rest}", &line[..indent_len])
    } else if let Some(rest) = trimmed
        .strip_prefix("- [x] ")
        .or_else(|| trimmed.strip_prefix("- [X] "))
        .or_else(|| trimmed.strip_prefix("* [x] "))
        .or_else(|| trimmed.strip_prefix("* [X] "))
    {
        format!("{}- [ ] {rest}", &line[..indent_len])
    } else {
        return None;
    };
    *line = replaced;
    Some(lines.join("\n"))
}

// ---------------------------------------------------------------- Markdown

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MdStyle {
    Plain,
    Bold,
    Italic,
    Code,
    Strike,
    Link,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MdSpan {
    pub text: String,
    pub style: MdStyle,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MdBlock {
    Heading {
        level: u8,
        spans: Vec<MdSpan>,
    },
    Bullet {
        spans: Vec<MdSpan>,
    },
    Ordered {
        num: u32,
        spans: Vec<MdSpan>,
    },
    Checkbox {
        line_idx: usize,
        checked: bool,
        spans: Vec<MdSpan>,
    },
    Quote {
        spans: Vec<MdSpan>,
    },
    CodeLine(String),
    Rule,
    Paragraph {
        spans: Vec<MdSpan>,
    },
    Blank,
}

/// Convierte un texto Markdown en una secuencia de bloques ligeros.
pub fn parse_markdown(src: &str) -> Vec<MdBlock> {
    let mut blocks = Vec::new();
    let mut in_code = false;

    for (line_idx, raw) in src.split('\n').enumerate() {
        let line = raw.trim_end_matches('\r');
        let trimmed = line.trim();

        if trimmed.starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            blocks.push(MdBlock::CodeLine(line.to_string()));
            continue;
        }
        if trimmed.is_empty() {
            blocks.push(MdBlock::Blank);
            continue;
        }
        if trimmed == "---" || trimmed == "***" || trimmed == "___" {
            blocks.push(MdBlock::Rule);
            continue;
        }
        if let Some((level, rest)) = parse_heading(trimmed) {
            blocks.push(MdBlock::Heading {
                level,
                spans: parse_inline(rest),
            });
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("- [ ] ").or_else(|| trimmed.strip_prefix("* [ ] ")) {
            blocks.push(MdBlock::Checkbox {
                line_idx,
                checked: false,
                spans: parse_inline(rest),
            });
            continue;
        }
        if let Some(rest) = trimmed
            .strip_prefix("- [x] ")
            .or_else(|| trimmed.strip_prefix("- [X] "))
            .or_else(|| trimmed.strip_prefix("* [x] "))
            .or_else(|| trimmed.strip_prefix("* [X] "))
        {
            blocks.push(MdBlock::Checkbox {
                line_idx,
                checked: true,
                spans: parse_inline(rest),
            });
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) {
            blocks.push(MdBlock::Bullet {
                spans: parse_inline(rest),
            });
            continue;
        }
        if let Some((num, rest)) = parse_ordered_item(trimmed) {
            blocks.push(MdBlock::Ordered {
                num,
                spans: parse_inline(rest),
            });
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("> ").or_else(|| (trimmed == ">").then_some("")) {
            blocks.push(MdBlock::Quote {
                spans: parse_inline(rest),
            });
            continue;
        }
        blocks.push(MdBlock::Paragraph {
            spans: parse_inline(trimmed),
        });
    }
    blocks
}

fn parse_heading(s: &str) -> Option<(u8, &str)> {
    let hashes = s.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = s[hashes..].strip_prefix(' ')?;
    Some((hashes as u8, rest.trim()))
}

fn parse_ordered_item(s: &str) -> Option<(u32, &str)> {
    let digits = s.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits == 0 || digits > 6 {
        return None;
    }
    let rest = s[digits..].strip_prefix(". ")?;
    let num: u32 = s[..digits].parse().ok()?;
    Some((num, rest))
}

/// Devuelve el siguiente número de lista ordenada según la última línea de `body`.
pub fn next_ordered_number(body: &str) -> u32 {
    body.lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .and_then(parse_ordered_item)
        .map(|(n, _)| n.saturating_add(1))
        .unwrap_or(1)
}

/// Quita el prefijo de bloque Markdown actual de `input` (si lo tiene).
fn strip_block_prefix(s: &str) -> &str {
    let trimmed = s.trim_start();
    if let Some(rest) = trimmed
        .strip_prefix("- [ ] ")
        .or_else(|| trimmed.strip_prefix("- [x] "))
        .or_else(|| trimmed.strip_prefix("- [X] "))
        .or_else(|| trimmed.strip_prefix("* [ ] "))
        .or_else(|| trimmed.strip_prefix("* [x] "))
        .or_else(|| trimmed.strip_prefix("* [X] "))
        .or_else(|| trimmed.strip_prefix("- "))
        .or_else(|| trimmed.strip_prefix("* "))
        .or_else(|| trimmed.strip_prefix("> "))
    {
        return rest;
    }
    if let Some((_, rest)) = parse_heading(trimmed) {
        return rest;
    }
    if let Some((_, rest)) = parse_ordered_item(trimmed) {
        return rest;
    }
    trimmed
}

/// Aplica o sustituye el prefijo de bloque Markdown en la línea que se edita.
/// Si ya tenía exactamente `prefix`, lo quita (toggle).
pub fn set_line_prefix(input: &str, prefix: &str) -> String {
    let trimmed = input.trim_start();
    if let Some(rest) = trimmed.strip_prefix(prefix) {
        return rest.to_string();
    }
    let body = strip_block_prefix(input);
    format!("{prefix}{body}")
}

/// Envuelve el texto actual con marcadores en línea (`**`, `*`, `` ` ``).
/// Si el campo está vacío, deja los marcadores listos.
pub fn wrap_inline(input: &str, marker: &str) -> String {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        format!("{marker}{marker}")
    } else {
        format!("{marker}{trimmed}{marker}")
    }
}

/// Rango de bytes `[start, end)` de la línea donde está `cursor` (sin incluir `\n`).
pub fn line_bounds(text: &str, cursor: usize) -> (usize, usize) {
    let c = cursor.min(text.len());
    let start = text[..c].rfind('\n').map_or(0, |p| p + 1);
    let end = text[c..].find('\n').map_or(text.len(), |p| c + p);
    (start, end)
}

/// Ajusta `cursor` al límite de carácter UTF-8 anterior.
pub fn prev_char_boundary(text: &str, cursor: usize) -> usize {
    let c = cursor.min(text.len());
    if c == 0 {
        return 0;
    }
    text[..c].char_indices().next_back().map_or(0, |(i, _)| i)
}

/// Ajusta `cursor` al límite de carácter UTF-8 siguiente.
pub fn next_char_boundary(text: &str, cursor: usize) -> usize {
    let c = cursor.min(text.len());
    if c >= text.len() {
        return text.len();
    }
    text[c..].chars().next().map_or(text.len(), |ch| c + ch.len_utf8())
}

/// Mueve el cursor una línea arriba o abajo conservando la columna en caracteres.
pub fn move_vertical(text: &str, cursor: usize, up: bool) -> usize {
    let (ls, le) = line_bounds(text, cursor);
    let col = text[ls..cursor.min(text.len())].chars().count();
    let (ts, te) = if up {
        if ls == 0 {
            return 0;
        }
        line_bounds(text, ls - 1)
    } else {
        if le >= text.len() {
            return text.len();
        }
        line_bounds(text, le + 1)
    };
    let target = &text[ts..te];
    target
        .char_indices()
        .nth(col)
        .map_or(te, |(off, _)| ts + off)
}

/// Siguiente número de lista ordenada mirando la línea anterior a `cursor`.
pub fn next_ordered_before_cursor(text: &str, cursor: usize) -> u32 {
    let (ls, _) = line_bounds(text, cursor);
    if ls == 0 {
        return 1;
    }
    let (ps, pe) = line_bounds(text, ls - 1);
    parse_ordered_item(text[ps..pe].trim())
        .map(|(n, _)| n.saturating_add(1))
        .unwrap_or(1)
}

/// Aplica o alterna un prefijo de bloque Markdown en la línea actual del cursor.
pub fn apply_prefix_at_cursor(text: &str, cursor: usize, prefix: &str) -> (String, usize) {
    let c = cursor.min(text.len());
    let (ls, le) = line_bounds(text, c);
    let line = &text[ls..le];
    let updated = set_line_prefix(line, prefix);
    let delta = updated.len() as isize - line.len() as isize;
    let mut out = String::with_capacity(text.len() + delta.max(0) as usize);
    out.push_str(&text[..ls]);
    out.push_str(&updated);
    out.push_str(&text[le..]);
    let new_cursor = (c as isize + delta).clamp(ls as isize, (ls + updated.len()) as isize) as usize;
    (out, new_cursor)
}

/// Inserta un par de marcadores en línea (`**`, `*`, `` ` ``) en `cursor`
/// y deja el cursor en medio.
pub fn insert_inline_pair(text: &str, cursor: usize, marker: &str) -> (String, usize) {
    let c = cursor.min(text.len());
    let mut out = String::with_capacity(text.len() + marker.len() * 2);
    out.push_str(&text[..c]);
    out.push_str(marker);
    out.push_str(marker);
    out.push_str(&text[c..]);
    (out, c + marker.len())
}

/// Inserta un separador horizontal `---` tras la línea actual.
pub fn insert_rule_after_line(text: &str, cursor: usize) -> (String, usize) {
    let (_, le) = line_bounds(text, cursor);
    let mut out = String::with_capacity(text.len() + 6);
    out.push_str(&text[..le]);
    out.push_str("\n---\n");
    let new_cursor = out.len();
    out.push_str(&text[le..]);
    (out, new_cursor)
}

fn push_span(out: &mut Vec<MdSpan>, text: &str, style: MdStyle) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = out.last_mut() {
        if last.style == style {
            last.text.push_str(text);
            return;
        }
    }
    out.push(MdSpan {
        text: text.to_string(),
        style,
    });
}

/// Analiza formato en línea: `**negrita**`, `*cursiva*`, `` `código` ``,
/// `~~tachado~~` y `[texto](url)`.
pub fn parse_inline(s: &str) -> Vec<MdSpan> {
    let mut out = Vec::new();
    let mut i = 0;
    let bytes = s.as_bytes();
    let mut plain_start = 0;

    while i < bytes.len() {
        // `código`
        if bytes[i] == b'`' {
            if let Some(end) = s[i + 1..].find('`') {
                push_span(&mut out, &s[plain_start..i], MdStyle::Plain);
                push_span(&mut out, &s[i + 1..i + 1 + end], MdStyle::Code);
                i = i + 1 + end + 1;
                plain_start = i;
                continue;
            }
        }
        // **negrita**
        if s[i..].starts_with("**") {
            if let Some(end) = s[i + 2..].find("**") {
                push_span(&mut out, &s[plain_start..i], MdStyle::Plain);
                push_span(&mut out, &s[i + 2..i + 2 + end], MdStyle::Bold);
                i = i + 2 + end + 2;
                plain_start = i;
                continue;
            }
        }
        // ~~tachado~~
        if s[i..].starts_with("~~") {
            if let Some(end) = s[i + 2..].find("~~") {
                push_span(&mut out, &s[plain_start..i], MdStyle::Plain);
                push_span(&mut out, &s[i + 2..i + 2 + end], MdStyle::Strike);
                i = i + 2 + end + 2;
                plain_start = i;
                continue;
            }
        }
        // *cursiva*
        if bytes[i] == b'*' && !s[i..].starts_with("**") {
            if let Some(end) = s[i + 1..].find('*') {
                if end > 0 {
                    push_span(&mut out, &s[plain_start..i], MdStyle::Plain);
                    push_span(&mut out, &s[i + 1..i + 1 + end], MdStyle::Italic);
                    i = i + 1 + end + 1;
                    plain_start = i;
                    continue;
                }
            }
        }
        // [texto](url)
        if bytes[i] == b'[' {
            if let Some(mid) = s[i + 1..].find("](") {
                let url_start = i + 1 + mid + 2;
                if let Some(end) = s[url_start..].find(')') {
                    push_span(&mut out, &s[plain_start..i], MdStyle::Plain);
                    push_span(&mut out, &s[i + 1..i + 1 + mid], MdStyle::Link);
                    i = url_start + end + 1;
                    plain_start = i;
                    continue;
                }
            }
        }
        // Avanzar al siguiente carácter UTF-8 válido.
        let ch_len = s[i..].chars().next().map_or(1, char::len_utf8);
        i += ch_len;
    }
    push_span(&mut out, &s[plain_start..], MdStyle::Plain);
    out
}

/// Texto plano de una lista de spans (útil para medir y dibujar rápido).
pub fn spans_plain_text(spans: &[MdSpan]) -> String {
    let mut s = String::new();
    for sp in spans {
        s.push_str(&sp.text);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_headings_lists_checkboxes_quotes_and_code() {
        let md = "# Título\n- [ ] Pendiente\n- [x] Hecho\n- Item\n> Cita\n```\nlet x = 1;\n```\n---\nHola **mundo**";
        let blocks = parse_markdown(md);
        assert_eq!(blocks.len(), 8);
        assert_eq!(
            blocks[0],
            MdBlock::Heading {
                level: 1,
                spans: vec![MdSpan {
                    text: "Título".into(),
                    style: MdStyle::Plain
                }]
            }
        );
        assert!(matches!(blocks[1], MdBlock::Checkbox { line_idx: 1, checked: false, .. }));
        assert!(matches!(blocks[2], MdBlock::Checkbox { line_idx: 2, checked: true, .. }));
        assert!(matches!(blocks[3], MdBlock::Bullet { .. }));
        assert!(matches!(blocks[4], MdBlock::Quote { .. }));
        assert_eq!(blocks[5], MdBlock::CodeLine("let x = 1;".into()));
        assert_eq!(blocks[6], MdBlock::Rule);
        assert_eq!(
            blocks[7],
            MdBlock::Paragraph {
                spans: vec![
                    MdSpan {
                        text: "Hola ".into(),
                        style: MdStyle::Plain
                    },
                    MdSpan {
                        text: "mundo".into(),
                        style: MdStyle::Bold
                    },
                ]
            }
        );
    }

    #[test]
    fn parses_inline_styles() {
        let spans = parse_inline("a *b* `c` ~~d~~ [e](https://example.com)");
        assert_eq!(
            spans,
            vec![
                MdSpan { text: "a ".into(), style: MdStyle::Plain },
                MdSpan { text: "b".into(), style: MdStyle::Italic },
                MdSpan { text: " ".into(), style: MdStyle::Plain },
                MdSpan { text: "c".into(), style: MdStyle::Code },
                MdSpan { text: " ".into(), style: MdStyle::Plain },
                MdSpan { text: "d".into(), style: MdStyle::Strike },
                MdSpan { text: " ".into(), style: MdStyle::Plain },
                MdSpan { text: "e".into(), style: MdStyle::Link },
            ]
        );
    }

    #[test]
    fn toggles_checkboxes_and_updates_title() {
        let mut n = Notes::default();
        let id = n.add("- [ ] Comprar pan\nDetalle", 10).unwrap();
        assert_eq!(n.get(id).unwrap().title, "Comprar pan");
        assert!(n.toggle_checkbox(id, 0, 20));
        assert!(n.get(id).unwrap().body.starts_with("- [x] Comprar pan"));
        assert!(n.toggle_checkbox(id, 0, 30));
        assert!(n.get(id).unwrap().body.starts_with("- [ ] Comprar pan"));
    }

    #[test]
    fn parses_ordered_lists_and_sugar_helpers() {
        let blocks = parse_markdown("1. Primero\n2. Segundo");
        assert_eq!(blocks.len(), 2);
        assert!(matches!(blocks[0], MdBlock::Ordered { num: 1, .. }));
        assert!(matches!(blocks[1], MdBlock::Ordered { num: 2, .. }));

        assert_eq!(next_ordered_number(""), 1);
        assert_eq!(next_ordered_number("1. Uno\n2. Dos"), 3);
        assert_eq!(next_ordered_number("Texto normal"), 1);

        assert_eq!(set_line_prefix("Hola", "# "), "# Hola");
        assert_eq!(set_line_prefix("# Hola", "## "), "## Hola");
        assert_eq!(set_line_prefix("# Hola", "# "), "Hola");
        assert_eq!(set_line_prefix("- [ ] Tarea", "1. "), "1. Tarea");
        assert_eq!(wrap_inline("clave", "**"), "**clave**");
        assert_eq!(wrap_inline("", "`"), "``");

        let (t, c) = apply_prefix_at_cursor("linea1\nlinea2", 9, "## ");
        assert_eq!(t, "linea1\n## linea2");
        assert_eq!(c, 12);
        let (t2, c2) = apply_prefix_at_cursor("1. a\nb", 6, "2. ");
        assert_eq!(t2, "1. a\n2. b");
        assert_eq!(next_ordered_before_cursor("1. a\nb", 6), 2);
        assert_eq!(c2, 9);
        assert_eq!(move_vertical("abcd\nef", 3, false), 7);
        assert_eq!(move_vertical("abcd\nef", 6, true), 1);
    }
}
