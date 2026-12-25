//! La columna de letra del modo Letras (sección 5.6 del diseño): la línea
//! actual grande y blanca en el centro, las demás pequeñas y atenuadas,
//! desplazamiento continuo al ritmo de la canción (`LyricClock`), clic en
//! una línea para saltar a ella; las letras sin sincronizar se leen con la
//! rueda. Una línea que no cabe se parte en varias filas (D117).
//! Con letra sincronizada, los botones − y + (a la derecha de los puntos)
//! mueven la letra de esta canción en pasos de medio segundo, y el desfase
//! se guarda en `data.json`.

use crate::commands::{Command, MediaCmd};
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::state::{AppState, LyricsStatus};
use crate::ui::{wid, wid_n, Ui};
use notchi_core::geom::{palette, Point, Rect};
use notchi_core::i18n::Text;
use notchi_core::lrc::{nudge_offset, Lyrics};
use notchi_core::lyrics_layout::{content_height, offsets, rows, synced_view};
use notchi_core::timeline::LyricClock;

// Textos de la interfaz (en español, D111).
const LOOKING: Text = Text::new("Buscando la letra\u{2026}", "Looking for lyrics\u{2026}");
const NO_LYRICS: Text = Text::new("No hay letra para esta canción", "No lyrics for this song");
const INSTRUMENTAL: Text = Text::new("Instrumental", "Instrumental");

/// Tamaño de la letra sincronizada y de la plana, y hueco entre líneas.
const SYNCED_SIZE: f32 = 16.0;
const PLAIN_SIZE: f32 = 13.0;
const SYNCED_GAP: f32 = 5.0;
const PLAIN_GAP: f32 = 2.0;
/// Interlineado de las filas de una línea partida.
const LINE_SPACING: f32 = 1.2;
/// Píxeles de desplazamiento por tic de rueda en la letra plana.
const WHEEL_STEP: f32 = 36.0;
/// Los botones ±0,5 s: fila (la de los puntos, `header::DOTS_Y`), paso y lado.
const OFFSET_ROW_Y: f32 = 133.0;
const OFFSET_STEP: f64 = 0.5;
const OFFSET_BTN: f32 = 20.0;

/// Estado de la columna, dentro de `PageUiState`.
#[derive(Clone, Debug, Default)]
pub struct LyricsUi {
    clock: LyricClock,
    /// Desplazamiento de la letra plana (dp).
    scroll: f32,
    /// Desfase de la letra de esta canción (s): positivo = más tarde.
    offset_s: f64,
    /// Para reiniciar el reloj y el desplazamiento al cambiar de canción.
    track_key: String,
    /// El alto medido de cada línea, y de qué letra, estilo y ancho es.
    heights: Vec<f32>,
    heights_key: u64,
}

/// Una huella de la letra, el estilo y el ancho: si cambia, se vuelve a medir.
fn heights_key(lyrics: &Lyrics, synced: bool, w: f32) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    synced.hash(&mut h);
    w.to_bits().hash(&mut h);
    for l in &lyrics.lines {
        l.text.hash(&mut h);
    }
    h.finish()
}

/// El alto de cada línea partida a `w` con `style` (las vacías, una fila).
fn measure_lines(ui: &mut Ui, lyrics: &Lyrics, style: &TextStyle, w: f32) -> Vec<f32> {
    let one = ui.c.measure("Ag", style, w).1;
    lyrics
        .lines
        .iter()
        .map(|l| {
            if l.text.trim().is_empty() {
                one
            } else {
                ui.c.measure(&l.text, style, w).1.max(one)
            }
        })
        .collect()
}

/// Dibuja la columna de letra en `area` y atiende su entrada.
pub fn draw(ui: &mut Ui, st: &mut AppState, area: Rect) {
    let now = ui.now;
    let Some(m) = st.media.as_ref() else { return };
    let lu = &mut st.ui.lyrics;
    if lu.track_key != m.track_key {
        lu.track_key = m.track_key.clone();
        lu.clock.reset();
        lu.scroll = 0.0;
        lu.offset_s = st.store.lyrics_offset.get(&lu.track_key).copied().unwrap_or(0.0);
    }
    let msg_style = TextStyle::footnote().color(palette::TEXT_DIM).center();
    let message = match &st.lyrics.status {
        LyricsStatus::Found => None,
        LyricsStatus::Loading => Some(LOOKING),
        LyricsStatus::Instrumental => Some(INSTRUMENTAL),
        LyricsStatus::Idle | LyricsStatus::NotFound | LyricsStatus::Error(_) => Some(NO_LYRICS),
    };
    let Some(lyrics) = st.lyrics.lyrics.as_ref().filter(|_| message.is_none()) else {
        ui.c.text(&message.unwrap_or(NO_LYRICS), area, &msg_style);
        return;
    };
    if lyrics.is_empty() {
        ui.c.text(&NO_LYRICS, area, &msg_style);
        return;
    }
    let mut cmds = Vec::new();
    let synced = synced_view(lyrics.synced, m.timeline.has_duration());
    let style = if synced {
        TextStyle::new(SYNCED_SIZE).weight(Weight::Bold)
    } else {
        TextStyle::new(PLAIN_SIZE).color(palette::TEXT)
    }
    .wrap()
    .line_spacing(LINE_SPACING);
    let key = heights_key(lyrics, synced, area.w);
    if lu.heights_key != key || lu.heights.len() != lyrics.lines.len() {
        lu.heights = measure_lines(ui, lyrics, &style, area.w);
        lu.heights_key = key;
    }
    ui.c.clip(area);
    if synced {
        let pos = m.timeline.position_at(now);
        let t = lu.clock.tick(now, pos, m.is_playing(), m.timeline.rate);
        // El desfase de la canción: +0,5 s hace que cada línea salga 0,5 s
        // más tarde, y -0,5 s la adelanta.
        let t = t - lu.offset_s;
        let current = lyrics.line_index_at(t);
        let progress = current.map_or(0.0, |i| lyrics.line_progress(i, t));
        for row in rows(&lu.heights, current, progress, area.h, SYNCED_GAP) {
            let line = &lyrics.lines[row.index];
            let cy = area.y + row.y;
            let r = Rect::new(area.x, cy - row.h / 2.0, area.w, row.h);
            if !line.text.trim().is_empty() {
                let saved = ui.c.save_transform();
                ui.c.scale_about(Point::new(area.x, cy), row.scale);
                ui.c.text(&line.text, r, &style.color(palette::TEXT.with_alpha(row.alpha)));
                ui.c.restore_transform(saved);
            }
            let (y0, y1) = (r.y.max(area.y), r.bottom().min(area.bottom()));
            let hit = Rect::new(r.x, y0, r.w, y1 - y0);
            if hit.h > 4.0 && ui.button(wid_n("lyrics.row", row.index as u64), hit).clicked {
                // Con desfase, la línea se centra en su tiempo más el desfase.
                cmds.push(Command::Media(MediaCmd::Seek((line.time_s + lu.offset_s).max(0.0))));
            }
        }
        if m.is_playing() {
            // Avance continuo a 30 fps, no a la frecuencia del monitor (O8):
            // `LyricClock` ya admite huecos de medio segundo.
            ui.request_live_fps(30.0);
        }
    } else {
        let max_scroll = (content_height(&lu.heights, PLAIN_GAP) - area.h).max(0.0);
        // La rueda solo desplaza si la letra no cabe; si cabe, cambia de
        // página como en el resto del notch.
        if max_scroll > 0.0 {
            let wheel = ui.wheel_in(area);
            if wheel != 0.0 {
                lu.scroll = (lu.scroll - wheel * WHEEL_STEP).clamp(0.0, max_scroll);
            }
        }
        lu.scroll = lu.scroll.min(max_scroll);
        for ((line, top), h) in lyrics.lines.iter().zip(offsets(&lu.heights, PLAIN_GAP)).zip(&lu.heights) {
            let y = area.y + top - lu.scroll;
            if y + h < area.y || y > area.bottom() || line.text.trim().is_empty() {
                continue;
            }
            ui.c.text(&line.text, Rect::new(area.x, y, area.w, *h), &style);
        }
    }
    ui.c.unclip();
    st.cmds.extend(cmds);
}

/// El desfase como se lee en el notch: "0,0 s", "+0,5 s", "-1,0 s".
pub fn offset_label(offset_s: f64) -> String {
    let n = notchi_core::i18n::decimal(offset_s.abs(), 1);
    let sign = match offset_s {
        v if v > 0.0 => "+",
        v if v < 0.0 => "-",
        _ => "",
    };
    format!("{sign}{n} s")
}

/// Los botones − y + de la letra sincronizada, a la derecha de los puntos de
/// página: mueven la letra de la canción actual medio segundo por toque y
/// guardan el desfase en `data.json`. Solo salen con letra sincronizada, que
/// es la única con tiempos.
pub fn draw_offset(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let Some(m) = st.media.as_ref() else { return };
    if st.lyrics.status != LyricsStatus::Found || !m.timeline.has_duration() {
        return;
    }
    let Some(lyrics) = st.lyrics.lyrics.as_ref().filter(|l| !l.is_empty()) else {
        return;
    };
    if !synced_view(lyrics.synced, m.timeline.has_duration()) {
        return;
    }
    let lu = &mut st.ui.lyrics;
    let offset = lu.offset_s;
    let cy = body.y + OFFSET_ROW_Y;
    let earlier = Rect::from_center(Point::new(body.x + body.w - 120.0, cy), OFFSET_BTN, OFFSET_BTN);
    let later = Rect::from_center(Point::new(body.x + body.w - 36.0, cy), OFFSET_BTN, OFFSET_BTN);
    let color = if offset == 0.0 { palette::TEXT_DIM } else { palette::TEXT };
    let style = TextStyle::new(11.5).weight(Weight::Semibold).right().tabular().color(color);
    let label = Rect::new(earlier.right() + 6.0, cy - 8.0, later.x - earlier.right() - 12.0, 16.0);
    ui.c.text(&offset_label(offset), label, &style);
    let mut delta = 0.0;
    if ui
        .icon_button(wid("lyrics.earlier"), earlier, Icon::Minus, palette::TEXT, 10.0)
        .clicked
    {
        delta -= OFFSET_STEP;
    }
    if ui.icon_button(wid("lyrics.later"), later, Icon::Plus, palette::TEXT, 10.0).clicked {
        delta += OFFSET_STEP;
    }
    if delta == 0.0 {
        return;
    }
    let next = nudge_offset(offset, delta);
    lu.offset_s = next;
    let key = lu.track_key.clone();
    if next == 0.0 {
        st.store.lyrics_offset.remove(&key);
    } else {
        st.store.lyrics_offset.insert(key, next);
    }
    st.cmds.push(Command::SaveStore);
}
