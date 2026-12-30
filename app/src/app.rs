//! La app: posee la ventana del notch, el estado, el renderer y los
//! servicios; enruta mensajes de ventana, eventos de servicio y comandos de
//! las páginas.

use crate::activities;
use crate::clock;
use crate::commands::{ClipCmd, Command, MediaCmd, PomodoroCmd, ShelfCmd, TimerCmd, TodoCmd};
use crate::events::{
    AppEvent, EventSink, SendHwnd, WM_APP_APPBAR, WM_APP_EVENT, WM_APP_FRAME, WM_APP_GPU_READY, WM_APP_REMOTE, WM_APP_SCREENS,
    WM_APP_SETTLE_FOCUS, WM_APP_TRAY,
};
use crate::focus::Keyboard;
use crate::gfx::{notch_segments, px_rect, px_union, scale_about, union_rect, Canvas, Gfx, HitMask};
use crate::gpu::GpuShared;
use crate::island::{shoulder_for, Geom, Island, HIT_MARGIN, MAX_SHOULDER};
use crate::pages::{self, PageKind};
use crate::saver::{Saver, Written};
use crate::services;
use crate::services::shelf_worker;
use crate::state::{self, AppState, HudKind, LyricsStatus, Mode, PeekKind, View};
use crate::tray::{self, Tray};
use crate::ui::{map_key, CursorKind, Hit, Input, KeyInput, MouseButton, Ui};
use crate::window::{self, FrameClock, FrameTick, MonitorInfo};
use crate::{autostart, dragdrop, paths, shell, sim};
use notchi_core::actions::{page_on_open, Action, Happening, Now, OpenPage, Source, Wheel};
use notchi_core::activity::{arrive, HudTag, Incoming, Showing, Verdict};
use notchi_core::alerts::{next_alert, Alert, TaskAlerts};
use notchi_core::capture::By;
use notchi_core::closed_layout;
use notchi_core::command;
use notchi_core::counter::{self, Reminders, WATER};
use notchi_core::datetime::Date;
use notchi_core::datetime::LocalDateTime;
use notchi_core::displays;
use notchi_core::equalizer;
use notchi_core::focus::{self as keyboard, Settle};
use notchi_core::frametime::ambient_divisor;
use notchi_core::geom::{palette, Color, Point, Rect};
use notchi_core::glass_prefs::GlassPrefs;
use notchi_core::gpu_share::Goodbye;
use notchi_core::hover::{HoverEvent, HoverFsm};
use notchi_core::mascot::{can_rest, rest_wait, Mascot, RestBlockers, SLEEP_AFTER_S};
use notchi_core::mirror::{forward, Area};
use notchi_core::missed::{Message, Missed};
use notchi_core::news;
use notchi_core::notify::{Kind as Notice, Sound};
use notchi_core::profiles::Profile;
use notchi_core::rules::{all_needs, Trigger};
use notchi_core::rusty_look::{self, Painted};
use notchi_core::settings::{HoverClose, Settings};
use notchi_core::settings_edit::{keep_look, look_back};
use notchi_core::shelf::PathInfo;
use notchi_core::store::{load_json, load_store, LoadOutcome, Store};
use notchi_core::sysnews::{quiet, ChargerWatch, NetNews, NetWatch, PcBatteryWatch, PcNews, BRIGHTNESS_QUIET_S, RESUME_QUIET_S};
use notchi_core::timeline::Timeline;
use notchi_core::timer::{end_sound, Ended, Mode as TimerMode, Timer};
use notchi_core::unsaved::{self, Unsaved};
use notchi_core::welcome;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver};
use windows::core::{w, Result};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::Input::Ime::{ImmGetContext, ImmReleaseContext, ImmSetCompositionWindow, CFS_POINT, COMPOSITIONFORM};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::Input::{RegisterRawInputDevices, RAWINPUTDEVICE, RIDEV_INPUTSINK, RIDEV_REMOVE};
use windows::Win32::UI::WindowsAndMessaging::*;

mod alerts;
mod desktops_run;
mod notch;
mod notches;
mod resources_run;
mod rules_run;
use notch::{DrawnAs, Notch};
use notches::Seen;
pub use rules_run::{RulesEdit, RulesView};

/// No lo exporta el módulo WindowsAndMessaging de windows-rs 0.58.
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_CAPTURECHANGED_: u32 = 0x0215;

/// Temporizador del autómata de hover (abrir / cerrar).
const TIMER_HOVER: usize = 1;
/// Guardado con debounce.
const TIMER_SAVE: usize = 4;
/// El minuto cambia (reloj).
const TIMER_MINUTE: usize = 6;
/// Reintento del icono de bandeja.
pub const TIMER_TRAY: usize = 8;
/// Soltar el dispositivo GPU tras un rato cerrado y quieto.
const TIMER_GPU_IDLE: usize = 9;
/// `WM_WTSSESSION_CHANGE` y sus avisos de bloqueo (wtsapi32).
const WM_WTSSESSION_CHANGE: u32 = 0x02B1;
const WTS_SESSION_LOCK: usize = 0x7;
const WTS_SESSION_UNLOCK: usize = 0x8;
/// El Pomodoro: el final de la fase o, con su página a la vista, el próximo
/// segundo. Solo existe mientras la cuenta corre.
const TIMER_POMODORO: usize = 10;
/// Cerrar el notch que abrió el final de una fase (D47).
const TIMER_AUTO_CLOSE: usize = 11;
/// Caducidad del aviso que se ve (D52).
const TIMER_PEEK: usize = 12;
/// Las comprobaciones de los archivos sacados del Shelf (1, 5, 20 y 60 s
/// tras el arrastre, `RECHECK_S`; D85).
const TIMER_SHELF_RECHECK: usize = 13;
/// El HUD a la vista caduca (D92).
const TIMER_HUD: usize = 14;
/// Entrar en reposo cuando toque (`schedule_rest`, D101).
const TIMER_REST: usize = 16;
/// El siguiente cambio de la mascota (`Mascot::next_change`, D101).
const TIMER_MASCOT: usize = 17;
/// Tope de los frames de la mascota: se dibuja por software (O47).
const MASCOT_FPS: f64 = 30.0;
/// Volver a mirar la pantalla completa (`fullscreen_recheck_ms`, D93).
const TIMER_FULLSCREEN_RECHECK: usize = 18;
/// Guardado de `settings.json` con debounce (O10).
const TIMER_SAVE_SETTINGS: usize = 19;
/// Arranca los servicios poco después del primer frame (O41).
const TIMER_SERVICES: usize = 20;
/// Vence la espera de un cambio de lado del cristal (D133): un frame.
const TIMER_GLASS_FLIP: usize = 21;
/// El segundo (o el minuto de Pomodoro) siguiente de una pieza del notch
/// cerrado que cuenta (D175), o la batería que vuelve al sitio de una carátula
/// en pausa (D612): un frame. Solo con eso a la vista.
const TIMER_CLOSED: usize = 22;
/// Con un doble clic elegido, el clic sobre el notch cerrado espera a saber
/// si llega el segundo (`GetDoubleClickTime`, D177).
const TIMER_CLICK: usize = 23;
/// La música dejó de sonar y hay una regla que lo oye (`rules_run`).
const TIMER_MUSIC_STOP: usize = 24;
/// Las pantallas llevan un momento sin cambiar: crear o quitar notches (D341).
/// Solo existe entre un cambio y eso.
const TIMER_DISPLAYS: usize = 25;
/// Rusty Files pudo cambiar de aspecto (D383): leerlo cuando acabe la ráfaga.
/// Solo existe entre un aviso del vigilante y eso.
const TIMER_LOOK: usize = 26;
/// El paso a otro escritorio tarda en confirmarse, o el "No se pudo cambiar"
/// caduca (D364). Solo existe desde el clic hasta eso.
const TIMER_DESKTOPS: usize = 27;
/// Lo que se espera desde el primer aviso: unos cambios seguidos en Rusty Files
/// (arrastrar un color) dan una lectura cada vez, no una por cambio.
const LOOK_MS: u32 = 150;
/// Lo que cambia el volumen una muesca de la rueda (como las teclas de
/// Windows).
const WHEEL_VOLUME_STEP: f32 = 0.02;
const SERVICES_DELAY_MS: u32 = 300;
/// `data.json` a partir del cual el log sugiere sacar el historial aparte (O42).
const BIG_STORE: usize = 256 * 1024;
/// Al salir o al cerrar sesión, lo más que se espera a que acaben los guardados.
const SAVE_FLUSH: std::time::Duration = std::time::Duration::from_secs(3);
/// Confirmar una pérdida de Internet (`NetWatch::due`, D95).
const TIMER_NET: usize = 15;
/// Lo que dura la pregunta de iniciar con Windows (D510). Las duraciones de
/// los avisos y los HUD son ajustes (`alerts`, D179).
const ASK_S: f64 = 20.0;
/// Lo que queda como mínimo al quitar el puntero de encima del aviso.
const PEEK_LEAVE_S: f64 = 3.0;

/// Los muelles de crecimiento sobrepasan un 3 %; la superficie deja un 5 %.
const OVERSHOOT: f32 = 1.05;
/// Cadencia de la máscara de clics mientras el notch se mueve (es invisible,
/// así que puede ir uno o dos frames por detrás del contorno).
const MASK_INTERVAL: f64 = 1.0 / 30.0;
/// Cuánto tarda en desaparecer el contenido saliente (segundos).
const OUTGOING_FADE: f64 = 0.14;
/// El puntero vuelve al notch tan poco después de salir (mientras aún se
/// encoge) que se reabre al instante.
const REOPEN_S: f64 = 0.3;
/// Crecimiento del notch cerrado (ancho, alto, radio) mientras el puntero está encima.
const HOVER_LIFT: (f32, f32, f32) = (12.0, 4.0, 2.0);
/// El contenido entrante empieza a esta escala y estos dp más arriba, y se
/// asienta desde el borde mientras aparece.
const CONTENT_SCALE_FROM: f32 = 0.94;
const CONTENT_DROP: f32 = 6.0;
/// Escala mínima a la que encoge el contenido saliente al estrecharse el contorno.
const GHOST_MIN_SCALE: f32 = 0.6;

/// De quién es un temporizador: de la ventana auxiliar (lo común, que sigue
/// aunque un notch se vaya con su pantalla) o de la de su notch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
    Helper,
    Notch,
}

/// Los de cada notch: su puntero, su clic y su cristal. Los demás son de la
/// auxiliar, también el de la GPU, que es de todos.
fn timer_owner(id: usize) -> Owner {
    match id {
        TIMER_HOVER | TIMER_CLICK | TIMER_GLASS_FLIP => Owner::Notch,
        _ => Owner::Helper,
    }
}

/// El repaso de las pantallas que pide un cambio. Windows avisa con varios
/// mensajes seguidos (`WM_DISPLAYCHANGE`, `WM_SETTINGCHANGE` por el área de
/// trabajo y, en la ventana del notch, `WM_DPICHANGED`): el primero lo pide y
/// los demás van en él.
#[derive(Default)]
struct ScreensLook {
    asked: bool,
}

impl ScreensLook {
    /// Lo pide a la auxiliar si no estaba pedido. `false`: no se pudo.
    fn ask(&mut self, helper: HWND) -> bool {
        self.asked = self.asked || unsafe { PostMessageW(helper, WM_APP_SCREENS, WPARAM(0), LPARAM(0)) }.is_ok();
        self.asked
    }

    /// Llegó: lo que cambie desde ahora pide otro.
    fn arrived(&mut self) {
        self.asked = false;
    }
}

/// Cuánto del contenido saliente queda a los `age` segundos de su fundido
/// (un smoothstep: aguanta, luego se va).
fn outgoing_left(age: f64) -> f32 {
    let t = ((age / OUTGOING_FADE) as f32).clamp(0.0, 1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    /// Mensajes enviados mientras la app estaba prestada (un bucle de
    /// mensajes anidado corrió dentro de un handler) y ventanas que perdieron
    /// un WM_APP_FRAME. Al soltarla, cada uno vuelve a su ventana (A26).
    static MISSED: RefCell<Missed> = const { RefCell::new(Missed::new()) };
}

/// Trabajo modal que debe correr sin la App prestada (bombea mensajes).
enum Deferred {
    Menu(POINT),
    /// Sacar del notch de esta ventana estas tarjetas del Shelf con
    /// `DoDragDrop` (D85).
    DragOut(HWND, Vec<u64>),
    /// Destruir la ventana de un notch que ya no está en la lista (D341).
    Gone(Box<Notch>),
    /// El diálogo de exportar o importar la configuración (D166).
    File(crate::settings_window::FileRequest),
}

/// `takeover`: releva a otra versión que estaba en marcha (D141).
pub fn main_entry(takeover: bool) -> i32 {
    match run(takeover) {
        Ok(code) => code,
        Err(e) => {
            perror!("fatal: {e}");
            3
        }
    }
}

fn run(takeover: bool) -> Result<i32> {
    window::register_classes(island_wndproc, helper_wndproc, settings_wndproc)?;
    let hwnd = window::create_island_window()?;
    let helper = window::create_helper_window()?;
    // Bloquear y desbloquear la sesión llega a la auxiliar (el cristal, D116).
    unsafe {
        let _ = windows::Win32::System::RemoteDesktop::WTSRegisterSessionNotification(
            helper,
            windows::Win32::System::RemoteDesktop::NOTIFY_FOR_THIS_SESSION,
        );
    }
    pinfo!("windows created");

    let (raw_settings, s_out) = notchi_core::settings_edit::load(&paths::settings_path());
    if let Some(m) = s_out.message() {
        pwarn!("settings: {m}");
    }
    let mut settings = raw_settings.clone().sanitized();
    // La bienvenida, pendiente en una instalación nueva (D182).
    let first_run = s_out == LoadOutcome::Missing;
    welcome::start(&mut settings, first_run, welcome::LOOK_VERSION);
    // El aspecto de Rusty Files, que trae también su idioma (D383).
    crate::rusty::reread();
    // El idioma, antes de pintar nada ni crear el menú (D147), y con él los
    // formatos de Windows (D173).
    let from_installer = crate::language::take_from_installer(first_run, &mut settings);
    let (lang, from) = crate::language::apply(settings.language_chosen, &settings.language, settings.follows_rusty());
    notchi_core::locale::set_collator(crate::winfmt::compare);
    crate::winfmt::install_formats(&settings.format_overrides(), Date::of(&clock::local_now()));
    if first_run {
        let from = if from_installer { "chosen in the installer" } else { from };
        let formats = notchi_core::locale::current();
        pinfo!("{}", notchi_core::first_run::summary(lang, from, &formats.locale));
    }
    // Un archivo de una versión más nueva se lee pero nunca se reescribe:
    // perdería los campos que esta versión no conoce.
    let settings_writable = s_out.writable() && !raw_settings.from_a_newer_version();
    if raw_settings.from_a_newer_version() {
        pwarn!(
            "settings.json is from a newer version (v{}); using it read-only",
            raw_settings.settings_version
        );
    }
    // Escribir el archivo nuevo, y los valores saneados, para que la
    // migración ocurra una vez y se quede.
    let mut not_written = None;
    if first_run || (settings != raw_settings && settings_writable) {
        // Con `settings_edit::to_pretty`, el mismo código que el guardado de
        // siempre (D166: una sola copia en el exe).
        let saved = notchi_core::settings_edit::to_pretty(&settings)
            .map_err(std::io::Error::other)
            .and_then(|bytes| notchi_core::store::save_bytes_atomic(&paths::settings_path(), &bytes));
        if let Err(e) = saved {
            pwarn!("saving settings failed: {e}");
            not_written = Some(e);
        }
    }
    let (raw_store, d_out) = load_store(&paths::store_path());
    if let Some(m) = d_out.message() {
        pwarn!("data: {m}");
    }
    // Igual que los ajustes: uno más nuevo se usa sin reescribirlo.
    let store_writable = d_out.writable() && !raw_store.from_a_newer_version();
    if raw_store.from_a_newer_version() {
        pwarn!("data.json is from a newer version (v{}); using it read-only", raw_store.version);
    }
    match notchi_core::store::keep_old_version(&paths::store_path(), &raw_store, &d_out) {
        Ok(None) => {}
        Ok(Some(_)) => pinfo!("data: kept a copy of the v{} file", raw_store.version),
        Err(e) => pwarn!("data: could not keep a copy of the v{} file: {e}", raw_store.version),
    }
    // Lo que ya se sabe que no se va a guardar en esta sesión (D390).
    let mut unsaved = Unsaved::default();
    let newer = (raw_settings.from_a_newer_version(), raw_store.from_a_newer_version());
    unsaved.set(unsaved::File::Settings, unsaved::Cause::at_start(&s_out, newer.0));
    unsaved.set(unsaved::File::Data, unsaved::Cause::at_start(&d_out, newer.1));
    let store = raw_store.migrated();

    let (tx, rx) = mpsc::channel();
    // A la auxiliar: un notch puede irse con su pantalla.
    let sink = EventSink::new(tx, SendHwnd::new(helper));
    let mut app = App::new(
        hwnd,
        helper,
        sink,
        rx,
        settings,
        store,
        settings_writable,
        store_writable,
        first_run,
    )?;
    if let Some(e) = &not_written {
        app.saver.note_failed(paths::settings_path(), e);
        unsaved.set(unsaved::File::Settings, Some(unsaved::Cause::of(e)));
    }
    app.unsaved = unsaved;
    APP.with(|c| *c.borrow_mut() = Some(app));
    with_app(|app| {
        app.start(takeover);
        app.accept_drops();
    });
    pinfo!("started; entering message loop");

    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    let code = APP.with(|c| c.borrow_mut().take().map(|mut a| a.shutdown()).unwrap_or(0));
    Ok(code)
}

/// Ejecuta `f` con la app si no está ya prestada (a prueba de reentradas).
pub fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    let r = APP.with(|c| {
        let mut g = c.try_borrow_mut().ok()?;
        let app = g.as_mut()?;
        let r = f(app);
        attend_missed(app);
        Some(r)
    })?;
    repost_missed();
    Some(r)
}

// Fuera de `with_app`, que se copia en el exe por cada sitio que la llama.
#[inline(never)]
fn attend_missed(app: &mut App) {
    if MISSED.with(|m| m.borrow_mut().take_screens()) {
        app.screens_changed();
    }
    for window in MISSED.with(|m| m.borrow_mut().take_frames()) {
        app.frame_lost(SendHwnd(window).hwnd());
    }
}

#[inline(never)]
fn repost_missed() {
    for m in MISSED.with(|m| m.borrow_mut().take()) {
        unsafe {
            let _ = PostMessageW(SendHwnd(m.window).hwnd(), m.msg, WPARAM(m.wp), LPARAM(m.lp));
        }
    }
}

/// Lee `clipboard.json` (D142). Uno dañado o que no se lee da un historial
/// vacío; el archivo se reescribe al salir.
fn load_clips(limits: notchi_core::limits::Limits) -> notchi_core::cliphist::ClipHistory {
    let (mut h, out): (notchi_core::cliphist::ClipHistory, _) = load_json(&paths::clipboard_path());
    if let Some(m) = out.message() {
        pwarn!("clipboard: {m}");
    }
    h.limits = limits;
    h.sanitize();
    h
}

/// Recuerda un mensaje de `hwnd` que no pudo atenderse porque la app estaba
/// prestada. Dice si con eso queda atendido.
fn note_missed(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> bool {
    let window = SendHwnd::new(hwnd).0;
    match msg {
        WM_APP_FRAME => MISSED.with(|m| m.borrow_mut().note_frame(window)),
        // Llegan una vez. El del notch no sigue hasta Windows, que lo
        // cambiaría de tamaño por su cuenta; los otros dos, sí.
        WM_DPICHANGED | WM_DISPLAYCHANGE | WM_SETTINGCHANGE => {
            MISSED.with(|m| m.borrow_mut().note_screens());
            return msg == WM_DPICHANGED;
        }
        WM_APP_EVENT | WM_MOUSELEAVE | WM_TIMER | WM_LBUTTONUP | WM_APP_TRAY | WM_APP_APPBAR | WM_APP_GPU_READY | WM_APP_SCREENS
        | WM_APP_SETTLE_FOCUS => {
            keep(window, msg, wp, lp);
        }
        // Repetirlo después diría algo que ya puede no ser verdad: se mira
        // entonces quién lo tiene (D290).
        WM_ACTIVATE => {
            ask_to_settle(hwnd);
            return false;
        }
        // Lo que Windows dice una vez a la auxiliar. Sigue hasta Windows, como
        // sin guardarlo, y vuelve por la cola.
        WM_WTSSESSION_CHANGE | WM_TIMECHANGE => {
            keep(window, msg, wp, lp);
            return false;
        }
        // Los que llevan un puntero no vuelven por la cola: Windows no los
        // admite. Salvo despertar y la pantalla, todos piden lo mismo, mirar la
        // energía.
        WM_POWERBROADCAST => {
            if let Some(on) = services::power::screen_on(wp, lp) {
                keep(window, msg, WPARAM(services::power::SCREEN_MARK), LPARAM(on as isize));
                return false;
            }
            let woke = wp.0 == PBT_APMRESUMEAUTOMATIC as usize;
            let what = if woke { PBT_APMRESUMEAUTOMATIC } else { PBT_APMPOWERSTATUSCHANGE };
            keep(window, msg, WPARAM(what as usize), LPARAM(0));
            return false;
        }
        // El shell se ha reiniciado: su número lo da Windows.
        _ if msg >= 0xc000 && msg == unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) } => {
            keep(window, msg, wp, lp);
            return false;
        }
        _ => return false,
    }
    true
}

fn keep(window: isize, msg: u32, wp: WPARAM, lp: LPARAM) {
    let (wp, lp) = (wp.0, lp.0);
    MISSED.with(|m| m.borrow_mut().note(Message { window, msg, wp, lp }));
}

/// Que el notch mire, fuera de este mensaje, si el teclado es de quien debe:
/// dentro de `WM_ACTIVATE` Windows aún lo está cambiando.
fn ask_to_settle(hwnd: HWND) {
    unsafe {
        let _ = PostMessageW(hwnd, WM_APP_SETTLE_FOCUS, WPARAM(0), LPARAM(0));
    }
}

unsafe extern "system" fn island_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let mut deferred = Vec::new();
    let res = with_app(|app| {
        // Una que no es de ningún notch, o que ya no: que la atienda Windows.
        app.serve(hwnd).then(|| app.handle_island(msg, wp, lp, &mut deferred)).flatten()
    });
    for d in deferred {
        run_deferred(d);
    }
    match res {
        Some(Some(r)) => r,
        Some(None) => DefWindowProcW(hwnd, msg, wp, lp),
        None if note_missed(hwnd, msg, wp, lp) => LRESULT(0),
        None => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn helper_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if services::fullscreen::on_helper_message(msg) {
        return LRESULT(0);
    }
    let mut deferred = Vec::new();
    let res = with_app(|app| {
        app.serve(app.front());
        app.handle_helper(msg, wp, lp, &mut deferred)
    });
    for d in deferred {
        run_deferred(d);
    }
    match res {
        Some(Some(r)) => r,
        Some(None) => DefWindowProcW(hwnd, msg, wp, lp),
        None if note_missed(hwnd, msg, wp, lp) => LRESULT(0),
        None => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// La ventana de ajustes: sus mensajes van a `App::handle_settings` (D106).
unsafe extern "system" fn settings_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let mut deferred = Vec::new();
    let res = with_app(|app| {
        app.serve(app.front());
        app.handle_settings(msg, wp, lp, &mut deferred)
    });
    for d in deferred {
        run_deferred(d);
    }
    match res {
        Some(Some(r)) => r,
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn run_deferred(d: Deferred) {
    match d {
        Deferred::File(req) => {
            use crate::settings_window::FileRequest;
            let Some((Some(owner), simulate)) = with_app(|app| (app.settings_win.as_ref().map(|w| w.hwnd), app.simulate)) else {
                return;
            };
            use crate::file_dialog::{open, save, Kind};
            let path = match req {
                FileRequest::Export => save(owner, simulate, Kind::Settings, crate::file_dialog::default_name()),
                FileRequest::Import => open(owner, simulate, Kind::Settings),
                FileRequest::ExportSkin(id) => {
                    let Some(k) = crate::skins::list().into_iter().find(|k| k.id == id) else {
                        return;
                    };
                    save(owner, simulate, Kind::Skin, &notchi_core::skin::export_name(&k.skin))
                }
                FileRequest::ImportSkin => open(owner, simulate, Kind::Skin),
                FileRequest::PickTarget(_) => open(owner, simulate, Kind::Target),
                _ => None,
            };
            if let Some(path) = path {
                with_app(|app| match req {
                    FileRequest::Export => app.export_settings(&path),
                    FileRequest::Import => app.import_settings(&path),
                    FileRequest::ExportSkin(id) => app.export_skin(id, &path),
                    FileRequest::ImportSkin => app.import_skin(&path),
                    FileRequest::PickTarget(i) => {
                        if let Some(w) = app.settings_win.as_mut() {
                            w.set_rule_path(i, path.to_string_lossy().into_owned());
                        }
                    }
                    _ => {}
                });
            }
        }
        Deferred::Gone(n) => {
            // Primero lo suyo en la GPU, y con la ventana se va la visual, que
            // es de ella.
            let hwnd = n.hwnd;
            drop(n);
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
        Deferred::DragOut(from, ids) => {
            let begin = |app: &mut App| app.serve(from).then(|| app.begin_drag_out(&ids)).flatten();
            let Some(paths) = with_app(begin).flatten() else {
                return;
            };
            let outcome = dragdrop::drag_out(&paths).unwrap_or_else(|e| {
                pwarn!("shelf: drag out failed: {e}");
                dragdrop::DragOutcome::default()
            });
            with_app(|app| app.end_drag_out(&ids, &outcome));
        }
        Deferred::Menu(pt) => {
            let Some((helper, items)) = with_app(|app| {
                // Antes del menú: si no, al cerrarlo el teclado volvería al
                // notch, que ya no lo quiere (D290).
                app.for_each_notch(&mut |app| app.let_go_of_keyboard());
                (
                    app.helper,
                    tray::menu_items(&app.st.settings, app.st.autostart, app.can_undo_profile()),
                )
            }) else {
                return;
            };
            let cmd = tray::show_menu(helper, pt, &items);
            with_app(|app| {
                app.serve(app.front());
                if let Some(cmd) = cmd {
                    app.on_menu(cmd);
                }
                app.request_frames();
            });
        }
    }
}

/// La ventana del notch: posición y tamaño en píxeles de pantalla.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Surface {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

pub struct App {
    /// El notch que se está atendiendo (D310).
    n: Box<Notch>,
    /// Los de las demás pantallas elegidas (D341); con una, ninguno. En cajas,
    /// como `n`: atender a otro cambia dos punteros, no dos notches enteros.
    #[allow(clippy::vec_box)]
    others: Vec<Box<Notch>>,
    /// La GPU de todos los notches. Después de ellos: se suelta cuando ya no
    /// queda nada suyo.
    gpu: Rc<GpuShared>,
    helper: HWND,
    pub st: AppState,
    screens: ScreensLook,
    /// Los ids de las pantallas vistas desde que arrancó (`displays::relink`).
    seen_displays: Vec<String>,
    /// Solo en pruebas: de las conectadas, las que cuentan.
    sim_displays: Option<Vec<String>>,
    /// La pantalla de los avisos de "Una fija", si está conectada: su id.
    alerts_display: Option<String>,
    /// Lo que mira los escritorios de Windows, mientras su página se ve.
    desktops: desktops_run::Watch,
    /// Último volumen anotado en el log.
    volume_logged: (f32, bool),
    /// El aviso que se ve con el notch cerrado, y hasta cuándo (`clock::mono`).
    peek: Option<PeekKind>,
    peek_until: f64,
    /// El aviso se sostiene porque el puntero quieto sigue encima (D78).
    peek_held: bool,
    /// Los recordatorios de los contadores: los que esperan al cierre del
    /// notch (D52) y cuándo salió el último de cada uno (D46).
    reminders: Reminders,
    /// Los avisos "Time's up" que esperan su turno (D75).
    task_alerts: TaskAlerts,
    sink: EventSink,
    /// Hilos de servicio (medios, volumen, letras); se sueltan en `shutdown`.
    services: Option<services::Services>,
    rx: Receiver<AppEvent>,
    exit_code: i32,
    /// Ajustes tal como se escribieron por última vez (para detectar cambios).
    saved_settings: Settings,
    /// False si el archivo existía pero no pudo leerse: no sobrescribirlo nunca.
    settings_writable: bool,
    store_writable: bool,
    /// Huella de lo último que se escribió en `data.json`: un guardado con
    /// los mismos bytes no toca el disco (O16).
    saved_store_hash: Option<u64>,
    /// Escribe `data.json` y `settings.json` en un hilo corto (O15).
    saver: Saver,
    /// Lo que no se guarda, por qué y si ya se ha dicho (D390).
    unsaved: Unsaved,
    /// Falta decir en el notch que "Iniciar con Windows" no se pudo cambiar
    /// (D450).
    autostart_refused: bool,
    /// Si la ventana auxiliar escucha `WM_CLIPBOARDUPDATE` (D142).
    clip_listening: bool,
    /// Ya se anotó que `data.json` es grande (O42).
    big_store_logged: bool,
    /// Cuándo vence el `TIMER_POMODORO` armado (reloj de pared), para no
    /// rearmarlo en cada frame (O32).
    pomodoro_due: Option<f64>,
    /// Lo mismo del `TIMER_CLOSED`, que es uno para todos los notches: el plazo
    /// más cercano.
    closed_due: Option<f64>,
    /// El notch que abrió un aviso o una regla, y que cierra `TIMER_AUTO_CLOSE`.
    auto_opened: HWND,
    /// Trabajo modal que pidió un comando del frame, o ventanas que destruir;
    /// sale con el mensaje que se atiende.
    pending_deferred: Vec<Deferred>,
    /// Tarjetas sacadas que se vigilan: si su archivo deja de estar en su
    /// ruta (el destino lo movió), salen del Shelf (D85). Solo en memoria.
    moved_watch: Vec<u64>,
    /// Cuándo terminó el último arrastre hacia fuera (`clock::mono`).
    drag_out_at: f64,
    tray: Option<Tray>,
    tray_retries: u32,
    taskbar_created_msg: u32,
    /// Primer arranque con este archivo de ajustes: la clave Run se pone como dicen.
    first_run: bool,
    /// Lo que espera a no interrumpir: el aviso de la bienvenida o el del
    /// aspecto nuevo (D182).
    offer: Option<PeekKind>,
    /// Las novedades que esperan a no interrumpir (D200).
    news_due: Option<news::Sheet>,
    /// La versión vista de antes, mientras se escribe la de ahora: las
    /// novedades se abren cuando esté en disco.
    news_mark: Option<String>,
    /// La versión que corre; solo una prueba (`sim`) pone otra.
    version: &'static str,
    /// El aspecto nuevo de una prueba; sin él, los valores de serie.
    sim_look: Option<Box<Settings>>,
    /// El perfil elegido en la bandeja y lo de antes, para volver (D182).
    profile_undo: Option<ProfileUndo>,
    /// La sesión está bloqueada (pantalla de bloqueo): el cristal se para (D116).
    locked: bool,
    /// Lo que mide la página "Recursos del sistema": uno para todos los notches.
    resources: resources_run::Watch,
    /// El HUD a la vista con el notch cerrado (D92).
    hud: Option<HudKind>,
    /// La ventana de ajustes, mientras está abierta (D106).
    settings_win: Option<crate::settings_window::SettingsWindow>,
    /// Los ajustes del cristal que se arrastran en Ajustes, sin guardar
    /// todavía: el notch se dibuja con ellos (D133).
    glass_preview: Option<GlassPrefs>,
    /// Lo que se pinta (D380): el estilo y la skin propios (D180) o, encima,
    /// el aspecto de Rusty Files si se sigue. Se rehace al cambiar los
    /// ajustes, ese aspecto o el énfasis de Windows, y nunca se guarda.
    painted: Painted,
    /// El énfasis de Windows, leído solo si la skin lo usa.
    windows_accent: Option<u32>,
    /// Los números de Mis skins dados mientras corre: uno eliminado no se
    /// vuelve a dar (D180).
    skin_ids: notchi_core::skin::SkinIds,
    /// Las reglas (D186).
    rules: rules_run::Rules,
    /// Vigila la pantalla completa y el primer plano (D93, D94); None si
    /// `hide_fullscreen` está apagado y ninguna regla lo pide, o no arrancó.
    fullscreen_watch: Option<services::fullscreen::FullscreenWatcher>,
    /// Una fase o la cuenta atrás terminó a pantalla completa: suena y se abre al
    /// salir (D93).
    pomodoro_pending: Option<Ended>,
    /// Cuántas veces se volvió a mirar la pantalla completa desde que se
    /// escondió el notch (D93).
    fullscreen_rechecks: u32,
    /// El cargador, para avisar solo cuando cambia (D89).
    charger: ChargerWatch,
    /// La batería del equipo, para su aviso (D179).
    pc_battery: PcBatteryWatch,
    /// Ya llegó la primera sesión de medios: la que sonaba al arrancar no
    /// cuenta como canción nueva (D179).
    media_seen: bool,
    /// De qué canción ya se avisó (D615).
    song_notice: notchi_core::song_notice::SongNotice,
    /// Internet, con su espera de 3 s (D89, D95).
    net: NetWatch,
    /// La última Wi-Fi conocida, para "Back online" (D95).
    last_wifi: Option<String>,
    /// El último brillo conocido (el primero se guarda sin HUD, D97).
    brightness: Option<u8>,
    /// Bloq Mayús y la distribución de teclado conocidos (D98).
    caps: Option<bool>,
    lang: Option<(String, String)>,
    /// Cuándo cambió el cargador por última vez (la calma del brillo, D89).
    charger_changed_at: Option<f64>,
    /// Cuándo volvió el PC de suspensión por última vez (D89).
    resumed_at: Option<f64>,
    /// `STABAR_SIMULATE=1` al arrancar: se aceptan eventos de prueba (D90).
    simulate: bool,
    /// Segundos sin entrada para el reposo y de reposo para dormirse (90 y
    /// 60; con `simulate`, `STABAR_REST_S` y `STABAR_SLEEP_S`; D101).
    rest_after: f64,
    /// `STABAR_REST_S` manda sobre el ajuste de la mascota (solo pruebas).
    rest_env: bool,
    sleep_after: f64,
    /// Ya se anotó `rest: asleep` en este reposo.
    asleep_logged: bool,
    /// "Efectos de animación" de Windows, para "Reducir el movimiento: Como
    /// Windows" (D181); se lee al arrancar y con `WM_SETTINGCHANGE`.
    win_animations: bool,
}

impl App {
    #[allow(clippy::too_many_arguments)]
    fn new(
        hwnd: HWND,
        helper: HWND,
        sink: EventSink,
        rx: Receiver<AppEvent>,
        settings: Settings,
        store: Store,
        settings_writable: bool,
        store_writable: bool,
        first_run: bool,
    ) -> Result<Self> {
        let (display, seen_displays) = notches::first_display(&settings);
        let rest_after = settings.mascot_after_s as f64;
        let mut st = AppState::new(settings, store);
        if st.settings.keep_clipboard {
            st.clips = load_clips(st.settings.limits);
        }
        st.now = clock::mono();
        st.local = clock::local_now();
        let saved_settings = st.settings.clone();
        let taskbar_created_msg = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        let gpu = GpuShared::new(helper)?;
        let saver = Saver::new(sink.clone());
        let painted = rusty_look::paint(&st.settings, None, None, None);
        let n = Notch::new(hwnd, &gpu, (display.0, &display.1), &st, painted.scale)?;
        services::fullscreen::watch(vec![n.monitor.handle]);
        Ok(Self {
            n,
            others: Vec::new(),
            gpu,
            helper,
            st,
            screens: ScreensLook::default(),
            seen_displays,
            sim_displays: None,
            alerts_display: None,
            desktops: Default::default(),
            volume_logged: (-1.0, false),
            peek: None,
            peek_until: 0.0,
            peek_held: false,
            reminders: Reminders::default(),
            task_alerts: TaskAlerts::default(),
            resources: resources_run::Watch::new(sink.clone()),
            sink,
            services: None,
            rx,
            exit_code: 0,
            saved_settings,
            settings_writable,
            store_writable,
            saved_store_hash: None,
            saver,
            unsaved: Unsaved::default(),
            autostart_refused: false,
            clip_listening: false,
            big_store_logged: false,
            pomodoro_due: None,
            closed_due: None,
            auto_opened: hwnd,
            pending_deferred: Vec::new(),
            moved_watch: Vec::new(),
            drag_out_at: 0.0,
            tray: None,
            tray_retries: 0,
            taskbar_created_msg,
            first_run,
            offer: None,
            news_due: None,
            news_mark: None,
            version: news::VERSION,
            sim_look: None,
            profile_undo: None,
            locked: false,
            hud: None,
            settings_win: None,
            glass_preview: None,
            painted,
            windows_accent: None,
            skin_ids: notchi_core::skin::SkinIds::default(),
            rules: rules_run::Rules::default(),
            fullscreen_watch: None,
            pomodoro_pending: None,
            fullscreen_rechecks: 0,
            charger: ChargerWatch::default(),
            pc_battery: PcBatteryWatch::default(),
            media_seen: false,
            song_notice: Default::default(),
            net: NetWatch::default(),
            last_wifi: None,
            brightness: None,
            caps: None,
            lang: None,
            charger_changed_at: None,
            resumed_at: None,
            simulate: std::env::var("STABAR_SIMULATE").is_ok_and(|v| v == "1"),
            rest_after,
            rest_env: false,
            sleep_after: SLEEP_AFTER_S,
            asleep_logged: false,
            win_animations: true,
        })
    }

    fn start(&mut self, takeover: bool) {
        self.win_animations = windows_animations();
        self.dress_notch();
        self.refresh_look();
        self.st.power = services::power::query();
        // El primer valor se guarda sin avisar (D89).
        self.charger.update(self.st.power.has_battery, self.st.power.ac_online);
        services::power::register(self.helper);
        if self.simulate {
            pinfo!("sim: test events accepted (STABAR_SIMULATE)");
            let secs = |var: &str| std::env::var(var).ok().and_then(|v| v.parse::<f64>().ok()).filter(|s| *s > 0.0);
            self.rest_env = secs("STABAR_REST_S").is_some();
            self.rest_after = secs("STABAR_REST_S").unwrap_or(self.st.settings.mascot_after_s as f64);
            self.sleep_after = secs("STABAR_SLEEP_S").unwrap_or(SLEEP_AFTER_S);
        }
        self.load_rules();
        self.sync_fullscreen_watch();
        // Los servicios, cuando el primer frame ya salió (O41): crearlos
        // (COM, WinRT, sus hilos) no compite con él.
        self.arm(TIMER_SERVICES, SERVICES_DELAY_MS);
        // Los demás notches, también después: lo pide si faltan.
        if self.st.settings.displays != Default::default() {
            self.refresh_displays();
        }
        self.try_add_tray();
        // `notchi.exe --settings` sin otra instancia: arranca y abre Ajustes
        // (con otra, la orden va a esa; D141).
        self.sync_clip_listener();
        let args: Vec<String> = crate::command::lossy(std::env::args_os().skip(1));
        if args.iter().any(|a| a == "--settings" || a.starts_with("--settings=")) {
            let at = notchi_core::addon::settings_request(&args).and_then(notchi_core::settings_schema::Section::from_key);
            self.open_settings_at(at);
        }
        self.plan_news();
        self.start_welcome(&args, takeover);
        // La primera vez, la clave Run queda como dicen los ajustes (activada
        // por defecto); después solo se lee, por si la cambiaron fuera.
        // Una instancia de prueba no la toca nunca (`autostart`, D182).
        let addon = crate::addon::layout().is_addon();
        let wanted = notchi_core::addon::autostart_at_start(self.first_run, addon, self.st.settings.autostart);
        autostart::report(self.sink.clone(), wanted);
        self.schedule_minute_timer();
        // Lo que contaba al cerrarse (D189); lo que acabó hace rato, sin avisar.
        if self.st.settings.pages.pomodoro {
            let launch = launch_starts_pomodoro(&self.st.settings);
            self.st.timer = Timer::load(&self.st.store.timer, &mut self.st.pomodoro, clock::wall(), launch);
            self.tick_timers(true);
        }
        // "Empezar al iniciar Notchi" (D126): Notchi arranca con Windows, y
        // entonces se entiende que el usuario se acaba de sentar (`load` ya
        // olvidó una fase de antes; una reciente sigue).
        if launch_starts_pomodoro(&self.st.settings) && !self.st.pomodoro.is_running() {
            let before = rules_run::phase_now(&self.st.pomodoro);
            self.st.pomodoro.start(clock::wall());
            pinfo!("pomodoro: started at launch");
            self.rule_pomodoro(before);
        }
        self.keep_timers();
        // Primero las tareas: si vencen a la vez, el agua espera (D75).
        self.check_tasks();
        self.reminders.started(&self.st.settings.counters, clock::local_now());
        self.check_counters();
        self.schedule_rest();
        self.request_frame();
    }

    /// La ventana que lleva el temporizador `id`.
    fn timer_window(&self, id: usize) -> HWND {
        match timer_owner(id) {
            Owner::Helper => self.helper,
            Owner::Notch => self.n.hwnd,
        }
    }

    /// Arma `id` en su ventana, o cambia su plazo si ya estaba. Con `disarm`,
    /// el único sitio que toca un temporizador: matarlo en otra ventana no da
    /// error y sigue despertando.
    fn arm(&self, id: usize, ms: u32) {
        unsafe {
            SetTimer(self.timer_window(id), id, ms, None);
        }
    }

    fn disarm(&self, id: usize) {
        unsafe {
            let _ = KillTimer(self.timer_window(id), id);
        }
    }

    /// Añade el icono de bandeja; Explorer puede estar ocupado al iniciar
    /// sesión, así que reintenta unas cuantas veces.
    fn try_add_tray(&mut self) {
        if self.tray.is_some() {
            return;
        }
        match Tray::add(self.helper) {
            Ok(t) => {
                self.tray = Some(t);
                self.tray_retries = 0;
            }
            Err(e) => {
                self.tray_retries += 1;
                if self.tray_retries <= 15 {
                    pwarn!("tray icon failed ({e}); retry {} in 2 s", self.tray_retries);
                    self.arm(TIMER_TRAY, 2000);
                } else {
                    pwarn!("tray icon failed ({e}); giving up");
                }
            }
        }
    }

    fn on_menu(&mut self, cmd: tray::MenuCmd) {
        match cmd {
            tray::MenuCmd::Autostart(on) => {
                self.st.settings.autostart = on;
                self.st.cmd(Command::SetAutostart(on));
                self.st.cmd(Command::SaveSettings);
            }
            tray::MenuCmd::Mascot(on) => {
                pinfo!("tray: mascot {}", if on { "on" } else { "off" });
                self.st.settings.mascot = on;
                self.st.cmd(Command::SaveSettings);
                self.check_rest();
                self.request_frames();
            }
            tray::MenuCmd::Minimal(on) => self.set_minimal(on, "tray"),
            tray::MenuCmd::PauseAlerts(on) => self.set_paused(on, "tray"),
            tray::MenuCmd::Profile(p) => self.set_profile(Some(p)),
            tray::MenuCmd::UndoProfile => self.set_profile(None),
            tray::MenuCmd::Settings => self.serving(self.target(), &mut |app| app.open_settings()),
            tray::MenuCmd::Exit => self.st.cmd(Command::Quit),
        }
        self.refresh_settings_window();
    }

    /// Pone un perfil desde la bandeja; `None` vuelve a lo de antes del último
    /// (D182) o, si no lo hay, a lo de antes de las reglas (D186).
    #[inline(never)]
    fn set_profile(&mut self, profile: Option<Profile>) {
        let before = self.st.settings.clone();
        let mut new = before.clone();
        match profile {
            Some(p) => {
                pinfo!("tray: profile {p:?}");
                // El aspecto lo elige ahora el usuario: no hay otro al que volver.
                self.st.store.look_before = Default::default();
                self.st.cmd(Command::SaveStore);
                new = p.apply(&before);
                let keys = notchi_core::settings_edit::changed_keys(&before, &new);
                remember_profile(&mut self.profile_undo, p, before, keys);
            }
            None => {
                if !self.can_undo_tray_profile() {
                    self.look_back();
                    return;
                }
                if let Some((_, old, keys)) = self.profile_undo.take() {
                    notchi_core::settings_edit::undo(&mut new, &old, &keys);
                }
            }
        }
        self.apply_settings(new);
    }

    /// Si se puede volver a lo de antes del perfil elegido en la bandeja: sigue
    /// puesto (si no, se pisaría lo cambiado después; D182).
    fn can_undo_tray_profile(&self) -> bool {
        self.profile_undo.as_ref().is_some_and(|(p, ..)| p.in_use(&self.st.settings))
    }

    fn can_undo_profile(&self) -> bool {
        self.can_undo_tray_profile() || look_back(&self.st.store.look_before, &self.st.settings).is_some()
    }

    /// Una regla o una orden cambia el aspecto: el del usuario queda anotado
    /// en `data.json`, para poder volver a él aunque Notchi se cierre (D186).
    #[inline(never)]
    fn set_look(&mut self, new: Settings) {
        let new = new.sanitized();
        keep_look(&mut self.st.store.look_before, &self.st.settings, &new);
        self.st.cmd(Command::SaveStore);
        self.apply_settings(new);
    }

    /// Vuelve al aspecto de antes de las reglas; `false` si ya es el que hay.
    #[inline(never)]
    fn look_back(&mut self) -> bool {
        let Some(new) = look_back(&self.st.store.look_before, &self.st.settings) else {
            return false;
        };
        self.st.store.look_before = Default::default();
        self.st.cmd(Command::SaveStore);
        self.apply_settings(new);
        true
    }

    /// La bienvenida o el aviso del aspecto nuevo al arrancar (D182): la
    /// ventana solo si es la primera vez, lo abrió el usuario y no
    /// interrumpe; si no, un aviso que sale cuando se pueda.
    fn start_welcome(&mut self, args: &[String], takeover: bool) {
        let by_user = welcome::by_user(args, takeover);
        match welcome::opening(self.first_run, by_user, services::fullscreen::windows_quiet()) {
            welcome::Opening::Window => self.open_welcome(false),
            welcome::Opening::Notice => self.offer = Some(PeekKind::Welcome),
            welcome::Opening::Nothing => {
                if welcome::look_due(&self.st.settings, welcome::LOOK_VERSION, &Settings::default()) {
                    self.offer = Some(PeekKind::NewLook);
                }
            }
        }
        // Antes que los recordatorios que ya hayan vencido.
        if self.notice_waits() {
            self.show_next_alert();
        }
    }

    /// Abre la bienvenida, que ya cuenta como vista. `focus`: la pidió el
    /// usuario; la que se abre sola no toma el foco (D182).
    fn open_welcome(&mut self, focus: bool) {
        pinfo!("welcome: open{}", if focus { "" } else { " by itself, without focus" });
        self.offer = None;
        self.open_guide(crate::settings_window::Guide::Welcome(welcome::Step::Hello), focus);
        self.st.settings.welcome_done = true;
        self.save_settings();
    }

    /// Qué toca con las novedades (D200): comparar dos versiones y, si no hay
    /// nada que enseñar, apuntar la de ahora. La ventana sale con `try_news`.
    fn plan_news(&mut self) {
        let s = &self.st.settings;
        let at = news::at_start(news::RELEASES, &s.news_seen, self.version, s.news_on_update, self.settings_writable);
        self.news_due = None;
        self.news_mark = None;
        match at {
            news::AtStart::Nothing => {}
            news::AtStart::Record => self.news_seen(),
            news::AtStart::Open(sheet) => self.news_due = Some(sheet),
        }
    }

    /// Las novedades de esta versión ya no esperan: quedan por vistas.
    fn news_seen(&mut self) {
        self.news_due = None;
        self.news_mark = None;
        self.st.settings.news_seen = self.version.into();
        self.save_settings();
    }

    /// La versión que se apuntó sin llegar a abrir las novedades vuelve a la
    /// de antes: salen en el próximo arranque.
    fn unmark_news(&mut self) {
        if let Some(before) = self.news_mark.take() {
            self.st.settings.news_seen = before;
        }
    }

    /// Abre las novedades que esperaban, sin tomar el foco, si ahora no
    /// interrumpen (D200); si no, sigue esperando. Nadie las pidió: salen en la
    /// pantalla donde está el usuario, y esperan si algo la tapa, no si tapa
    /// otra (D353). Se prueba con los servicios ya en marcha, al salir de la
    /// pantalla completa y con el tic del minuto, que ya existía: ningún
    /// temporizador es suyo.
    fn try_news(&mut self) {
        if self.news_due.is_some() {
            self.serving(self.target(), &mut |app| app.try_news_here());
        }
    }

    fn try_news_here(&mut self) {
        // Se apagó mientras esperaban.
        if !self.st.settings.news_on_update {
            return self.news_seen();
        }
        let around = news::Around {
            settings_open: self.settings_win.is_some(),
            locked: self.locked,
            fullscreen: self.n.fullscreen || services::fullscreen::covers_now(self.n.monitor.handle),
            windows_quiet: services::fullscreen::windows_quiet(),
            quiet: self.quiet_now(true),
        };
        if !around.free() {
            return;
        }
        // Antes de abrirla: lo que no queda escrito saldría en cada arranque.
        // Se escribe en otro hilo y son milisegundos: se mira en el tic de
        // guardar los ajustes y, si el disco va lento, en los de siempre.
        if self.news_mark.is_none() {
            let now = self.version.to_string();
            self.news_mark = Some(std::mem::replace(&mut self.st.settings.news_seen, now));
            self.save_settings_now();
            self.save_settings();
            return;
        }
        match self.saver.written(&paths::settings_path()) {
            Written::Writing => {}
            Written::Failed => {
                pwarn!("news: not opened (settings.json can't be written)");
                self.news_due = None;
                self.unmark_news();
            }
            Written::Yes => {
                self.news_mark = None;
                if let Some(sheet) = self.news_due.take() {
                    self.open_news(sheet, false);
                }
            }
        }
    }

    /// Abre la ventana con las novedades. La que sale sola no toma el foco;
    /// desde Acerca de no pasa por aquí: la ventana ya está abierta.
    fn open_news(&mut self, sheet: news::Sheet, focus: bool) {
        pinfo!("news: open{}", if focus { "" } else { " by itself, without focus" });
        // A quien viene de antes de la bienvenida, al cerrarlas (D320).
        let welcome = sheet.leads_to_welcome(&self.st.settings);
        self.open_guide(crate::settings_window::Guide::news(&sheet), focus);
        if let Some(w) = self.settings_win.as_mut() {
            w.set_welcome_after(welcome);
        }
    }

    fn open_guide(&mut self, guide: crate::settings_window::Guide, focus: bool) {
        self.open_settings_with(focus);
        if let Some(w) = self.settings_win.as_mut() {
            w.show_guide(guide);
        }
    }

    /// Enciende o apaga el modo minimalista (desde la bandeja o con el clic
    /// derecho, `from`). Al encenderlo con el notch abierto, se cierra para
    /// que se vea la raya.
    fn set_minimal(&mut self, on: bool, from: &str) {
        pinfo!("{from}: minimal {}", if on { "on" } else { "off" });
        self.st.settings.minimal = on;
        self.st.cmd(Command::SaveSettings);
        if on {
            self.close_open();
        }
        self.check_rest();
        self.request_frames();
        self.refresh_settings_window();
    }

    /// Pausa los avisos o quita la pausa (D179): desde la bandeja, un gesto
    /// o una regla. Al quitarla salen los recordatorios que esperaban.
    fn set_paused(&mut self, on: bool, from: &str) {
        pinfo!("{from}: notifications {}", if on { "paused" } else { "resumed" });
        self.st.settings.alerts.paused = on;
        self.st.cmd(Command::SaveSettings);
        if !on {
            self.show_next_alert();
        }
        self.request_frames();
        self.refresh_settings_window();
    }

    /// Hace una acción (D177): la de un gesto, una regla o una orden desde
    /// fuera (`source`; D186). `from` va al log. Dice si se pudo.
    fn run_action(&mut self, a: Action, source: Source, from: &str) -> bool {
        if !a.allowed_from(source) {
            pwarn!("{from}: {a} refused");
            return false;
        }
        let now = Now {
            hidden: self.n.hidden(),
            media: self.st.media.is_some(),
            volume: self.st.volume.known,
        };
        // Un gesto solo llega con el notch a la vista, y no espera respuesta.
        if source != Source::Gesture && !a.possible(now) {
            pinfo!("{from}: {a} not possible now");
            return false;
        }
        if !a.needs_audio() && a != Action::Nothing {
            pinfo!("{from}: {a}");
        }
        match a {
            Action::Nothing => {}
            Action::Toggle if self.n.expanded => self.collapse(),
            Action::Toggle => self.open_by_user(),
            Action::Minimal => self.set_minimal(!self.st.settings.minimal, from),
            Action::NextDisplay => return self.next_display(),
            Action::LookBack => return self.look_back(),
            Action::PlayPause => self.st.cmd(Command::Media(MediaCmd::PlayPause)),
            Action::NextTrack => self.st.cmd(Command::Media(MediaCmd::Next)),
            Action::PrevTrack => self.st.cmd(Command::Media(MediaCmd::Prev)),
            Action::VolumeUp | Action::VolumeDown => {
                let v = self.st.volume;
                if !v.known {
                    return false;
                }
                let step = if a == Action::VolumeUp {
                    WHEEL_VOLUME_STEP
                } else {
                    -WHEEL_VOLUME_STEP
                };
                self.st.cmd(Command::SetVolume((v.level + step).clamp(0.0, 1.0)));
            }
            Action::NextPage | Action::PrevPage => {
                let (s, v) = (&self.st.settings, &self.n.view);
                let p = if a == Action::NextPage {
                    v.page.next_on(s, v.without)
                } else {
                    v.page.prev_on(s, v.without)
                };
                self.set_page(p);
                self.expand();
            }
            Action::Pomodoro => self.st.cmd(Command::Pomodoro(PomodoroCmd::Toggle)),
            Action::Drink => self.st.cmd(Command::Count(WATER, self.st.settings.water.sip_ml)),
            // Ya, y no con el frame que recoja la orden: puede ser el de otro.
            Action::NewTask => self.open_planner(None),
            Action::Settings => self.open_settings(),
            Action::PauseAlerts => self.set_paused(!self.st.settings.alerts.paused, from),
            Action::Page(i) => {
                if self.st.settings.pages.flags().get(i as usize) != Some(&true) {
                    return false;
                }
                let on = self.notch_for_page(i as usize);
                self.serving(on, &mut |app| {
                    app.go_to(i as usize);
                    app.expand();
                });
            }
        }
        self.request_frame();
        true
    }

    /// Abre el notch porque lo pide el usuario (el puntero, un clic, la
    /// bandeja, "Abrir o cerrar"): con la página de "Página al abrir" (D177).
    fn open_by_user(&mut self) {
        let s = &self.st.settings;
        if !self.n.expanded && s.open_close.page != OpenPage::Last {
            let now = if s.open_close.page == OpenPage::Smart {
                Happening {
                    playing: self.st.media.as_ref().is_some_and(|m| m.is_playing()),
                    pomodoro: self.st.timer.counting(&self.st.pomodoro, 0.0).is_some(),
                    overdue: self.st.store.todo.has_overdue(&clock::local_now()),
                }
            } else {
                Happening::default()
            };
            if let Some(i) = page_on_open(s.open_close.page, now, &s.pages) {
                self.go_to(i);
            }
        }
        self.expand();
    }

    /// Lleva a una de las páginas de siempre, si sale en este notch; la del
    /// agua, con el Agua a la vista (D194).
    fn go_to(&mut self, i: usize) {
        let here = |p: &&PageKind| Some(**p) != self.n.view.without;
        if let Some(p) = PageKind::ALL.get(i).filter(here) {
            if *p == PageKind::Water {
                self.n.view.counter = WATER;
            }
            self.set_page(*p);
        }
    }

    /// Lleva el notch a la pantalla siguiente (D135); con una sola, o con un
    /// notch en varias, nada. `false` si no se movió.
    fn next_display(&mut self) -> bool {
        match self.st.settings.displays.next(&self.displays().on) {
            Some(d) => {
                pinfo!("click: next monitor");
                let mut s = self.st.settings.clone();
                s.displays = d;
                self.apply_settings(s);
                true
            }
            None => {
                pinfo!("click: next monitor, but only one");
                false
            }
        }
    }

    /// La rueda sobre el notch cerrado: una acción por muesca entera, con la
    /// misma acumulación que la de las páginas (D177).
    fn closed_wheel(&mut self, delta: f32) {
        let now = clock::mono();
        if now - self.n.wheel_t > 0.25 || delta.signum() != self.n.wheel_acc.signum() {
            self.n.wheel_acc = 0.0;
        }
        self.n.wheel_t = now;
        self.n.wheel_acc += delta;
        if self.n.wheel_acc.abs() >= 1.0 {
            let a = self.st.settings.actions.wheel.action(self.n.wheel_acc > 0.0);
            self.n.wheel_acc = 0.0;
            self.run_action(a, Source::Gesture, "wheel");
        }
    }

    fn shutdown(&mut self) -> i32 {
        self.for_each_notch(&mut |app| {
            dragdrop::revoke(app.n.hwnd);
            app.n.glass.stop(&mut app.n.gfx);
        });
        // Antes de destruir la auxiliar: quita su registro AppBar y los ganchos.
        if let Some(w) = self.fullscreen_watch.take() {
            w.stop();
        }
        self.desktops = Default::default();
        // Primero lo que no se puede perder (O27); parar los servicios espera.
        self.save_now();
        self.unmark_news();
        self.save_settings_now();
        self.save_clips();
        self.saver.flush(SAVE_FLUSH);
        if self.clip_listening {
            services::clipboard::listen(self.helper, false);
        }
        self.services = None;
        self.resources.stop();
        if let Some(t) = self.tray.take() {
            t.remove();
        }
        unsafe {
            for n in self.notches() {
                let _ = DestroyWindow(n.hwnd);
            }
            let _ = DestroyWindow(self.helper);
        }
        self.exit_code
    }

    /// Salir del bucle de mensajes. Nunca llamar a DestroyWindow con la app
    /// prestada: WM_DESTROY reentraría y se perdería.
    fn quit(&mut self, code: i32) {
        self.exit_code = code;
        self.notches().for_each(|n| n.clock.set_active(false));
        unsafe { PostQuitMessage(code) };
    }

    /// Un frame de este notch en el próximo refresco; el ritmo ambiental vuelve
    /// al acabarlo. Lo que enseñan todos lo pide `request_frames`.
    fn request_frame(&self) {
        self.n.clock.request();
    }

    /// El frame de `hwnd` llegó con la app prestada: se pide otro. El de una
    /// ventana que ya no está se olvida.
    fn frame_lost(&mut self, hwnd: HWND) {
        self.serving(hwnd, &mut |app| {
            app.n.clock.frame_handled();
            app.request_frame();
        });
    }

    /// Cambia el renderer a `dpi` y dimensiona la ventana para esa escala.
    fn set_dpi(&mut self, dpi: u32) {
        // "Tamaño del notch" multiplica la escala del monitor. El del texto de
        // Rusty Files solo agranda las ventanas (D523).
        self.n.gfx.set_dpi(dpi as f32 * self.painted.scale);
        self.fit_art();
        self.layout_surface();
    }

    /// Dimensiona y coloca la ventana para el notch más grande que puede
    /// mostrar: el modo Letras, o el planificador mientras está abierto o
    /// encogiendo (`big_surface`, D62), más el rebote del muelle. El notch se
    /// dibuja centrado en ella y siempre en el mismo sitio de la pantalla. Se
    /// llama al principio de cada frame: si el tamaño no cambia, no hace nada.
    fn layout_surface(&mut self) {
        let (on, user_scale) = (self.n.monitor.screen(), self.painted.scale);
        let (avail_w, avail_h) = on.room(user_scale);
        self.n.view.planner_size = planner_size(avail_w, avail_h);
        let (bw, bh) = if self.n.big_surface {
            let (pw, ph) = self.n.view.planner_size;
            (pages::LYRICS_W.max(pw), pages::PAGE_H.max(ph))
        } else {
            (pages::LYRICS_W, pages::PAGE_H)
        };
        let r = displays::place(&on, surface_dip(&self.n.island, bw, bh), user_scale);
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let surface = Surface { x: r.left, y: r.top, w, h };
        if surface != self.n.surface {
            self.n.surface = surface;
            self.n.cx = w as f32 / 2.0 / self.n.gfx.scale();
            self.n.prev_canvas_px = None;
            self.n.mask = None;
            if let Err(e) = self.n.gfx.set_surface(w, h) {
                pwarn!("window surface {w}x{h} failed: {e}");
            }
        }
    }

    /// Escribe los ajustes solo si cambiaron y el archivo se puede sobrescribir.
    /// Guarda `settings.json` dentro de medio segundo, una vez por ráfaga de
    /// cambios (un contador mantenido, el interruptor que empieza una
    /// animación): nunca dentro del frame (O10, A18). Al salir y al cerrar
    /// sesión se guarda al momento con `save_settings_now`.
    fn save_settings(&mut self) {
        self.arm(TIMER_SAVE_SETTINGS, 500);
    }

    fn save_settings_now(&mut self) {
        self.disarm(TIMER_SAVE_SETTINGS);
        let path = paths::settings_path();
        if self.st.settings == self.saved_settings && !self.saver.failed(&path) {
            return;
        }
        if !self.settings_writable {
            pwarn!("settings.json couldn't be read at start; not overwriting it");
            return;
        }
        // Con sangría: es el que se toca a mano. Lo escribe `saver` (O15).
        match notchi_core::settings_edit::to_pretty(&self.st.settings) {
            Ok(bytes) => {
                self.saver.save(path, bytes);
                self.saved_settings = self.st.settings.clone();
            }
            Err(e) => pwarn!("saving settings failed: {e}"),
        }
    }

    /// Algo de `store` cambió: las vistas de las tareas se rehacen (O25) y
    /// se guarda dentro de medio segundo.
    fn store_changed(&mut self) {
        self.st.store_rev += 1;
        self.arm(TIMER_SAVE, 500);
    }

    fn save_now(&mut self) {
        if !self.store_writable {
            pwarn!("data.json is read-only this session (unreadable or from a newer version); not overwriting it");
            return;
        }
        // Compacto (O17) y solo si cambió algo desde el último guardado (O16).
        let bytes = match serde_json::to_vec(&self.st.store) {
            Ok(b) => b,
            Err(e) => {
                pwarn!("saving data failed: {e}");
                return;
            }
        };
        let hash = fnv64(&bytes);
        let path = paths::store_path();
        if self.saved_store_hash == Some(hash) && !self.saver.failed(&path) {
            return;
        }
        if bytes.len() > BIG_STORE && !self.big_store_logged {
            // Cuando pase de aquí, compensa sacar el historial a su archivo (O42, A11).
            self.big_store_logged = true;
            pinfo!(
                "data.json is {} KB; the task history could move to its own file",
                bytes.len() / 1024
            );
        }
        // El disco, en el hilo de `saver` (O15).
        self.saver.save(path, bytes);
        self.saved_store_hash = Some(hash);
    }

    /// Un archivo dejó de poder guardarse, o se guarda otra vez (D390): el
    /// aviso sale una vez por causa y se va si ya no es verdad; Configuración
    /// lo dice mientras dure.
    fn check_saves(&mut self) {
        let files = [
            (unsaved::File::Settings, paths::settings_path(), self.settings_writable),
            (unsaved::File::Data, paths::store_path(), self.store_writable),
        ];
        for (file, path, writable) in files {
            // El que no se escribe en toda la sesión ya tiene su causa.
            let cause = self.saver.problem(&path);
            if writable && self.unsaved.set(file, cause) {
                pinfo!("unsaved: {file:?}: {}", cause.map_or("saved again", |c| c.name()));
            }
        }
        if matches!(self.peek, Some(PeekKind::Unsaved(c)) if !self.unsaved.has(c)) {
            self.end_peek();
        }
        self.show_next_alert();
        self.refresh_settings_window();
    }

    /// Cómo acabó una orden de "Iniciar con Windows". Si no la dejaron, se dice
    /// en la línea de abajo de Configuración y, si el usuario no la tiene
    /// delante (la bandeja, la pregunta del notch), en el notch (D450).
    fn autostart_done(&mut self, refused: bool) {
        self.autostart_refused = false;
        if self.peek == Some(PeekKind::AutostartRefused) {
            self.end_peek();
        }
        let line = activities::autostart_refused_line();
        if !refused {
            if let Some(w) = self.settings_win.as_mut() {
                w.drop_notice(&line);
            }
            return;
        }
        let seen = self.settings_win.as_mut().is_some_and(|w| {
            w.set_notice(line, None);
            w.in_front()
        });
        if !seen {
            self.autostart_refused = true;
            self.show_next_alert();
        }
    }

    /// Lo que no se pudo guardar se intenta otra vez, porque el usuario abre
    /// Configuración: ningún temporizador lo hace (D390).
    fn retry_saves(&mut self) {
        if self.saver.failed(&paths::store_path()) {
            self.save_now();
        }
        if self.saver.failed(&paths::settings_path()) {
            self.save_settings_now();
        }
    }

    fn release_mouse(&mut self) {
        self.n.input.down = false;
        self.n.input.pressed_id = None;
        unsafe {
            let _ = ReleaseCapture();
        }
    }

    // ------------------------------------------------------------ mensajes

    fn handle_island(&mut self, msg: u32, wp: WPARAM, lp: LPARAM, deferred: &mut Vec<Deferred>) -> Option<LRESULT> {
        match msg {
            WM_APP_FRAME => {
                // Limpiar `pending` después del frame, para que un frame lento
                // no deje la cola siempre ocupada (eso mataría WM_TIMER).
                let tick = self.n.clock.tick();
                self.frame(Some(tick));
                self.n.clock.frame_handled();
                // Lo modal que pidió un comando del frame (sacar del Shelf).
                deferred.append(&mut self.pending_deferred);
                Some(LRESULT(0))
            }
            WM_TIMER => {
                self.on_timer(wp.0);
                Some(LRESULT(0))
            }
            WM_MOUSEMOVE => {
                let p = self.mouse_dip(lp);
                if self.over_stale_mask(p) {
                    // El puntero está sobre una parte de la máscara que el
                    // contorno ya dejó: no está sobre el notch.
                    if self.n.hovering {
                        self.pointer_left();
                    }
                    return Some(LRESULT(0));
                }
                self.n.input.mouse.set(Some(p));
                if !self.n.hovering && !is_real_move(p, self.n.peek_end_at) {
                    // El reenvío de Windows tras terminar un aviso, sin que el
                    // puntero se mueva: no cuenta como entrar (D78).
                    self.n.input.mouse.set(None);
                    return Some(LRESULT(0));
                }
                self.n.peek_end_at = None;
                if !self.n.hovering
                    && !counts_as_entering(
                        self.n.expanded,
                        self.peek_here().is_some(),
                        clock::mono() - self.n.left_at,
                        self.target_hover_rect().contains(p),
                    )
                {
                    // Sobre lo que queda de un aviso que se encoge (D78).
                    self.n.input.mouse.set(None);
                    return Some(LRESULT(0));
                }
                let entered = !self.n.hovering;
                if entered {
                    self.n.hovering = true;
                    self.track_leave();
                    let now = clock::mono();
                    if !self.n.expanded && self.peek_here().is_some() {
                        // Sobre el aviso: no abre la página y no caduca mientras se lee.
                        self.peek_held = false;
                        self.disarm(TIMER_PEEK);
                    } else if !self.n.expanded && now - self.n.left_at < REOPEN_S && self.may_open(displays::By::Pointer) {
                        // De vuelta al notch mientras aún se cierra.
                        self.expand();
                    } else {
                        self.n.hover.pointer_inside(now);
                        self.sync_hover_timer();
                    }
                }
                // Un ratón manda hasta mil movimientos por segundo, y casi
                // ninguno cambia nada de lo que se ve.
                if entered || self.move_shows(p) {
                    self.request_frame();
                } else {
                    self.n.skipped = true;
                }
                Some(LRESULT(0))
            }
            WM_MOUSELEAVE => {
                self.pointer_left();
                Some(LRESULT(0))
            }
            WM_LBUTTONDBLCLK if self.n.click_wait => {
                // El segundo clic sobre el notch cerrado: su acción, sin abrir.
                self.n.click_wait = false;
                self.disarm(TIMER_CLICK);
                self.run_action(self.st.settings.actions.double_click, Source::Gesture, "double click");
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let p = self.mouse_dip(lp);
                self.n.dbl_press = msg == WM_LBUTTONDBLCLK;
                self.n.input.mouse.set(Some(p));
                self.n.input.down = true;
                self.n.input.just_pressed = true;
                self.n.input.press_pos = Some(p);
                (self.n.input.ctrl, self.n.input.shift) = press_mods(wp.0);
                let hit = self.hit_at(p);
                self.n.input.pressed_id = hit.map(|h| h.id);
                unsafe { SetCapture(self.n.hwnd) };
                let peek = self.peek_here().cloned();
                if !self.n.expanded && peek.is_some() && self.n.input.pressed_id.is_some() {
                    // Un botón del aviso (Drink): lo atiende la interfaz al soltar.
                } else if !self.n.expanded && !self.n.dbl_press {
                    // Un clic sobre el notch cerrado lo abre sin esperar al
                    // retardo; sobre un aviso, en su página (Agua, To-do). La
                    // segunda pulsación de un doble clic no: si tocaba abrirlo,
                    // ya lo abrió la primera; si no, la primera fue un botón
                    // del aviso, como Drink (D78).
                    if let Some(page) = peek.as_ref().and_then(|k| peek_page(k, &self.st.settings)) {
                        if let Some(PeekKind::Counter(id)) = peek {
                            self.n.view.counter = id;
                        }
                        self.set_page(page);
                        self.n.hover.pointer_inside(clock::mono());
                        self.expand();
                    } else if peek.is_none() && self.st.settings.actions.double_click != Action::Nothing {
                        // Con un doble clic elegido, el clic espera a saber si
                        // llega el segundo; el puntero no lo abre mientras (D177).
                        self.n.hover.force_close();
                        self.n.click_wait = true;
                        self.arm(TIMER_CLICK, unsafe { GetDoubleClickTime() });
                    } else {
                        self.n.hover.pointer_inside(clock::mono());
                        self.open_by_user();
                    }
                } else if self.n.expanded
                    && hit.is_none()
                    && self.st.settings.open_close.close == HoverClose::Never
                    && self.free_to_collapse_by_click()
                {
                    // Con "Nunca" de cierre, un clic sin botón lo cierra (D177).
                    self.collapse();
                } else if press_releases_focus(self.n.text_focus, hit.map(|h| h.cursor)) {
                    // Fuera de un campo: el campo pierde el cursor ya, y el
                    // teclado vuelve a la otra ventana al terminar el clic; si
                    // el clic abre el planificador, se queda (D79). Sobre otro
                    // campo, el foco pasa a él sin devolver el teclado a nadie.
                    self.n.input.focused = None;
                    self.n.input.edit = None;
                    self.n.blur_on_release = true;
                }
                self.request_frame();
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                let p = self.mouse_dip(lp);
                self.n.input.mouse.set(Some(p));
                let hit = self.hit_at(p).map(|h| h.id);
                if let (Some(pid), Some(h)) = (self.n.input.pressed_id, hit) {
                    if pid == h && press_clicks(self.n.dbl_press, h) {
                        self.n.input.clicked = Some((h, MouseButton::Left));
                    }
                }
                if self.n.input.down {
                    self.n.input.released = self.n.input.pressed_id.map(|id| (id, p));
                }
                self.n.dbl_press = false;
                self.release_mouse();
                if !self.hovering_inside(p) {
                    self.n.input.mouse.set(None);
                    if self.n.hovering {
                        self.pointer_left();
                    }
                }
                self.request_frame();
                Some(LRESULT(0))
            }
            WM_CAPTURECHANGED_ => {
                if lp.0 != self.n.hwnd.0 as isize && (self.n.input.down || self.n.input.pressed_id.is_some()) {
                    self.n.input.down = false;
                    self.n.input.pressed_id = None;
                    self.request_frame();
                }
                Some(LRESULT(0))
            }
            WM_SYSCOMMAND if (wp.0 & 0xFFF0) == SC_CLOSE as usize => {
                // Alt+F4 escribiendo en un campo solo cierra el notch, no la app.
                self.blur_text();
                self.collapse();
                Some(LRESULT(0))
            }
            WM_RBUTTONUP => {
                // El menú sale solo desde el icono de la bandeja (D115): el clic
                // derecho sobre el notch alterna el modo minimalista (D117) o
                // lo lleva a la pantalla siguiente (D135), según el ajuste,
                // salvo escribiendo o con el planificador abierto.
                if right_click_acts(self.n.text_focus, self.n.planner_open) {
                    self.run_action(self.st.settings.actions.right_click, Source::Gesture, "click");
                }
                Some(LRESULT(0))
            }
            WM_MBUTTONUP => {
                // El clic central: su acción, con las mismas salvedades (D177).
                if right_click_acts(self.n.text_focus, self.n.planner_open) {
                    self.run_action(self.st.settings.actions.middle_click, Source::Gesture, "middle click");
                }
                Some(LRESULT(0))
            }
            WM_MOUSEWHEEL => {
                let delta = ((wp.0 >> 16) & 0xffff) as u16 as i16 as f32 / WHEEL_DELTA as f32;
                if !self.n.expanded && self.peek_here().is_none() && self.st.settings.actions.wheel != Wheel::Nothing {
                    // La rueda sobre el notch cerrado no lo deja abrirse por el
                    // puntero mientras se usa (D177).
                    self.n.hover.force_close();
                    self.closed_wheel(delta);
                    return Some(LRESULT(0));
                }
                self.n.input.wheel += delta;
                self.request_frame();
                Some(LRESULT(0))
            }
            WM_SETCURSOR => {
                let kind = self
                    .n
                    .input
                    .mouse
                    .get()
                    .and_then(|p| self.hit_at(p))
                    .map(|h| h.cursor)
                    .unwrap_or(CursorKind::Arrow);
                unsafe {
                    let id = match kind {
                        CursorKind::Arrow => IDC_ARROW,
                        CursorKind::Hand => IDC_HAND,
                        CursorKind::Text => IDC_IBEAM,
                    };
                    if let Ok(c) = LoadCursorW(None, id) {
                        SetCursor(c);
                    }
                }
                Some(LRESULT(1))
            }
            WM_MOUSEACTIVATE => Some(LRESULT(if self.n.text_focus {
                // Este clic activa el notch: la de delante, si es otra, es
                // ahora la que presta el teclado (D290).
                self.n.keyboard.note();
                MA_ACTIVATE as isize
            } else {
                MA_NOACTIVATE as isize
            })),
            WM_CHAR => {
                if self.n.text_focus {
                    let u = wp.0 as u32;
                    let c = if (0xD800..0xDC00).contains(&u) {
                        self.n.high_surrogate = Some(u as u16);
                        None
                    } else if (0xDC00..0xE000).contains(&u) {
                        self.n
                            .high_surrogate
                            .take()
                            .and_then(|h| char::decode_utf16([h, u as u16]).next().and_then(|r| r.ok()))
                    } else {
                        self.n.high_surrogate = None;
                        char::from_u32(u)
                    };
                    if let Some(c) = c.filter(|c| !c.is_control()) {
                        self.n.input.keys.push(KeyInput::Char(c));
                        self.request_frame();
                    }
                }
                Some(LRESULT(0))
            }
            WM_KEYDOWN => {
                let vk = VIRTUAL_KEY(wp.0 as u16);
                // Escape sin campo enfocado cierra el menú o el editor de lista
                // que se vea y, si no hay, el planificador (D63, D72).
                if self.n.planner_open && vk == VK_ESCAPE && self.n.input.focused.is_none() {
                    let p = &mut self.st.ui.planner;
                    if !p.close_top() {
                        self.close_planner(true);
                    }
                    self.request_frame();
                    return Some(LRESULT(0));
                }
                if self.n.text_focus {
                    let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
                    let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                    let k = if wants_paste(vk, ctrl, self.n.input.focused.is_some()) {
                        // Ctrl+V en un campo: el texto del portapapeles, en el hilo de UI (D55, D71).
                        services::clipboard::read_text(self.helper).map(KeyInput::Paste)
                    } else {
                        map_key(vk, ctrl, shift)
                    };
                    if let Some(k) = k {
                        self.n.input.keys.push(k);
                    }
                    self.request_frame();
                    return Some(LRESULT(0));
                }
                // Sin foco de texto, las flechas que lleguen cambian de página.
                if self.n.expanded {
                    if vk != VK_LEFT && vk != VK_RIGHT {
                        return None;
                    }
                    let (v, s) = (&self.n.view, &self.st.settings);
                    let to = if forward(vk == VK_RIGHT, notchi_core::i18n::lang().rtl()) {
                        v.page.next_on(s, v.without)
                    } else {
                        v.page.prev_on(s, v.without)
                    };
                    self.set_page(to);
                    self.request_frame();
                    return Some(LRESULT(0));
                }
                None
            }
            WM_ACTIVATE => {
                if (wp.0 & 0xffff) as u32 == WA_INACTIVE {
                    self.keyboard_lost();
                } else if !self.n.text_focus {
                    ask_to_settle(self.n.hwnd);
                }
                None
            }
            WM_APP_SETTLE_FOCUS => {
                match keyboard::settle(self.n.keyboard.held(), self.n.text_focus) {
                    Settle::PassOn => self.n.keyboard.pass_on(),
                    Settle::Lost => self.keyboard_lost(),
                    Settle::Nothing => {}
                }
                Some(LRESULT(0))
            }
            WM_IME_STARTCOMPOSITION | WM_IME_COMPOSITION => {
                // La ventana de composición del IME, junto al cursor (D56);
                // el resto lo hace DefWindowProc, que manda el resultado como WM_CHAR.
                if let (true, Some(caret)) = (self.n.text_focus, self.n.ime_caret) {
                    let (x, y) = ime_point(caret, self.n.gfx.scale());
                    unsafe {
                        let himc = ImmGetContext(self.n.hwnd);
                        if !himc.is_invalid() {
                            let form = COMPOSITIONFORM {
                                dwStyle: CFS_POINT,
                                ptCurrentPos: POINT { x, y },
                                ..Default::default()
                            };
                            let _ = ImmSetCompositionWindow(himc, &form);
                            let _ = ImmReleaseContext(self.n.hwnd, himc);
                        }
                    }
                }
                None
            }
            WM_DPICHANGED => {
                // Solo le llega a la ventana afectada; los demás avisos de
                // las pantallas van a la auxiliar.
                self.screens_changed();
                Some(LRESULT(0))
            }
            WM_CLOSE => {
                self.quit(0);
                Some(LRESULT(0))
            }
            _ => None,
        }
    }

    fn handle_helper(&mut self, msg: u32, wp: WPARAM, lp: LPARAM, deferred: &mut Vec<Deferred>) -> Option<LRESULT> {
        if msg == self.taskbar_created_msg && msg != 0 {
            // Explorer reiniciado: el icono hay que volver a ponerlo, y el
            // registro AppBar de la pantalla completa también.
            if let Some(w) = &self.fullscreen_watch {
                w.on_taskbar_created();
            }
            if let Some(t) = self.tray.take() {
                t.remove();
            }
            self.tray_retries = 0;
            self.try_add_tray();
            return Some(LRESULT(0));
        }
        match msg {
            WM_APP_EVENT => {
                let (mut all, mut open) = (false, false);
                while let Ok(ev) = self.rx.try_recv() {
                    let seen = seen_by(&ev);
                    all |= seen == Seen::All;
                    open |= seen == Seen::Open;
                    self.on_event(ev);
                }
                if all {
                    self.request_frames();
                } else if open {
                    self.request_seen(Seen::Open);
                }
                Some(LRESULT(0))
            }
            WM_TIMER => {
                self.on_timer(wp.0);
                // Las ventanas de los notches que se quitaron.
                deferred.append(&mut self.pending_deferred);
                Some(LRESULT(0))
            }
            WM_APP_TRAY => {
                let ev = (lp.0 & 0xffff) as u32;
                match ev {
                    WM_LBUTTONUP => {
                        if !self.close_open() {
                            self.serving(self.target(), &mut |app| {
                                app.open_by_user();
                                app.request_frame();
                            });
                        }
                    }
                    WM_RBUTTONUP | WM_CONTEXTMENU => {
                        let mut pt = POINT::default();
                        unsafe {
                            let _ = GetCursorPos(&mut pt);
                        }
                        deferred.push(Deferred::Menu(pt));
                    }
                    _ => {}
                }
                Some(LRESULT(0))
            }
            WM_WTSSESSION_CHANGE => {
                // Bloquear la sesión para la copia de la pantalla (Windows la
                // niega y se reintentaría toda la noche); desbloquear la vuelve
                // a encender con el siguiente frame (D116).
                match wp.0 {
                    WTS_SESSION_LOCK => {
                        self.locked = true;
                        self.for_each_notch(&mut |app| app.put_glass_away());
                        self.watch_desktops();
                        self.schedule_closed_tick();
                        self.watch_resources();
                        self.trigger(Trigger::Locked);
                    }
                    WTS_SESSION_UNLOCK => {
                        self.locked = false;
                        self.watch_desktops();
                        self.watch_resources();
                        self.request_frames();
                        self.trigger(Trigger::Unlocked);
                    }
                    _ => {}
                }
                Some(LRESULT(0))
            }
            WM_POWERBROADCAST => {
                if let Some(on) = services::power::screen_on(wp, lp) {
                    self.screen_changed(on);
                    return Some(LRESULT(1));
                }
                if wp.0 == PBT_APMRESUMEAUTOMATIC as usize {
                    self.on_event(AppEvent::Resumed);
                }
                let p = services::power::query();
                self.on_event(AppEvent::Power(p));
                self.request_frames();
                Some(LRESULT(1))
            }
            WM_COPYDATA if self.simulate => {
                // SAFETY: WM_COPYDATA trae un COPYDATASTRUCT válido mientras
                // dura el mensaje; el texto se copia antes de volver.
                let cds = unsafe { (lp.0 as *const COPYDATASTRUCT).as_ref() }?;
                if cds.dwData != sim::COPYDATA_TAG || cds.lpData.is_null() {
                    return None;
                }
                let bytes = unsafe { std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize) };
                // Contesta si lo aceptó: `verify.py` no hace clics a ciegas.
                let event = std::str::from_utf8(bytes).ok().and_then(sim::parse);
                let taken = event.is_some();
                match event {
                    Some(ev) => {
                        pinfo!("sim: {}", sim::kind(&ev));
                        if let (AppEvent::Media(_), Some(s)) = (&ev, self.services.as_mut()) {
                            s.simulate_media();
                        }
                        self.on_event(ev);
                        self.request_frames();
                    }
                    None => pwarn!("sim: unknown event"),
                }
                Some(LRESULT(taken as isize))
            }
            WM_CLIPBOARDUPDATE => {
                self.on_clipboard_update();
                Some(LRESULT(0))
            }
            WM_APP_REMOTE => {
                // `--settings=<sección>` con Notchi abierto: tras la orden de
                // abrir llega la de la sección (D166).
                if let Some(section) = notchi_core::addon::section_from_code(wp.0) {
                    pinfo!("remote: settings at {}", section.key());
                    self.serving(self.target(), &mut |app| app.open_settings_at(Some(section)));
                    return Some(LRESULT(0));
                }
                // `--do <acción>` (D186): un número de la lista cerrada, que
                // puede venir de cualquier programa del usuario.
                if wp.0 & 0xff == command::COMMAND_CODE {
                    let done = command::from_code(wp.0).is_some_and(|step| self.remote_step(&step));
                    return Some(LRESULT(if done { command::REPLY_DONE } else { command::REPLY_REFUSED }));
                }
                // Una segunda instancia (el botón Abrir de Rusty Files, el
                // exe lanzado otra vez o `--quit`; D141).
                let Some(remote) = notchi_core::addon::Remote::from_code(wp.0) else {
                    return Some(LRESULT(0));
                };
                let reply = notchi_core::addon::reply(remote, lp.0 as u32, crate::addon::my_version());
                pinfo!("remote: {remote:?} -> {reply:?}");
                match reply {
                    notchi_core::addon::Reply::OpenSettings => {
                        // Abrir desde Rusty Files: si allí cambió el idioma,
                        // se ve ya (D149).
                        self.refresh_look();
                        self.reapply_language();
                        self.serving(self.target(), &mut |app| app.open_settings());
                        Some(LRESULT(0))
                    }
                    notchi_core::addon::Reply::Quit => {
                        self.quit(0);
                        Some(LRESULT(1))
                    }
                }
            }
            WM_APP_GPU_READY => {
                // El frame siguiente recoge el dispositivo (O30), o suelta lo
                // que tenía del que se perdió. Cada notch dice si le toca.
                for n in self.notches().filter(|n| n.gfx.gpu_news()) {
                    n.clock.request();
                }
                Some(LRESULT(0))
            }
            WM_APP_APPBAR => {
                // Lo que cambie llega por el canal.
                if let Some(w) = &self.fullscreen_watch {
                    w.on_appbar_message(wp);
                }
                Some(LRESULT(0))
            }
            WM_INPUT => {
                // Raw Input solo está apuntado en reposo: el primer ratón o
                // tecla despierta a la mascota. Los datos no se leen (D101).
                if self.st.mascot.is_some() {
                    self.leave_rest(RestExit::Input);
                }
                None
            }
            WM_QUERYENDSESSION => Some(LRESULT(1)),
            WM_ENDSESSION => {
                self.save_now();
                self.unmark_news();
                self.save_settings_now();
                self.save_clips();
                self.saver.flush(SAVE_FLUSH);
                Some(LRESULT(0))
            }
            WM_DISPLAYCHANGE | WM_SETTINGCHANGE => {
                if msg == WM_SETTINGCHANGE {
                    self.on_settings_change(lp);
                }
                self.screens_changed();
                None
            }
            WM_APP_SCREENS => {
                self.screens.arrived();
                self.look_at_screens();
                Some(LRESULT(0))
            }
            WM_TIMECHANGE => {
                self.on_time_change();
                Some(LRESULT(0))
            }
            _ => None,
        }
    }

    /// La hora o la zona horaria del sistema cambió: lo que depende de la hora
    /// se recalcula ya, no al minuto siguiente (D80).
    fn on_time_change(&mut self) {
        pinfo!("clock: system time changed");
        self.schedule_minute_timer();
        if self.st.timer.clock_moved(clock::wall()) {
            self.keep_timers();
        }
        self.pomodoro_tick();
        self.schedule_pomodoro();
        self.check_tasks();
        self.check_counters();
        self.request_frames();
    }

    fn on_timer(&mut self, id: usize) {
        let running = self.running();
        match id {
            TIMER_SHELF_RECHECK => {
                self.disarm(TIMER_SHELF_RECHECK);
                self.refresh_shelf();
                if let Some(s) = next_recheck(clock::mono() - self.drag_out_at) {
                    self.arm(TIMER_SHELF_RECHECK, (s * 1000.0).ceil() as u32);
                }
            }
            TIMER_HOVER => {
                self.disarm(TIMER_HOVER);
                match self.n.hover.tick(clock::mono()) {
                    Some(HoverEvent::Open) if self.may_open(displays::By::Pointer) => self.open_by_user(),
                    // En otra pantalla se está escribiendo: rozar este no lo corta.
                    Some(HoverEvent::Open) => self.n.hover.force_close(),
                    Some(HoverEvent::Close) if self.free_to_collapse() => {
                        self.collapse();
                        self.n.left_at = clock::mono();
                    }
                    Some(HoverEvent::Close) | None => {}
                }
                self.sync_hover_timer();
            }
            TIMER_SAVE => {
                self.disarm(TIMER_SAVE);
                self.save_now();
            }
            TIMER_SAVE_SETTINGS => {
                // Antes de guardar otra vez, que borraría un fallo (D200).
                if self.news_mark.is_some() {
                    self.try_news();
                }
                self.save_settings_now();
            }
            TIMER_SERVICES => {
                self.disarm(TIMER_SERVICES);
                if self.services.is_none() {
                    services::media::set_players(&self.st.settings.players);
                    self.services = Some(services::Services::start(&self.sink, &self.needs_now()));
                    self.trigger(Trigger::Start);
                }
                self.try_news();
            }
            TIMER_MINUTE => {
                self.schedule_minute_timer();
                // Red de seguridad del reposo: hubo entrada que Raw Input no
                // trajo (una ventana elevada delante, UIPI; D101).
                let now = clock::mono();
                if let Some(m) = self.st.mascot.as_ref() {
                    if m.pose(now).smile < 0.5 && missed_input(idle_seconds(), now - m.entered()) {
                        self.leave_rest(RestExit::Input);
                    }
                }
                // También la red del Pomodoro: tras dormir el PC, su
                // temporizador puede haberse perdido. Antes que el agua: si
                // vencen a la vez, el aviso espera a que se cierre el notch.
                self.pomodoro_tick();
                self.check_tasks();
                self.check_counters();
                self.rule_minute();
                // Lo que esperaba a que pasara el silencio (D179).
                if self.reminders_waiting() {
                    self.show_next_alert();
                }
                self.try_news();
                // Aquí, por si nada más pide un frame.
                self.st.local = clock::local_now();
                self.renew_day();
            }
            TIMER_POMODORO => {
                self.disarm(TIMER_POMODORO);
                self.pomodoro_due = None;
                self.pomodoro_tick();
                self.schedule_pomodoro();
            }
            TIMER_CLOSED => {
                self.disarm(TIMER_CLOSED);
                self.closed_due = None;
                for n in self.notches().filter(|n| !n.hidden()) {
                    n.clock.request();
                }
            }
            TIMER_LOOK => {
                self.disarm(TIMER_LOOK);
                // Primero se arma: lo que cambie tras leer vuelve a avisar.
                if let Some(s) = self.services.as_mut() {
                    s.rearm_look();
                }
                self.refresh_look();
            }
            TIMER_DISPLAYS => {
                self.disarm(TIMER_DISPLAYS);
                self.settle_displays();
            }
            TIMER_DESKTOPS => {
                self.disarm(TIMER_DESKTOPS);
                self.desktops_due();
            }
            TIMER_CLICK => {
                self.disarm(TIMER_CLICK);
                // No llegó el segundo clic: era uno sencillo, que abre (si el
                // puntero sigue encima).
                if std::mem::take(&mut self.n.click_wait) && self.n.hovering {
                    self.n.hover.pointer_inside(clock::mono());
                    self.open_by_user();
                }
            }
            TIMER_MUSIC_STOP => {
                self.disarm(TIMER_MUSIC_STOP);
                self.rule_music_stopped();
            }
            TIMER_GLASS_FLIP => {
                self.disarm(TIMER_GLASS_FLIP);
                self.request_frame();
            }
            TIMER_PEEK => {
                self.disarm(TIMER_PEEK);
                let on_peek = self.peek.is_some() && self.cursor_on_alert();
                match peek_expiry(self.peek.is_some(), self.any_open(), on_peek, self.peek_held) {
                    // Uno reenviado cuando ya no hay aviso (el notch se abrió).
                    PeekExpiry::Ignore => {}
                    // Bajo el puntero quieto no caduca: se vuelve a mirar en
                    // PEEK_LEAVE_S; cuando el puntero se va, quedan otros
                    // PEEK_LEAVE_S (D78). Sin TrackMouseEvent: con un puntero
                    // que nunca entró, Windows da la salida al momento.
                    PeekExpiry::Hold | PeekExpiry::Grace => {
                        self.peek_held = on_peek;
                        self.arm(TIMER_PEEK, (PEEK_LEAVE_S * 1000.0) as u32);
                    }
                    // Al caducar uno, sale el siguiente que espere (D75).
                    PeekExpiry::End => self.end_peek(),
                }
            }
            TIMER_REST => {
                self.disarm(TIMER_REST);
                if self.st.mascot.is_none() && can_rest(&self.rest_blockers()) && idle_seconds() + 0.05 >= self.rest_after {
                    self.enter_rest();
                } else {
                    self.schedule_rest();
                }
            }
            TIMER_MASCOT => {
                self.disarm(TIMER_MASCOT);
                if self.st.mascot.as_ref().is_some_and(|m| m.greeting_done(clock::mono())) {
                    // Terminó el saludo: vuelve el cerrado (con fundido).
                    self.st.mascot = None;
                    self.schedule_rest();
                } else {
                    self.arm_mascot();
                }
            }
            TIMER_FULLSCREEN_RECHECK => {
                self.disarm(TIMER_FULLSCREEN_RECHECK);
                if rechecks_fullscreen(self.any_covered(), self.rule_waits_fullscreen_end()) {
                    if let Some(w) = &self.fullscreen_watch {
                        w.recheck();
                    }
                    self.fullscreen_rechecks += 1;
                    self.arm_fullscreen_recheck();
                }
            }
            TIMER_NET => {
                self.disarm(TIMER_NET);
                let news = self.net.tick(clock::mono());
                self.net_news(news);
            }
            TIMER_HUD => {
                // Caduca el HUD y sale el recordatorio que esperaba (D92).
                self.dismiss_hud();
                self.show_next_alert();
                self.schedule_rest();
            }
            TIMER_AUTO_CLOSE => {
                self.disarm(TIMER_AUTO_CLOSE);
                self.serving(self.auto_opened, &mut |app| {
                    if app.n.expanded && !app.n.hovering && app.free_to_collapse() {
                        app.collapse();
                    }
                });
            }
            TIMER_TRAY => {
                self.disarm(TIMER_TRAY);
                self.try_add_tray();
            }
            TIMER_GPU_IDLE => {
                self.disarm(TIMER_GPU_IDLE);
                // El frame que sigue redibuja el notch en software; el GPU
                // vuelve con la próxima animación (`frame`) o apertura.
                let idle = self.gpu_idle();
                if self.gpu.goodbye(idle) {
                    self.for_each_notch(&mut |app| app.n.gfx.release_gpu_for_idle());
                    self.gpu.release();
                    // Las miniaturas del Shelf se vuelven a pedir al abrirlo; el
                    // trabajador suelta también las suyas (D84, D86).
                    self.st.shelf_thumbs.clear();
                    self.st.app_icons.clear();
                    shelf_worker::forget();
                }
            }
            _ => {}
        }
        match timer_owner(id) {
            Owner::Notch => self.request_frame(),
            Owner::Helper => self.request_seen(timer_seen(id, running != self.running())),
        }
    }

    /// Lo que cuenta ahora, sin el tiempo: lo que un tic del Pomodoro puede
    /// cambiar en los notches cerrados.
    fn running(&self) -> ((notchi_core::pomodoro::Phase, bool), Option<TimerMode>) {
        let (t, p) = (&self.st.timer, &self.st.pomodoro);
        (rules_run::phase_now(p), t.counting(p, clock::wall()).map(|(mode, _)| mode))
    }

    fn on_event(&mut self, ev: AppEvent) {
        match ev {
            AppEvent::Power(p) => {
                let was = self.on_battery();
                self.st.power = p;
                if was != self.on_battery() {
                    // La batería que ya volvió se queda, aunque el plazo de la
                    // carátula sea ahora más largo (D612).
                    let wait = self.st.settings.closed.cover_wait(was);
                    self.st.cover_hold.power_changed(clock::mono(), wait);
                    if self.st.settings.saver_matters() {
                        self.power_source_changed(was);
                    }
                }
                if let Some(charging) = self.charger.update(p.has_battery, p.ac_online) {
                    self.charger_changed_at = Some(clock::mono());
                    self.offer_system(PeekKind::Charger {
                        charging,
                        percent: p.percent,
                    });
                    self.trigger(if charging { Trigger::ChargerOn } else { Trigger::ChargerOff });
                }
                if let (Some(news), Some(percent)) = (self.pc_battery.update(p.has_battery, p.percent, p.ac_online), p.percent) {
                    self.offer_system(PeekKind::PcBattery {
                        low: news == PcNews::Low,
                        percent,
                    });
                }
                self.rule_battery(p.percent.filter(|_| p.has_battery));
            }
            AppEvent::Autostart { on, refused } => {
                // La primera lectura decide si se pregunta (D510).
                let first = self.st.autostart.is_none();
                self.st.autostart = Some(on);
                // La bienvenida lo pregunta en su paso (D182): a la vez, no.
                let welcoming = self.offer.is_some()
                    || self.news_due.is_some()
                    || matches!(self.peek, Some(PeekKind::Welcome | PeekKind::NewLook))
                    || self.settings_win.as_ref().is_some_and(|w| w.guiding());
                if first
                    && !welcoming
                    && notchi_core::addon::should_ask_autostart(crate::addon::layout().is_addon(), self.st.settings.autostart_asked, on)
                {
                    pinfo!("autostart: asking (add-on of Rusty Files)");
                    self.offer_system(PeekKind::AskAutostart);
                }
                // La del arranque no la pidió nadie: un aviso cada vez que se
                // abre Notchi en un PC que no lo permite, no.
                if !first {
                    self.autostart_done(refused);
                }
                self.refresh_settings_window();
            }
            AppEvent::Media(session) => {
                let changed = state::apply_media(&mut self.st, session);
                self.st.hear_cover(clock::mono());
                let first = !std::mem::replace(&mut self.media_seen, true);
                self.hear_song(first);
                self.check_rest();
                // El GPU no se despierta aquí: el ecualizador se dibuja igual en
                // software y abrir el notch ya lo despierta (D25).
                if changed {
                    self.request_lyrics();
                }
                self.rule_music();
            }
            AppEvent::MediaTimeline { track_key, timeline } => {
                let mut duration_arrived = false;
                if let Some(m) = self.st.media.as_mut().filter(|m| m.track_key == track_key) {
                    duration_arrived = !m.timeline.has_duration() && timeline.has_duration();
                    m.timeline = timeline;
                }
                self.st.hear_cover(clock::mono());
                self.hear_song(false);
                // Los navegadores a veces dan la duración un momento después:
                // con ella LRCLIB encuentra la letra exacta (y sincronizada).
                let synced = self.st.lyrics.lyrics.as_ref().is_some_and(|l| l.synced);
                if duration_arrived && !(self.st.lyrics.status == LyricsStatus::Found && synced) {
                    self.request_lyrics();
                }
                self.check_rest();
                self.rule_music();
            }
            AppEvent::MediaArt { track_key, art } => {
                state::apply_art(&mut self.st, &track_key, art);
                self.st.hear_cover(clock::mono());
                self.hear_song(false);
                // Con la carátula se sabe si es un vídeo (D156).
                self.rule_music();
            }
            AppEvent::Lyrics { track_key, result } => state::apply_lyrics(&mut self.st, &track_key, result),
            AppEvent::ShelfStat(found) => self.apply_shelf_stat(found),
            AppEvent::Desktops(b) => self.desktops_news(b),
            AppEvent::ShelfThumb { path, icon, image } => {
                // Un programa puede estar en las dos páginas, a dos tamaños.
                let wanted = if icon { &mut self.st.app_icons } else { &mut self.st.shelf_thumbs };
                // Solo si aún se espera (un reposo del GPU pudo vaciarlas).
                if let Some(slot) = wanted.get_mut(&path) {
                    *slot = image;
                }
            }
            AppEvent::Volume { level, muted, user } => {
                // Al log solo los saltos de 5 % (o de silencio) desde lo último anotado.
                let v = &mut self.st.volume;
                let known = v.known;
                if !v.known || volume_news(self.volume_logged, level, muted) {
                    pinfo!("volume: {:.2}{}", level, if muted { " (muted)" } else { "" });
                    self.volume_logged = (level, muted);
                }
                *v = state::VolumeState { level, muted, known: true };
                // El primer valor y el de un dispositivo nuevo no sacan el HUD.
                if user && known {
                    let level = (level * 100.0).round() as u8;
                    self.offer_hud(HudKind::Volume { level, muted });
                }
            }
            // Sus fuentes llegan en las tareas siguientes del plan A.
            AppEvent::CapsLock(on) => {
                if changed_after_first(&mut self.caps, on) {
                    self.offer_hud(HudKind::CapsLock(on));
                }
            }
            AppEvent::Language { short, layout } => {
                if changed_after_first(&mut self.lang, (short.clone(), layout.clone())) {
                    self.offer_hud(HudKind::Language { short, layout });
                }
            }
            AppEvent::Brightness(n) => {
                let before = self.brightness.replace(n);
                let calm = !brightness_news(clock::mono(), self.charger_changed_at, self.resumed_at);
                if before.is_some_and(|b| b != n) && !calm {
                    self.offer_hud(HudKind::Brightness(n));
                }
            }
            AppEvent::Fullscreen => self.see_covered(&services::fullscreen::covers),
            AppEvent::Foreground => self.for_each_notch(&mut |app| {
                if app.may_raise() {
                    app.raise();
                }
            }),
            AppEvent::RustyLook => self.arm(TIMER_LOOK, LOOK_MS),
            // Una copia nueva de la pantalla (o la copia se paró): la pinta un
            // frame de su notch, al ritmo que lleve su reloj (D196).
            AppEvent::Backdrop => {
                self.for_each_notch(&mut |app| {
                    if app.n.glass.on_backdrop(&mut app.n.gfx) {
                        app.n.clock.set_active(true);
                    }
                });
                if notchi_core::capture::just_refused() {
                    // Aquí no se puede: Configuración dice por qué (D386).
                    self.for_each_notch(&mut |app| app.n.clock.set_active(true));
                    self.refresh_settings_window();
                }
            }
            AppEvent::Resources => self.resources_read(),
            AppEvent::SimResources(photo) => self.simulate_resources(photo),
            AppEvent::ResourceParts(parts) => self.resource_parts(parts),
            AppEvent::PlayerSeen => self.refresh_settings_window(),
            AppEvent::SimDisplays(only) => {
                self.sim_displays = only;
                self.refresh_displays();
            }
            AppEvent::SimDesktops(b) => self.simulate_desktops(b),
            AppEvent::SimSettings(v) => {
                // Lo que trae se mezcla sobre los ajustes de ahora (D90).
                let mut base = notchi_core::settings_edit::json(&self.st.settings);
                merge_json(&mut base, v);
                match notchi_core::settings_edit::from_json(&base) {
                    Ok(s) => self.apply_settings(s),
                    Err(e) => pwarn!("sim: bad settings ({e})"),
                }
            }
            AppEvent::Saves => self.check_saves(),
            AppEvent::SimAskAutostart => self.offer_system(PeekKind::AskAutostart),
            AppEvent::RuleDownloaded => self.offer_system(PeekKind::Rule {
                text: rules_run::DOWNLOADED.get().to_string(),
            }),
            AppEvent::SimWelcome => {
                self.offer = Some(PeekKind::Welcome);
                self.show_next_alert();
            }
            AppEvent::SimNews { from, to } => match news::RELEASES.iter().find(|r| r.version == to) {
                Some(r) => {
                    self.version = r.version;
                    self.st.settings.news_seen = from;
                    self.plan_news();
                    self.try_news();
                }
                None => pwarn!("sim: no news for that version"),
            },
            AppEvent::SimNewLook(patch) => {
                let mut base = notchi_core::settings_edit::json(&Settings::legacy());
                merge_json(&mut base, patch);
                match notchi_core::settings_edit::from_json(&base) {
                    Ok(new) if welcome::look_due(&self.st.settings, u32::MAX, &new) => {
                        self.sim_look = Some(Box::new(new));
                        self.offer = Some(PeekKind::NewLook);
                        self.show_next_alert();
                    }
                    Ok(_) => pinfo!("sim: the new look changes nothing"),
                    Err(e) => pwarn!("sim: bad settings ({e})"),
                }
            }
            AppEvent::Resumed => {
                self.resumed_at = Some(clock::mono());
                // Al despertar, una ronda de batería (spec de dispositivos, 5.3).
                if let Some(s) = &self.services {
                    s.refresh_devices();
                }
                self.net.forget();
                self.net_news(None);
            }
            AppEvent::Bluetooth {
                name,
                connected,
                battery,
                audio,
            } => {
                let calm = quiet(clock::mono(), self.resumed_at, RESUME_QUIET_S);
                if headphones_news(connected, audio, calm) {
                    self.offer_system(PeekKind::Headphones { name, battery });
                }
                if audio && !calm {
                    self.trigger(if connected { Trigger::HeadphonesOn } else { Trigger::HeadphonesOff });
                }
            }
            // Con la función apagada no se apunta nada (un hilo que tarda en
            // parar aún puede mandar).
            AppEvent::Device(_) | AppEvent::DeviceGone { .. } if !self.needs_now().devices => {}
            AppEvent::Device(r) => {
                let now = clock::mono();
                let id = r.id.clone();
                if self.st.devices.upsert(r, now) {
                    self.check_low_battery(&id, now);
                }
            }
            AppEvent::DeviceGone { id, source } => {
                self.st.devices.gone(&id, source);
            }
            AppEvent::Network { online, wifi } => {
                if online {
                    self.last_wifi = wifi;
                }
                let now = clock::mono();
                let news = self.net.update(online, now, quiet(now, self.resumed_at, RESUME_QUIET_S));
                self.net_news(news);
            }
        }
    }

    /// Pide la letra de la canción actual. Sin servicio de letras (no
    /// arrancó) contesta "no hay letra" en vez de quedarse cargando.
    fn request_lyrics(&mut self) {
        // Sin la página Música no hay letras que pedir (D105). Y solo con el
        // modo Letras, que es donde se ven: activarlo la pide (O3, D121).
        if !self.st.settings.pages.music || !self.st.settings.lyrics_mode {
            return;
        }
        let Some(m) = self.st.media.as_ref().filter(|m| !m.title.trim().is_empty()) else {
            return;
        };
        let duration = m.timeline.has_duration().then_some(m.timeline.duration_s);
        if m.untitled || !notchi_core::lyrics_lookup::worth_lookup(&m.title, &m.artist, duration) {
            self.st.lyrics.track_key = m.track_key.clone();
            self.st.lyrics.status = LyricsStatus::NotFound;
            return;
        }
        let taken = self.services.as_ref().is_some_and(|s| s.request_lyrics(m));
        self.st.lyrics.track_key = m.track_key.clone();
        if self.st.lyrics.status != LyricsStatus::Found || !taken {
            self.st.lyrics.status = if taken { LyricsStatus::Loading } else { LyricsStatus::NotFound };
        }
    }

    // ------------------------------------------------------------ hover

    /// Arma el temporizador para el siguiente plazo del autómata de hover.
    fn sync_hover_timer(&mut self) {
        match self.n.hover.next_deadline() {
            Some(t) => {
                let ms = (((t - clock::mono()) * 1000.0).ceil() as u32).clamp(1, 10_000);
                self.arm(TIMER_HOVER, ms);
            }
            None => self.disarm(TIMER_HOVER),
        }
    }

    /// El puntero ha dejado la parte de la ventana que coge el ratón.
    fn pointer_left(&mut self) {
        self.n.hovering = false;
        self.n.input.mouse.set(None);
        if self.peek_here().is_some() {
            // El aviso vuelve a caducar, con unos segundos al menos.
            let left = (self.peek_until - clock::mono()).max(PEEK_LEAVE_S);
            self.arm(TIMER_PEEK, (left * 1000.0) as u32);
        }
        if self.free_to_collapse() {
            self.n.hover.pointer_outside(clock::mono());
            self.sync_hover_timer();
        }
        self.request_frame();
    }

    fn expand(&mut self) {
        // Escondido por una pantalla completa no se abre (D93): ni la bandeja
        // ni un hover que estaba en marcha.
        if self.n.hidden() {
            return;
        }
        let was = std::mem::replace(&mut self.n.expanded, true);
        if !was {
            self.close_others();
            self.place_desktops();
        }
        self.leave_rest(RestExit::Open);
        // Abrir el notch descarta el aviso o el HUD que se veía (cuenta como
        // mostrado). Si se veía en el de otra pantalla, vuelve a salir al
        // cerrar: el usuario no miraba allí.
        if self.peek_here().is_none() {
            self.requeue_peek();
        }
        self.dismiss_peek();
        self.dismiss_hud();
        // Rusty Files pudo cambiar de aspecto con el notch cerrado: aquí se ve
        // aunque no haya vigilante (D157).
        self.refresh_look();
        // Abierto por el puntero que vuelve, por un clic o desde la bandeja: el
        // autómata tiene que saberlo, o la próxima salida no lo cerraría.
        self.n.hover.open_now();
        self.sync_hover_timer();
        self.n.gfx.wake();
        self.request_frame();
        // Lecturas de batería de hace más de un minuto: una ronda (spec de
        // dispositivos, 5.3).
        let now = clock::mono();
        if self.st.settings.devices.enabled && notchi_core::devices::schedule::stale(self.st.devices_round_s, now) {
            self.st.devices_round_s = Some(now);
            self.st.cmd(Command::RefreshDevices);
        }
    }

    fn collapse(&mut self) {
        if self.n.expanded {
            self.n.expanded = false;
            if self.n.planner_open {
                self.n.planner_open = false;
                pinfo!("planner: closed");
            }
            if self.n.text_focus {
                self.blur_text();
            }
        }
        self.watch_desktops();
        self.n.hover.force_close();
        self.sync_hover_timer();
        // Lo que esperaba a que se cerrara el notch sale ahora (D53, D75).
        self.show_next_alert();
        self.schedule_rest();
        self.watch_resources();
        self.request_frame();
    }

    /// Nada retiene el notch abierto: ni un campo de texto, ni una pulsación,
    /// ni el planificador (que no se cierra al apartar el ratón), ni un
    /// arrastre de archivos encima (D83).
    fn free_to_collapse(&self) -> bool {
        !self.n.text_focus && self.n.input.pressed_id.is_none() && !self.n.planner_open && self.n.view.drop_zone.is_none()
    }

    /// Lo mismo para un clic sin botón con "Nunca" de cierre: la pulsación es
    /// ese clic, así que no cuenta.
    fn free_to_collapse_by_click(&self) -> bool {
        !self.n.text_focus && !self.n.planner_open && self.n.view.drop_zone.is_none()
    }

    // ------------------------------------------------------------ shelf

    /// Entra un arrastre de archivos sobre la ventana `on` (lo llama su
    /// destino de arrastre): abre su notch en la página Shelf con la zona de
    /// soltar y dice si lo acepta. Con el planificador abierto, escribiendo en
    /// el notch de otra pantalla, o si es un arrastre del propio Shelf, ni abre
    /// ni acepta; si no cabe, abre para decirlo y no acepta (D83).
    pub(crate) fn drag_enter(&mut self, on: HWND, paths: &[String]) -> bool {
        if !self.serve(on) || !self.may_open(displays::By::Pointer) {
            return false;
        }
        let v = self.st.store.shelf.verdict(paths);
        let (open, accept) = accepts_drop(self.st.settings.pages.shelf, self.n.planner_open, dragdrop::is_dragging_out(), v);
        if !open {
            return false;
        }
        self.set_page(PageKind::Shelf);
        self.n.view.drop_zone = Some(v);
        // Abrirse así cuenta como abrirlo con el ratón (avisos, hover).
        self.expand();
        accept
    }

    /// El arrastre se fue sin soltar.
    pub(crate) fn drag_leave(&mut self, on: HWND) {
        if self.serve(on) && self.n.view.drop_zone.take().is_some() {
            self.let_go();
        }
    }

    /// Se soltaron archivos que caben: al Shelf, con el primero a la
    /// izquierda, y el contorno "traga" (D81, D83).
    pub(crate) fn drop_in(&mut self, on: HWND, paths: Vec<String>) -> usize {
        if !self.serve(on) {
            return 0;
        }
        self.n.view.drop_zone = None;
        let n = self.st.store.shelf.add(&paths, clock::local_now());
        pinfo!("shelf: added {n}");
        self.refresh_shelf();
        self.store_changed();
        self.n.island.gulp();
        if !self.cursor_on_target() {
            self.let_go();
        }
        self.request_frame();
        if n > 0 {
            self.trigger(Trigger::ShelfDrop);
        }
        n
    }

    /// Empieza a sacar tarjetas: suelta el ratón (OLE lo captura), deja
    /// fuera las que faltan y da el puntero por salido, para que el notch
    /// se cierre y no tape el destino. None si no queda nada que sacar.
    pub(crate) fn begin_drag_out(&mut self, ids: &[u64]) -> Option<Vec<String>> {
        // Con el botón ya suelto, `DoDragDrop` soltaría en el acto donde esté
        // el puntero.
        if !self.n.input.down {
            return None;
        }
        self.release_mouse();
        let shelf = &self.st.store.shelf;
        let items: Vec<&notchi_core::shelf::ShelfItem> = ids.iter().filter_map(|id| shelf.get(*id)).collect();
        let info = &self.st.shelf_info;
        // Ni lo que falta ni lo que está en un recurso de red caído: leer su
        // ruta congelaría el notch lo que tarde la red en rendirse (D85).
        let paths = notchi_core::shelf::drag_payload(&items, |p| drag_skips(info.get(p), shelf_worker::is_blocked(p)));
        if paths.is_empty() {
            return None;
        }
        self.n.hovering = false;
        self.n.input.mouse.set(None);
        self.let_go();
        Some(paths)
    }

    /// Terminó un arrastre hacia fuera. Si se soltó en un destino, se vigilan
    /// las tarjetas que salieron de verdad (no con Escape ni las que el Shell
    /// no pudo leer) y se comprueban sus rutas ahora y a 1, 5, 20 y 60 s
    /// (D85).
    pub(crate) fn end_drag_out(&mut self, ids: &[u64], outcome: &dragdrop::DragOutcome) {
        let items: Vec<(u64, &str)> = ids
            .iter()
            .filter_map(|id| self.st.store.shelf.get(*id))
            .map(|i| (i.id, i.path.as_str()))
            .collect();
        for id in watched_after_drag(outcome.dropped, &outcome.parsed, &items) {
            if !self.moved_watch.contains(&id) {
                self.moved_watch.push(id);
            }
        }
        if outcome.dropped {
            pinfo!("shelf: dragged out {}", outcome.parsed.len());
        } else {
            pinfo!("shelf: drag out cancelled");
        }
        self.drag_out_at = clock::mono();
        self.refresh_shelf();
        if let Some(s) = next_recheck(0.0) {
            self.arm(TIMER_SHELF_RECHECK, (s * 1000.0) as u32);
        }
        self.request_seen(Seen::Open);
        // Lo que esperaba a que acabara (`settle_displays`).
        self.refresh_displays();
    }

    /// Pide al trabajador que compruebe todas las rutas del Shelf: al pasar
    /// a verse la página, tras meter y tras sacar (D84).
    fn refresh_shelf(&mut self) {
        let paths: Vec<String> = self.st.store.shelf.items.iter().map(|i| i.path.clone()).collect();
        shelf_worker::request_stat(paths, self.sink.clone());
    }

    /// Lo que contestó el trabajador: tamaños, si faltan y qué es carpeta
    /// (al meter, todo entra como archivo, D81).
    fn apply_shelf_stat(&mut self, found: Vec<(String, PathInfo)>) {
        let mut fixed = false;
        let mut missing = Vec::new();
        // Cada ruta está una sola vez en el Estante, y las respuestas llegan
        // en su orden: se busca desde donde quedó la anterior.
        let mut at = 0;
        for (path, info) in found {
            let items = &self.st.store.shelf.items;
            let same = |i: &notchi_core::shelf::ShelfItem| i.path == path;
            let i = if items.get(at).is_some_and(same) {
                Some(at)
            } else {
                items.iter().position(same)
            };
            if let Some((i, id)) = i.map(|i| (i, items[i].id)) {
                at = i + 1;
                if info == PathInfo::Missing {
                    missing.push(id);
                } else {
                    fixed |= self.st.store.shelf.set_folder(id, info == PathInfo::Folder);
                }
            }
            self.st.shelf_info.insert(path, info);
        }
        // Lo sacado que ya no está en su ruta lo movió el destino (D85).
        let moved = self.st.store.shelf.remove_moved(&mut self.moved_watch, &missing);
        if moved > 0 {
            pinfo!("shelf: moved away {moved}");
        }
        if fixed || moved > 0 {
            self.store_changed();
        }
        self.request_seen(Seen::Open);
    }

    /// Sin puntero encima, el notch se cierra como cuando se aparta el
    /// ratón (durante un arrastre OLE no llega `WM_MOUSELEAVE`).
    fn let_go(&mut self) {
        if !self.n.hovering && self.free_to_collapse() {
            self.n.hover.pointer_outside(clock::mono());
            self.sync_hover_timer();
        }
        self.request_frame();
    }

    /// Abre el planificador (con `task` en el editor si se da): el notch crece
    /// y toma el teclado, como al pulsar un campo de texto (D62, D63).
    fn open_planner(&mut self, task: Option<u64>) {
        if !self.n.expanded {
            self.expand();
        }
        // Escondido por una pantalla completa: nada de tomar el teclado.
        if !self.n.expanded {
            return;
        }
        let today = Date::of(&clock::local_now());
        self.st.ui.planner = pages::planner::PlannerUi::open_at(today, task.and_then(|id| self.st.store.todo.task(id)));
        if !self.n.planner_open {
            self.n.planner_open = true;
            // La ventana crece en el próximo frame, antes de que el muelle empiece.
            self.n.big_surface = true;
            pinfo!("planner: open");
        }
        self.focus_text("the planner");
        self.request_frame();
    }

    /// Cierra el planificador y vuelve a la página To-do; con `restore_focus`
    /// devuelve el teclado a la ventana anterior (si otra lo cogió, no). La
    /// ventana encoge cuando el contorno se asienta.
    fn close_planner(&mut self, restore_focus: bool) {
        if !self.n.planner_open {
            return;
        }
        self.n.planner_open = false;
        pinfo!("planner: closed");
        if restore_focus {
            self.blur_text();
        } else {
            self.n.input.focused = None;
            self.n.input.edit = None;
        }
        // Con el puntero fuera, el hover decide como siempre.
        if !self.n.hovering {
            self.pointer_left();
        }
        self.request_frame();
    }

    // ------------------------------------------------------------ foco de texto

    fn set_noactivate(&self, on: bool) {
        unsafe {
            let ex = GetWindowLongPtrW(self.n.hwnd, GWL_EXSTYLE);
            let flag = WS_EX_NOACTIVATE.0 as isize;
            let new = if on { ex | flag } else { ex & !flag };
            if new != ex {
                SetWindowLongPtrW(self.n.hwnd, GWL_EXSTYLE, new);
            }
        }
    }

    fn focus_text(&mut self, what: &str) {
        if self.n.text_focus && self.n.keyboard.held() {
            return;
        }
        self.n.text_focus = true;
        self.set_noactivate(false);
        self.n.keyboard.take(what);
        unsafe {
            let _ = SetFocus(self.n.hwnd);
        }
    }

    fn blur_text(&mut self) {
        self.n.input.focused = None;
        self.n.input.edit = None;
        // Con el planificador abierto, soltar un campo no devuelve el teclado (D63).
        if !self.n.text_focus || self.n.planner_open {
            return;
        }
        self.n.text_focus = false;
        self.set_noactivate(true);
        self.n.keyboard.give_back();
        if !self.n.hovering {
            self.pointer_left();
        }
    }

    /// Otra ventana se activó: el campo suelta el cursor y el planificador se
    /// cierra; el teclado ya lo tiene quien lo cogió (D63).
    fn keyboard_lost(&mut self) {
        if self.n.text_focus {
            self.n.text_focus = false;
            self.n.input.focused = None;
            self.n.input.edit = None;
            self.set_noactivate(true);
            self.request_frame();
        }
        if self.n.planner_open {
            self.close_planner(false);
        }
    }

    /// Devuelve el teclado, lo tenga un campo o el planificador, que se cierra.
    fn let_go_of_keyboard(&mut self) {
        if self.n.planner_open {
            self.close_planner(true);
        } else if self.n.text_focus {
            self.blur_text();
        }
    }

    // ------------------------------------------------------------ monitor y ratón

    fn screens_changed(&mut self) {
        if !self.screens.ask(self.helper) {
            self.look_at_screens();
        }
    }

    fn look_at_screens(&mut self) {
        pdebug!("screens: checked");
        self.refresh_displays();
        self.refresh_look();
    }

    /// El aviso que se ve, si sale en este notch.
    fn peek_here(&self) -> Option<&PeekKind> {
        self.peek.as_ref().filter(|_| self.n.alert)
    }

    fn fullscreen_hud_here(&self) -> bool {
        self.n.fullscreen && !self.n.away && !self.locked && self.hud_here().is_some_and(|k| fullscreen_hud(k, &self.st.settings))
    }

    fn hud_here(&self) -> Option<&HudKind> {
        self.hud.as_ref().filter(|_| self.n.alert)
    }

    fn mouse_dip(&self, lp: LPARAM) -> Point {
        let x = (lp.0 & 0xffff) as u16 as i16 as f32;
        let y = ((lp.0 >> 16) & 0xffff) as u16 as i16 as f32;
        let s = self.n.gfx.scale();
        Point::new(x / s, y / s)
    }

    fn hit_at(&self, p: Point) -> Option<Hit> {
        self.n.hits.iter().rev().find(|h| h.rect.contains(p)).copied()
    }

    /// Si `p` está sobre una parte de la ventana que coge el ratón: todo el
    /// lienzo abierto (margen tolerante), solo el notch cerrado.
    fn hovering_inside(&self, p: Point) -> bool {
        if self.n.expanded {
            return self.n.island.canvas_rect_at(self.n.cx).contains(p);
        }
        self.n.island.body_rect_at(self.n.cx).contains(p)
    }

    /// Dónde coge el ratón la ventana ahora.
    fn hit_mask(&self) -> HitMask {
        hit_mask_for(&self.n.island, self.n.cx, self.n.expanded, self.painted.skin.shoulders)
    }

    /// El hombro de un contorno de radio `r`, con la skin (D180).
    fn shoulder(&self, r: f32) -> f32 {
        self.painted.skin.shoulder(shoulder_for(r))
    }

    /// Si `p`, donde la ventana cogió el ratón, está fuera del notch. Renderer
    /// GPU: la máscara invisible va hasta [`MASK_INTERVAL`] por detrás de un
    /// contorno en movimiento, y un puntero sobre la parte que el notch ya
    /// dejó no cuenta como hover.
    fn over_stale_mask(&self, p: Point) -> bool {
        if self.n.input.down || !self.n.gfx.needs_hit_mask() || self.n.island.settled() {
            return false;
        }
        let r = if self.n.expanded {
            self.n.island.canvas_rect_at(self.n.cx)
        } else {
            self.n
                .island
                .hover_rect_at(self.n.cx)
                .inset(-self.shoulder(self.n.island.current().r) - 2.0, 0.0)
        };
        !Rect::new(r.x, r.y, r.w, r.h + 2.0).contains(p)
    }

    fn target_mode(&self) -> Mode {
        target_mode_for(
            self.n.expanded,
            self.n.planner_open,
            self.n.view.page,
            self.st.settings.lyrics_mode,
            self.st.media.is_some(),
            self.peek_here(),
            self.hud_here(),
            self.st.mascot.is_some(),
        )
    }

    /// Geometría del notch para `m`. Cerrado, se eleva un poco bajo el
    /// puntero: respuesta inmediata mientras corre el retardo de apertura.
    /// Las esquinas, con la skin (D180).
    fn geom_for(&self, m: &Mode) -> Geom {
        let g = geom_for_mode(m, &self.st, &self.n.view, self.n.hovering && !self.n.expanded);
        Geom::new(g.w, g.h, self.painted.skin.radius(g.r))
    }

    // ------------------------------------------------------------ frame

    fn refresh_time(&mut self) {
        self.st.now = clock::mono();
        self.st.local = clock::local_now();
        self.st.wall = clock::wall();
    }

    /// Día nuevo con otro calendario: pide a Windows su fecha (D173). Con cada
    /// frame, que no despierta nada: el primero tras suspender el equipo ya
    /// sale con la de hoy (D195). Con el gregoriano no hace nada.
    fn renew_day(&mut self) {
        if notchi_core::locale::current().other_due(Date::of(&self.st.local)) {
            self.refresh_formats();
        }
    }

    /// Dibuja y muestra un frame. `tick` es el vblank que lo disparó.
    fn frame(&mut self, tick: Option<FrameTick>) {
        let rendered_at = clock::mono();
        // Desde aquí, quien lea dónde está el puntero hace que cada movimiento
        // pinte.
        self.n.input.mouse.open();
        self.refresh_time();
        self.renew_day();
        let shelf_visible = self.n.expanded && !self.n.planner_open && self.n.view.page == PageKind::Shelf;
        if shelf_visible && !self.n.shelf_visible {
            self.refresh_shelf();
        }
        self.n.shelf_visible = shelf_visible;
        // Antes de pintar: al abrirse, su primer frame ya trae lo que se sabe.
        self.watch_resources();
        // Antes de tocar nada de la GPU: puede haberla perdido otro notch.
        self.n.gfx.sync_gpu();
        // La ventana crece o encoge justo antes de un frame entero, nunca
        // entre dos (D62).
        self.layout_surface();
        // El frame se marca con el vblank tras el que se mostrará, así cada
        // paso de animación es un número entero de periodos de refresco.
        let period = tick.map_or_else(|| self.n.clock.period(), |t| t.period);
        let anim_t = tick.map_or(rendered_at, |t| t.vblank + t.period).max(self.n.last_frame_t);
        let resumed = tick.is_some_and(|t| t.resumed) || self.n.last_frame_t == 0.0;
        // Al salir del reposo, un movimiento avanza un refresco, no todo el
        // tiempo que el reloj estuvo parado.
        let mut dt = if resumed { period } else { anim_t - self.n.last_frame_t };
        self.n.last_frame_t = anim_t;
        self.st.now = self.st.now.max(anim_t);
        self.st.calm = self.calm();
        let now = self.st.now;

        let showing_hud = self.fullscreen_hud_here();
        let was_visible = self.n.hud_progress > 0.0;
        let can_fade = self.n.fullscreen && !self.n.away && !self.locked && self.st.settings.fullscreen_hud;
        let step = dt.clamp(0.0, 0.05) as f32;
        self.n.hud_progress = if !can_fade {
            0.0
        } else if showing_hud {
            (self.n.hud_progress + step / 0.19).min(1.0)
        } else {
            (self.n.hud_progress - step / 0.15).max(0.0)
        };
        let progress = self.n.hud_progress;
        let hud_visible = showing_hud || progress > 0.0;
        if was_visible && !hud_visible && std::mem::take(&mut self.n.hud_sampled) {
            self.n.gfx.forget_frozen_glass();
        }
        if was_visible && !hud_visible && self.n.hidden() {
            self.hide_window();
            self.n.mode = Mode::Closed;
            self.n.island.snap(self.geom_for(&Mode::Closed));
        }
        // Keep the last level during dismissal. A new key press reverses the fade.
        let target = if hud_visible && !showing_hud {
            self.n.mode.clone()
        } else {
            self.target_mode()
        };
        if hud_visible {
            self.n.outgoing = None;
            self.n.mode = target.clone();
            self.n.island.snap(self.geom_for(&target));
        }
        // Los movimientos que no pintaron dejan un hueco: lo que empiece a
        // moverse en este frame avanza un refresco, no todo el hueco.
        let mut retarget = std::mem::take(&mut self.n.skipped);
        if retarget {
            self.st.ui.resume_from(now - period);
        }
        if target != self.n.mode {
            let new_content = activities::content_key(&target) != activities::content_key(&self.n.mode);
            // Un cambio que se da la vuelta a medio fundido (el puntero volvió
            // mientras el notch cerraba): el contenido que vuelve es el que aún
            // se está yendo, y reaparece desde donde está, no desde cero.
            let back = self
                .n
                .outgoing
                .as_ref()
                .filter(|o| new_content && activities::content_key(&o.0) == activities::content_key(&target))
                .map(|(_, t0, _, from)| from * outgoing_left(now - t0));
            if new_content {
                self.n.outgoing = Some((self.n.mode.clone(), now, self.n.island.target(), self.n.island.content_alpha()));
            }
            self.n.island.set_target(self.geom_for(&target), now, new_content);
            if let Some(a) = back {
                self.n.island.resume_content(a);
            }
            // Un título largo se desplaza otra vez al abrir su página (D248).
            if new_content && matches!(target, Mode::Open(PageKind::Music) | Mode::Lyrics) {
                self.st.ui.music.titles.restart();
            }
            self.n.mode = target;
            retarget = true;
        } else {
            // El tamaño puede cambiar dentro de un modo (la elevación del hover).
            let g = self.geom_for(&self.n.mode);
            if g != self.n.island.target() {
                self.n.island.set_target(g, now, false);
                retarget = true;
            }
        }
        // Un movimiento que empieza en este frame avanza un refresco, aunque el
        // frame anterior fuera uno ambiental más lento.
        if retarget {
            dt = dt.min(period);
        }
        let dt = dt.clamp(0.0, 0.05) as f32;
        self.n.island.step(dt, now);

        let scale = self.n.gfx.scale();
        let (sw, sh) = (self.n.surface.w, self.n.surface.h);
        let body = self.n.island.body_rect_at(self.n.cx);
        let canvas_r = self.n.island.canvas_rect_at(self.n.cx);
        let geom = self.n.island.current();
        let shoulder = self.shoulder(geom.r);
        let content_alpha = self.n.island.content_alpha();
        // Limpiar lo que el notch cubría el frame anterior y este.
        let canvas_px = px_rect(canvas_r, scale, 1, sw, sh);
        let full = RECT {
            left: 0,
            top: 0,
            right: sw,
            bottom: sh,
        };
        let dirty = px_union(self.n.prev_canvas_px.unwrap_or(full), canvas_px);
        self.n.prev_canvas_px = Some(canvas_px);
        // Los botones de este frame; si no llega a empezar, siguen los del
        // último que se vio (D80).
        let mut hits = std::mem::take(&mut self.n.hits);

        // El contenido se enmascara a la silueta solo mientras el contorno o el
        // contenido se mueven. En reposo todo cabe dentro del cuerpo, y
        // ahorrarse la capa mantiene baratos los frames ambientales.
        let morphing = !self.n.island.settled() || self.n.outgoing.is_some();
        let mode = self.n.mode.clone();
        // Las páginas se disponen a su tamaño final, centradas en el contorno en
        // movimiento, así la cabecera y el cuerpo no se deslizan con los bordes:
        // el contorno los va descubriendo.
        let lay = match mode {
            Mode::Open(_) | Mode::Lyrics | Mode::Planner => {
                let tgt = self.n.island.target();
                Rect::new(body.center().x - tgt.w / 2.0, body.y, tgt.w, tgt.h)
            }
            _ => body,
        };
        let mut wheel_left = 0.0;
        // Cristal (D113): la copia de la pantalla en marcha solo con el
        // Esmerilado o el Líquido, el notch a la vista y la GPU de verdad
        // dibujando (ni software ni WARP); el cristal se dibuja antes de
        // empezar el frame. Sin él, el ahumado. Se dibuja con los ajustes del
        // cristal, o con los que se arrastran en Ajustes (D133). Con la skin
        // de Rusty Files, su estilo y su cristal (D157).
        let style = self.style();
        let tuning = notchi_core::glass::tuning_for(style);
        let prefs = self.glass_prefs();
        // Sin nadie que lo vea, se queda el cristal que había (A413).
        let out = (self.n.hidden() && !hud_visible) || self.locked;
        // Otro estilo con la mascota dormida: el cristal vuelve lo justo para
        // dibujar el suyo, y se congela ese.
        let was = self.n.drawn_style.replace(style);
        let restyled = was.is_some_and(|s| s != style);
        if restyled && !out && was.is_some_and(|s| notchi_core::glass::tuning_for(s).is_none()) {
            // De un estilo sin cristal a uno: el de antes hasta que llegue.
            self.n.first_glass = Default::default();
            self.n.held = Some(self.n.gfx.look());
        }
        self.n.glass_due = (self.n.glass_due || restyled) && tuning.is_some() && self.n.gfx.glass_coming();
        let left = out && restyled || !out && self.n.first_glass.fresh() && !self.glass_running();
        if tuning.is_none() || (left && !self.n.hud_sampled) || (hud_visible && ((!was_visible && !self.n.hud_sampled) || restyled)) {
            self.n.gfx.forget_frozen_glass();
        }
        let glass_live = self.glass_live();
        if glass_live {
            // Si la GPU se soltó en reposo (otro estilo, o escondido), vuelve:
            // sin ella no hay cristal.
            self.n.gfx.wake();
        } else if self.glass_running() {
            // Reposo largo (O23): el último cristal se guarda en memoria antes
            // de parar la copia; se sigue viendo, también por software.
            self.n.gfx.freeze_glass(canvas_px);
        }
        let copy_on = glass_live && self.n.gfx.real_gpu();
        let window_px = RECT {
            left: self.n.surface.x,
            top: self.n.surface.y,
            right: self.n.surface.x + sw,
            bottom: self.n.surface.y + sh,
        };
        let copy_from = self.copy_from().filter(|_| copy_on);
        self.n
            .glass
            .sync(copy_from, &self.sink, self.n.monitor.handle, window_px, &mut self.n.gfx);
        self.n.glass.set_pace(&prefs, self.n.expanded, !self.n.island.settled());
        let mut glass_fading = false;
        let mut glass_flip_due = None;
        let mut glass_marked = false;
        // La placa de los puntos de página, solo sobre un cristal vivo (D613).
        self.n.view.plate = 0.0;
        // Al cerrar, la página que se funde la conserva hasta irse.
        let paged = |m: &Mode| matches!(m, Mode::Open(_) | Mode::Lyrics);
        let page = if paged(&mode) {
            Some(lay)
        } else {
            let old = self.n.outgoing.as_ref().filter(|o| paged(&o.0)).map(|o| o.2);
            old.map(|g| Rect::new(body.center().x - g.w / 2.0, body.y, g.w, g.h))
        };
        let foot = page.map(|page| {
            let pages = pages::enabled_pages(&self.st.settings, self.n.view.without);
            pages::header::foot(page, pages.len())
        });
        let settled = crate::glass::Settled {
            body: self.n.island.target_rect_at(self.n.cx),
            open: self.n.expanded,
            foot,
        };
        let glass_ready = match tuning.filter(|_| copy_on) {
            Some(t) => match self
                .n
                .glass
                .frame(body, geom.r, shoulder, scale, &prefs, t, &settled, now, dt, &mut self.n.gfx)
            {
                Some(g) => {
                    glass_fading = g.fading;
                    glass_flip_due = g.flip_due;
                    glass_marked = g.params.probe;
                    self.n.glass_dark_ink = g.dark_ink;
                    self.n.view.plate = g.plate;
                    self.n.gfx.prepare_glass(&g.params, canvas_px)
                }
                None => false,
            },
            None => false,
        };
        // El estilo elegido pinta el fondo, la tinta y el borde (D112). El
        // cristal claro (y el congelado mientras era claro) pinta con la tinta
        // oscura (D133); sin cristal, el ahumado con la blanca.
        // Al despertar el notch ya crece, y el primer cristal vivo tarda en
        // llegar: hasta entonces, el congelado a su medida (D528).
        if hud_visible && glass_ready {
            self.n.hud_sampled = self.n.gfx.freeze_glass(canvas_px);
            pinfo!("fullscreen HUD: {:?}, glass cached={}", style, self.n.hud_sampled);
            self.n.glass.stop(&mut self.n.gfx);
            glass_fading = false;
            glass_flip_due = None;
        }
        let waking = (glass_live && !hud_visible).then_some(body);
        let frozen_shown = !glass_ready && self.n.gfx.has_frozen_glass(canvas_px, waking.is_some());
        let glass_was_due = self.n.glass_due;
        self.n.glass_seen = false;
        if glass_ready && !hud_visible {
            self.glass_arrived();
        }
        // Sin ninguno que enseñar y con el primero al llegar, el notch no se
        // pinta: ni un instante ahumado (A413).
        let coming = tuning.is_some() && self.n.gfx.glass_coming();
        // Keep the window transparent so the capture backend can start before
        // the first visible frame. Never delay solid styles or unavailable glass.
        let waiting_hud = if showing_hud && !was_visible && coming && glass_live && !glass_ready && !frozen_shown {
            now - *self.n.hud_wait_since.get_or_insert(now) < 0.30
        } else {
            self.n.hud_wait_since = None;
            false
        };
        if waiting_hud {
            self.n.hud_progress = 0.0;
        }
        let waits = if out {
            coming && !frozen_shown
        } else {
            let due = self.n.first_glass.waits(coming && glass_live, glass_ready || frozen_shown, now);
            glass_flip_due = glass_flip_due.or(due);
            due.is_some()
        };
        self.n.held = self.n.held.filter(|_| waits && !out);
        let unseen = waits && self.n.held.is_none();
        let dark_ink = ink_is_dark(self.n.glass_dark_ink, glass_ready, frozen_shown);
        // La skin propia cambia el `Look` del estilo (D180); el cristal claro
        // sigue con su tinta oscura.
        let look = self.painted.frame_look(dark_ink, glass_ready || frozen_shown);
        let hud_veil = self.painted.frame_veil(dark_ink);
        self.n.gfx.set_look(if hud_visible { look } else { self.n.held.unwrap_or(look) });
        // Un cambio de lado que espera, o el primer cristal: un frame cuando
        // venza, no un ritmo.
        if let Some(due) = glass_flip_due {
            let ms = ((due - now) * 1000.0).ceil().max(1.0) as u32;
            self.arm(TIMER_GLASS_FLIP, ms);
        }
        let mut drawn = false;
        let (repaint, anim, focus, ui_live, live_fps) = match self.n.gfx.begin(dirty) {
            Ok(mut canvas) if waiting_hud => {
                hits.clear();
                canvas.blank();
                drawn = true;
                (false, false, None, false, None)
            }
            Ok(mut canvas) if hud_visible => {
                hits.clear();
                self.n.view.closed_seen = [closed_layout::Piece::Nothing; 3];
                let calm = self.st.calm;
                let mut paint = |c: &mut Canvas| {
                    let mut edge = notch_segments(body, geom.r, shoulder);
                    let glass = if glass_ready {
                        c.glass(canvas_r)
                    } else {
                        frozen_shown && c.frozen_glass(canvas_px, None)
                    };
                    if !glass {
                        c.path(&edge, Some(palette::ISLAND), None);
                    } else if let Some(veil) = hud_veil {
                        c.unthemed(|c| c.path(&edge, Some(veil), None));
                    }
                    // Follow both shoulders, omitting only the horizontal screen edge.
                    edge.pop();
                    let look = c.look();
                    if look.border_w > 0.0 {
                        c.path(&edge, None, Some((look.border, look.border_w)));
                    }
                    draw_content(c, &mut self.n.input, &mut hits, &mut self.st, &mut self.n.view, &mode, body, now)
                };
                let result = if progress < 1.0 {
                    let alpha = progress * progress * (3.0 - 2.0 * progress);
                    let size = if calm { 1.0 } else { 0.80 + 0.20 * alpha };
                    let xf = scale_about(Point::new(body.center().x, 0.0), size);
                    canvas.layered_in(None, canvas_r, alpha, xf, paint)
                } else {
                    paint(&mut canvas)
                };
                drawn = true;
                result
            }
            Ok(mut canvas) => {
                hits.clear();
                if self.n.expanded && !canvas.on_gpu() {
                    // Margen de clics casi invisible: un borde tolerante para el
                    // panel abierto. (El renderer GPU lo lleva en su máscara.)
                    // Fuera del tema: con una skin de fondo al 0 % (D180) el
                    // tema lo dejaría sin alfa.
                    canvas.unthemed(|c| c.fill_rect(canvas_r, Color::black(1.0 / 255.0)));
                }
                // Con el cristal listo, su textura; si no (otro estilo, o el
                // cristal sin copia ni sombreador), el cuerpo con el `Look` del
                // estilo: el Esmerilado y el Líquido se ven entonces como el
                // Ahumado, nunca en blanco (D113).
                let glassy = if glass_ready {
                    canvas.glass(canvas_r)
                } else {
                    canvas.frozen_glass(canvas_px, waking)
                };
                if !glassy {
                    paint_body(&mut canvas, body, geom.r, shoulder);
                } else if let Some(veil) = self.painted.frame_veil(dark_ink) {
                    paint_veil(
                        &mut canvas,
                        body,
                        geom.r,
                        shoulder,
                        veil,
                        probe_rect(body, scale, glass_ready && glass_marked),
                    );
                }

                // El contenido escala sobre el centro superior, de donde cuelga el notch.
                let pivot = Point::new(body.center().x, body.y);
                // Mientras cambia de forma, lo que se va y lo que entra se
                // recortan a la silueta del notch, cada uno en su capa.
                let segs;
                let outline = if morphing {
                    canvas.clip(body);
                    segs = notch_segments(body, geom.r, shoulder);
                    Some(&segs[..])
                } else {
                    None
                };

                // Contenido saliente: dispuesto a su tamaño (viejo), centrado,
                // encogiendo con el contorno en vez de recortarse, y fundiéndose
                // con un smoothstep. Una sola capa, así encoge como una imagen.
                if let Some((m, t0, g, from)) = self.n.outgoing.clone() {
                    if now - t0 >= OUTGOING_FADE {
                        self.n.outgoing = None;
                    } else {
                        let old_body = Rect::new(body.center().x - g.w / 2.0, body.y, g.w, g.h);
                        let alpha = from * outgoing_left(now - t0);
                        let shrink = (geom.w / g.w.max(1.0)).clamp(GHOST_MIN_SCALE, 1.0);
                        let xf = scale_about(pivot, shrink);
                        let (st, view) = (&mut self.st, &mut self.n.view);
                        canvas.layered_in(outline, old_body, alpha, xf, |c| {
                            let mut ghost_input = Input::default();
                            let mut ghost_hits = Vec::new();
                            let mut ghost = Ui::new(c, &mut ghost_input, &mut ghost_hits, now);
                            draw_mode(&mut ghost, st, view, &m, old_body);
                        });
                    }
                }

                // Lo que se ve del notch cerrado lo apunta su dibujo, si toca.
                self.n.view.closed_seen = [closed_layout::Piece::Nothing; 3];
                // El contenido entrante se asienta desde el borde mientras aparece,
                // como una capa, para que su texto no se re-hinte cada frame.
                // Con el movimiento reducido, solo el fundido (D181).
                let (from, drop) = if self.st.calm {
                    (1.0, 0.0)
                } else {
                    (CONTENT_SCALE_FROM, CONTENT_DROP)
                };
                let out = if morphing || content_alpha < 1.0 {
                    let grow = scale_about(pivot, from + (1.0 - from) * content_alpha);
                    let xf = grow * windows::Foundation::Numerics::Matrix3x2::translation(0.0, -drop * (1.0 - content_alpha));
                    let (input, st, view) = (&mut self.n.input, &mut self.st, &mut self.n.view);
                    canvas.layered_in(outline, union_rect(lay, body), content_alpha, xf, |c| {
                        draw_content(c, input, &mut hits, st, view, &mode, lay, now)
                    })
                } else {
                    draw_content(
                        &mut canvas,
                        &mut self.n.input,
                        &mut hits,
                        &mut self.st,
                        &mut self.n.view,
                        &mode,
                        lay,
                        now,
                    )
                };
                wheel_left = self.n.input.wheel;
                if morphing {
                    canvas.unclip();
                }
                if unseen {
                    canvas.blank();
                }
                drawn = true;
                out
            }
            Err(e) => {
                pwarn!("begin frame failed: {e}");
                (false, false, None, false, None)
            }
        };
        let mut seen = drawn;
        if drawn {
            if let Err(e) = self.n.gfx.end() {
                pwarn!("EndDraw failed: {e}");
                seen = false;
            }
        } else {
            // Lo que se vio no es este lienzo: el próximo frame limpia toda la
            // superficie (D80).
            self.n.prev_canvas_px = None;
        }
        self.n.hits = hits;
        // Lo que copió o cortó un campo, al portapapeles (D55); el cursor,
        // para la ventana de composición del IME (D56).
        if let Some(t) = self.n.input.copy_out.take() {
            services::clipboard::set_text(self.helper, &t);
        }
        self.n.ime_caret = self.n.input.caret_rect.take();

        // La rueda que nadie consumió cambia de página: una por muesca entera,
        // con un pequeño enfriamiento para que los touchpads no se disparen.
        // Con la letra desplegada también: es la página Música (D117).
        if let Some(p) = wheel_page(&self.n.mode) {
            if wheel_left != 0.0 {
                if now - self.n.wheel_t > 0.25 || wheel_left.signum() != self.n.wheel_acc.signum() {
                    self.n.wheel_acc = 0.0;
                }
                self.n.wheel_t = now;
                self.n.wheel_acc += wheel_left;
                if self.n.wheel_acc.abs() >= 1.0 && now - self.n.page_switch_t > 0.3 {
                    let without = self.n.view.without;
                    let next = if self.n.wheel_acc < 0.0 {
                        p.next_on(&self.st.settings, without)
                    } else {
                        p.prev_on(&self.st.settings, without)
                    };
                    self.st.cmds.push(Command::SetPage(next));
                    self.n.wheel_acc = 0.0;
                    self.n.page_switch_t = now;
                }
            }
        }
        self.n.input.end_frame();

        // Presentar, solo lo que se dibujó: un frame que no pudo empezar no se
        // presenta ni cambia la máscara (D80). Un cambio de renderer deja el
        // contenido del otro en el bitmap de la ventana: enviar la máscara
        // entera y redibujar todo.
        let mut renderer_changed = false;
        let mut handing_over = false;
        if drawn {
            renderer_changed = self.n.gfx.take_renderer_changed();
            let (x, y) = (self.n.surface.x, self.n.surface.y);
            if let Err(e) = self.n.gfx.present(x, y) {
                pwarn!("present failed: {e}");
                seen = false;
            }
            renderer_changed |= self.n.gfx.take_renderer_changed();
            if renderer_changed {
                self.n.mask = None;
                self.n.prev_canvas_px = None;
            }
            // El relevo a la GPU tarda unos frames, con nada más moviéndose (D529).
            handing_over = self.n.gfx.handing_over();
            if self.n.gfx.needs_hit_mask() {
                self.update_hit_mask(now);
            }
        }
        if drawn && !self.n.shown && !out {
            self.n.shown = true;
            unsafe {
                let _ = ShowWindow(self.n.hwnd, SW_SHOWNOACTIVATE);
                let _ = SetWindowPos(self.n.hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
            self.n.gfx.set_shown(true);
        }
        self.n.glass.follow(&self.sink, &self.n.gfx);
        self.n.drawn_as = self.draws_as();
        if !seen {
            self.n.input.mouse.forget();
        }

        match focus {
            Some(true) => self.focus_text("a text field"),
            Some(false) => self.blur_text(),
            None => {}
        }
        // Un comando puede cambiar lo que el siguiente frame muestra (otra
        // página): ese frame tiene que llegar aunque nada más se mueva.
        let had_cmds = !self.st.cmds.is_empty();
        self.run_commands();
        if self.n.blur_on_release && !self.n.input.down {
            self.n.blur_on_release = false;
            if !self.n.planner_open {
                self.blur_text();
            }
        }
        self.schedule_pomodoro();
        self.schedule_closed_tick();
        // Las piezas que acaban de salir, o de irse.
        self.watch_resources();
        self.watch_desktops();

        // Decidir si el reloj de frames sigue. El movimiento real va a la
        // frecuencia completa; el ambiental (ecualizador) cada n refrescos.
        // Movimiento de verdad: ni los frames por cambiar de renderer ni
        // los ambientales (`ui_live`, el ecualizador) cuentan.
        let motion = (hud_visible && (!showing_hud || progress < 1.0))
            || !self.n.island.settled()
            || anim
            || repaint
            || had_cmds
            || self.n.outgoing.is_some()
            || glass_fading;
        // El frame que congela el cristal recién dibujado con la mascota dormida.
        let settling = glass_was_due && !self.n.glass_due;
        let moving = motion || renderer_changed || handing_over || settling;
        // Ambiental: la barra de progreso abierta a ~30 fps, el ecualizador
        // cerrado a ~8 fps (D39).
        let hz = self.n.clock.nominal_hz();
        let ambient_fps = live_fps.unwrap_or_else(|| ambient_fps(self.n.expanded, self.st.mascot.is_some(), hz));
        self.n.clock.set_divisor(if moving { 1 } else { ambient_divisor(hz, ambient_fps) });
        if self.n.last_motion {
            // Lo que se movía pudo acabar a mitad de este frame, con algo ya
            // pintado con su penúltimo valor (el volumen de un vídeo): el
            // siguiente movimiento lo deja como toca.
            self.n.input.mouse.forget();
        }
        if self.glass_live() || self.counts_in_view() {
            // Avanzan solos sin pedir frames ambientales: el cristal con lo
            // que tiene detrás, el aro y las cuentas con su temporizador. Con
            // ellos a la vista cada movimiento pinta (D606).
            self.n.input.mouse.forget();
        }
        self.n.last_motion = motion;
        self.n.clock.set_active(clock_active(moving, ui_live, self.n.hidden()));
        // Algo se mueve: el siguiente frame vuelve al GPU si estaba soltado.
        // Quieto y cerrado: el GPU se suelta pasado `GOODBYE_MS`, si ningún otro
        // notch lo usa; los frames sueltos (cambio de minuto) o ambientales no
        // tocan el plazo.
        if motion {
            // La GPU vuelve con lo que el usuario abre o señala; un HUD, un
            // aviso o la mascota del notch cerrado se animan con el renderer
            // que ya esté activo (O11): recrearla cuesta 60-120 ms y ~30 MB.
            if gpu_wanted_for_motion(self.n.expanded, self.n.hovering, self.n.planner_open) {
                self.n.gfx.wake();
            }
            if self.n.gfx.wants_gpu() {
                let news = self.gpu.uses(self.n.hwnd);
                self.gpu_goodbye(news);
            }
        } else if (self.n.gfx.gpu_active() || self.n.gfx.gave_up())
            && !self.gpu.leaving()
            && gpu_idle_due(&self.n.mode, true, self.glass_live())
        {
            let news = self.gpu.rests(self.n.hwnd);
            self.gpu_goodbye(news);
        }
        self.leave_unused_gpu();
        // Cerrado el planificador y asentado el contorno, la ventana vuelve a
        // su tamaño de siempre en el frame siguiente (D62).
        if self.n.big_surface && !keep_big_surface(self.n.planner_open, self.n.island.settled()) {
            self.n.big_surface = false;
            self.request_frame();
        }
    }

    /// Este notch se quedó sin ventana visual (D332): el dispositivo que pidió
    /// no lo va a usar, y se suelta si tampoco lo usa otro.
    fn leave_unused_gpu(&mut self) {
        if self.n.gfx.without_visual() && self.gpu.touched() && !self.gpu.leaving() {
            let news = self.gpu.rests(self.n.hwnd);
            self.gpu_goodbye(news);
        }
    }

    /// Pone o quita el plazo para soltar la GPU, que es uno para todos.
    fn gpu_goodbye(&self, news: Option<Goodbye>) {
        match news {
            Some(Goodbye::In(ms)) => self.arm(TIMER_GPU_IDLE, ms),
            Some(Goodbye::Cancelled) => self.disarm(TIMER_GPU_IDLE),
            None => {}
        }
    }

    /// Renderer GPU: mantener la máscara de clics invisible sobre el notch.
    /// Mientras el contorno se mueve lo sigue a [`MASK_INTERVAL`]; en reposo
    /// coincide exactamente.
    fn update_hit_mask(&mut self, now: f64) {
        let mask = self.hit_mask();
        let due = match &self.n.mask {
            None => true,
            Some((m, at)) => *m != mask && (self.n.island.settled() || now - at >= MASK_INTERVAL),
        };
        if !due {
            return;
        }
        let prev = self.n.mask.map(|(m, _)| m);
        match self.n.gfx.push_hit_mask(self.n.surface.x, self.n.surface.y, &mask, prev.as_ref()) {
            Ok(()) => self.n.mask = Some((mask, now)),
            Err(e) => {
                pwarn!("hit mask update failed: {e}");
                self.n.mask = None;
            }
        }
    }

    /// Apunta `n` ahora en el contador `id`, poda lo viejo y guarda (con
    /// debounce). El log no dice el nombre de los del usuario.
    fn count(&mut self, id: u32, n: u32) {
        let Some(c) = self.st.settings.counter(id) else {
            return;
        };
        let now = clock::local_now();
        let log = &mut self.st.store.counts;
        let before = counter::today(log, id, &now);
        counter::add(log, counter::Entry { at: now, n, of: id }, &now);
        let after = counter::today(log, id, &now);
        let ml = if c.is_water() { " ml" } else { "" };
        pinfo!("{}: +{n}{ml} ({after} of {} today)", counter_log_name(id), c.goal);
        self.store_changed();
        self.reminders.clear(id);
        if self.peek == Some(PeekKind::Counter(id)) {
            self.end_peek();
        }
        // Las reglas solo hablan del agua (D186, D194).
        if c.is_water() {
            self.trigger(Trigger::Drank);
            if before < c.goal && after >= c.goal {
                self.trigger(Trigger::WaterGoal);
            }
        }
        // Un contador se ve también en los notches cerrados, lo apunte un clic
        // o una regla.
        self.request_frames();
    }

    /// Las tareas a las que toca avisar ("Time's up", D70, D75): se apunta
    /// el aviso en la tarea (un reinicio no lo repite) y sale, o espera su
    /// turno si el notch está abierto o ya se ve otro aviso.
    fn check_tasks(&mut self) {
        // Sin la página To-do o sin sus avisos no hay "Time's up" (D105);
        // una regla puede querer saber que venció, sin aviso.
        let alerts = self.st.settings.todo.alerts;
        if !(self.st.settings.pages.todo && (alerts || self.listens(Trigger::TaskDue))) {
            return;
        }
        let now = clock::local_now();
        let lead = self.st.settings.todo.lead_minutes();
        let due = self.st.store.todo.take_alerts(&now, lead);
        if due.is_empty() {
            return;
        }
        // Una regla quiere saber que venció, no cada aviso de los que lleva.
        let last = due.iter().any(|a| a.last);
        for alert in due {
            pinfo!("todo: alert #{}", alert.id);
            if alerts {
                self.offer_task(alert);
            }
        }
        self.store_changed();
        if last {
            self.trigger(Trigger::TaskDue);
        }
    }

    /// Muestra el aviso ya, o lo pone en la cola.
    fn offer_task(&mut self, alert: notchi_core::todo::TaskAlert) {
        if self.alert_must_wait() {
            self.task_alerts.push(alert, true);
        } else {
            self.show_peek(PeekKind::Task(alert.id), true);
        }
    }

    /// Con el notch cerrado y libre, el siguiente aviso que espera: primero
    /// las tareas cuyo aviso siga valiendo (abiertas y con el mismo día y hora;
    /// D76), después el agua si aún hace falta (D75).
    fn show_next_alert(&mut self) {
        if self.alert_must_wait() {
            return;
        }
        // La bienvenida y el aspecto nuevo tampoco interrumpen a Windows en
        // silencio aunque los avisos no lo sigan (D182), ni salen encima de
        // las novedades (D200). Lo que no se guarda, igual, y va el primero
        // (D390).
        let guide = self.news_due.is_some() || self.settings_win.as_ref().is_some_and(|w| w.guiding());
        if self.notice_waits() && !guide && !services::fullscreen::windows_quiet() {
            if let Some(cause) = self.unsaved.due() {
                pinfo!("peek: unsaved ({})", cause.name());
                self.unsaved.told(cause);
                return self.show_peek(PeekKind::Unsaved(cause), false);
            }
            if std::mem::take(&mut self.autostart_refused) {
                pinfo!("peek: autostart refused");
                return self.show_peek(PeekKind::AutostartRefused, false);
            }
            if let Some(kind) = self.offer.take() {
                pinfo!("peek: {}", system_log_name(&kind));
                if kind == PeekKind::NewLook {
                    self.st.settings.look_offered = welcome::LOOK_VERSION;
                    self.save_settings();
                }
                return self.show_peek(kind, false);
            }
        }
        let now = clock::local_now();
        let (s, counts) = (&self.st.settings, &self.st.store.counts);
        let wanted = |id, last| s.reminder(id, &now, counts, last, counter::reminder_still_wanted);
        let todo = &self.st.store.todo;
        let lead = self.st.settings.todo.lead_minutes();
        let still_valid = |a: &_| todo.alert_pending(a, lead);
        match next_alert(&mut self.task_alerts, &mut self.reminders, still_valid, wanted) {
            Some(Alert::Task { id, sound }) => self.show_peek(PeekKind::Task(id), sound),
            Some(Alert::Counter { id, sound }) => {
                // Cuenta desde que se ve, no desde que venció.
                self.reminders.seen(id, now);
                self.show_peek(PeekKind::Counter(id), sound);
            }
            None => {}
        }
    }

    /// Aplica una orden sobre las tareas y guarda con el debounce de 500 ms
    /// (spec 6.2). El log dice qué se hizo y con qué id, nunca el título ni
    /// la nota (D60); las ediciones, que llegan con cada tecla, no se anotan.
    fn todo_cmd(&mut self, c: TodoCmd) {
        let now = clock::local_now();
        // Done o Snooze sobre una tarea cuyo aviso se ve: se va y sale el siguiente.
        // Si esperaba en la cola, tampoco sale ya.
        let mut peek_done = None;
        let (lead, list) = (self.st.settings.todo.lead_minutes(), self.st.settings.todo.default_list);
        let todo = &mut self.st.store.todo;
        let (changed, note) = match c {
            TodoCmd::Add { title, date, filter } => match todo.add_in(&title, date, now, list) {
                Some(id) => {
                    todo.fit_filter(id, &filter);
                    (true, Some(("added", id)))
                }
                None => {
                    if todo.is_full() {
                        pwarn!("todo: {} open tasks; not adding", todo.open_count());
                    }
                    (false, None)
                }
            },
            TodoCmd::Check(id) => {
                peek_done = Some(id);
                // Su siguiente vez puede tener avisos que ya pasaron (D188).
                (todo.check(id, now) && settle(todo, id, &now, lead), Some(("done", id)))
            }
            TodoCmd::Snooze(id) => {
                peek_done = Some(id);
                let minutes = self.st.settings.todo.snooze_min as i64;
                (todo.snooze_for(id, &now, minutes), Some(("snoozed", id)))
            }
            TodoCmd::SetTitle(id, s) => (todo.set_title(id, &s), None),
            // Un día, una hora, una repetición o un aviso que dejan el aviso en el
            // pasado no avisan (D70); tampoco reabrir una tarea cuya hora ya
            // pasó (D77).
            TodoCmd::Uncheck(id, day) => (todo.uncheck(id, day) && settle(todo, id, &now, lead), Some(("reopened", id))),
            TodoCmd::SetDate(id, d) => (todo.set_date(id, d) && settle(todo, id, &now, lead), None),
            TodoCmd::SetTime(id, t) => (todo.set_time(id, t) && settle(todo, id, &now, lead), None),
            TodoCmd::SetRepeat(id, r) => (todo.set_repeat(id, r, Date::of(&now)) && settle(todo, id, &now, lead), None),
            TodoCmd::SetCustom(id, c) => (todo.set_custom(id, c, Date::of(&now)) && settle(todo, id, &now, lead), None),
            TodoCmd::SetLeads(id, l) => (todo.set_leads(id, l) && settle(todo, id, &now, lead), None),
            TodoCmd::SetPriority(id, p) => (todo.set_priority(id, p), None),
            TodoCmd::SetTags(id, s) => (todo.set_tags(id, &s), None),
            TodoCmd::SetOrder(order) => {
                self.st.settings.todo.order = order;
                self.save_settings();
                self.refresh_settings_window();
                return;
            }
            TodoCmd::SetNote(id, s) => (todo.set_note(id, &s), None),
            TodoCmd::SetList(id, list) => (todo.set_list(id, list), None),
            TodoCmd::Delete(id) => (todo.delete(id), Some(("deleted", id))),
            TodoCmd::AddList { for_task, name } => {
                let color = todo.next_free_color();
                match todo.add_list(&name, color) {
                    Some(list) => {
                        todo.set_list(for_task, list);
                        pinfo!("todo: list added #{list}");
                        // Abre su editor de lista con el nombre a la vista.
                        let p = &mut self.st.ui.planner;
                        p.list_edit = Some(list);
                        p.list_name_buf = name;
                        p.menu = None;
                        (true, None)
                    }
                    None => (false, None),
                }
            }
            TodoCmd::RenameList(list, name) => (todo.rename_list(list, &name), None),
            TodoCmd::RecolorList(list, color) => (todo.recolor_list(list, color), None),
            TodoCmd::DeleteList(list) => {
                let ok = todo.delete_list(list);
                if ok {
                    pinfo!("todo: list deleted #{list}");
                }
                (ok, None)
            }
        };
        if !changed {
            return;
        }
        if let Some((what, id)) = note {
            pinfo!("todo: {what} #{id}");
        }
        self.store_changed();
        if let Some(id) = peek_done {
            self.task_alerts.remove(id);
            if self.peek == Some(PeekKind::Task(id)) {
                self.end_peek();
            }
        }
    }

    /// Aplica una orden de la página Shelf sobre `store.shelf` y guarda con
    /// el debounce de siempre. El log lleva cuentas, nunca rutas ni textos.
    fn shelf_cmd(&mut self, c: ShelfCmd) {
        let shelf = &mut self.st.store.shelf;
        let changed = match c {
            ShelfCmd::Remove(ids) => {
                let n = shelf.remove(&ids);
                if n > 0 {
                    pinfo!("shelf: removed {n}");
                }
                n > 0
            }
            ShelfCmd::Open(id) => {
                if let Some(item) = shelf.get(id) {
                    // "Un clic: mostrarla en su carpeta" (D181).
                    if self.st.settings.shelf_click == notchi_core::settings::ShelfClick::Reveal {
                        shell::reveal(&item.path);
                    } else {
                        shell::open(&item.path);
                    }
                }
                false
            }
            ShelfCmd::WantThumbs(paths) => {
                let px = (notchi_core::shelf_layout::THUMB * self.n.gfx.scale()).ceil() as u32;
                if let Some(first) = paths.first() {
                    let order: Vec<&str> = shelf.items.iter().map(|i| i.path.as_str()).collect();
                    trim_thumbs(&mut self.st.shelf_thumbs, &order, first);
                }
                for p in paths {
                    if !self.st.shelf_thumbs.contains_key(&p) {
                        self.st.shelf_thumbs.insert(p.clone(), None);
                        shelf_worker::request_thumb(p, px, false, self.sink.clone());
                    }
                }
                false
            }
            ShelfCmd::DragOut(ids) => {
                // Uno solo: un segundo empezaría con el botón ya suelto y
                // soltaría otra vez en el destino.
                if !self.pending_deferred.iter().any(|d| matches!(d, Deferred::DragOut(..))) {
                    self.pending_deferred.push(Deferred::DragOut(self.n.hwnd, ids));
                }
                false
            }
            ShelfCmd::Clear => {
                let n = shelf.clear();
                if n > 0 {
                    pinfo!("shelf: cleared");
                }
                n > 0
            }
        };
        if changed {
            self.store_changed();
        }
    }

    /// Los contadores a los que toca recordar (D46): el primero sale si el
    /// notch está libre y los demás esperan su turno; abierto, todos esperan a
    /// que se cierre.
    fn check_counters(&mut self) {
        if !self.st.settings.reminds() {
            return;
        }
        let now = clock::local_now();
        for id in self.st.settings.counter_ids() {
            let last = self.reminders.last(id);
            let counts = &self.st.store.counts;
            if !self.st.settings.reminder(id, &now, counts, last, counter::reminder_due) {
                continue;
            }
            self.reminders.seen(id, now);
            pinfo!("{}: reminder", counter_log_name(id));
            // Con el notch abierto o con otro aviso a la vista, espera (D75).
            if let Some(sound) = self.reminders.due(id, self.alert_must_wait()) {
                self.show_peek(PeekKind::Counter(id), sound);
            }
        }
    }

    /// Lo que suena cambió: el aviso de canción nueva (D179) sale a la vez que
    /// su carátula, o al saberse que no tiene (D615). Solo música que suena, con
    /// título; nunca un vídeo, ni lo que ya sonaba al arrancar (`first`) o al
    /// encender el aviso.
    fn hear_song(&mut self, first: bool) {
        use notchi_core::song_notice::News;
        let Some(m) = self.st.media.as_ref().filter(|m| !m.untitled && !m.title.is_empty()) else {
            return;
        };
        if first || !self.st.settings.alerts.song {
            return self.song_notice.skip(&m.title, &m.artist);
        }
        let ready = m.is_playing() && m.art_known && !m.is_video();
        let news = self.song_notice.hear(&m.title, &m.artist, ready);
        if news == News::Nothing {
            return;
        }
        let (title, artist) = (m.title.clone(), m.artist.clone());
        if news == News::Announce {
            self.offer_system(PeekKind::Song { title, artist });
        } else if matches!(&self.peek, Some(PeekKind::Song { title: t, .. }) if *t == title) {
            // Mismo aviso, con su artista: no vuelve a entrar ni dura más.
            self.peek = Some(PeekKind::Song { title, artist });
        }
    }

    /// Si esperan la bienvenida, el aspecto nuevo, lo que no se guarda o un
    /// "Iniciar con Windows" que no se pudo cambiar.
    fn notice_waits(&self) -> bool {
        self.offer.is_some() || self.autostart_refused || self.unsaved.due().is_some()
    }

    /// Si hay un recordatorio, o algo de lo anterior, esperando.
    fn reminders_waiting(&self) -> bool {
        self.notice_waits() || !self.task_alerts.is_empty() || self.reminders.is_pending()
    }

    /// Lo que se ve ahora con el notch cerrado (spec de avisos y HUDs, 6.1).
    fn showing(&self) -> Showing {
        match (&self.peek, &self.hud) {
            (Some(k), _) if is_reminder(k) => Showing::Reminder,
            (Some(_), _) => Showing::System,
            (None, Some(h)) => Showing::Hud(hud_tag(h)),
            (None, None) => Showing::Nothing,
        }
    }

    /// Un HUD: sale ya (sustituye a un aviso del sistema o a otro HUD), se
    /// reinicia si es del mismo tipo, o se pierde (D88, D92).
    fn offer_hud(&mut self, k: HudKind) {
        if !hud_allowed(&k, &self.st.settings) {
            return;
        }
        let blocked = if fullscreen_hud(&k, &self.st.settings) {
            self.locked || self.any_open() || self.notches().all(|n| n.away)
        } else {
            self.blocked()
        };
        let verdict = arrive(blocked, self.showing(), Incoming::Hud(hud_tag(&k)));
        match verdict {
            Verdict::Show | Verdict::Restart => {
                if self.hud.as_ref() != Some(&k) {
                    pinfo!("hud: {}", hud_log(&k));
                }
                self.dismiss_peek();
                let ms = self.st.settings.alerts.ms(hud_notice(&k));
                self.hud = Some(k);
                self.arm(TIMER_HUD, ms);
                // Mientras sea el mismo, donde salió: no salta con el cursor.
                if verdict == Verdict::Restart {
                    self.request_seen(Seen::Open);
                } else {
                    self.place_alert();
                }
            }
            Verdict::Wait | Verdict::Drop => {}
        }
    }

    /// Lo que dijo `NetWatch`: el aviso si hay noticia, y el temporizador
    /// hasta la próxima comprobación de una pérdida (D95).
    fn net_news(&mut self, news: Option<NetNews>) {
        match self.net.due() {
            Some(t) => {
                let ms = ((t - clock::mono()).max(0.0) * 1000.0).ceil() as u32;
                self.arm(TIMER_NET, ms.max(1));
            }
            None => self.disarm(TIMER_NET),
        }
        if let Some(n) = news {
            let back = matches!(n, NetNews::Back);
            self.offer_system(net_peek(n, self.last_wifi.clone()));
            self.trigger(if back { Trigger::NetBack } else { Trigger::NetLost });
        }
    }

    fn dismiss_hud(&mut self) {
        if self.hud.take().is_some() {
            self.disarm(TIMER_HUD);
            self.alert_gone();
        }
    }

    /// El cristal tiene que estar en marcha: estilo de cristal y el notch a
    /// la vista (D113).
    fn glass_wanted(&self) -> bool {
        // A cold capture may arrive after the entrance animation has finished.
        // Keep it eligible until the first saved frame or the HUD timeout.
        self.glass_allowed(!self.n.hidden() || (self.fullscreen_hud_here() && !self.n.hud_sampled))
    }

    fn glass_allowed(&self, visible: bool) -> bool {
        let s = &self.st.settings;
        notchi_core::glass::glass_wanted(self.style(), visible && !self.locked, self.copy_from().is_some())
            && !s.saver_now(self.on_battery()).glass
    }

    /// De dónde saca el cristal la copia de la pantalla, si puede (D420).
    fn copy_from(&self) -> Option<notchi_core::capture::CopyFrom> {
        notchi_core::capture::copy_from(self.st.settings.hide_in_capture, notchi_core::capture::list_refused())
    }

    /// Si el portátil va con batería (el ahorro con batería, D181).
    fn on_battery(&self) -> bool {
        self.st.on_battery()
    }

    /// Si el movimiento va reducido (D181).
    fn calm(&self) -> bool {
        self.st.settings.reduce_motion.calm(self.win_animations)
    }

    /// Se enchufó o se desenchufó el cargador con algo marcado en el ahorro
    /// con batería: se apaga o vuelve lo marcado, con el evento que ya llega
    /// (sin vigilante; D181). Lo guardado no cambia.
    fn power_source_changed(&mut self, was_on_battery: bool) {
        let before = all_needs(&self.st.settings, was_on_battery, &self.rules.needs);
        pinfo!("battery saver: {}", if self.on_battery() { "on" } else { "off" });
        self.apply_needs(before);
        self.stop_idle_glass();
        self.watch_resources();
        self.check_rest();
        self.request_frames();
        self.refresh_settings_window();
    }

    /// Para al momento el cristal de los notches que ya no lo quieren: sin
    /// copia de la pantalla y otra vez en las capturas (D113).
    fn stop_idle_glass(&mut self) {
        self.for_each_notch(&mut |app| {
            if !app.glass_wanted() {
                app.n.glass.stop(&mut app.n.gfx);
            }
        });
    }

    /// El notch deja de verse: para la copia de la pantalla y guarda el último
    /// cristal, si vale (`Notch::glass_seen`), para enseñarlo al volver hasta
    /// que llega el vivo (A413).
    fn put_glass_away(&mut self) {
        if let Some(area) = self.n.prev_canvas_px.filter(|_| std::mem::take(&mut self.n.glass_seen)) {
            self.n.gfx.freeze_glass(area);
        }
        self.n.first_glass = Default::default();
        self.n.glass.stop(&mut self.n.gfx);
    }

    /// Un frame con el cristal vivo ya está.
    fn glass_arrived(&mut self) {
        self.n.glass_seen = true;
        self.n.glass_due = false;
    }

    /// Ningún notch necesita la GPU, tampoco un cristal quieto.
    fn gpu_idle(&mut self) -> bool {
        let mut idle = true;
        self.for_each_notch(&mut |app| idle &= gpu_idle_due(&app.n.mode, !app.n.last_motion, app.glass_live()));
        idle
    }

    /// El cristal puede dibujar de verdad: lo quiere el estilo, no se rindió
    /// (Escritorio remoto, pantalla girada…) y el sombreador corre aquí. Solo
    /// entonces se queda la GPU en reposo y se copia la pantalla (D116).
    fn glass_running(&self) -> bool {
        self.glass_wanted() && self.n.glass.can_run() && self.n.gfx.glass_available()
    }

    /// El cristal en marcha de verdad: corriendo y fuera del reposo largo.
    /// Con la mascota dormida se queda congelado, sin copia de la pantalla y
    /// sin retener la GPU (O23), salvo que el usuario apague Congelar (D134).
    fn glass_live(&self) -> bool {
        self.glass_running()
            && (self.fullscreen_hud_here()
                || self.n.glass_due
                || !glass_frozen(&self.glass_prefs(), self.st.mascot.as_ref(), clock::mono()))
    }

    /// Los ajustes del cristal elegido, o los que se arrastran en Ajustes
    /// (vista en directo, D133). Sin cristal, los del Líquido (no se usan).
    fn glass_prefs(&self) -> GlassPrefs {
        // Siguiendo el material de Rusty Files, el cristal de su fondo (D157).
        if let Some(glass) = self.painted.glass.filter(|_| self.painted.material_followed) {
            return glass;
        }
        let style = self.st.settings.style;
        self.glass_preview
            .or_else(|| self.st.settings.glass_prefs(style).copied())
            .unwrap_or_else(|| GlassPrefs::defaults(style))
    }

    /// El estilo que se pinta: el del material de Rusty Files si se sigue
    /// (D157, D481); si no, el elegido.
    fn style(&self) -> notchi_core::settings::Style {
        if self.painted.material_followed {
            self.painted.style
        } else {
            self.st.settings.style
        }
    }

    /// Mira otra vez el aspecto de Rusty Files (D157, D383): al arrancar, al
    /// abrir el notch, cuando avisan Windows o el vigilante y al tocar el
    /// interruptor. Suelto no lee nada.
    fn refresh_look(&mut self) {
        let (lang, followed, needed) = (crate::rusty::lang(), self.st.settings.follows_rusty(), self.needs_now());
        if crate::rusty::reread() {
            pinfo!("look: Rusty Files' look.json read");
            // Con "Sistema" y siguiéndolo, Notchi habla el suyo (D403).
            let follows = self.st.settings.follows_rusty();
            if follows != followed || (follows && crate::rusty::lang() != lang) {
                self.reapply_language();
            }
            // Sus partes, que antes no se sabían, vuelven a contar (D482).
            if follows != followed {
                self.apply_needs(needed);
            }
        }
        self.repaint_look();
    }

    /// Rehace lo que se pinta con los ajustes de ahora, el énfasis de Windows
    /// si la skin lo usa y lo último de Rusty Files. Sin hilo ni vigilante. No
    /// toca los ajustes: al dejar de seguir vuelve todo lo del usuario.
    fn repaint_look(&mut self) {
        let accent = if self.st.settings.skin.uses_windows() && !self.simulate {
            crate::addon::windows_accent()
        } else {
            None
        };
        // La ventana abierta pinta la muestra y el aviso de contraste con él.
        if accent != self.windows_accent {
            self.windows_accent = accent;
            if let Some(w) = self.settings_win.as_mut() {
                w.set_windows_accent(accent);
            }
        }
        let s = &self.st.settings;
        let mut painted = crate::rusty::with_look(|look| {
            // Un Rusty Files que no escribe el archivo se sigue como antes, por
            // sus propios ajustes; en una prueba, no: serían los del usuario.
            let old = (look.is_none() && s.follows_rusty() && !self.simulate && !crate::rusty::unknown()).then(crate::addon::rusty_skin);
            rusty_look::paint(s, accent, look, old.as_ref())
        });
        if painted.window_veil.is_some() && !crate::addon::see_through() {
            painted.window_veil = None;
        }
        if painted == self.painted {
            return;
        }
        let was = std::mem::replace(&mut self.painted, painted);
        self.log_look(&was);
        let (accents, style) = (self.painted.skin.accents, self.style());
        self.for_each_notch(&mut |app| app.n.gfx.set_accents(accents));
        if was.font != self.painted.font && !self.gpu.kit.set_family(self.painted.font.as_deref()) {
            pwarn!("look: its font is not installed here; using Notchi's");
        }
        if was.scale != self.painted.scale {
            self.for_each_notch(&mut |app| app.set_dpi(app.n.monitor.dpi));
        }
        if was.style != style || was.material_followed != self.painted.material_followed {
            self.stop_idle_glass();
        }
        self.request_frames();
        if let Some(w) = &mut self.settings_win {
            w.set_look(&self.painted);
        }
    }

    /// Al log, de dónde sale lo que se pinta y qué cambió.
    fn log_look(&self, was: &Painted) {
        let p = &self.painted;
        if !p.followed {
            if was.followed {
                pinfo!("look: Notchi's own");
            } else if p.skin.look != notchi_core::skin::SkinParams::of(p.style).look || p.skin.corners != 1.0 {
                pinfo!("skin: own parameters on {:?}", p.style);
            }
            return;
        }
        pinfo!(
            "look: following Rusty Files, {} {:?}{} with accent {}",
            if p.dark == Some(true) { "dark" } else { "light" },
            p.style,
            match (p.material_followed, p.veil) {
                (false, _) => " of Notchi's own".to_string(),
                (true, Some(v)) => format!(" under #{:06X} at {:.0} %", v.to_hex(), v.a * 100.0),
                (true, None) => String::new(),
            },
            match p.skin.accents.blue {
                Some(c) => format!("#{:06X}", c.to_hex()),
                None => "of its own".to_string(),
            },
        );
        if p.ink_replaced {
            pwarn!("look: its text would not read on its background; using Notchi's");
        }
    }

    /// Saca todos los notches de las capturas, o los devuelve (D117).
    fn leave_all_out(&mut self, out: bool) {
        self.for_each_notch(&mut |app| {
            app.n.gfx.leave_out(By::User, out);
        });
    }

    /// Un notch abierto, en la pantalla que sea, o ninguno a la vista donde
    /// enseñarlo: los recordatorios esperan y lo demás se pierde (D88).
    fn blocked(&self) -> bool {
        blocked_by(self.any_open(), self.all_hidden())
    }

    /// Algo a pantalla completa tapa este notch, o deja de taparlo (spec 6.2,
    /// D93). Al entrar se cierra si estaba abierto, el aviso a la vista pasa a
    /// otro notch o vuelve a su cola y sus ventanas se esconden; al salir se
    /// muestran sin activarse y se ponen encima (lo que esperaba lo saca
    /// `App::hide_where`). Los demás notches no se enteran.
    fn set_fullscreen(&mut self, on: bool) {
        self.n.fullscreen = on;
        if on {
            self.hide_notch();
            // Con otro a la vista, la mascota sigue en él.
            if self.all_hidden() {
                self.leave_rest(RestExit::Fullscreen);
            }
            pinfo!("fullscreen: notch hidden");
            self.fullscreen_rechecks = 0;
            self.arm_fullscreen_recheck();
        } else {
            unsafe {
                let _ = ShowWindow(self.n.hwnd, SW_SHOWNOACTIVATE);
            }
            self.n.gfx.set_shown(true);
            self.n.shown = true;
            self.raise();
            pinfo!("fullscreen: notch shown");
        }
        self.request_frame();
    }

    /// Escucha el portapapeles solo con la página Portapapeles encendida
    /// (D142) o una regla que lo oye (D186): Windows avisa cuando alguien
    /// copia, sin hilo ni sondeo.
    fn sync_clip_listener(&mut self) {
        let want = self.needs_now().clipboard;
        if want != self.clip_listening && services::clipboard::listen(self.helper, want) {
            self.clip_listening = want;
            pinfo!("clipboard: listener {}", if want { "on" } else { "off" });
        }
    }

    /// Alguien copió algo: al historial, salvo lo privado (D142). El log no
    /// dice el texto.
    fn on_clipboard_update(&mut self) {
        if !self.clip_listening {
            return;
        }
        // La regla sabe que se copió algo, no qué: sin la página no se lee.
        self.trigger(Trigger::Copied);
        if !self.st.settings.pages.clipboard {
            return;
        }
        match services::clipboard::read_for_history(self.helper) {
            services::clipboard::HistoryRead::Text(t) => {
                if self.st.clips.add(&t, clock::wall() as i64).is_some() {
                    pdebug!("clipboard: added");
                    if self.open_notch().is_some_and(|n| n.view.page == PageKind::Clipboard) {
                        self.request_seen(Seen::Open);
                    }
                }
            }
            services::clipboard::HistoryRead::Private => pdebug!("clipboard: skipped (private)"),
            services::clipboard::HistoryRead::Nothing => {}
        }
    }

    fn clip_cmd(&mut self, c: ClipCmd) {
        let clips = &mut self.st.clips;
        match c {
            ClipCmd::Copy(id) => {
                if let Some(text) = clips.get(id).map(|c| c.text.clone()) {
                    // Vuelve por WM_CLIPBOARDUPDATE y sube arriba sin repetirse.
                    services::clipboard::set_text(self.helper, &text);
                    pinfo!("clipboard: copied again");
                }
            }
            ClipCmd::Pin(id, on) => {
                if !clips.set_pinned(id, on) {
                    pinfo!("clipboard: pin refused (full)");
                }
            }
            ClipCmd::Remove(id) => clips.remove(id),
            ClipCmd::Clear => {
                clips.clear_unpinned();
                pinfo!("clipboard: cleared");
            }
        }
        self.request_frame();
    }

    /// Con "Guardar el historial", lo escribe en `clipboard.json` (al salir,
    /// al encenderlo y al cerrar la sesión de Windows; nunca por copia).
    fn save_clips(&mut self) {
        if !self.st.settings.keep_clipboard {
            return;
        }
        match serde_json::to_vec(&self.st.clips) {
            Ok(bytes) => self.saver.save(paths::clipboard_path(), bytes),
            Err(e) => pwarn!("clipboard: saving the history failed ({e})"),
        }
    }

    /// Abre la ventana de ajustes, o la trae al frente si ya está (D106).
    fn open_settings(&mut self) {
        self.open_settings_with(true);
    }

    fn open_settings_with(&mut self, focus: bool) {
        self.retry_saves();
        if let Some(w) = &self.settings_win {
            if focus {
                w.bring_to_front();
            }
            return;
        }
        match crate::settings_window::SettingsWindow::open(&self.n.monitor, self.simulate, focus, self.painted.zoom) {
            Ok(mut w) => {
                pinfo!("settings: open");
                w.set_look(&self.painted);
                w.set_skins(self.list_skins(), self.windows_accent);
                self.settings_win = Some(w);
            }
            Err(e) => pwarn!("settings: window not created ({e})"),
        }
    }

    /// Abre la ventana de ajustes en `section` (`--settings=<sección>`, el
    /// engranaje de una página); sin sección, donde estaba.
    fn open_settings_at(&mut self, section: Option<notchi_core::settings_schema::Section>) {
        self.open_settings();
        if let (Some(w), Some(s)) = (self.settings_win.as_mut(), section) {
            w.show_section(s);
        }
    }

    /// Exportar la configuración (D166): los ajustes que se ven, al archivo
    /// elegido. Al log no va la ruta.
    fn export_settings(&mut self, path: &std::path::Path) {
        let settings = shown_settings(&self.st.settings, self.st.autostart);
        let text = notchi_core::settings_edit::export(&settings);
        let msg = match notchi_core::store::write_bytes_atomic(path, text.as_bytes()) {
            Ok(()) => {
                pinfo!("settings: exported");
                notchi_core::t!("Settings exported.").to_string()
            }
            Err(e) => {
                pwarn!("settings: export failed ({:?})", e.kind());
                notchi_core::t!("The file couldn't be saved.").to_string()
            }
        };
        if let Some(w) = self.settings_win.as_mut() {
            w.set_notice(msg, None);
        }
    }

    /// Importar la configuración (D166): si el archivo vale, sus ajustes se
    /// aplican ya y queda "Deshacer"; si no, no cambia nada y lo dice.
    fn import_settings(&mut self, path: &std::path::Path) {
        let before = shown_settings(&self.st.settings, self.st.autostart);
        let read = match std::fs::metadata(path) {
            Ok(m) if m.len() > notchi_core::settings_edit::IMPORT_MAX as u64 => Err(notchi_core::settings_edit::ImportError::TooBig),
            Ok(_) => match std::fs::read(path) {
                Ok(bytes) => notchi_core::settings_edit::import(&bytes, &before),
                Err(_) => Err(notchi_core::settings_edit::ImportError::Broken),
            },
            Err(_) => Err(notchi_core::settings_edit::ImportError::Broken),
        };
        let (msg, undo) = match read {
            Ok(new) => {
                let keys = notchi_core::settings_edit::changed_keys(&before, &new);
                pinfo!("settings: imported ({} changed)", keys.len());
                self.apply_from_window(&before, new);
                let msg = if keys.is_empty() {
                    notchi_core::t!("Imported: it was the same as now.").to_string()
                } else {
                    notchi_core::tf!("Imported: {n} settings changed.", n = keys.len())
                };
                (msg, (!keys.is_empty()).then_some((before, keys)))
            }
            Err(e) => {
                pwarn!("settings: import refused ({e:?})");
                (e.message(), None)
            }
        };
        if let Some(w) = self.settings_win.as_mut() {
            w.set_notice(msg, undo);
        }
    }

    /// Aplica lo que vuelve de la ventana, que enseña "Iniciar con Windows"
    /// como está en la clave Run (`shown`): si no se tocó, lo guardado se queda
    /// como estaba (si no, cambiar otra cosa contaba como contestar a la
    /// pregunta de un complemento; D510) y, si se tocó, la orden sale siempre,
    /// aunque lo guardado ya dijera lo mismo (D182).
    fn apply_from_window(&mut self, shown: &Settings, new: Settings) {
        let (new, order) = settle_autostart(shown, new, &self.st.settings);
        self.apply_settings(new);
        if let Some(on) = order {
            self.st.cmd(Command::SetAutostart(on));
            self.request_frame();
        }
    }

    /// Mis skins (D180): guardar la de ahora, duplicar y eliminar. Son
    /// archivos de menos de 1 KB y se escriben en el hilo de la interfaz,
    /// como la copia de la configuración; al log no van nombres ni rutas.
    /// Lo que pide la ventana sin diálogo: vaciar el Estante o el historial
    /// del portapapeles (D181) o algo de Mis skins.
    fn settings_op(&mut self, req: crate::settings_window::FileRequest) {
        use crate::settings_window::FileRequest;
        let msg = match req {
            FileRequest::ClearShelf => {
                self.shelf_cmd(ShelfCmd::Clear);
                notchi_core::t!("The Shelf is empty. The files are still where they were.")
            }
            FileRequest::ClearClipboard => {
                self.clip_cmd(ClipCmd::Clear);
                notchi_core::t!("The clipboard history is clear.")
            }
            other => return self.skin_op(other),
        };
        if let Some(w) = self.settings_win.as_mut() {
            w.set_notice(msg.to_string(), None);
        }
    }

    fn skin_op(&mut self, req: crate::settings_window::FileRequest) {
        use crate::settings_window::FileRequest;
        use notchi_core::skin::{clean_name, SavedSkin, Skin};
        let ids = crate::skins::ids();
        self.skin_ids.seen(&ids);
        let list = crate::skins::list();
        let find = |id: u32| list.iter().find(|k| k.id == id);
        let full = notchi_core::t!("There are already 100 skins: delete one to make room.").to_string();
        let failed = notchi_core::t!("The skin couldn't be saved.").to_string();
        let mut from = None;
        let msg = match req {
            FileRequest::SaveSkin(over) => match notchi_core::skin::save_target(over, &ids).or_else(|| self.skin_ids.fresh(&ids)) {
                None => full,
                Some(id) => {
                    let k = SavedSkin::from_settings(id, &self.st.settings);
                    match crate::skins::write(&k) {
                        Ok(()) => {
                            pinfo!("skins: saved");
                            from = Some(Some(id));
                            notchi_core::tf!("Saved “{name}”.", name = k.skin.shown_name())
                        }
                        Err(e) => {
                            pwarn!("skins: save failed ({:?})", e.kind());
                            failed
                        }
                    }
                }
            },
            FileRequest::DuplicateSkin(id) => {
                let (Some(k), Some(new_id)) = (find(id), self.skin_ids.fresh(&ids)) else {
                    return self.skins_changed(full, None);
                };
                let name = clean_name(&notchi_core::bidi::plain(&notchi_core::tf!(
                    "{name} (copy)",
                    name = k.skin.shown_name()
                )));
                let copy = SavedSkin {
                    id: new_id,
                    skin: Skin { name, ..k.skin.clone() },
                    ..k.clone()
                };
                match crate::skins::write(&copy) {
                    Ok(()) => {
                        pinfo!("skins: duplicated");
                        notchi_core::tf!("Duplicated “{name}”.", name = k.skin.shown_name())
                    }
                    Err(e) => {
                        pwarn!("skins: duplicate failed ({:?})", e.kind());
                        failed
                    }
                }
            }
            FileRequest::DeleteSkin(id) => {
                let Some(k) = find(id) else { return };
                match crate::skins::delete(id) {
                    Ok(()) => {
                        pinfo!("skins: deleted");
                        // La eliminada deja de ser la de origen: "Guardar" no
                        // pisa otra con su número.
                        let was = self.settings_win.as_ref().and_then(|w| w.skin_from());
                        from = Some(notchi_core::skin::after_delete(was, id));
                        notchi_core::tf!("Deleted “{name}”.", name = k.skin.shown_name())
                    }
                    Err(e) => {
                        pwarn!("skins: delete failed ({:?})", e.kind());
                        notchi_core::t!("The skin couldn't be deleted.").to_string()
                    }
                }
            }
            _ => return,
        };
        self.skins_changed(msg, from);
    }

    /// Tras cambiar Mis skins: lo hecho, la de la que sale la de ahora y la
    /// lista leída otra vez.
    fn skins_changed(&mut self, msg: String, from: Option<Option<u32>>) {
        let accent = self.windows_accent;
        let list = self.list_skins();
        if let Some(w) = self.settings_win.as_mut() {
            w.set_notice(msg, None);
            if let Some(f) = from {
                w.set_skin_from(f);
            }
            w.set_skins(list, accent);
        }
    }

    /// Mis skins leídas de la carpeta, con sus números apuntados.
    fn list_skins(&mut self) -> Vec<notchi_core::skin::SavedSkin> {
        self.skin_ids.seen(&crate::skins::ids());
        crate::skins::list()
    }

    /// Exportar una skin (D180): su archivo, tal cual, donde se elija.
    fn export_skin(&mut self, id: u32, path: &std::path::Path) {
        let Some(k) = crate::skins::list().into_iter().find(|k| k.id == id) else {
            return;
        };
        let msg = match notchi_core::store::write_bytes_atomic(path, &k.to_file()) {
            Ok(()) => {
                pinfo!("skins: exported");
                notchi_core::t!("Skin exported.").to_string()
            }
            Err(e) => {
                pwarn!("skins: export failed ({:?})", e.kind());
                notchi_core::t!("The file couldn't be saved.").to_string()
            }
        };
        self.skins_changed(msg, None);
    }

    /// Importar una skin (D180): entrada hostil. Hasta 64 KB, con su marca,
    /// cada valor acotado y guardada con un número que pone Notchi; se añade
    /// a Mis skins sin aplicarse. Un archivo roto o ajeno no cambia nada y lo
    /// dice.
    fn import_skin(&mut self, path: &std::path::Path) {
        let ids = crate::skins::ids();
        let read = crate::skins::read_capped(path).and_then(|bytes| match self.skin_ids.fresh(&ids) {
            Some(id) => notchi_core::skin::SavedSkin::read(&bytes, id).map(Some),
            None => Ok(None),
        });
        let msg = match read {
            Ok(Some(k)) => match crate::skins::write(&k) {
                Ok(()) => {
                    pinfo!("skins: imported");
                    notchi_core::tf!("Imported “{name}”: it's in My skins.", name = k.skin.shown_name())
                }
                Err(e) => {
                    pwarn!("skins: import failed ({:?})", e.kind());
                    notchi_core::t!("The skin couldn't be saved.").to_string()
                }
            },
            Ok(None) => notchi_core::t!("There are already 100 skins: delete one to make room.").to_string(),
            Err(e) => {
                pwarn!("skins: import refused ({e:?})");
                e.message()
            }
        };
        self.skins_changed(msg, None);
    }

    /// Los mensajes de la ventana de ajustes. La pinta con los ajustes de
    /// ahora y aplica lo que cambie; al cerrarla la suelta entera. Los
    /// diálogos de archivo que pida van a `deferred`.
    fn handle_settings(&mut self, msg: u32, wp: WPARAM, lp: LPARAM, deferred: &mut Vec<Deferred>) -> Option<LRESULT> {
        // Las listas de tareas, la batería y el cristal, para la ventana (D181).
        let live = (msg == WM_PAINT && self.settings_win.is_some()).then(|| crate::settings_window::Live {
            lists: self.st.store.todo.lists.iter().map(|l| (l.id, l.name.clone())).collect(),
            on_battery: self.on_battery(),
            glass: self.glass_wanted(),
            rusty_glass: self.painted.material_followed && self.painted.style.is_glass(),
            rusty_look: crate::rusty::with_look(|l| l.is_some()),
            rules: self.rules_view(),
            version: self.version,
            unsaved: self.unsaved.lines(),
            resources_gone: self.resources.gone(),
            resource_parts: self.resources.parts(),
            players: services::media::seen_players(),
        });
        if live.is_some() && self.settings_win.as_ref().is_some_and(|w| w.wants_parts()) {
            self.want_resource_parts();
        }
        let win = self.settings_win.as_mut()?;
        if msg == WM_PAINT {
            let settings = shown_settings(&self.st.settings, self.st.autostart);
            win.set_devices(self.st.devices.all());
            if let Some(live) = live {
                win.set_live(live);
            }
            let new = win.paint(&settings, clock::mono());
            let done = win.take_close();
            let read = win.showing_news();
            let rules = win.take_rules();
            // Los diálogos, fuera del préstamo; lo demás de Mis skins, tras
            // aplicar lo cambiado en este pintado.
            let mut skin_op = None;
            if let Some(req) = win.take_request() {
                if req.has_dialog() {
                    deferred.push(Deferred::File(req));
                } else {
                    skin_op = Some(req);
                }
            }
            // Un deslizador del cristal que se arrastra: el notch lo enseña
            // sin guardarlo; al soltarlo, `apply_settings` lo aplica (D133).
            let preview = win.take_preview().and_then(|s| s.glass_prefs(s.style).copied());
            if let Some(new) = new {
                self.apply_from_window(&settings, new);
            }
            // Las que esperaban, ya vistas desde Acerca de (D200).
            if read && self.news_due.is_some() {
                self.news_seen();
            }
            if let Some(edit) = rules {
                self.edit_rules(edit);
            }
            if let Some(op) = skin_op {
                self.settings_op(op);
            }
            if preview != self.glass_preview {
                self.glass_preview = preview;
                self.request_frames();
            }
            if done {
                self.close_settings();
            }
            return Some(LRESULT(0));
        }
        let (res, close) = win.handle(msg, wp, lp);
        if close {
            self.close_settings();
            return Some(LRESULT(0));
        }
        res
    }

    fn close_settings(&mut self) {
        // Tras las novedades, una vez, la bienvenida en la misma ventana
        // (D320). Sin tocar el foco: quien pulsó Entendido ya lo tiene en
        // ella, y quien la cerró desde otra sigue en la suya.
        if self.settings_win.as_mut().is_some_and(|w| w.take_welcome(&self.st.settings)) {
            return self.open_welcome(false);
        }
        self.settings_win = None;
        self.resources.forget_parts();
        pinfo!("settings: closed");
        // Lo que esperaba a que se leyeran las novedades (D200).
        if self.notice_waits() {
            self.show_next_alert();
        }
        if self.glass_preview.take().is_some() {
            self.request_frames();
        }
    }

    /// Aplica unos ajustes nuevos al momento (spec de ajustes, 5.4; D105):
    /// acota, compara con los de ahora, cambia lo que haga falta y guarda.
    /// Vuelve a decidir el idioma con los ajustes de ahora; si cambió (con
    /// "Sistema", porque cambió el de Rusty Files o el de Windows), rehace lo
    /// calculado y pide un frame (D147, D149).
    fn reapply_language(&mut self) {
        let before = notchi_core::i18n::lang();
        let s = &self.st.settings;
        let (now, _) = crate::language::apply(s.language_chosen, &s.language, s.follows_rusty());
        if now != before {
            // Otro idioma, otro locale de formatos (D147, D173).
            self.refresh_formats();
        }
    }

    /// Rehace los formatos (D173) y lo calculado con ellos (las vistas de las
    /// tareas), y pide un frame.
    fn refresh_formats(&mut self) {
        crate::winfmt::install_formats(&self.st.settings.format_overrides(), Date::of(&self.st.local));
        self.st.store_rev += 1;
        // Una pieza que no cambia de cifra no se volvería a escribir sola.
        self.show_resources();
        self.refresh_settings_window();
        self.request_frames();
    }

    /// Windows cambió su configuración regional (`WM_SETTINGCHANGE` con
    /// `"intl"`; un mensaje, no un vigilante): formatos nuevos (D173).
    fn on_settings_change(&mut self, lp: LPARAM) {
        // Un mensaje, no un vigilante: se vuelve a leer al cambiar algo.
        let anim = windows_animations();
        if anim != self.win_animations {
            self.win_animations = anim;
            pinfo!("motion: Windows animations {}", if anim { "on" } else { "off" });
            self.for_each_notch(&mut |app| app.n.island.set_calm(app.calm()));
        }
        if setting_is_intl(lp) {
            pinfo!("formats: Windows regional settings changed");
            crate::winfmt::forget();
            self.refresh_formats();
        }
    }

    ///
    /// No toca la clave Run: eso solo lo hacen el interruptor de "Iniciar con
    /// Windows" (`apply_from_window`, la bandeja) y la pregunta (D182).
    fn apply_settings(&mut self, new: Settings) {
        let mut new = new.sanitized();
        new.drop_hidden_parts(self.st.settings.follows_rusty());
        let needed = self.needs_now();
        // Lo que se arrastraba ya es de verdad (o se soltó): sin vista previa.
        self.glass_preview = None;
        let old = std::mem::replace(&mut self.st.settings, new.clone());
        if old == new {
            return;
        }
        self.st.apply_limits();
        for field in changed_fields(&old, &new) {
            pinfo!("settings: {field} changed");
        }
        // Otro idioma: los textos ya calculados (las vistas de las tareas) se
        // rehacen; el resto se pinta con el nuevo en el frame siguiente (D147).
        if (old.language_chosen, &old.language) != (new.language_chosen, &new.language) {
            self.reapply_language();
        }
        if old.format_overrides() != new.format_overrides() {
            self.refresh_formats();
        }
        if old.follows_rusty() != new.follows_rusty() {
            self.refresh_look();
            // El idioma de Rusty Files solo cuenta si se sigue (D403).
            self.reapply_language();
        } else if old.skin != new.skin || old.style != new.style || old.rusty != new.rusty || old.scale != new.scale {
            self.repaint_look();
        }
        // Lo que corre de verdad: sin lo que apaga el ahorro con batería (D181).
        let ob = self.on_battery();
        let (old_live, new_live) = (old.live(ob), new.live(ob));
        let e = settings_effects(&old_live, &new_live);
        if old.reduce_motion != new.reduce_motion {
            self.for_each_notch(&mut |app| app.n.island.set_calm(app.calm()));
        }
        // Lo que se ve y se acaba de apagar se quita.
        if self.hud.as_ref().is_some_and(|h| !hud_allowed(h, &new))
            || (!new.fullscreen_hud && self.notches().any(|n| n.fullscreen && n.alert) && self.hud.is_some())
        {
            self.dismiss_hud();
        }
        if self.peek.as_ref().is_some_and(|k| !system_peek_allowed(k, &new)) {
            self.dismiss_peek();
        }
        // El que está en una página que se apagó pasa a otra.
        self.place_desktops();
        self.for_each_notch(&mut |app| app.set_page(pages::next_enabled_page(app.n.view.page, &new_live, app.n.view.without)));
        let phase = rules_run::phase_now(&self.st.pomodoro);
        if e.pomodoro_stop {
            self.st.pomodoro = notchi_core::pomodoro::Pomodoro::new(new.pomodoro.clone());
            self.st.timer.stop();
        } else {
            self.st.pomodoro.set_cfg(new.pomodoro.clone());
        }
        self.reminders.keep(|id| new.reminding(id));
        if e.task_alerts_off {
            self.task_alerts = TaskAlerts::default();
        }
        // Sin pausa o fuera del horario, salen los recordatorios que esperaban.
        if old.alerts != new.alerts {
            self.show_next_alert();
        }
        self.for_each_notch(&mut |app| {
            app.n.hover.set_open_delay(new.open_delay_s());
            app.n.hover.set_close_delay(new.close_delay_s());
        });
        if !self.rest_env {
            self.rest_after = new.mascot_after_s as f64;
        }
        if (old.rules, &old.rules_ok) != (new.rules, &new.rules_ok) {
            self.refresh_rules();
        }
        if old.players != new.players {
            services::media::set_players(&new.players);
            if let Some(s) = &self.services {
                s.players_changed();
            }
        }
        self.apply_needs(needed);
        if old.keep_clipboard != new.keep_clipboard {
            if new.keep_clipboard {
                self.save_clips();
            } else {
                match std::fs::remove_file(paths::clipboard_path()) {
                    Ok(()) => pinfo!("clipboard: saved history removed"),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => pwarn!("clipboard: removing the saved history failed ({e})"),
                }
            }
        }
        if new.lyrics_mode && (!old.lyrics_mode || !old.lyrics_online) {
            self.request_lyrics();
        }
        if old.hide_in_capture != new.hide_in_capture {
            self.leave_all_out(new.hide_in_capture);
        }
        if old.style != new.style || old.hide_in_capture != new.hide_in_capture || old.battery_saver != new.battery_saver {
            // Fuera del cristal se para al momento. Al entrar, arranca en el
            // frame siguiente (D113).
            self.stop_idle_glass();
        }
        if e.displays_changed {
            self.refresh_displays();
        }
        self.resources_changed();
        self.check_rest();
        self.st.cmd(Command::SaveSettings);
        self.request_frames();
        self.refresh_settings_window();
        self.rule_pomodoro(phase);
        self.keep_timers();
    }

    /// La ventana de ajustes, si está abierta, vuelve a pintarse con lo de
    /// ahora (un cambio desde la bandeja, la clave Run leída).
    fn refresh_settings_window(&self) {
        if let Some(w) = &self.settings_win {
            w.invalidate();
        }
    }

    /// Si suena algo que el notch enseña: con los medios encendidos solo por
    /// una regla, la mascota duerme igual.
    fn music_shown(&self) -> bool {
        self.st.media.as_ref().is_some_and(|m| m.is_playing())
            && notchi_core::settings::needs(&self.st.settings.live(self.on_battery())).media
    }

    /// Lo que impide entrar en reposo ahora (D101).
    fn rest_blockers(&self) -> RestBlockers {
        let dropping = self.notches().any(|n| n.view.drop_zone.is_some());
        RestBlockers {
            mascot_on: self.st.settings.mascot && !self.st.settings.saver_now(self.on_battery()).mascot,
            minimal: self.st.settings.minimal,
            busy: self.any_open() || self.peek.is_some() || self.hud.is_some() || dropping,
            music_playing: self.music_shown(),
            fullscreen: self.all_hidden(),
        }
    }

    /// Pone `TIMER_REST` a lo que falta para los 90 s sin entrada, o lo
    /// quita si no se puede entrar en reposo. Un solo temporizador: mientras
    /// el usuario usa el PC despierta como mucho una vez cada 90 s (D101).
    fn schedule_rest(&mut self) {
        if self.st.mascot.is_some() {
            return;
        }
        if can_rest(&self.rest_blockers()) {
            let wait = rest_wait(idle_seconds(), self.rest_after);
            self.arm(TIMER_REST, ((wait * 1000.0).ceil() as u32).max(50));
        } else {
            self.disarm(TIMER_REST);
        }
    }

    /// Entra en reposo: la mascota y Raw Input para enterarse del primer
    /// movimiento o tecla (D101).
    fn enter_rest(&mut self) {
        // Sin Raw Input no se sabría cuándo vuelve el usuario: sin reposo.
        if !raw_input_sink(self.helper, true) {
            return;
        }
        let now = clock::mono();
        let seed = (clock::wall() * 1000.0) as u64 as u32;
        self.st.mascot = Some(Mascot::new(now, seed, self.sleep_after).with_character(self.st.settings.mascot_character));
        self.asleep_logged = false;
        pinfo!("rest: on");
        self.arm_mascot();
    }

    /// Sale del reposo. Con `Input` saluda (la mascota se quita al acabar);
    /// con lo demás se quita ya, sin saludo (D101).
    fn leave_rest(&mut self, why: RestExit) {
        let Some(m) = self.st.mascot.as_mut() else { return };
        let now = clock::mono();
        if why == RestExit::Input && !m.greeting_done(now) {
            if m.pose(now).smile < 0.5 {
                raw_input_sink(self.helper, false);
                m.greet(now);
                pinfo!("rest: off (input)");
            }
            self.arm_mascot();
        } else {
            if m.pose(now).smile < 0.5 {
                raw_input_sink(self.helper, false);
                pinfo!("rest: off ({})", why.label());
            }
            self.st.mascot = None;
            self.disarm(TIMER_MASCOT);
        }
        self.request_frames();
    }

    /// Sale del reposo si algo lo pide: música, el notch abierto, la
    /// pantalla completa o la bandeja (D101).
    fn check_rest(&mut self) {
        let setting_off = !self.rest_blockers().mascot_on || self.st.settings.minimal;
        let playing = self.music_shown();
        match rest_exit_for(playing, self.any_open(), self.all_hidden(), setting_off) {
            Some(why) => self.leave_rest(why),
            None => self.schedule_rest(),
        }
    }

    /// `TIMER_MASCOT` al siguiente cambio de la mascota; dormida y quieta, nada.
    fn arm_mascot(&mut self) {
        let now = clock::mono();
        let Some(m) = self.st.mascot.as_ref() else { return };
        match m.next_change(now) {
            Some(t) => self.arm(TIMER_MASCOT, (((t - now) * 1000.0).ceil() as u32).max(1)),
            None => {
                if !self.asleep_logged {
                    self.asleep_logged = true;
                    pinfo!("rest: asleep");
                }
            }
        }
        // A uno tapado no se le pinta la mascota.
        self.request_seen(Seen::InSight);
    }

    /// El siguiente vistazo a la pantalla completa, si quedan (D93).
    fn arm_fullscreen_recheck(&self) {
        if let Some(ms) = fullscreen_recheck_ms(self.fullscreen_rechecks) {
            self.arm(TIMER_FULLSCREEN_RECHECK, ms);
        }
    }

    /// Vuelve a poner el notch (y su ventana visual) encima de las demás
    /// "siempre encima", sin activarlo (spec 6.3, D94).
    fn raise(&self) {
        // O20: solo si algo tapa el notch; SetWindowPos con nada encima hace
        // que DWM recomponga sin motivo en cada cambio de primer plano.
        let Some(class) = services::fullscreen::window_above(self.n.hwnd) else {
            return;
        };
        pinfo!("topmost: raised (above: {class})");
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        unsafe {
            if let Some(v) = self.n.gfx.visual_hwnd() {
                let _ = SetWindowPos(v, HWND_TOPMOST, 0, 0, 0, 0, flags);
            }
            let _ = SetWindowPos(self.n.hwnd, HWND_TOPMOST, 0, 0, 0, 0, flags);
        }
    }

    /// Un recordatorio que vence ahora espera su turno (D75, D88), también
    /// mientras toca silencio: sale en el primer minuto sin él (D179).
    fn alert_must_wait(&self) -> bool {
        arrive(self.blocked(), self.showing(), Incoming::Reminder) == Verdict::Wait || self.quiet_now(true)
    }

    /// Si ahora toca silencio (No molestar, D179). `focus`: cuenta la
    /// concentración del Pomodoro (no para su propio aviso de fin de fase).
    /// A Windows se le pregunta solo si hace falta, al ir a avisar.
    fn quiet_now(&self, focus: bool) -> bool {
        let p = &self.st.pomodoro;
        let in_focus = focus && p.is_running() && !p.phase.is_break();
        self.st
            .settings
            .alerts
            .quiet_now(clock::local_now().hour, in_focus, services::fullscreen::windows_quiet)
    }

    /// Un aviso del sistema: sale ya, sustituyendo a otro del sistema, o se
    /// pierde (D88, D91). No suena.
    /// El aviso de batería baja de un dispositivo que acaba de cambiar
    /// (spec de dispositivos, 6.4): no si está oculto.
    fn check_low_battery(&mut self, id: &notchi_core::devices::DeviceId, now: f64) {
        let s = &self.st.settings.devices;
        if s.hidden.contains(&id.0) {
            return;
        }
        let Some(d) = self.st.devices.get(id) else {
            return;
        };
        let threshold = s.low_threshold;
        let calm = quiet(now, self.resumed_at, RESUME_QUIET_S);
        if self.st.low_battery.observe(&d, threshold, calm) {
            if let Some(b) = d.battery {
                self.offer_system(PeekKind::LowBattery {
                    name: d.name.clone(),
                    kind: d.kind,
                    percent: b.percent,
                });
                self.trigger(Trigger::DeviceLow);
            }
        }
    }

    /// Un aviso del sistema: sale ya, sustituyendo a otro del sistema, o se
    /// pierde (D88, D91), también si toca silencio (D179). Suena si su fila
    /// tiene sonido.
    fn offer_system(&mut self, kind: PeekKind) {
        if !system_peek_allowed(&kind, &self.st.settings) {
            return;
        }
        if arrive(self.blocked(), self.showing(), Incoming::System) == Verdict::Show {
            // La pregunta de iniciar con Windows no es un aviso: no se calla.
            let quiet = kind != PeekKind::AskAutostart && self.quiet_now(true);
            pinfo!("peek: {}{}", system_log_name(&kind), if quiet { " (quiet)" } else { "" });
            if !quiet {
                self.dismiss_peek();
                // El de una regla suena solo si la regla lo dice ("Hacer
                // sonar").
                let sound = !matches!(kind, PeekKind::Rule { .. });
                self.show_peek(kind, sound);
            }
        }
    }

    /// Muestra un aviso con el notch cerrado, con la duración de `alerts` y,
    /// si `sound`, el sonido que tenga su fila (D179).
    fn show_peek(&mut self, kind: PeekKind, sound: bool) {
        let alerts = &self.st.settings.alerts;
        let (ms, chime) = match peek_notice(&kind) {
            Some(n) => (alerts.ms(n), alerts.sound(n)),
            None => ((ASK_S * 1000.0) as u32, None),
        };
        self.peek = Some(kind);
        self.peek_until = clock::mono() + ms as f64 / 1000.0;
        if let Some(c) = chime.filter(|_| sound) {
            services::sound::play(c);
        }
        self.arm(TIMER_PEEK, ms);
        self.place_alert();
    }

    /// Un aviso termina sin abrir el notch (caduca, Drink, Done, Snooze): el
    /// hover vuelve a empezar con el próximo movimiento del puntero, que puede
    /// haberse quedado fuera de lo que queda, y sale el siguiente aviso (D75,
    /// D78).
    fn end_peek(&mut self) {
        let shown: Vec<HWND> = self.notches().filter(|n| n.alert).map(|n| n.hwnd).collect();
        self.dismiss_peek();
        for on in shown {
            self.serving(on, &mut |app| {
                if app.n.hovering {
                    app.pointer_left();
                }
                app.n.peek_end_at = app.cursor_dip();
            });
        }
        self.show_next_alert();
        self.schedule_rest();
    }

    /// Donde cogerá el ratón el notch cuando termine de moverse: el cuerpo de
    /// su modo objetivo con las orejas (D78).
    fn target_hover_rect(&self) -> Rect {
        let g = self.geom_for(&self.target_mode());
        Rect::new(self.n.cx - g.w / 2.0, 0.0, g.w, g.h + 2.0).inset(-self.shoulder(g.r) - 2.0, 0.0)
    }

    /// Con qué se dibuja ahora, además del modo y de su tamaño.
    fn draws_as(&self) -> DrawnAs {
        DrawnAs {
            scale: self.n.gfx.scale(),
            surface: self.n.surface,
            rtl: notchi_core::i18n::lang().rtl(),
        }
    }

    /// Si con el puntero ya dentro, y ahora en `p`, un frame saldría distinto
    /// del último. Con algo pulsado o en movimiento, o si lo que se ve ya no
    /// es de ese frame, sí.
    fn move_shows(&self, p: Point) -> bool {
        let (n, i) = (&self.n, &self.n.input);
        i.down
            || i.pressed_id.is_some()
            || n.last_motion
            || i.mouse.shows(p, clock::mono())
            || n.drawn_as != self.draws_as()
            || n.mode != self.target_mode()
            || n.island.target() != self.geom_for(&n.mode)
    }

    /// Si este notch enseña una cuenta en marcha: la página Pomodoro con el
    /// Pomodoro, la cuenta atrás o el cronómetro corriendo, o una pieza del
    /// notch cerrado que cuenta segundos o minutos.
    fn counts_in_view(&self) -> bool {
        let now = clock::wall();
        let n = &self.n;
        let counting = self.st.timer.counting(&self.st.pomodoro, now);
        let left = counting.map(|(m, v)| m.as_left(v));
        (n.expanded && n.view.page == PageKind::Pomodoro && counting.is_some())
            || (!n.expanded && closed_layout::next_tick(!n.hidden() && !self.locked, &n.view.closed_seen, now, left).is_some())
    }

    /// Pide `WM_MOUSELEAVE` cuando el puntero deje la ventana.
    fn track_leave(&self) {
        unsafe {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.n.hwnd,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut tme);
        }
    }

    /// Dónde está el puntero, en dp de la ventana.
    fn cursor_dip(&self) -> Option<Point> {
        let mut pt = POINT::default();
        unsafe {
            if GetCursorPos(&mut pt).is_err() || !ScreenToClient(self.n.hwnd, &mut pt).as_bool() {
                return None;
            }
        }
        let s = self.n.gfx.scale();
        Some(Point::new(pt.x as f32 / s, pt.y as f32 / s))
    }

    /// Si el puntero está sobre el cuerpo que el notch tiene en su modo
    /// objetivo, no sobre el contorno que aún se anima (D78).
    fn cursor_on_target(&self) -> bool {
        let g = self.geom_for(&self.target_mode());
        self.cursor_dip()
            .is_some_and(|p| Rect::new(self.n.cx - g.w / 2.0, 0.0, g.w, g.h).contains(p))
    }

    fn dismiss_peek(&mut self) {
        if self.peek.take().is_some() {
            self.disarm(TIMER_PEEK);
            self.alert_gone();
        }
    }

    /// Pone `TIMER_POMODORO` donde haga falta, o lo quita si la cuenta no corre.
    fn schedule_pomodoro(&mut self) {
        let visible = self.open_notch().is_some_and(|n| n.view.page == PageKind::Pomodoro);
        let now = clock::wall();
        let t = &self.st.timer;
        let phase = self.st.pomodoro.next_wake(now, visible && t.mode == TimerMode::Pomodoro);
        let wake = [phase, t.next_wake(now, visible)].into_iter().flatten().reduce(f64::min);
        // Se llama en cada frame: el temporizador solo se toca si cambia el
        // momento en que tiene que sonar (O32).
        let due = wake.map(|w| now + w);
        if same_due(due, self.pomodoro_due) {
            return;
        }
        self.pomodoro_due = due;
        match pomodoro_timer_ms(wake) {
            Some(ms) => self.arm(TIMER_POMODORO, ms),
            None => self.disarm(TIMER_POMODORO),
        }
    }

    /// Arma `TIMER_CLOSED` para el próximo cambio de una pieza del notch
    /// cerrado que cuenta segundos o minutos de Pomodoro (D175), o para cuando
    /// la carátula en pausa deje su sitio a la batería (D612); sin nada de eso a
    /// la vista, nada. Como `schedule_pomodoro`, solo toca el temporizador si
    /// cambia el momento.
    fn schedule_closed_tick(&mut self) {
        let now = clock::wall();
        let left = self.st.timer.counting(&self.st.pomodoro, now).map(|(m, v)| m.as_left(v));
        // Escondido en pantalla completa o con la sesión bloqueada no se pinta:
        // al volver, `set_fullscreen` y el desbloqueo piden el frame que lo
        // rearma.
        // La carátula no va en `next_tick`: no es una cuenta, y con ella cada
        // movimiento del ratón pintaría (`counts_in_view`, D606).
        let cover = self.st.cover_wake(clock::mono());
        let next = |n: &Notch| {
            let seen = !n.hidden() && !self.locked;
            let cover = cover.filter(|_| seen && n.view.closed_seen.contains(&closed_layout::Piece::Cover));
            let count = closed_layout::next_tick(seen, &n.view.closed_seen, now, left);
            [cover, count].into_iter().flatten().reduce(f64::min)
        };
        // El plazo más cercano de todos los que se ven.
        let wake = self.notches().filter_map(next).reduce(f64::min);
        let due = wake.map(|w| now + w);
        if same_due(due, self.closed_due) {
            return;
        }
        self.closed_due = due;
        match pomodoro_timer_ms(wake) {
            Some(ms) => self.arm(TIMER_CLOSED, ms),
            None => self.disarm(TIMER_CLOSED),
        }
    }

    /// Cierra las fases y la cuenta atrás vencidas; si algo terminó, avisa
    /// (D47, D48), o lo deja para cuando acabe la pantalla completa (D93).
    fn pomodoro_tick(&mut self) {
        self.tick_timers(false);
    }

    /// `starting`: al arrancar, lo que acabó hace rato con Notchi cerrado ni
    /// avisa ni corre reglas, y el ciclo no avanza a oscuras (D189).
    #[inline(never)]
    fn tick_timers(&mut self, starting: bool) {
        let now = clock::wall();
        let skip = |at: f64| starting && notchi_core::timer::late(at, now);
        let count = self.st.timer.tick(now);
        if let Some(at) = count {
            pinfo!("timer: countdown ended");
            if !skip(at) {
                self.timer_ended(Ended {
                    mode: TimerMode::Countdown,
                    sound: end_sound(&self.st.settings.alerts, Sound::General),
                    open: self.st.settings.pomodoro.open_on_end,
                });
            }
        }
        let before = rules_run::phase_now(&self.st.pomodoro);
        let p = &mut self.st.pomodoro;
        let phase = if starting { p.tick_back(now) } else { p.tick(now) };
        if let Some(e) = phase {
            pinfo!(
                "pomodoro: {:?} ended, {:?} {}",
                e.ended,
                e.next,
                if e.auto_started { "started" } else { "waiting" }
            );
            if !skip(e.at) {
                self.timer_ended(Ended {
                    mode: TimerMode::Pomodoro,
                    sound: end_sound(&self.st.settings.alerts, e.sound),
                    open: e.open,
                });
                self.rule_pomodoro(before);
            }
        }
        if count.is_some() || phase.is_some() {
            self.keep_timers();
        }
    }

    fn timer_ended(&mut self, e: Ended) {
        // Al arrancar con un juego delante, el vigilante ya lo ha visto y su
        // aviso, que esconde el notch, espera en la cola.
        let hides = self.st.settings.hide_fullscreen;
        let covered = |n: &Notch| hides && services::fullscreen::covers(n.monitor.handle);
        // Basta uno a la vista para avisar.
        let free = |n: &Notch| pomodoro_on_phase_end(n.hidden(), covered(n)) == PomodoroAction::Alert;
        if self.notches().any(free) {
            self.pomodoro_alert(e);
        } else {
            self.pomodoro_pending = Some(e.after(self.pomodoro_pending));
        }
    }

    /// Guarda pronto lo que está contando, si cambió (D189).
    #[inline(never)]
    fn keep_timers(&mut self) {
        let now = self.st.timer.save(&self.st.pomodoro);
        if now != self.st.store.timer {
            self.st.store.timer = now;
            self.store_changed();
        }
    }

    /// El aviso de fin de fase o de cuenta atrás: suena y, con el notch
    /// cerrado, se abre 3 s en la página Pomodoro (D47); el tiempo, el de su
    /// fila de avisos, y el sonido también si la fase no tiene el suyo. Con No
    /// molestar, ni suena ni se abre (D179); la concentración no lo calla, que
    /// es su propio aviso.
    #[inline(never)]
    fn pomodoro_alert(&mut self, e: Ended) {
        if self.quiet_now(false) {
            pinfo!("pomodoro: alert (quiet)");
            return;
        }
        let open_ms = self.st.settings.alerts.ms(Notice::PomodoroEnd);
        if let Some(c) = e.sound {
            services::sound::play(c);
        }
        // Abierto, el usuario ya lo está mirando: solo suena.
        if !self.any_open() && e.open {
            self.requeue_peek();
            self.st.timer.mode = e.mode;
            let on = self.alert_target();
            self.serving(on, &mut |app| {
                app.set_page(PageKind::Pomodoro);
                app.expand();
            });
            self.auto_opened = on;
            self.arm(TIMER_AUTO_CLOSE, open_ms);
        }
        self.request_frames();
    }

    /// El aviso que se veía vuelve a salir al cerrar, sin sonar (D53, D75):
    /// lo tapa algo que el usuario no pidió.
    fn requeue_peek(&mut self) {
        match self.peek {
            Some(PeekKind::Counter(id)) => self.reminders.hidden_by_auto_open(id),
            Some(PeekKind::Task(id)) => {
                if let Some(alert) = self.st.store.todo.last_alert(id) {
                    self.task_alerts.requeue_front(alert);
                }
            }
            Some(PeekKind::Welcome) => self.offer = Some(PeekKind::Welcome),
            Some(PeekKind::NewLook) => self.offer = Some(PeekKind::NewLook),
            Some(PeekKind::Unsaved(cause)) => self.unsaved.again(cause),
            Some(PeekKind::AutostartRefused) => self.autostart_refused = true,
            _ => {}
        }
    }

    fn schedule_minute_timer(&mut self) {
        let t = clock::local_now();
        let ms = (60 - t.second as u32).max(1) * 1000 + 20;
        self.arm(TIMER_MINUTE, ms);
    }

    // ------------------------------------------------------------ comandos

    fn set_page(&mut self, p: PageKind) {
        if p != self.n.view.page {
            self.n.view.page = p;
            // Viaja con el siguiente guardado o al salir: cambiar de página
            // no reescribe data.json (O16).
            self.st.store.last_page = p.saved();
            // Para tools/verify.py, que ya no lo puede leer de data.json.
            pdebug!("page: {}", p.key());
            if self.n.text_focus {
                self.blur_text();
            }
        }
    }

    fn run_commands(&mut self) {
        let cmds = std::mem::take(&mut self.st.cmds);
        // Este notch se vuelve a pintar tras sus órdenes; los demás, si cambian
        // algo que se vea cerrado.
        if !self.others.is_empty() && cmds.iter().any(shows_closed) {
            self.request_frames();
        }
        for c in cmds {
            match c {
                Command::SaveSettings => self.save_settings(),
                Command::Clip(c) => self.clip_cmd(c),
                Command::SaveStore => self.store_changed(),
                Command::SetAutostart(on) => {
                    // Cambiarlo a mano también es contestar (D510).
                    if !self.st.settings.autostart_asked {
                        self.st.settings.autostart_asked = true;
                        self.save_settings();
                    }
                    if self.peek == Some(PeekKind::AskAutostart) {
                        self.end_peek();
                    }
                    autostart::report(self.sink.clone(), Some(on));
                }
                Command::AnswerAutostart(on) => {
                    pinfo!("autostart: answered {}", if on { "yes" } else { "no" });
                    self.st.settings.autostart = on;
                    self.st.settings.autostart_asked = true;
                    self.save_settings();
                    if on {
                        autostart::report(self.sink.clone(), Some(true));
                    }
                    if self.peek == Some(PeekKind::AskAutostart) {
                        self.end_peek();
                    }
                    self.refresh_settings_window();
                }
                Command::OpenWelcome => {
                    self.dismiss_peek();
                    self.open_welcome(true);
                }
                Command::AnswerLook(see) => {
                    pinfo!("look: {}", if see { "shown" } else { "not now" });
                    self.end_peek();
                    if see {
                        let new = self.sim_look.clone().unwrap_or_default();
                        self.open_guide(crate::settings_window::Guide::Look(new), true);
                    }
                }
                Command::SetPage(p) => self.set_page(p),
                Command::Count(id, n) => self.count(id, n),
                Command::RefreshDevices => {
                    if let Some(s) = &self.services {
                        s.refresh_devices();
                    }
                }
                Command::Todo(c) => self.todo_cmd(c),
                Command::Shelf(c) => self.shelf_cmd(c),
                Command::OpenPlanner(task) => self.open_planner(task),
                Command::OpenSettings => {
                    // Desde el engranaje: el notch se cierra y sale la ventana,
                    // en la sección de la página que se veía (D166). Y desde
                    // el aviso de que algo no se guarda, que se va (D390).
                    // El de "Iniciar con Windows" lleva a su sección, donde se
                    // repite (D450).
                    let refused = self.peek == Some(PeekKind::AutostartRefused);
                    if refused || matches!(self.peek, Some(PeekKind::Unsaved(_))) {
                        self.end_peek();
                    }
                    self.collapse();
                    let at = if refused {
                        notchi_core::settings_schema::Section::General
                    } else {
                        notchi_core::settings_schema::page_section(self.n.view.page.key())
                    };
                    self.open_settings_at(Some(at));
                    if let Some(w) = self.settings_win.as_mut().filter(|_| refused) {
                        w.set_notice(activities::autostart_refused_line(), None);
                    }
                }
                Command::ClosePlanner => self.close_planner(true),
                Command::SetReminders(id, on) => {
                    if !on {
                        self.reminders.clear(id);
                        if self.peek == Some(PeekKind::Counter(id)) {
                            self.dismiss_peek();
                        }
                    }
                    let s = &mut self.st.settings;
                    if id == WATER {
                        s.water.reminders = on;
                    } else if let Some(c) = s.counters.iter_mut().find(|c| c.id == id) {
                        c.remind.on = on;
                    }
                    self.save_settings();
                    pinfo!("{}: reminders {}", counter_log_name(id), if on { "on" } else { "off" });
                }
                Command::Pomodoro(c) => {
                    let wall = clock::wall();
                    let before = rules_run::phase_now(&self.st.pomodoro);
                    let p = &mut self.st.pomodoro;
                    match c {
                        PomodoroCmd::Toggle => p.toggle(wall),
                        PomodoroCmd::Reset => p.reset(),
                        PomodoroCmd::SetPhase(phase) => p.set_phase(phase),
                        PomodoroCmd::Step(forward) => p.step(forward),
                    }
                    self.rule_pomodoro(before);
                    self.keep_timers();
                }
                Command::Timer(c) => {
                    let (wall, t) = (clock::wall(), &mut self.st.timer);
                    match c {
                        TimerCmd::Show(mode) => t.mode = mode,
                        TimerCmd::Toggle => t.toggle(wall),
                        TimerCmd::Reset => t.reset(),
                        TimerCmd::Adjust(up) => t.step(up, wall),
                    }
                    self.keep_timers();
                }
                Command::Media(cmd) => {
                    // Respuesta optimista: el botón cambia ya; el informe del
                    // reproductor lo confirma o lo corrige.
                    let now = self.st.now;
                    match (cmd, self.st.media.as_mut()) {
                        (MediaCmd::PlayPause, Some(m)) => {
                            let pos = m.timeline.position_at(now);
                            m.timeline = Timeline {
                                position_s: pos,
                                sampled_at: now,
                                playing: !m.timeline.playing,
                                ..m.timeline
                            };
                        }
                        // La barra se queda donde se soltó hasta que el reproductor confirme.
                        (MediaCmd::Seek(s), Some(m)) => {
                            m.timeline = Timeline {
                                position_s: s.max(0.0),
                                sampled_at: now,
                                ..m.timeline
                            };
                        }
                        _ => {}
                    }
                    if let Some(s) = &self.services {
                        s.media_cmd(cmd);
                    }
                }
                Command::ShowMediaWindow => {
                    if let Some(m) = &self.st.media {
                        let title = if m.untitled { "" } else { &m.title };
                        crate::shell::show_media_window(&m.app_id, title, self.st.settings.goes_to_tab());
                    }
                }
                Command::Desktops(click) => self.go_to_desktop(click),
                Command::SetVolume(level) => {
                    let level = level.clamp(0.0, 1.0);
                    self.st.volume.level = level;
                    if let Some(s) = &self.services {
                        s.set_volume(level);
                    }
                }
                Command::SetMute(muted) => {
                    // Se ve al momento; el aviso de Windows lo confirma.
                    self.st.volume.muted = muted;
                    if let Some(s) = &self.services {
                        s.set_mute(muted);
                    }
                }
                Command::ToggleLyricsMode => {
                    self.st.settings.lyrics_mode = !self.st.settings.lyrics_mode;
                    self.save_settings();
                    // La letra se pide al poder verse (O3).
                    if self.st.settings.lyrics_mode {
                        self.request_lyrics();
                    }
                }
                Command::Quit => self.quit(0),
            }
        }
    }
}

/// Geometría de cada modo (sección 5.5 del diseño).
/// "Efectos de animación" de Windows (`SPI_GETCLIENTAREAANIMATION`); si no
/// se puede leer, encendidos.
fn windows_animations() -> bool {
    let mut on = BOOL(1);
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut on as *mut BOOL as *mut core::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    read.is_err() || on.as_bool()
}

/// Si un `WM_SETTINGCHANGE` es el de la configuración regional: su `lParam`
/// apunta a `"intl"` (o es nulo en otros cambios).
fn setting_is_intl(lp: LPARAM) -> bool {
    if lp.0 == 0 {
        return false;
    }
    // Se leen como mucho 5 caracteres: "intl" y su nulo.
    let p = lp.0 as *const u16;
    let mut s = [0u16; 5];
    for (i, c) in s.iter_mut().enumerate() {
        *c = unsafe { *p.add(i) };
        if *c == 0 {
            break;
        }
    }
    s[..4].iter().copied().eq("intl".encode_utf16()) && s[4] == 0
}

pub(crate) fn geom_for_mode(m: &Mode, st: &AppState, view: &View, lifted: bool) -> Geom {
    let g = match m {
        Mode::Rest | Mode::Closed => {
            if st.settings.minimal {
                Geom::new(150.0, 6.0, 3.0)
            } else if matches!(m, Mode::Closed) {
                // Lo que pidan sus piezas, o el ancho elegido (D126, D128,
                // D175); la mascota no ensancha. Antes del primer frame, el
                // de siempre.
                let w = if view.closed_w > 0.0 {
                    view.closed_w
                } else {
                    closed_layout::NORMAL_W
                };
                Geom::new(w, 30.0, 14.0)
            } else {
                Geom::new(150.0, 30.0, 14.0)
            }
        }
        Mode::Open(_) => Geom::new(pages::PAGE_W, pages::PAGE_H, 32.0),
        Mode::Lyrics => Geom::new(pages::LYRICS_W, pages::PAGE_H, 32.0),
        Mode::Peek(_) => Geom::new(310.0, 60.0, 19.0),
        Mode::Hud(_) => Geom::new(220.0, 36.0, 16.0),
        Mode::Planner => Geom::new(view.planner_size.0, view.planner_size.1, 32.0),
    };
    if lifted && matches!(m, Mode::Rest | Mode::Closed) && !st.settings.minimal && st.settings.lift_on_hover {
        Geom::new(g.w + HOVER_LIFT.0, g.h + HOVER_LIFT.1, g.r + HOVER_LIFT.2)
    } else {
        g
    }
}

/// El cuerpo del notch con el `Look` (sin cristal). Por software el mapa de
/// bits es lo que coge el ratón: con un fondo al 0 % (D180) va debajo la
/// silueta con alfa 1/255, fuera del tema, para que el notch se siga abriendo
/// en vez de dejar pasar los clics. (Por GPU lo lleva su máscara.)
pub(crate) fn paint_body(canvas: &mut Canvas, body: Rect, r: f32, shoulder: f32) {
    if !canvas.on_gpu() && canvas.look().ground.a < 0.01 {
        canvas.unthemed(|c| c.notch(body, r, shoulder, Color::black(1.0 / 255.0), None));
    }
    let border = Some(canvas.look().border);
    canvas.notch(body, r, shoulder, palette::ISLAND, border);
}

/// El color de Rusty Files encima del cristal del notch (D480): la silueta con
/// su alfa, sin tocar el cristal. `probe`, los píxeles que el motor dibuja para
/// saber si la copia se ve a sí misma (D118): vuelven a ser los suyos.
pub(crate) fn paint_veil(canvas: &mut Canvas, body: Rect, r: f32, shoulder: f32, veil: Color, probe: Option<Rect>) {
    canvas.unthemed(|c| c.notch(body, r, shoulder, veil, None));
    if let Some(px) = probe {
        canvas.glass(px);
    }
}

/// Los cuatro píxeles de la sonda de fugas del motor, en DIP, si el cristal
/// los lleva (`marked`): la quita cuando ya sabe lo que quería (D420).
fn probe_rect(body: Rect, scale: f32, marked: bool) -> Option<Rect> {
    marked.then(|| Rect::new(crate::glass::probe_x(body, scale) as f32 / scale, 0.0, 4.0 / scale, 1.0 / scale))
}

/// El contenido de un modo, abierto (una página) o cerrado.
pub(crate) fn draw_mode(ui: &mut Ui, st: &mut AppState, view: &mut View, m: &Mode, body: Rect) {
    let turned = ui.facing(area_of(m), body);
    match m {
        Mode::Open(page) => pages::draw_open(ui, st, view, body, *page),
        Mode::Lyrics => pages::draw_lyrics_mode(ui, st, view, body),
        Mode::Peek(PeekKind::Counter(id)) => activities::draw_counter_peek(ui, st, body, *id),
        Mode::Peek(PeekKind::Task(id)) => activities::draw_task_peek(ui, st, body, *id),
        Mode::Peek(PeekKind::AskAutostart) => activities::draw_autostart_peek(ui, st, body),
        Mode::Peek(PeekKind::Welcome) => activities::draw_welcome_peek(ui, st, body),
        Mode::Peek(PeekKind::NewLook) => activities::draw_look_peek(ui, st, body),
        Mode::Peek(PeekKind::Unsaved(cause)) => activities::draw_unsaved_peek(ui, st, body, *cause),
        Mode::Peek(PeekKind::AutostartRefused) => activities::draw_autostart_refused_peek(ui, st, body),
        Mode::Peek(k) => activities::draw_system_peek(ui, body, k, &st.settings.shown_as),
        Mode::Hud(k) => activities::draw_hud(ui, body, k, &st.settings.shown_as),
        Mode::Rest => {
            if let Some(m) = &st.mascot {
                let now = clock::mono();
                crate::mascot::draw_mascot(ui, body, m.pose(now));
                if m.animating(now) {
                    ui.request_live();
                }
            }
        }
        Mode::Planner => pages::planner::draw(ui, st, body),
        _ => {
            // El notch cerrado mide lo que pidan sus piezas (D126, D128,
            // D175): si cambió (otro día, otro formato, otra pieza), el frame
            // siguiente lo sigue. Los layouts están en la caché.
            let title = st
                .media
                .as_ref()
                .filter(|_| st.settings.scroll_titles && !st.calm)
                .map(|m| st.closed_title.seconds(&m.track_key, st.now));
            // Una cifra vieja pasa a "—" sin que nadie lo pida.
            for t in st.chips.iter().filter_map(|(_, c)| c.as_ref()?.until) {
                ui.until(ui.now + t - crate::services::resources::now());
            }
            let (pieces, mut shown) = activities::closed_now(st);
            let needs = activities::closed_needs(ui, &pieces, &mut shown, &st.local, &st.settings, st.settings.closed.width);
            let w = closed_layout::wanted_width(st.settings.closed.width, &needs);
            let seen = activities::draw_closed_slots(ui, body, &pieces, &shown, &needs, &st.settings, title);
            drop(shown);
            if (w - view.closed_w).abs() > 0.5 {
                view.closed_w = w;
                ui.request_repaint();
            }
            view.closed_seen = seen;
        }
    }
    ui.unturn(turned);
}

/// Qué es cada modo, para darle la vuelta o no en un idioma de derecha a
/// izquierda.
fn area_of(m: &Mode) -> Area {
    match m {
        Mode::Open(_) | Mode::Lyrics | Mode::Planner | Mode::Peek(_) | Mode::Hud(_) => Area::Notch,
        Mode::Rest => Area::Rest,
        _ => Area::Closed,
    }
}

/// El contenido actual del notch. Devuelve (repaint, anim, focus, live, fps de lo ambiental)
/// tal como lo pidió el código de dibujo.
#[allow(clippy::too_many_arguments)]
fn draw_content(
    c: &mut Canvas,
    input: &mut Input,
    hits: &mut Vec<Hit>,
    st: &mut AppState,
    view: &mut View,
    mode: &Mode,
    lay: Rect,
    now: f64,
) -> (bool, bool, Option<bool>, bool, Option<f64>) {
    let mut ui = Ui::new(c, input, hits, now);
    // La hora, la fecha y lo que vence cambian con el minuto.
    ui.counts_minutes(st.wall);
    draw_mode(&mut ui, st, view, mode, lay);
    (
        ui.repaint_requested(),
        ui.anim_requested(),
        ui.focus_request(),
        ui.live_requested(),
        ui.live_fps(),
    )
}

/// Tamaño de la ventana (dp) para un cuerpo de hasta `body_w`×`body_h` dp:
/// sitio para el rebote del muelle y para las orejas y el margen de clics.
fn surface_dip(island: &Island, body_w: f32, body_h: f32) -> (f32, f32) {
    (
        body_w * OVERSHOOT + 2.0 * island.side_room(),
        body_h * OVERSHOOT + island.bottom_room(),
    )
}

/// El ancho mínimo del planificador: por debajo la columna derecha no cabe (D72).
const PLANNER_MIN_W: f32 = 600.0;

/// El tamaño del planificador (dp) en un área de trabajo de `avail_w`×`avail_h`
/// dp bajo el borde del notch: 760×460, o lo que quepa con las orejas, el
/// margen de clics y el rebote del muelle; como mínimo 600×360 (D64, D72).
fn planner_size(avail_w: f32, avail_h: f32) -> (f32, f32) {
    let w = pages::PLANNER_W.min(avail_w - 2.0 * (MAX_SHOULDER + HIT_MARGIN)).max(PLANNER_MIN_W);
    let h = pages::PLANNER_H.min((avail_h - HIT_MARGIN) / OVERSHOOT).max(360.0);
    (w, h)
}

/// La ventana sigue con el tamaño del planificador mientras está abierto o
/// el contorno aún se mueve al cerrarlo (D62).
fn keep_big_surface(planner_open: bool, settled: bool) -> bool {
    planner_open || !settled
}

/// Dónde coge el ratón la ventana del notch (dp, espacio de ventana).
/// Abierto: todo el lienzo, un margen tolerante alrededor del panel.
/// Cerrado: la propia silueta del notch, orejas incluidas.
fn hit_mask_for(island: &Island, cx: f32, expanded: bool, shoulders: f32) -> HitMask {
    if expanded {
        return HitMask {
            rect: Some(island.canvas_rect_at(cx)),
            notch: None,
        };
    }
    let body = island.body_rect_at(cx);
    let r = island.current().r;
    HitMask {
        rect: None,
        notch: Some((body, r, shoulder_for(r).min(shoulders))),
    }
}

/// Milisegundos de `TIMER_POMODORO` para despertar dentro de `next_wake`
/// segundos: hacia arriba y 5 ms más, para llegar ya pasada la frontera.
/// Si dos vencimientos son el mismo (20 ms de margen) o los dos faltan.
fn same_due(a: Option<f64>, b: Option<f64>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => (a - b).abs() < 0.02,
        _ => false,
    }
}

fn pomodoro_timer_ms(next_wake: Option<f64>) -> Option<u32> {
    next_wake.map(|s| ((s * 1000.0 - 1e-6).ceil().max(0.0) as u32).saturating_add(5))
}

/// Miniaturas del Estante que se guardan a la vez, y cuántas tarjetas a cada
/// lado de lo que se mira conservan la suya al pasarse (D187).
const THUMBS_MAX: usize = 64;
const THUMBS_NEAR: usize = 24;

/// Antes de pedir la miniatura de `at`: si ya hay muchas, se quedan solo las
/// de las tarjetas de alrededor (`order`, las rutas del Estante en su orden).
/// Las demás se vuelven a pedir al pasar por ellas; el trabajador recuerda
/// las últimas.
fn trim_thumbs<T>(thumbs: &mut std::collections::HashMap<String, T>, order: &[&str], at: &str) {
    if thumbs.len() < THUMBS_MAX {
        return;
    }
    let i = order.iter().position(|p| *p == at).unwrap_or(0);
    let near = &order[i.saturating_sub(THUMBS_NEAR)..(i + THUMBS_NEAR).min(order.len())];
    thumbs.retain(|p, _| near.contains(&p.as_str()));
}

/// Tras cambiar el día, la hora, la repetición o los avisos de una tarea (o
/// pasar a su siguiente vez), un momento de
/// aviso que ya pasó se da por avisado (D70). Siempre verdadero: el cambio
/// ya se hizo.
fn settle(todo: &mut notchi_core::todo::Todo, id: u64, now: &LocalDateTime, lead: u32) -> bool {
    todo.settle_alert(id, now, lead);
    true
}

/// La tecla `vk` para el campo enfocado, con Ctrl y Mayús. Ctrl+V no está:
/// la app lee el portapapeles aparte. Las letras llegan por `WM_CHAR`.
/// Ctrl+V solo lee el portapapeles con un campo de texto enfocado: con el
/// planificador abierto y sin campo, no (D55, D71).
fn wants_paste(vk: VIRTUAL_KEY, ctrl: bool, field_focused: bool) -> bool {
    ctrl && field_focused && vk == VIRTUAL_KEY(0x56)
}

/// Dónde va la ventana de composición del IME: el cursor `caret` (dp de la
/// ventana) en píxeles de su área cliente.
fn ime_point(caret: Rect, scale: f32) -> (i32, i32) {
    ((caret.x * scale).round() as i32, (caret.y * scale).round() as i32)
}

/// Las tarjetas que quedan vigiladas tras un arrastre hacia fuera: solo si
/// se soltó en un destino, y solo las que salieron de verdad. Con Escape o
/// un fallo, ninguna, para que un USB que luego se desconecta deje su
/// tarjeta como "Missing" (6.6) en vez de quitarla (D85).
fn watched_after_drag(dropped: bool, parsed: &[String], items: &[(u64, &str)]) -> Vec<u64> {
    if !dropped {
        return Vec::new();
    }
    items
        .iter()
        .filter(|(_, p)| parsed.iter().any(|q| q == p))
        .map(|(id, _)| *id)
        .collect()
}

/// Si una tarjeta no sale al arrastrar: la que falta, o la que está en un
/// recurso de red en respiro (D85).
fn drag_skips(info: Option<&PathInfo>, blocked: bool) -> bool {
    blocked || info == Some(&PathInfo::Missing)
}

/// Segundos hasta la siguiente comprobación de lo sacado (`RECHECK_S`,
/// contados desde el final del arrastre), o None tras la de 60 s. Un
/// temporizador que llega un poco antes no repite la misma (D85).
fn next_recheck(elapsed: f64) -> Option<f64> {
    notchi_core::shelf::RECHECK_S
        .iter()
        .find(|&&t| t > elapsed + 0.05)
        .map(|t| t - elapsed)
}

/// Si un arrastre que entra abre el notch y si se acepta: nada con el
/// planificador abierto ni con un arrastre del propio Shelf; si no cabe,
/// abre para decirlo sin aceptar (D83).
fn accepts_drop(shelf_on: bool, planner_open: bool, dragging_out: bool, v: notchi_core::shelf::DropVerdict) -> (bool, bool) {
    use notchi_core::shelf::DropVerdict::*;
    // Con el Shelf apagado no hay dónde soltar (spec de ajustes, 5.4).
    if !shelf_on || planner_open || dragging_out {
        return (false, false);
    }
    match v {
        Keep(_) => (true, true),
        Room(_) | Full => (true, false),
        Nothing => (false, false),
    }
}

/// Ctrl y Mayús de una pulsación del ratón (los `MK_*` de `WM_LBUTTONDOWN`):
/// el Shelf los lee sin tomar el teclado (D82).
fn press_mods(wp: usize) -> (bool, bool) {
    use windows::Win32::System::SystemServices::{MK_CONTROL, MK_SHIFT};
    (wp & MK_CONTROL.0 as usize != 0, wp & MK_SHIFT.0 as usize != 0)
}

/// Si soltar sobre el botón `id` cuenta como clic. La segunda pulsación de un
/// doble clic no vuelve a hacer clic, salvo en −10 y +10, que se pulsan
/// seguidos para ir más lejos (D162).
fn press_clicks(double: bool, id: crate::ui::WidgetId) -> bool {
    use crate::ui::wid;
    !double || id == wid("music.back") || id == wid("music.forward")
}

/// Si una pulsación suelta el teclado: con él tomado, todo lo que no sea un
/// campo de texto (sobre otro campo, el foco pasa a ese sin soltarlo).
fn press_releases_focus(text_focus: bool, pressed: Option<CursorKind>) -> bool {
    text_focus && pressed != Some(CursorKind::Text)
}

/// Qué hace un aviso cuando vence `TIMER_PEEK` (D78).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PeekExpiry {
    /// No hay aviso que caducar (un `WM_TIMER` reenviado tras abrirse el notch).
    Ignore,
    /// Sigue bajo el puntero: se sostiene y se vuelve a mirar.
    Hold,
    /// Se sostenía y el puntero se fue: quedan `PEEK_LEAVE_S`.
    Grace,
    /// Caduca y sale el siguiente.
    End,
}

fn peek_expiry(peek: bool, expanded: bool, cursor_on_peek: bool, held: bool) -> PeekExpiry {
    match (peek && !expanded, cursor_on_peek, held) {
        (false, _, _) => PeekExpiry::Ignore,
        (true, true, _) => PeekExpiry::Hold,
        (true, false, true) => PeekExpiry::Grace,
        (true, false, false) => PeekExpiry::End,
    }
}

/// En qué notches puede cambiar algo el evento. Otra ventana en primer plano
/// solo hace mirar si tapa alguno ([`App::raise`]): pintar un frame por cada
/// una despertaría la interfaz, el reloj de frames y la GPU para nada (D184).
/// La copia de la pantalla de un cristal la pinta el suyo, al ritmo ambiental
/// (D196).
fn seen_by(ev: &AppEvent) -> Seen {
    match ev {
        AppEvent::Foreground | AppEvent::Backdrop | AppEvent::RustyLook | AppEvent::PlayerSeen => Seen::Nobody,
        AppEvent::Resources => Seen::Figures,
        // El volumen y el Shelf solo se ven abiertos; los HUD, donde salgan.
        AppEvent::Volume { .. }
        | AppEvent::Brightness(_)
        | AppEvent::CapsLock(_)
        | AppEvent::Language { .. }
        | AppEvent::ShelfStat(_)
        | AppEvent::ShelfThumb { .. }
        | AppEvent::Desktops(_) => Seen::Open,
        _ => Seen::All,
    }
}

/// Lo mismo para un temporizador común. `turned`: cambió qué cuenta el
/// Pomodoro, y no solo cuánto queda, que es de su página.
fn timer_seen(id: usize, turned: bool) -> Seen {
    match id {
        // Guardar no cambia nada que se vea (O32); los otros piden los suyos.
        TIMER_SAVE | TIMER_SAVE_SETTINGS | TIMER_SERVICES | TIMER_CLOSED | TIMER_DISPLAYS | TIMER_LOOK => Seen::Nobody,
        // Tras soltar la GPU se vuelven a pintar todos: su contenido estaba en
        // la ventana que se acaba de esconder, y uno sin frame no se vería.
        TIMER_GPU_IDLE => Seen::All,
        TIMER_MASCOT => Seen::InSight,
        TIMER_MINUTE | TIMER_REST => Seen::All,
        TIMER_POMODORO if turned => Seen::All,
        _ => Seen::Open,
    }
}

/// Si la orden cambia algo que enseña un notch cerrado: en qué va el Pomodoro,
/// un contador, las tareas o si suena la música.
fn shows_closed(c: &Command) -> bool {
    matches!(
        c,
        Command::Count(..) | Command::Todo(_) | Command::Pomodoro(_) | Command::Timer(_) | Command::Media(MediaCmd::PlayPause)
    )
}

/// Si `p` es un movimiento del puntero y no el `WM_MOUSEMOVE` que Windows
/// reenvía en el mismo punto (`still_at`) cuando la ventana cambia bajo él
/// (D78).
fn is_real_move(p: Point, still_at: Option<Point>) -> bool {
    still_at.is_none_or(|q| (q.x - p.x).abs() >= 0.5 || (q.y - p.y).abs() >= 0.5)
}

/// Si un puntero que llega a la ventana cuenta como entrar en el notch. Con
/// el notch cerrado y sin aviso, solo sobre su forma final: lo que queda de un
/// aviso que se encoge no cuenta (si no, el notch se abriría bajo un puntero
/// quieto tras Drink). Volver en menos de `REOPEN_S` a un notch que se cierra
/// sí cuenta (D78).
fn counts_as_entering(expanded: bool, peek: bool, since_left: f64, in_target: bool) -> bool {
    expanded || peek || since_left < REOPEN_S || in_target
}

/// Guarda `v` y dice si es noticia: el primer valor de una fuente no lo es
/// (es el de arrancar); los siguientes, sí (D98). El hilo de teclas solo
/// manda pulsaciones de Bloq Mayús y cambios de distribución dentro de una
/// misma ventana (`LayoutWatch`).
fn changed_after_first<T>(slot: &mut Option<T>, v: T) -> bool {
    slot.replace(v).is_some()
}

/// Si el volumen se anota en el log: un salto de 5 % o un cambio de silencio
/// desde lo último anotado. No contra lo que se ve, que el botón de Música
/// cambia al momento, antes de que Windows lo confirme.
fn volume_news(logged: (f32, bool), level: f32, muted: bool) -> bool {
    (logged.0 - level).abs() >= 0.05 || logged.1 != muted
}

/// Si un cambio de brillo saca el HUD: no en los `BRIGHTNESS_QUIET_S`
/// siguientes a un cambio de cargador o a volver de suspensión, cuando lo
/// cambia Windows y no el usuario (D97).
fn brightness_news(now: f64, charger_changed_at: Option<f64>, resumed_at: Option<f64>) -> bool {
    !quiet(now, charger_changed_at, BRIGHTNESS_QUIET_S) && !quiet(now, resumed_at, BRIGHTNESS_QUIET_S)
}

/// Si un cambio de Bluetooth es noticia: solo unos auriculares (audio) que se
/// conectan, y no en la calma tras volver de suspensión (D96).
fn headphones_news(connected: bool, audio: bool, quiet: bool) -> bool {
    connected && audio && !quiet
}

/// El aviso de una noticia de la red: sin nombre al perderse; al volver, la
/// Wi-Fi (o "Ethernet", que pone el dibujo) (D95).
fn net_peek(news: NetNews, wifi: Option<String>) -> PeekKind {
    match news {
        NetNews::Lost => PeekKind::Network { online: false, name: None },
        NetNews::Back => PeekKind::Network { online: true, name: wifi },
    }
}

/// Si hay que volver a mirar la pantalla completa: el aviso de que acaba
/// puede perderse, y alguien lo espera.
fn rechecks_fullscreen(hidden: bool, rule_waits: bool) -> bool {
    hidden || rule_waits
}

/// Cuánto esperar al vistazo `n` (desde 0) a la pantalla completa tras
/// esconderse: a 1, 3 y 6 s, y después nada (D93).
fn fullscreen_recheck_ms(n: u32) -> Option<u32> {
    [1000, 2000, 3000].get(n as usize).copied()
}

/// Si el reloj de frames sigue: con movimiento, o con frames ambientales
/// (el ecualizador) salvo escondido por una pantalla completa (D93).
fn clock_active(moving: bool, ambient: bool, fullscreen: bool) -> bool {
    moving || (ambient && !fullscreen)
}

/// Abierto o a pantalla completa: los recordatorios esperan y lo demás se
/// pierde (D88, D93).
fn blocked_by(expanded: bool, fullscreen: bool) -> bool {
    expanded || fullscreen
}

/// Qué hacer cuando termina una fase del Pomodoro.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PomodoroAction {
    /// Sonar y abrirse 3 s (D47).
    Alert,
    /// A pantalla completa: ni suena ni se abre hasta salir (D93).
    Defer,
}

/// `hidden`: el notch ya está escondido; `covered`: lo va a estar en cuanto
/// se atienda lo que dijo el vigilante.
fn pomodoro_on_phase_end(hidden: bool, covered: bool) -> PomodoroAction {
    if hidden || covered {
        PomodoroAction::Defer
    } else {
        PomodoroAction::Alert
    }
}

/// El aviso de la tabla de avisos que es (D179); la pregunta de iniciar con
/// Windows no es ninguno.
fn peek_notice(kind: &PeekKind) -> Option<Notice> {
    Some(match kind {
        PeekKind::Charger { .. } => Notice::Charger,
        PeekKind::Headphones { .. } => Notice::Headphones,
        PeekKind::Network { .. } => Notice::Network,
        PeekKind::LowBattery { .. } => Notice::LowBattery,
        PeekKind::Song { .. } => Notice::Song,
        PeekKind::PcBattery { .. } => Notice::PcBattery,
        // El de una regla dura lo que el de una tarea.
        PeekKind::Rule { .. } => Notice::Task,
        PeekKind::Counter(_) => Notice::Water,
        PeekKind::Task(_) => Notice::Task,
        PeekKind::AskAutostart | PeekKind::Welcome | PeekKind::NewLook | PeekKind::Unsaved(_) | PeekKind::AutostartRefused => return None,
    })
}

/// El aviso de la tabla que es un HUD.
fn hud_notice(k: &HudKind) -> Notice {
    match k {
        HudKind::Volume { .. } => Notice::Volume,
        HudKind::Brightness(_) => Notice::Brightness,
        HudKind::CapsLock(_) => Notice::CapsLock,
        HudKind::Language { .. } => Notice::Language,
    }
}

/// Cómo se anota un aviso del sistema en el log: sin nombres de aparatos
/// ni de redes.
fn system_log_name(kind: &PeekKind) -> &'static str {
    match kind {
        PeekKind::Charger { charging: true, .. } => "charger on",
        PeekKind::Charger { charging: false, .. } => "charger off",
        PeekKind::Headphones { .. } => "headphones",
        PeekKind::LowBattery { .. } => "low battery",
        PeekKind::Network { online: false, .. } => "network lost",
        PeekKind::Network { online: true, .. } => "network back",
        PeekKind::Song { .. } => "song",
        PeekKind::PcBattery { low: true, .. } => "pc battery low",
        PeekKind::PcBattery { low: false, .. } => "pc battery full",
        PeekKind::Rule { .. } => "rule",
        PeekKind::Counter(id) => counter_log_name(*id),
        PeekKind::Task(_) => "task",
        PeekKind::AskAutostart => "autostart question",
        PeekKind::Welcome => "welcome",
        PeekKind::NewLook => "new look",
        PeekKind::Unsaved(_) => "unsaved",
        PeekKind::AutostartRefused => "autostart refused",
    }
}

/// Si el aviso es un recordatorio (agua o "Time's up"), con botones y cola.
fn is_reminder(kind: &PeekKind) -> bool {
    matches!(
        kind,
        PeekKind::Counter(_)
            | PeekKind::Task(_)
            | PeekKind::AskAutostart
            | PeekKind::Welcome
            | PeekKind::NewLook
            | PeekKind::Unsaved(_)
            | PeekKind::AutostartRefused
    )
}

/// La página que abre un clic en un aviso fuera de sus botones.
fn peek_page(kind: &PeekKind, s: &Settings) -> Option<PageKind> {
    match kind {
        PeekKind::Counter(id) => Some(pages::counter_page(*id, s)),
        PeekKind::Task(_) => Some(PageKind::Todo),
        PeekKind::Song { .. } => Some(PageKind::Music),
        _ => None,
    }
}

/// Lo que el notch debe mostrar: abierto gana a un aviso; cerrado, el aviso
/// si hay uno.
#[allow(clippy::too_many_arguments)]
fn target_mode_for(
    expanded: bool,
    planner: bool,
    page: PageKind,
    lyrics_mode: bool,
    has_media: bool,
    peek: Option<&PeekKind>,
    hud: Option<&HudKind>,
    rest: bool,
) -> Mode {
    match (expanded, peek, hud) {
        (true, _, _) if planner => Mode::Planner,
        (true, _, _) => open_mode(page, lyrics_mode, has_media),
        (false, Some(k), _) => Mode::Peek(k.clone()),
        (false, None, Some(h)) => Mode::Hud(h.clone()),
        (false, None, None) if rest => Mode::Rest,
        (false, None, None) => Mode::Closed,
    }
}

/// Por qué se sale del reposo (D101).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RestExit {
    /// El ratón o el teclado: la mascota saluda.
    Input,
    Open,
    Music,
    Setting,
    Fullscreen,
}

impl RestExit {
    fn label(self) -> &'static str {
        match self {
            RestExit::Input => "input",
            RestExit::Open => "open",
            RestExit::Music => "music",
            RestExit::Setting => "setting",
            RestExit::Fullscreen => "fullscreen",
        }
    }
}

/// Lo que obliga a salir del reposo, si algo lo hace (D101).
fn rest_exit_for(music_playing: bool, expanded: bool, fullscreen: bool, setting_off: bool) -> Option<RestExit> {
    if setting_off {
        Some(RestExit::Setting)
    } else if fullscreen {
        Some(RestExit::Fullscreen)
    } else if expanded {
        Some(RestExit::Open)
    } else if music_playing {
        Some(RestExit::Music)
    } else {
        None
    }
}

/// Segundos desde la última entrada de ratón o teclado (`GetLastInputInfo`).
fn idle_seconds() -> f64 {
    let mut info = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    if !unsafe { GetLastInputInfo(&mut info) }.as_bool() {
        return 0.0;
    }
    let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount() };
    now.wrapping_sub(info.dwTime) as f64 / 1000.0
}

/// Apunta (o quita) Raw Input de ratón y teclado en `hwnd` con
/// `RIDEV_INPUTSINK`, para saber del primer movimiento o tecla en reposo.
/// Devuelve si lo consiguió.
fn raw_input_sink(hwnd: HWND, on: bool) -> bool {
    let (flags, target) = if on {
        (RIDEV_INPUTSINK, hwnd)
    } else {
        (RIDEV_REMOVE, HWND::default())
    };
    let dev = |usage: u16| RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: usage,
        dwFlags: flags,
        hwndTarget: target,
    };
    let devices = [dev(2), dev(6)];
    match unsafe { RegisterRawInputDevices(&devices, std::mem::size_of::<RAWINPUTDEVICE>() as u32) } {
        Ok(()) => true,
        Err(e) => {
            pwarn!("rest: raw input {} failed ({e})", if on { "register" } else { "remove" });
            false
        }
    }
}

/// El ritmo de los frames en vivo sin movimiento: 30 fps abierto (la barra
/// de progreso), [`MASCOT_FPS`] con la mascota (un parpadeo de 150 ms; son
/// ráfagas cortas) y el del ecualizador cerrado (D39, D101).
fn ambient_fps(expanded: bool, resting: bool, hz: f64) -> f64 {
    if expanded {
        30.0
    } else if resting {
        hz.min(MASCOT_FPS)
    } else {
        equalizer::FPS
    }
}

/// Si hubo entrada durante el reposo que Raw Input no trajo: la última es
/// de después de entrar (con medio segundo de margen) (D101).
fn missed_input(idle_s: f64, rested_for: f64) -> bool {
    idle_s + 0.5 < rested_for
}

/// De qué tipo es un HUD (para fundir dos del mismo tipo en uno).
fn hud_tag(k: &HudKind) -> HudTag {
    match k {
        HudKind::Volume { .. } => HudTag::Volume,
        HudKind::Brightness(_) => HudTag::Brightness,
        HudKind::CapsLock(_) => HudTag::CapsLock,
        HudKind::Language { .. } => HudTag::Language,
    }
}

fn fullscreen_hud(k: &HudKind, s: &Settings) -> bool {
    s.fullscreen_hud && matches!(k, HudKind::Volume { .. } | HudKind::Brightness(_))
}

/// Si un HUD está encendido en los ajustes (D105).
fn hud_allowed(k: &HudKind, s: &Settings) -> bool {
    match k {
        HudKind::Volume { .. } => s.huds.volume,
        HudKind::Brightness(_) => s.huds.brightness,
        HudKind::CapsLock(_) => s.huds.caps_lock,
        HudKind::Language { .. } => s.huds.language,
    }
}

/// Un contador en el log: sin el nombre que le puso el usuario.
fn counter_log_name(id: u32) -> &'static str {
    if id == WATER {
        "water"
    } else {
        "counter"
    }
}

/// Si un aviso está encendido en los ajustes: los del sistema por su
/// interruptor; los recordatorios, por su página y su opción (D105).
fn system_peek_allowed(k: &PeekKind, s: &Settings) -> bool {
    match k {
        PeekKind::Charger { .. } => s.notices.charger,
        PeekKind::Headphones { .. } => s.notices.headphones,
        PeekKind::LowBattery { .. } => s.devices.enabled && s.devices.low_alert,
        PeekKind::Network { .. } => s.notices.network,
        PeekKind::Song { .. } => s.alerts.song,
        PeekKind::PcBattery { .. } => s.alerts.pc_battery,
        PeekKind::Counter(id) => s.reminding(*id),
        PeekKind::Task(_) => s.pages.todo && s.todo.alerts,
        PeekKind::Rule { .. } => s.rules,
        PeekKind::AskAutostart | PeekKind::Welcome | PeekKind::NewLook | PeekKind::Unsaved(_) | PeekKind::AutostartRefused => true,
    }
}

/// Los ajustes que enseña la ventana: los de la app, con "Start with
/// Windows" como está de verdad en la clave Run (`autostart`, si ya se leyó).
fn shown_settings(s: &Settings, autostart: Option<bool>) -> Settings {
    let mut shown = s.clone();
    if let Some(on) = autostart {
        shown.autostart = on;
    }
    shown
}

/// Unos ajustes que vuelven de la ventana, con "Iniciar con Windows" como
/// debe quedar guardado y la orden para la clave Run, si la hay (D182).
fn settle_autostart(shown: &Settings, mut new: Settings, saved: &Settings) -> (Settings, Option<bool>) {
    let (keep, order) = notchi_core::addon::autostart_edit(shown.autostart, new.autostart, saved.autostart);
    new.autostart = keep;
    (new, order)
}

/// Lo que se guarda al poner un perfil desde la bandeja, para volver atrás.
type ProfileUndo = (Profile, Settings, Vec<&'static str>);

/// Apunta cómo volver a lo de antes de un perfil (D182).
fn remember_profile(undo: &mut Option<ProfileUndo>, p: Profile, before: Settings, keys: Vec<&'static str>) {
    // El que ya estaba puesto no cambia nada: sigue valiendo la vuelta de antes.
    if !keys.is_empty() {
        *undo = Some((p, before, keys));
    }
}

/// Lo que cambia al pasar de unos ajustes a otros (D105).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Effects {
    displays_changed: bool,
    /// Se apagó el Pomodoro: la cuenta se para.
    pomodoro_stop: bool,
    /// To-do o sus avisos se apagaron: los "Time's up" en cola se van.
    task_alerts_off: bool,
}

fn settings_effects(old: &Settings, new: &Settings) -> Effects {
    Effects {
        displays_changed: old.displays != new.displays,
        pomodoro_stop: old.pages.pomodoro && !new.pages.pomodoro,
        task_alerts_off: (old.pages.todo && old.todo.alerts) && !(new.pages.todo && new.todo.alerts),
    }
}

/// Los campos de primer nivel que cambiaron, para el log (sin valores).
fn changed_fields(old: &Settings, new: &Settings) -> Vec<String> {
    let (a, b) = (notchi_core::settings_edit::json(old), notchi_core::settings_edit::json(new));
    match (a, b) {
        (serde_json::Value::Object(a), serde_json::Value::Object(b)) => {
            b.iter().filter(|(k, v)| a.get(*k) != Some(v)).map(|(k, _)| k.clone()).collect()
        }
        _ => Vec::new(),
    }
}

/// Mezcla `patch` sobre `base`: los objetos se mezclan campo a campo, lo
/// demás se sustituye.
fn merge_json(base: &mut serde_json::Value, patch: serde_json::Value) {
    match (base, patch) {
        (serde_json::Value::Object(b), serde_json::Value::Object(p)) => {
            for (k, v) in p {
                merge_json(b.entry(k).or_insert(serde_json::Value::Null), v);
            }
        }
        (b, p) => *b = p,
    }
}

/// Cómo se anota un HUD en el log (`hud: …`).
fn hud_log(k: &HudKind) -> String {
    match k {
        HudKind::Volume { muted: true, .. } => "volume mute".to_string(),
        HudKind::Volume { level, .. } => format!("volume {level}"),
        HudKind::Brightness(n) => format!("brightness {n}"),
        HudKind::CapsLock(on) => format!("caps {}", if *on { "on" } else { "off" }),
        HudKind::Language { short, .. } => format!("language {short}"),
    }
}

/// El modo abierto para `page`: Letras (520 dp) solo en Música, con el
/// modo activado y una sesión de música; si no, la página a 420 dp.
/// Si un clic derecho sobre el notch hace lo suyo (minimalista u otra
/// pantalla): no mientras se escribe en un campo ni con el planificador
/// abierto, donde un clic de más cerraría lo que se está haciendo.
fn right_click_acts(text_focus: bool, planner_open: bool) -> bool {
    !text_focus && !planner_open
}

/// La página desde la que la rueda cambia de página: una página abierta o,
/// con la letra desplegada, Música. Ninguna con el notch cerrado, un aviso,
/// un HUD o el planificador.
fn wheel_page(m: &Mode) -> Option<PageKind> {
    match m {
        Mode::Open(p) => Some(*p),
        Mode::Lyrics => Some(PageKind::Music),
        _ => None,
    }
}

/// Si un frame con movimiento despierta la GPU soltada (O11): solo abierto,
/// con el puntero encima (que la precalienta antes de abrir, D25) o con el
/// planificador; lo que anuncia el sistema en el notch cerrado, no.
fn gpu_wanted_for_motion(expanded: bool, hovering: bool, planner: bool) -> bool {
    expanded || hovering || planner
}

/// Huella FNV-1a de 64 bits: para saber si unos bytes ya se guardaron (O16).
fn fnv64(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ *b as u64).wrapping_mul(0x0000_0100_0000_01b3))
}

fn open_mode(page: PageKind, lyrics_mode: bool, has_media: bool) -> Mode {
    if page == PageKind::Music && lyrics_mode && has_media {
        Mode::Lyrics
    } else {
        Mode::Open(page)
    }
}

/// El dispositivo GPU puede soltarse: el notch está cerrado (o en reposo) y
/// nada anima (`parked`). Abierto, o animando, el GPU se queda; con el
/// cristal en marcha también, porque sin GPU no hay cristal (D113).
/// Si el Pomodoro arranca solo con la app: con su página encendida (D126).
fn launch_starts_pomodoro(s: &Settings) -> bool {
    s.pages.pomodoro && s.pomodoro.start_on_launch
}

/// El reposo largo: la mascota dormida y quieta (sin más cambios que
/// esperar). El cristal se congela y la GPU puede soltarse (O23).
fn deep_rest(m: Option<&Mascot>, now: f64) -> bool {
    m.is_some_and(|m| m.next_change(now).is_none())
}

/// La tinta oscura (D133): el último cristal era claro y lo que se ve es
/// cristal, vivo o el congelado (también al despertar, hasta que llega el
/// primer cristal vivo). Si no, el ahumado con la tinta blanca.
fn ink_is_dark(last_dark: bool, glass_ready: bool, frozen_shown: bool) -> bool {
    last_dark && (glass_ready || frozen_shown)
}

/// El cristal se congela: en el reposo largo, si el usuario lo deja (D134).
fn glass_frozen(prefs: &GlassPrefs, m: Option<&Mascot>, now: f64) -> bool {
    prefs.freeze_in_rest && deep_rest(m, now)
}

fn gpu_idle_due(mode: &Mode, parked: bool, glass: bool) -> bool {
    parked && !glass && matches!(mode, Mode::Closed | Mode::Rest)
}

/// Las capturas de prueba del cristal (D113): solo con `STABAR_SIMULATE=1`
/// y `STABAR_GLASS_CAPTURE=1` el notch vuelve a las capturas tras la
/// primera copia de la pantalla.
fn glass_capture_test(simulate: Option<&str>, capture: Option<&str>) -> bool {
    simulate == Some("1") && capture == Some("1")
}

// Las escenas del README de GitHub (`tools/readme_shots.py`).
#[cfg(test)]
#[path = "readme_shots_tests.rs"]
mod readme_shots;

// Que quepa y esté traducido en cualquier idioma (D201, D202).
#[cfg(test)]
#[path = "elastic_tests.rs"]
mod elastic;

// Seguir el aspecto de Rusty Files (D383).
#[cfg(test)]
mod look_tests;

// La carátula de una canción en pausa (D612).
#[cfg(test)]
mod cover_tests;

// El aviso de canción nueva espera a saber qué suena (D615).
#[cfg(test)]
mod song_tests;

// Qué movimientos del puntero pintan, y que no se note.
#[cfg(test)]
mod pointer_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::island::{HIT_MARGIN, MAX_SHOULDER};
    use crate::state::HudKind;
    use notchi_core::activity::HudTag;
    use notchi_core::sysnews::NetNews;

    const CX: f32 = 336.6;

    /// El código de este archivo, sin los tests.
    fn own_code() -> String {
        let all = include_str!("app.rs").replace("\r\n", "\n");
        all.split("#[cfg(test)]\nmod tests").next().unwrap().to_string()
    }

    /// Todo `app/src` sin tests ni comentarios: el archivo y su código.
    pub(in crate::app) fn all_code() -> Vec<(String, String)> {
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap() {
                let p = e.unwrap().path();
                match p.is_dir() {
                    true => walk(&p, out),
                    false => out.push(p),
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        walk(&root, &mut files);
        files.sort();
        let rust = files.iter().filter(|p| p.extension().is_some_and(|x| x == "rs"));
        rust.filter_map(|p| {
            let name = p.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
            let text = std::fs::read_to_string(p).unwrap().replace("\r\n", "\n");
            let code = text.split("#[cfg(test)]\nmod tests").next().unwrap();
            let lines = code.lines().filter(|l| !l.trim_start().starts_with("//"));
            (!name.ends_with("_tests.rs")).then(|| (name, lines.collect::<Vec<_>>().join("\n")))
        })
        .collect()
    }

    /// Los `const TIMER_…` de este archivo: su nombre y su número.
    fn timers() -> Vec<(String, usize)> {
        let code = own_code();
        let consts = code
            .lines()
            .filter_map(|l| l.trim_start_matches("pub ").strip_prefix("const TIMER_"));
        consts
            .map(|l| {
                let (name, id) = l.split_once(": usize = ").unwrap();
                (name.to_string(), id.trim_end_matches(';').parse().unwrap())
            })
            .collect()
    }

    #[test]
    fn every_timer_has_one_owner() {
        // Lo de cada notch muere con él; lo demás tiene que seguir aunque se
        // desconecte su pantalla. Uno nuevo se apunta en una de las dos listas.
        let notch = ["HOVER", "GLASS_FLIP", "CLICK"];
        let common = [
            "SAVE",
            "MINUTE",
            "TRAY",
            "POMODORO",
            "AUTO_CLOSE",
            "PEEK",
            "SHELF_RECHECK",
            "HUD",
            "REST",
            "MASCOT",
            "FULLSCREEN_RECHECK",
            "SAVE_SETTINGS",
            "SERVICES",
            "CLOSED",
            "MUSIC_STOP",
            "NET",
            "GPU_IDLE",
            "DISPLAYS",
            "LOOK",
            "DESKTOPS",
        ];
        let all = timers();
        assert_eq!(all.len(), notch.len() + common.len(), "{all:?}");
        for (name, id) in &all {
            assert_eq!(all.iter().filter(|t| t.1 == *id).count(), 1, "número repetido: {name}");
            let owner = match (notch.contains(&name.as_str()), common.contains(&name.as_str())) {
                (true, false) => Owner::Notch,
                (false, true) => Owner::Helper,
                _ => panic!("TIMER_{name} no está en una de las dos listas"),
            };
            assert_eq!(timer_owner(*id), owner, "TIMER_{name}");
        }
    }

    #[test]
    fn every_timer_is_armed_somewhere() {
        let mut code = all_code();
        code.retain(|(file, _)| file == "app.rs" || file.starts_with("app/"));
        let armed = |name: &str| code.iter().any(|(_, c)| c.contains(&format!("self.arm(TIMER_{name},")));
        let idle: Vec<String> = timers().into_iter().map(|t| t.0).filter(|n| !armed(n)).collect();
        assert!(idle.is_empty(), "nadie los arma: {idle:?}");
    }

    #[test]
    fn timers_are_only_touched_by_arm_and_disarm() {
        // Matar uno en la ventana que no es no da error: sigue despertando.
        let mut code = all_code();
        code.retain(|(file, _)| file == "app.rs" || file.starts_with("app/"));
        let count = |what: &str| code.iter().map(|(_, c)| c.matches(what).count()).sum::<usize>();
        assert_eq!((count("SetTimer("), count("KillTimer(")), (1, 1));
    }

    /// El cuerpo de un método de `App`.
    fn method(name: &str) -> String {
        let code = own_code();
        let from = code.find(&format!("\n    fn {name}(")).unwrap_or_else(|| panic!("falta {name}"));
        let body = &code[from..];
        body[..body.find("\n    }\n").unwrap()].to_string()
    }

    #[test]
    fn nothing_common_arrives_at_the_window_of_a_notch() {
        // Un notch puede irse con su pantalla: lo que es de todos no pasa por
        // su ventana. `WM_APP_GPU_READY` iba a la del notch y no lo atendía
        // nadie (A40).
        let (notch, helper) = (method("handle_island"), method("handle_helper"));
        for msg in [
            "WM_APP_EVENT",
            "WM_APP_GPU_READY",
            "WM_DISPLAYCHANGE",
            "WM_SETTINGCHANGE",
            "WM_TIMER",
        ] {
            assert!(helper.contains(msg), "la auxiliar no atiende {msg}");
            assert!(msg == "WM_TIMER" || !notch.contains(msg), "{msg} sigue en el notch");
        }
        assert!(notch.contains("WM_DPICHANGED") && notch.contains("WM_TIMER"));
        let code = own_code();
        assert!(code.contains("EventSink::new(tx, SendHwnd::new(helper))"));
        assert!(method("new").contains("GpuShared::new(helper)"));
    }

    #[test]
    fn a_change_of_screens_is_looked_at_once() {
        // Windows avisa de un cambio con varios mensajes, y antes además por
        // las dos ventanas (A5): todos piden el mismo repaso.
        let helper = Hidden::new();
        let mut look = ScreensLook::default();
        assert!(look.ask(helper.0) && look.ask(helper.0) && look.ask(helper.0));
        assert_eq!(helper.queued(WM_APP_SCREENS), 1);
        // Lo que cambie después de repasar pide otro.
        look.arrived();
        assert!(look.ask(helper.0));
        assert_eq!(helper.queued(WM_APP_SCREENS), 1);
        // Si no se puede pedir, lo sabe quien llama y no se da por pedido.
        look.arrived();
        let gone = Hidden::new().0;
        assert!(!look.ask(gone));
        assert!(look.ask(helper.0));
        assert_eq!(helper.queued(WM_APP_SCREENS), 1);
    }

    #[test]
    fn what_arrives_with_the_app_lent_goes_back_to_its_window() {
        // Sin app en este hilo, `with_app` contesta lo mismo que prestada.
        let (helper, notch) = (HWND(7 as _), HWND(9 as _));
        let common = [WM_APP_EVENT, WM_TIMER, WM_APP_GPU_READY, WM_APP_TRAY, WM_APP_APPBAR];
        let own = [WM_TIMER, WM_MOUSELEAVE, WM_LBUTTONUP, WM_APP_SETTLE_FOCUS];
        for msg in common {
            unsafe { helper_wndproc(helper, msg, WPARAM(3), LPARAM(4)) };
        }
        for msg in own {
            unsafe { island_wndproc(notch, msg, WPARAM(3), LPARAM(4)) };
        }
        let sent = |window: HWND, msg: u32| Message {
            window: window.0 as isize,
            msg,
            wp: 3,
            lp: 4,
        };
        let want: Vec<Message> = common
            .map(|m| sent(helper, m))
            .into_iter()
            .chain(own.map(|m| sent(notch, m)))
            .collect();
        assert_eq!(MISSED.with(|m| m.borrow_mut().take()), want);
        unsafe { island_wndproc(notch, WM_APP_FRAME, WPARAM(0), LPARAM(0)) };
        assert_eq!(MISSED.with(|m| m.borrow_mut().take_frames()), [9]);
    }

    #[test]
    fn a_fresh_notch_is_closed_and_quiet() {
        let window = Hidden::new();
        let st = AppState::new(Settings::default(), Store::default());
        let gpu = GpuShared::new(window.0).expect("Direct2D");
        let (m, on) = window::some_display();
        let n = Notch::new(window.0, &gpu, (m, &on), &st, 1.0).expect("notch");
        assert_eq!(n.hwnd, window.0);
        // Nadie lo toca ni lo ha tocado.
        assert!(!n.hovering && n.hits.is_empty() && n.input.mouse.get().is_none());
        assert!(!n.dbl_press && !n.click_wait && n.peek_end_at.is_none());
        assert_eq!(n.left_at, f64::NEG_INFINITY);
        assert!(matches!(n.mode, Mode::Closed) && !n.expanded && !n.planner_open);
        assert!(!n.shown && !n.last_motion && !n.hidden() && !n.alert && n.outgoing.is_none());
        assert_eq!(n.island.target(), geom_for_mode(&Mode::Closed, &st, &n.view, false));
        assert!(n.view.drop_zone.is_none());
        // Sin GPU ni nada pintado hasta que se enseñe.
        assert!(
            !n.gfx.gpu_active() && !gpu.touched() && !gpu.leaving() && !n.big_surface && n.mask.is_none() && n.prev_canvas_px.is_none()
        );
        assert_eq!(n.surface, Surface::default());
        assert!(!n.text_focus && !n.blur_on_release && n.keyboard.owes_nothing() && n.ime_caret.is_none());
    }

    #[test]
    fn a_keyboard_given_with_the_app_lent_is_settled_later() {
        let notch = Hidden::new();
        unsafe { island_wndproc(notch.0, WM_ACTIVATE, WPARAM(1), LPARAM(0)) };
        assert_eq!(notch.queued(WM_APP_SETTLE_FOCUS), 1);
        assert_eq!(MISSED.with(|m| m.borrow_mut().take()), [], "no se repite tal cual");
    }

    #[test]
    fn what_windows_says_once_is_not_lost_with_the_app_lent() {
        // El icono y el AppBar tras reiniciar el shell, la sesión, la energía
        // y la hora (A26). Vuelven por la cola de Windows, que no admite el de
        // la energía que trae un puntero.
        use windows::Win32::System::Power::POWERBROADCAST_SETTING;
        use windows::Win32::System::SystemServices::{GUID_ACDC_POWER_SOURCE, GUID_SESSION_DISPLAY_STATUS};
        let shell = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        let helper = Hidden::new();
        let setting = |guid, v| POWERBROADCAST_SETTING {
            PowerSetting: guid,
            DataLength: 4,
            Data: [v],
        };
        let (plug, screen) = (setting(GUID_ACDC_POWER_SOURCE, 1), setting(GUID_SESSION_DISPLAY_STATUS, 1));
        let at = |s: &POWERBROADCAST_SETTING| s as *const _ as isize;
        let sent = [
            (shell, 0, 0),
            (WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK, 1),
            (WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC as usize, 0),
            (WM_POWERBROADCAST, PBT_POWERSETTINGCHANGE as usize, at(&plug)),
            (WM_POWERBROADCAST, PBT_POWERSETTINGCHANGE as usize, at(&screen)),
            (WM_TIMECHANGE, 0, 0),
        ];
        for (msg, wp, lp) in sent {
            unsafe { helper_wndproc(helper.0, msg, WPARAM(wp), LPARAM(lp)) };
        }
        repost_missed();
        for (msg, wp, lp) in sent {
            let mut got = MSG::default();
            let back = unsafe { PeekMessageW(&mut got, helper.0, msg, msg, PM_REMOVE) }.as_bool();
            let (wp, lp) = match (msg, wp as u32) {
                // El de la pantalla dice además cómo queda.
                (WM_POWERBROADCAST, PBT_POWERSETTINGCHANGE) if lp == at(&screen) => (services::power::SCREEN_MARK, 1),
                (WM_POWERBROADCAST, PBT_POWERSETTINGCHANGE) => (PBT_APMPOWERSTATUSCHANGE as usize, 0),
                _ => (wp, lp),
            };
            assert!(back, "{msg:#x}");
            assert_eq!((got.message, got.wParam.0, got.lParam.0), (msg, wp, lp));
        }
        // Los demás, como siempre: a Windows y sin guardar.
        unsafe { helper_wndproc(helper.0, WM_NULL, WPARAM(0), LPARAM(0)) };
        assert!(MISSED.with(|m| m.borrow_mut().take()).is_empty());
    }

    /// Una ventana que no se enseña.
    pub(super) struct Hidden(pub(super) HWND);

    impl Hidden {
        pub(super) fn new() -> Self {
            let made = unsafe {
                CreateWindowExW(
                    WS_EX_TOOLWINDOW,
                    w!("STATIC"),
                    w!(""),
                    WS_POPUP,
                    0,
                    0,
                    10,
                    10,
                    None,
                    None,
                    None,
                    None,
                )
            };
            Hidden(made.expect("ventana"))
        }

        fn rect(&self) -> RECT {
            let mut r = RECT::default();
            unsafe { GetWindowRect(self.0, &mut r) }.unwrap();
            r
        }

        /// Cuántos `msg` tiene en la cola; los quita.
        fn queued(&self, msg: u32) -> usize {
            let mut got = MSG::default();
            std::iter::from_fn(|| {
                unsafe { PeekMessageW(&mut got, self.0, msg, msg, PM_REMOVE) }
                    .as_bool()
                    .then_some(())
            })
            .count()
        }
    }

    impl Drop for Hidden {
        fn drop(&mut self) {
            unsafe {
                let _ = DestroyWindow(self.0);
            }
        }
    }

    #[test]
    fn a_change_of_screens_with_the_app_lent_is_not_lost() {
        // Llega una vez y no se repite: sin esto el notch se quedaba donde
        // estaba. El puntero de `WM_SETTINGCHANGE` no vale después; el repaso
        // de las pantallas no lo necesita.
        let kept = || MISSED.with(|m| m.borrow_mut().take_screens());
        for msg in [WM_DISPLAYCHANGE, WM_SETTINGCHANGE] {
            unsafe { helper_wndproc(HWND(7 as _), msg, WPARAM(0), LPARAM(0)) };
            assert!(kept(), "{msg:#x}");
        }
        // El del notch, además, no llega a Windows, que lo cambiaría de
        // tamaño por su cuenta.
        let notch = Hidden::new();
        let before = notch.rect();
        let asked = RECT {
            left: 50,
            top: 60,
            right: 350,
            bottom: 160,
        };
        let r = unsafe {
            island_wndproc(
                notch.0,
                WM_DPICHANGED,
                WPARAM(120 | 120 << 16),
                LPARAM(&asked as *const RECT as isize),
            )
        };
        assert!(kept(), "WM_DPICHANGED");
        assert_eq!((r, notch.rect()), (LRESULT(0), before));
    }

    #[test]
    fn another_window_in_front_paints_nothing() {
        assert_eq!(seen_by(&AppEvent::Foreground), Seen::Nobody);
        // El cristal lo pinta su notch, al ritmo ambiental (D196).
        assert_eq!(seen_by(&AppEvent::Backdrop), Seen::Nobody);
        assert_eq!(seen_by(&AppEvent::RustyLook), Seen::Nobody);
        // Lo que solo se ve abierto no despierta los demás.
        let volume = AppEvent::Volume {
            level: 0.5,
            muted: true,
            user: true,
        };
        for ev in [volume, AppEvent::ShelfStat(Vec::new()), AppEvent::Brightness(3)] {
            assert_eq!(seen_by(&ev), Seen::Open);
        }
        for ev in [AppEvent::Fullscreen, AppEvent::Media(None), AppEvent::Resumed] {
            assert_eq!(seen_by(&ev), Seen::All);
        }
    }

    #[test]
    fn every_notch_paints_again_when_the_gpu_goes() {
        // Lo que se veía estaba en la ventana visual, que se esconde: el que no
        // pinte un frame por software queda invisible.
        assert_eq!(timer_seen(TIMER_GPU_IDLE, false), Seen::All);
        let code = own_code();
        let arm = &code[code.find("            TIMER_GPU_IDLE => {").unwrap()..];
        let arm = &arm[..arm.find("\n            }\n").unwrap()];
        let (each, all) = (
            arm.find("for_each_notch(&mut |app| app.n.gfx.release_gpu_for_idle())"),
            arm.find("self.gpu.release()"),
        );
        assert!(each.unwrap() < all.unwrap(), "cada uno suelta lo suyo antes que el dispositivo");
    }

    #[test]
    fn a_common_timer_paints_who_shows_it() {
        assert_eq!(timer_seen(TIMER_MINUTE, false), Seen::All);
        // La mascota sale en todos los cerrados a la vez, menos en uno tapado.
        assert_eq!(timer_seen(TIMER_MASCOT, false), Seen::InSight);
        // El segundero del Pomodoro es de su página; un cambio de fase, de todos.
        assert_eq!(timer_seen(TIMER_POMODORO, false), Seen::Open);
        assert_eq!(timer_seen(TIMER_POMODORO, true), Seen::All);
        for quiet in [TIMER_SAVE, TIMER_SAVE_SETTINGS, TIMER_SERVICES, TIMER_DISPLAYS, TIMER_LOOK] {
            assert_eq!(timer_seen(quiet, true), Seen::Nobody);
        }
        assert!(shows_closed(&Command::Count(WATER, 250)) && shows_closed(&Command::Media(MediaCmd::PlayPause)));
        // Arrastrar el volumen o la barra no repinta los demás.
        assert!(!shows_closed(&Command::SetVolume(0.4)) && !shows_closed(&Command::Media(MediaCmd::Seek(3.0))));
    }

    /// Con otro calendario, el primer frame de un día nuevo ya lleva su fecha:
    /// al volver de suspender no hay que esperar al `TIMER_MINUTE` siguiente,
    /// que hasta un minuto después la dejaba en gregoriano (D195).
    #[test]
    fn a_frame_on_a_new_day_asks_for_its_date_before_drawing() {
        let code = own_code();
        let frame = code.split("\n    fn frame(").nth(1).unwrap();
        let steps = ["self.refresh_time();", "self.renew_day();", "self.layout_surface();"].map(|s| frame.find(s));
        assert!(steps.iter().all(Option::is_some) && steps.is_sorted(), "{steps:?}");
    }

    #[test]
    fn an_existing_install_gets_the_welcome_once_and_only_after_the_news() {
        // D182 y D320: con un `settings.json` de la 0.2.0 la bienvenida nunca
        // es lo primero, lo abra el usuario o Windows (ni la ventana ni su
        // aviso): salen las novedades y, al cerrarlas, ella; una sola vez.
        let dir = std::env::temp_dir().join(format!("notchi-welcome-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        let read = |text: Option<&str>| {
            let _ = std::fs::remove_file(&path);
            if let Some(t) = text {
                std::fs::write(&path, t).unwrap();
            }
            // Lo mismo que hace `run` al arrancar.
            let (raw, out) = notchi_core::settings_edit::load(&path);
            let mut s = raw.sanitized();
            let first_run = out == LoadOutcome::Missing;
            welcome::start(&mut s, first_run, welcome::LOOK_VERSION);
            (s, first_run)
        };
        let openings = |first_run: bool| {
            [vec![], vec!["--startup".to_string()], vec!["--settings".to_string()]]
                .map(|args| welcome::opening(first_run, welcome::by_user(&args, false), false))
        };
        let news_of = |s: &Settings, running: &str| news::at_start(news::RELEASES, &s.news_seen, running, s.news_on_update, true);
        for old in [
            r#"{"settings_version":6,"scale":1.2}"#,
            r#"{"settings_version":6,"scale":1.2,"welcome_done":false}"#,
        ] {
            let (mut s, first_run) = read(Some(old));
            assert_eq!(openings(first_run), [welcome::Opening::Nothing; 3], "{old}");
            let news::AtStart::Open(sheet) = news_of(&s, "0.3.0") else {
                panic!("{old}: salen las novedades")
            };
            assert!(sheet.leads_to_welcome(&s), "{old}: y detrás, la bienvenida");
            // Vistas y hecha, en los arranques siguientes no sale ninguna.
            s.news_seen = "0.3.0".into();
            s.welcome_done = true;
            let json = String::from_utf8(notchi_core::settings_edit::to_pretty(&s).unwrap()).unwrap();
            let (s, first_run) = read(Some(&json));
            assert_eq!(openings(first_run), [welcome::Opening::Nothing; 3]);
            assert_eq!(news_of(&s, "0.3.0"), news::AtStart::Nothing);
        }
        // Quien ya la hizo ve las novedades y nada detrás.
        let (s, _) = read(Some(r#"{"settings_version":14,"welcome_done":true}"#));
        let news::AtStart::Open(sheet) = news_of(&s, "0.3.0") else {
            panic!("salen las novedades")
        };
        assert!(!sheet.leads_to_welcome(&s));
        // Una instalación nueva, como siempre: la bienvenida sin novedades.
        use welcome::Opening::{Notice, Window};
        let (s, first_run) = read(None);
        assert_eq!(openings(first_run), [Window, Notice, Notice]);
        assert_eq!(news_of(&s, news::VERSION), news::AtStart::Nothing);
        let _ = std::fs::remove_dir_all(&dir);
        // Y es lo que hace la app: al arrancar decide `first_run`; lo de
        // detrás solo lo ponen las novedades que salen solas, y solo se mira
        // al cerrar la ventana, antes de soltarla. Abrirla la da por hecha.
        let code = own_code();
        let body = |f: &str| {
            let from = code.find(f).unwrap();
            &code[from..from + code[from..].find("\n    }\n").unwrap()]
        };
        assert!(code.contains("let first_run = s_out == LoadOutcome::Missing;"));
        assert_eq!(code.matches("welcome::opening(self.first_run, by_user, ").count(), 1);
        assert_eq!(code.matches(".set_welcome_after(").count(), 1);
        assert!(body("fn open_news(").contains(".set_welcome_after(welcome)"));
        assert_eq!(code.matches(".take_welcome(").count(), 1);
        let close = body("fn close_settings(");
        assert!(close.find(".take_welcome(").unwrap() < close.find("self.settings_win = None").unwrap());
        assert_eq!(code.matches("settings_win = None").count(), 1, "se suelta en un solo sitio");
        assert_eq!(code.matches("welcome_done").count(), 1);
        assert!(body("fn open_welcome(").contains("self.st.settings.welcome_done = true;"));
    }

    #[test]
    fn only_the_welcome_and_the_news_open_a_window_by_themselves() {
        // Límite 4 de la decisión 14: nada más lo hereda (D182, D200). Una
        // ventana que nadie pidió se abre sin foco, y eso solo lo piden la
        // bienvenida, la primera vez, y las novedades, una vez por versión.
        let all = all_code();
        let code: String = all.iter().map(|(_, c)| c.as_str()).collect::<Vec<_>>().join("\n");
        let count = |what: &str| code.matches(what).count();
        assert_eq!(count("self.open_welcome(false)"), 2, "la primera vez, o tras las novedades (D320)");
        assert_eq!(count(".open_welcome("), 3, "sola, y al pulsar Configurar");
        assert_eq!(count("self.open_news(sheet, false)"), 1);
        assert_eq!(count(".open_news("), 1, "sola; en Acerca de ya hay ventana");
        // La de la bienvenida, la de las novedades y la del aspecto nuevo, que
        // se pulsa: ninguna pide a mano que no tome el foco.
        let guides: Vec<&str> = code.lines().filter(|l| l.contains(".open_guide(")).collect();
        assert_eq!(guides.len(), 3, "{guides:#?}");
        for l in guides {
            assert!(l.ends_with(", focus);") || l.contains(", true)"), "{l}");
        }
        // Las novedades miran la pantalla donde se abrirían (D353).
        assert_eq!(count("self.serving(self.target(), &mut |app| app.try_news_here())"), 1);
        // `try_news`: en sus tres momentos, al ver si quedó escrita la versión
        // y en la prueba de `sim`.
        assert_eq!(count("self.try_news()"), 5);
        assert_eq!(count("SettingsWindow::open("), 1);
        assert_eq!(count(".open_settings_with("), 2, "al pedirla y en `open_guide`");
        assert!(!code.contains("open_settings_with(false)"));
        // La de Configuración, con foco: siempre la pide alguien. Desde el
        // menú de la bandeja, un gesto o una tecla (`Action::Settings`), otra
        // instancia (Abrir en Rusty Files) y `open_settings_at`: al arrancar
        // con `--settings`, la orden con sección y el engranaje. Una llamada
        // nueva tiene que ser de algo que el usuario pulsó.
        assert_eq!(count(".open_settings()"), 4);
        assert_eq!(count(".open_settings_at("), 3);
        // Y ninguna otra parte del programa crea ventanas ni diálogos: el
        // notch de cada pantalla elegida (el primero y los de `add_notch`) y
        // su capa de la GPU, la auxiliar oculta, la oculta de los
        // avisos del shell y la de Configuración. Los diálogos de archivo
        // salen de sus botones.
        let made = |what: &[&str]| -> Vec<(&str, usize)> {
            let n = |c: &str| what.iter().map(|w| c.matches(w).count()).sum::<usize>();
            all.iter().map(|(f, c)| (f.as_str(), n(c))).filter(|x| x.1 > 0).collect()
        };
        let windows = ["CreateWindowExW(", "CreateWindowExA(", "CreateWindowW(", "CreateWindowA("];
        assert_eq!(
            made(&windows),
            [("services/shell_hook.rs", 1), ("settings_window/mod.rs", 1), ("window.rs", 3)]
        );
        assert_eq!(made(&["MessageBox", "TaskDialog", "DialogBox", "CreateDialog"]), []);
        assert_eq!(made(&[".Show("]), [("file_dialog.rs", 2)]);
        let own = ["::create_island_window(", "::create_visual_window(", "::create_helper_window("];
        assert_eq!(made(&own), [("app/notches.rs", 1), ("app.rs", 2), ("gfx.rs", 1)]);
    }

    #[test]
    fn the_keyboard_is_taken_and_given_back_in_one_place() {
        // Quien traiga una ventana al frente por su cuenta se salta a quién hay
        // que devolver el teclado, y el log (D290). Las que quedan son de algo
        // que el usuario pidió ver: Configuración y la ventana de lo que suena.
        let all = all_code();
        let calls: Vec<(&str, usize)> = all
            .iter()
            .map(|(f, c)| (f.as_str(), c.matches(" SetForegroundWindow(").count()))
            .filter(|x| x.1 > 0)
            .collect();
        assert_eq!(calls, [("focus.rs", 2), ("settings_window/mod.rs", 2), ("shell.rs", 1)]);
        // El notch suelta el teclado antes de que el menú apunte de quién es.
        let code = own_code();
        let menu = &code[code.find("Deferred::Menu(pt) => {").unwrap()..];
        assert!(menu.find("app.let_go_of_keyboard()").unwrap() < menu.find("tray::show_menu(").unwrap());
    }

    #[test]
    fn what_is_not_saved_is_told_without_a_timer_or_a_window_of_its_own() {
        // El aviso sale por donde salen los demás, y volver a intentarlo es
        // cosa de un guardado o de abrir Configuración (D390).
        let code = own_code();
        let body = |name: &str| {
            let from = code.find(name).unwrap_or_else(|| panic!("falta {name}"));
            code[from..from + code[from..].find("\n    }\n").unwrap()].to_string()
        };
        for f in ["fn check_saves(", "fn retry_saves("] {
            let body = body(f);
            for never in ["self.arm(", "open_settings", "open_guide", "flush(", "thread"] {
                assert!(!body.contains(never), "{f} {never}");
            }
        }
        assert_eq!(code.matches("self.retry_saves()").count(), 1);
        assert!(body("fn open_settings_with(").contains("self.retry_saves()"));
        assert_eq!(code.matches("self.check_saves()").count(), 1, "solo cuando algo cambia");
        // Apuntado antes de enseñarlo: si no, saldría en cada minuto.
        let next = body("fn show_next_alert(");
        assert!(next.find("self.unsaved.told(").unwrap() < next.find("PeekKind::Unsaved(").unwrap());
    }

    #[test]
    fn the_news_are_written_as_seen_before_they_open() {
        // Si no se puede escribir, saldrían en cada arranque (D200).
        let code = own_code();
        let from = code.find("fn try_news_here(").unwrap();
        let body = &code[from..from + code[from..].find("\n    }\n").unwrap()];
        let at = |what: &str| body.find(what).unwrap_or_else(|| panic!("falta {what}"));
        assert!(at("around.free()") < at("self.save_settings_now()"));
        assert!(at("self.save_settings_now()") < at("self.saver.written("));
        assert!(at("self.saver.written(") < at("self.open_news("));
        // Sin parar la interfaz mientras se escribe.
        assert!(!body.contains("flush") && !body.contains("wait"), "{body}");
        // Se mira antes de volver a guardar, que borraría el fallo, y lo que
        // no llegó a abrirse no queda por visto al salir.
        let tick = &code[code.find("            TIMER_SAVE_SETTINGS => {").unwrap()..];
        assert!(tick.find("self.try_news()").unwrap() < tick.find("self.save_settings_now()").unwrap());
        let quit = &code[code.find("fn shutdown(").unwrap()..];
        assert!(quit.find("self.unmark_news()").unwrap() < quit.find("self.save_settings_now()").unwrap());
    }

    #[test]
    fn asking_once_for_the_full_screen_leaves_nothing_behind() {
        // Con "Esconder a pantalla completa" apagado no hay vigilante, y las
        // novedades también esperan (D200).
        let main = window::some_display().0.handle;
        let _ = services::fullscreen::covers_now(main);
        assert!(!services::fullscreen::covers(main), "sin vigilante, no queda nada puesto");
    }

    #[test]
    fn only_the_switch_and_the_question_write_the_run_key() {
        // Importar, restablecer, un perfil o una skin pasan por
        // `apply_settings`, que no da órdenes para la clave Run (D182).
        let code = own_code();
        let from = code.find("fn apply_settings(").unwrap();
        let body = &code[from..from + code[from..].find("\n    }").unwrap()];
        assert!(!body.contains("SetAutostart"));
    }

    #[test]
    fn the_shelf_keeps_only_the_thumbnails_near_what_is_seen() {
        let all: Vec<String> = (0..1_000).map(|i| format!("C:\\f{i}")).collect();
        let order: Vec<&str> = all.iter().map(String::as_str).collect();
        let mut thumbs = std::collections::HashMap::new();
        let mut most = 0;
        for i in 0..all.len() {
            if !thumbs.contains_key(&all[i]) {
                trim_thumbs(&mut thumbs, &order, &all[i]);
                thumbs.insert(all[i].clone(), ());
            }
            most = most.max(thumbs.len());
            for seen in &all[i.saturating_sub(8)..=i] {
                assert!(thumbs.contains_key(seen), "{seen} estaba a la vista y se quitó");
            }
        }
        assert!(most <= THUMBS_MAX, "{most} a la vez");
        // Con pocas, ninguna sale.
        let mut few: std::collections::HashMap<String, ()> = all[..50].iter().map(|p| (p.clone(), ())).collect();
        trim_thumbs(&mut few, &order, &all[900]);
        assert_eq!(few.len(), 50);
    }

    #[test]
    fn the_limits_reach_what_enforces_them() {
        use notchi_core::limits::Limit;
        let mut s = Settings::default();
        s.limits.set(Limit::Shelf, 500);
        let mut st = AppState::new(s, Store::default());
        assert_eq!(st.store.shelf.limits.get(Limit::Shelf), 500);
        st.settings.limits.set(Limit::Tasks, 50);
        st.apply_limits();
        assert_eq!(st.store.todo.limits, st.settings.limits);
        assert_eq!(st.clips.limits, st.settings.limits);
        // Y quien cambia los ajustes los vuelve a pasar.
        let code = own_code();
        let from = code.find("fn apply_settings(").unwrap();
        assert!(code[from..from + code[from..].find("\n    }\n").unwrap()].contains("self.st.apply_limits()"));
    }

    #[test]
    fn importing_leaves_autostart_as_it_was() {
        // La ventana enseña la clave Run encendida y lo guardado dice que no:
        // importar no es tocar el interruptor.
        let mut saved = Settings::default();
        saved.autostart = false;
        let before = shown_settings(&saved, Some(true));
        let file = notchi_core::settings_edit::export(&Settings::default());
        let new = notchi_core::settings_edit::import(file.as_bytes(), &before).unwrap();
        let (new, order) = settle_autostart(&before, new, &saved);
        assert!(!new.autostart && order.is_none());
        // Los dos sitios que traen ajustes de la ventana pasan por ahí.
        let code = own_code();
        for name in ["fn import_settings(", "fn handle_settings("] {
            let from = code.find(name).unwrap();
            let body = &code[from..from + code[from..].find("\n    }\n").unwrap()];
            assert!(body.contains("self.apply_from_window("), "{name}");
            assert!(!body.contains("self.apply_settings("), "{name}");
        }
    }

    #[test]
    fn the_same_profile_again_keeps_the_way_back() {
        let before = Settings::default();
        let mut undo = None;
        remember_profile(&mut undo, Profile::Light, before.clone(), vec!["mascot"]);
        remember_profile(&mut undo, Profile::Light, Profile::Light.apply(&before), Vec::new());
        let (_, old, keys) = undo.expect("sigue pudiendo volver");
        assert_eq!((old, keys), (before, vec!["mascot"]));
    }

    #[test]
    fn a_transparent_skin_still_catches_the_mouse_by_software() {
        // Por software, el mapa de bits es lo que coge el ratón: con fondo y
        // borde al 0 % (D180), el cuerpo tiene que seguir teniendo alfa.
        let mut g = Gfx::software(96.0, HWND::default()).expect("Direct2D por software");
        g.set_surface(200, 60).expect("DIB");
        let skin = notchi_core::skin::Skin {
            ground_alpha: Some(0.0),
            border_alpha: Some(0.0),
            ..Default::default()
        };
        g.set_look(skin.params(notchi_core::settings::Style::Classic, None).look);
        {
            let full = RECT {
                left: 0,
                top: 0,
                right: 200,
                bottom: 60,
            };
            let mut c = g.begin(full).expect("begin");
            paint_body(&mut c, Rect::new(40.0, 0.0, 120.0, 30.0), 14.0, 10.0);
        }
        g.end().expect("end");
        let (w, _, px) = g.pixels();
        let alpha = |x: i32, y: i32| px[((y * w + x) * 4 + 3) as usize];
        assert!(alpha(100, 15) > 0, "el centro del cuerpo");
        assert!(alpha(45, 25) > 0, "cerca de una esquina");
        assert_eq!(alpha(10, 50), 0, "fuera, nada");
    }

    /// Un notch pintado sin pantalla, a 192 ppp, con el estilo y la skin de
    /// `s`: el de verdad, salvo el cristal (que es de la GPU).
    fn paint_notch(s: Settings, mode: &Mode) -> Gfx {
        // Parado, para que dos pasadas den la misma imagen.
        const NOW: f64 = super::readme_shots::NOW;
        let mut st = AppState::new(s, Store::default());
        st.power.has_battery = true;
        st.power.percent = Some(72);
        st.volume = crate::state::VolumeState {
            level: 0.6,
            muted: false,
            known: true,
        };
        st.local = LocalDateTime {
            year: 2026,
            month: 11,
            day: 3,
            hour: 18,
            minute: 9,
            second: 0,
        };
        let song = r#"{"media":{"title":"Un verano","artist":"Los Ejemplos","app":"Música","duration":200,"position":70,"playing":true,"art":"square"}}"#;
        if let Some(AppEvent::Media(m)) = crate::sim::parse(song) {
            st.media = m;
        }
        if let Some(m) = st.media.as_mut() {
            m.timeline.sampled_at = NOW;
        }
        if matches!(mode, Mode::Rest) {
            st.mascot = Some(Mascot::new(NOW - 5.0, 1, SLEEP_AFTER_S));
        }
        let skin = st.settings.skin.params(st.settings.style, None);
        let mut g = Gfx::software(192.0, HWND::default()).expect("Direct2D por software");
        g.set_look(skin.look);
        g.set_accents(skin.accents);
        let mut view = View::new(&st);
        // Dos veces: la primera mide el ancho que piden las piezas.
        for _ in 0..2 {
            let geom = geom_for_mode(mode, &st, &view, false);
            let (w, h) = (geom.w + 32.0, geom.h + 8.0);
            let (pw, ph) = ((w * 2.0).round() as i32, (h * 2.0).round() as i32);
            g.set_surface(pw, ph).expect("DIB");
            let full = RECT {
                left: 0,
                top: 0,
                right: pw,
                bottom: ph,
            };
            let mut c = g.begin(full).expect("begin");
            let body = Rect::new(16.0, 0.0, geom.w, geom.h);
            paint_body(&mut c, body, skin.radius(geom.r), skin.shoulder(shoulder_for(geom.r)));
            draw_content(&mut c, &mut Input::default(), &mut Vec::new(), &mut st, &mut view, mode, body, NOW);
            g.end().expect("end");
        }
        g
    }

    #[test]
    fn the_candidate_looks_paint() {
        // Los candidatos a valor de serie de las hojas de la fase 9 (D182):
        // `tools/look_sheets.py` los guarda y los pone unos junto a otros.
        use notchi_core::closed_layout::{ClosedSettings, Piece, Slot, Swap, Width};
        use notchi_core::settings::{DateFormat, Style};
        let _es = notchi_core::i18n::scoped(notchi_core::i18n::Lang::ES);
        let base = Settings::default();
        let closed = |c: ClosedSettings| Settings {
            closed: c,
            ..Settings::default()
        };
        let now = base.closed;
        let mut tiles: Vec<(String, Settings, Mode)> = Vec::new();
        for (name, style) in [("clasico", Style::Classic), ("ahumado", Style::Smoke), ("claro", Style::Light)] {
            let s = Settings {
                style,
                ..Settings::default()
            };
            tiles.push((format!("estilo-{name}-cerrado"), s.clone(), Mode::Closed));
            tiles.push((format!("estilo-{name}-abierto"), s, Mode::Open(PageKind::Music)));
        }
        let none = Swap::default();
        let bare = ClosedSettings {
            left: Piece::Nothing,
            center: Piece::Time,
            right: Piece::Nothing,
            while_pomodoro: none,
            while_music: none,
            while_video: none,
            ..now
        };
        let date = ClosedSettings {
            left: Piece::Battery,
            center: Piece::DateTime,
            while_music: Swap {
                piece: Piece::Equalizer,
                slot: Slot::Right,
            },
            ..bare
        };
        for (name, c) in [
            ("hoy", now),
            ("fecha", date),
            ("hora", bare),
            (
                "cancion",
                ClosedSettings {
                    center: Piece::Song,
                    ..now
                },
            ),
            ("agua", ClosedSettings { left: Piece::Water, ..now }),
            (
                "ancho-compacto",
                ClosedSettings {
                    width: Width::Compact,
                    ..now
                },
            ),
            (
                "ancho-normal",
                ClosedSettings {
                    width: Width::Normal,
                    ..now
                },
            ),
            ("ancho-ancho", ClosedSettings { width: Width::Wide, ..now }),
        ] {
            tiles.push((format!("cerrado-{name}"), closed(c), Mode::Closed));
        }
        for (name, f) in [
            ("completa", DateFormat::Full),
            ("corta", DateFormat::Short),
            ("dia-y-mes", DateFormat::DayMonth),
            ("numeros", DateFormat::Numeric),
        ] {
            let mut s = closed(date);
            s.date_format = f;
            tiles.push((format!("fecha-{name}"), s, Mode::Closed));
        }
        for (name, corners, shoulders) in [("hoy", 1.0, MAX_SHOULDER), ("menos", 0.6, MAX_SHOULDER), ("sin-hombros", 1.0, 2.0)] {
            let mut s = Settings::default();
            s.skin.corners = corners;
            s.skin.shoulders = shoulders;
            tiles.push((format!("forma-{name}"), s, Mode::Open(PageKind::Music)));
        }
        for (name, accent) in [
            ("azul", ""),
            ("violeta", "#A78BFA"),
            ("turquesa", "#2DD4BF"),
            ("naranja", "#FF8A3D"),
        ] {
            let mut s = Settings::default();
            s.skin.accent = accent.into();
            tiles.push((format!("acento-{name}"), s, Mode::Peek(PeekKind::Welcome)));
        }
        for p in Profile::ALL {
            let name = p.key();
            tiles.push((format!("perfil-{name}"), p.apply(&base), Mode::Closed));
        }
        tiles.push(("reposo-mascota".into(), base.clone(), Mode::Rest));
        tiles.push(("reposo-sin-mascota".into(), base.clone(), Mode::Closed));
        let minimal = Settings { minimal: true, ..base };
        tiles.push(("reposo-minimalista".into(), minimal, Mode::Closed));
        for (name, s, mode) in tiles {
            let g = paint_notch(s, &mode);
            let (w, h, px) = g.pixels();
            let mid = ((h / 4 * w + w / 2) * 4 + 3) as usize;
            // La raya del minimalista mide 6 dp de alto.
            assert!(px[mid] > 0 || name.contains("minimalista"), "{name}: vacío");
            crate::paint_bench::dump(&g, &format!("hoja-{name}"));
        }
    }

    #[test]
    fn the_notice_of_a_rule_shows_its_whole_text() {
        let _es = notchi_core::i18n::scoped(notchi_core::i18n::Lang::ES);
        let long = "Un aviso escrito por el usuario que llega hasta las ochenta letras de una regla";
        assert!(long.chars().count() <= notchi_core::rules::NOTICE_MAX);
        let mut texts = vec![("corto", "Levántese y estírese un momento"), ("largo", long)];
        for lang in notchi_core::i18n::Lang::all() {
            let _l = notchi_core::i18n::scoped(lang);
            texts.push((lang.tag(), rules_run::DOWNLOADED.get()));
        }
        let mut bad = Vec::new();
        for (name, text) in texts {
            let mode = Mode::Peek(PeekKind::Rule { text: text.into() });
            let g = paint_notch(Settings::default(), &mode);
            let d = g.drawn.iter().rfind(|d| d.text == text).expect("el texto entero");
            if d.cut {
                bad.push(format!("{name}: {text}"));
            }
            crate::paint_bench::dump(&g, &format!("aviso-regla-{name}"));
        }
        assert!(bad.is_empty(), "cortados:\n{}", bad.join("\n"));
    }

    #[test]
    fn only_the_regional_settings_change_is_intl() {
        let intl: Vec<u16> = "intl\0".encode_utf16().collect();
        let other: Vec<u16> = "ImmersiveColorSet\0".encode_utf16().collect();
        let short: Vec<u16> = "in\0".encode_utf16().collect();
        assert!(setting_is_intl(LPARAM(intl.as_ptr() as isize)));
        assert!(!setting_is_intl(LPARAM(other.as_ptr() as isize)));
        assert!(!setting_is_intl(LPARAM(short.as_ptr() as isize)));
        assert!(!setting_is_intl(LPARAM(0)));
    }

    #[test]
    fn only_a_finished_drop_watches_what_went_out() {
        let items = [(1, r"C:\a.txt"), (2, r"E:\b.jpg"), (3, r"C:\c.txt")];
        let parsed = vec![r"C:\a.txt".to_string(), r"C:\c.txt".to_string()];
        // Soltado: solo lo que salió de verdad (E:\b.jpg no se pudo leer).
        assert_eq!(watched_after_drag(true, &parsed, &items), vec![1, 3]);
        // Cancelado con Escape o fallido: nada.
        assert!(watched_after_drag(false, &parsed, &items).is_empty());
        assert!(watched_after_drag(true, &[], &items).is_empty());
    }

    #[test]
    fn drag_skips_missing_and_dead_shares() {
        assert!(drag_skips(Some(&PathInfo::Missing), false));
        assert!(drag_skips(Some(&PathInfo::File(3)), true));
        assert!(drag_skips(None, true));
        assert!(!drag_skips(None, false));
        assert!(!drag_skips(Some(&PathInfo::Folder), false));
    }

    #[test]
    fn next_recheck_stops_after_a_minute() {
        assert_eq!(next_recheck(0.0), Some(1.0));
        assert_eq!(next_recheck(1.0), Some(4.0));
        assert_eq!(next_recheck(30.0), Some(30.0));
        assert_eq!(next_recheck(60.0), None);
        // Un temporizador que llega un poco antes no repite la misma comprobación.
        assert!(next_recheck(0.99).is_some_and(|s| s > 3.9));
    }

    #[test]
    fn accepts_drop_refuses_with_the_planner_open() {
        use notchi_core::shelf::DropVerdict::*;
        assert_eq!(accepts_drop(true, true, false, Keep(1)), (false, false));
        assert_eq!(accepts_drop(true, false, true, Keep(1)), (false, false));
        assert_eq!(accepts_drop(true, false, false, Full), (true, false));
        assert_eq!(accepts_drop(true, false, false, Room(2)), (true, false));
        assert_eq!(accepts_drop(true, false, false, Keep(3)), (true, true));
        assert_eq!(accepts_drop(true, false, false, Nothing), (false, false));
    }

    #[test]
    fn open_wins_over_peek() {
        let peek = PeekKind::Counter(WATER);
        assert_eq!(
            target_mode_for(true, false, PageKind::Water, false, false, Some(&peek), None, false),
            Mode::Open(PageKind::Water)
        );
    }

    #[test]
    fn planner_wins_when_open() {
        let peek = PeekKind::Counter(WATER);
        assert_eq!(
            target_mode_for(true, true, PageKind::Todo, false, false, None, None, false),
            Mode::Planner
        );
        assert_eq!(
            target_mode_for(true, true, PageKind::Todo, false, false, Some(&peek), None, false),
            Mode::Planner
        );
        assert_eq!(
            target_mode_for(true, false, PageKind::Todo, false, false, None, None, false),
            Mode::Open(PageKind::Todo)
        );
    }

    #[test]
    fn planner_size_fits_the_work_area() {
        let near = |(w, h): (f32, f32), (ew, eh): (f32, f32)| (w - ew).abs() < 0.1 && (h - eh).abs() < 0.1;
        assert_eq!(planner_size(1920.0, 1040.0), (760.0, 460.0));
        assert!(near(planner_size(910.0, 480.0), (760.0, 445.7)), "{:?}", planner_size(910.0, 480.0));
        assert!(near(planner_size(700.0, 400.0), (632.0, 369.5)), "{:?}", planner_size(700.0, 400.0));
        assert_eq!(planner_size(400.0, 200.0), (600.0, 360.0));
    }

    /// El planificador, donde lo ponía el código de `34b05e1`: encoge en la
    /// pantalla pequeña y baja con una barra arriba (D64).
    #[test]
    fn the_planner_window_is_where_it_was() {
        let i = Island::new(Geom::new(150.0, 30.0, 14.0));
        let window = |rect: [i32; 4], work: [i32; 4], dpi| {
            let [rect, work] = [rect, work].map(|[left, top, right, bottom]| RECT { left, top, right, bottom });
            let on = window::MonitorInfo {
                handle: 0,
                rect,
                work,
                dpi,
            }
            .screen();
            let (avail_w, avail_h) = on.room(1.0);
            let (w, h) = planner_size(avail_w, avail_h);
            let r = displays::place(&on, surface_dip(&i, w.max(pages::LYRICS_W), h.max(pages::PAGE_H)), 1.0);
            (r.left, r.top, r.right, r.bottom)
        };
        let full = [0, 0, 1920, 1080];
        assert_eq!(window(full, [0, 0, 1920, 1032], 96), (527, 0, 1393, 495));
        assert_eq!(window(full, [0, 48, 1920, 1080], 96), (527, 48, 1393, 543));
        let laptop = [0, 0, 1366, 768];
        assert_eq!(window(laptop, [0, 0, 1366, 728], 144), (33, 0, 1333, 728));
        assert_eq!(window(laptop, [0, 0, 1366, 728], 192), (-31, 0, 1397, 780));
        assert_eq!(
            window([1920, -420, 3000, 1500], [1920, -420, 3000, 1452], 192),
            (1762, -420, 3158, 570)
        );
    }

    #[test]
    fn keep_big_surface_until_the_outline_settles() {
        assert!(keep_big_surface(true, true));
        assert!(keep_big_surface(true, false));
        assert!(keep_big_surface(false, false));
        assert!(!keep_big_surface(false, true));
    }

    #[test]
    fn peek_shows_while_closed() {
        let peek = PeekKind::Counter(WATER);
        assert_eq!(
            target_mode_for(false, false, PageKind::Music, false, false, Some(&peek), None, false),
            Mode::Peek(PeekKind::Counter(WATER))
        );
        assert_eq!(
            target_mode_for(false, false, PageKind::Music, false, false, None, None, false),
            Mode::Closed
        );
        let task = PeekKind::Task(3);
        assert_eq!(
            target_mode_for(false, false, PageKind::Todo, false, false, Some(&task), None, false),
            Mode::Peek(PeekKind::Task(3))
        );
    }

    #[test]
    fn a_stale_peek_timer_does_nothing() {
        // Un TIMER_PEEK reenviado tras abrirse el notch (o ya sin aviso) no
        // toca el puntero ni el notch (D78).
        assert_eq!(peek_expiry(false, false, true, true), PeekExpiry::Ignore);
        assert_eq!(peek_expiry(false, true, true, false), PeekExpiry::Ignore);
        assert_eq!(peek_expiry(false, false, false, false), PeekExpiry::Ignore);
    }

    #[test]
    fn a_peek_under_the_pointer_holds_and_one_away_ends() {
        assert_eq!(peek_expiry(true, false, true, false), PeekExpiry::Hold);
        assert_eq!(peek_expiry(true, false, true, true), PeekExpiry::Hold);
        assert_eq!(peek_expiry(true, false, false, false), PeekExpiry::End);
    }

    #[test]
    fn a_held_peek_gets_its_grace_when_the_pointer_leaves() {
        // Se sostenía y el puntero se fue: quedan PEEK_LEAVE_S antes de
        // caducar (D78).
        assert_eq!(peek_expiry(true, false, false, true), PeekExpiry::Grace);
    }

    #[test]
    fn a_mouse_move_resent_at_the_same_spot_is_not_a_move() {
        // Al terminar un aviso, Windows reenvía un WM_MOUSEMOVE donde ya
        // estaba el puntero: no es un movimiento y no abre el notch (D78).
        let at = Point::new(404.0, 25.0);
        assert!(!is_real_move(at, Some(at)));
        assert!(is_real_move(Point::new(396.0, 15.0), Some(at)));
        assert!(is_real_move(at, None));
    }

    #[test]
    fn a_pointer_over_what_a_closing_peek_leaves_does_not_enter() {
        // Cerrado, sin aviso y fuera de la forma final del notch: es lo que
        // queda de un aviso que se encoge (D78).
        assert!(!counts_as_entering(false, false, 10.0, false));
        assert!(counts_as_entering(false, false, 10.0, true));
        // Volver en menos de REOPEN_S a un notch que se cierra sí cuenta.
        assert!(counts_as_entering(false, false, 0.1, false));
        assert!(counts_as_entering(false, true, 10.0, false));
        assert!(counts_as_entering(true, false, 10.0, false));
    }

    #[test]
    fn peek_page_opens_the_right_page() {
        assert_eq!(peek_page(&PeekKind::Counter(WATER), &Settings::default()), Some(PageKind::Water));
        assert_eq!(peek_page(&PeekKind::Task(3), &Settings::default()), Some(PageKind::Todo));
        let net = PeekKind::Network { online: true, name: None };
        assert_eq!(peek_page(&net, &Settings::default()), None);
        let charger = PeekKind::Charger {
            charging: true,
            percent: None,
        };
        assert_eq!(peek_page(&charger, &Settings::default()), None);
    }

    #[test]
    fn hud_shows_while_closed() {
        let hud = HudKind::Volume { level: 45, muted: false };
        assert_eq!(
            target_mode_for(false, false, PageKind::Music, false, false, None, Some(&hud), false),
            Mode::Hud(hud.clone())
        );
        assert_eq!(
            target_mode_for(true, false, PageKind::Music, false, false, None, Some(&hud), false),
            Mode::Open(PageKind::Music)
        );
        assert_eq!(hud_tag(&hud), HudTag::Volume);
    }

    #[test]
    fn a_held_volume_key_is_one_hud() {
        // Cada evento de una tecla mantenida llega con el HUD a la vista.
        let showing = Showing::Hud(HudTag::Volume);
        for _ in 0..30 {
            assert_eq!(arrive(false, showing, Incoming::Hud(HudTag::Volume)), Verdict::Restart);
        }
    }

    #[test]
    fn a_hud_counts_as_closed_for_the_pointer() {
        // Con un HUD y sin aviso, el puntero entra en el notch como en el
        // cerrado: sobre la forma final sí, fuera de ella no (D92).
        assert!(counts_as_entering(false, false, 10.0, true));
        assert!(!counts_as_entering(false, false, 10.0, false));
    }

    #[test]
    fn fullscreen_blocks_like_an_open_notch() {
        assert!(blocked_by(true, false) && blocked_by(false, true) && !blocked_by(false, false));
        // A pantalla completa, un recordatorio espera y lo demás se pierde (D93).
        let blocked = blocked_by(false, true);
        assert_eq!(arrive(blocked, Showing::Nothing, Incoming::Reminder), Verdict::Wait);
        assert_eq!(arrive(blocked, Showing::Nothing, Incoming::System), Verdict::Drop);
        assert_eq!(arrive(blocked, Showing::Nothing, Incoming::Hud(HudTag::CapsLock)), Verdict::Drop);
    }

    #[test]
    fn pomodoro_waits_out_the_fullscreen() {
        assert_eq!(pomodoro_on_phase_end(false, false), PomodoroAction::Alert);
        assert_eq!(pomodoro_on_phase_end(true, true), PomodoroAction::Defer);
        // Al arrancar con un juego delante: visto, pero aún sin esconderse.
        assert_eq!(pomodoro_on_phase_end(false, true), PomodoroAction::Defer);
        // Recién quitado: escondido hasta que se atienda, que es quien avisa.
        assert_eq!(pomodoro_on_phase_end(true, false), PomodoroAction::Defer);
    }

    #[test]
    fn network_news_becomes_the_right_peek() {
        assert_eq!(
            net_peek(NetNews::Lost, Some("TestNet".into())),
            PeekKind::Network { online: false, name: None }
        );
        assert_eq!(
            net_peek(NetNews::Back, Some("TestNet".into())),
            PeekKind::Network {
                online: true,
                name: Some("TestNet".into())
            }
        );
        assert_eq!(net_peek(NetNews::Back, None), PeekKind::Network { online: true, name: None });
    }

    #[test]
    fn only_connected_audio_is_news() {
        assert!(headphones_news(true, true, false));
        assert!(!headphones_news(false, true, false), "desconectarse no avisa");
        assert!(!headphones_news(true, false, false), "un ratón o un teclado no avisan");
        assert!(!headphones_news(true, true, true), "en la calma tras suspensión no avisa");
    }

    #[test]
    fn brightness_is_quiet_after_charger_or_resume() {
        assert!(!brightness_news(104.9, Some(100.0), None), "a 4,9 s del cargador");
        assert!(brightness_news(105.0, Some(100.0), None));
        assert!(!brightness_news(102.0, None, Some(100.0)), "a 2 s de volver de suspensión");
        assert!(brightness_news(50.0, None, None));
    }

    #[test]
    fn the_log_notes_a_mute_made_from_the_notch() {
        assert!(volume_news((0.7, false), 0.7, true), "el botón de Música ya lo enseñaba");
        assert!(volume_news((0.7, true), 0.7, false));
        assert!(!volume_news((0.7, false), 0.72, false));
        assert!(volume_news((0.7, false), 0.75, false));
    }

    #[test]
    fn caps_and_language_become_huds() {
        // El primer valor de una fuente se guarda sin avisar; los demás sí.
        let mut caps = None;
        assert!(!changed_after_first(&mut caps, false));
        assert!(changed_after_first(&mut caps, true));
        assert!(changed_after_first(&mut caps, true), "Bloq Mayús pulsado avisa aunque ya estuviera");
        let mut lang = None;
        assert!(!changed_after_first(&mut lang, ("SPA".to_string(), "Spanish".to_string())));
        assert!(changed_after_first(&mut lang, ("ENG".to_string(), "US".to_string())));
    }

    #[test]
    fn fullscreen_is_looked_at_again_three_times() {
        // El estado del shell (`SHQueryUserNotificationState`) cambia sin
        // avisar: se vuelve a mirar a 1, 3 y 6 s de esconderse, y nada más.
        assert_eq!(fullscreen_recheck_ms(0), Some(1000));
        assert_eq!(fullscreen_recheck_ms(1), Some(2000));
        assert_eq!(fullscreen_recheck_ms(2), Some(3000));
        assert_eq!(fullscreen_recheck_ms(3), None);
        // Escondido, o si solo una regla espera a que acabe (D186).
        assert!(rechecks_fullscreen(true, false) && rechecks_fullscreen(false, true));
        assert!(!rechecks_fullscreen(false, false), "si nadie la espera, no se mira");
    }

    #[test]
    fn nothing_ambient_draws_while_hidden_by_a_fullscreen() {
        // El ecualizador pide frames ambientales; escondido no se dibujan.
        assert!(clock_active(false, true, false));
        assert!(!clock_active(false, true, true));
        assert!(clock_active(true, false, true), "una animación de verdad termina");
        assert!(!clock_active(false, false, false));
    }

    #[test]
    fn rest_shows_only_when_closed_and_free() {
        assert_eq!(
            target_mode_for(false, false, PageKind::Music, false, false, None, None, true),
            Mode::Rest
        );
        assert_eq!(
            target_mode_for(false, false, PageKind::Music, false, false, None, None, false),
            Mode::Closed
        );
        assert_eq!(
            target_mode_for(true, false, PageKind::Music, false, false, None, None, true),
            Mode::Open(PageKind::Music)
        );
    }

    #[test]
    fn a_peek_in_rest_returns_to_rest() {
        let peek = PeekKind::Counter(WATER);
        let hud = HudKind::CapsLock(true);
        assert_eq!(
            target_mode_for(false, false, PageKind::Music, false, false, Some(&peek), None, true),
            Mode::Peek(peek.clone())
        );
        assert_eq!(
            target_mode_for(false, false, PageKind::Music, false, false, None, Some(&hud), true),
            Mode::Hud(hud.clone())
        );
        assert_eq!(
            target_mode_for(false, false, PageKind::Music, false, false, None, None, true),
            Mode::Rest
        );
    }

    #[test]
    fn the_pomodoro_starts_at_launch_only_if_asked_and_its_page_is_on() {
        let mut s = Settings::default();
        assert!(!launch_starts_pomodoro(&s), "de serie, no");
        s.pomodoro.start_on_launch = true;
        assert!(launch_starts_pomodoro(&s));
        s.pages.pomodoro = false;
        assert!(!launch_starts_pomodoro(&s), "sin la página no hay Pomodoro");
    }

    #[test]
    fn the_mascot_blinks_at_thirty_fps() {
        // Un parpadeo de 150 ms a 8 fps (el ritmo del ecualizador) no se ve;
        // a 30 son 4-5 frames, y por software cuesta la mitad que a 60 (O47).
        assert_eq!(ambient_fps(false, true, 60.0), MASCOT_FPS);
        assert_eq!(ambient_fps(false, true, 144.0), MASCOT_FPS);
        assert_eq!(ambient_fps(false, true, 24.0), 24.0);
        assert_eq!(ambient_fps(false, false, 60.0), equalizer::FPS);
        assert_eq!(ambient_fps(true, false, 60.0), 30.0);
    }

    #[test]
    fn input_during_rest_is_noticed_even_without_raw_input() {
        // 30 s de reposo y la última entrada hace 5 s: hubo entrada que Raw
        // Input no trajo (una ventana elevada delante).
        assert!(missed_input(5.0, 30.0));
        assert!(!missed_input(30.5, 30.0), "sin entrada desde que empezó");
        assert!(!missed_input(29.5, 30.0), "medio segundo de margen");
    }

    #[test]
    fn music_ends_rest() {
        assert_eq!(rest_exit_for(true, false, false, false), Some(RestExit::Music));
        assert_eq!(rest_exit_for(false, true, false, false), Some(RestExit::Open));
        assert_eq!(rest_exit_for(false, false, true, false), Some(RestExit::Fullscreen));
        assert_eq!(rest_exit_for(false, false, false, true), Some(RestExit::Setting));
        assert_eq!(rest_exit_for(false, false, false, false), None);
    }

    #[test]
    fn peeks_last_as_before_unless_the_settings_say_otherwise() {
        let charger = PeekKind::Charger {
            charging: true,
            percent: Some(64),
        };
        // De serie, lo de antes de la fase 6 (D179): 2,5 s, 20 s y 1,5 s.
        let a = Settings::default().alerts;
        let ms = |k: &PeekKind| peek_notice(k).map(|n| a.ms(n));
        assert_eq!(ms(&charger), Some(2_500));
        assert_eq!(ms(&PeekKind::Counter(WATER)), Some(20_000));
        assert_eq!(ms(&PeekKind::Task(1)), Some(20_000));
        assert_eq!(a.ms(hud_notice(&HudKind::CapsLock(true))), 1_500);
        assert_eq!(a.ms(Notice::PomodoroEnd), 3_000);
        assert!(is_reminder(&PeekKind::Counter(WATER)) && is_reminder(&PeekKind::Task(1)));
        // La pregunta de arranque (D510) espera como un recordatorio, no es
        // un aviso de la tabla y no se apaga con ningún ajuste: solo se
        // contesta.
        assert!(is_reminder(&PeekKind::AskAutostart));
        assert_eq!(peek_notice(&PeekKind::AskAutostart), None);
        assert!(system_peek_allowed(&PeekKind::AskAutostart, &Settings::default()));
        assert_eq!(peek_page(&PeekKind::AskAutostart, &Settings::default()), None);
        // La bienvenida y el aspecto nuevo, igual (D182), y lo que no se
        // guarda (D390).
        for kind in [
            PeekKind::Welcome,
            PeekKind::NewLook,
            PeekKind::Unsaved(unsaved::Cause::DiskFull),
            PeekKind::AutostartRefused,
        ] {
            assert!(is_reminder(&kind) && system_peek_allowed(&kind, &Settings::default()));
            assert_eq!((peek_notice(&kind), peek_page(&kind, &Settings::default())), (None, None));
        }
        assert!(!is_reminder(&charger));
    }

    #[test]
    fn the_two_new_notices_are_off_until_turned_on() {
        let song = PeekKind::Song {
            title: "t".into(),
            artist: "a".into(),
        };
        let pc = PeekKind::PcBattery { low: true, percent: 20 };
        let mut s = Settings::default();
        assert!(!system_peek_allowed(&song, &s) && !system_peek_allowed(&pc, &s));
        s.alerts.song = true;
        s.alerts.pc_battery = true;
        assert!(system_peek_allowed(&song, &s) && system_peek_allowed(&pc, &s));
        assert!(!is_reminder(&song) && !is_reminder(&pc));
        assert_eq!(peek_page(&song, &Settings::default()), Some(PageKind::Music));
        assert_eq!(system_log_name(&song), "song", "sin el título en el log");
        // La canción nunca suena; la batería, solo si se le pone sonido.
        assert_eq!(s.alerts.sound(Notice::Song), None);
        assert_eq!(s.alerts.sound(Notice::PcBattery), None);
    }

    #[test]
    fn the_pomodoro_timer_is_rearmed_only_when_its_due_time_moves() {
        assert!(same_due(None, None));
        assert!(same_due(Some(100.0), Some(100.01)));
        assert!(!same_due(Some(100.0), Some(101.0)));
        assert!(!same_due(Some(100.0), None));
    }

    #[test]
    fn pomodoro_timer_ms_rounds_up_past_the_boundary() {
        assert_eq!(pomodoro_timer_ms(None), None);
        assert_eq!(pomodoro_timer_ms(Some(0.2)), Some(205));
        assert_eq!(pomodoro_timer_ms(Some(1500.0)), Some(1_500_005));
    }

    #[test]
    fn right_click_acts_unless_busy() {
        assert!(right_click_acts(false, false));
        assert!(!right_click_acts(true, false));
        assert!(!right_click_acts(false, true));
    }

    #[test]
    fn the_wheel_changes_page_from_the_lyrics_too() {
        assert_eq!(wheel_page(&Mode::Open(PageKind::Water)), Some(PageKind::Water));
        assert_eq!(wheel_page(&Mode::Lyrics), Some(PageKind::Music));
        assert_eq!(wheel_page(&Mode::Closed), None);
        assert_eq!(wheel_page(&Mode::Planner), None);
    }

    #[test]
    fn system_news_on_the_closed_notch_do_not_wake_the_gpu() {
        assert!(
            !gpu_wanted_for_motion(false, false, false),
            "un HUD o un aviso con el notch cerrado"
        );
        assert!(gpu_wanted_for_motion(false, true, false), "el puntero encima la precalienta");
        assert!(gpu_wanted_for_motion(true, false, false));
        assert!(gpu_wanted_for_motion(false, false, true));
    }

    #[test]
    fn identical_saves_share_their_fingerprint() {
        assert_eq!(fnv64(b"{\"version\":5}"), fnv64(b"{\"version\":5}"));
        assert_ne!(fnv64(b"{\"version\":5}"), fnv64(b"{\"version\":6}"));
    }

    #[test]
    fn lyrics_mode_widens_only_with_music() {
        assert_eq!(open_mode(PageKind::Music, true, true), Mode::Lyrics);
        assert_eq!(open_mode(PageKind::Music, true, false), Mode::Open(PageKind::Music));
        assert_eq!(open_mode(PageKind::Music, false, true), Mode::Open(PageKind::Music));
        assert_eq!(open_mode(PageKind::Water, true, true), Mode::Open(PageKind::Water));
    }

    #[test]
    fn glass_capture_tests_need_both_switches() {
        assert!(glass_capture_test(Some("1"), Some("1")));
        assert!(!glass_capture_test(None, Some("1")), "sin STABAR_SIMULATE no se lee");
        assert!(!glass_capture_test(Some("1"), None));
        assert!(!glass_capture_test(Some("1"), Some("0")));
    }

    #[test]
    fn waking_over_frozen_light_glass_keeps_dark_ink() {
        // Al despertar, hasta que llega el primer cristal vivo se sigue viendo
        // el congelado (claro): la tinta sigue oscura.
        assert!(ink_is_dark(true, false, true));
        // Sin cristal ni congelado a la vista: el ahumado, con tinta blanca.
        assert!(!ink_is_dark(true, false, false));
        assert!(ink_is_dark(true, true, false));
        assert!(!ink_is_dark(false, true, true));
    }

    #[test]
    fn glass_live_respects_freeze_pref() {
        use notchi_core::glass_prefs::GlassPrefs;
        let m = Mascot::new(0.0, 7, 60.0);
        let mut p = GlassPrefs::defaults(notchi_core::settings::Style::Liquid);
        assert!(glass_frozen(&p, Some(&m), 120.0), "dormida: congelado, como siempre");
        assert!(!glass_frozen(&p, Some(&m), 5.0), "despierta: vivo");
        p.freeze_in_rest = false;
        assert!(!glass_frozen(&p, Some(&m), 120.0), "sin congelar: vivo aunque duerma");
    }

    #[test]
    fn gpu_idle_timer_arms_only_when_closed_and_parked() {
        assert!(gpu_idle_due(&Mode::Closed, true, false));
        // Con la mascota dormida el cristal no retiene la GPU (O23).
        let m = Mascot::new(0.0, 7, 60.0);
        assert!(!deep_rest(Some(&m), 5.0), "despierta, parpadea");
        assert!(deep_rest(Some(&m), 120.0), "dormida y quieta");
        let mut greeting = m.clone();
        greeting.greet(120.0);
        assert!(!deep_rest(Some(&greeting), 120.1), "saludando vuelve el cristal vivo");
        assert!(!deep_rest(None, 120.0));
        assert!(gpu_idle_due(&Mode::Rest, true, false));
        assert!(!gpu_idle_due(&Mode::Open(PageKind::Music), true, false));
        assert!(!gpu_idle_due(&Mode::Closed, false, false));
        // Con el cristal en marcha la GPU se queda (D113).
        assert!(!gpu_idle_due(&Mode::Closed, true, true));
    }

    #[test]
    fn geometry_follows_the_spec() {
        let st = AppState::new(Settings::default(), Store::default());
        let view = View::new(&st);
        assert_eq!(geom_for_mode(&Mode::Closed, &st, &view, false), Geom::new(150.0, 30.0, 14.0));
        assert_eq!(geom_for_mode(&Mode::Planner, &st, &view, false), Geom::new(760.0, 460.0, 32.0));
        assert_eq!(
            geom_for_mode(&Mode::Open(PageKind::Music), &st, &view, false),
            Geom::new(420.0, 140.0, 32.0)
        );
        assert_eq!(geom_for_mode(&Mode::Lyrics, &st, &view, false), Geom::new(520.0, 140.0, 32.0));
        assert_eq!(
            geom_for_mode(&Mode::Hud(HudKind::CapsLock(true)), &st, &view, false),
            Geom::new(220.0, 36.0, 16.0)
        );
        let charger = PeekKind::Charger {
            charging: true,
            percent: None,
        };
        assert_eq!(geom_for_mode(&Mode::Peek(charger), &st, &view, false), Geom::new(310.0, 60.0, 19.0));
        assert_eq!(geom_for_mode(&Mode::Closed, &st, &view, true), Geom::new(162.0, 34.0, 16.0));
        let mut minimal = AppState::new(Settings::default(), Store::default());
        minimal.settings.minimal = true;
        assert_eq!(geom_for_mode(&Mode::Closed, &minimal, &view, true), Geom::new(150.0, 6.0, 3.0));
    }

    #[test]
    fn closed_mask_is_the_notch_and_open_mask_the_canvas() {
        let mut i = Island::new(Geom::new(150.0, 30.0, 14.0));
        i.snap(Geom::new(150.0, 30.0, 14.0));
        let body = i.body_rect_at(CX);
        assert_eq!(
            hit_mask_for(&i, CX, false, MAX_SHOULDER),
            HitMask {
                rect: None,
                notch: Some((body, 14.0, 10.0))
            }
        );
        assert_eq!(
            hit_mask_for(&i, CX, true, MAX_SHOULDER),
            HitMask {
                rect: Some(i.canvas_rect_at(CX)),
                notch: None
            }
        );
        let m = hit_mask_for(&i, CX, false, MAX_SHOULDER);
        assert!(m.contains(Point::new(CX, 15.0)) && !m.contains(Point::new(CX, 31.0)));
        assert!(!m.contains(Point::new(CX - 75.0 - 11.0, 0.5)), "past the shoulder");
    }

    #[test]
    fn surface_is_centred_on_whole_pixels() {
        let i = Island::new(Geom::new(150.0, 30.0, 14.0));
        for s in [1.0, 1.25, 1.5, 2.0] {
            for mon_w in [1920, 1366, 2560, 3841] {
                for (bw, bh) in [(520.0, 140.0), (760.0, 460.0)] {
                    let on = window::MonitorInfo {
                        handle: 0,
                        rect: RECT {
                            left: 0,
                            top: 0,
                            right: mon_w,
                            bottom: 2160,
                        },
                        work: RECT::default(),
                        dpi: (96.0 * s) as u32,
                    };
                    let r = displays::place(&on.screen(), surface_dip(&i, bw, bh), 1.0);
                    let (w, h) = (r.right - r.left, r.bottom - r.top);
                    assert_eq!((mon_w - w) % 2, 0, "{bw}x{bh} at scale {s} on {mon_w}");
                    assert!(w as f32 >= (bw * OVERSHOOT + 2.0 * (MAX_SHOULDER + HIT_MARGIN)) * s);
                    assert_eq!(h, ((bh * OVERSHOOT + HIT_MARGIN) * s).ceil() as i32);
                }
            }
        }
    }

    #[test]
    fn keys_map_to_edits() {
        use notchi_core::textedit::Motion;
        assert_eq!(map_key(VK_LEFT, false, true), Some(KeyInput::Move(Motion::Left, true)));
        assert_eq!(map_key(VK_HOME, false, false), Some(KeyInput::Move(Motion::Home, false)));
        assert_eq!(map_key(VIRTUAL_KEY(0x41), true, false), Some(KeyInput::SelectAll));
        assert_eq!(map_key(VIRTUAL_KEY(0x43), true, false), Some(KeyInput::Copy));
        assert_eq!(map_key(VIRTUAL_KEY(0x58), true, true), Some(KeyInput::Cut));
        assert_eq!(map_key(VIRTUAL_KEY(0x41), false, false), None);
        assert_eq!(map_key(VK_RETURN, false, false), Some(KeyInput::Enter));
    }

    #[test]
    fn paste_needs_a_focused_field() {
        assert!(wants_paste(VIRTUAL_KEY(0x56), true, true));
        assert!(!wants_paste(VIRTUAL_KEY(0x56), true, false));
        assert!(!wants_paste(VIRTUAL_KEY(0x56), false, true));
        assert!(!wants_paste(VIRTUAL_KEY(0x43), true, true));
    }

    #[test]
    fn ime_point_is_in_window_pixels() {
        assert_eq!(ime_point(Rect::new(100.4, 20.0, 1.5, 16.0), 1.25), (126, 25));
    }

    #[test]
    fn press_mods_reads_ctrl_and_shift() {
        use windows::Win32::System::SystemServices::{MK_CONTROL, MK_LBUTTON, MK_SHIFT};
        assert_eq!(press_mods((MK_LBUTTON.0 | MK_CONTROL.0) as usize), (true, false));
        assert_eq!(press_mods((MK_LBUTTON.0 | MK_SHIFT.0) as usize), (false, true));
        assert_eq!(press_mods(MK_LBUTTON.0 as usize), (false, false));
    }

    #[test]
    fn press_on_a_field_keeps_the_keyboard() {
        assert!(!press_releases_focus(true, Some(CursorKind::Text)));
        assert!(press_releases_focus(true, Some(CursorKind::Hand)));
        assert!(press_releases_focus(true, None));
        assert!(!press_releases_focus(false, Some(CursorKind::Hand)));
    }

    #[test]
    fn outgoing_content_holds_then_leaves() {
        assert_eq!(outgoing_left(0.0), 1.0);
        assert!(outgoing_left(OUTGOING_FADE / 2.0) > 0.4 && outgoing_left(OUTGOING_FADE / 2.0) < 0.6);
        assert_eq!(outgoing_left(OUTGOING_FADE), 0.0);
    }

    #[test]
    fn apply_settings_dismisses_what_was_turned_off() {
        let mut s = Settings::default();
        assert!(hud_allowed(&HudKind::Volume { level: 5, muted: false }, &s));
        s.huds.volume = false;
        assert!(!hud_allowed(&HudKind::Volume { level: 5, muted: false }, &s));
        assert!(hud_allowed(&HudKind::CapsLock(true), &s));
        s.notices.charger = false;
        assert!(!system_peek_allowed(
            &PeekKind::Charger {
                charging: true,
                percent: None
            },
            &s
        ));
        assert!(
            system_peek_allowed(&PeekKind::Counter(WATER), &s),
            "los recordatorios no son avisos del sistema"
        );
        let old = Settings::default();
        let mut new = Settings::default();
        new.pages.water = false;
        assert_eq!(pages::next_enabled_page(PageKind::Water, &new, None), PageKind::Shelf);
        assert_eq!(pages::next_enabled_page(PageKind::Music, &new, None), PageKind::Music);
        new.displays.show = displays::Show::All;
        let e = settings_effects(&old, &new);
        assert!(e.displays_changed && !e.pomodoro_stop);
    }

    #[test]
    fn turned_off_reminders_go_away() {
        let mut s = Settings::default();
        s.water.reminders = true;
        assert!(system_peek_allowed(&PeekKind::Counter(WATER), &s));
        assert!(system_peek_allowed(&PeekKind::Task(1), &s));
        s.pages.water = false;
        s.todo.alerts = false;
        assert!(!system_peek_allowed(&PeekKind::Counter(WATER), &s));
        assert!(!system_peek_allowed(&PeekKind::Task(1), &s));
        let mut t = Settings::default();
        t.pages.todo = false;
        assert!(!system_peek_allowed(&PeekKind::Task(1), &t));
        let e = settings_effects(&Settings::default(), &t);
        assert!(e.task_alerts_off);
        assert!(!settings_effects(&Settings::default(), &Settings::default()).task_alerts_off);
    }

    #[test]
    fn quick_presses_on_the_skip_buttons_all_count() {
        use crate::ui::wid;
        assert!(press_clicks(false, wid("music.next")));
        assert!(!press_clicks(true, wid("music.next")), "un doble clic es uno");
        assert!(press_clicks(true, wid("music.back")) && press_clicks(true, wid("music.forward")));
    }

    #[test]
    fn shelf_off_takes_no_drops() {
        use notchi_core::shelf::DropVerdict::*;
        assert_eq!(accepts_drop(false, false, false, Keep(1)), (false, false));
        assert_eq!(accepts_drop(true, false, false, Keep(1)), (true, true));
    }

    #[test]
    fn the_window_shows_the_real_autostart() {
        let s = Settings::default();
        assert!(s.autostart);
        assert!(!shown_settings(&s, Some(false)).autostart, "Windows (o el antivirus) no lo dejó");
        assert!(shown_settings(&s, None).autostart, "hasta leer la clave, lo de los ajustes");
    }

    #[test]
    fn turning_pomodoro_off_stops_it() {
        let old = Settings::default();
        let mut new = Settings::default();
        new.pages.pomodoro = false;
        assert!(settings_effects(&old, &new).pomodoro_stop);
    }
}
