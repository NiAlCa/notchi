use super::super::notches::tests::{app, is_open, on, open};
use super::super::tests::Hidden;
use super::*;
use notchi_core::settings::Settings;
use notchi_core::unsaved::{Cause, File};

/// En qué notches se ve ahora un aviso o un HUD, por el puesto de su ventana.
fn shown(app: &mut App, w: &[Hidden]) -> Vec<usize> {
    let mut out = Vec::new();
    app.for_each_notch(&mut |app| {
        if matches!(app.target_mode(), Mode::Peek(_) | Mode::Hud(_)) {
            out.extend(w.iter().position(|w| w.0 == app.n.hwnd));
        }
    });
    out.sort_unstable();
    out
}

/// El cursor está en la pantalla de `w`.
fn cursor_at(app: &mut App, w: &Hidden) {
    let here = window::cursor_monitor();
    app.for_each_notch(&mut |app| {
        let handle = &mut app.n.monitor.handle;
        if app.n.hwnd == w.0 {
            *handle = here;
        } else if *handle == here {
            *handle = 1;
        }
    });
}

/// Algo a pantalla completa tapa las de `which`, y solo esas.
fn cover(app: &mut App, w: &[Hidden], which: &[usize]) {
    let taken: Vec<isize> = app
        .notches()
        .filter(|n| which.iter().any(|&i| w[i].0 == n.hwnd))
        .map(|n| n.monitor.handle)
        .collect();
    app.see_covered(&|d| taken.contains(&d));
}

fn hidden(app: &App, w: &[Hidden]) -> Vec<usize> {
    let is = |i: &usize| app.notches().any(|n| n.hwnd == w[*i].0 && n.hidden());
    (0..w.len()).filter(is).collect()
}

fn water() -> PeekKind {
    PeekKind::Counter(WATER)
}

#[test]
fn an_alert_shows_where_the_cursor_is_and_stays_there() {
    let (mut app, w) = app(2);
    cursor_at(&mut app, &w[1]);
    app.show_peek(water(), false);
    assert_eq!(shown(&mut app, &w), [1]);
    // El cursor se va: no salta.
    cursor_at(&mut app, &w[0]);
    assert_eq!(shown(&mut app, &w), [1]);
    // El siguiente sale donde esté entonces.
    app.dismiss_peek();
    assert!(shown(&mut app, &w).is_empty() && app.notches().all(|n| !n.alert));
    app.show_peek(water(), false);
    assert_eq!(shown(&mut app, &w), [0]);
    // Abierto uno en otra pantalla, los avisos esperan.
    app.dismiss_peek();
    open(&mut app, &w[1]);
    assert!(app.blocked());
}

#[test]
fn a_hud_does_not_jump_while_it_is_the_same() {
    let (mut app, w) = app(2);
    cursor_at(&mut app, &w[1]);
    app.offer_hud(HudKind::CapsLock(true));
    assert_eq!(shown(&mut app, &w), [1]);
    cursor_at(&mut app, &w[0]);
    app.offer_hud(HudKind::CapsLock(false));
    assert_eq!(shown(&mut app, &w), [1], "el mismo, con otro valor");
    app.offer_hud(HudKind::Volume { level: 40, muted: false });
    assert_eq!(shown(&mut app, &w), [0], "otro HUD es otro aviso");
    app.dismiss_hud();
    assert!(shown(&mut app, &w).is_empty());
}

#[test]
fn an_alert_on_every_display_is_only_one() {
    let (mut app, w) = app(3);
    app.st.settings.displays.alerts = AlertsOn::All;
    cover(&mut app, &w, &[2]);
    app.show_peek(water(), false);
    assert_eq!(shown(&mut app, &w), [0, 1], "en el tapado, no");
    // Se tapa uno: sigue en el otro.
    cover(&mut app, &w, &[0, 2]);
    assert_eq!(shown(&mut app, &w), [1]);
    assert!(app.peek.is_some());
    // Pulsarlo en uno lo quita de todos.
    cover(&mut app, &w, &[]);
    app.dismiss_peek();
    app.show_peek(water(), false);
    open(&mut app, &w[1]);
    assert!(app.peek.is_none() && shown(&mut app, &w).is_empty() && is_open(&app, &w[1]));
}

#[test]
fn a_fixed_display_gets_the_alerts_while_it_can() {
    let (mut app, w) = app(3);
    cursor_at(&mut app, &w[1]);
    app.st.settings.displays.alerts = AlertsOn::Fixed;
    app.alerts_display = Some(on(2).id);
    assert_eq!(app.pick(AlertsOn::Fixed), [w[2].0]);
    assert_eq!(app.alert_target(), w[2].0, "el final del Pomodoro, también");
    // Conectada y sin notch: el de la principal.
    app.alerts_display = Some("sin notch".into());
    assert_eq!(app.pick(AlertsOn::Fixed), [w[0].0]);
    // Sin conectar: la del cursor.
    app.alerts_display = None;
    assert_eq!(app.pick(AlertsOn::Fixed), [w[1].0]);
    // Con "Todas" el Pomodoro abre uno, que no puede haber más: el del cursor.
    app.alerts_display = Some(on(2).id);
    app.st.settings.displays.alerts = AlertsOn::All;
    assert_eq!(app.alert_target(), w[1].0);
}

#[test]
fn without_the_right_display_it_is_the_main_one_or_the_first() {
    let (mut app, w) = app(3);
    app.for_each_notch(&mut |app| app.n.primary = app.n.order == 1);
    app.alerts_display = Some("sin notch".into());
    assert_eq!(app.pick(AlertsOn::Fixed), [w[1].0], "conectada y sin notch: la principal");
    // Tapada la principal, el primero, se atienda a quien se atienda.
    cover(&mut app, &w, &[1]);
    app.serve(w[2].0);
    assert_eq!(app.pick(AlertsOn::Fixed), [w[0].0]);
    assert_eq!(app.pick(AlertsOn::All), [w[0].0, w[2].0]);
}

#[test]
fn the_end_of_a_pomodoro_waits_only_if_no_notch_is_in_sight() {
    let (mut app, w) = app(2);
    let ended = || Ended {
        mode: TimerMode::Pomodoro,
        sound: None,
        open: false,
    };
    cover(&mut app, &w, &[0]);
    app.timer_ended(ended());
    assert!(app.pomodoro_pending.is_none(), "uno a la vista");
    cover(&mut app, &w, &[0, 1]);
    app.timer_ended(ended());
    assert!(app.pomodoro_pending.is_some());
    // Al destaparse cualquiera, sale.
    cover(&mut app, &w, &[0]);
    assert!(app.pomodoro_pending.is_none());
}

/// Si `id` estaba puesto. Lo quita.
fn was_armed(app: &App, id: usize) -> bool {
    unsafe { KillTimer(app.timer_window(id), id) }.is_ok()
}

#[test]
fn the_full_screen_is_rechecked_while_anyone_waits_for_it() {
    let (mut app, w) = app(2);
    cover(&mut app, &w, &[1]);
    app.serve(w[0].0);
    assert!(was_armed(&app, TIMER_FULLSCREEN_RECHECK));
    app.on_timer(TIMER_FULLSCREEN_RECHECK);
    assert!(was_armed(&app, TIMER_FULLSCREEN_RECHECK), "el tapado es el otro");
    cover(&mut app, &w, &[]);
    app.on_timer(TIMER_FULLSCREEN_RECHECK);
    assert!(!was_armed(&app, TIMER_FULLSCREEN_RECHECK));
    // Con "Ocultar" apagado, solo por una regla que espera a que acabe.
    app.st.settings.hide_fullscreen = false;
    cover(&mut app, &w, &[1]);
    assert!(!was_armed(&app, TIMER_FULLSCREEN_RECHECK));
    cover(&mut app, &w, &[]);
    app.rules.listen_to_fullscreen();
    cover(&mut app, &w, &[1]);
    assert!(was_armed(&app, TIMER_FULLSCREEN_RECHECK));
}

#[test]
fn a_rule_hears_the_first_covered_and_the_last_free() {
    let (mut app, w) = app(2);
    app.rules.listen_to_fullscreen();
    let mut drunk = |which: &[usize]| {
        cover(&mut app, &w, which);
        counter::today(&app.st.store.counts, WATER, &clock::local_now())
    };
    assert_eq!([&[0][..], &[0, 1], &[1], &[]].map(&mut drunk), [50, 50, 50, 150]);
}

/// Entrar y salir antes de que la app atienda el aviso corre las dos reglas.
#[test]
fn the_rules_hear_what_came_and_went() {
    use services::fullscreen::fake::stepped;
    let (mut app, w) = app(2);
    app.rules.listen_to_fullscreen();
    let mut drunk = |steps: &[usize], which: &[usize]| {
        stepped(steps);
        cover(&mut app, &w, which);
        counter::today(&app.st.store.counts, WATER, &clock::local_now())
    };
    assert_eq!(drunk(&[1, 0], &[]), 150);
    // El último paso es lo que se ve ahora: no cuenta dos veces.
    assert_eq!(drunk(&[1], &[0]), 200);
    assert_eq!(drunk(&[0, 1], &[0]), 350);
    assert_eq!(drunk(&[2, 1, 0], &[]), 450);
    assert_eq!(drunk(&[], &[]), 450);
}

#[test]
fn turning_hide_off_shows_what_was_hidden() {
    let (mut app, w) = app(2);
    let handle = app.notches().find(|n| n.hwnd == w[1].0).unwrap().monitor.handle;
    services::fullscreen::fake::COVERED.set(vec![handle]);
    app.watch_displays();
    assert_eq!(hidden(&app, &w), [1]);
    assert!(app.may_raise());
    app.st.settings.hide_fullscreen = false;
    app.sync_fullscreen_watch();
    assert!(hidden(&app, &w).is_empty());
    // A la vista, pero sin ponerse encima del vídeo.
    app.serve(w[1].0);
    assert!(!app.may_raise());
}

#[test]
fn the_still_pointer_holds_only_the_alert_it_is_on() {
    let (mut app, w) = app(2);
    let mut pt = POINT::default();
    if unsafe { GetCursorPos(&mut pt) }.is_err() {
        return; // Con la sesión bloqueada no hay puntero.
    }
    cursor_at(&mut app, &w[0]);
    app.show_peek(water(), false);
    // El puntero, dentro de `at`, y lejos del otro.
    let place = |app: &mut App, at: HWND| {
        app.for_each_notch(&mut |app| {
            let s = app.n.gfx.scale();
            let (dx, dy) = ((app.n.cx * s) as i32, (8.0 * s) as i32);
            let far = if app.n.hwnd == at { 0 } else { 3000 };
            let _ = unsafe { SetWindowPos(app.n.hwnd, None, pt.x - dx + far, pt.y - dy, 10, 10, SWP_NOACTIVATE | SWP_NOZORDER) };
        });
    };
    place(&mut app, w[1].0);
    assert!(!app.cursor_on_alert(), "sobre el que no lo enseña");
    // Lo sostenía otro: un respiro antes de irse, y luego se va.
    app.peek_held = true;
    app.on_timer(TIMER_PEEK);
    assert!(app.peek.is_some() && !app.peek_held);
    place(&mut app, w[0].0);
    assert!(app.cursor_on_alert());
    app.on_timer(TIMER_PEEK);
    assert!(app.peek_held && app.peek.is_some());
    // El siguiente aviso no lo hereda.
    app.show_peek(water(), false);
    assert!(!app.peek_held);
}

#[test]
fn a_covered_display_hides_only_its_notch() {
    let (mut app, w) = app(2);
    cursor_at(&mut app, &w[0]);
    open(&mut app, &w[1]);
    cover(&mut app, &w, &[0]);
    assert_eq!(hidden(&app, &w), [0]);
    assert!(is_open(&app, &w[1]), "el otro no se entera");
    app.close_open();
    // Con uno a la vista no se retiene nada: sale en él.
    assert!(!app.blocked() && !app.all_hidden());
    app.show_peek(water(), false);
    assert_eq!(shown(&mut app, &w), [1]);
    assert_eq!(app.target(), w[1].0, "la bandeja abre el que se ve");
    open(&mut app, &w[0]);
    assert!(!app.any_open(), "tapado no se abre");
    // Las dos: ya no hay dónde.
    cover(&mut app, &w, &[0, 1]);
    assert!(app.blocked() && app.all_hidden());
    cover(&mut app, &w, &[1]);
    assert_eq!(hidden(&app, &w), [1], "se libera solo la suya");
}

#[test]
fn what_covers_a_display_does_not_close_the_other() {
    let (mut app, w) = app(2);
    cover(&mut app, &w, &[0]);
    app.serving(w[1].0, &mut |app| app.open_planner(None));
    // Que cambie la principal no cambia qué pantalla está tapada.
    app.for_each_notch(&mut |app| app.n.primary = !app.n.primary);
    cover(&mut app, &w, &[0]);
    assert_eq!((app.front(), hidden(&app, &w)), (w[1].0, vec![0]));
    assert!(is_open(&app, &w[1]) && app.open_notch().unwrap().planner_open);
}

#[test]
fn opening_one_keeps_the_alert_of_the_other() {
    let (mut app, w) = app(2);
    cursor_at(&mut app, &w[0]);
    // El que se ve en el que se abre cuenta como visto.
    app.show_peek(PeekKind::Welcome, false);
    open(&mut app, &w[0]);
    assert!(app.peek.is_none() && app.offer.is_none());
    app.close_open();
    // El de la otra pantalla espera a que se cierre este.
    app.show_peek(PeekKind::Welcome, false);
    open(&mut app, &w[1]);
    assert!(app.peek.is_none());
    assert_eq!(app.offer, Some(PeekKind::Welcome));
}

#[test]
fn an_alert_leaves_a_covered_display() {
    let (mut app, w) = app(2);
    cursor_at(&mut app, &w[0]);
    app.show_peek(water(), false);
    // A otro notch a la vista.
    cover(&mut app, &w, &[0]);
    assert_eq!(shown(&mut app, &w), [1]);
    // Y si no lo hay, a la cola.
    cover(&mut app, &w, &[0, 1]);
    assert!(app.peek.is_none() && app.reminders.is_pending());
    // El HUD es de un momento: se pierde.
    cover(&mut app, &w, &[]);
    app.dismiss_peek();
    app.offer_hud(HudKind::CapsLock(true));
    assert_eq!(shown(&mut app, &w), [0]);
    cover(&mut app, &w, &[0]);
    assert_eq!(shown(&mut app, &w), [1]);
    cover(&mut app, &w, &[0, 1]);
    assert!(app.hud.is_none());
}

#[test]
fn what_is_not_saved_is_one_notice_for_all_the_notches() {
    // Sale donde los demás avisos y, si tapan esa pantalla, pasa a otra; sin
    // ninguna a la vista vuelve a esperar (D351, D390).
    let (mut app, w) = app(2);
    let full = Cause::DiskFull;
    let show = |app: &mut App| {
        app.unsaved.set(File::Data, Some(full));
        app.unsaved.told(full);
        app.show_peek(PeekKind::Unsaved(full), false);
    };
    cursor_at(&mut app, &w[1]);
    show(&mut app);
    assert_eq!(shown(&mut app, &w), [1]);
    cover(&mut app, &w, &[1]);
    assert_eq!((shown(&mut app, &w), app.unsaved.due()), (vec![0], None), "no se dice otra vez");
    cover(&mut app, &w, &[0, 1]);
    assert_eq!((app.peek.is_none(), app.unsaved.due()), (true, Some(full)));
    // En todas, si el usuario lo eligió; y al arreglarse se va de todas.
    let (mut app, w) = self::app(2);
    app.st.settings.displays.alerts = AlertsOn::All;
    show(&mut app);
    assert_eq!(shown(&mut app, &w), [0, 1]);
    app.check_saves();
    assert_eq!(shown(&mut app, &w), [0, 1], "sigue siendo verdad");
    app.unsaved.set(File::Data, None);
    app.check_saves();
    assert!(app.peek.is_none() && shown(&mut app, &w).is_empty());
}

#[test]
fn an_alert_leaves_a_notch_that_goes_away() {
    let (mut app, w) = app(2);
    cursor_at(&mut app, &w[1]);
    app.show_peek(water(), false);
    assert_eq!(shown(&mut app, &w), [1]);
    app.remove_notch(w[1].0);
    assert_eq!(shown(&mut app, &w), [0]);
    assert!(app.peek.is_some());
}

#[test]
fn nothing_hides_with_the_setting_off_and_the_rules_still_hear() {
    let (mut app, w) = app(2);
    app.st.settings.hide_fullscreen = false;
    cover(&mut app, &w, &[0]);
    assert!(hidden(&app, &w).is_empty());
    assert_eq!(app.rules.covered(), 1);
    // Uno solo para "Ocultar": se cuentan igual.
    app.st.settings.hide_fullscreen = true;
    cover(&mut app, &w, &[0, 1]);
    assert_eq!((hidden(&app, &w), app.rules.covered()), (vec![0, 1], 2));
    // Una pantalla que se fue no cuenta.
    app.serving(w[1].0, &mut |app| app.n.away = true);
    cover(&mut app, &w, &[0, 1]);
    assert_eq!(app.rules.covered(), 1);
}

#[test]
fn a_covered_notch_gets_no_mascot_frames() {
    let (mut app, w) = app(2);
    cover(&mut app, &w, &[0]);
    app.st.mascot = Some(Mascot::new(clock::mono(), 1, SLEEP_AFTER_S));
    app.leave_rest(RestExit::Input);
    assert!(app.st.mascot.is_some(), "uno a la vista: sigue");
    cover(&mut app, &w, &[0, 1]);
    assert!(app.st.mascot.is_none(), "ninguno la enseña");
}

#[test]
fn the_pointer_on_any_of_them_holds_the_alert() {
    let (mut app, w) = app(2);
    app.st.settings.displays.alerts = AlertsOn::All;
    app.show_peek(water(), false);
    app.peek_held = true;
    // Entra en el segundo: el plazo se para para los dos.
    let at = |app: &App| {
        let s = app.n.gfx.scale();
        let r = app.target_hover_rect();
        LPARAM(((r.y + r.h / 2.0) * s) as isize * 0x1_0000 + ((r.x + r.w / 2.0) * s) as isize)
    };
    app.serve(w[1].0);
    let p = at(&app);
    app.handle_island(WM_MOUSEMOVE, WPARAM(0), p, &mut Vec::new());
    assert!(app.n.hovering && !app.peek_held && app.peek.is_some());
    // Al acabar, en ninguno queda nada, y el que tenía el puntero empieza de
    // cero.
    app.end_peek();
    assert!(app.notches().all(|n| !n.alert && !n.hovering));
}

#[test]
fn one_notch_does_what_it_did() {
    let (mut app, w) = app(1);
    for mode in [AlertsOn::Cursor, AlertsOn::All, AlertsOn::Fixed] {
        app.st.settings.displays.alerts = mode;
        app.show_peek(water(), false);
        assert_eq!(shown(&mut app, &w), [0]);
        app.dismiss_peek();
        assert_eq!((app.target(), app.alert_target()), (w[0].0, w[0].0));
    }
    app.show_peek(water(), false);
    cover(&mut app, &w, &[0]);
    assert!(app.blocked() && app.peek.is_none() && app.reminders.is_pending());
    assert!(app.pick(AlertsOn::All).is_empty());
    let s = Settings::default();
    assert_eq!((s.displays.alerts, s.displays.alerts_on), (AlertsOn::Cursor, None));
}

#[test]
fn a_refused_autostart_is_told_on_the_notch_when_no_window_says_it() {
    // Desde la bandeja o la pregunta del notch, sin Configuración (D450).
    let (mut app, w) = app(1);
    let done = |app: &mut App, on, refused| app.on_event(AppEvent::Autostart { on, refused });
    // La lectura del arranque no la pidió nadie.
    done(&mut app, false, true);
    assert_eq!((app.st.autostart, app.peek.is_none()), (Some(false), true));
    done(&mut app, true, false);
    assert!(app.peek.is_none(), "salió bien: nada que decir");
    // No se dejó: lo que se enseña es lo que hay, y se dice.
    done(&mut app, false, true);
    assert_eq!(app.st.autostart, Some(false));
    assert_eq!(app.peek, Some(PeekKind::AutostartRefused));
    assert_eq!(shown(&mut app, &w), [0]);
    assert!(app.settings_win.is_none(), "no abre ninguna ventana");
    // Tapado, espera; y otra orden que sale bien lo quita también de la cola.
    cover(&mut app, &w, &[0]);
    assert!(app.peek.is_none() && app.autostart_refused && app.notice_waits());
    done(&mut app, true, false);
    assert!(!app.autostart_refused && !app.notice_waits());
    cover(&mut app, &w, &[]);
    done(&mut app, false, true);
    assert_eq!(app.peek, Some(PeekKind::AutostartRefused));
    done(&mut app, true, false);
    assert!(app.peek.is_none() && shown(&mut app, &w).is_empty());
    // Con Windows en silencio espera, y sale cuando deja de estarlo (D182).
    let quiet = |on| services::fullscreen::fake::QUIET.set(Some(on));
    quiet(true);
    done(&mut app, false, true);
    assert!(app.peek.is_none() && app.autostart_refused && app.notice_waits());
    quiet(false);
    app.show_next_alert();
    assert_eq!(app.peek, Some(PeekKind::AutostartRefused));
    assert!(!app.autostart_refused);
}

#[test]
fn fullscreen_only_allows_level_huds_until_timeout() {
    let (mut app, w) = app(1);
    app.set_fullscreen(true);
    app.offer_hud(HudKind::CapsLock(true));
    assert!(app.hud.is_none());
    for k in [HudKind::Volume { level: 40, muted: false }, HudKind::Brightness(65)] {
        app.offer_hud(k);
        assert_eq!(shown(&mut app, &w), [0]);
        assert!(app.fullscreen_hud_here() && app.blocked());
        app.frame(None);
        assert!(app.n.shown);
        let advance = |app: &mut App| {
            app.frame(Some(FrameTick {
                vblank: app.n.last_frame_t,
                period: 1.0 / 60.0,
                resumed: false,
            }));
        };
        for _ in 0..14 {
            advance(&mut app);
        }
        assert_eq!(app.n.hud_progress, 1.0);
        app.on_timer(TIMER_HUD);
        advance(&mut app);
        assert!(app.n.shown && app.n.hud_progress > 0.0 && app.n.hud_progress < 1.0);
        for _ in 0..12 {
            advance(&mut app);
        }
        assert!(!app.fullscreen_hud_here() && app.n.hidden() && !app.n.shown);
    }
    app.st.settings.huds.volume = false;
    app.offer_hud(HudKind::Volume { level: 50, muted: true });
    assert!(app.hud.is_none());
    app.st.settings.fullscreen_hud = false;
    app.offer_hud(HudKind::Brightness(70));
    assert!(app.hud.is_none());
}
