//! Seguir el aspecto de Rusty Files con la app en marcha (D383), con un
//! `look.json` de prueba en una carpeta temporal.

use super::notches::tests::{app, open};
use super::*;
use notchi_core::settings::Style;
use std::path::PathBuf;

pub(super) const DARK_GLASS: &[u8] = include_bytes!("../../../core/tests/look/dark-glass.json");
const LIGHT_MICA: &[u8] = include_bytes!("../../../core/tests/look/light-mica.json");
const BLACK: &[u8] = include_bytes!("../../../core/tests/look/black.json");

/// La carpeta de complementos de una prueba, con Notchi corriendo como uno en
/// este hilo.
pub(super) struct Rusty {
    dir: PathBuf,
    _addon: notchi_core::addon::Scoped,
}

impl Rusty {
    pub(super) fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("notchi-app-look-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        crate::rusty::pin(Some(dir.join("look.json")));
        Rusty {
            dir,
            _addon: notchi_core::addon::scoped(true),
        }
    }

    pub(super) fn write(&self, bytes: &[u8]) {
        let tmp = self.dir.join("look.json.tmp");
        std::fs::write(&tmp, bytes).unwrap();
        std::fs::rename(&tmp, self.dir.join("look.json")).unwrap();
    }

    pub(super) fn remove(&self) {
        std::fs::remove_file(self.dir.join("look.json")).unwrap();
    }
}

impl Drop for Rusty {
    fn drop(&mut self) {
        crate::rusty::pin(None);
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

pub(super) fn follow(app: &mut App) {
    app.st.settings.follow_rusty_skin = true;
    app.st.settings.language_chosen = true;
    app.st.settings.language = "es-ES".into();
    // Los ajustes de Rusty Files de este PC no pintan nada aquí.
    app.simulate = true;
}

#[test]
fn it_follows_the_file_as_it_changes_and_writes_nothing() {
    let rusty = Rusty::new("follows");
    let (mut app, _w) = app(2);
    follow(&mut app);
    app.st.settings.style = Style::Smoke;
    let before = app.st.settings.clone();
    app.refresh_look();
    assert!(!app.painted.followed && app.style() == Style::Smoke, "aún no hay archivo");
    rusty.write(DARK_GLASS);
    app.refresh_look();
    assert!(app.painted.followed && app.style() == Style::Liquid);
    assert_eq!(app.glass_prefs(), app.painted.glass.unwrap());
    let accent = app.painted.skin.accents.blue;
    assert_eq!(accent, Some(Color::hex(0x60CDFF)));
    // Se ve el cristal y el notch sigue saliendo en las capturas (D420)…
    assert!(!app.st.settings.hide_in_capture && app.glass_wanted());
    {
        // … salvo donde Windows no deja las dos cosas: ganan ellas (D386).
        let _no = notchi_core::capture::scoped(true);
        assert!(!app.st.settings.hide_in_capture && !app.glass_wanted());
    }
    rusty.write(LIGHT_MICA);
    app.refresh_look();
    assert!(app.style() == Style::Light && app.painted.skin.look.light);
    rusty.write(BLACK);
    app.refresh_look();
    assert!(app.style() == Style::Classic && app.painted.dark == Some(true));
    // A medias o borrado, se queda lo último.
    let black = app.painted.clone();
    rusty.write(&DARK_GLASS[..50]);
    app.refresh_look();
    rusty.remove();
    app.refresh_look();
    assert_eq!(app.painted, black);
    assert_eq!(app.st.settings, before, "nada de esto llega a los ajustes");
    assert!(app.st.cmds.is_empty(), "ni se guardan");
}

#[test]
fn letting_go_gives_back_what_the_user_had() {
    let rusty = Rusty::new("letting-go");
    let (mut app, _w) = app(1);
    follow(&mut app);
    app.st.settings.follow_rusty_skin = false;
    app.st.settings.style = Style::Frost;
    app.st.settings.skin.corners = 0.5;
    app.st.settings.skin.accent = "#FF375F".into();
    rusty.write(DARK_GLASS);
    app.refresh_look();
    let own = (app.style(), app.painted.skin, app.glass_prefs());
    assert_eq!(own.0, Style::Frost);
    let settings = app.st.settings.clone();
    app.apply_settings(Settings {
        follow_rusty_skin: true,
        ..settings.clone()
    });
    assert_eq!(app.style(), Style::Liquid);
    app.apply_settings(settings);
    assert_eq!((app.style(), app.painted.skin, app.glass_prefs()), own);
}

#[test]
fn its_language_counts_only_while_it_is_followed() {
    use notchi_core::i18n::{lang, Lang};
    let rusty = Rusty::new("language");
    let (mut app, _w) = app(1);
    follow(&mut app);
    app.st.settings.language_chosen = false;
    app.st.settings.follow_rusty_skin = false;
    app.reapply_language();
    let own = lang();
    let turkish = Lang::from_tag("tr").unwrap();
    assert_ne!(own, turkish, "este PC no va en turco");
    let mut v: serde_json::Value = serde_json::from_slice(DARK_GLASS).unwrap();
    v["language"] = "tr".into();
    rusty.write(&serde_json::to_vec(&v).unwrap());
    app.refresh_look();
    assert_eq!(lang(), own, "sin seguirlo, como antes");
    let alone = app.st.settings.clone();
    app.apply_settings(Settings {
        follow_rusty_skin: true,
        ..alone.clone()
    });
    assert_eq!(lang(), turkish);
    app.apply_settings(alone);
    assert_eq!(lang(), own);
    // El elegido en Notchi gana siempre.
    let mut chosen = app.st.settings.clone();
    (chosen.follow_rusty_skin, chosen.language_chosen) = (true, true);
    app.apply_settings(chosen);
    assert_eq!(lang(), Lang::ES);
}

#[test]
fn a_part_that_is_off_goes_back_to_notchi_at_once() {
    let rusty = Rusty::new("parts");
    let (mut app, _w) = app(1);
    follow(&mut app);
    app.st.settings.skin.accent = "#FF375F".into();
    rusty.write(DARK_GLASS);
    app.refresh_look();
    let all = app.painted.clone();
    let mut new = app.st.settings.clone();
    new.rusty.accent = false;
    app.apply_settings(new.clone());
    assert_eq!(app.painted.skin.accents.blue, Some(Color::hex(0xFF375F)));
    assert_eq!(app.painted.skin.look, all.skin.look, "lo demás sigue");
    new.rusty.accent = true;
    app.apply_settings(new);
    assert_eq!(app.painted, all);
}

#[test]
fn a_style_of_notchi_leaves_only_the_material_of_rusty_files() {
    let rusty = Rusty::new("own-style");
    let (mut app, _w) = app(2);
    follow(&mut app);
    app.st.settings.frost_glass.blur = 2.0;
    rusty.write(DARK_GLASS);
    app.refresh_look();
    let all = app.painted.clone();
    assert!(app.style() == Style::Liquid && all.veil.is_some());
    let mut new = app.st.settings.clone();
    new.choose_own_style(Style::Frost);
    app.apply_settings(new.clone());
    assert_eq!((app.style(), app.glass_prefs()), (Style::Frost, new.frost_glass));
    assert_eq!(
        (app.painted.veil, app.painted.skin.look),
        (None, new.skin.params(Style::Frost, None).look)
    );
    assert_eq!(app.painted.skin.accents.blue, all.skin.accents.blue, "su énfasis sigue");
    // Rusty Files cambia de material: el del usuario no se mueve.
    rusty.write(LIGHT_MICA);
    app.refresh_look();
    assert!(app.painted.followed && app.style() == Style::Frost && app.painted.veil.is_none());
    // La vista previa de sus deslizadores también es la suya.
    let dragged = GlassPrefs {
        blur: 0.5,
        ..new.frost_glass
    };
    app.glass_preview = Some(dragged);
    assert_eq!(app.glass_prefs(), dragged);
    // La baldosa de Rusty Files lo devuelve, y el estilo elegido espera.
    rusty.write(DARK_GLASS);
    new.choose_rusty();
    app.apply_settings(new.clone());
    app.refresh_look();
    assert_eq!(app.painted, all);
    assert_eq!(app.st.settings.style, Style::Frost);
}

#[test]
fn a_rule_with_a_style_leaves_the_rest_of_rusty_files() {
    let rusty = Rusty::new("rule-style");
    let (mut app, _w) = app(1);
    follow(&mut app);
    rusty.write(DARK_GLASS);
    app.refresh_look();
    assert!(app.remote_step(&notchi_core::rules::Step::Skin(Style::Smoke)));
    assert!(app.style() == Style::Smoke && app.painted.followed);
    assert!(app.st.settings.follow_rusty_skin && !app.st.settings.rusty.material);
}

#[test]
fn with_every_part_off_the_app_lets_go_of_rusty_files() {
    let rusty = Rusty::new("all-off");
    let (mut app, _w) = app(1);
    follow(&mut app);
    rusty.write(DARK_GLASS);
    app.refresh_look();
    assert!(app.needs_now().look);
    let mut new = app.st.settings.clone();
    (new.rusty.material, new.rusty.accent) = (false, false);
    (new.rusty.font, new.rusty.text_size) = (false, false);
    app.apply_settings(new);
    assert!(!app.painted.followed && app.painted.windows.is_none());
    assert!(!app.needs_now().look, "ni se vigila");
}

#[test]
fn only_the_wash_changes_and_every_notch_repaints() {
    // De un material a otro del mismo estilo, o su baño: ningún color de los
    // de siempre cambia, solo el velo (D480).
    let rusty = Rusty::new("wash");
    let (mut app, _w) = app(2);
    follow(&mut app);
    let washed = |surface: u32| {
        let mut v: serde_json::Value = serde_json::from_slice(DARK_GLASS).unwrap();
        v["glass"]["surface"] = surface.into();
        serde_json::to_vec(&v).unwrap()
    };
    rusty.write(&washed(20));
    app.refresh_look();
    let thin = app.painted.clone();
    rusty.write(&washed(100));
    app.refresh_look();
    assert!(app.painted.veil.unwrap().a > thin.veil.unwrap().a);
    let same = Painted {
        veil: thin.veil,
        ..app.painted.clone()
    };
    assert_eq!(same, thin);
}

/// El centro de `px`, en un DIB de `w` píxeles de ancho.
fn pixel(px: &[u8], w: i32, x: i32, y: i32) -> [u8; 4] {
    let i = ((y * w + x) * 4) as usize;
    [px[i + 2], px[i + 1], px[i], px[i + 3]]
}

#[test]
fn every_material_paints_readable_in_every_theme_and_accent() {
    // El banco de pintado de la fase R5: cada material con cada tema y varios
    // énfasis, sobre los peores cristales que deja el motor, píxel a píxel.
    use crate::ui::{Hit, Input};
    use notchi_core::settings_theme::contrast;
    const AREA: RECT = RECT {
        left: 0,
        top: 0,
        right: 400,
        bottom: 120,
    };
    let (w, h) = (AREA.right, AREA.bottom);
    let (body, r, shoulder) = (Rect::new(60.0, 0.0, 280.0, 90.0), 20.0, 10.0);
    let mut veils = 0;
    for theme in ["dark", "light", "black"] {
        for material in ["solid", "mica", "mica_alt", "acrylic", "glass"] {
            for accent in ["#60CDFF", "#005FB8", "#FFF100", "#C239B3"] {
                let light = theme == "light";
                let v = serde_json::json!({
                    "theme": theme, "material": material, "accent": accent, "glass": {"surface": 50},
                    "colors": {"window": if light { "#F3F3F34D" } else { "#20202066" }, "text": if light { "#1B1B1B" } else { "#FFFFFF" }}
                });
                let l = rusty_look::RustyLook::parse(v.to_string().as_bytes()).unwrap();
                let s = Settings {
                    follow_rusty_skin: true,
                    ..Settings::legacy()
                };
                let p = rusty_look::paint(&s, None, Some(&l), None);
                let what = format!("{theme} {material} {accent}");
                let behind: &[u8] = match (p.style.is_glass(), light) {
                    (false, _) => &[0],
                    (true, false) => &[0, 0x72],
                    (true, true) => &[0x88, 0xFF],
                };
                for &g in behind {
                    let mut gfx = Gfx::software(96.0, HWND::default()).unwrap();
                    gfx.set_surface(w, h).unwrap();
                    gfx.set_accents(p.skin.accents);
                    let dark_ink = p.style.is_glass() && light;
                    gfx.set_look(p.frame_look(dark_ink, p.style.is_glass()));
                    if p.style.is_glass() {
                        let img = crate::gfx::ImageData::new(w as u32, h as u32, [g, g, g, 255].repeat((w * h) as usize));
                        gfx.pretend_frozen(img, AREA, (body, r, shoulder));
                    }
                    let (mut input, mut hits) = (Input::default(), Vec::<Hit>::new());
                    {
                        let mut c = gfx.begin(AREA).unwrap();
                        if !c.frozen_glass(AREA, None) {
                            paint_body(&mut c, body, r, shoulder);
                        } else if let Some(veil) = p.frame_veil(dark_ink) {
                            paint_veil(&mut c, body, r, shoulder, veil, probe_rect(body, 1.0, false));
                            veils += 1;
                        }
                        let ui = crate::ui::Ui::new(&mut c, &mut input, &mut hits, 0.0);
                        // Dos cuadros con la tinta y con el énfasis.
                        ui.c.fill_rect(Rect::new(100.0, 30.0, 20.0, 20.0), palette::TEXT);
                        ui.c.fill_rect(Rect::new(140.0, 30.0, 20.0, 20.0), palette::BLUE);
                    }
                    gfx.end().unwrap();
                    let (_, _, px) = gfx.pixels();
                    let at = |x, y| {
                        let [r, g, b, a] = pixel(&px, w, x, y);
                        assert_eq!(a, 255, "{what}: opaco en ({x}, {y})");
                        Color::hex(u32::from_be_bytes([0, r, g, b]))
                    };
                    let (ground, ink, blue) = (at(200, 60), at(110, 40), at(150, 40));
                    assert!(contrast(ink, ground) >= 4.5, "{what} sobre {g}: {ink:?} en {ground:?}");
                    // El énfasis, si se cambió por el de Notchi, como con él.
                    let own = contrast(palette::BLUE, ground).min(3.0);
                    if !p.style.is_glass() {
                        assert!(contrast(blue, ground) >= own - 0.05, "{what}: {blue:?} en {ground:?}");
                    }
                    if let Some(veil) = p.veil {
                        let want = Color::lerp(Color::hex(u32::from(g) * 0x010101), veil.with_alpha(1.0), veil.a);
                        for (a, b) in [(want.r, ground.r), (want.g, ground.g), (want.b, ground.b)] {
                            assert!((a - b).abs() < 2.0 / 255.0, "{what} sobre {g}: {want:?} y {ground:?}");
                        }
                        // Fuera de la silueta, el cristal tal cual.
                        assert_eq!(pixel(&px, w, 10, 100), [g, g, g, 255], "{what}");
                    }
                }
            }
        }
    }
    // Acrílico y HyperGlass, en oscuro y en claro, con dos fondos y cuatro
    // énfasis; el negro no lleva material.
    assert_eq!(veils, 2 * 2 * 2 * 4);
}

#[test]
fn the_veil_leaves_the_mark_of_the_glass_only_while_it_is_there() {
    // El motor quita su marca cuando ya sabe lo que quería (D420): entonces el
    // velo cubre el borde de arriba entero, sin una raya más clara (D480).
    const AREA: RECT = RECT {
        left: 0,
        top: 0,
        right: 200,
        bottom: 60,
    };
    let (w, body) = (AREA.right, Rect::new(40.0, 0.0, 120.0, 40.0));
    let row = |marked: bool| {
        let mut gfx = Gfx::software(96.0, HWND::default()).unwrap();
        gfx.set_surface(w, AREA.bottom).unwrap();
        gfx.pretend_glass(crate::gfx::ImageData::new(200, 60, [90, 90, 90, 255].repeat(200 * 60)));
        {
            let mut c = gfx.begin(AREA).unwrap();
            assert!(c.glass(Rect::new(0.0, 0.0, 200.0, 60.0)));
            let veil = Color::hex(0x202020).with_alpha(0.4);
            paint_veil(&mut c, body, 14.0, 10.0, veil, probe_rect(body, 1.0, marked));
        }
        gfx.end().unwrap();
        let px = gfx.pixels().2;
        (60..140).map(|x| pixel(&px, w, x, 0)).collect::<Vec<_>>()
    };
    let bare = [90, 90, 90, 255];
    let veiled = row(false);
    assert!(veiled[0] != bare && veiled.iter().all(|p| *p == veiled[0]), "{veiled:?}");
    let at = crate::glass::probe_x(body, 1.0) as usize - 60;
    for (i, p) in row(true).into_iter().enumerate() {
        let mark = (at..at + 4).contains(&i);
        assert_eq!(p, if mark { bare } else { veiled[0] }, "{i}");
    }
}

/// `dark-glass.json` con acrílico: las ventanas dejan ver el de Windows.
fn acrylic() -> Vec<u8> {
    let v = serde_json::json!({"version": 1, "theme": "dark", "material": "acrylic", "accent": "#60CDFF",
        "colors": {"window": "#20202066", "text": "#FFFFFF"}});
    serde_json::to_vec(&v).unwrap()
}

#[test]
fn with_high_contrast_or_no_transparency_the_windows_are_opaque_at_once() {
    let rusty = Rusty::new("opaque");
    let (mut app, _w) = app(1);
    follow(&mut app);
    rusty.write(&acrylic());
    app.refresh_look();
    let with = app.painted.clone();
    assert!(with.window_veil.is_some());
    // Lo que hace un `WM_SETTINGCHANGE`, sin tocar Windows ni el archivo.
    crate::addon::pin_see_through(false);
    app.look_at_screens();
    assert_eq!(app.painted.window_veil, None);
    let w = app.painted.windows.unwrap();
    assert!(w.window.a == 1.0 && notchi_core::settings_theme::contrast(w.text, w.window) >= 4.5);
    assert_eq!(app.painted.style, with.style, "el notch no cambia");
    crate::addon::pin_see_through(true);
    app.look_at_screens();
    assert_eq!(app.painted, with);
}

#[test]
fn with_an_older_rusty_files_turning_off_what_shows_lets_go_of_it() {
    // Un Rusty Files sin `look.json` (1.3.3) solo enseña material y acento.
    let rusty = Rusty::new("older");
    let (mut app, _w) = app(1);
    follow(&mut app);
    app.refresh_look();
    assert!(app.needs_now().look, "espera el archivo");
    for part in [0, 1] {
        let mut new = app.st.settings.clone();
        *[&mut new.rusty.material, &mut new.rusty.accent][part] = false;
        app.apply_settings(new);
    }
    assert!(!app.needs_now().look && !app.st.settings.rusty.any(true));
    // Rusty Files se actualiza y escribe el suyo: no entra nada sin pedirlo.
    rusty.write(&sized(125, "Verdana"));
    app.refresh_look();
    assert!(!app.painted.followed && app.painted.font.is_none() && app.painted.scale == app.st.settings.scale);
    assert!(!app.needs_now().look);
}

#[test]
fn a_part_from_another_day_comes_back_with_the_file() {
    // Guardada con un Rusty Files que la enseñaba; con uno que no, ni se sigue
    // ni se vigila, y vuelve al abrir el notch con el archivo puesto.
    let rusty = Rusty::new("another-day");
    let (mut app, w) = app(1);
    follow(&mut app);
    (app.st.settings.rusty.material, app.st.settings.rusty.accent) = (false, false);
    app.refresh_look();
    assert!(!app.painted.followed && !app.needs_now().look);
    rusty.write(&sized(112, "Verdana"));
    open(&mut app, &w[0]);
    assert!(app.painted.followed && app.needs_now().look);
    assert_eq!(app.painted.font.as_deref(), Some("Verdana"));
}

#[test]
fn the_default_profile_brings_back_rusty_files_from_everywhere() {
    use notchi_core::profiles::Profile;
    let rusty = Rusty::new("profile");
    let (mut app, _w) = app(1);
    follow(&mut app);
    rusty.write(DARK_GLASS);
    app.refresh_look();
    let from_a_rule = |app: &mut App| assert!(app.remote_step(&notchi_core::rules::Step::Profile(Profile::Notchi)));
    let from_the_tray = |app: &mut App| app.set_profile(Some(Profile::Notchi));
    for back in [&from_a_rule as &dyn Fn(&mut App), &from_the_tray] {
        let mut new = app.st.settings.clone();
        new.choose_own_style(Style::Smoke);
        app.apply_settings(new);
        assert!(app.style() == Style::Smoke && !Profile::Notchi.in_use(&app.st.settings));
        back(&mut app);
        assert!(app.style() == Style::Liquid && app.painted.material_followed);
        assert!(Profile::Notchi.in_use(&app.st.settings));
    }
}

#[test]
fn opening_the_notch_reads_it_without_a_watcher() {
    let rusty = Rusty::new("opening");
    let (mut app, w) = app(1);
    follow(&mut app);
    rusty.write(LIGHT_MICA);
    open(&mut app, &w[0]);
    assert_eq!(app.style(), Style::Light);
}

#[test]
fn a_warning_waits_for_the_burst_and_reads_once() {
    let rusty = Rusty::new("burst");
    let (mut app, _w) = app(1);
    follow(&mut app);
    rusty.write(LIGHT_MICA);
    app.on_event(AppEvent::RustyLook);
    app.on_event(AppEvent::RustyLook);
    assert!(!app.painted.followed, "el aviso no lee");
    app.on_timer(TIMER_LOOK);
    assert!(app.painted.followed);
    // Y el temporizador se quita solo.
    assert!(unsafe { KillTimer(app.helper, TIMER_LOOK) }.is_err());
}

#[test]
fn alone_nothing_is_followed() {
    let (mut app, _w) = app(1);
    follow(&mut app);
    app.refresh_look();
    assert!(!app.painted.followed);
    assert!(!app.needs_now().look, "ni se vigila");
}

/// `dark-glass.json` con otro tamaño de texto y otra letra.
fn sized(percent: u32, font: &str) -> Vec<u8> {
    let mut v: serde_json::Value = serde_json::from_slice(DARK_GLASS).unwrap();
    v["text_percent"] = percent.into();
    v["font"] = font.into();
    serde_json::to_vec(&v).unwrap()
}

#[test]
fn the_text_size_of_rusty_files_never_grows_a_notch() {
    // D523: solo agranda las ventanas.
    let rusty = Rusty::new("size");
    let (mut app, _w) = app(2);
    follow(&mut app);
    let places = |app: &App| -> Vec<_> {
        app.notches()
            .map(|n| ((n.surface.x, n.surface.y, n.surface.w, n.surface.h), n.gfx.scale(), n.cx))
            .collect()
    };
    app.for_each_notch(&mut |app| app.layout_surface());
    let own = places(&app);
    for percent in [87, 93, 112, 125] {
        rusty.write(&sized(percent, "Segoe UI Variable"));
        app.refresh_look();
        assert_eq!(places(&app), own, "{percent}");
        assert_eq!(app.painted.zoom, percent as f32 / 100.0);
    }
    assert_eq!(app.st.settings.scale, 1.0, "el ajuste no se toca");
    // Sin esa parte tampoco cambia, y manda "Tamaño del notch", que lo deja
    // centrado en su pantalla y en píxeles enteros.
    let mut new = app.st.settings.clone();
    new.rusty.text_size = false;
    app.apply_settings(new.clone());
    assert_eq!((places(&app), app.painted.zoom), (own.clone(), 1.0));
    new.rusty.text_size = true;
    for scale in [0.8, 1.2, 1.6] {
        new.scale = scale;
        app.apply_settings(new.clone());
        for (n, was) in app.notches().zip(&own) {
            assert!((n.gfx.scale() - was.1 * scale).abs() < 1e-4, "{scale}");
            let r = n.monitor.rect;
            assert_eq!(n.surface.x * 2 + n.surface.w, r.left + r.right, "{scale}");
            assert_eq!(n.surface.y, was.0 .1);
            assert!((n.cx * n.gfx.scale() * 2.0 - n.surface.w as f32).abs() < 0.01);
        }
    }
}

#[test]
fn its_font_reaches_the_notch_and_leaves_with_its_part() {
    let rusty = Rusty::new("font");
    let (mut app, _w) = app(1);
    follow(&mut app);
    let turn = |app: &App| app.gpu.kit.font_turn();
    rusty.write(&sized(100, "Courier New"));
    app.refresh_look();
    assert_eq!(turn(&app), 1);
    // Una que este PC no tiene: la de Notchi.
    rusty.write(&sized(100, "Notchi No Existe"));
    app.refresh_look();
    assert_eq!(turn(&app), 2);
    rusty.write(&sized(100, "Courier New"));
    app.refresh_look();
    let mut new = app.st.settings.clone();
    new.rusty.font = false;
    app.apply_settings(new);
    assert_eq!((turn(&app), app.painted.font.clone()), (4, None));
}

/// Un notch cerrado por software, quieto en el reposo largo con `style`, y el
/// frame siguiente a cada vez que se llama.
fn asleep_in(style: Style) -> (App, Vec<super::tests::Hidden>, impl FnMut(&mut App)) {
    let (mut app, w) = app(1);
    // La GPU de verdad llegaría a mitad de la prueba, en un frame cualquiera.
    app.gpu.refuse();
    unsafe { SetWindowLongPtrW(w[0].0, GWL_EXSTYLE, (WS_EX_TOOLWINDOW | WS_EX_LAYERED).0 as isize) };
    app.st.settings.style = style;
    app.repaint_look();
    // Dormida desde hace un rato.
    app.st.mascot = Some(Mascot::new(clock::mono() - 7200.0, 7, 60.0));
    let period = 1.0 / 60.0;
    let mut at = clock::mono();
    let mut next = move |app: &mut App| {
        at = at.max(clock::mono()) + period;
        app.frame(Some(FrameTick {
            vblank: at,
            period,
            resumed: false,
        }));
    };
    for _ in 0..200 {
        next(&mut app);
    }
    assert!(!app.n.last_motion, "quieto");
    (app, w, next)
}

/// Lo que se ve arriba del todo del cuerpo, junto a su borde izquierdo.
fn ground(app: &App) -> [u8; 4] {
    let (w, _, px) = app.n.gfx.pixels();
    let s = app.n.gfx.scale();
    let body = app.n.island.body_rect_at(app.n.cx);
    pixel(&px, w, ((body.x + 4.0) * s) as i32, (2.0 * s) as i32)
}

const FROZEN: [u8; 4] = [250, 210, 120, 255];

/// Congela un cristal de [`FROZEN`] tal como está el notch.
fn freeze(app: &mut App) {
    let s = app.n.gfx.scale();
    let area = crate::gfx::px_rect(app.n.island.canvas_rect_at(app.n.cx), s, 1, app.n.surface.w, app.n.surface.h);
    let (w, h) = ((area.right - area.left) as u32, (area.bottom - area.top) as u32);
    let [r, g, b, a] = FROZEN;
    let img = crate::gfx::ImageData::new(w, h, [b, g, r, a].repeat((w * h) as usize));
    let (body, r) = (app.n.island.body_rect_at(app.n.cx), app.n.island.current().r);
    app.n.gfx.pretend_frozen(img, area, (body, r, app.shoulder(r)));
}

#[test]
fn fullscreen_hud_reuses_the_rendered_glass_until_dismissal() {
    for style in [Style::Frost, Style::Liquid] {
        let (mut app, _w, mut next) = asleep_in(style);
        app.st.mascot = None;
        app.set_fullscreen(true);
        app.offer_hud(HudKind::Brightness(55));
        // Simulate a cold first frame arriving after the entrance has settled.
        for _ in 0..20 {
            next(&mut app);
        }
        assert_eq!(app.n.hud_progress, 1.0);
        assert!(app.glass_wanted());
        assert_eq!(app.n.gfx.look(), app.painted.frame_look(false, false));
        freeze(&mut app);
        app.n.hud_sampled = true;
        assert!(!app.glass_wanted());
        for _ in 0..18 {
            next(&mut app);
        }
        assert_eq!(ground(&app), FROZEN);
        app.offer_hud(HudKind::Volume { level: 35, muted: false });
        next(&mut app);
        assert_eq!(ground(&app), FROZEN);
        assert!(!app.glass_live());
        app.on_timer(TIMER_HUD);
        for _ in 0..16 {
            next(&mut app);
        }
        assert!(!app.n.shown && !app.n.hud_sampled);
        assert!(!app.n.gfx.has_frozen_glass(RECT::default(), true));
    }
}

#[test]
fn waking_up_keeps_the_glass_until_the_live_one_arrives() {
    // A412: al abrir desde el reposo largo el notch ya crece, y la copia de la
    // pantalla llega unos frames después.
    for style in [Style::Liquid, Style::Frost] {
        let (mut app, w, mut next) = asleep_in(style);
        freeze(&mut app);
        next(&mut app);
        assert_eq!(ground(&app), FROZEN, "{style:?}: dormido");
        app.st.mascot = None;
        open(&mut app, &w[0]);
        let from = app.n.island.current().w;
        for i in 0..60 {
            next(&mut app);
            assert_eq!(
                ground(&app),
                FROZEN,
                "{style:?}: frame {i}, a {} de ancho",
                app.n.island.current().w
            );
        }
        assert!(app.n.island.current().w > from + 100.0, "se abrió");
    }
}

#[test]
fn a_frozen_glass_is_only_for_the_style_that_froze() {
    let (mut app, w, mut next) = asleep_in(Style::Liquid);
    freeze(&mut app);
    app.st.settings.style = Style::Smoke;
    app.repaint_look();
    next(&mut app);
    assert_ne!(ground(&app), FROZEN, "dormido");
    app.st.mascot = None;
    open(&mut app, &w[0]);
    for i in 0..60 {
        next(&mut app);
        assert_ne!(ground(&app), FROZEN, "frame {i}");
    }
}

/// Lo que pinta un frame de la app, y el siguiente cada vez que se llama, con
/// la GPU pedida y sin llegar nunca.
fn waiting_in(style: Style) -> (App, Vec<super::tests::Hidden>, impl FnMut(&mut App)) {
    let (mut app, w) = app(1);
    app.gpu.stall();
    unsafe { SetWindowLongPtrW(w[0].0, GWL_EXSTYLE, (WS_EX_TOOLWINDOW | WS_EX_LAYERED).0 as isize) };
    app.st.settings.style = style;
    app.repaint_look();
    let period = 1.0 / 60.0;
    let mut at = clock::mono();
    let next = move |app: &mut App| {
        at = at.max(clock::mono()) + period;
        app.frame(Some(FrameTick {
            vblank: at,
            period,
            resumed: false,
        }));
    };
    (app, w, next)
}

/// Algo del notch se ve.
fn in_sight(app: &App) -> bool {
    app.n.gfx.pixels().2.iter().any(|b| *b != 0)
}

#[test]
fn fullscreen_glass_starts_transparent_and_animates_from_the_first_snapshot() {
    for style in [Style::Frost, Style::Liquid] {
        let (mut app, _w, mut next) = waiting_in(style);
        app.set_fullscreen(true);
        app.offer_hud(HudKind::Volume { level: 50, muted: false });
        for _ in 0..3 {
            next(&mut app);
            assert!(app.n.shown && !in_sight(&app));
            assert_eq!(app.n.hud_progress, 0.0);
        }
        freeze(&mut app);
        app.n.hud_sampled = true;
        next(&mut app);
        assert!(app.n.hud_progress > 0.0 && app.n.hud_progress < 0.5);
        for _ in 0..15 {
            next(&mut app);
        }
        assert_eq!(ground(&app), FROZEN);
    }
}

#[test]
fn fullscreen_glass_falls_back_if_the_first_frame_never_arrives() {
    let (mut app, _w, mut next) = waiting_in(Style::Frost);
    app.set_fullscreen(true);
    app.offer_hud(HudKind::Brightness(55));
    for _ in 0..36 {
        next(&mut app);
    }
    assert!(in_sight(&app));
}

#[test]
fn the_notch_appears_with_its_glass_and_not_smoked() {
    // A413: al arrancar no hay ningún cristal que enseñar, ni vivo ni congelado.
    let limit = (notchi_core::glass::FIRST_GLASS_S * 60.0) as usize;
    for style in [Style::Liquid, Style::Frost] {
        let (mut app, _w, mut next) = waiting_in(style);
        for i in 0..limit - 5 {
            next(&mut app);
            assert!(!in_sight(&app), "{style:?}: frame {i}");
        }
        for _ in 0..10 {
            next(&mut app);
        }
        assert!(in_sight(&app), "{style:?}: si no llega, no se queda sin notch");
    }
    for style in [Style::Classic, Style::Smoke] {
        let (mut app, _w, mut next) = waiting_in(style);
        next(&mut app);
        assert!(in_sight(&app), "{style:?}: sin cristal no espera");
    }
}

#[test]
fn coming_back_shows_the_glass_it_had() {
    // A413: tras una pantalla completa, o al desbloquear la sesión, el que
    // hubiera guardado hasta que llega el vivo.
    for locked in [false, true] {
        let (mut app, _w, mut next) = waiting_in(Style::Liquid);
        for _ in 0..90 {
            next(&mut app);
        }
        freeze(&mut app);
        let out = |app: &mut App, on| match locked {
            true => {
                app.locked = on;
                if on {
                    app.put_glass_away();
                }
            }
            false => app.set_fullscreen(on),
        };
        out(&mut app, true);
        for _ in 0..3 {
            next(&mut app);
        }
        out(&mut app, false);
        for i in 0..90 {
            next(&mut app);
            assert_eq!(ground(&app), FROZEN, "bloqueada {locked}: frame {i}");
        }
    }
}

#[test]
fn coming_back_without_a_glass_to_show_waits_for_it() {
    let (mut app, _w, mut next) = waiting_in(Style::Liquid);
    app.set_fullscreen(true);
    for _ in 0..3 {
        next(&mut app);
        assert!(!in_sight(&app), "escondido");
    }
    app.set_fullscreen(false);
    next(&mut app);
    assert!(!in_sight(&app), "a la vista, esperando");
    // Y si ya no lleva cristal, nada que esperar ni que guardar.
    app.set_fullscreen(true);
    app.st.settings.style = Style::Smoke;
    app.repaint_look();
    app.set_fullscreen(false);
    next(&mut app);
    assert!(in_sight(&app));
}

#[test]
fn a_change_of_glass_while_asleep_draws_the_new_one_once() {
    // A413: dormida la mascota se quedaba el cristal del estilo de antes.
    let (mut app, _w, mut next) = waiting_in(Style::Liquid);
    app.st.mascot = Some(Mascot::new(clock::mono() - 7200.0, 7, 60.0));
    next(&mut app);
    freeze(&mut app);
    next(&mut app);
    assert!(!app.glass_live(), "dormido: congelado");
    app.st.settings.style = Style::Frost;
    app.repaint_look();
    next(&mut app);
    assert!(app.glass_live(), "vuelve lo justo para el nuevo");
    assert_eq!(ground(&app), FROZEN, "y mientras se ve el de antes");
    app.glass_arrived();
    assert!(!app.glass_live(), "y a dormir otra vez");
}

#[test]
fn choosing_a_glass_keeps_the_style_it_had_until_the_glass_arrives() {
    let limit = (notchi_core::glass::FIRST_GLASS_S * 60.0) as usize;
    for (from, to) in [(Style::Classic, Style::Liquid), (Style::Light, Style::Frost)] {
        let (mut app, _w, mut next) = waiting_in(from);
        for _ in 0..90 {
            next(&mut app);
        }
        let was = ground(&app);
        app.st.settings.style = to;
        app.repaint_look();
        for i in 0..limit - 5 {
            next(&mut app);
            assert_eq!(ground(&app), was, "{from:?} a {to:?}: frame {i}");
        }
        for _ in 0..10 {
            next(&mut app);
        }
        assert_ne!(ground(&app), was, "si no llega, el ahumado");
    }
}
