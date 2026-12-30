//! Pantalla completa: el notch se esconde mientras un juego, un vídeo o una
//! presentación cubre su monitor (D93), y vuelve a ponerse encima cuando
//! otra ventana pasa a primer plano (D94). Con varios notches, cada señal los
//! mira todos una vez, y cada pantalla tiene su veredicto (D350).
//!
//! Everything is event-driven (nothing polls):
//! * the shell's `ABN_FULLSCREENAPP` notification, delivered to the helper
//!   window registered as an AppBar. It never calls `ABM_SETPOS`, so it
//!   reserves no screen space;
//! * Notchi (D184): si el shell no admite AppBars (Rusty Files en lugar del
//!   Explorador rechaza `ABM_NEW`), los mismos avisos por el gancho del shell
//!   (`shell_hook`), que Windows manda sin pasar por la barra de tareas;
//! * a global out-of-context `EVENT_SYSTEM_FOREGROUND` WinEvent hook;
//! * `EVENT_OBJECT_DESTROY`..`HIDE` del hilo de cada ventana que cubre un
//!   monitor con notch, solo mientras lo cubre.
//!
//! `EVENT_OBJECT_LOCATIONCHANGE` solo en el hilo de la ventana en primer plano.
//! Nunca de forma global (O1): fuera de contexto, cada
//! movimiento del ratón o del caret de la app en primer plano despertaba el
//! hilo de UI (200-334 veces/s medidas) aunque el filtro lo descartara.
//!
//! Every signal runs the same rule (`notchi_core::cover`) and only changes
//! are reported. WinEvent callbacks are free functions running on the thread that
//! installed them (the UI thread), so the shared state lives in a thread-local.
//!
use crate::events::{AppEvent, EventSink, SendHwnd, WM_APP_APPBAR, WM_APP_SHELL_FULLSCREEN};
use crate::services::shell_hook::ShellHook;
use crate::sys::{self, class_name, cloaked};
use notchi_core::cover::{Cover, Look, Shell, Why};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::{w, Owned, PCWSTR};
use windows::Win32::Foundation::{GetLastError, SetLastError, E_UNEXPECTED, HWND, RECT, WIN32_ERROR, WPARAM};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONULL};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Accessibility::HWINEVENTHOOK;
use windows::Win32::UI::Shell::{
    SHAppBarMessage, SHQueryUserNotificationState, ABM_NEW, ABM_REMOVE, ABN_FULLSCREENAPP, APPBARDATA, QUERY_USER_NOTIFICATION_STATE,
    QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetClientRect, GetDesktopWindow, GetForegroundWindow, GetShellWindow, GetTopWindow, GetWindow, GetWindowLongW,
    GetWindowRect, IsIconic, IsWindow, IsWindowVisible, IsZoomed, CHILDID_SELF, EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE,
    EVENT_OBJECT_LOCATIONCHANGE, EVENT_SYSTEM_FOREGROUND, GWL_EXSTYLE, GWL_STYLE, GW_HWNDNEXT, GW_HWNDPREV, OBJID_WINDOW, WS_CAPTION,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_THICKFRAME,
};

/// Desktop and shell surfaces that cover a whole monitor without being a
/// full-screen app: the desktop, taskbars, and the Alt+Tab / Task View hosts.
const SHELL_CLASSES: [&str; 8] = [
    // The desktop window itself (GetDesktopWindow); it can be "foreground"
    // when nothing else is, e.g. right after the last window closes.
    "#32769",
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "ForegroundStaging",
    "MultitaskingViewFrame",
    "XamlExplorerHostIslandWindow",
];

/// Pop-ups that may sit above the island: menus, tooltips and the shell's
/// flyouts (Start and Search, the tray overflow, taskbar thumbnails).
const POPUP_CLASSES: [&str; 7] = [
    "#32768",
    "tooltips_class32",
    "Xaml_WindowedPopupClass",
    "Windows.UI.Core.CoreWindow",
    "TaskListThumbnailWnd",
    "NotifyIconOverflowWindow",
    "TopLevelWindowForOverflowXamlIsland",
];

/// Re-runs of [`look_again`] when signals arrive while it is running.
const MAX_PASSES: usize = 3;

/// Cuántas ventanas mira [`on_top`] como mucho.
const MAX_WINDOWS: usize = 4096;

thread_local! {
    static WATCH: RefCell<Option<Rc<Watch>>> = const { RefCell::new(None) };
    /// Las pantallas con notch ([`watch`]).
    static DISPLAYS: RefCell<Vec<isize>> = const { RefCell::new(Vec::new()) };
    /// Cuántas estaban tapadas tras cada cambio que la app aún no atendió.
    static STEPS: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

static WARNED_THREAD_HOOK: AtomicBool = AtomicBool::new(false);

/// Shared by the AppBar path and the WinEvent callbacks (UI thread only).
struct Watch {
    sink: EventSink,
    /// Lo último que se vio de cada pantalla con notch, y qué ventana la cubre.
    cover: RefCell<Cover>,
    /// Uno por hilo con una ventana que cubre una de ellas.
    thread_hooks: RefCell<Vec<ThreadHook>>,
    resize_hook: RefCell<Option<ThreadHook>>,
    busy: Cell<bool>,
    dirty: Cell<bool>,
}

impl Watch {
    fn new(sink: EventSink) -> Self {
        Self {
            sink,
            cover: RefCell::default(),
            thread_hooks: RefCell::default(),
            resize_hook: RefCell::default(),
            busy: Cell::new(false),
            dirty: Cell::new(false),
        }
    }

    /// Vuelve a mirar y lo cuenta si algo cambió.
    fn look(&self) -> bool {
        let changed = look_again(self);
        if changed {
            self.sink.send(AppEvent::Fullscreen);
        }
        changed
    }
}

/// Quién avisa de que una ventana entra o sale de pantalla completa sin que
/// cambie la de primer plano (F11, un vídeo).
enum Signal {
    AppBar,
    ShellHook(#[allow(dead_code)] ShellHook), // se guarda para que, al soltarlo, pare su hilo
    /// Nadie: se nota al cambiar la ventana en primer plano.
    ForegroundOnly,
}

impl Signal {
    /// El gancho del shell solo se prueba si el AppBar no se pudo registrar.
    fn choose(appbar: bool, shell_hook: impl FnOnce() -> Option<ShellHook>) -> Self {
        if appbar {
            Self::AppBar
        } else {
            shell_hook().map_or(Self::ForegroundOnly, Self::ShellHook)
        }
    }

    fn register(helper: HWND) -> Self {
        let refused = register_appbar(helper);
        let signal = Self::choose(refused.is_none(), || ShellHook::start(SendHwnd::new(helper)));
        if let Some(why) = refused {
            match signal {
                Self::ForegroundOnly => {
                    crate::pwarn!("fullscreen: AppBar registration failed ({why}) and no shell hook; relying on the foreground window")
                }
                _ => crate::pinfo!("fullscreen: AppBar registration refused ({why}); using the shell hook"),
            }
        }
        signal
    }

    fn unregister(self, helper: HWND) {
        if matches!(self, Self::AppBar) {
            unregister_appbar(helper);
        }
    }
}

pub struct FullscreenWatcher {
    helper: HWND,
    fg_hook: Owned<HWINEVENTHOOK>,
    signal: RefCell<Signal>,
}

impl FullscreenWatcher {
    /// Must be called on the UI thread (it owns the message loop that
    /// delivers the WinEvent callbacks and the AppBar messages).
    pub fn start(helper: HWND, sink: EventSink) -> windows::core::Result<Self> {
        if current().is_some() {
            return Err(windows::core::Error::new(E_UNEXPECTED, "full-screen watcher already running"));
        }
        let signal = Signal::register(helper);
        let foreground = (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND);
        let fg_hook = sys::window_events(foreground, Some(on_win_event), (0, 0), 0);
        if fg_hook.is_invalid() {
            if matches!(signal, Signal::ForegroundOnly) {
                return Err(windows::core::Error::new(E_UNEXPECTED, "no shell signal and no foreground hook"));
            }
            crate::pwarn!("fullscreen: foreground hook failed; relying on the shell's notifications");
        }
        let watch = Rc::new(Watch::new(sink));
        let me = Self {
            helper,
            fg_hook,
            signal: RefCell::new(signal),
        };
        let stored = WATCH.try_with(|w| match w.try_borrow_mut() {
            Ok(mut g) => {
                *g = Some(watch.clone());
                true
            }
            Err(_) => false,
        });
        if !matches!(stored, Ok(true)) {
            // `me` is dropped here, which removes the shell signal and the hook.
            return Err(windows::core::Error::new(E_UNEXPECTED, "full-screen watcher state unavailable"));
        }
        // Notchi puede arrancar con algo ya a pantalla completa.
        watch.look();
        Ok(me)
    }

    /// The helper window's `WM_APP_APPBAR` callback.
    pub fn on_appbar_message(&self, wp: WPARAM) {
        // lParam says "opening"/"closing" for *some* monitor; look at ours.
        if wp.0 == ABN_FULLSCREENAPP as usize {
            self.recheck();
        }
    }

    /// Re-register after the shell restarted (`TaskbarCreated`): a new shell
    /// has no record of the old AppBar, and puede ser otro shell (del
    /// Explorador a Rusty Files, o al revés).
    pub fn on_taskbar_created(&self) {
        self.signal.replace(Signal::ForegroundOnly).unregister(self.helper);
        self.signal.replace(Signal::register(self.helper));
        self.recheck();
    }

    /// Notchi: vuelve a evaluar sin que haya llegado ninguna señal. El estado
    /// que da el shell (`QUNS_BUSY` y compañía) cambia sin avisar, y al
    /// cerrar un juego puede seguir un instante en "pantalla completa" con un
    /// navegador maximizado delante (D93).
    pub fn recheck(&self) {
        if let Some(w) = current() {
            w.look();
        }
    }

    pub fn stop(self) {
        drop(self);
    }
}

impl Drop for FullscreenWatcher {
    fn drop(&mut self) {
        let watch = WATCH
            .try_with(|w| w.try_borrow_mut().ok().and_then(|mut g| g.take()))
            .ok()
            .flatten();
        if let Some(w) = watch {
            drop(w.thread_hooks.take()); // unhooks them
            STEPS.take();
        }
        self.fg_hook = Owned::default();
        self.signal.replace(Signal::ForegroundOnly).unregister(self.helper);
    }
}

// ------------------------------------------------------------------ AppBar

fn appbar_data(helper: HWND) -> APPBARDATA {
    APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        hWnd: helper,
        uCallbackMessage: WM_APP_APPBAR,
        ..Default::default()
    }
}

/// `None` si se registró; si no, por qué: quién lleva la barra de tareas (a
/// esa ventana manda sus mensajes `SHAppBarMessage`) y el error de Windows,
/// que es 0 cuando es ella la que lo rechaza.
fn register_appbar(helper: HWND) -> Option<String> {
    let mut abd = appbar_data(helper);
    let (ok, error) = unsafe {
        SetLastError(WIN32_ERROR(0));
        (SHAppBarMessage(ABM_NEW, &mut abd) != 0, GetLastError().0)
    };
    (!ok).then(|| format!("taskbar of {}, error {error}", taskbar_owner().as_deref().unwrap_or("nobody")))
}

/// El programa dueño de la barra de tareas.
fn taskbar_owner() -> Option<String> {
    let tray = unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }.ok()?;
    crate::shell::process_identity(sys::window_thread(tray).1).map(|(name, _)| name)
}

fn unregister_appbar(helper: HWND) {
    let mut abd = appbar_data(helper);
    unsafe {
        SHAppBarMessage(ABM_REMOVE, &mut abd);
    }
}

// ------------------------------------------------------------------ shell hook

/// Un mensaje de la ventana auxiliar, antes de que lo vea la app: true si era
/// del gancho del shell. Como los WinEvents, informa por el canal, así que
/// también vale con la app prestada (un bucle de mensajes anidado).
pub fn on_helper_message(msg: u32) -> bool {
    if msg != WM_APP_SHELL_FULLSCREEN {
        return false;
    }
    if let Some(w) = current() {
        w.look();
    }
    true
}

// ------------------------------------------------------------------ WinEvents

/// Las pantallas que cuentan: las que tienen notch, en cualquier orden. Si son
/// otras, se miran ya: [`covers`] lo sabe al volver. Con una sola antes y
/// después, como siempre: no se mira hasta la señal siguiente, salvo que una
/// llegara cuando Windows ya no conocía su asa.
pub fn watch(mut displays: Vec<isize>) {
    displays.sort_unstable();
    let same = DISPLAYS.with_borrow(|d| *d == displays);
    let to_look = current().filter(|w| {
        let mut c = w.cover.borrow_mut();
        if same {
            c.missed()
        } else {
            !c.follow(&displays)
        }
    });
    DISPLAYS.set(displays);
    if let Some(w) = to_look {
        look_again(&w);
    }
}

/// Cuántas pantallas estaban tapadas tras cada cambio desde la última vez que
/// se preguntó, en orden: entrar y salir antes de que la app atienda su aviso
/// son dos, y las reglas oyen los dos (D352).
pub fn steps() -> Vec<usize> {
    STEPS.take()
}

/// Si algo a pantalla completa tapa `display`, según lo último que vio el
/// vigilante: lo sabe antes de que la app atienda su aviso. Sin vigilante, no.
pub fn covers(display: isize) -> bool {
    #[cfg(test)]
    if fake::COVERED.with_borrow(|c| c.contains(&display)) {
        return true;
    }
    current().is_some_and(|w| w.cover.borrow().covers(display))
}

/// Para los tests de la app, que no tienen ventanas a pantalla completa.
#[cfg(test)]
pub mod fake {
    use std::cell::{Cell, RefCell};

    thread_local! {
        /// Las que [`super::covers`] da por tapadas.
        pub static COVERED: RefCell<Vec<isize>> = const { RefCell::new(Vec::new()) };
        /// Lo que dice [`super::windows_quiet`]; `None`, lo que diga Windows. De
        /// serie, que no: lo de verdad depende de la sesión donde corren los
        /// tests (una app a pantalla completa, o nadie delante, como en la CI).
        pub static QUIET: Cell<Option<bool>> = const { Cell::new(Some(false)) };
    }

    /// Lo que dirá [`super::steps`].
    pub fn stepped(steps: &[usize]) {
        super::STEPS.set(steps.to_vec());
    }

    pub fn watched() -> Vec<isize> {
        super::DISPLAYS.with_borrow(Vec::clone)
    }
}

/// Lo mismo, una vez y ahora, también sin vigilante (con "Esconder a pantalla
/// completa" apagado): la misma regla, sin ganchos ni nada que se quede (D200).
pub fn covers_now(display: isize) -> bool {
    match current() {
        Some(w) => w.cover.borrow().covers(display),
        None => {
            let mut c = Cover::default();
            judge(&mut c, &[display]);
            c.covers(display)
        }
    }
}

fn current() -> Option<Rc<Watch>> {
    WATCH.try_with(|w| w.try_borrow().ok().and_then(|g| g.clone())).ok().flatten()
}

unsafe extern "system" fn on_win_event(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    idobject: i32,
    idchild: i32,
    _thread: u32,
    _time: u32,
) {
    // Cheapest filter first: caret and cursor events end here.
    if event != EVENT_SYSTEM_FOREGROUND && (idobject != OBJID_WINDOW.0 || idchild != CHILDID_SELF as i32) {
        return;
    }
    let Some(w) = current() else { return };
    // An app can resize the same foreground window without a shell signal.
    if event == EVENT_OBJECT_LOCATIONCHANGE {
        if !hwnd.is_invalid() && hwnd == unsafe { GetForegroundWindow() } {
            w.look();
        }
        return;
    }
    // EVENT_OBJECT_DESTROY ..= EVENT_OBJECT_HIDE: only the kept window matters.
    if event != EVENT_SYSTEM_FOREGROUND && (hwnd.is_invalid() || !w.cover.borrow().kept(hwnd.0 as isize)) {
        return;
    }
    let changed = w.look();
    // Another foreground window (a browser left topmost after F11, a tool's
    // "always on top") may now sit above an island in sight: the app raises it.
    // The one that just came back raises itself.
    if event == EVENT_SYSTEM_FOREGROUND {
        let (seen, several) = {
            let c = w.cover.borrow();
            let all = c.displays();
            (all.iter().any(|d| d.why.is_none()), all.len() > 1)
        };
        if seen && (!changed || several) {
            w.sink.send(AppEvent::Foreground);
        }
    }
}

/// The destroy/hide hook on the thread of a window that covers the monitor.
struct ThreadHook {
    /// (thread id, process id).
    thread: (u32, u32),
    #[allow(dead_code)] // se guarda para que, al soltarlo, se quite
    hook: Owned<HWINEVENTHOOK>,
}

impl ThreadHook {
    fn install(thread: (u32, u32)) -> Option<Self> {
        // DESTROY..=HIDE also spans SHOW; the callback filters by window.
        let hook = sys::window_events((EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE), Some(on_win_event), thread, 0);
        if hook.is_invalid() {
            if !WARNED_THREAD_HOOK.swap(true, Ordering::Relaxed) {
                crate::pwarn!("fullscreen: thread hook failed ({})", windows::core::Error::from_win32());
            }
            return None;
        }
        Some(Self { thread, hook })
    }
}

/// Los ganchos siguen a las ventanas que cubren un monitor con notch, estén o
/// no en primer plano: al cerrarse una puede que ninguna otra pase a primer
/// plano y no llegue otro `EVENT_SYSTEM_FOREGROUND` (el notch se quedaría
/// escondido).
fn update_thread_hooks(w: &Watch) {
    update_resize_hook(w);
    let mut want: Vec<(u32, u32)> = Vec::new();
    for d in w.cover.borrow().displays() {
        if let Some(t) = foreign_thread(d.by).filter(|t| !want.contains(t)) {
            want.push(t);
        }
    }
    let mut hooks = w.thread_hooks.take();
    // Se quitan los viejos antes de poner los nuevos.
    hooks.retain(|h| want.contains(&h.thread));
    for t in want {
        if !hooks.iter().any(|h| h.thread == t) {
            hooks.extend(ThreadHook::install(t));
        }
    }
    w.thread_hooks.replace(hooks);
}

// Watch only the foreground UI thread, never desktop-wide location events.
fn update_resize_hook(w: &Watch) {
    let front = unsafe { GetForegroundWindow() };
    let thread = foreign_thread(front.0 as isize);
    if w.resize_hook.borrow().as_ref().map(|h| h.thread) == thread {
        return;
    }
    drop(w.resize_hook.take());
    if let Some(thread) = thread.filter(|_| !is_shell(front)) {
        let events = (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE);
        let hook = sys::window_events(events, Some(on_win_event), thread, 0);
        if !hook.is_invalid() {
            w.resize_hook.replace(Some(ThreadHook { thread, hook }));
        }
    }
}

/// (thread id, process id) of a window owned by another process.
fn foreign_thread(window: isize) -> Option<(u32, u32)> {
    if window == 0 {
        return None;
    }
    let (tid, pid) = sys::window_thread(as_hwnd(window));
    (tid != 0 && pid != unsafe { GetCurrentProcessId() }).then_some((tid, pid))
}

fn as_hwnd(window: isize) -> HWND {
    HWND(window as *mut core::ffi::c_void)
}

// ------------------------------------------------------------------ the rule

/// Looks at every display and remembers the result; `true` if any changed.
/// Signals that arrive meanwhile (an OS call may dispatch sent messages and
/// WinEvents) mark it dirty and are folded into a re-run.
fn look_again(w: &Watch) -> bool {
    if w.busy.replace(true) {
        w.dirty.set(true);
        return false;
    }
    let before = w.cover.borrow().clone();
    let mut now = before.clone();
    for _ in 0..MAX_PASSES {
        w.dirty.set(false);
        judge(&mut now, &DISPLAYS.with_borrow(Vec::clone));
        if !w.dirty.get() {
            break;
        }
    }
    w.cover.replace(now.clone());
    update_thread_hooks(w);
    w.busy.set(false);
    let mut changed = false;
    for d in now.displays() {
        if d.why.is_some() == before.covers(d.display) {
            continue;
        }
        changed = true;
        match d.why {
            Some(why) => {
                let window = if d.by != 0 {
                    as_hwnd(d.by)
                } else {
                    unsafe { GetForegroundWindow() }
                };
                let class = if window.is_invalid() { "-".to_string() } else { class_name(window) };
                crate::pinfo!("fullscreen: {} (window class {class})", why_text(why));
            }
            None => crate::pinfo!("fullscreen: monitor uncovered"),
        }
    }
    // Una tapada que se fue también es noticia: la cuentan las reglas.
    changed |= before.displays().iter().any(|b| b.why.is_some() && !now.covers(b.display));
    if changed {
        let covered = now.displays().iter().filter(|d| d.why.is_some()).count();
        STEPS.with_borrow_mut(|s| s.push(covered));
    }
    changed
}

fn why_text(why: Why) -> &'static str {
    match why {
        Why::Front => "the foreground window covers the monitor",
        Why::Kept => "a full-screen window stays on this monitor",
        Why::Shell => "the shell reports a full-screen app",
        Why::Presentation => "presentation mode",
    }
}

/// Lo que Windows dice ahora, para la regla de `core::cover`.
fn judge(cover: &mut Cover, displays: &[isize]) {
    let mut front = unsafe { GetForegroundWindow() };
    // El escritorio y la barra pueden ocupar varias pantallas: pulsarlos no es
    // ir a la del vídeo. Con un solo notch, como siempre.
    if displays.len() > 1 && !front.is_invalid() && is_shell(front) {
        front = HWND::default();
    }
    // De una pantalla nueva no se sabe qué hay: se busca una vez. Con una sola,
    // cuenta la ventana en primer plano, como siempre.
    if displays.len() > 1 {
        for &d in displays {
            if !cover.knows(d) {
                cover.suspect(d, on_top(d).0 as isize);
            }
        }
    }
    let shell = || match unsafe { SHQueryUserNotificationState() } {
        Ok(QUNS_PRESENTATION_MODE) => Shell::Presentation,
        Ok(QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN) => Shell::FullScreen,
        _ => Shell::Quiet,
    };
    cover.judge(displays, front.0 as isize, &shell, &|w, d| {
        look_at(as_hwnd(w), HMONITOR(d as *mut core::ffi::c_void))
    });
}

/// La primera ventana, de arriba abajo, que ocupa entera `display`; nula si
/// ninguna. No cuentan las que nunca pasan a primer plano, como las capas de
/// los grabadores de pantalla.
fn on_top(display: isize) -> HWND {
    const NEVER_IN_FRONT: u32 = WS_EX_TRANSPARENT.0 | WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0;
    let Some(r) = monitor_rect(HMONITOR(display as *mut core::ffi::c_void)) else {
        return HWND::default();
    };
    let mut next = unsafe { GetTopWindow(HWND::default()) };
    // El tope, por si las ventanas se reordenan mientras se recorren.
    for _ in 0..MAX_WINDOWS {
        let Ok(w) = next else { break };
        if unsafe { GetWindowLongW(w, GWL_EXSTYLE) } as u32 & NEVER_IN_FRONT == 0 && spans(w, &r) {
            return w;
        }
        next = unsafe { GetWindow(w, GW_HWNDNEXT) };
    }
    HWND::default()
}

/// `None`: Windows ya no conoce esa pantalla por su asa.
fn look_at(hwnd: HWND, mon: HMONITOR) -> Option<Look> {
    let info = monitor_info(mon)?;
    let rect = info.rcMonitor;
    let here = unsafe {
        let m = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL);
        m.is_invalid() || m == mon
    };
    let spans = spans(hwnd, &rect);
    Some(Look {
        spans,
        covers: spans && fullscreen_surface(hwnd, &info),
        here,
    })
}

/// True when `hwnd` is a visible, foreign, non-shell window whose rect
/// contains the monitor rect `mon` (physical pixels: the process is
/// per-monitor-v2 DPI aware, so both come back unscaled).
fn spans(hwnd: HWND, mon: &RECT) -> bool {
    unsafe {
        if !IsWindow(hwnd).as_bool() || !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return false;
        }
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_err() || !contains(&r, mon) {
            return false;
        }
        if sys::window_thread(hwnd).1 == GetCurrentProcessId() || cloaked(hwnd) != 0 {
            return false;
        }
    }
    !is_shell(hwnd)
}

/// El escritorio, la barra o una ventana de paso del shell.
fn is_shell(hwnd: HWND) -> bool {
    let desktop = unsafe { hwnd == GetDesktopWindow() || hwnd == GetShellWindow() };
    desktop || SHELL_CLASSES.contains(&class_name(hwnd).as_str())
}

// The outer rectangle has already passed spans(). Invisible resize margins
// can cover a taskbar even when the actual client area ends above it.
fn fullscreen_surface(hwnd: HWND, info: &MONITORINFO) -> bool {
    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
    let zoomed = unsafe { IsZoomed(hwnd).as_bool() };
    let mut client = RECT::default();
    let mut bounds = RECT::default();
    if unsafe { GetClientRect(hwnd, &mut client) }.is_err() || unsafe { GetWindowRect(hwnd, &mut bounds) }.is_err() {
        return false;
    }
    fills_display(style, zoomed, bounds, client, info.rcMonitor, info.rcWork)
}

fn fills_display(style: u32, zoomed: bool, bounds: RECT, client: RECT, screen: RECT, work: RECT) -> bool {
    let framed = style & WS_CAPTION.0 == WS_CAPTION.0 || style & WS_THICKFRAME.0 != 0;
    // Preserve borderless games, including windows spanning several screens.
    if !framed && !zoomed {
        return contains(&bounds, &screen);
    }
    // Fullscreen can retain maximize and frame flags. Exact outer and client
    // sizes exclude overscan and real title bars. With no reserved work area
    // a framed maximized window is ambiguous: leave it to the shell signal.
    bounds == screen
        && client.right == screen.right - screen.left
        && client.bottom == screen.bottom - screen.top
        && (!framed || !zoomed || work != screen)
}

#[test]
fn fullscreen_uses_client_pixels_across_styles_and_displays() {
    let screen = RECT {
        left: 0,
        top: 0,
        right: 3072,
        bottom: 1920,
    };
    let work = RECT { bottom: 1919, ..screen };
    let oversized = RECT {
        left: -13,
        top: -13,
        right: 3085,
        bottom: 1932,
    };
    assert!(fills_display(0x170B0000, true, screen, screen, screen, work));
    assert!(!fills_display(0x15070000, true, work, work, screen, work));
    assert!(!fills_display(0x17CF0000, true, oversized, work, screen, work));
    assert!(fills_display(0x17CF0000, true, screen, screen, screen, work));
    assert!(!fills_display(0x17CF0000, true, screen, work, screen, work));
    assert!(!fills_display(0x17CF0000, true, screen, screen, screen, screen));
    assert!(fills_display(0x80000000, false, screen, screen, screen, screen));
    assert!(!fills_display(0x80000000, false, work, work, screen, work));
    let left = RECT {
        left: -3072,
        right: 0,
        ..screen
    };
    assert!(fills_display(0x170B0000, true, left, screen, left, left));
}

fn contains(outer: &RECT, inner: &RECT) -> bool {
    outer.left <= inner.left && outer.top <= inner.top && outer.right >= inner.right && outer.bottom >= inner.bottom
}

/// The class of the first window above the island in the z-order that
/// overlaps it: visible, not cloaked, not ours, and not a pop-up or a shell
/// surface (those may cover the island for a moment). `None` when the island
/// is on top.
pub fn window_above(island: HWND) -> Option<String> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(island, &mut r) }.ok()?;
    let pid = unsafe { GetCurrentProcessId() };
    let mut hwnd = island;
    // Each step is one cheap call; the cap only guards against a z-order
    // that changes under the walk.
    for _ in 0..2048 {
        hwnd = unsafe { GetWindow(hwnd, GW_HWNDPREV) }.ok()?;
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() || cloaked(hwnd) != 0 {
            continue;
        }
        let mut wr = RECT::default();
        if unsafe { GetWindowRect(hwnd, &mut wr) }.is_err()
            || wr.left >= r.right
            || wr.right <= r.left
            || wr.top >= r.bottom
            || wr.bottom <= r.top
        {
            continue;
        }
        if sys::window_thread(hwnd).1 == pid {
            continue;
        }
        let class = class_name(hwnd);
        if SHELL_CLASSES.contains(&class.as_str()) || POPUP_CLASSES.contains(&class.as_str()) {
            continue;
        }
        return Some(class);
    }
    None
}

fn monitor_rect(mon: HMONITOR) -> Option<RECT> {
    Some(monitor_info(mon)?.rcMonitor)
}

fn monitor_info(mon: HMONITOR) -> Option<MONITORINFO> {
    if mon.is_invalid() {
        return None;
    }
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetMonitorInfoW(mon, &mut mi).as_bool() }.then_some(mi)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_covers_a_display_is_known_before_the_app_hears_it() {
        // Cada test tiene su hilo, y WATCH es de cada hilo.
        assert!(!covers(1), "sin vigilante");
        let (tx, _rx) = std::sync::mpsc::channel();
        let watch = Watch::new(EventSink::new(tx, SendHwnd::new(HWND::default())));
        let full = Look {
            spans: true,
            covers: true,
            here: true,
        };
        watch.cover.borrow_mut().judge(&[1, 2], 9, &|| Shell::Quiet, &|_, d| {
            Some(if d == 1 { full } else { Look::default() })
        });
        WATCH.with(|w| *w.borrow_mut() = Some(Rc::new(watch)));
        assert!(covers(1) && covers_now(1) && !covers(2));
    }

    #[test]
    fn a_new_list_of_displays_is_looked_at_once() {
        let (tx, _rx) = std::sync::mpsc::channel();
        watch(vec![1]);
        let w = Rc::new(Watch::new(EventSink::new(tx, SendHwnd::new(HWND::default()))));
        WATCH.with(|g| *g.borrow_mut() = Some(w.clone()));
        let known = || w.cover.borrow().displays().len();
        watch(vec![1]);
        assert_eq!(known(), 0, "la misma lista no se vuelve a mirar");
        // Asas que no son de ninguna pantalla: nada las tapa, y se vigilan.
        watch(vec![2, 1]);
        assert!(known() == 2 && !covers(1) && !covers(2));
        assert!(w.thread_hooks.borrow().is_empty());
        w.cover.replace(Cover::default());
        watch(vec![1, 2]);
        assert_eq!(known(), 0, "en otro orden es la misma");
        watch(Vec::new());
        assert!(fake::watched().is_empty() && known() == 0);
        // Una sola que pasa a ser otra: lo que se sabía va con ella.
        let taken = Look {
            spans: true,
            covers: true,
            here: true,
        };
        w.cover.borrow_mut().judge(&[1], 9, &|| Shell::Quiet, &|_, _| Some(taken));
        watch(vec![2]);
        assert!(covers(2) && !covers(1));
    }

    /// La única pantalla de verdad con la que se puede probar: la principal.
    fn main_display() -> isize {
        use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTOPRIMARY};
        unsafe { MonitorFromPoint(Default::default(), MONITOR_DEFAULTTOPRIMARY) }.0 as isize
    }

    #[test]
    fn a_signal_with_a_dead_handle_keeps_what_was_known() {
        let (tx, rx) = std::sync::mpsc::channel();
        let w = Rc::new(Watch::new(EventSink::new(tx, SendHwnd::new(HWND::default()))));
        WATCH.with(|g| *g.borrow_mut() = Some(w.clone()));
        // Un asa que ya no es de ninguna pantalla, tapada por una ventana que
        // tampoco está.
        watch(vec![1]);
        let taken = Look {
            spans: true,
            covers: true,
            here: true,
        };
        w.cover.borrow_mut().judge(&[1], 9, &|| Shell::Quiet, &|_, _| Some(taken));
        assert!(!w.look() && covers(1), "no se da por ido");
        assert!(rx.try_recv().is_err() && steps().is_empty());
        // Llega la nueva: se mira una vez, y ahí no hay nada de lo de antes.
        let main = main_display();
        watch(vec![main]);
        assert!(!w.cover.borrow().missed() && w.cover.borrow().displays()[0].by != 9);
        // La misma, sin nada perdido, no se vuelve a mirar.
        w.cover.borrow_mut().judge(&[main], 9, &|| Shell::Quiet, &|_, _| Some(taken));
        watch(vec![main]);
        assert!(covers(main));
        steps();
    }

    #[test]
    fn going_in_and_out_leaves_both_steps() {
        let (tx, _rx) = std::sync::mpsc::channel();
        let w = Watch::new(EventSink::new(tx, SendHwnd::new(HWND::default())));
        // La única pantalla con notch deja de contar estando tapada.
        let taken = Look {
            spans: true,
            covers: true,
            here: true,
        };
        w.cover.borrow_mut().judge(&[1], 9, &|| Shell::Quiet, &|_, _| Some(taken));
        assert!(look_again(&w));
        assert_eq!((steps(), steps()), (vec![0], vec![]), "se cuentan una vez");
        assert!(!look_again(&w) && steps().is_empty());
    }

    #[test]
    fn a_hook_goes_with_the_window_it_was_for() {
        let shell = unsafe { GetShellWindow() }.0 as isize;
        if foreign_thread(shell).is_none() {
            return; // Sin shell (otra sesión) no hay ventana ajena que seguir.
        }
        let (tx, _rx) = std::sync::mpsc::channel();
        let w = Watch::new(EventSink::new(tx, SendHwnd::new(HWND::default())));
        let full = Look {
            spans: true,
            covers: true,
            here: true,
        };
        let see = |front| {
            w.cover.borrow_mut().judge(&[1, 2], front, &|| Shell::Quiet, &|h, _| {
                Some(if h == shell { full } else { Look::default() })
            });
            update_thread_hooks(&w);
            w.thread_hooks.borrow().len()
        };
        assert_eq!(see(shell), 1, "una ventana sobre las dos pantallas, un gancho");
        w.cover.replace(Cover::default());
        assert_eq!(see(0), 0);
    }

    #[test]
    fn the_shell_hook_fills_in_for_a_refused_appbar() {
        assert!(matches!(
            Signal::choose(true, || panic!("con AppBar no hace falta")),
            Signal::AppBar
        ));
        assert!(matches!(Signal::choose(false, || None), Signal::ForegroundOnly));
    }

    fn r(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT { left, top, right, bottom }
    }

    #[test]
    fn exact_and_overhanging_rects_cover_the_monitor() {
        let mon = r(1920, 0, 4480, 1440);
        assert!(contains(&mon, &mon));
        assert!(contains(&r(1912, -8, 4488, 1448), &mon));
    }

    #[test]
    fn a_rect_short_of_any_edge_does_not_cover() {
        let mon = r(0, 0, 1920, 1080);
        assert!(!contains(&r(0, 0, 1920, 1040), &mon)); // above the taskbar
        assert!(!contains(&r(1, 0, 1920, 1080), &mon));
        assert!(!contains(&r(0, 0, 1919, 1080), &mon));
        assert!(!contains(&r(0, 1, 1920, 1080), &mon));
    }
}

/// Si Windows pide no molestar ahora (D179): el No molestar o las horas
/// tranquilas, una presentación, una app o un juego a pantalla completa, o
/// la sesión bloqueada. Se pregunta solo al ir a avisar, nunca en bucle.
pub fn windows_quiet() -> bool {
    #[cfg(test)]
    if let Some(quiet) = fake::QUIET.get() {
        return quiet;
    }
    let quns = unsafe { SHQueryUserNotificationState() }.unwrap_or(QUERY_USER_NOTIFICATION_STATE(0));
    notchi_core::notify::windows_quiet(quns.0)
}
