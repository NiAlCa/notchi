//! Creación de ventanas, elección de monitor y reloj de frames enganchado al vblank.
// Lo que aún no se usa lo usarán los planes siguientes (Música, Shelf, ajustes).

use crate::clock;
use crate::events::{SendHwnd, WM_APP_FRAME};
use notchi_core::displays::{Connected, PxRect, Screen};
use notchi_core::frametime::{period_for_hz, VsyncTimeline, OFF_RHYTHM_LIMIT};

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use windows::core::{w, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, IDXGIOutput};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayDevicesW, EnumDisplayMonitors, EnumDisplaySettingsW, GetMonitorInfoW, MonitorFromPoint, DEVMODEW, DISPLAY_DEVICEW,
    ENUM_CURRENT_SETTINGS, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const ISLAND_CLASS: PCWSTR = w!("Notchi.Island");
pub const HELPER_CLASS: PCWSTR = w!("Notchi.Helper");
pub const VISUAL_CLASS: PCWSTR = w!("Notchi.Visual");
/// La ventana de ajustes (D106).
pub const SETTINGS_CLASS: PCWSTR = w!("Notchi.Settings");

pub type WndProc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> windows::Win32::Foundation::LRESULT;

/// La ventana visual no recibe entrada y casi no tiene nada que atender.
unsafe extern "system" fn visual_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::Foundation::LRESULT;
    match msg {
        // WS_EX_TRANSPARENT ya aparta los hit tests; si uno llega, sigue a la ventana del notch (mismo hilo).
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        // El renderer la coloca y dimensiona; cambiar de monitor no debe redimensionarla.
        WM_DPICHANGED => LRESULT(0),
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

pub fn register_classes(island_proc: WndProc, helper_proc: WndProc, settings_proc: WndProc) -> Result<()> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        let icon = LoadIconW(hinst, PCWSTR(1 as _)).unwrap_or_default();
        let cursor = LoadCursorW(None, IDC_ARROW)?;
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(island_proc),
            hInstance: hinst.into(),
            hIcon: icon,
            hCursor: cursor,
            lpszClassName: ISLAND_CLASS,
            ..Default::default()
        };
        if RegisterClassExW(&wc) == 0 {
            return Err(windows::core::Error::from_win32());
        }
        let wc2 = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(helper_proc),
            hInstance: hinst.into(),
            hIcon: icon,
            lpszClassName: HELPER_CLASS,
            ..Default::default()
        };
        if RegisterClassExW(&wc2) == 0 {
            return Err(windows::core::Error::from_win32());
        }
        let wc4 = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(settings_proc),
            hInstance: hinst.into(),
            hIcon: icon,
            hCursor: cursor,
            lpszClassName: SETTINGS_CLASS,
            ..Default::default()
        };
        if RegisterClassExW(&wc4) == 0 {
            return Err(windows::core::Error::from_win32());
        }
        let wc3 = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(visual_wndproc),
            hInstance: hinst.into(),
            lpszClassName: VISUAL_CLASS,
            ..Default::default()
        };
        if RegisterClassExW(&wc3) == 0 {
            return Err(windows::core::Error::from_win32());
        }
        Ok(())
    }
}

/// Las clases para los tests, con ventanas que no hacen nada. Se registran una
/// vez por proceso, y los tests van a la vez en varios hilos.
#[cfg(test)]
pub fn register_quiet_classes() {
    unsafe extern "system" fn quiet(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> windows::Win32::Foundation::LRESULT {
        DefWindowProcW(h, m, w, l)
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| register_classes(quiet, quiet, quiet).expect("clases"));
}

/// El notch: ventana de herramienta sin borde, siempre encima, que no se
/// activa, por capas con alfa por píxel (sin botón en la barra de tareas,
/// nunca roba el foco al hacer clic).
pub fn create_island_window() -> Result<HWND> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            ISLAND_CLASS,
            w!("Notchi"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            hinst,
            None,
        )
    }
}

/// La ventana del renderer GPU, creada con su primer frame: muestra lo que
/// dibuja DirectComposition y nunca recibe entrada. La ventana del notch solo
/// lleva entonces la máscara de clics (un bitmap por capas), y ratón, lápiz y
/// toque siguen su alfa. Es propiedad de la del notch, así que queda justo
/// encima de ella cada vez que se eleva. `out`: su notch está fuera de las
/// capturas, y ella nace fuera: lleva los píxeles, y enseñarla antes la dejaría
/// salir en una grabación, o en la copia de su propio cristal. Devuelve también
/// si quedó como se pedía.
pub fn create_visual_window(island: HWND, out: bool) -> Result<(HWND, bool)> {
    let visual = unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            VISUAL_CLASS,
            w!("Notchi"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            island,
            None,
            GetModuleHandleW(None)?,
            None,
        )?
    };
    Ok((visual, !out || set_affinity(visual, true)))
}

/// Le dice a Windows si `hwnd` queda fuera de las capturas. True si quedó así.
pub fn set_affinity(hwnd: HWND, out: bool) -> bool {
    let want = if out { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE };
    let mut got = 0u32;
    unsafe { SetWindowDisplayAffinity(hwnd, want).is_ok() && GetWindowDisplayAffinity(hwnd, &mut got).is_ok() && got == want.0 }
}

/// El número de compilación de Windows (19041 = Windows 10 versión 2004, la
/// primera que sabe dejar una ventana fuera de las capturas en vez de
/// pintarla de negro).
pub fn windows_build() -> Option<u32> {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let mut buf = [0u16; 32];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion"),
            w!("CurrentBuildNumber"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
            Some(&mut size),
        )
    };
    if r.is_err() {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len]).trim().parse().ok()
}

/// Ventana auxiliar oculta: icono de bandeja, registro AppBar (avisos de
/// pantalla completa) y mensajes de energía.
pub fn create_helper_window() -> Result<HWND> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            HELPER_CLASS,
            &HSTRING::from(crate::paths::helper_title()),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            hinst,
            None,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MonitorInfo {
    pub handle: isize,
    /// Rectángulo completo del monitor en píxeles físicos.
    pub rect: RECT,
    /// Área de trabajo (sin la barra de tareas).
    pub work: RECT,
    pub dpi: u32,
}

impl MonitorInfo {
    /// Lo que necesita `core::displays` para colocar el notch.
    pub fn screen(&self) -> Screen {
        Screen {
            rect: px_rect(&self.rect),
            work: px_rect(&self.work),
            dpi: self.dpi,
        }
    }
}

pub fn px_rect(r: &RECT) -> PxRect {
    PxRect {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    }
}

pub fn monitor_info(hmon: HMONITOR) -> Option<MonitorInfo> {
    unsafe {
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(hmon, &mut mi).as_bool() {
            return None;
        }
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        Some(MonitorInfo {
            handle: hmon.0 as isize,
            rect: mi.rcMonitor,
            work: mi.rcWork,
            dpi: dx.max(96),
        })
    }
}

/// Los monitores conectados, dos listas en el mismo orden: las medidas de cada
/// uno con su asa, y lo que sabe de él `core::displays`: su identificador de
/// dispositivo (no cambia al reconectarlo; D103), su nombre (`\\.\DISPLAY1`) y
/// si es el principal.
#[derive(Default)]
pub struct Displays {
    pub info: Vec<MonitorInfo>,
    pub on: Vec<Connected>,
}

/// El `DeviceID` del monitor conectado a la salida `name` (`\\.\DISPLAY1`),
/// o el nombre si Windows no lo da.
fn monitor_id(name: &[u16]) -> Option<String> {
    let mut dd = DISPLAY_DEVICEW {
        cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
        ..Default::default()
    };
    let ok = unsafe { EnumDisplayDevicesW(PCWSTR(name.as_ptr()), 0, &mut dd, EDD_GET_DEVICE_INTERFACE_NAME) }.as_bool();
    let len = dd.DeviceID.iter().position(|&c| c == 0).unwrap_or(dd.DeviceID.len());
    (ok && len > 0).then(|| String::from_utf16_lossy(&dd.DeviceID[..len]))
}

/// Los monitores conectados ahora mismo.
pub fn displays() -> Displays {
    unsafe extern "system" fn each(hmon: HMONITOR, _hdc: HDC, _rect: *mut RECT, lp: LPARAM) -> BOOL {
        let out = &mut *(lp.0 as *mut Displays);
        let mut mi = MONITORINFOEXW::default();
        mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(hmon, &mut mi as *mut MONITORINFOEXW as *mut MONITORINFO).as_bool() {
            let len = mi.szDevice.iter().position(|&c| c == 0).unwrap_or(mi.szDevice.len());
            let name = String::from_utf16_lossy(&mi.szDevice[..len]);
            if let Some(info) = monitor_info(hmon) {
                out.info.push(info);
                out.on.push(Connected {
                    id: monitor_id(&mi.szDevice).unwrap_or_else(|| name.clone()),
                    name,
                    primary: mi.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
                    screen: info.screen(),
                });
            }
        }
        BOOL(1)
    }
    let mut out = Displays::default();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut out as *mut Displays as isize));
    }
    out
}

/// Dónde empieza el notch si al arrancar no hay ninguna pantalla en la lista:
/// la principal según Windows o, si tampoco la da, una de 1920×1080.
pub fn some_display() -> (MonitorInfo, Connected) {
    let info = monitor_info(unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) }).unwrap_or(MonitorInfo {
        handle: 0,
        rect: RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        },
        work: RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        },
        dpi: 96,
    });
    let on = Connected {
        primary: true,
        screen: info.screen(),
        ..Default::default()
    };
    (info, on)
}

/// El asa de la pantalla donde está el cursor; en un hueco, la más cercana.
pub fn cursor_monitor() -> isize {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
        MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST).0 as isize
    }
}

/// Si `w` es la ventana de un notch de este proceso.
pub fn is_notch(w: HWND) -> bool {
    let mut class = [0u16; 32];
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(w, Some(&mut pid));
        let n = GetClassNameW(w, &mut class).max(0) as usize;
        pid == GetCurrentProcessId() && class[..n] == *ISLAND_CLASS.as_wide()
    }
}

// ---------------------------------------------------------------- reloj de frames

/// Frecuencia de refresco de `hmon` en Hz según su modo actual (0 si no se sabe).
pub fn refresh_hz(hmon: HMONITOR) -> u32 {
    unsafe {
        let mut mi = MONITORINFOEXW::default();
        mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if !GetMonitorInfoW(hmon, &mut mi as *mut MONITORINFOEXW as *mut MONITORINFO).as_bool() {
            return 0;
        }
        let mut dm = DEVMODEW {
            dmSize: std::mem::size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        if EnumDisplaySettingsW(PCWSTR(mi.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut dm).as_bool() {
            dm.dmDisplayFrequency
        } else {
            0
        }
    }
}

/// La salida DXGI (pantalla) que muestra `hmon`, si algún adaptador la gobierna.
fn output_for(hmon: HMONITOR) -> Option<IDXGIOutput> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let mut i = 0;
        while let Ok(adapter) = factory.EnumAdapters1(i) {
            let mut j = 0;
            while let Ok(output) = adapter.EnumOutputs(j) {
                if output.GetDesc().is_ok_and(|d| d.Monitor == hmon) {
                    return Some(output);
                }
                j += 1;
            }
            i += 1;
        }
        None
    }
}

/// A qué espera el reloj en cada barrido vertical.
enum Vblank {
    /// `WaitForVBlank` en la pantalla del notch: su refresco real (60, 144, 240 Hz).
    Output(IDXGIOutput),
    /// Sin salida DXGI (algunas sesiones remotas): esperar a que DWM componga.
    Dwm,
    /// Ninguna de las dos bloquea bien: dormir un periodo (temporizador).
    Timer,
}

impl Vblank {
    fn for_monitor(hmon: HMONITOR) -> Self {
        match output_for(hmon) {
            Some(o) => Vblank::Output(o),
            None => Vblank::Dwm,
        }
    }

    fn name(&self) -> &'static str {
        match self {
            Vblank::Output(_) => "display vblank",
            Vblank::Dwm => "DWM flush",
            Vblank::Timer => "timer",
        }
    }

    /// Bloquea hasta el siguiente vblank. False si la fuente falló. El
    /// temporizador lleva su propio horario en `next_due` (segundos mono).
    fn wait(&self, period: f64, next_due: &mut f64) -> bool {
        match self {
            Vblank::Output(o) => unsafe { o.WaitForVBlank().is_ok() },
            Vblank::Dwm => unsafe { DwmFlush().is_ok() },
            Vblank::Timer => {
                let now = clock::mono();
                if *next_due < now || *next_due > now + 2.0 * period {
                    *next_due = now + period;
                }
                std::thread::sleep(Duration::from_secs_f64(*next_due - now));
                *next_due += period;
                true
            }
        }
    }
}

fn f64_load(a: &AtomicU64) -> f64 {
    f64::from_bits(a.load(Ordering::Acquire))
}

fn f64_store(a: &AtomicU64, v: f64) {
    a.store(v.to_bits(), Ordering::Release);
}

struct ClockShared {
    active: Mutex<bool>,
    cv: Condvar,
    /// Hay un WM_APP_FRAME en cola sin atender.
    pending: AtomicBool,
    stop: AtomicBool,
    /// Enviar un frame cada n vblanks (1 = a la frecuencia completa).
    divisor: AtomicU32,
    /// Tiempo enganchado (segundos mono) del último vblank.
    latest: AtomicU64,
    /// Estimación del periodo de refresco (segundos).
    period: AtomicU64,
    /// El monitor del notch (HMONITOR); el reloj sigue su pantalla.
    monitor: AtomicIsize,
    /// El reloj se reanudó tras estar parado (lo limpia la UI).
    resumed: AtomicBool,
    /// Frecuencia del modo de pantalla (Hz, 0 = desconocida).
    nominal_hz: AtomicU32,
    /// Cambió la configuración de pantalla: releer la frecuencia y la salida.
    display_changed: AtomicBool,
}

impl ClockShared {
    fn new(hz: u32, monitor: isize) -> Self {
        Self {
            active: Mutex::new(false),
            cv: Condvar::new(),
            pending: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            divisor: AtomicU32::new(1),
            latest: AtomicU64::new(clock::mono().to_bits()),
            period: AtomicU64::new(period_for_hz(hz).to_bits()),
            monitor: AtomicIsize::new(monitor),
            resumed: AtomicBool::new(true),
            nominal_hz: AtomicU32::new(hz),
            display_changed: AtomicBool::new(false),
        }
    }

    /// Cambia el divisor; si baja, despierta una siesta en curso para que el
    /// siguiente frame llegue en el próximo vblank y no al final de la siesta.
    fn set_divisor(&self, n: u32) {
        let n = n.max(1);
        let old = self.divisor.swap(n, Ordering::Relaxed);
        if n < old {
            let _active = self.active.lock().unwrap();
            self.cv.notify_all();
        }
    }

    /// Duerme `dur` entre frames ambientales tomados con divisor `div`. Vuelve
    /// antes si el divisor baja, el reloj se para o se apaga. Devuelve true si
    /// la siesta se cortó.
    fn nap(&self, div: u32, dur: std::time::Duration) -> bool {
        let deadline = std::time::Instant::now() + dur;
        let mut active = self.active.lock().unwrap();
        loop {
            if self.stop.load(Ordering::Relaxed) || !*active || self.divisor.load(Ordering::Relaxed) < div {
                return true;
            }
            let now = std::time::Instant::now();
            if now >= deadline {
                return false;
            }
            active = self.cv.wait_timeout(active, deadline - now).unwrap().0;
        }
    }
}

/// Un frame dirigido por vblank, tal como lo ve el hilo de UI.
#[derive(Clone, Copy, Debug)]
pub struct FrameTick {
    /// Tiempo enganchado (segundos mono) del vblank de este frame.
    pub vblank: f64,
    /// Periodo de refresco (segundos).
    pub period: f64,
    /// Primer frame tras estar parado el reloj.
    pub resumed: bool,
}

/// Envía `WM_APP_FRAME` en cada barrido vertical de la pantalla del notch
/// mientras está activo, y duerme (cero CPU) mientras está parado. Los
/// tiempos de frame van enganchados a la pantalla, así que cada paso de
/// animación es un múltiplo exacto de su periodo.
pub struct FrameClock {
    shared: Arc<ClockShared>,
}

impl FrameClock {
    pub fn start(hwnd: SendHwnd, monitor: isize) -> Self {
        let hz = refresh_hz(HMONITOR(monitor as *mut core::ffi::c_void));
        let shared = Arc::new(ClockShared::new(hz, monitor));
        let s = shared.clone();
        std::thread::Builder::new()
            .name("notchi-frame-clock".into())
            .spawn(move || clock_thread(s, hwnd))
            .expect("spawn frame clock");
        Self { shared }
    }

    /// Arrancar (true) o parar (false) el reloj.
    pub fn set_active(&self, on: bool) {
        let mut a = self.shared.active.lock().unwrap();
        if *a != on {
            *a = on;
            self.shared.cv.notify_all();
        }
    }

    #[cfg(test)]
    pub fn is_active(&self) -> bool {
        *self.shared.active.lock().unwrap()
    }

    /// Un frame en el próximo vblank, aunque el reloj duerma entre dos frames
    /// ambientales: lo que hace el usuario no espera a la siesta (D196).
    pub fn request(&self) {
        self.set_divisor(1);
        self.set_active(true);
    }

    /// Enviar cada `n` vblanks (1 = cada refresco).
    pub fn set_divisor(&self, n: u32) {
        self.shared.set_divisor(n);
    }

    /// Seguir la pantalla en la que está el notch y releer su frecuencia
    /// (puede haber cambiado entre 60 y 144 Hz en el mismo monitor).
    pub fn set_monitor(&self, hmon: isize) {
        self.shared.monitor.store(hmon, Ordering::Relaxed);
        self.shared.display_changed.store(true, Ordering::Release);
    }

    /// Frecuencia del modo de pantalla en Hz (estable, a diferencia de [`Self::period`]).
    pub fn nominal_hz(&self) -> f64 {
        match self.shared.nominal_hz.load(Ordering::Relaxed) {
            hz if hz >= 20 => hz as f64,
            _ => 1.0 / self.period(),
        }
    }

    /// Periodo de refresco de la pantalla del notch (segundos).
    pub fn period(&self) -> f64 {
        f64_load(&self.shared.period)
    }

    /// Llamar cuando llega un `WM_APP_FRAME`: el vblank al que pertenece.
    pub fn tick(&self) -> FrameTick {
        FrameTick {
            vblank: f64_load(&self.shared.latest),
            period: self.period(),
            resumed: self.shared.resumed.swap(false, Ordering::AcqRel),
        }
    }

    /// Llamar cuando un `WM_APP_FRAME` se ha atendido.
    pub fn frame_handled(&self) {
        self.shared.pending.store(false, Ordering::Release);
    }
}

impl Drop for FrameClock {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        self.shared.cv.notify_all();
    }
}

/// Cuánto dormir (segundos) antes de esperar el vblank que cumple `div`
/// refrescos desde `last_post`, o `None` si ya toca esperar al vblank.
fn ambient_nap_s(last_post: Option<f64>, now: f64, period: f64, div: u32) -> Option<f64> {
    if div <= 1 {
        return None;
    }
    let last = last_post?;
    let nap = last + (div as f64 - 1.5) * period - now;
    (nap > 0.001).then_some(nap)
}

/// Si en `t` ya han pasado al menos `div` refrescos desde `last_post`.
/// Usa el tiempo transcurrido en lugar del `n` de `VsyncTimeline::lock`,
/// porque con divisores altos (p. ej. 4 fps en 144/240 Hz, `div = 36..60`)
/// una siesta supera `RESYNC_PERIODS` y el reloj devuelve `n = 1`.
fn ambient_due(last_post: Option<f64>, t: f64, period: f64, div: u32) -> bool {
    if div <= 1 {
        return true;
    }
    let Some(last) = last_post else {
        return true;
    };
    let elapsed = t - last;
    if !elapsed.is_finite() || elapsed < 0.0 {
        return true;
    }
    (elapsed / period + 0.25).floor() >= div as f64
}

fn clock_thread(s: Arc<ClockShared>, hwnd: SendHwnd) {
    let mut monitor = s.monitor.load(Ordering::Relaxed);
    let hmon = |m: isize| HMONITOR(m as *mut core::ffi::c_void);
    let mut src = Vblank::for_monitor(hmon(monitor));
    let mut timeline = VsyncTimeline::new(f64_load(&s.period));
    let mut hz = s.nominal_hz.load(Ordering::Relaxed);
    // Cuándo se leyó por última vez el modo de pantalla (se relee cada
    // segundo mientras corre: los modos cambian sin avisar a un hilo de fondo).
    let mut checked_at = clock::mono();
    crate::pinfo!("frame clock: {} at {:.1} Hz", src.name(), 1.0 / timeline.period());
    // Instante enganchado del último frame enviado.
    let mut last_post: Option<f64> = None;
    // Esperas que volvieron al instante o fallaron seguidas (una fuente que no bloquea).
    let mut bad = 0u32;
    // Cuándo cayó el reloj al temporizador (reintenta la pantalla de vez en
    // cuando), y el siguiente tic del temporizador.
    let mut timer_since = 0.0f64;
    let mut next_due = 0.0f64;
    let mut parked = true;
    loop {
        {
            let mut active = s.active.lock().unwrap();
            if !*active {
                parked = true;
            }
            while !*active && !s.stop.load(Ordering::Relaxed) {
                active = s.cv.wait(active).unwrap();
            }
        }
        if s.stop.load(Ordering::Relaxed) {
            break;
        }
        let mut recheck = s.display_changed.swap(false, Ordering::AcqRel)
            || timeline.off_rhythm() >= OFF_RHYTHM_LIMIT
            || clock::mono() - checked_at > 1.0;
        if parked {
            parked = false;
            recheck = true;
            timeline.reset();
            last_post = None;
            s.resumed.store(true, Ordering::Release);
        }
        let m = s.monitor.load(Ordering::Relaxed);
        if recheck || m != monitor {
            checked_at = clock::mono();
            let now_hz = refresh_hz(hmon(m));
            if m != monitor || now_hz != hz {
                monitor = m;
                hz = now_hz;
                s.nominal_hz.store(hz, Ordering::Relaxed);
                src = Vblank::for_monitor(hmon(m));
                bad = 0;
                timeline.set_nominal_period(period_for_hz(hz));
                crate::pinfo!("frame clock: {} at {:.1} Hz", src.name(), 1.0 / timeline.period());
            } else if timeline.off_rhythm() >= OFF_RHYTHM_LIMIT {
                timeline.reset();
            }
        } else if matches!(src, Vblank::Timer) && clock::mono() - timer_since > 5.0 {
            // Puede que la pantalla vuelva a bloquear bien (estaba apagada, cambió de modo).
            src = Vblank::for_monitor(hmon(m));
            bad = 0;
        }

        let period = timeline.period();
        // Con divisor n (frames ambientales), dormir hasta poco antes del
        // vblank que toca: despertar en cada refresco para descartar 5 de cada
        // 6 costaba más CPU que los propios frames.
        let div = s.divisor.load(Ordering::Relaxed);
        if let Some(nap) = ambient_nap_s(last_post, clock::mono(), period, div) {
            // Interrumpible: si la UI baja el divisor (empieza un movimiento),
            // el frame siguiente llega en el próximo vblank.
            if s.nap(div, std::time::Duration::from_secs_f64(nap)) {
                continue;
            }
        }
        let t0 = clock::mono();
        let ok = src.wait(period, &mut next_due);
        let raw = clock::mono();
        // Una espera que vuelve en mucho menos de un periodo, una y otra vez,
        // no espera nada: marcar el paso con el temporizador en vez de girar.
        if !ok || raw - t0 < 0.15 * period {
            bad += 1;
            if bad >= 3 && !matches!(src, Vblank::Timer) {
                if timer_since == 0.0 {
                    crate::pwarn!(
                        "frame clock: {} isn't blocking ({}); using the timer",
                        src.name(),
                        if ok { "returns at once" } else { "fails" }
                    );
                }
                src = Vblank::Timer;
                timer_since = raw;
            }
            if !ok || bad >= 3 {
                continue;
            }
        } else {
            bad = 0;
        }

        let (t, n) = timeline.lock(raw);
        if n == 0 {
            continue;
        }
        f64_store(&s.latest, t);
        f64_store(&s.period, timeline.period());
        let div = s.divisor.load(Ordering::Relaxed);
        if !ambient_due(last_post, t, timeline.period(), div) {
            continue;
        }
        if !s.pending.swap(true, Ordering::AcqRel) {
            last_post = Some(t);
            unsafe {
                let _ = PostMessageW(hwnd.hwnd(), WM_APP_FRAME, WPARAM(0), LPARAM(0));
            }
        }
    }
}

/// Da la vuelta al marco de una ventana con barra de título, como hace Windows
/// en árabe: los botones a la izquierda y el icono a la derecha (D220).
/// `DWMWA_NONCLIENT_RTL_LAYOUT` solo los dibuja allí: los clics siguen a la
/// derecha. El estilo mueve las dos cosas, y también la x de lo de dentro, que
/// deshacen `client_x` y `Gfx::blit_to`: quien la refleja es `Ui`.
pub fn turn_frame(hwnd: HWND, turned: bool) {
    use windows::Win32::UI::WindowsAndMessaging::*;
    let flag = WS_EX_LAYOUTRTL.0 as isize;
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, if turned { ex | flag } else { ex & !flag });
        let same = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, same | SWP_FRAMECHANGED);
    }
}

/// La x del ratón (px) contada desde la izquierda, en una ventana de `w` de
/// ancho con el marco del revés (`turned`) o no. Es la cuenta de
/// `ScreenToClient`: el origen está en el borde derecho, no en el último píxel.
pub fn client_x(x: i32, w: i32, turned: bool) -> i32 {
    if turned {
        w - x
    } else {
        x
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turned_frame_is_pressed_where_its_buttons_are() {
        // Una ventana que no se enseña: Windows ya dice qué hay en cada punto.
        use windows::Win32::Graphics::Gdi::ScreenToClient;
        use windows::Win32::UI::WindowsAndMessaging::*;
        unsafe {
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!(""),
                WS_OVERLAPPEDWINDOW,
                100,
                100,
                600,
                300,
                None,
                None,
                None,
                None,
            )
            .expect("ventana");
            let hit = |x: i32, y: i32| DefWindowProcW(hwnd, WM_NCHITTEST, WPARAM(0), LPARAM(((y << 16) | x) as isize)).0 as u32;
            // La x del primer punto de `what` a la altura del título.
            let first = |what: u32| (100..700).find(|x| hit(*x, 115) == what);
            let mut rc = RECT::default();
            let mut seen = Vec::new();
            for turned in [false, true, false] {
                turn_frame(hwnd, turned);
                let close = first(HTCLOSE).expect("el botón de cerrar");
                assert_eq!(close < 300, turned, "{close}");
                // El ratón de la ventana, siempre desde la izquierda.
                GetClientRect(hwnd, &mut rc).unwrap();
                let left = |x: i32| {
                    let mut p = POINT { x, y: 200 };
                    let _ = ScreenToClient(hwnd, &mut p);
                    client_x(p.x, rc.right, turned)
                };
                assert_eq!(left(400) - left(150), 250, "{turned}");
                seen.push(left(150));
            }
            assert_eq!(seen, [seen[0]; 3], "el mismo punto, con los dos marcos");
            let _ = DestroyWindow(hwnd);
        }
    }

    #[test]
    fn window_classes_carry_the_product_name() {
        for class in [ISLAND_CLASS, HELPER_CLASS, VISUAL_CLASS, SETTINGS_CLASS] {
            assert!(unsafe { class.to_string() }.unwrap().starts_with("Notchi."));
        }
    }

    #[test]
    fn the_visual_window_is_born_out_of_the_captures() {
        // Se crea al llegar la GPU, con el notch ya fuera: si naciera dentro,
        // saldría en una grabación hasta que algo volviera a pedirlo.
        register_quiet_classes();
        for out in [false, true] {
            let island = create_island_window().unwrap();
            let (visual, done) = create_visual_window(island, out).unwrap();
            let mut got = 0u32;
            unsafe {
                GetWindowDisplayAffinity(visual, &mut got).unwrap();
                // La visual es de la otra: se va con ella.
                DestroyWindow(island).unwrap();
                assert!(!IsWindow(visual).as_bool());
            }
            assert!(done && (got != 0) == out);
        }
    }

    #[test]
    fn a_lower_divisor_cuts_the_nap_short() {
        let s = Arc::new(ClockShared::new(60, 0));
        *s.active.lock().unwrap() = true;
        s.set_divisor(6);
        let waker = s.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(30));
            waker.set_divisor(1);
        });
        let t0 = std::time::Instant::now();
        let cut = s.nap(6, std::time::Duration::from_millis(800));
        t.join().unwrap();
        assert!(cut, "la siesta debía cortarse");
        assert!(t0.elapsed() < std::time::Duration::from_millis(300), "{:?}", t0.elapsed());
        // Sin cambios, la siesta dura lo pedido.
        let t1 = std::time::Instant::now();
        assert!(!s.nap(1, std::time::Duration::from_millis(40)));
        assert!(t1.elapsed() >= std::time::Duration::from_millis(35));
    }

    #[test]
    fn a_requested_frame_does_not_wait_for_the_ambient_nap() {
        // Música abierta va a 4 fps (O7): un clic esperaba hasta 250 ms (D196).
        let clock = FrameClock {
            shared: Arc::new(ClockShared::new(60, 0)),
        };
        clock.set_active(true);
        clock.set_divisor(15);
        let s = clock.shared.clone();
        let nap = std::thread::spawn(move || {
            let t0 = std::time::Instant::now();
            (s.nap(15, std::time::Duration::from_millis(800)), t0.elapsed())
        });
        std::thread::sleep(std::time::Duration::from_millis(30));
        clock.request();
        let (cut, took) = nap.join().unwrap();
        assert!(cut, "el frame pedido debía cortar la siesta");
        assert!(took < std::time::Duration::from_millis(300), "{took:?}");
        // Y sale en el próximo vblank, no en el que tocaba al ambiental.
        assert_eq!(clock.shared.divisor.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn high_refresh_ambient_divisors_do_not_stall_after_resync() {
        // 4 fps en 144 Hz (div = 36) y 240 Hz (div = 60), y 8 fps en 240 Hz (div = 30):
        // la siesta supera RESYNC_PERIODS (30), así que VsyncTimeline::lock devuelve n = 1,
        // pero el frame igualmente cumple su divisor y no vuelve a dormirse.
        for (hz, fps) in [(144.0, 4.0), (240.0, 4.0), (240.0, 8.0), (360.0, 8.0)] {
            let period = 1.0 / hz;
            let div = notchi_core::frametime::ambient_divisor(hz, fps);
            let mut tl = VsyncTimeline::new(period);
            let (t0, _) = tl.lock(10.0);
            let last_post = Some(t0);
            let nap = ambient_nap_s(last_post, t0, period, div).expect("debe dormir");
            // Tras dormir y esperar el vblank que toca, lock resincroniza (n = 1)
            // cuando div > 30, pero ambient_due confirma que ya toca publicar.
            let next_vblank = t0 + div as f64 * period;
            let (t1, _) = tl.lock(next_vblank);
            assert!(
                ambient_due(last_post, t1, tl.period(), div),
                "{hz} Hz @ {fps} fps (div={div}, nap={nap:.4}s) no debe quedarse esperando"
            );
            // Un vblank antes todavía no toca, pero ya no vuelve a dormir.
            let early = t0 + (div - 1) as f64 * period;
            assert!(!ambient_due(last_post, early, period, div));
            assert!(ambient_nap_s(last_post, early, period, div).is_none());
        }
    }

    #[test]
    fn displays_lists_the_primary_monitor() {
        let d = displays().on;
        assert!(d.iter().any(|m| m.primary), "{d:?}");
        assert!(d.iter().all(|m| m.name.starts_with(r"\\.\DISPLAY")), "{d:?}");
    }
}
