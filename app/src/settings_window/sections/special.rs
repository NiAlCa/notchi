//! Las filas especiales de la tabla (`Block::Special`, `Control::Custom`):
//! las que dependen de lo que hay en el PC (pantallas, dispositivos, el
//! idioma del sistema, la versión, las carpetas) o se pintan a su manera
//! (las páginas con sus flechas, las baldosas de estilo, el cristal).

use super::kit::{strs, undoable, Line, Press};
use super::{glass_controls, icon_of, styles, Env, Panel, LINK_W, SEGMENTED_W, SWITCH_W};
use crate::activities;
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::settings_window::controls::{
    button_w, choice_tile, dropdown, dropdown_w, link_button, row, toggle_switch, value_text, Ctl, FileRequest, GuideAct,
};
use crate::ui::{wid, wid_n, CursorKind, Ui, WidgetId};
use notchi_core::closed_layout;
use notchi_core::displays::{resolve, Show};
use notchi_core::geom::{palette, Color, Point, Rect};
use notchi_core::i18n::{choice_index, from_choice};
use notchi_core::players::{self, Use};
use notchi_core::pomodoro;
use notchi_core::profiles::Profile;
use notchi_core::resources::Kind;
use notchi_core::settings::{Settings, PAGE_KEYS};
use notchi_core::settings_edit::ONE_PRESET;
use notchi_core::settings_layout::{fit_monitors, RowKind, CARD_GAP, ROW_GAP};
use notchi_core::settings_schema::{
    entry, glass_needs_hiding, page_section, Control, CustomRow, Entry, Special, EXPERIMENTAL, GLASS_NEEDS_HIDING,
};
use notchi_core::settings_theme::SettingsColors;
use notchi_core::skin::{self, Skin};
use notchi_core::t;
use notchi_core::welcome::page_needs;

/// Las flechas de mover una página (D128) y el › que lleva a su sección.
const MOVE_W: f32 = 62.0;
const GO_W: f32 = 30.0;
/// Alto del dibujo de los monitores.
const MONITORS_H: f32 = 170.0;

/// Un bloque especial.
pub(super) fn draw(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings, env: &Env, kind: Special) {
    match kind {
        Special::Monitors => monitors(ui, ctl, p, s, env),
        Special::SeveralDisplays => several_displays(ui, ctl, p, s, env),
        Special::Styles => styles::draw(ui, ctl, p, s, env),
        Special::Capture => capture(ui, ctl, p, s, env),
        Special::GlassNote => glass_note(ui, ctl, p, s, env),
        // Los ajustes del cristal elegido (D133); con la skin de Rusty Files,
        // el cristal es el suyo y no salen.
        Special::Glass => {
            if !s.follows_rusty_material() {
                glass_controls::draw(ui, ctl, p, s);
            }
        }
        Special::PageList => pages(ui, ctl, p, s, env),
        Special::DeviceList => devices(ui, ctl, p, s, env),
        Special::PlayerList => players(ui, ctl, p, s, env),
        Special::DesktopsOn => desktops_on(ui, ctl, p, s, env),
        Special::ResourceList => resources(ui, ctl, p, s, env),
        Special::ResourceSample => {
            let card = p.free_card(ui, ctl, crate::pages::resources::PREVIEW_H);
            crate::pages::resources::preview(ui, card, s, env.live.resources_gone);
        }
        Special::AllSettings => super::all_settings::draw(ui, ctl, p, s, env),
        Special::EqualizerPreview => {
            let c = p.free_card(ui, ctl, PREVIEW_H).center();
            ui.c.fill_rrect(Rect::new(c.x - 48., c.y - 15., 96., 30.), 15., Color::hex(0));
            if c.y >= 0. && c.y < ctl.view_h() && !s.reduce_motion.calm(crate::app::windows_animations()) {
                ui.request_live_fps(notchi_core::equalizer::FPS);
            }
            let bars = activities::Bars::sample(s, env.windows_accent.map(Color::hex), ui.now);
            activities::equalizer_bars(ui, c, 42., s, bars);
        }
        Special::ClosedPreview => closed_preview(ui, ctl, p, s),
        Special::CoverChoice => cover_choice(ui, ctl, p, s),
        Special::MySkins => my_skins(ui, ctl, p, s, env),
        Special::Running => running(ui, ctl, p, s, env),
        Special::Profiles => profiles(ui, ctl, p, s),
        Special::Rules => super::rules::draw(ui, ctl, p, s, env),
        Special::Phases => super::phases::draw(ui, ctl, p, s),
        Special::Counters => super::counters::draw(ui, ctl, p, s),
        Special::Commands => super::rules::commands(ui, ctl, p),
        Special::FormatSample => super::formats::sample(ui, ctl, p),
    }
}

/// Si el notch sale en las capturas, donde se elige cómo se ve y con
/// cualquier estilo (D222): la misma opción y la misma nota que en Notch. Si
/// este Windows no deja tener a la vez cristal y capturas, lo dice (D386).
fn capture(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings, env: &Env) {
    let r = p.card(ui, ctl, &[RowKind::TwoLine])[0];
    let sub = Some(t!("Screenshots, recordings and video calls don't show it"));
    let mut line = Line::new(r, wid("set.link.capture"), t!("Hide in screenshots"), sub, ctl.c());
    s.hide_in_capture = line.switch(ui, ctl, s.hide_in_capture).unwrap_or(s.hide_in_capture);
    glass_note(ui, ctl, p, s, env);
}

/// La nota, con el estilo que se ve: el suyo o el de Rusty Files.
fn glass_note(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &Settings, env: &Env) {
    let glass = if s.follows_rusty_material() {
        env.live.rusty_glass
    } else {
        s.style.is_glass()
    };
    if glass_needs_hiding(s, glass) {
        p.note(ui, ctl, &GLASS_NEEDS_HIDING);
    }
}

/// "Qué está en marcha" (D181): una fila por servicio con lo que lo
/// enciende y un botón que lleva a la primera de esas filas.
fn running(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings, env: &Env) {
    let list = notchi_core::running::running(s, env.live.on_battery, env.live.glass, &env.live.rules.needs);
    if list.is_empty() {
        p.note(ui, ctl, t!("Nothing is running besides the notch itself."));
        return;
    }
    let rows = p.card(ui, ctl, &vec![RowKind::TwoLine; list.len()]);
    let c = ctl.c();
    for (i, (r, x)) in rows.into_iter().zip(&list).enumerate() {
        let causes: Vec<String> = x.causes.iter().filter_map(|id| entry(id)).map(|e| e.title.text(s)).collect();
        let sub = notchi_core::tf!("Turned on by: {causes}", causes = causes.join(", "));
        let w = button_w(ui, t!("Show"));
        let slot = row(ui, r, None, x.name.get(), Some(&sub), w, c);
        let first = x.causes.first().and_then(|id| entry(id));
        if let Some(e) = first {
            if link_button(ui, ctl, wid_n("set.running.go", i as u64), slot, t!("Show")) {
                ctl.goto = Some((e.home(), Some(e.id)));
            }
        }
    }
    p.note(ui, ctl, t!("Worked out from your settings, without measuring anything."));
}

/// Un botón que pide una segunda pulsación en 3 s antes de hacer algo que no
/// se deshace ("¿Seguro? Pulse otra vez"). Devuelve si se confirmó.
#[inline(never)]
pub(super) fn armed_button(ui: &mut Ui, ctl: &mut Ctl, id: WidgetId, slot: Rect, label: &str) -> bool {
    let armed = ctl.armed.is_some_and(|(a, _)| a == id);
    let label = if armed { t!("Sure? Press again") } else { label };
    if !link_button(ui, ctl, id, slot, label) {
        return false;
    }
    if armed {
        ctl.armed = None;
        true
    } else {
        ctl.armed = Some((id, ctl.now()));
        ctl.wake = true;
        false
    }
}

/// Lo que ocupa `armed_button`: también cuando pide la segunda pulsación,
/// para que la fila no cambie al armarse.
#[inline(never)]
pub(super) fn armed_w(ui: &mut Ui, label: &str) -> f32 {
    button_w(ui, label).max(button_w(ui, t!("Sure? Press again")))
}

/// Un botón que no responde, con su motivo debajo del título de la fila.
pub(super) fn inert_button(ui: &mut Ui, ctl: &mut Ctl, id: WidgetId, slot: Rect, label: &str) {
    let (was_inert, was_disabled) = (ui.inert, ctl.disabled);
    ui.inert = true;
    ctl.disabled = true;
    link_button(ui, ctl, id, slot, label);
    // Apagado a la vista, como el control de una fila atenuada.
    ui.c.fill_rect(slot.inset(0.0, 2.0), ctl.c().card.with_alpha(0.6));
    ui.inert = was_inert;
    ctl.disabled = was_disabled;
}

/// La muestra de color y el campo `#RRGGBB` de una fila de color.
const SWATCH: f32 = 22.0;
const HEX_W: f32 = 92.0;
const GAP: f32 = 8.0;

/// Una fila de color: su muestra (`shown`, el color que se pinta), el campo
/// `#RRGGBB` con "Personalizado" (`hex`, su id) y la lista.
#[inline(never)]
pub(super) fn color_field(ui: &mut Ui, ctl: &mut Ctl, line: &mut Line, hex: WidgetId, accent: bool, text: &mut String, shown: Color) {
    let labels = skin::color_labels(accent);
    let at = skin::color_index(text, accent);
    let custom = at + 1 == labels.len();
    let st = TextStyle::new(14.0).color(line.c.text);
    let widest = labels.iter().map(|l| ui.c.measure(l, &st, 400.0).0).fold(0.0, f32::max);
    let list_w = (widest + 46.0).clamp(96.0, 200.0);
    let extra = SWATCH + GAP + if custom { HEX_W + GAP } else { 0.0 };
    let slot = line.place(ui, list_w + extra);
    let list = Rect::new(slot.right() - list_w, slot.y, list_w, slot.h);
    if let Some(i) = dropdown(ui, ctl, line.id, list, &labels, at) {
        *text = skin::color_choose(i, accent, text);
        // La muestra es la de antes de elegir.
        ui.request_repaint();
    }
    let mut x = list.x - GAP;
    if custom {
        let f = Rect::new(x - HEX_W, slot.center().y - 15.0, HEX_W, 30.0);
        let look = super::field_look(ctl);
        ctl.text_field(ui, hex, f, text, "#RRGGBB", 7, &look);
        // Solo lo que cabe en un color: `#` y cifras hexadecimales.
        text.retain(|ch| ch.is_ascii_hexdigit() || ch == '#');
        x = f.x - GAP;
    }
    let sw = Rect::new(x - SWATCH, slot.center().y - SWATCH / 2.0, SWATCH, SWATCH);
    ui.c.fill_rrect(sw, 5.0, shown);
    ui.c.stroke_rrect(sw.inset(0.5, 0.5), 4.5, line.c.border, 1.0);
}

#[cfg(test)]
#[test]
fn equalizer_swatch_tracks_fallback_even_with_artwork() {
    let env = Env {
        displays: &[],
        devices: &[],
        skins: &[],
        windows_accent: Some(0x123456),
        live: &Default::default(),
    };
    let mut s = Settings::default();
    s.visualizer.artwork = true;
    for (choice, rgb) in [("", 0xFFFFFF), ("#FF7A59", 0xFF7A59), ("#5ED6A0", 0x5ED6A0), ("windows", 0x123456)] {
        s.visualizer.color = choice.into();
        assert_eq!(swatch_color("set.eq.color", &s, &env), Color::hex(rgb));
    }
}

/// El color que pinta una fila de color con la skin de ahora (sin alfa).
pub(super) fn swatch_color(id: &str, s: &Settings, env: &Env) -> Color {
    if id == "set.eq.color" {
        return activities::Bars::bar_color(s, env.windows_accent.map(Color::hex)).with_alpha(1.0);
    }
    let p = s.skin.params(s.style, env.windows_accent);
    let c = match id {
        "set.skin.ground" => p.look.ground,
        "set.skin.ink" => p.look.ink,
        "set.skin.border" => p.look.border,
        "set.skin.focus" => p.accents.apply(palette::FOCUS),
        "set.skin.rest" => p.accents.apply(palette::BREAK),
        "set.skin.water" => p.accents.apply(palette::WATER),
        _ => p.accents.apply(palette::BLUE),
    };
    c.with_alpha(1.0)
}

/// Unos botones seguidos, alineados a la derecha de `slot`; devuelve el
/// pulsado (su ancho lo da `buttons_w`, para reservarlo en la fila).
#[inline(never)]
pub(super) fn buttons(ui: &mut Ui, ctl: &mut Ctl, slot: Rect, list: &[(WidgetId, &str)]) -> Option<usize> {
    let widths: Vec<f32> = list.iter().map(|(_, l)| button_w(ui, l)).collect();
    let total: f32 = widths.iter().sum::<f32>() + GAP * list.len().saturating_sub(1) as f32;
    let mut x = slot.right() - total;
    let mut hit = None;
    for (i, ((id, label), w)) in list.iter().zip(widths).enumerate() {
        if link_button(ui, ctl, *id, Rect::new(x, slot.y, w, slot.h), label) {
            hit = Some(i);
        }
        x += w + GAP;
    }
    hit
}

#[inline(never)]
pub(super) fn buttons_w(ui: &mut Ui, list: &[(WidgetId, &str)]) -> f32 {
    list.iter().map(|(_, l)| button_w(ui, l)).sum::<f32>() + GAP * list.len().saturating_sub(1) as f32
}

/// Mis skins (D180): guardar la de ahora, las guardadas con Usar, Duplicar,
/// Exportar y Eliminar (con segunda pulsación), e Importar. Los archivos
/// los escribe la app (`FileRequest`).
fn my_skins(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings, env: &Env) {
    let rusty = s.follows_rusty_material();
    if !rusty && !Skin::readable(&s.skin.params(s.style, env.windows_accent), s.style) {
        p.note(ui, ctl, t!("Careful: with these colours the text may be hard to read."));
    }
    p.header(ui, ctl, t!("My skins"));
    let n = env.skins.len();
    let mut kinds = vec![RowKind::TwoLine; n + 1];
    kinds.push(RowKind::Plain);
    let rows = p.card(ui, ctl, &kinds);
    let c = ctl.c();
    // Guardar: encima de la que se está editando, o como nueva.
    let from = ctl.skin_from.and_then(|id| env.skins.iter().find(|k| k.id == id));
    let sub = if rusty {
        t!("Choose a style other than Rusty Files to save it").to_string()
    } else {
        match from {
            Some(k) => notchi_core::tf!("Editing “{name}”", name = k.skin.shown_name()),
            None => t!("The colours, the shape and the glass of now").to_string(),
        }
    };
    let list: &[(WidgetId, &str)] = match (rusty, from) {
        (true, _) => &[],
        (false, Some(_)) => &[(wid("set.skin.save"), t!("Save")), (wid_n("set.skin.save", 1), t!("Save as new"))],
        (false, None) => &[(wid("set.skin.save"), t!("Save"))],
    };
    let mut line = Line::new(rows[0], 0, t!("Save this skin"), Some(&sub), c);
    match line.buttons(ui, ctl, list) {
        Some(0) => ctl.request = Some(FileRequest::SaveSkin(from.map(|k| k.id))),
        Some(_) => ctl.request = Some(FileRequest::SaveSkin(None)),
        None => {}
    }
    // Las guardadas.
    for (k, r) in env.skins.iter().zip(&rows[1..=n]) {
        let id = k.id as u64;
        let used = k.matches(s);
        let style = styles::style_name(k.style);
        let sub = if used {
            notchi_core::tf!("{style} · In use", style = style)
        } else {
            style.to_string()
        };
        let delete = wid_n("set.skin.delete", id);
        let armed = ctl.armed.is_some_and(|(a, _)| a == delete);
        let mut list = Vec::with_capacity(4);
        if !used {
            list.push((wid_n("set.skin.use", id), t!("Use")));
        }
        list.push((wid_n("set.skin.duplicate", id), t!("Duplicate")));
        list.push((wid_n("set.skin.export", id), t!("Export…")));
        list.push((delete, if armed { t!("Sure? Press again") } else { t!("Delete") }));
        let mut line = Line::new(*r, 0, k.skin.shown_name(), Some(&sub), c);
        let Some(i) = line.buttons(ui, ctl, &list) else { continue };
        let i = i + usize::from(used);
        match i {
            0 => {
                k.apply(s);
                ctl.skin_from = Some(k.id);
            }
            1 => ctl.request = Some(FileRequest::DuplicateSkin(k.id)),
            2 => ctl.request = Some(FileRequest::ExportSkin(k.id)),
            _ if armed => {
                ctl.armed = None;
                ctl.request = Some(FileRequest::DeleteSkin(k.id));
            }
            _ => {
                ctl.armed = Some((delete, ctl.now()));
                ctl.wake = true;
            }
        }
    }
    let slot = row(ui, rows[n + 1], None, t!("Import a skin"), None, LINK_W, c);
    if link_button(ui, ctl, wid("set.skin.import"), slot, t!("Import…")) {
        ctl.request = Some(FileRequest::ImportSkin);
    }
    p.note(
        ui,
        ctl,
        t!("A skin costs what its style costs: with Frosted or Liquid, the work of the glass. Importing a skin adds it here without applying it."),
    );
}

/// Alto de la tarjeta de la vista previa del notch cerrado.
const PREVIEW_H: f32 = 84.0;

/// La vista previa del notch cerrado (D175): sus piezas, sin nada pasando,
/// con la hora de verdad y datos de ejemplo, al ancho que tendrá.
fn closed_preview(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
    let area = p.free_card(ui, ctl, PREVIEW_H);
    sample_notch(ui, area.center(), s, &s.closed);
}

/// Un notch cerrado de ejemplo con las piezas de `c`, centrado en `at`.
/// Devuelve su ancho.
pub(super) fn sample_notch(ui: &mut Ui, at: Point, s: &Settings, c: &closed_layout::ClosedSettings) -> f32 {
    let local = crate::clock::local_now();
    let pieces = [c.left, c.center, c.right];
    let mut shown = pieces.map(|piece| activities::sample_shown(piece, s, &local));
    let needs = activities::closed_needs(ui, &pieces, &mut shown, &local, s, c.width);
    let w = closed_layout::wanted_width(c.width, &needs);
    let (h, r) = (30.0, 14.0);
    let notch = Rect::new(at.x - w / 2.0, at.y - h / 2.0, w, h);
    ui.c.fill_rrect(notch, r, Color::hex(0x000000));
    activities::draw_closed_slots(ui, notch, &pieces, &shown, &needs, s, None);
    w
}

/// Las dos baldosas de `cover_choice`.
const COVER_TILE: (f32, f32) = (166.0, 46.0);

/// La carátula de la canción o lo que hay en su sitio, las dos dibujadas y con
/// la de ahora marcada (la bienvenida, D461). Si no saldría, solo la carátula,
/// atenuada y con el mismo porqué que su fila de Notch cerrado; si ya se eligió
/// como pieza, solo ella y marcada, que lo otro no cambiaría nada.
fn cover_choice(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
    let c = ctl.c();
    let (w, h) = COVER_TILE;
    let gap = 14.0;
    // Con "Ocultar en capturas" encima, van juntas como las filas de una
    // tarjeta: así "Editar la skin" se sigue viendo sin bajar (D185).
    let glass = s.style.is_glass() && !s.follows_rusty_material();
    if p.after_card && !glass {
        p.y -= CARD_GAP - ROW_GAP;
    }
    let area = p.free_card(ui, ctl, 10.0 + h + 26.0 + 6.0);
    let off = entry("set.closed.cover").filter(|e| !e.enabled(s)).and_then(|e| e.needs);
    let why = off.map(|n| n.why.text(s));
    let fits = why.is_none();
    let sub = why.as_deref().unwrap_or(t!("With music"));
    let piece = s.closed.cover_piece();
    let n = if fits && !piece { 2 } else { 1 };
    let head = Rect::new(area.x, area.center().y - 26.0, area.w, 52.0);
    row(ui, head, None, t!("Closed notch"), Some(sub), n as f32 * (w + gap) - gap, c);
    let instead = s.closed.cover_slot().map_or(closed_layout::Piece::Battery, |at| {
        [s.closed.left, s.closed.center, s.closed.right][at as usize]
    });
    let shown = s.closed.cover || piece;
    for (i, piece) in [closed_layout::Piece::Cover, instead].into_iter().take(n).enumerate() {
        let r = Rect::new(area.right() - 18.0 - (n - i) as f32 * (w + gap) + gap, area.y + 10.0, w, h);
        let chosen = fits && shown == (i == 0);
        if fits && choice_tile(ui, ctl, wid_n("set.closed.cover", i as u64), r, chosen) {
            s.closed.cover = i == 0;
        }
        ui.c.fill_rrect(r, 10.0, Color::hex(0x4A3F7A));
        let sample = closed_layout::ClosedSettings {
            left: piece,
            ..Default::default()
        };
        sample_notch(ui, r.center(), s, &sample);
        let weight = if chosen { Weight::Semibold } else { Weight::Regular };
        let st = TextStyle::new(12.0)
            .weight(weight)
            .color(if fits { c.text } else { c.text2 })
            .center();
        ui.c.text(piece.label(), Rect::new(r.x - 4.0, r.bottom() + 6.0, r.w + 8.0, 18.0), &st);
    }
}

/// Los perfiles hechos (D182): lo que hace cada uno y Usar, con "Deshacer".
fn profiles(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
    let rows = p.card(ui, ctl, &[RowKind::TwoLine; Profile::ALL.len()]);
    let w = button_w(ui, t!("Use")).max(100.0);
    for (i, (profile, r)) in Profile::ALL.iter().zip(rows).enumerate() {
        let slot = row(ui, r, None, profile.title(), Some(profile.about()), w, ctl.c());
        if profile.in_use(s) {
            value_text(ui, slot, t!("In use"), ctl.c());
        } else if link_button(ui, ctl, wid_n("set.profile", i as u64), slot, t!("Use")) {
            let before = s.clone();
            *s = profile.apply(s);
            let keys = notchi_core::settings_edit::changed_keys(&before, s);
            let text = notchi_core::tf!("Profile “{name}” in use.", name = profile.title());
            undoable(ctl, text, (before, keys));
        }
    }
}

/// Lo que hace el botón de una fila.
type Act = fn(&mut Ctl, &mut Settings);

fn open(path: &std::path::Path) {
    crate::shell::open(&path.to_string_lossy());
}

/// Una fila de tarjeta que pinta la app: el título sale de la tabla. Las que
/// solo llevan un botón dicen cuál es, cómo se pulsa y qué hace; las demás se
/// pintan aquí mismo.
pub(super) fn custom_row(ui: &mut Ui, ctl: &mut Ctl, r: Rect, e: &Entry, kind: CustomRow, s: &mut Settings, env: &Env) {
    let title = e.title.text(s);
    let subtitle = e.subtitle.map(|l| l.text(s));
    let mut line = Line::new(r, wid(e.id), &title, subtitle.as_deref(), ctl.c());
    let (label, press, act): (&str, Press, Act) = match kind {
        CustomRow::DataFolder => (t!("Open"), Press::Once, |_, _| open(&crate::paths::data_dir())),
        CustomRow::LogsFolder => (t!("Open"), Press::Once, |_, _| open(&crate::paths::cache_dir())),
        CustomRow::Licenses => (t!("Open"), Press::Once, |_, _| license_file().iter().for_each(|p| open(p))),
        // La copia (7.17): el diálogo lo abre la app, fuera de su préstamo.
        CustomRow::Export => (t!("Export…"), Press::Once, |ctl, _| ctl.request = Some(FileRequest::Export)),
        CustomRow::Import => (t!("Import…"), Press::Once, |ctl, _| ctl.request = Some(FileRequest::Import)),
        // Suena el sonido general de los avisos, ya (D179).
        CustomRow::TestSound => (t!("Play"), Press::Once, |_, s| crate::services::sound::play(s.alerts.sound)),
        CustomRow::News => (t!("Show"), Press::Once, |ctl, _| ctl.guide = Some(GuideAct::News)),
        CustomRow::Welcome => (t!("Start"), Press::Once, |ctl, _| ctl.guide = Some(GuideAct::Start)),
        // Una segunda pulsación en 3 s; luego, "Deshacer" (D166).
        CustomRow::ResetAll => (t!("Reset…"), Press::Twice, |ctl, s| {
            let before = s.clone();
            let keys = notchi_core::settings_edit::reset_all(s);
            super::set_reset_notice(ctl, before, keys);
        }),
        // No se deshacen: una segunda pulsación y lo hace la app (D181).
        CustomRow::ClearShelf => (t!("Remove all…"), Press::Twice, |ctl, _| {
            ctl.request = Some(FileRequest::ClearShelf)
        }),
        CustomRow::ClearClipboard => (t!("Clear…"), Press::Twice, |ctl, _| {
            ctl.request = Some(FileRequest::ClearClipboard)
        }),
        // El idioma de la interfaz (D147): "Sistema" sigue a Rusty Files o a
        // Windows; los nombres de los idiomas van en su propio idioma.
        CustomRow::Language => {
            let system = notchi_core::tf!("System ({lang})", lang = crate::language::system().native_name());
            // "Sistema (…)" y los idiomas por su nombre propio, ordenados por
            // el nombre en inglés (D171).
            let mut names = vec![system.as_str()];
            names.extend(notchi_core::i18n::menu().iter().map(|l| l.native_name()));
            let at = choice_index(s.language_chosen, &s.language);
            if let Some(i) = line.list(ui, ctl, &names, SEGMENTED_W, at) {
                (s.language_chosen, s.language) = from_choice(i, &s.language);
            }
            return;
        }
        // La gráfica, el disco o el adaptador de red que se mide (D470).
        CustomRow::Part(part) => {
            let (names, at) = s.resources.options(part, &env.live.resource_parts);
            if let Some(i) = line.list(ui, ctl, &strs(&names), SEGMENTED_W, at) {
                s.resources.choose(part, i, &env.live.resource_parts);
            }
            return;
        }
        CustomRow::WaterDays => return super::rules::day_row(ui, ctl, line, &mut s.water.days),
        // Los laborables, uno a uno; sin ninguno, los de Windows.
        CustomRow::WorkDays => return super::rules::day_row(ui, ctl, line, &mut s.workdays),
        CustomRow::FormatRegion => return super::formats::region_row(ui, ctl, line, s),
        CustomRow::FormatPresets => return super::formats::preset_row(ui, ctl, line, s),
        CustomRow::FollowMain => {
            if let Some(main) = line.switch(ui, ctl, s.displays.show == Show::Main) {
                s.displays.follow_main(main, env.displays);
            }
            return;
        }
        CustomRow::SeveralDisplays => {
            if let Some(on) = line.switch(ui, ctl, s.displays.several()) {
                s.displays.set_several(on, env.displays);
            }
            return;
        }
        // Las fijas, con el número que tienen en el dibujo.
        CustomRow::AlertsOn => {
            let mut names = vec![t!("The one with the cursor").to_string(), t!("All of them").to_string()];
            names.extend((1..=env.displays.len()).map(|n| notchi_core::tf!("Display {n}", n = n)));
            if let Some(i) = line.list(ui, ctl, &strs(&names), SEGMENTED_W, s.displays.alerts_choice(env.displays)) {
                s.displays.set_alerts(i, env.displays);
            }
            return;
        }
        CustomRow::Version => {
            let slot = line.place(ui, LINK_W);
            return value_text(ui, slot, env!("CARGO_PKG_VERSION"), line.c);
        }
        // El Preajuste con los propios tras los de serie (D181).
        CustomRow::PomoPreset => {
            if let Some(i) = line.list(ui, ctl, &strs(&pomodoro::preset_labels(s)), SEGMENTED_W, pomodoro::preset_index(s)) {
                pomodoro::choose_preset(s, i);
            }
            return;
        }
        // Guardar lo de ahora, con "Deshacer"; no si ya es un preajuste o no
        // caben más.
        CustomRow::SavePreset => {
            let why = if pomodoro::preset_full(s) {
                Some(notchi_core::tf!(
                    "There are already {n}: delete one to make room.",
                    n = pomodoro::PRESETS_MAX
                ))
            } else if pomodoro::preset_index(s) + 1 < pomodoro::preset_labels(s).len() {
                Some(t!("It's already a preset.").to_string())
            } else {
                None
            };
            line.sub = why.as_deref().or(line.sub);
            let press = if why.is_some() { Press::Never } else { Press::Once };
            if line.button(ui, ctl, t!("Save"), press) {
                let before = s.clone();
                if pomodoro::save_preset(s) {
                    let name = pomodoro::own_label(&s.pomodoro);
                    let text = notchi_core::tf!("Preset “{name}” saved.", name = name);
                    undoable(ctl, text, (before, vec![ONE_PRESET]));
                }
            }
            return;
        }
        CustomRow::DeletePreset => {
            let own = pomodoro::own_selected(s).map(|i| pomodoro::own_label(&s.pomodoro_presets[i]));
            let name = own.as_deref().unwrap_or(t!("Choose one of your presets to delete it"));
            line.sub = Some(name);
            let press = if own.is_some() { Press::Once } else { Press::Never };
            if line.button(ui, ctl, t!("Delete"), press) {
                let before = s.clone();
                if pomodoro::delete_preset(s) {
                    let text = notchi_core::tf!("Preset “{name}” deleted.", name = name);
                    undoable(ctl, text, (before, vec![ONE_PRESET]));
                }
            }
            return;
        }
        // Las listas de `data.json`; la primera es "la primera que haya" (0).
        CustomRow::DefaultList => {
            let lists = &env.live.lists;
            let names: Vec<&str> = lists.iter().map(|(_, n)| n.as_str()).collect();
            if lists.is_empty() {
                let w = dropdown_w(ui, &names, SEGMENTED_W);
                let slot = line.place(ui, w);
                return value_text(ui, slot, "—", line.c);
            }
            let at = lists.iter().position(|(id, _)| *id == s.todo.default_list).unwrap_or(0);
            if let Some(i) = line.list(ui, ctl, &names, SEGMENTED_W, at) {
                s.todo.default_list = if i == 0 { 0 } else { lists[i].0 };
            }
            return;
        }
    };
    if line.button(ui, ctl, label, press) {
        act(ctl, s);
    }
}

/// Si la fila sale con lo que hay ahora en el PC: "Novedades", con alguna que
/// enseñar (D200); lo de tener varios notches, con más de una pantalla
/// conectada; con más de un notch, dónde salen los avisos (D357) y la página
/// Escritorios (D362); y de Recursos del sistema, qué gráfica, qué disco y qué
/// adaptador, con más de uno, y "Seguir midiendo", con una vista que tenga
/// gráfica (D472).
pub(super) fn offered(e: &Entry, s: &Settings, env: &Env) -> bool {
    match e.control {
        Control::Custom(CustomRow::News) => !env.live.news().is_empty(),
        Control::Custom(CustomRow::SeveralDisplays) => env.displays.len() > 1,
        Control::Custom(CustomRow::AlertsOn) => several_notches(s, env),
        Control::Custom(CustomRow::Part(part)) => s.resources.several(part, &env.live.resource_parts),
        // Una pieza que se escribe de una sola manera no tiene qué elegir.
        Control::Format { .. } => e.value(s).is_some(),
        _ => match e.id {
            "set.desk.on" => several_notches(s, env),
            "set.desk.chosen" => s.desktops.show == Show::Chosen && several_notches(s, env),
            "set.res.keep" => s.resources.draws_history(),
            _ => true,
        },
    }
}

/// Tener más de un notch, bajo su rótulo "Experimental" y con lo que eso
/// significa (D354, D355). Con una sola pantalla no sale nada.
fn several_displays(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings, env: &Env) {
    if env.displays.len() < 2 {
        return;
    }
    p.header(ui, ctl, EXPERIMENTAL.get());
    super::paint_card(ui, ctl, p, s, env, &["set.monitor.several", "set.monitor.alerts"]);
    p.note(
        ui,
        ctl,
        t!("Still being tested: each extra notch uses a bit more of your PC, and in rare cases something may fail. The next version will improve it."),
    );
}

/// Las pantallas donde hay notch, por índice entre las conectadas.
#[inline(never)]
fn shown_on(s: &Settings, env: &Env) -> Vec<usize> {
    resolve(s.displays.show, &s.displays.chosen, env.displays).map_or(Vec::new(), |r| r.on)
}

/// Si sale en más de una: de serie, no (varias pantallas es experimental).
fn several_notches(s: &Settings, env: &Env) -> bool {
    shown_on(s, env).len() > 1
}

/// El dibujo de las pantallas: pulsar una pone el notch en ella; con varios,
/// lo pone o lo quita.
fn monitors(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings, env: &Env) {
    let c = ctl.c();
    let shown = shown_on(s, env);
    let area = p.free_card(ui, ctl, MONITORS_H);
    let rects: Vec<(i32, i32, i32, i32)> = env
        .displays
        .iter()
        .map(|d| d.screen.rect)
        .map(|r| (r.left, r.top, r.right, r.bottom))
        .collect();
    for (i, (m, d)) in fit_monitors(&rects, area.inset(24.0, 18.0)).iter().zip(env.displays).enumerate() {
        let r = m.inset(3.0, 3.0);
        let resp = ui.interact(wid_n("set.monitor", i as u64), r, CursorKind::Hand);
        let on = shown.contains(&i);
        if on {
            ui.c.fill_rrect(r, 6.0, c.selected);
        } else {
            ui.c.fill_rrect(r, 6.0, c.hover);
            if resp.hovered {
                ui.c.fill_rrect(r, 6.0, c.hover);
            }
            ui.c.stroke_rrect(r.inset(0.5, 0.5), 5.5, c.border, 1.0);
        }
        let text = if on { c.accent_text } else { c.text };
        let num = TextStyle::new(20.0).weight(Weight::Semibold).color(text).center();
        ui.c.text(&(i + 1).to_string(), Rect::new(r.x, r.center().y - 16.0, r.w, 24.0), &num);
        if d.primary {
            let st = TextStyle::new(11.0).color(text).center();
            ui.c.text(t!("Main"), Rect::new(r.x, r.center().y + 8.0, r.w, 16.0), &st);
        }
        if resp.clicked {
            s.displays.click(i, env.displays);
        }
    }
}

/// Las páginas en el orden del usuario, con ↑ y ↓ para moverlas (D128) y
/// › para ir a su sección; la última encendida no se apaga (lo cuida el
/// `set` de la tabla). En la bienvenida, bajo una página encendida, los
/// ajustes que necesita (D185).
fn pages(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings, env: &Env) {
    // En `PAGE_KEYS`, la posición de cada una; su fila, en la tabla.
    let order = s.pages.order;
    let mut list: Vec<(Option<usize>, &Entry)> = Vec::with_capacity(PAGE_KEYS.len() + 2);
    for (slot, &page) in order.0.iter().enumerate() {
        let key = PAGE_KEYS[page as usize];
        let Some(e) = entry(&format!("set.page.{key}")) else { continue };
        list.push((Some(slot), e));
        if ctl.guiding && matches!(e.control, Control::Switch { get, .. } if get(s)) {
            list.extend(page_needs(key).iter().filter_map(|id| entry(id)).map(|e| (None, e)));
        }
    }
    let kinds: Vec<RowKind> = list
        .iter()
        .map(|(slot, e)| match (slot, e.subtitle) {
            (None, Some(_)) => RowKind::TwoLine,
            _ => RowKind::Plain,
        })
        .collect();
    let rows = p.card(ui, ctl, &kinds);
    let mut shift = None;
    let c = ctl.c();
    for ((slot, e), r) in list.into_iter().zip(rows) {
        let Some(slot) = slot else {
            // Metida bajo el nombre de su página.
            let r = super::under(r);
            super::paint_entry(ui, ctl, r, e, s, env, super::own_sub);
            continue;
        };
        let Control::Switch { get, set } = e.control else { continue };
        let title = e.title.text(s);
        // En la bienvenida, sin el › que se iría a otra sección (D182).
        let go_w = if ctl.guiding { 0.0 } else { GO_W };
        let slot_r = row(ui, r, e.icon.map(icon_of), &title, None, SWITCH_W + MOVE_W + go_w, c);
        let switch_r = Rect::new(slot_r.x, slot_r.y, slot_r.w - go_w, slot_r.h);
        if let Some(n) = toggle_switch(ui, ctl, wid(e.id), switch_r, get(s)) {
            set(s, n);
        }
        let go = Rect::new(slot_r.right() - 24.0, slot_r.center().y - 12.0, 24.0, 24.0);
        if !ctl.guiding
            && ui
                .icon_button(wid_n("set.page.go", slot as u64), go, Icon::ChevronRight, c.text2, 14.0)
                .clicked
        {
            ctl.goto = Some((page_section(PAGE_KEYS[order.0[slot] as usize]), None));
        }
        if let Some(by) = move_buttons(ui, slot_r, ["set.page.up", "set.page.down"], slot, order.0.len(), c) {
            shift = Some((slot, by));
        }
    }
    if let Some((slot, by)) = shift {
        s.pages.order.shift(slot, by);
    }
}

/// Las flechas que mueven una fila de una lista, al principio de `slot`: la
/// que está en `i`, de `n`. Devuelve hacia dónde.
#[inline(never)]
fn move_buttons(ui: &mut Ui, slot: Rect, ids: [&str; 2], i: usize, n: usize, c: &SettingsColors) -> Option<isize> {
    let mut out = None;
    for (id, dx, by, arrow, enabled) in [
        (ids[0], 0.0, -1, Icon::ChevronUp, i > 0),
        (ids[1], 26.0, 1, Icon::ChevronDown, i + 1 < n),
    ] {
        let b = Rect::new(slot.x + dx, slot.center().y - 12.0, 24.0, 24.0);
        let color = if enabled { c.text2 } else { c.text2.with_alpha(0.25) };
        if ui.icon_button(wid_n(id, i as u64), b, arrow, color, 14.0).clicked && enabled {
            out = Some(by);
        }
    }
    out
}

/// Los recursos de la página (D374): primero los que salen, en su orden y con
/// sus flechas, y detrás los demás. El que este PC no da no se ofrece; si ya
/// estaba puesto lo dice, y se puede quitar (D472).
fn resources(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings, env: &Env) {
    let mut list = s.resources.show.kinds().to_vec();
    let on = list.len();
    let gone = |k: Kind| env.live.resources_gone.has(k);
    list.extend(Kind::ALL.iter().filter(|k| !s.resources.show.kinds().contains(k) && !gone(**k)));
    let kinds: Vec<RowKind> = list
        .iter()
        .map(|k| if gone(*k) { RowKind::TwoLine } else { RowKind::Plain })
        .collect();
    let rows = p.card(ui, ctl, &kinds);
    for (i, (k, r)) in list.into_iter().zip(rows).enumerate() {
        let sub = gone(k).then(|| t!("This PC doesn't have it"));
        let slot = row(ui, r, None, k.label(), sub, SWITCH_W + MOVE_W, ctl.c());
        if let Some(v) = toggle_switch(ui, ctl, wid_n("set.res.show", k as u64), slot, i < on) {
            s.resources.show_kind(k, v);
        }
        if i < on {
            if let Some(by) = move_buttons(ui, slot, ["set.res.up", "set.res.down"], i, on, ctl.c()) {
                s.resources.shift(i, by);
            }
        }
    }
}

/// Los dispositivos detectados, cada uno con su interruptor "Mostrar"
/// (spec de dispositivos, 6.3).
fn devices(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings, env: &Env) {
    use notchi_core::devices::Source;
    if env.devices.is_empty() {
        p.note(ui, ctl, t!("None detected yet."));
        return;
    }
    let rows = p.card(ui, ctl, &vec![RowKind::TwoLine; env.devices.len()]);
    for (i, (d, r)) in env.devices.iter().zip(rows).enumerate() {
        let family = match d.source {
            Source::Vendor => t!("Brand"),
            Source::HidStandard => "HID",
            Source::Bluetooth => "Bluetooth",
            Source::Gamepad => "Xbox",
        };
        let sub = match d.battery {
            Some(b) => format!("{family} · {}", notchi_core::i18n::percent(b.percent)),
            None => family.to_string(),
        };
        let mut shown = !s.devices.hidden.contains(&d.id.0);
        let icon = crate::activities::device_icon(d.kind);
        let slot = row(ui, r, Some(icon), &d.name, Some(&sub), SWITCH_W, ctl.c());
        if let Some(v) = toggle_switch(ui, ctl, wid_n("set.dev.show", i as u64), slot, shown) {
            shown = v;
            s.devices.hidden.retain(|h| *h != d.id.0);
            if !shown {
                s.devices.hidden.push(d.id.0.clone());
            }
        }
    }
}

/// Los reproductores vistos y los que tienen algo elegido (D531).
fn players(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings, env: &Env) {
    let all = players::listed(&env.live.players, &s.players);
    if all.is_empty() {
        p.note(ui, ctl, t!("Play something and its app will show up here."));
        return;
    }
    let rows = p.card(ui, ctl, &vec![RowKind::Plain; all.len()]);
    for (i, (one, r)) in all.iter().zip(rows).enumerate() {
        let mut what = players::use_of(&s.players, &one.app);
        let mut line = Line::new(r, wid_n("set.music.players", i as u64), &one.name, None, ctl.c());
        if line.choose(ui, ctl, &Use::ALL, Use::label, &mut what) {
            players::set_use(&mut s.players, one, what);
        }
    }
}

/// "Las que yo elija": en qué pantallas sale la página Escritorios, con un
/// interruptor por pantalla (D362). La última no se quita.
fn desktops_on(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings, env: &Env) {
    if s.desktops.show != Show::Chosen || !several_notches(s, env) {
        return;
    }
    let on = s.desktops.picked(env.displays);
    let kinds: Vec<RowKind> = env
        .displays
        .iter()
        .map(|d| if d.primary { RowKind::TwoLine } else { RowKind::Plain })
        .collect();
    let rows = p.card(ui, ctl, &kinds);
    for (i, (d, r)) in env.displays.iter().zip(rows).enumerate() {
        let title = format!("{} · {}", i + 1, d.name);
        let slot = row(ui, r, Some(Icon::Monitor), &title, d.primary.then(|| t!("Main")), SWITCH_W, ctl.c());
        if let Some(v) = toggle_switch(ui, ctl, wid_n("set.desk.chosen", i as u64), slot, on.contains(&i)) {
            s.desktops.pick(i, v, env.displays);
        }
    }
}

/// La licencia: `LICENSE.txt` junto al exe (instalador y complemento) o
/// `LICENSE` en el repositorio.
fn license_file() -> Option<std::path::PathBuf> {
    let by_exe = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("LICENSE.txt")));
    let in_repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().map(|d| d.join("LICENSE"));
    [by_exe, in_repo].into_iter().flatten().find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_button_that_does_not_answer_looks_off() {
        // "Guardar" con el preajuste ya guardado se veía como uno que responde.
        let slot = Rect::new(10.0, 10.0, 90.0, 60.0);
        let darkest = |inert: bool| {
            let mut ctl = Ctl::default();
            let (_, g) = crate::paint_bench::paint(110, 80, |ui| {
                ctl.begin(&notchi_core::settings_theme::LIGHT, 0.0, (110.0, 80.0));
                ui.c.fill_rect(Rect::new(0.0, 0.0, 110.0, 80.0), ctl.c().card);
                if inert {
                    inert_button(ui, &mut ctl, 1, slot, "Guardar");
                } else {
                    link_button(ui, &mut ctl, 1, slot, "Guardar");
                }
            });
            g.pixels().2.chunks(4).map(|p| p[1]).min().unwrap()
        };
        assert!(darkest(true) > darkest(false) + 60, "{} y {}", darkest(true), darkest(false));
    }
}
