//! Lo que el notch muestra cerrado: el reloj, la batería y el ecualizador
//! mientras suena música (y, en planes posteriores, la mascota, los peeks y
//! los HUD).

use crate::commands::{Command, TodoCmd};
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::pages::{water, PageKind};
use crate::state::{AppState, HudKind, Mode, PeekKind, PowerState};
use crate::ui::{wid, wid_n, PillStyle, Ui};
use crate::winfmt;
use notchi_core::closed_formats::{self as cf, Format, Mark, Said};
use notchi_core::closed_layout::{self as cl, Happening, Need, Piece};
use notchi_core::counter::{today, Counter, WATER};
use notchi_core::datetime::LocalDateTime;
use notchi_core::devices::Device;
use notchi_core::equalizer;
use notchi_core::geom::{palette, Color, Point, Rect};
use notchi_core::i18n;
use notchi_core::i18n::Text;
use notchi_core::mirror::Area;
use notchi_core::resources::{chip_mark, Chip, Kind};
use notchi_core::settings::{DateFormat, Settings};
use notchi_core::shown_as::{device_low, headphones, hud_bar, hud_language, hud_level, share, song_notice, ShownAs, Thing};
use notchi_core::timer::Mode as TimerMode;
use notchi_core::todo::alert_label;
use std::rc::Rc;

// Textos del aviso "Es la hora"; el inglés es la clave del catálogo (D171).
const SNOOZE: Text = Text::new("Snooze");
const DONE: Text = Text::new("Done");

/// Qué contenido lleva cada modo: dos modos con la misma clave comparten
/// contenido (no hay fundido cruzado entre ellos).
pub fn content_key(m: &Mode) -> u32 {
    match m {
        Mode::Rest => 1,
        Mode::Closed => 2,
        // El id es la hora en que se creó: lejos de las demás.
        Mode::Open(PageKind::Counter(id)) => id.wrapping_add(100),
        Mode::Open(p) => 10 + p.index() as u32,
        Mode::Lyrics => 20,
        Mode::Peek(_) => 30,
        Mode::Hud(_) => 40,
        Mode::Planner => 50,
    }
}

/// Diámetro del anillo de batería (dp) y su grosor.
pub const RING_D: f32 = 15.0;
const RING_W: f32 = 2.5;
/// Por debajo de este porcentaje el anillo se pone rojo.
const LOW_BATTERY: u8 = 20;

/// Barras del ecualizador, su anchura, su hueco y su altura máxima (dp).
#[derive(Clone, Copy, Debug)]
pub struct Bars {
    playing: bool,
    time: f64,
    color: Color,
    end: Option<Color>,
    peak: Option<f32>,
    fps: f64,
}

impl Bars {
    pub fn sample(s: &Settings, accent: Option<Color>, time: f64) -> Self {
        let mut bars = Self::preview(s, accent, time);
        if s.visualizer.artwork {
            bars.color = Color::hex(0x5ED6A0);
            bars.end = s.visualizer.gradient.then_some(Color::hex(0xA78BFA));
        }
        bars
    }

    pub fn bar_color(s: &Settings, accent: Option<Color>) -> Color {
        let v = &s.visualizer;
        if v.color == notchi_core::skin::WINDOWS {
            accent
        } else {
            notchi_core::skin::parse(&v.color).map(Color::hex)
        }
        .unwrap_or(Color::white(0.95))
    }

    pub fn preview(s: &Settings, accent: Option<Color>, time: f64) -> Self {
        Self {
            playing: true,
            time,
            color: Self::bar_color(s, accent),
            end: None,
            peak: None,
            fps: equalizer::FPS,
        }
    }
}

pub fn equalizer_bars(ui: &mut Ui, c: Point, width: f32, s: &Settings, bars: Bars) {
    let v = &s.visualizer;
    let (n, bw, gap) = v.layout(width);
    let total = bw * n as f32 + gap * (n - 1) as f32;
    for i in 0..n {
        let h = (v.height * v.level(bars.time, bars.playing, i, n, bars.peak)).max(bw);
        let x = c.x - total / 2. + i as f32 * (bw + gap);
        let rect = if v.style == 3 {
            Rect::new(x, c.y + (v.height / 2. - h) * 0.75 - bw / 2., bw, bw)
        } else {
            Rect::new(x, c.y - h / 2., bw, h)
        };
        let color = bars
            .end
            .map_or(bars.color, |end| Color::lerp(bars.color, end, i as f32 / (n - 1) as f32));
        ui.c.fill_rrect(rect, bw / 2., color);
    }
}

/// El recordatorio de un contador (D52, D194) sobre el cuerpo de 310×60 dp: su
/// icono, su texto, lo de hoy frente al objetivo y un botón que apunta.
pub fn draw_counter_peek(ui: &mut Ui, st: &mut AppState, body: Rect, id: u32) {
    let Some(c) = st.settings.counter(id) else {
        return;
    };
    let at = |x: f32, y: f32, w: f32, h: f32| Rect::new(body.x + x, body.y + y, w, h);
    ui.c.icon(water::icon(&c), at(21.0, 19.0, 22.0, 22.0), c.tint());
    let title = c.reminder_text();
    let own = !c.is_water() || !c.remind.text.trim().is_empty();
    let st_title = TextStyle::new(13.0).weight(Weight::Semibold).user_if(own);
    // Un texto largo ocupa las dos líneas, sin lo de hoy.
    if ui.c.measure(title, &st_title, f32::MAX).0 > 160.0 {
        ui.c.text(title, at(56.0, 11.0, 160.0, 38.0), &st_title.wrap());
    } else {
        let sub = c.day_line_as(
            today(&st.store.counts, id, &st.local),
            st.settings.shown_as.get(Thing::CounterNotice),
        );
        // Sin nada debajo, centrado.
        let y = if sub.is_empty() { 21.0 } else { 13.0 };
        ui.c.text(title, at(56.0, y, 160.0, 18.0), &st_title);
        ui.c.text(&sub, at(56.0, 32.0, 160.0, 14.0), &TextStyle::new(11.5).color(palette::TEXT_DIM));
    }
    let step = c.buttons()[0];
    let r = at(222.0, 19.0, 72.0, 22.0);
    let label = water::drink_label(&c, step);
    if ui
        .pill(wid_n("peek.drink", id as u64), r, &label, None, PillStyle::Primary(c.tint()))
        .clicked
    {
        st.cmds.push(Command::Count(id, step));
    }
}

// Textos de los avisos del sistema; el inglés es la clave del catálogo (D171).
const CHARGING: Text = Text::new("Charging");
const ON_BATTERY: Text = Text::new("On battery");
const CONNECTED: Text = Text::new("Connected");
const NO_INTERNET: Text = Text::new("No internet");
const CONNECTION_LOST: Text = Text::new("Connection lost");
const BACK_ONLINE: Text = Text::new("Back online");
const ETHERNET: Text = Text::new("Ethernet");
const LOW_BATTERY_TEXT: Text = Text::new("Low battery");
const FULLY_CHARGED: Text = Text::new("Fully charged");

/// El icono de un tipo de dispositivo.
pub fn device_icon(kind: notchi_core::devices::DeviceKind) -> Icon {
    use notchi_core::devices::DeviceKind;
    match kind {
        DeviceKind::Mouse => Icon::Mouse,
        DeviceKind::Keyboard => Icon::Keyboard,
        DeviceKind::Headset => Icon::Headphones,
        DeviceKind::Gamepad => Icon::Gamepad,
        DeviceKind::Other => Icon::Battery,
    }
}

/// Si un dispositivo está cargando, su batería y su color: rojo si queda poca y
/// no carga.
pub fn device_level(d: &Device, threshold: u8) -> (bool, Option<u8>, Color) {
    let charging = d.battery.and_then(|b| b.charging) == Some(true);
    let fill = match d.battery {
        Some(b) if b.percent <= threshold && !charging => palette::RED,
        Some(_) => palette::GREEN,
        None => Color::white(0.6),
    };
    (charging, d.battery.map(|b| b.percent), fill)
}

/// Título y subtítulo de un aviso del sistema (spec de avisos y HUDs, 5.1),
/// como se hayan elegido.
pub fn system_peek_text(kind: &PeekKind, how: &ShownAs) -> (String, String) {
    let pct = |p: &Option<u8>| p.map(|p| share(p, how.get(Thing::ChargerNotice))).unwrap_or_default();
    // Sin el nombre de la red ni el "Conectado", solo el título.
    let named = |sub: String| if how.get(Thing::NetworkNotice) == 0 { sub } else { String::new() };
    let connected = if headphones(how.get(Thing::HeadphonesNotice)).0 {
        CONNECTED.get()
    } else {
        ""
    };
    let (title, sub) = match kind {
        PeekKind::Charger { charging: true, percent } => (CHARGING.to_string(), pct(percent)),
        PeekKind::Charger { charging: false, percent } => (ON_BATTERY.to_string(), pct(percent)),
        PeekKind::Headphones { name, .. } => (name.clone(), connected.to_string()),
        PeekKind::Network { online: false, .. } => (NO_INTERNET.to_string(), named(CONNECTION_LOST.to_string())),
        PeekKind::Network { online: true, name } => (BACK_ONLINE.to_string(), named(name.clone().unwrap_or_else(|| ETHERNET.to_string()))),
        PeekKind::LowBattery { name, percent, .. } => (name.clone(), device_low(*percent, how.get(Thing::DeviceNotice))),
        PeekKind::Song { title, artist } => song_notice(title, artist, how.get(Thing::SongNotice)),
        PeekKind::PcBattery { low, percent } => (
            if *low { LOW_BATTERY_TEXT } else { FULLY_CHARGED }.to_string(),
            share(*percent, how.get(Thing::PcBatteryNotice)),
        ),
        PeekKind::Rule { text } => (text.clone(), String::new()),
        PeekKind::Counter(_)
        | PeekKind::Task(_)
        | PeekKind::AskAutostart
        | PeekKind::Welcome
        | PeekKind::NewLook
        | PeekKind::Unsaved(_)
        | PeekKind::AutostartRefused => (String::new(), String::new()),
    };
    (title, sub)
}

/// Un aviso del sistema (spec de avisos y HUDs, 5.1) sobre el cuerpo de
/// 310×60: su icono, título y subtítulo, y la batería de los auriculares.
pub fn draw_system_peek(ui: &mut Ui, body: Rect, kind: &PeekKind, how: &ShownAs) {
    let at = |x: f32, y: f32, w: f32, h: f32| Rect::new(body.x + x, body.y + y, w, h);
    let icon_c = Point::new(body.x + 32.0, body.y + 30.0);
    let mut title_w = 190.0;
    let ring = |ui: &mut Ui, pct: u8, fill: Color| ui.c.ring(icon_c, 11.0, 2.8, pct as f32 / 100.0, fill.with_alpha(0.28), fill);
    match kind {
        PeekKind::Charger { charging, percent } => {
            let fill = if *charging {
                palette::GREEN
            } else if percent.is_some_and(|p| p < LOW_BATTERY) {
                palette::RED
            } else {
                Color::white(0.96)
            };
            ring(ui, percent.unwrap_or(0), fill);
            if *charging {
                ui.c.icon(Icon::Bolt, Rect::from_center(icon_c, 12.0, 12.0), Color::white(0.95));
            }
        }
        PeekKind::Headphones { battery, .. } => {
            ui.c.icon(Icon::Headphones, Rect::from_center(icon_c, 22.0, 22.0), palette::TEXT);
            if let Some(b) = battery.as_ref().filter(|_| headphones(how.get(Thing::HeadphonesNotice)).1) {
                title_w = 150.0;
                let c = Point::new(body.x + 236.0, body.y + 30.0);
                ui.c.ring(c, 8.0, 2.5, *b as f32 / 100.0, palette::GREEN.with_alpha(0.28), palette::GREEN);
                let st = TextStyle::new(13.0).weight(Weight::Semibold).end().tabular();
                ui.c.text(&notchi_core::i18n::percent(*b), at(248.0, 21.0, 44.0, 18.0), &st);
            }
        }
        PeekKind::Network { online, .. } => {
            let (icon, color) = if *online {
                (Icon::Wifi, palette::GREEN)
            } else {
                (Icon::WifiOff, palette::ORANGE)
            };
            ui.c.icon(icon, Rect::from_center(icon_c, 22.0, 22.0), color);
        }
        PeekKind::LowBattery { kind, percent, .. } => {
            ring(ui, *percent, palette::RED);
            ui.c.icon(device_icon(*kind), Rect::from_center(icon_c, 13.0, 13.0), Color::white(0.95));
        }
        PeekKind::Song { .. } => {
            title_w = 230.0;
            ui.c.icon(Icon::Music, Rect::from_center(icon_c, 20.0, 20.0), palette::TEXT);
        }
        PeekKind::PcBattery { low, percent } => {
            ring(ui, *percent, if *low { palette::RED } else { palette::GREEN });
        }
        // El texto de una regla, en una o dos líneas (hasta 80 letras).
        PeekKind::Rule { text } => {
            ui.c.icon(Icon::Bolt, Rect::from_center(icon_c, 20.0, 20.0), palette::YELLOW);
            let st = TextStyle::new(13.0).weight(Weight::Semibold).wrap().user();
            ui.c.text(text, at(56.0, 11.0, 240.0, 38.0), &st);
            return;
        }
        PeekKind::Counter(_)
        | PeekKind::Task(_)
        | PeekKind::AskAutostart
        | PeekKind::Welcome
        | PeekKind::NewLook
        | PeekKind::Unsaved(_)
        | PeekKind::AutostartRefused => return,
    }
    let (title, sub) = system_peek_text(kind, how);
    // El nombre de un dispositivo, una red o una canción no se encoge.
    let song = matches!(kind, PeekKind::Song { .. });
    let named = song || matches!(kind, PeekKind::Headphones { .. } | PeekKind::LowBattery { .. });
    let network = matches!(kind, PeekKind::Network { name: Some(_), .. });
    let st = TextStyle::new(13.0).weight(Weight::Semibold).user_if(named);
    // Si se eligió no enseñar nada debajo, centrado.
    let alone = sub.is_empty() && !system_peek_text(kind, &ShownAs::default()).1.is_empty();
    ui.c.text(&title, at(56.0, if alone { 21.0 } else { 12.5 }, title_w, 18.0), &st);
    let st = TextStyle::new(11.5).color(palette::TEXT_DIM).user_if(song || network);
    ui.c.text(&sub, at(56.0, 33.0, title_w, 14.0), &st);
}

// Textos de los HUDs; el inglés es la clave del catálogo (D171).
const MUTE: Text = Text::new("Mute");
const CAPS_ON: Text = Text::new("Caps Lock on");
const CAPS_OFF: Text = Text::new("Caps Lock off");
const CAPS: Text = Text::new("Caps Lock");

/// El texto principal de un HUD, como se haya elegido: el nivel, "Mute", Bloq
/// Mayús o el nombre corto del idioma. Vacío, solo el icono (y su barra).
pub fn hud_value(k: &HudKind, how: &ShownAs) -> String {
    let caps = how.get(Thing::HudCaps);
    match k {
        HudKind::Volume { muted: true, .. } if how.get(Thing::HudMute) == 0 => MUTE.to_string(),
        HudKind::Volume { muted: true, .. } => String::new(),
        HudKind::Volume { level, .. } | HudKind::Brightness(level) => hud_level(*level, how.get(Thing::HudLevel)),
        HudKind::CapsLock(_) if caps == 1 => CAPS.to_string(),
        HudKind::CapsLock(_) if caps == 2 => String::new(),
        HudKind::CapsLock(true) => CAPS_ON.to_string(),
        HudKind::CapsLock(false) => CAPS_OFF.to_string(),
        HudKind::Language { .. } if !hud_language(how.get(Thing::HudLanguage)).0 => String::new(),
        HudKind::Language { short, .. } => short.clone(),
    }
}

/// Lo que ocupa un texto con su hueco delante; uno vacío, nada.
fn with_gap(w: f32) -> f32 {
    if w > 0.0 {
        w + 8.0
    } else {
        0.0
    }
}

/// Un HUD compacto (spec de avisos y HUDs, 5.2) sobre el cuerpo de 220×36:
/// icono, barra y número; Bloq Mayús, idioma y un nivel sin barra, centrados.
pub fn draw_hud(ui: &mut Ui, body: Rect, k: &HudKind, how: &ShownAs) {
    let cy = body.y + body.h / 2.0;
    let value = hud_value(k, how);
    match k {
        HudKind::Volume { level, .. } | HudKind::Brightness(level) => {
            let muted = matches!(k, HudKind::Volume { muted: true, .. });
            let (icon, fill) = match k {
                HudKind::Brightness(_) => (Icon::Sun, palette::YELLOW),
                _ if muted => (Icon::VolumeMute, Color::white(0.35)),
                _ => (Icon::Volume, Color::white(0.96)),
            };
            let st = TextStyle::new(13.0).weight(Weight::Semibold).end().tabular();
            let color = if muted { palette::RED } else { palette::TEXT };
            if !hud_bar(how.get(Thing::HudLevel)) {
                let tw = ui.c.measure(&value, &st, body.w).0;
                let x0 = body.x + (body.w - 16.0 - with_gap(tw)) / 2.0;
                ui.c.icon(icon, Rect::new(x0, cy - 8.0, 16.0, 16.0), palette::TEXT);
                ui.c.text(&value, Rect::new(x0 + 24.0, body.y, tw + 2.0, body.h), &st.color(color));
                return;
            }
            ui.c.icon(icon, Rect::from_center(Point::new(body.x + 22.0, cy), 16.0, 16.0), palette::TEXT);
            let (track_w, value_w) = hud_value_layout(ui.c.measure(&value, &st, body.w).0);
            let track = Rect::new(body.x + 40.0, cy - 2.0, track_w - 6.0, 4.0);
            ui.c.fill_rrect(track, 2.0, palette::TRACK);
            let w = track.w * (*level).min(100) as f32 / 100.0;
            if w > 0.0 {
                ui.c.fill_rrect(Rect::new(track.x, track.y, w.max(4.0), track.h), 2.0, fill);
            }
            ui.c.text(
                &value,
                Rect::new(body.x + 40.0 + track_w, body.y, value_w, body.h),
                &st.color(color),
            );
        }
        HudKind::CapsLock(on) => {
            let st = TextStyle::new(13.0).weight(Weight::Semibold);
            let (tw, _) = ui.c.measure(&value, &st, body.w);
            let pill_w = 24.0;
            let x0 = body.x + (body.w - (pill_w + with_gap(tw))) / 2.0;
            let pill = Rect::new(x0, cy - 9.0, pill_w, 18.0);
            let (bg, ink) = if *on {
                (palette::GREEN, palette::ON_ACCENT_DARK)
            } else {
                (palette::SURFACE, palette::TEXT_DIM)
            };
            ui.c.fill_rrect(pill, 9.0, bg);
            ui.c.icon(Icon::CapsLock, Rect::from_center(pill.center(), 13.0, 13.0), ink);
            ui.c.text(&value, Rect::new(pill.x + pill_w + 8.0, body.y, tw + 2.0, body.h), &st);
        }
        HudKind::Language { layout, .. } => {
            let st = TextStyle::new(13.0).weight(Weight::Semibold);
            // El nombre de la distribución lo da Windows en su idioma.
            let dim = TextStyle::new(11.5).color(palette::TEXT_DIM).user();
            let (sw, _) = ui.c.measure(&value, &st, body.w);
            let (short, named) = hud_language(how.get(Thing::HudLanguage));
            // Solo, el nombre es el texto principal y tiene el sitio del otro.
            let (dim, most) = if short { (dim, 110.0) } else { (st.user(), 150.0) };
            let lw = if named { ui.c.measure(layout, &dim, most).0.min(most) } else { 0.0 };
            let x0 = body.x + (body.w - (16.0 + with_gap(sw) + with_gap(lw))) / 2.0;
            ui.c.icon(Icon::Keyboard, Rect::new(x0, cy - 8.0, 16.0, 16.0), palette::TEXT);
            ui.c.text(&value, Rect::new(x0 + 24.0, body.y, sw + 2.0, body.h), &st);
            if named {
                let x = x0 + 24.0 + with_gap(sw);
                ui.c.text(layout, Rect::new(x, body.y, lw + 2.0, body.h), &dim);
            }
        }
    }
}

/// Lo que dos botones largos toman del texto de su aviso (D201).
const PILLS_MORE: f32 = 40.0;

/// El aviso "Time's up" de una tarea (spec 6.4, D75), 310×60: el reloj del
/// color de su lista, su título, "Time's up · 09:30", y Snooze y Done.
pub fn draw_task_peek(ui: &mut Ui, st: &mut AppState, body: Rect, id: u64) {
    let at = |x: f32, y: f32, w: f32, h: f32| Rect::new(body.x + x, body.y + y, w, h);
    let todo = &st.store.todo;
    let Some(task) = todo.task(id) else {
        return;
    };
    let color = todo.list(task.list).color.color();
    ui.c.icon(Icon::Clock, at(21.0, 20.0, 20.0, 20.0), color);
    let title = TextStyle::new(13.0).weight(Weight::Semibold).user();
    let pills = [at(184.0, 19.0, 66.0, 22.0), at(254.0, 19.0, 46.0, 22.0)];
    let [snooze_r, done_r] = ui.pill_pair(pills, [&SNOOZE, &DONE], PILLS_MORE);
    let w = snooze_r.x - 4.0 - (body.x + 52.0);
    ui.c.text(&task.title, at(52.0, 12.0, w, 18.0), &title);
    let dim = TextStyle::new(11.5).color(palette::TEXT_DIM);
    let how = st.settings.shown_as.get(Thing::TaskNotice);
    let mut sub = alert_label(task, &st.local, how);
    // La hora y lo que falta, si no caben juntas, solo lo segundo.
    if how == 2 && !ui.c.fits(&sub, &dim, w) {
        sub = alert_label(task, &st.local, 1);
    }
    ui.c.text(&sub, at(52.0, 31.0, w, 14.0), &dim);
    let snooze = ui.pill(wid("peek.snooze"), snooze_r, &SNOOZE, None, PillStyle::Neutral);
    if snooze.clicked {
        st.cmds.push(Command::Todo(TodoCmd::Snooze(id)));
    }
    let done = ui.pill(wid("peek.done"), done_r, &DONE, None, PillStyle::Primary(color));
    if done.clicked {
        st.cmds.push(Command::Todo(TodoCmd::Check(id)));
    }
}

const ASK_TITLE: Text = Text::new("Start with Windows?");
const ASK_SUB: Text = Text::new("Change it in Settings");
const ASK_NO: Text = Text::new("No");
const ASK_YES: Text = Text::new("Yes");

/// La pregunta de arranque con Windows (D510), 310×60 como los demás avisos:
/// el rayo, la pregunta y No y Sí. Nada se escribe en la clave Run hasta que
/// el usuario pulsa Sí.
pub fn draw_autostart_peek(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let pills = [
        (wid("peek.ask_no"), 214.0, 40.0, ASK_NO.get()),
        (wid("peek.ask_yes"), 258.0, 42.0, ASK_YES.get()),
    ];
    if let Some(yes) = ask_peek(ui, body, &ASK_TITLE, &ASK_SUB, pills) {
        st.cmds.push(Command::AnswerAutostart(yes));
    }
}

/// El icono (el rayo, o el que avisa de un fallo) y las dos líneas de un aviso
/// con botones.
fn ask_text(ui: &mut Ui, body: Rect, (icon, color): (Icon, Color), title: &str, sub: &str, w: f32) {
    ui.c.icon(icon, Rect::new(body.x + 21.0, body.y + 20.0, 20.0, 20.0), color);
    let sub_st = TextStyle::new(11.0).color(palette::TEXT_DIM);
    // Si ni encogido cabe, en dos líneas, y el título les hace sitio.
    let (y, sub_y, sub_h, sub_st) = if ui.c.fits(sub, &sub_st, w) {
        (12.0, 31.0, 14.0, sub_st)
    } else {
        (5.0, 23.0, 32.0, sub_st.wrap())
    };
    let st = TextStyle::new(12.5).weight(Weight::Semibold);
    ui.c.text(title, Rect::new(body.x + 50.0, body.y + y, w, 18.0), &st);
    ui.c.text(sub, Rect::new(body.x + 50.0, body.y + sub_y, w, sub_h), &sub_st);
}

/// Un aviso con dos botones (su id, `x`, ancho y rótulo), el segundo en azul:
/// `true` si se pulsó ese y `false` si el otro.
fn ask_peek(ui: &mut Ui, body: Rect, title: &str, sub: &str, pills: [(crate::ui::WidgetId, f32, f32, &str); 2]) -> Option<bool> {
    let rects = pills.map(|(_, x, w, _)| Rect::new(body.x + x, body.y + 19.0, w, 22.0));
    let rects = ui.pill_pair(rects, pills.map(|p| p.3), PILLS_MORE);
    ask_text(
        ui,
        body,
        (Icon::Bolt, palette::TEXT),
        title,
        sub,
        rects[0].x - 4.0 - (body.x + 50.0),
    );
    let [no, yes] = [PillStyle::Neutral, PillStyle::Primary(palette::BLUE)];
    let mut hit = |i: usize, style| ui.pill(pills[i].0, rects[i], pills[i].3, None, style).clicked;
    let (no, yes) = (hit(0, no), hit(1, yes));
    (no || yes).then_some(yes)
}

/// La bienvenida cuando no toca abrir su ventana (D182): Configurar la abre.
pub fn draw_welcome_peek(ui: &mut Ui, st: &mut AppState, body: Rect) {
    ask_text(
        ui,
        body,
        (Icon::Bolt, palette::TEXT),
        notchi_core::t!("Welcome to Notchi"),
        notchi_core::t!("Make it yours in a minute"),
        158.0,
    );
    let style = PillStyle::Primary(palette::BLUE);
    let r = Rect::new(body.x + 214.0, body.y + 19.0, 86.0, 22.0);
    if ui.pill(wid("peek.welcome"), r, notchi_core::t!("Set up"), None, style).clicked {
        st.cmds.push(Command::OpenWelcome);
    }
}

/// Los cambios no se guardan (D390): por qué, y el botón que abre
/// Configuración, donde sigue dicho mientras dure. Es el engranaje de la
/// cabecera y no la palabra: el texto se queda con el sitio.
pub fn draw_unsaved_peek(ui: &mut Ui, st: &mut AppState, body: Rect, cause: notchi_core::unsaved::Cause) {
    failed_peek(ui, st, body, notchi_core::unsaved::title(), cause.text());
}

/// "Iniciar con Windows" no se pudo cambiar (D450).
pub fn draw_autostart_refused_peek(ui: &mut Ui, st: &mut AppState, body: Rect) {
    failed_peek(ui, st, body, notchi_core::t!("Start with Windows"), autostart_refused());
}

fn autostart_refused() -> &'static str {
    notchi_core::t!("Windows or your antivirus didn't allow it")
}

/// Lo mismo en la línea de abajo de Configuración, donde no hay título.
pub fn autostart_refused_line() -> String {
    format!("{} · {}", notchi_core::t!("Start with Windows"), autostart_refused())
}

/// Un aviso de que algo falló: qué, por qué y el engranaje.
fn failed_peek(ui: &mut Ui, st: &mut AppState, body: Rect, title: &str, why: &str) {
    ask_text(ui, body, (Icon::Info, palette::ORANGE), title, why, 206.0);
    let r = Rect::new(body.x + 264.0, body.y + 19.0, 36.0, 22.0);
    let style = PillStyle::Primary(palette::BLUE);
    if ui.pill(wid("peek.unsaved"), r, "", Some(Icon::Gear), style).clicked {
        st.cmds.push(Command::OpenSettings);
    }
}

/// El aspecto de serie nuevo (D182): nada cambia hasta verlo y aplicarlo.
pub fn draw_look_peek(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let (title, sub) = (notchi_core::t!("A new default look"), notchi_core::t!("Nothing changes by itself"));
    let (no, see) = (notchi_core::t!("Not now"), notchi_core::t!("See", ctx = "new look"));
    let pills = [(wid("peek.look_no"), 196.0, 60.0, no), (wid("peek.look_see"), 260.0, 40.0, see)];
    if let Some(yes) = ask_peek(ui, body, title, sub, pills) {
        st.cmds.push(Command::AnswerLook(yes));
    }
}

/// Lo que pinta una ranura del notch cerrado (D175). Lo comparten el notch y
/// la vista previa de Configuración, que pone datos de ejemplo.
pub enum Shown<'a> {
    Text(Rc<str>),
    /// Un anillo: lo lleno (0–1), su color y el icono de dentro.
    Ring(f32, Color, Option<Icon>),
    /// El ecualizador, bailando o en reposo, y la hora de sus barras.
    Equalizer(Bars),
    /// La miniatura del vídeo o la carátula de la canción; sin ella todavía,
    /// su hueco.
    Thumb(Option<&'a crate::gfx::Image>),
    /// La carátula de ejemplo de Configuración.
    SampleCover,
    /// Un recurso del PC, y con cuál de sus formas ([`Chip::forms`]).
    Figure(Rc<Chip>, usize),
    /// Un texto con algo delante o con uno más corto para cuando no cabe, y
    /// con cuál: entero (0) o el que toque de `Said::less`.
    Said(Rc<(Said, Lead)>, usize),
}

/// Lo que va delante del texto de una pieza: un icono y su color, o un anillo
/// con lo lleno, su color y el icono de dentro.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lead {
    Icon(Icon, Color),
    Ring(f32, Color, Option<Icon>),
}

/// Lo que mide el icono y, con su hueco, lo que ocupa; y lo mismo del anillo.
const LEAD_ICON: (f32, f32) = (13.0, 17.0);
const LEAD_RING: (f32, f32) = (RING_D, 20.0);

impl Lead {
    fn size(self) -> (f32, f32) {
        match self {
            Lead::Icon(..) => LEAD_ICON,
            Lead::Ring(..) => LEAD_RING,
        }
    }

    /// Dibujado en `r`; `ink`, el color de los iconos donde el fondo no es el
    /// negro del notch.
    #[inline(never)] // D178
    pub fn draw(self, ui: &mut Ui, r: Rect, ink: Option<Color>) {
        match self {
            Lead::Icon(icon, color) => ui.c.icon(icon, r, ink.unwrap_or(color)),
            Lead::Ring(frac, color, icon) => {
                ring(ui, r.center(), frac, color, icon, ink.unwrap_or(Color::white(0.95)));
            }
        }
    }
}

/// Lo escrito en su formato, con lo que esa pieza lleva delante según diga: su
/// icono o su anillo. El anillo solo y el texto solo son los de siempre.
#[inline(never)] // D178
fn told(said: Said, icon: (Icon, Color), ring: (f32, Color, Option<Icon>)) -> Shown<'static> {
    let lead = match said.mark {
        Mark::Ring if said.text.is_empty() => return Shown::Ring(ring.0, ring.1, ring.2),
        Mark::Ring => Lead::Ring(ring.0, ring.1, ring.2),
        _ => Lead::Icon(icon.0, icon.1),
    };
    if said.mark == Mark::None && said.less.is_empty() {
        return Shown::Text(said.text.into());
    }
    Shown::Said(Rc::new((said, lead)), 0)
}

/// Lo que pasa ahora, para "Comportamiento predeterminado": el Pomodoro en marcha,
/// música sonando (no un vídeo) o en pausa tras sonar (D612), o un vídeo con su miniatura (o esperándola,
/// para no cambiar dos veces de disposición, D158).
pub fn happening(st: &AppState) -> Happening {
    let m = st.media.as_ref();
    Happening {
        pomodoro: st.timer.counting(&st.pomodoro, st.wall).is_some(),
        music: m.is_some_and(|m| m.is_playing() && !m.is_video()),
        video: m.is_some_and(|m| m.is_video() && m.has_cover()),
        cover: m.is_some_and(|m| !m.is_video() && m.has_cover()),
        held: st.cover_hold.held(),
        battery_back: st.power.has_battery && st.cover_hold.battery_due(st.now, st.settings.closed.cover_wait(st.on_battery())),
    }
}

/// Lo que puede llevar delante un contador: su icono y su anillo, con lo
/// apuntado (`n`) frente a su objetivo; sin objetivo, lleno desde el primer
/// toque.
fn counter_marks(c: &Counter, n: u32) -> Marks {
    let (icon, tint) = (water::icon(c), c.tint());
    let frac = (n as f32 / c.goal.max(1) as f32).min(1.0);
    ((icon, tint), (frac, tint, Some(icon)))
}

/// Un contador en su formato, con lo de hoy.
fn counter_now(p: Piece, id: u32, st: &AppState) -> Option<Shown<'static>> {
    let c = st.settings.counter(id)?;
    let n = today(&st.store.counts, id, &st.local);
    let (icon, ring) = counter_marks(&c, n);
    Some(told(cf::counter(st.settings.closed.formats.get(p), &c, n), icon, ring))
}

/// Lo que puede llevar delante una pieza: su icono y su anillo.
type Marks = ((Icon, Color), (f32, Color, Option<Icon>));

/// La que no tiene anillo.
const NO_RING: (f32, Color, Option<Icon>) = (0.0, palette::TEXT, None);

/// La batería del equipo o la de un dispositivo, con `device` su icono: en
/// rojo si queda poca.
fn battery_marks(pct: u8, charging: bool, color: Color, device: Option<Icon>) -> Marks {
    let inside = if charging { Some(Icon::Bolt) } else { device };
    let low = color == palette::RED;
    (
        (inside.unwrap_or(Icon::Battery), if low { color } else { palette::TEXT }),
        (pct as f32 / 100.0, color, inside),
    )
}

/// El icono de un recurso del PC.
fn kind_icon(k: Kind) -> Icon {
    match k {
        Kind::Memory => Icon::Memory,
        Kind::Disk => Icon::Disk,
        Kind::Space => Icon::Drive,
        _ => Icon::Cpu,
    }
}

/// Lo que se cuenta y su icono.
fn counted(mode: TimerMode, p: &notchi_core::pomodoro::Pomodoro) -> (&str, Icon) {
    match mode {
        TimerMode::Pomodoro => (p.now_name(), if p.phase.is_break() { Icon::Coffee } else { Icon::Timer }),
        TimerMode::Countdown => (notchi_core::t!("Countdown"), Icon::Hourglass),
        TimerMode::Stopwatch => (notchi_core::t!("Stopwatch"), Icon::Clock),
    }
}

/// Lo que enseña ahora la pieza `p`, o nada.
fn shown_now(p: Piece, st: &AppState) -> Option<Shown<'_>> {
    let s = &st.settings;
    let media = st.media.as_ref();
    // El Pomodoro o, si no corre, la cuenta atrás o el cronómetro (D189).
    let counting = || st.timer.counting(&st.pomodoro, st.wall);
    let f = s.closed.formats.get(p);
    match p {
        Piece::Nothing => None,
        Piece::Time | Piece::TimeSeconds | Piece::Date | Piece::DateTime => clock_text(p, s, &st.local),
        Piece::Battery => {
            let (icon, ring) = power_marks(&st.power)?;
            Some(told(cf::battery(f, st.power.percent?, ""), icon, ring))
        }
        Piece::Equalizer => media.map(|m| {
            let mut bars = Bars::preview(s, st.eq_accent, st.now);
            bars.playing = m.is_playing();
            bars.peak = st.eq_peak;
            bars.fps = s.visualizer.rate(st.on_battery());
            if s.visualizer.artwork {
                bars.color = m.art_color.unwrap_or(bars.color);
                if s.visualizer.gradient {
                    bars.end = m.art.as_ref().zip(m.art_color).map(|(art, base)| art.gradient_end(base));
                }
            }
            Shown::Equalizer(bars)
        }),
        Piece::VideoThumb | Piece::Cover => media
            .filter(|m| m.has_cover() && m.is_video() == (p == Piece::VideoThumb))
            .map(|m| Shown::Thumb(m.art.as_ref())),
        Piece::Song => media.map(|m| Shown::Text(cf::song(f, &m.title, &m.artist).into())),
        Piece::Pomodoro | Piece::PomodoroSeconds => counting().map(|(m, v)| {
            let min = m.minutes(v);
            let time = if p == Piece::Pomodoro {
                i18n::minutes(min as u64)
            } else {
                m.fmt(v)
            };
            let (name, icon) = counted(m, &st.pomodoro);
            told(cf::timer(f, time, min, name), (icon, palette::TEXT), NO_RING)
        }),
        Piece::Water => counter_now(p, WATER, st),
        Piece::Counter(id) => counter_now(p, id, st),
        Piece::Resource(k) => figure_now(k, st),
        Piece::Tasks => {
            let (done, total) = st.store.todo.counter(notchi_core::datetime::Date::of(&st.local));
            (total > done).then(|| told(cf::tasks(f, done, total), (Icon::ListChecks, palette::TEXT), NO_RING))
        }
        Piece::DeviceBattery => {
            let d = &s.devices;
            let (bar, _) = st.devices.bar(&d.hidden, 1);
            let dev = bar.into_iter().next()?;
            let (charging, pct, color) = device_level(&dev, d.low_threshold);
            let pct = pct?;
            let (icon, ring) = battery_marks(pct, charging, color, Some(device_icon(dev.kind)));
            Some(told(cf::battery(f, pct, &dev.name), icon, ring))
        }
    }
}

/// La cifra de un recurso, o nada si este PC no lo da. Sin ninguna lectura, o
/// con una de hace más de 90 s, "—": tiene que salir para que se mida.
#[inline(never)] // D178
pub fn figure_now(k: Kind, st: &AppState) -> Option<Shown<'static>> {
    let s = &st.settings;
    let chip = match st.chips.iter().find(|(x, _)| *x == k) {
        Some((_, None)) => return None,
        Some((_, Some(c))) if !c.expired(crate::services::resources::now()) => c.clone(),
        _ => Rc::new(Chip::blank(k, s.resource_units(), s.resources.limits())?),
    };
    Some(Shown::Figure(chip, 0))
}

/// Lo que enseña la pieza `p` en la vista previa de Configuración: la hora y
/// la fecha de verdad, con los formatos elegidos, y datos de ejemplo en lo
/// demás (el ecualizador quieto, para no pedir frames).
pub fn sample_shown(p: Piece, s: &Settings, local: &LocalDateTime) -> Option<Shown<'static>> {
    match p {
        Piece::Nothing => None,
        Piece::Time | Piece::TimeSeconds | Piece::Date | Piece::DateTime => clock_text(p, s, local),
        Piece::Equalizer => Some(Shown::Equalizer(Bars::sample(s, None, 0.4))),
        Piece::VideoThumb => Some(Shown::Thumb(None)),
        Piece::Cover => Some(Shown::SampleCover),
        Piece::Resource(k) => {
            let c = Chip::example(k, s.resource_units(), s.resources.limits())?;
            Some(Shown::Figure(Rc::new(c), 0))
        }
        _ => {
            let (icon, ring) = sample_marks(p, s)?;
            Some(told(cf::example(p, s.closed.formats.get(p), s), icon, ring))
        }
    }
}

/// Lo que lleva delante cada pieza en su ejemplo; `None`, un contador que ya
/// no está.
#[inline(never)] // D178
fn sample_marks(p: Piece, s: &Settings) -> Option<Marks> {
    let count = |id: u32| s.counter(id).map(|c| counter_marks(&c, cf::sample_count(&c)));
    let icon = match p {
        Piece::Battery => return Some(battery_marks(cf::SAMPLE_BATTERY, false, palette::GREEN, None)),
        Piece::DeviceBattery => {
            return Some(battery_marks(cf::SAMPLE_DEVICE, false, palette::GREEN, Some(Icon::Headphones)));
        }
        Piece::Water => return count(WATER),
        Piece::Counter(id) => return count(id),
        Piece::Tasks => Icon::ListChecks,
        Piece::Resource(k) => kind_icon(k),
        _ => Icon::Timer,
    };
    Some(((icon, palette::TEXT), NO_RING))
}

/// El ejemplo de `p` en el formato `f` para su lista en Configuración: lo que
/// lleva delante y su texto.
pub fn sample_format(p: Piece, f: Format, s: &Settings) -> (Option<Lead>, String) {
    let said = cf::example(p, f, s);
    let lead = sample_marks(p, s).and_then(|(icon, ring)| match said.mark {
        Mark::None => None,
        Mark::Icon => Some(Lead::Icon(icon.0, icon.1)),
        Mark::Ring => Some(Lead::Ring(ring.0, ring.1, ring.2)),
    });
    (lead, cf::sample_text(&said).to_string())
}

/// La hora, la fecha o las dos, con los formatos elegidos (la fecha con las
/// palabras de Windows, D126, D128).
#[inline(never)]
fn clock_text(p: Piece, s: &Settings, local: &LocalDateTime) -> Option<Shown<'static>> {
    Some(Shown::Text(match p {
        Piece::Date => winfmt::date_long(local, s.date_format),
        Piece::DateTime => winfmt::date_and_time(local, s.date_format, s.closed.formats.get(p)),
        Piece::TimeSeconds => winfmt::time_seconds(local),
        _ => winfmt::time_short(local),
    }))
}

/// El color de la batería del equipo: rojo si queda poca y no carga.
pub fn battery_color(pct: u8, charging: bool) -> Color {
    if pct <= LOW_BATTERY && !charging {
        palette::RED
    } else {
        palette::GREEN
    }
}

/// La batería del equipo: verde (roja si queda poca), con el rayo mientras
/// carga. Nada en un PC sin batería.
fn power_marks(p: &PowerState) -> Option<Marks> {
    let pct = p.percent.filter(|_| p.has_battery)?;
    Some(battery_marks(pct, p.charging, battery_color(pct, p.charging), None))
}

/// El anillo de batería centrado en `c` (nada en un PC sin batería).
pub fn draw_battery_ring(ui: &mut Ui, p: &PowerState, c: Point) {
    if let Some((_, (frac, color, icon))) = power_marks(p) {
        draw_ring(ui, c, frac, color, icon);
    }
}

/// Un anillo de 15 dp centrado en `c`, con su icono dentro.
fn draw_ring(ui: &mut Ui, c: Point, frac: f32, color: Color, icon: Option<Icon>) {
    ring(ui, c, frac, color, icon, Color::white(0.95));
}

fn ring(ui: &mut Ui, c: Point, frac: f32, color: Color, icon: Option<Icon>, ink: Color) {
    ui.c.ring(c, RING_D / 2.0, RING_W, frac, color.with_alpha(0.28), color);
    if let Some(icon) = icon {
        ui.c.icon(icon, Rect::from_center(c, 8.0, 8.0), ink);
    }
}

/// Las piezas de las tres ranuras con lo que pasa ahora y lo que enseña
/// cada una.
pub fn closed_now(st: &AppState) -> ([Piece; 3], [Option<Shown<'_>>; 3]) {
    // Con el ahorro con batería, sin el ecualizador si toca (D181).
    let pieces = st.settings.closed_live(st.on_battery()).effective(happening(st));
    (pieces, pieces.map(|p| shown_now(p, st)))
}

/// Lo que pide cada ranura, con sus textos medidos. Si en el ancho de `s` no
/// caben todas las piezas, la fecha más larga pasa a su forma corta, al día y
/// el mes en números y, con la hora, a la hora sola: la primera con la que se
/// ven más piezas (D201). Un recurso, a su cifra sin el nombre.
#[inline(never)] // el notch y sus muestras: una sola copia en el exe
pub fn closed_needs(
    ui: &mut Ui,
    pieces: &[Piece; 3],
    shown: &mut [Option<Shown>; 3],
    local: &LocalDateTime,
    s: &Settings,
    width: cl::Width,
) -> [Need; 3] {
    let mut needs: [Need; 3] = std::array::from_fn(|i| slot_need(ui, pieces[i], &shown[i], s));
    let mut best = needs;
    let all = needs.iter().filter(|n| n.w > 0.0).count();
    let mut most = in_sight(width, &needs);
    // Lo probado en cada ranura, hasta que gane a lo que ya se ve.
    let mut tried: [Option<Shown>; 3] = [None, None, None];
    let mut forms = [0; 3];
    while most < all {
        let mut longest: Option<(usize, Shown)> = None;
        for i in [0, 1, 2] {
            if longest.as_ref().is_none_or(|(l, _)| needs[i].w >= needs[*l].w) {
                longest = shorter(pieces[i], forms[i], &shown[i], local, s).map(|t| (i, t)).or(longest);
            }
        }
        let Some((i, what)) = longest else { break };
        forms[i] += 1;
        tried[i] = Some(what);
        needs[i] = slot_need(ui, pieces[i], &tried[i], s);
        let n = in_sight(width, &needs);
        if n > most {
            (most, best) = (n, needs);
            for (now, new) in shown.iter_mut().zip(&mut tried) {
                if new.is_some() {
                    *now = new.take();
                }
            }
        }
    }
    best
}

#[inline(never)] // D178
fn slot_need(ui: &mut Ui, p: Piece, what: &Option<Shown>, s: &Settings) -> Need {
    if p == Piece::Equalizer {
        let mut need = cl::need(p, what.is_some(), 0.);
        let v = &s.visualizer;
        let w = (v.bars * v.thickness + (v.bars - 1.) * v.gap).clamp(19., 42.);
        need.reserve += w - need.w;
        need.w = w;
        need.least = w;
        need.most = w;
        return need;
    }
    let text_w = match what {
        Some(Shown::Text(t)) => ui.c.measure(t, &closed_style(), 10_000.0).0,
        Some(Shown::Figure(c, form)) => c.room(&c.forms[*form], &mut |t| ui.c.measure(t, &closed_style(), 10_000.0).0),
        Some(Shown::Said(said, form)) => ui.c.measure(said_text(said, *form).0, &closed_style(), 10_000.0).0,
        _ => 0.0,
    };
    // Lo de anillo, escrito, pide lo que cualquier texto.
    let need = match what {
        Some(Shown::Text(_) | Shown::Said(..)) if !p.is_text() => cl::label(text_w),
        _ => cl::need(p, what.is_some(), text_w),
    };
    // Lo elegido más largo que de serie tiene que caber donde se puso. La fecha
    // no: con cualquier separador pasa a su forma corta en el mismo sitio.
    let roomy = p != Piece::DateTime && s.closed.formats.get(p) != Format::Full;
    let need = if roomy && need.text { need.roomy() } else { need };
    if let Some(Shown::Figure(c, form)) = what {
        let form = &c.forms[*form];
        let mark = if c.warns && !form.tight { chip_mark(false).1 } else { 0.0 };
        need.marked(mark + if form.icon { LEAD_ICON.1 } else { 0.0 })
    } else if let Some(Shown::Said(said, form)) = what {
        need.marked(said_text(said, *form).1.map_or(0.0, |l| l.size().1))
    } else if is_own_text(p, s) {
        need.user()
    } else {
        need
    }
}

/// Un recurso en su hueco `r`: pegado al borde en los lados, centrado en el
/// centro. Por encima de su umbral lleva delante el triángulo, porque el color
/// no puede ser la única señal.
#[inline(never)] // D178
fn draw_figure(ui: &mut Ui, c: &Chip, k: Kind, form: usize, r: Rect, slot: usize) {
    let form = &c.forms[form];
    // Con triángulo o sin él, la letra mide lo mismo.
    let mark = chip_mark(form.tight);
    let kept = if !c.high && c.warns && !form.tight { mark.1 } else { 0.0 };
    let warning = c.high.then_some((Lead::Icon(Icon::Warning, palette::ORANGE), mark));
    let icon = form.icon.then_some((Lead::Icon(kind_icon(k), palette::TEXT), LEAD_ICON));
    draw_led(ui, &[warning, icon], kept, c.text(form), &closed_style(), r, slot);
}

/// Un texto en su hueco `r` con lo que lleva delante, cada cosa con lo que mide
/// y lo que ocupa; `kept`, lo que además se guarda sin nada. En un lado va
/// pegado al borde, y en el centro, centrado.
#[inline(never)] // D178
fn draw_led(ui: &mut Ui, leads: &[Option<(Lead, (f32, f32))>], kept: f32, text: &str, st: &TextStyle, r: Rect, slot: usize) {
    let before: f32 = leads.iter().flatten().map(|(_, (_, all))| all).sum();
    let w = ui.c.measure(text, st, 10_000.0).0.ceil().min(r.w - before - kept);
    let used = w + before;
    let mut x = match slot {
        0 => r.x,
        1 => r.x + (r.w - used) / 2.0,
        _ => r.right() - used,
    };
    ui.c.text(text, Rect::new(x + used - w, r.y, w, r.h), st);
    for (lead, (size, all)) in leads.iter().flatten() {
        lead.draw(ui, Rect::new(x, r.center().y - size / 2.0, *size, *size), None);
        x += all;
    }
}

/// El texto de un [`Shown::Said`] en esa forma, y lo que lleva delante.
fn said_text((said, lead): &(Said, Lead), form: usize) -> (&str, Option<Lead>) {
    match form {
        0 => (&said.text, (said.mark != Mark::None).then_some(*lead)),
        n => (&said.less[n - 1], None),
    }
}

/// Cuántas piezas se ven en ese ancho.
#[inline(never)] // D178
fn in_sight(width: cl::Width, n: &[Need; 3]) -> usize {
    cl::place(cl::wanted_width(width, n), n).iter().flatten().count()
}

/// La forma `form` de las cortas de una fecha, de un recurso o de un texto con
/// algo delante (`now`, lo que enseña), de más a menos larga.
#[inline(never)] // D178
fn shorter(p: Piece, form: u8, now: &Option<Shown>, t: &LocalDateTime, s: &Settings) -> Option<Shown<'static>> {
    let next = form as usize + 1;
    match now {
        Some(Shown::Figure(c, _)) => return (next < c.forms.len()).then(|| Shown::Figure(c.clone(), next)),
        Some(Shown::Said(said, _)) => return (next <= said.0.less.len()).then(|| Shown::Said(said.clone(), next)),
        _ => {}
    }
    let f = s.closed.formats.get(p);
    Some(Shown::Text(match (p, form) {
        (Piece::Date, 0) => winfmt::date_long(t, DateFormat::Short),
        (Piece::DateTime, 0) => winfmt::date_and_time(t, DateFormat::Short, f),
        (Piece::Date | Piece::DateTime, 1) => winfmt::day_only(t, (p == Piece::DateTime).then_some(f)),
        (Piece::DateTime, 2) => winfmt::time_short(t),
        _ => return None,
    }))
}

/// Si el texto de la pieza lo escribió el usuario: la canción y la hora con su
/// patrón. Se corta con "…" en vez de quitarse.
fn is_own_text(p: Piece, s: &Settings) -> bool {
    p == Piece::Song || matches!(p, Piece::Time | Piece::TimeSeconds) && s.time_format == notchi_core::settings::TimeFormat::Custom
}

/// El notch cerrado (sección 5.6, D175): cada pieza en su sitio según las
/// reglas de encaje de `closed_layout`. Con el de serie, el de siempre: la
/// pila a x=20, la hora centrada y el ecualizador a 19 del borde derecho; con
/// un vídeo, su miniatura en el sitio de la pila (D158). En modo minimal
/// (6 dp) no cabe nada. Devuelve las piezas que se ven, para el temporizador
/// de las que cuentan segundos y para medir los recursos del PC; también las
/// que se verían si este PC las diera, por si vuelven.
#[inline(never)]
pub fn draw_closed_slots(
    ui: &mut Ui,
    body: Rect,
    pieces: &[Piece; 3],
    shown: &[Option<Shown>; 3],
    needs: &[Need; 3],
    s: &Settings,
    // Lo que lleva a la vista el título de la canción, si se desplaza (D248).
    title: Option<f64>,
) -> [Piece; 3] {
    let mut seen = [Piece::Nothing; 3];
    if body.h < 16.0 {
        return seen;
    }
    for i in 0..3 {
        if pieces[i].resource().is_some() && shown[i].is_none() {
            seen[i] = pieces[i];
        }
    }
    // Los lados los eligió el usuario: el de muestra en Configuración tampoco
    // se da la vuelta.
    let turned = ui.facing(Area::Closed, body);
    let cy = body.center().y;
    for (i, at) in cl::place(body.w, needs).iter().enumerate() {
        let (Some((x, w)), Some(what)) = (at, &shown[i]) else { continue };
        seen[i] = pieces[i];
        let x = body.x + x;
        match what {
            Shown::Text(t) => {
                let st = closed_style().user_if(is_own_text(pieces[i], s));
                let title = title.filter(|_| pieces[i] == Piece::Song);
                ui.title(t, Rect::new(x, body.y, *w, body.h), &st, title)
            }
            Shown::Ring(frac, color, icon) => draw_ring(ui, Point::new(x + w / 2.0, cy), *frac, *color, *icon),
            Shown::Figure(c, form) => {
                let k = pieces[i].resource().unwrap_or(Kind::Cpu);
                draw_figure(ui, c, k, *form, Rect::new(x, body.y, *w, body.h), i);
            }
            Shown::Said(said, form) => {
                let (text, lead) = said_text(said, *form);
                let leads = [lead.map(|l| (l, l.size()))];
                let st = closed_style().user_if(said.0.own && *form == 0);
                draw_led(ui, &leads, 0.0, text, &st, Rect::new(x, body.y, *w, body.h), i);
            }
            Shown::Equalizer(bars) => {
                equalizer_bars(ui, Point::new(x + w / 2.0, cy), *w, s, *bars);
                if bars.playing {
                    ui.request_live_fps(bars.fps);
                }
            }
            Shown::Thumb(_) | Shown::SampleCover => {
                let (x, w) = thumb_span(x, *w, needs[i].w);
                let r = Rect::new(x, cy - CLOSED_THUMB_H / 2.0, w, CLOSED_THUMB_H);
                match what {
                    Shown::Thumb(Some(img)) => ui.c.image(img, r, 5.0),
                    Shown::SampleCover => {
                        ui.c.fill_rrect(r, 5.0, palette::ORANGE);
                        ui.c.icon(Icon::Music, r.inset(4.0, 4.0), palette::TEXT);
                    }
                    _ => ui.c.fill_rrect(r, 5.0, palette::SURFACE),
                }
            }
        }
    }
    ui.unturn(turned);
    seen
}

/// Dónde va la miniatura en un hueco que empieza en `x` y mide `w`: con su
/// ancho (`thumb_w`), centrada; en el centro el hueco es más ancho que ella.
fn thumb_span(x: f32, w: f32, thumb_w: f32) -> (f32, f32) {
    let tw = thumb_w.min(w);
    (x + (w - tw) / 2.0, tw)
}

/// El alto de la miniatura del vídeo y de la carátula (sus anchos, 35,5 y 20,
/// están en `closed_layout`).
const CLOSED_THUMB_H: f32 = 20.0;

pub fn closed_style() -> TextStyle {
    TextStyle::headline().color(palette::TEXT).center().tabular()
}

/// La barra y la caja del valor del HUD de volumen o brillo, según lo
/// que mide el valor: la caja crece con él ("Silencio") y la barra se
/// acorta lo mismo, para que el HUD siga midiendo 220. Sin valor, la barra
/// llega hasta el margen.
fn hud_value_layout(value_w: f32) -> (f32, f32) {
    if value_w <= 0.0 {
        return (166.0, 0.0);
    }
    let value = value_w.ceil().max(40.0);
    (166.0 - value, value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_welcome_and_new_look_notices_fit_in_the_three_languages() {
        // D182: título, frase y botones, sin cortarse ni pisarse.
        use notchi_core::i18n::{scoped, Lang};
        for tag in ["es-ES", "en-US", "fr-FR"] {
            let _l = scoped(Lang::from_tag(tag).unwrap());
            for (name, title, buttons) in [
                ("bienvenida", notchi_core::t!("Welcome to Notchi"), vec![notchi_core::t!("Set up")]),
                (
                    "aspecto",
                    notchi_core::t!("A new default look"),
                    vec![notchi_core::t!("Not now"), notchi_core::t!("See", ctx = "new look")],
                ),
            ] {
                let mut st = AppState::new(Default::default(), Default::default());
                let mut wide = Vec::new();
                let (drawn, g) = crate::paint_bench::paint(312, 60, |ui| {
                    let body = Rect::new(0.0, 0.0, 312.0, 60.0);
                    ui.c.fill_rect(body, Color::hex(0x000000));
                    if name == "aspecto" {
                        draw_look_peek(ui, &mut st, body);
                    } else {
                        draw_welcome_peek(ui, &mut st, body);
                    }
                    let bold = TextStyle::new(12.5).weight(Weight::Semibold);
                    let room = if name == "aspecto" { 142.0 } else { 158.0 };
                    if ui.c.measure(title, &bold, 400.0).0 > room {
                        wide.push(title);
                    }
                });
                assert!(wide.is_empty(), "{tag}: {wide:?}");
                assert!(drawn.iter().any(|d| d.text == title), "{tag}: {drawn:?}");
                for b in buttons {
                    let d = drawn.iter().find(|d| d.text == b).unwrap_or_else(|| panic!("{tag}: {b}"));
                    assert!(d.rect.right() <= 300.5, "{tag}: {d:?}");
                }
                assert!(st.cmds.is_empty(), "pintar no contesta");
                crate::paint_bench::dump(&g, &format!("aviso-{name}-{tag}"));
            }
        }
    }

    #[test]
    fn the_closed_notch_keeps_the_thumbnail_in_the_battery_spot() {
        let mut st = AppState::new(Default::default(), Default::default());
        st.power.has_battery = true;
        st.power.percent = Some(50);
        let left = |st: &AppState| closed_now(st).0[0];
        assert_eq!(left(&st), Piece::Battery);
        let play = |json: &str, st: &mut AppState| match crate::sim::parse(json) {
            Some(crate::events::AppEvent::Media(m)) => st.media = m,
            other => panic!("{other:?}"),
        };
        play(r#"{"media":{"title":"Un vídeo","duration":100,"art":"wide"}}"#, &mut st);
        assert_eq!(left(&st), Piece::VideoThumb);
        st.settings.closed.right = Piece::Nothing;
        assert_eq!(left(&st), Piece::VideoThumb, "no depende del ecualizador");
        st.settings.closed.while_video.piece = Piece::Nothing;
        assert_eq!(left(&st), Piece::Battery, "sin la regla, la pila");
        st.settings.closed.while_video.piece = Piece::VideoThumb;
        play(r#"{"media":{"title":"Un vídeo","video":true}}"#, &mut st);
        assert_eq!(left(&st), Piece::Battery, "sin miniatura, la pila");
        play(r#"{"media":{"title":"Canción","art":"square"}}"#, &mut st);
        assert_eq!(left(&st), Piece::Battery, "una canción en pausa, como siempre");
        // Sonando, su carátula, sea del reproductor que sea (D461).
        let song = r#"{"media":{"title":"Canción","app":"AppleInc.AppleMusicWin","playing":true,"art":"square"}}"#;
        play(song, &mut st);
        assert_eq!(left(&st), Piece::Cover);
        assert!(matches!(closed_now(&st).1[0], Some(Shown::Thumb(Some(_)))));
        play(r#"{"media":{"title":"Canción","playing":true}}"#, &mut st);
        assert_eq!(left(&st), Piece::Battery, "sin carátula, la pila");
        st.settings.closed.cover = false;
        play(song, &mut st);
        assert_eq!(left(&st), Piece::Battery, "apagada, la pila");
        st.settings.closed.right = Piece::Equalizer;
        assert!(matches!(closed_now(&st).1[2], Some(Shown::Equalizer(..))));
        assert!(matches!(closed_now(&st).1[0], Some(Shown::Ring(..))));
    }

    #[test]
    fn the_thumbnail_keeps_its_size_in_the_center() {
        // En un lado el hueco es la miniatura; en el centro, centrada en él.
        assert_eq!(thumb_span(10.0, 35.5, 35.5), (10.0, 35.5));
        assert_eq!(thumb_span(30.0, 90.0, 35.5), (57.25, 35.5));
        assert_eq!(thumb_span(30.0, 20.0, 35.5), (30.0, 20.0), "en un hueco menor, lo que quepa");
    }

    #[test]
    fn pieces_with_nothing_to_show_draw_nothing() {
        let mut st = AppState::new(Default::default(), Default::default());
        st.power.has_battery = false;
        st.settings.closed.left = Piece::Song;
        st.settings.closed.center = Piece::Pomodoro;
        st.settings.closed.right = Piece::Tasks;
        let (_, shown) = closed_now(&st);
        assert!(shown.iter().all(Option::is_none), "sin canción, Pomodoro ni tareas");
        st.settings.closed.left = Piece::Battery;
        st.settings.closed.right = Piece::DeviceBattery;
        let (_, shown) = closed_now(&st);
        assert!(shown[0].is_none() && shown[2].is_none(), "un PC sin batería, ningún dispositivo");
        st.settings.closed.center = Piece::Water;
        assert!(
            matches!(closed_now(&st).1[1], Some(Shown::Ring(..))),
            "el agua siempre tiene su anillo"
        );
    }

    #[test]
    fn a_long_value_shortens_the_bar() {
        assert_eq!(hud_value_layout(20.0), (126.0, 40.0), "un número cabe como siempre");
        let (track, value) = hud_value_layout(46.0);
        assert!(value >= 46.0 && (track + value - 166.0).abs() < 1e-3, "{track} {value}");
    }
    use notchi_core::datetime::LocalDateTime;

    #[test]
    fn times_up_shows_the_task_time_even_after_a_snooze() {
        let snoozed = LocalDateTime {
            year: 2026,
            month: 10,
            day: 28,
            hour: 9,
            minute: 41,
            second: 0,
        };
        let mut task = notchi_core::todo::Task {
            time: Some(9 * 60 + 30),
            snoozed_until: Some(snoozed),
            alerted: Some(snoozed),
            ..Default::default()
        };
        let now = snoozed;
        assert_eq!(alert_label(&task, &now, 0), "Es la hora · 09:30");
        // Con antelación y antes de su hora (D181).
        task.snoozed_until = None;
        task.date = Some(notchi_core::datetime::Date::of(&now));
        task.time = Some(9 * 60 + 50);
        assert_eq!(alert_label(&task, &now, 0), "A las 09:50");
        // Y un aviso de otro día dice cuál (D188).
        task.date = Some(notchi_core::datetime::Date::of(&now).add_days(1));
        assert_eq!(alert_label(&task, &now, 0), "Mañana · 09:50");
        task.date = Some(notchi_core::datetime::Date::of(&now).add_days(7));
        assert_eq!(alert_label(&task, &now, 0), "mié 4 nov · 09:50");
        task.time = None;
        assert_eq!(alert_label(&task, &now, 0), "Es la hora");
    }

    #[test]
    fn volume_text() {
        use crate::state::HudKind;
        let hud_value = |k: &HudKind| hud_value(k, &ShownAs::default());
        assert_eq!(hud_value(&HudKind::Volume { level: 45, muted: false }), "45");
        assert_eq!(hud_value(&HudKind::Volume { level: 45, muted: true }), "Silencio");
        assert_eq!(hud_value(&HudKind::Brightness(70)), "70");
        assert_eq!(hud_value(&HudKind::CapsLock(true)), "Bloq Mayús activado");
        assert_eq!(hud_value(&HudKind::CapsLock(false)), "Bloq Mayús desactivado");
        let lang = HudKind::Language {
            short: "SPA".into(),
            layout: "Spanish".into(),
        };
        assert_eq!(hud_value(&lang), "SPA");
    }

    #[test]
    fn a_notice_goes_as_chosen_and_centers_a_title_alone() {
        let peek = |k: &PeekKind, thing, i| {
            let mut how = ShownAs::default();
            how.set(thing, i);
            let r = Rect::new(0.0, 0.0, 310.0, 60.0);
            let (d, _) = crate::paint_bench::paint(310, 60, |ui| draw_system_peek(ui, r, k, &how));
            let texts: Vec<String> = d.iter().filter(|d| !d.text.is_empty()).map(|d| d.text.clone()).collect();
            (texts.join("|"), d.iter().find(|d| d.text == texts[0]).unwrap().rect.y)
        };
        let plug = PeekKind::Charger {
            charging: true,
            percent: Some(64),
        };
        assert_eq!(peek(&plug, Thing::ChargerNotice, 0), ("Cargando|64 %".into(), 12.5));
        assert_eq!(peek(&plug, Thing::ChargerNotice, 1), ("Cargando".into(), 21.0));
        // Un PC sin batería no enseña ninguna: como siempre.
        let none = PeekKind::Charger {
            charging: true,
            percent: None,
        };
        assert_eq!(peek(&none, Thing::ChargerNotice, 1), ("Cargando".into(), 12.5));
        let buds = PeekKind::Headphones {
            name: "Cascos".into(),
            battery: Some(80),
        };
        assert_eq!(peek(&buds, Thing::HeadphonesNotice, 1), ("80 %|Cascos".into(), 21.0));
        assert_eq!(peek(&buds, Thing::HeadphonesNotice, 2), ("Cascos".into(), 21.0));
        let song = PeekKind::Song {
            title: "Marea".into(),
            artist: "Alba".into(),
        };
        assert_eq!(peek(&song, Thing::SongNotice, 3), ("Alba – Marea".into(), 21.0));
        let wifi = PeekKind::Network {
            online: true,
            name: Some("Casa".into()),
        };
        assert_eq!(peek(&wifi, Thing::NetworkNotice, 1), ("Conectado de nuevo".into(), 21.0));
        let pc = PeekKind::PcBattery { low: true, percent: 10 };
        assert_eq!(peek(&pc, Thing::PcBatteryNotice, 1), ("Batería baja".into(), 21.0));
    }

    #[test]
    fn a_hud_goes_as_chosen_and_fits_in_every_language() {
        use notchi_core::i18n::{scoped, Lang};
        let huds = || {
            [
                (HudKind::Volume { level: 100, muted: false }, Thing::HudLevel),
                (HudKind::Brightness(7), Thing::HudLevel),
                (HudKind::Volume { level: 45, muted: true }, Thing::HudMute),
                (HudKind::CapsLock(true), Thing::HudCaps),
                (HudKind::CapsLock(false), Thing::HudCaps),
                (
                    HudKind::Language {
                        short: "SPA".into(),
                        layout: "Español (Latinoamérica)".into(),
                    },
                    Thing::HudLanguage,
                ),
            ]
        };
        for tag in ["es-ES", "en", "de-DE", "ru-RU", "ar"] {
            let _l = scoped(Lang::from_tag(tag).unwrap());
            for (k, thing) in huds() {
                let options = notchi_core::shown_as::labels(thing).len();
                let mut seen = Vec::new();
                for i in 0..options {
                    let mut how = ShownAs::default();
                    how.set(thing, i);
                    // El mudo, también sin barra.
                    let bars = if thing == Thing::HudMute { 0..2 } else { 0..1 };
                    for bar in bars {
                        if thing == Thing::HudMute {
                            how.set(Thing::HudLevel, 3 * bar);
                        }
                        let r = Rect::new(0.0, 0.0, 220.0, 36.0);
                        let (texts, _) = crate::paint_bench::paint(220, 36, |ui| draw_hud(ui, r, &k, &how));
                        for t in &texts {
                            let inside = t.rect.x >= 0.0 && t.rect.right() <= 220.0;
                            assert!(inside && (!t.cut || t.user), "{tag} {k:?} {i}: {t:?}");
                        }
                        let said: Vec<String> = texts.iter().filter(|t| !t.text.is_empty()).map(|t| t.text.clone()).collect();
                        if bar == 0 {
                            // La cifra a secas y la barra con ella dicen lo mismo.
                            let said = (thing == Thing::HudLevel && hud_bar(i), said);
                            assert!(!seen.contains(&said), "{tag} {k:?} {i}: {said:?}");
                            seen.push(said);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn system_texts_follow_the_spec() {
        let t = |k: PeekKind| system_peek_text(&k, &ShownAs::default());
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(
            t(PeekKind::Charger {
                charging: true,
                percent: Some(64)
            }),
            pair("Cargando", "64 %")
        );
        assert_eq!(
            t(PeekKind::Charger {
                charging: false,
                percent: Some(64)
            }),
            pair("Con batería", "64 %")
        );
        assert_eq!(
            t(PeekKind::Charger {
                charging: true,
                percent: None
            }),
            pair("Cargando", "")
        );
        let buds = PeekKind::Headphones {
            name: "Test Buds".into(),
            battery: Some(80),
        };
        assert_eq!(t(buds), pair("Test Buds", "Conectado"));
        let low = PeekKind::LowBattery {
            name: "Ratón".into(),
            kind: notchi_core::devices::DeviceKind::Mouse,
            percent: 12,
        };
        assert_eq!(t(low), pair("Ratón", "Batería baja · 12 %"));
        assert_eq!(
            t(PeekKind::Network { online: false, name: None }),
            pair("Sin Internet", "Conexión perdida")
        );
        let wifi = PeekKind::Network {
            online: true,
            name: Some("TestNet".into()),
        };
        assert_eq!(t(wifi), pair("Conectado de nuevo", "TestNet"));
        assert_eq!(
            t(PeekKind::Network { online: true, name: None }),
            pair("Conectado de nuevo", "Ethernet")
        );
    }
}
