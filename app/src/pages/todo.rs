//! La página To-do (spec del planificador, 6.1): el contador de hoy, el
//! campo para apuntar al vuelo con lenguaje natural, selector rápido de día
//! y selector de hora inspirado en DTP-007 (ENVY DESIGN): chips de fecha,
//! «Próx.» primero, horas y minutos cada 15 min en filas separadas, horas
//! pasadas atenuadas y entrada manual `HH:MM`.

use crate::commands::{Command, TodoCmd};
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::state::AppState;
use crate::ui::{wid, wid_in, wid_n, CursorKind, PillStyle, Ui, WidgetId};
use notchi_core::datetime::Date;
use notchi_core::geom::{palette, Color, Point, Rect};
use notchi_core::i18n::Text;
use notchi_core::memo::Memo;
use notchi_core::todo::{
    default_time, fmt_due, fmt_time, parse_natural_add, parse_time_token, DayEntry, EntrySource, EntryState, MAX_OPEN,
    MAX_TITLE,
};

// Textos de la interfaz (en español, D111).
const TODAY: Text = Text::new("hoy", "today");
const TODAY_SHORT: Text = Text::new("Hoy", "Today");
const TOMORROW_SHORT: Text = Text::new("Mañ", "Tmr");
const ADD_PLACEHOLDER: Text = Text::new("Añadir tarea…", "Add task…");
const TIME_PLACEHOLDER: Text = Text::new("HH:MM", "HH:MM");
const NOTHING: Text = Text::new("Nada para hoy", "Nothing for today");
const FULL: Text = Text::new("Lleno", "Full");
const PLANNER: Text = Text::new("Cal.", "Cal.");
const SOON: Text = Text::new("Próx.", "Next");
const CLEAR_TIME: Text = Text::new("Sin hora", "Clear");
const APPLY: Text = Text::new("OK", "OK");

/// El acento violeta de Tareas.
const ACCENT: Color = Color::hex(0xA78BFA);

/// Contador, campo, selector de día/hora y planificador (dp, cuerpo 420×140).
const COUNTER: (f32, f32, f32, f32) = (40.0, 40.0, 46.0, 22.0);
const COUNTER_SIZE: f32 = 11.5;
const FIELD: (f32, f32, f32, f32) = (88.0, 40.0, 134.0, 22.0);
const DAY_TIME_CHIP: (f32, f32, f32, f32) = (226.0, 40.0, 88.0, 22.0);
const PLANNER_PILL: (f32, f32, f32, f32) = (318.0, 40.0, 62.0, 22.0);
const ROWS: (f32, f32, f32, f32) = (40.0, 66.0, 340.0, 62.0);
const ROW_H: f32 = 20.0;
const VISIBLE_ROWS: usize = 3;
const ROW_SIZE: f32 = 12.5;
const EMPTY_SIZE: f32 = 12.0;

/// Fila de una tarea: zona del check a la izquierda, ancho de la etiqueta de
/// la derecha (hora o fecha de una atrasada) y su tamaño.
const CHECK_W: f32 = 20.0;
const CHECK_ICON: f32 = 14.0;
const LABEL_W: f32 = 64.0;
const LABEL_SIZE: f32 = 11.0;
/// Opacidad de una ocurrencia futura de una repetida.
const PROJECTED_ALPHA: f32 = 0.45;

/// A quién aplica el selector de fecha y hora abierto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickerTarget {
    QuickAdd,
    Row(u64),
}

/// Estado del selector desplegable (DTP-007).
#[derive(Clone, Debug)]
pub struct TimePickerState {
    pub target: PickerTarget,
    /// Desplazamiento en días respecto a hoy (0 = hoy, 1 = mañana…).
    pub day_offset: i64,
    /// Hora seleccionada (0..=23).
    pub hour: u8,
    /// Minuto seleccionado (0..=59, típico cada 15).
    pub minute: u8,
    /// Si se eligió una hora concreta o ninguna.
    pub has_time: bool,
    /// Texto manual `HH:MM`.
    pub manual: String,
}

/// Estado transitorio de la página.
#[derive(Debug, Default)]
pub struct TodoUi {
    /// Lo que se está escribiendo en el campo.
    pub add_buf: String,
    /// Desplazamiento en días respecto a hoy para la nueva tarea (0 = hoy).
    pub add_day_offset: i64,
    /// Hora elegida para la nueva tarea (minutos desde medianoche).
    pub add_time: Option<u16>,
    /// Selector de fecha y hora abierto (si lo hay).
    pub picker: Option<TimePickerState>,
    /// Primera fila visible.
    pub scroll: usize,
    /// El contador (hechas, total) por (revisión del almacén, hoy) (O25).
    pub counter: Memo<(u64, Date), (usize, usize)>,
}

fn day_chip_label(offset: i64, today: Date) -> String {
    match offset {
        0 => TODAY_SHORT.to_string(),
        1 => TOMORROW_SHORT.to_string(),
        d => {
            let dt = today.add_days(d);
            format!("{:02}/{:02}", dt.day, dt.month)
        }
    }
}

/// Lo que se hizo con una fila este frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct RowResp {
    /// Clic en el check.
    pub toggled: bool,
    /// Clic en el título.
    pub opened: bool,
    /// Clic en la etiqueta de hora: abre el selector DTP-007.
    pub time_clicked: bool,
    /// Con el botón pulsado sobre el título: cuánto se movió el puntero
    /// (para arrastrar la fila, D74).
    pub drag: Option<(f32, f32)>,
}

/// Una fila de tarea: el check del color de su lista, el título (tachado si
/// está hecha) y a la derecha la hora, o la fecha en rojo si está atrasada.
/// `key` separa los ids de los widgets de cada lista.
pub fn entry_row(ui: &mut Ui, key: WidgetId, e: &DayEntry, r: Rect, today: Date, size: f32) -> RowResp {
    let EntrySource::Task(id) = e.source;
    let check_r = Rect::new(r.x, r.y, CHECK_W, r.h);
    let title_r = Rect::new(r.x + CHECK_W, r.y, (r.w - CHECK_W - LABEL_W).max(0.0), r.h);
    let label_r = Rect::new(r.right() - LABEL_W, r.y, LABEL_W, r.h);
    let done = e.state == EntryState::Done;
    // Una ocurrencia futura de una repetida: atenuada y sin check (D69).
    let projected = e.state == EntryState::Projected;
    let fade = if projected { PROJECTED_ALPHA } else { 1.0 };

    let title = ui.button(wid_in(key, ".title", id), title_r);
    if title.hovered {
        ui.c.fill_rrect(r, 6.0, Color::white(0.06));
    }
    let check = if projected {
        Default::default()
    } else {
        ui.button(wid_in(key, ".check", id), check_r)
    };
    let color = e.color.color();
    let icon = if done { Icon::CheckCircle } else { Icon::Circle };
    let icon_color = if check.hovered { color } else { color.mul_alpha(0.85 * fade) };
    ui.c.icon(icon, Rect::from_center(check_r.center(), CHECK_ICON, CHECK_ICON), icon_color);

    let text = if done { palette::TEXT_DIM } else { palette::TEXT.mul_alpha(fade) };
    let st = TextStyle::new(size).color(text);
    let text_r = Rect::new(title_r.x + 2.0, title_r.y, (title_r.w - 4.0).max(0.0), title_r.h);
    ui.c.text(e.title, text_r, &st);
    if done {
        let (w, _) = ui.c.measure(e.title, &st, text_r.w);
        let y = text_r.center().y;
        ui.c.line(
            Point::new(text_r.x, y),
            Point::new(text_r.x + w.min(text_r.w), y),
            palette::TEXT_DIM,
            1.0,
        );
    }

    let (label, label_color) = match e.state {
        EntryState::Overdue(d) => (fmt_due(d, today), palette::RED),
        _ => (e.time.map(fmt_time).unwrap_or_default(), palette::TEXT_DIM.mul_alpha(fade)),
    };
    let can_set_time = !projected && !done && !matches!(e.state, EntryState::Overdue(_));
    let mut time_clicked = false;
    if can_set_time {
        let tr = ui.interact(wid_in(key, ".time", id), label_r, CursorKind::Hand);
        if tr.hovered {
            ui.c.fill_rrect(
                Rect::new(label_r.x + 10.0, label_r.y + 1.0, label_r.w - 10.0, label_r.h - 2.0),
                5.0,
                Color::white(0.11),
            );
        }
        let shown = if !label.is_empty() {
            label
        } else if title.hovered || tr.hovered {
            "--:--".to_string()
        } else {
            String::new()
        };
        if !shown.is_empty() {
            let c = if tr.hovered { ACCENT } else { label_color };
            ui.c.text(
                &shown,
                Rect::new(label_r.x, label_r.y, label_r.w - 4.0, label_r.h),
                &TextStyle::new(LABEL_SIZE).color(c).right(),
            );
        }
        time_clicked = tr.clicked;
    } else if !label.is_empty() {
        ui.c.text(&label, label_r, &TextStyle::new(LABEL_SIZE).color(label_color).right());
    }
    RowResp {
        toggled: check.clicked,
        opened: title.clicked,
        time_clicked,
        drag: title.drag,
    }
}

/// Lo que hace el check de una fila del día `day`: una hecha se reabre (en
/// una repetida, se quita la marca de ese día); una abierta o atrasada se
/// marca; una ocurrencia futura no hace nada (D68, D69).
pub fn check_cmd(e: &DayEntry, day: Date) -> Option<Command> {
    let EntrySource::Task(id) = e.source;
    match e.state {
        EntryState::Done => Some(Command::Todo(TodoCmd::Uncheck(id, day))),
        EntryState::Projected => None,
        EntryState::Open | EntryState::Overdue(_) => Some(Command::Todo(TodoCmd::Check(id))),
    }
}

/// Dibuja el panel selector de día y hora (patrón DTP-007):
/// Fila 1: chips de fecha (`Hoy`, `Mañ`, `+2d`, `+7d`), «Próx.», input manual `HH:MM`, `✕`.
/// Fila 2: horas (`09`..`20` con `<`/`>` para recorrer 00..=23; las pasadas de hoy atenuadas).
/// Fila 3: minutos cada 15 (`:00`, `:15`, `:30`, `:45`), `Sin hora` y `OK`.
fn draw_time_picker(ui: &mut Ui, st: &mut AppState, area: Rect, today: Date, cmds: &mut Vec<Command>) {
    let Some(mut pk) = st.ui.todo.picker.take() else {
        return;
    };
    let now_min = st.local.minute_of_day() as u16;
    let now_hour = (now_min / 60) as u8;
    let mut keep = true;
    let mut apply = false;

    ui.c.fill_rrect(area, 8.0, Color::white(0.06));
    ui.c.stroke_rrect(area, 8.0, ACCENT.mul_alpha(0.32), 1.0);

    let pad_x = 6.0;
    let inner_x = area.x + pad_x;
    let row_h = 17.0;
    let r1_y = area.y + 3.0;
    let r2_y = r1_y + row_h + 2.5;
    let r3_y = r2_y + row_h + 2.5;

    // --- Fila 1: chips de fecha + Próx. + input manual + cerrar
    let mut x = inner_x;
    for (off, lbl, w) in [
        (0i64, TODAY_SHORT.to_string(), 32.0),
        (1, TOMORROW_SHORT.to_string(), 32.0),
        (2, "+2d".into(), 30.0),
        (7, "+7d".into(), 30.0),
    ] {
        let br = Rect::new(x, r1_y, w, row_h);
        let resp = ui.interact(wid_n("todo.pk.day", off as u64), br, CursorKind::Hand);
        let sel = pk.day_offset == off;
        let bg = if sel {
            ACCENT.mul_alpha(0.28)
        } else if resp.hovered {
            Color::white(0.14)
        } else {
            Color::white(0.07)
        };
        ui.c.fill_rrect(br, 4.0, bg);
        let tc = if sel { palette::TEXT } else { palette::TEXT_DIM };
        ui.c.text(&lbl, br, &TextStyle::new(9.5).color(tc).center());
        if resp.clicked {
            pk.day_offset = off;
        }
        x += w + 3.0;
    }

    // Chip «Próx.» (DTP-007: "Lo antes posible" primero).
    let soon_w = 38.0;
    let soon_r = Rect::new(x, r1_y, soon_w, row_h);
    let soon_resp = ui.interact(wid("todo.pk.soon"), soon_r, CursorKind::Hand);
    ui.c.fill_rrect(soon_r, 4.0, Color::white(if soon_resp.hovered { 0.16 } else { 0.08 }));
    ui.c.text(&SOON, soon_r, &TextStyle::new(9.5).color(ACCENT).center());
    if soon_resp.clicked {
        let t = default_time(&st.local, Some(today));
        pk.day_offset = 0;
        pk.hour = (t / 60) as u8;
        pk.minute = (t % 60) as u8;
        pk.has_time = true;
        pk.manual = fmt_time(t);
    }
    x += soon_w + 4.0;

    // Input manual HH:MM (permite escribir cualquier hora exacta).
    let close_w = 18.0;
    let manual_w = (area.right() - pad_x - close_w - 4.0 - x).max(46.0);
    let manual_r = Rect::new(x, r1_y, manual_w, row_h);
    let mr = ui.text_field(wid("todo.pk.manual"), manual_r, &mut pk.manual, &TIME_PLACEHOLDER, 8);
    if mr.submitted {
        if pk.manual.trim().is_empty() {
            pk.has_time = false;
            apply = true;
        } else if let Some(m) = parse_time_token(pk.manual.trim()) {
            pk.hour = (m / 60) as u8;
            pk.minute = (m % 60) as u8;
            pk.has_time = true;
            apply = true;
        }
    } else if mr.cancelled {
        keep = false;
    }

    let close_r = Rect::new(area.right() - pad_x - close_w, r1_y, close_w, row_h);
    if ui.icon_button(wid("todo.pk.close"), close_r, Icon::Close, palette::TEXT_DIM, 8.5).clicked {
        keep = false;
    }

    // --- Fila 2: Horas (bloque de 12 horas empezando en ventana según hora elegida, con < y >).
    let arrow_w = 16.0;
    let prev_h = Rect::new(inner_x, r2_y, arrow_w, row_h);
    if ui.icon_button(wid("todo.pk.hprev"), prev_h, Icon::ChevronLeft, palette::TEXT_DIM, 9.0).clicked {
        pk.hour = (pk.hour + 23) % 24;
        pk.has_time = true;
        pk.manual = fmt_time(pk.hour as u16 * 60 + pk.minute as u16);
    }
    let next_h = Rect::new(area.right() - pad_x - arrow_w, r2_y, arrow_w, row_h);
    if ui.icon_button(wid("todo.pk.hnext"), next_h, Icon::ChevronRight, palette::TEXT_DIM, 9.0).clicked {
        pk.hour = (pk.hour + 1) % 24;
        pk.has_time = true;
        pk.manual = fmt_time(pk.hour as u16 * 60 + pk.minute as u16);
    }
    let window_start: u8 = if pk.hour < 12 { 0 } else { 12 };
    let hours_x = prev_h.right() + 3.0;
    let hours_w = next_h.x - 3.0 - hours_x;
    let cell_gap = 2.0;
    let cell_w = (hours_w - cell_gap * 11.0) / 12.0;
    for i in 0..12u8 {
        let h = window_start + i;
        let hr = Rect::new(hours_x + i as f32 * (cell_w + cell_gap), r2_y, cell_w, row_h);
        let hresp = ui.interact(wid_n("todo.pk.h", h as u64), hr, CursorKind::Hand);
        let sel = pk.has_time && pk.hour == h;
        let past = pk.day_offset == 0 && h < now_hour;
        let bg = if sel {
            ACCENT.mul_alpha(0.32)
        } else if hresp.hovered {
            Color::white(0.14)
        } else if past {
            Color::white(0.02)
        } else {
            Color::white(0.07)
        };
        ui.c.fill_rrect(hr, 3.5, bg);
        let tc = if sel {
            palette::TEXT
        } else if past {
            palette::TEXT_FAINT
        } else {
            palette::TEXT_DIM
        };
        let label = format!("{h:02}");
        ui.c.text(&label, hr, &TextStyle::new(9.5).color(tc).center());
        if hresp.clicked {
            pk.hour = h;
            pk.has_time = true;
            pk.manual = fmt_time(pk.hour as u16 * 60 + pk.minute as u16);
        }
    }

    // --- Fila 3: Minutos cada 15 + Sin hora + OK
    let mut mx = inner_x;
    for m in [0u8, 15, 30, 45] {
        let mw = 34.0;
        let mr = Rect::new(mx, r3_y, mw, row_h);
        let mresp = ui.interact(wid_n("todo.pk.m", m as u64), mr, CursorKind::Hand);
        let sel = pk.has_time && pk.minute == m;
        let past = pk.day_offset == 0 && (pk.hour as u16 * 60 + m as u16) < now_min;
        let bg = if sel {
            ACCENT.mul_alpha(0.32)
        } else if mresp.hovered {
            Color::white(0.14)
        } else if past {
            Color::white(0.02)
        } else {
            Color::white(0.07)
        };
        ui.c.fill_rrect(mr, 4.0, bg);
        let tc = if sel {
            palette::TEXT
        } else if past {
            palette::TEXT_FAINT
        } else {
            palette::TEXT_DIM
        };
        let lbl = format!(":{m:02}");
        ui.c.text(&lbl, mr, &TextStyle::new(9.5).color(tc).center());
        if mresp.clicked {
            pk.minute = m;
            pk.has_time = true;
            pk.manual = fmt_time(pk.hour as u16 * 60 + pk.minute as u16);
        }
        mx += mw + 3.0;
    }

    // Botón Sin hora y botón OK
    let ok_w = 40.0;
    let clr_w = 56.0;
    let ok_r = Rect::new(area.right() - pad_x - ok_w, r3_y, ok_w, row_h);
    let clr_r = Rect::new(ok_r.x - 4.0 - clr_w, r3_y, clr_w, row_h);

    let summary = if pk.has_time {
        format!("{} {}", day_chip_label(pk.day_offset, today), fmt_time(pk.hour as u16 * 60 + pk.minute as u16))
    } else {
        day_chip_label(pk.day_offset, today)
    };
    let sum_r = Rect::new(mx + 2.0, r3_y, (clr_r.x - mx - 6.0).max(0.0), row_h);
    ui.c.text(&summary, sum_r, &TextStyle::new(9.5).color(palette::TEXT_DIM).center());

    let clr_resp = ui.interact(wid("todo.pk.clear"), clr_r, CursorKind::Hand);
    ui.c.fill_rrect(clr_r, 4.0, Color::white(if clr_resp.hovered { 0.14 } else { 0.06 }));
    ui.c.text(&CLEAR_TIME, clr_r, &TextStyle::new(9.5).color(palette::TEXT_DIM).center());
    if clr_resp.clicked {
        pk.has_time = false;
        pk.manual.clear();
        apply = true;
    }

    let ok_resp = ui.interact(wid("todo.pk.ok"), ok_r, CursorKind::Hand);
    ui.c.fill_rrect(ok_r, 4.0, ACCENT.mul_alpha(if ok_resp.hovered { 0.9 } else { 0.72 }));
    ui.c.text(&APPLY, ok_r, &TextStyle::new(9.5).color(palette::ON_ACCENT).weight(Weight::Semibold).center());
    if ok_resp.clicked {
        apply = true;
    }

    if apply {
        let time = pk.has_time.then_some(pk.hour as u16 * 60 + pk.minute as u16);
        let date = today.add_days(pk.day_offset);
        match pk.target {
            PickerTarget::QuickAdd => {
                st.ui.todo.add_day_offset = pk.day_offset;
                st.ui.todo.add_time = time;
            }
            PickerTarget::Row(id) => {
                cmds.push(Command::Todo(TodoCmd::SetDate(id, Some(date))));
                cmds.push(Command::Todo(TodoCmd::SetTime(id, time)));
            }
        }
        keep = false;
    }

    if keep {
        st.ui.todo.picker = Some(pk);
    }
}

/// Dibuja la página sobre `body` y atiende su entrada.
pub fn draw(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let at = |(x, y, w, h): (f32, f32, f32, f32)| Rect::new(body.x + x, body.y + y, w, h);
    let today = Date::of(&st.local);
    let mut cmds = Vec::new();

    // Con 200 abiertas no cabe otra: el contador lo dice y el campo conserva
    // lo escrito (D72).
    let full = st.store.todo.open_count() >= MAX_OPEN;
    if full {
        let st = TextStyle::new(COUNTER_SIZE).color(palette::RED);
        ui.c.text(&format!("{FULL} ({MAX_OPEN})"), at(COUNTER), &st);
    } else {
        let todo = &st.store.todo;
        let (done, total) = *st.ui.todo.counter.get((st.store_rev, today), || todo.counter(today));
        let counter = TextStyle::new(COUNTER_SIZE).color(palette::TEXT_DIM);
        ui.c.text(&format!("{done}/{total} {TODAY}"), at(COUNTER), &counter);
    }

    // Apuntar al vuelo con lenguaje natural + chip de día/hora que abre el selector DTP-007.
    let field = ui.text_field(wid("todo.add"), at(FIELD), &mut st.ui.todo.add_buf, &ADD_PLACEHOLDER, MAX_TITLE);

    let chip_r = at(DAY_TIME_CHIP);
    let chip_open = st
        .ui
        .todo
        .picker
        .as_ref()
        .is_some_and(|p| p.target == PickerTarget::QuickAdd);
    let chip_label = match st.ui.todo.add_time {
        Some(t) => format!("{} {}", day_chip_label(st.ui.todo.add_day_offset, today), fmt_time(t)),
        None => format!("{} · --:--", day_chip_label(st.ui.todo.add_day_offset, today)),
    };
    let chip_resp = ui.interact(wid("todo.add.when"), chip_r, CursorKind::Hand);
    let chip_bg = if chip_open {
        ACCENT.mul_alpha(0.28)
    } else if chip_resp.hovered {
        Color::white(0.14)
    } else {
        Color::white(0.08)
    };
    ui.c.fill_rrect(chip_r, 6.0, chip_bg);
    ui.c.text(&chip_label, chip_r, &TextStyle::new(10.0).color(palette::TEXT).center());
    if chip_resp.clicked {
        if chip_open {
            st.ui.todo.picker = None;
        } else {
            let def = st.ui.todo.add_time.unwrap_or_else(|| default_time(&st.local, Some(today)));
            st.ui.todo.picker = Some(TimePickerState {
                target: PickerTarget::QuickAdd,
                day_offset: st.ui.todo.add_day_offset,
                hour: (def / 60) as u8,
                minute: (def % 60) as u8,
                has_time: st.ui.todo.add_time.is_some(),
                manual: st.ui.todo.add_time.map(fmt_time).unwrap_or_default(),
            });
        }
    }

    if field.submitted && !full {
        if let Some(q) = parse_natural_add(&st.ui.todo.add_buf, today) {
            let date = if q.date == Some(today) && st.ui.todo.add_day_offset != 0 {
                Some(today.add_days(st.ui.todo.add_day_offset))
            } else {
                q.date
            };
            let time = q.time.or(st.ui.todo.add_time);
            if time.is_some() {
                cmds.push(Command::Todo(TodoCmd::AddWithTime {
                    title: q.title,
                    date,
                    time,
                }));
            } else {
                cmds.push(Command::Todo(TodoCmd::Add {
                    title: q.title,
                    date,
                }));
            }
            st.ui.todo.add_buf.clear();
            st.ui.todo.add_day_offset = 0;
            st.ui.todo.add_time = None;
        }
    }

    let planner = ui.pill(
        wid("todo.planner"),
        at(PLANNER_PILL),
        &PLANNER,
        Some(Icon::Expand),
        PillStyle::Neutral,
    );
    if planner.clicked {
        cmds.push(Command::OpenPlanner(None));
    }

    let rows = at(ROWS);
    if st.ui.todo.picker.is_some() {
        draw_time_picker(ui, st, rows, today, &mut cmds);
        st.cmds.extend(cmds);
        return;
    }

    let entries = st.store.todo.today_view(today);
    let scroll = &mut st.ui.todo.scroll;
    let max_scroll = entries.len().saturating_sub(VISIBLE_ROWS);
    // La rueda sobre la lista solo la desplaza si no cabe; si cabe, cambia
    // de página como en el resto del notch.
    if max_scroll > 0 {
        let w = ui.wheel_in(rows);
        if w > 0.0 {
            *scroll = scroll.saturating_sub(1);
        } else if w < 0.0 {
            *scroll += 1;
        }
    }
    *scroll = (*scroll).min(max_scroll);
    if entries.is_empty() {
        let st = TextStyle::new(EMPTY_SIZE).color(palette::TEXT_DIM).center();
        ui.c.text(&NOTHING, rows, &st);
    }
    for (i, e) in entries.iter().skip(*scroll).take(VISIBLE_ROWS).enumerate() {
        let r = Rect::new(rows.x, rows.y + i as f32 * ROW_H, rows.w, ROW_H);
        let EntrySource::Task(id) = e.source;
        let resp = entry_row(ui, wid("todo"), e, r, today, ROW_SIZE);
        if resp.toggled {
            cmds.extend(check_cmd(e, today));
        }
        // Clic en la hora de una fila: abre el selector DTP-007 para esa tarea.
        if resp.time_clicked {
            let def = e.time.unwrap_or_else(|| default_time(&st.local, Some(today)));
            st.ui.todo.picker = Some(TimePickerState {
                target: PickerTarget::Row(id),
                day_offset: 0,
                hour: (def / 60) as u8,
                minute: (def % 60) as u8,
                has_time: e.time.is_some(),
                manual: e.time.map(fmt_time).unwrap_or_default(),
            });
        }
        // El título abre el planificador con la tarea en el editor.
        if resp.opened {
            cmds.push(Command::OpenPlanner(Some(id)));
        }
    }
    st.cmds.extend(cmds);
}
