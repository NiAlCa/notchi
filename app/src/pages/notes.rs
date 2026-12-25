//! Página Notas (Markdown): notas rápidas guardadas en `notes.json`.
//! En modo Vista renderiza encabezados, listas (con y sin orden), casillas
//! `- [ ]`/`- [x]` (pulsables), citas, código, separadores y formato en línea.
//! En modo Editar ofrece edición libre multilínea con cursor, flechas,
//! pegado y barra "sugar" de botones rápidos que actúan sobre la línea actual.

use crate::commands::{Command, NotesCmd};
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::state::AppState;
use crate::ui::{wid, wid_n, CursorKind, KeyInput, PillStyle, Ui};
use notchi_core::geom::{palette, Color, Point, Rect};
use notchi_core::i18n::Text;
use notchi_core::notes::{
    apply_prefix_at_cursor, insert_inline_pair, insert_rule_after_line, line_bounds, move_vertical,
    next_char_boundary, next_ordered_before_cursor, parse_markdown, prev_char_boundary, spans_plain_text,
    MdBlock, MdStyle, MAX_BODY,
};
use notchi_core::textedit::Motion;

const EMPTY: Text = Text::new("Sin notas todavía", "No notes yet");
const NEW_NOTE: Text = Text::new("Nueva", "New");
const EDIT: Text = Text::new("Editar", "Edit");
const PREVIEW: Text = Text::new("Vista", "Preview");
const SURE: Text = Text::new("¿Seguro?", "Sure?");
const EDIT_EMPTY: Text = Text::new("Escribe libremente…", "Type freely…");

/// El amarillo ámbar de la página Notas.
pub const ACCENT: Color = Color::hex(0xFFD60A);
const LINK_COLOR: Color = Color::hex(0x64D2FF);
const CODE_COLOR: Color = Color::hex(0xFF9F0A);

const TOP_ROW: Rect = Rect::new(40.0, 36.0, 340.0, 18.0);
const CONTENT: Rect = Rect::new(40.0, 58.0, 340.0, 66.0);
const PILL_H: f32 = 18.0;
const LINE_H: f32 = 17.0;
const EDIT_LINE_H: f32 = 14.0;
const TEXT_SIZE: f32 = 11.0;
const HEADING_SIZE: f32 = 12.5;
const DELETE_ARM_S: f64 = 3.0;

#[derive(Debug, Default)]
pub struct NotesUi {
    /// Nota seleccionada por índice en `st.notes.items`.
    pub selected: usize,
    /// Desplazamiento vertical en líneas en modo Vista.
    pub scroll: usize,
    /// Desplazamiento vertical en líneas en modo Editar.
    pub edit_scroll: usize,
    /// Si está abierto el editor libre multilínea.
    pub editing: bool,
    /// Posición del cursor en bytes dentro de `note.body`.
    pub cursor: usize,
    /// Hasta cuándo un clic en borrar elimina la nota (0: no armado).
    pub del_armed_until: f64,
}

fn draw_spans(ui: &mut Ui, spans: &[notchi_core::notes::MdSpan], r: Rect, base_size: f32, base_color: Color) {
    let mut x = r.x;
    for sp in spans {
        if x >= r.right() {
            break;
        }
        let max_w = (r.right() - x).max(0.0);
        let (color, bg, strike, bold) = match sp.style {
            MdStyle::Plain => (base_color, None, false, false),
            MdStyle::Bold => (palette::TEXT, None, false, true),
            MdStyle::Italic => (base_color.mul_alpha(0.9), None, false, false),
            MdStyle::Code => (CODE_COLOR, Some(Color::white(0.08)), false, false),
            MdStyle::Strike => (palette::TEXT_FAINT, None, true, false),
            MdStyle::Link => (LINK_COLOR, None, false, false),
        };
        let mut st = TextStyle::new(base_size).color(color);
        if bold {
            st = st.weight(Weight::Semibold);
        }
        let (w, _) = ui.c.measure(&sp.text, &st, max_w);
        let span_r = Rect::new(x, r.y, w.min(max_w) + 2.0, r.h);
        if let Some(bg_c) = bg {
            ui.c.fill_rrect(Rect::new(x - 1.0, r.y + 1.5, w.min(max_w) + 2.0, r.h - 3.0), 3.0, bg_c);
        }
        ui.c.text(&sp.text, span_r, &st);
        if strike {
            let y = r.center().y;
            ui.c.line(Point::new(x, y), Point::new(x + w.min(max_w), y), color, 1.0);
        }
        x += w;
    }
}

/// Índice de línea (0-indexado) donde se encuentra el byte `cursor`.
fn line_index_of(text: &str, cursor: usize) -> usize {
    text[..cursor.min(text.len())].bytes().filter(|&b| b == b'\n').count()
}

/// Asegura que `cursor` esté en un límite UTF-8 válido dentro de `text`.
fn clamp_cursor(text: &str, cursor: usize) -> usize {
    let mut c = cursor.min(text.len());
    while c > 0 && !text.is_char_boundary(c) {
        c -= 1;
    }
    c
}

pub fn draw(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let at = |r: Rect| Rect::new(body.x + r.x, body.y + r.y, r.w, r.h);
    let now = ui.now;
    let mut cmds = Vec::new();

    if st.ui.notes.del_armed_until != 0.0 && now > st.ui.notes.del_armed_until {
        st.ui.notes.del_armed_until = 0.0;
    }

    let count = st.notes.items.len();
    let row = at(TOP_ROW);
    let content = at(CONTENT);

    if count == 0 {
        st.ui.notes.selected = 0;
        st.ui.notes.scroll = 0;
        st.ui.notes.editing = false;
        let msg_r = Rect::new(content.x, content.y + 4.0, content.w, 18.0);
        ui.c.text(&EMPTY, msg_r, &TextStyle::new(11.5).color(palette::TEXT_DIM).center());
        let w = ui.pill_width(&NEW_NOTE, true, false);
        let btn_r = Rect::new(content.center().x - w / 2.0, msg_r.bottom() + 8.0, w, 22.0);
        if ui.pill(wid("notes.new.empty"), btn_r, &NEW_NOTE, Some(Icon::Plus), PillStyle::Neutral).clicked {
            cmds.push(Command::Notes(NotesCmd::New));
            st.ui.notes.editing = true;
            st.ui.notes.cursor = 0;
        }
        st.cmds.extend(cmds);
        return;
    }

    st.ui.notes.selected = st.ui.notes.selected.min(count - 1);
    let note_idx = st.ui.notes.selected;
    let note_id = st.notes.items[note_idx].id;
    let note_title = st.notes.items[note_idx].title.clone();
    let mut note_body = st.notes.items[note_idx].body.clone();
    st.ui.notes.cursor = clamp_cursor(&note_body, st.ui.notes.cursor);

    // --- Fila superior: selector de notas, +, borrar y Editar/Vista.
    let mode_label = if st.ui.notes.editing { PREVIEW } else { EDIT };
    let mode_w = ui.pill_width(&mode_label, false, true);
    let mode_r = Rect::new(row.right() - mode_w, row.center().y - PILL_H / 2.0, mode_w, PILL_H);
    let mode_style = if st.ui.notes.editing {
        PillStyle::UtilityAccent(ACCENT)
    } else {
        PillStyle::Utility
    };
    if ui.pill(wid("notes.mode"), mode_r, &mode_label, None, mode_style).clicked {
        st.ui.notes.editing = !st.ui.notes.editing;
        st.ui.notes.scroll = 0;
        st.ui.notes.cursor = note_body.len();
    }

    let armed = st.ui.notes.del_armed_until > 0.0;
    let mut right_edge = mode_r.x - 4.0;
    if armed {
        let sw = ui.pill_width(&SURE, false, true);
        let sr = Rect::new(right_edge - sw, row.center().y - PILL_H / 2.0, sw, PILL_H);
        if ui.pill(wid("notes.del.sure"), sr, &SURE, None, PillStyle::UtilityAccent(palette::RED)).clicked {
            st.ui.notes.del_armed_until = 0.0;
            st.ui.notes.scroll = 0;
            cmds.push(Command::Notes(NotesCmd::Delete(note_id)));
        }
        right_edge = sr.x - 4.0;
    } else {
        let dr = Rect::new(right_edge - 18.0, row.center().y - 9.0, 18.0, 18.0);
        if ui.icon_button(wid("notes.del"), dr, Icon::Close, palette::TEXT_DIM, 9.0).clicked {
            st.ui.notes.del_armed_until = now + DELETE_ARM_S;
        }
        right_edge = dr.x - 2.0;
    }

    let new_r = Rect::new(right_edge - 18.0, row.center().y - 9.0, 18.0, 18.0);
    if ui.icon_button(wid("notes.new"), new_r, Icon::Plus, palette::TEXT_DIM, 10.0).clicked {
        cmds.push(Command::Notes(NotesCmd::New));
        st.ui.notes.selected = 0;
        st.ui.notes.scroll = 0;
        st.ui.notes.edit_scroll = 0;
        st.ui.notes.editing = true;
        st.ui.notes.cursor = 0;
    }
    right_edge = new_r.x - 4.0;

    let mut x = row.x;
    if count > 1 {
        let prev_r = Rect::new(x, row.center().y - 9.0, 14.0, 18.0);
        if ui.icon_button(wid("notes.prev"), prev_r, Icon::ChevronLeft, palette::TEXT_DIM, 10.0).clicked {
            st.ui.notes.selected = if note_idx == 0 { count - 1 } else { note_idx - 1 };
            st.ui.notes.scroll = 0;
            st.ui.notes.edit_scroll = 0;
            st.ui.notes.cursor = st.notes.items[st.ui.notes.selected].body.len();
        }
        let next_r = Rect::new(prev_r.right(), row.center().y - 9.0, 14.0, 18.0);
        if ui.icon_button(wid("notes.next"), next_r, Icon::ChevronRight, palette::TEXT_DIM, 10.0).clicked {
            st.ui.notes.selected = (note_idx + 1) % count;
            st.ui.notes.scroll = 0;
            st.ui.notes.edit_scroll = 0;
            st.ui.notes.cursor = st.notes.items[st.ui.notes.selected].body.len();
        }
        x = next_r.right() + 4.0;
    }
    let title_r = Rect::new(x, row.y, (right_edge - x).max(0.0), row.h);
    let header_text = if count > 1 {
        format!("{}/{count} · {note_title}", note_idx + 1)
    } else {
        note_title
    };
    ui.c.text(&header_text, title_r, &TextStyle::new(11.0).color(ACCENT).weight(Weight::Semibold));

    // --- Contenido: Editor libre multilínea o Vista Markdown
    if st.ui.notes.editing {
        let bar_h = 17.0;
        let editor_r = Rect::new(content.x, content.y, content.w, content.h - bar_h - 4.0);
        let bar_y = editor_r.bottom() + 4.0;

        // Fondo y borde del área de edición.
        let eresp = ui.interact(wid("notes.editor"), editor_r, CursorKind::Text);
        let focused = ui.input.focused == Some(wid("notes.editor"));
        ui.c.fill_rrect(editor_r, 6.0, Color::white(if focused { 0.08 } else { 0.05 }));
        if focused {
            ui.c.stroke_rrect(editor_r, 6.0, ACCENT.mul_alpha(0.45), 1.0);
        }

        // Atender teclado libre.
        let keys = ui.key_focus(wid("notes.editor"), eresp.clicked || eresp.pressed);
        let mut changed = false;
        let mut cursor = st.ui.notes.cursor;

        // Clic dentro del editor coloca el cursor en la línea pulsada.
        if eresp.clicked {
            if let Some(m) = ui.input.mouse {
                let rel_y = (m.y - (editor_r.y + 3.0)).max(0.0);
                let target_line = st.ui.notes.edit_scroll + (rel_y / EDIT_LINE_H) as usize;
                let lines: Vec<&str> = note_body.split('\n').collect();
                let line_i = target_line.min(lines.len().saturating_sub(1));
                let mut start = 0;
                for l in &lines[..line_i] {
                    start += l.len() + 1;
                }
                let line_str = lines.get(line_i).copied().unwrap_or("");
                let ts = TextStyle::new(10.5).color(palette::TEXT);
                let rel_x = (m.x - (editor_r.x + 6.0)).max(0.0);
                let mut best = start;
                for (off, ch) in line_str.char_indices() {
                    let prefix = &line_str[..off + ch.len_utf8()];
                    let (w, _) = ui.c.measure(prefix, &ts, editor_r.w);
                    if w <= rel_x + 2.0 {
                        best = start + off + ch.len_utf8();
                    } else {
                        break;
                    }
                }
                cursor = best;
            }
        }

        for k in keys {
            match k {
                KeyInput::Char(ch) => {
                    if note_body.chars().count() < MAX_BODY {
                        let mut buf = [0u8; 4];
                        let s = ch.encode_utf8(&mut buf);
                        note_body.insert_str(cursor, s);
                        cursor += s.len();
                        changed = true;
                    }
                }
                KeyInput::Paste(s) => {
                    let clean = s.replace("\r\n", "\n").replace('\r', "\n");
                    let avail = MAX_BODY.saturating_sub(note_body.chars().count());
                    let take: String = clean.chars().take(avail).collect();
                    if !take.is_empty() {
                        note_body.insert_str(cursor, &take);
                        cursor += take.len();
                        changed = true;
                    }
                }
                KeyInput::Enter => {
                    if note_body.chars().count() < MAX_BODY {
                        note_body.insert(cursor, '\n');
                        cursor += 1;
                        changed = true;
                    }
                }
                KeyInput::Backspace => {
                    if cursor > 0 {
                        let prev = prev_char_boundary(&note_body, cursor);
                        note_body.drain(prev..cursor);
                        cursor = prev;
                        changed = true;
                    }
                }
                KeyInput::Delete => {
                    if cursor < note_body.len() {
                        let next = next_char_boundary(&note_body, cursor);
                        note_body.drain(cursor..next);
                        changed = true;
                    }
                }
                KeyInput::Up => cursor = move_vertical(&note_body, cursor, true),
                KeyInput::Down => cursor = move_vertical(&note_body, cursor, false),
                KeyInput::Move(Motion::Left, _) => cursor = prev_char_boundary(&note_body, cursor),
                KeyInput::Move(Motion::Right, _) => cursor = next_char_boundary(&note_body, cursor),
                KeyInput::Move(Motion::Home, _) => cursor = line_bounds(&note_body, cursor).0,
                KeyInput::Move(Motion::End, _) => cursor = line_bounds(&note_body, cursor).1,
                KeyInput::SelectAll => cursor = note_body.len(),
                KeyInput::Copy | KeyInput::Cut | KeyInput::Escape => {}
            }
        }

        // Barra "sugar" (actúa sobre la línea/posición actual del cursor).
        let next_num = next_ordered_before_cursor(&note_body, cursor);
        let buttons: [(&str, &str, f32); 10] = [
            ("notes.sg.h1", "H1", 26.0),
            ("notes.sg.h2", "H2", 26.0),
            ("notes.sg.ul", "•", 22.0),
            ("notes.sg.ol", "1.", 24.0),
            ("notes.sg.chk", "☐", 24.0),
            ("notes.sg.qt", ">", 22.0),
            ("notes.sg.b", "B", 22.0),
            ("notes.sg.i", "I", 22.0),
            ("notes.sg.code", "</>", 30.0),
            ("notes.sg.hr", "—", 24.0),
        ];
        let mut bx = content.x;
        let gap = 4.0;
        for (id_key, label, bw) in buttons {
            if bx + bw > content.right() {
                break;
            }
            let br = Rect::new(bx, bar_y, bw, bar_h);
            let bresp = ui.interact(wid(id_key), br, CursorKind::Hand);
            let bg = if bresp.hovered {
                Color::white(0.16)
            } else {
                Color::white(0.08)
            };
            ui.c.fill_rrect(br, 5.0, bg);
            let tc = if bresp.hovered { ACCENT } else { palette::TEXT };
            let mut ts = TextStyle::new(10.0).color(tc).center();
            if matches!(label, "B" | "H1" | "H2") {
                ts = ts.weight(Weight::Semibold);
            }
            ui.c.text(label, br, &ts);
            if bresp.clicked {
                let (next_text, next_cur) = match id_key {
                    "notes.sg.h1" => apply_prefix_at_cursor(&note_body, cursor, "# "),
                    "notes.sg.h2" => apply_prefix_at_cursor(&note_body, cursor, "## "),
                    "notes.sg.ul" => apply_prefix_at_cursor(&note_body, cursor, "- "),
                    "notes.sg.ol" => {
                        let pfx = format!("{next_num}. ");
                        apply_prefix_at_cursor(&note_body, cursor, &pfx)
                    }
                    "notes.sg.chk" => apply_prefix_at_cursor(&note_body, cursor, "- [ ] "),
                    "notes.sg.qt" => apply_prefix_at_cursor(&note_body, cursor, "> "),
                    "notes.sg.b" => insert_inline_pair(&note_body, cursor, "**"),
                    "notes.sg.i" => insert_inline_pair(&note_body, cursor, "*"),
                    "notes.sg.code" => insert_inline_pair(&note_body, cursor, "`"),
                    "notes.sg.hr" => insert_rule_after_line(&note_body, cursor),
                    _ => (note_body.clone(), cursor),
                };
                if next_text.chars().count() <= MAX_BODY {
                    note_body = next_text;
                    cursor = next_cur;
                    changed = true;
                }
                // Devolver foco al editor para seguir escribiendo sin volver a pulsar.
                ui.key_focus(wid("notes.editor"), true);
            }
            bx += bw + gap;
        }

        st.ui.notes.cursor = clamp_cursor(&note_body, cursor);
        if changed {
            cmds.push(Command::Notes(NotesCmd::SetBody(note_id, note_body.clone())));
        }

        // Scroll del editor y dibujo de líneas + caret.
        let lines: Vec<&str> = note_body.split('\n').collect();
        let visible_edit = ((editor_r.h - 4.0) / EDIT_LINE_H).floor().max(1.0) as usize;
        let cur_line = line_index_of(&note_body, st.ui.notes.cursor);
        let w = ui.wheel_in(editor_r);
        if w != 0.0 && lines.len() > visible_edit {
            let max = lines.len().saturating_sub(visible_edit);
            st.ui.notes.edit_scroll = if w > 0.0 {
                st.ui.notes.edit_scroll.saturating_sub(1)
            } else {
                (st.ui.notes.edit_scroll + 1).min(max)
            };
        }
        if cur_line < st.ui.notes.edit_scroll {
            st.ui.notes.edit_scroll = cur_line;
        } else if cur_line >= st.ui.notes.edit_scroll + visible_edit {
            st.ui.notes.edit_scroll = cur_line + 1 - visible_edit;
        }

        let edit_ts = TextStyle::new(10.5).color(palette::TEXT);
        if note_body.is_empty() && !focused {
            ui.c.text(
                &EDIT_EMPTY,
                Rect::new(editor_r.x + 6.0, editor_r.y + 3.0, editor_r.w - 12.0, EDIT_LINE_H),
                &TextStyle::new(10.5).color(palette::TEXT_FAINT),
            );
        } else {
            for (vi, line_str) in lines.iter().skip(st.ui.notes.edit_scroll).take(visible_edit).enumerate() {
                let li = st.ui.notes.edit_scroll + vi;
                let lr = Rect::new(editor_r.x + 6.0, editor_r.y + 3.0 + vi as f32 * EDIT_LINE_H, editor_r.w - 12.0, EDIT_LINE_H);
                ui.c.text(line_str, lr, &edit_ts);
                if li == cur_line && focused {
                    let (ls, _) = line_bounds(&note_body, st.ui.notes.cursor);
                    let before = &note_body[ls..st.ui.notes.cursor];
                    let (cw, _) = ui.c.measure(before, &edit_ts, lr.w);
                    let cx = (lr.x + cw).min(lr.right());
                    ui.c.line(Point::new(cx, lr.y + 1.5), Point::new(cx, lr.bottom() - 1.5), ACCENT, 1.2);
                }
            }
        }

        st.cmds.extend(cmds);
        return;
    }

    // --- Vista Markdown
    let blocks = parse_markdown(&note_body);
    let visible = (content.h / LINE_H).floor().max(1.0) as usize;
    let total = blocks.len();
    if total > visible {
        let w = ui.wheel_in(content);
        if w != 0.0 {
            let max = total.saturating_sub(visible);
            st.ui.notes.scroll = if w > 0.0 {
                st.ui.notes.scroll.saturating_sub(1)
            } else {
                (st.ui.notes.scroll + 1).min(max)
            };
        }
    }
    st.ui.notes.scroll = st.ui.notes.scroll.min(total.saturating_sub(visible));

    for (row_i, block) in blocks.iter().skip(st.ui.notes.scroll).take(visible).enumerate() {
        let r = Rect::new(content.x, content.y + row_i as f32 * LINE_H, content.w, LINE_H);
        match block {
            MdBlock::Heading { level, spans } => {
                let sz = if *level <= 1 { HEADING_SIZE } else { TEXT_SIZE + 0.5 };
                let text = spans_plain_text(spans);
                ui.c.text(&text, r, &TextStyle::new(sz).color(palette::TEXT).weight(Weight::Semibold));
            }
            MdBlock::Checkbox { line_idx, checked, spans } => {
                let check_r = Rect::new(r.x, r.y, 16.0, r.h);
                let resp = ui.interact(wid_n("notes.chk", *line_idx as u64), r, CursorKind::Hand);
                if resp.hovered {
                    ui.c.fill_rrect(r, 4.0, Color::white(0.05));
                }
                let (icon, ic) = if *checked {
                    (Icon::CheckCircle, ACCENT)
                } else {
                    (Icon::Circle, palette::TEXT_DIM)
                };
                ui.c.icon(icon, Rect::from_center(check_r.center(), 12.0, 12.0), ic);
                let color = if *checked { palette::TEXT_FAINT } else { palette::TEXT };
                draw_spans(ui, spans, Rect::new(r.x + 18.0, r.y, (r.w - 18.0).max(0.0), r.h), TEXT_SIZE, color);
                if resp.clicked {
                    cmds.push(Command::Notes(NotesCmd::ToggleCheck(note_id, *line_idx)));
                }
            }
            MdBlock::Bullet { spans } => {
                ui.c.fill_circle(Point::new(r.x + 5.0, r.center().y), 2.0, palette::TEXT_DIM);
                draw_spans(ui, spans, Rect::new(r.x + 13.0, r.y, (r.w - 13.0).max(0.0), r.h), TEXT_SIZE, palette::TEXT);
            }
            MdBlock::Ordered { num, spans } => {
                let prefix = format!("{num}.");
                ui.c.text(&prefix, Rect::new(r.x, r.y, 16.0, r.h), &TextStyle::new(TEXT_SIZE - 0.5).color(ACCENT));
                draw_spans(ui, spans, Rect::new(r.x + 18.0, r.y, (r.w - 18.0).max(0.0), r.h), TEXT_SIZE, palette::TEXT);
            }
            MdBlock::Quote { spans } => {
                ui.c.fill_rrect(Rect::new(r.x + 2.0, r.y + 2.0, 2.0, r.h - 4.0), 1.0, ACCENT.mul_alpha(0.7));
                draw_spans(ui, spans, Rect::new(r.x + 10.0, r.y, (r.w - 10.0).max(0.0), r.h), TEXT_SIZE, palette::TEXT_DIM);
            }
            MdBlock::CodeLine(code) => {
                ui.c.fill_rrect(r, 3.0, Color::white(0.06));
                ui.c.text(code, Rect::new(r.x + 5.0, r.y, (r.w - 10.0).max(0.0), r.h), &TextStyle::new(10.5).color(CODE_COLOR));
            }
            MdBlock::Rule => {
                let y = r.center().y;
                ui.c.line(Point::new(r.x, y), Point::new(r.right(), y), Color::white(0.14), 1.0);
            }
            MdBlock::Paragraph { spans } => {
                draw_spans(ui, spans, r, TEXT_SIZE, palette::TEXT.mul_alpha(0.92));
            }
            MdBlock::Blank => {}
        }
    }

    st.cmds.extend(cmds);
}
