//! La ventana de ajustes (spec de ajustes, 5; D106): una ventana normal de
//! Windows con aire de iOS, dibujada con el mismo `Ui` que el notch pero por
//! software, a un DIB que se copia en `WM_PAINT`. Una sola; cerrada no deja
//! nada (su `Gfx` y su ventana se sueltan con ella). Sigue el modo claro u
//! oscuro de Windows. No guarda nada por su cuenta: cada cambio sale de
//! `paint` como unos ajustes nuevos que la app aplica (`App::apply_settings`).

mod controls;
mod sections;

use crate::gfx::{Gfx, TextStyle, Weight};
use crate::icons::Icon;
use crate::ui::{wid, wid_n, CursorKind, Hit, Input, MouseButton, Ui, WidgetId};
use crate::window::{client_x, displays, monitor_info, px_rect, turn_frame, MonitorInfo, SETTINGS_CLASS};
pub use controls::FileRequest;
use controls::{Ctl, CtlKey, GuideAct, Notice};
use notchi_core::displays::Connected;
use notchi_core::geom::{Color, Point, Rect};
use notchi_core::i18n::Text;
use notchi_core::mirror::{forward, Area};
use notchi_core::news::{since, Sheet, Tour, RELEASES};
use notchi_core::rusty_look::{Material, Painted};
use notchi_core::settings::Settings;
use notchi_core::settings_layout::{
    clamp_scroll, notice_lift, reveal_scroll, scroll_into_view, sidebar_layout, zoomed, zoomed_size, SidebarLayout, LIST_TOP, SEARCH_H,
    SEARCH_Y,
};
use notchi_core::settings_theme::{colors, SettingsColors};
use notchi_core::welcome::Step;
use windows::core::{w, Result};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, InvalidateRect, MonitorFromWindow, ValidateRect, MONITOR_DEFAULTTONEAREST, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Tamaño inicial y mínimo de la ventana (dp).
const SIZE: (f32, f32) = (880.0, 600.0);
/// Tamaño mínimo; la columna izquierda se desplaza si no cabe (D165).
const MIN: (f32, f32) = (700.0, 480.0);
/// Lo más ancho que llega a ser un paso de la bienvenida (D182).
const GUIDE_W: f32 = 720.0;
/// Columna izquierda.
const SIDEBAR_W: f32 = notchi_core::settings_layout::SIDEBAR_W;
/// Lo que baja el panel por cada paso de la rueda (dp).
const WHEEL_STEP: f32 = 48.0;
/// Temporizador de las animaciones (interruptores, cambio de sección).
const TIMER_ANIM: usize = 1;
/// Temporizador de un disparo: el botón que espera su segunda pulsación se
/// desarma (D166).
const TIMER_ARM: usize = 2;
/// Lo que se puede escribir en el buscador.
const SEARCH_MAX: usize = 60;

/// El campo del buscador.
fn search_id() -> WidgetId {
    wid("set.search")
}
/// `DWMWA_USE_IMMERSIVE_DARK_MODE`: barra de título oscura.
const DWMWA_DARK: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(20);
/// `DWMWA_CAPTION_COLOR` y `DWMWA_TEXT_COLOR`: los de la barra de título.
const DWMWA_CAPTION: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(35);
const DWMWA_CAPTION_TEXT: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(36);
/// `DWMWA_SYSTEMBACKDROP_TYPE`: el material que Windows pinta detrás.
const DWMWA_BACKDROP: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(38);
/// `DWMWA_COLOR_DEFAULT`: el que ponga Windows.
const COLOR_DEFAULT: u32 = 0xFFFF_FFFF;

/// Lo que Windows pinta de la ventana además de lo nuestro: el material de
/// detrás y la barra de título (D485). Solo se toca al seguir a Rusty Files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Frame {
    /// Un `DWM_SYSTEMBACKDROP_TYPE`; 0, ninguno.
    backdrop: u32,
    /// `COLORREF`, o [`COLOR_DEFAULT`].
    caption: u32,
    text: u32,
}

impl Frame {
    /// El de una ventana de Windows cualquiera.
    const PLAIN: Frame = Frame {
        backdrop: 0,
        caption: COLOR_DEFAULT,
        text: COLOR_DEFAULT,
    };

    /// El de Rusty Files. Con material, la barra la pinta él; sin él, del color
    /// de la ventana.
    fn of(material: Material, c: &SettingsColors) -> Frame {
        let backdrop = match material {
            Material::Mica => 2,
            // Para HyperGlass, el acrílico: es a lo que cae Rusty Files cuando
            // su cristal no puede ir (`docs/addons.md`).
            Material::Acrylic | Material::Glass => 3,
            Material::MicaAlt => 4,
            Material::Solid => {
                let bgr = |c: Color| c.to_hex().swap_bytes() >> 8;
                return Frame {
                    backdrop: 0,
                    caption: bgr(c.window),
                    text: bgr(c.text),
                };
            }
        };
        Frame { backdrop, ..Frame::PLAIN }
    }
}
/// No lo exporta windows-rs 0.58.
const WM_MOUSELEAVE: u32 = 0x02A3;
/// En el `lParam` de `WM_KEYDOWN`: la tecla ya estaba pulsada.
const KEY_REPEATED: isize = 1 << 30;

const TITLE: Text = Text::new("Settings");

use notchi_core::settings_schema::Group;
/// Las secciones de la columna izquierda: viven en la tabla de los ajustes
/// (D164, D165); aquí solo se les pone icono.
pub use notchi_core::settings_schema::Section;

/// El icono monocromo de cada sección en la columna izquierda.
fn section_icon(s: Section) -> Icon {
    match s {
        Section::General => Icon::Gear,
        Section::Language => Icon::Keyboard,
        Section::Notch => Icon::Mouse,
        Section::ClosedNotch => Icon::Face,
        Section::Display => Icon::Monitor,
        Section::Appearance => Icon::Palette,
        Section::Pages => Icon::Copy,
        Section::Music => Icon::Music,
        Section::Pomodoro => Icon::Timer,
        Section::Water => Icon::Drop,
        Section::Todo => Icon::ListChecks,
        Section::Shelf => Icon::Tray,
        Section::Clipboard => Icon::Clipboard,
        Section::Devices => Icon::Battery,
        Section::Desktops => Icon::Desktops,
        Section::Resources => Icon::Gauge,
        Section::Notices => Icon::Bell,
        Section::Accessibility => Icon::Sun,
        Section::Rules => Icon::Bolt,
        Section::Privacy => Icon::Folder,
        Section::Advanced => Icon::Sliders,
        Section::About => Icon::Info,
    }
}

/// La columna izquierda: las secciones que salen, por grupos, y dónde va
/// cada una (sin desplazar).
struct Sidebar {
    sections: Vec<Section>,
    groups: Vec<Group>,
    layout: SidebarLayout,
}

impl Sidebar {
    fn new() -> Self {
        let sections = Section::visible();
        let groups: Vec<Group> = Group::ALL
            .iter()
            .copied()
            .filter(|g| sections.iter().any(|s| s.group() == *g))
            .collect();
        let counts: Vec<usize> = groups.iter().map(|g| sections.iter().filter(|s| s.group() == *g).count()).collect();
        Sidebar {
            layout: sidebar_layout(&counts),
            sections,
            groups,
        }
    }

    /// El alto de todo lo que lleva, para acotar su desplazamiento.
    fn content_h(&self) -> f32 {
        self.layout.bottom + 12.0
    }

    fn index(&self, s: Section) -> usize {
        self.sections.iter().position(|x| *x == s).unwrap_or(0)
    }

    /// El desplazamiento que deja la fila de `s` a la vista con la ventana
    /// de alto `view_h`.
    fn follow(&self, s: Section, scroll: f32, view_h: f32) -> f32 {
        let Some(r) = self.layout.items.get(self.index(s)) else {
            return scroll;
        };
        let mut out = scroll;
        if r.y - out < LIST_TOP + 4.0 {
            out = r.y - LIST_TOP - 4.0;
        } else if r.bottom() - out > view_h - 8.0 {
            out = r.bottom() - view_h + 8.0;
        }
        clamp_scroll(out, self.content_h(), view_h)
    }
}

/// `c` para siempre. `Ctl` quiere los colores `'static`: los de Rusty Files se
/// guardan una vez cada uno (unos doscientos bytes) y se reutilizan; solo crece
/// si el usuario va cambiando de aspecto con la ventana abierta (D157, D383).
fn kept(c: SettingsColors) -> &'static SettingsColors {
    static KEPT: std::sync::Mutex<Vec<&'static SettingsColors>> = std::sync::Mutex::new(Vec::new());
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(k) = kept.iter().find(|k| ***k == c) {
        return k;
    }
    let c: &'static SettingsColors = Box::leak(Box::new(c));
    kept.push(c);
    c
}

/// Si la ventana va en oscuro: el tema de Rusty Files (el que se ve en su
/// `look.json` o, sin él, el que fije en sus ajustes; oscuro y negro, oscuro;
/// D149) y si no, el modo de Windows para las apps
/// (`AppsUseLightTheme` = 0). Con `STABAR_SIMULATE=1`,
/// `STABAR_THEME=light|dark` lo fuerza (pruebas).
pub fn windows_dark(simulate: bool) -> bool {
    if simulate {
        match std::env::var("STABAR_THEME").as_deref() {
            Ok("dark") => return true,
            Ok("light") => return false,
            _ => {}
        }
    }
    if let Some(dark) = crate::rusty::dark() {
        return dark;
    }
    if !simulate {
        if let Some(dark) = crate::addon::rusty_files_setting("theme", true).and_then(|t| notchi_core::addon::theme_is_dark(&t)) {
            return dark;
        }
    }
    let mut value = 1u32;
    let mut size = 4u32;
    let ok = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut core::ffi::c_void),
            Some(&mut size),
        )
    };
    ok.is_ok() && value == 0
}

/// Lo que la ventana enseña en vez de las secciones (D182): un paso de la
/// bienvenida, el aspecto de serie nuevo (los valores de serie de ahora) o una
/// pantalla de las novedades (D200, D490).
#[derive(Clone, Debug, PartialEq)]
pub enum Guide {
    Welcome(Step),
    Look(Box<Settings>),
    News(Tour),
}

impl Guide {
    /// Las novedades desde la primera pantalla. La de Rusty Files, solo si
    /// Notchi corre como complemento suyo.
    pub fn news(sheet: &Sheet) -> Guide {
        Guide::News(Tour::new(sheet, notchi_core::addon::running()))
    }
}

pub struct SettingsWindow {
    pub hwnd: HWND,
    guide: Option<Guide>,
    /// Un botón pidió cerrar la ventana (`take_close`).
    closing: bool,
    /// Al cerrarla toca la bienvenida: son las novedades que salieron solas
    /// a quien viene de antes de ella (D320).
    welcome_after: bool,
    gfx: Gfx,
    input: Input,
    hits: Vec<Hit>,
    section: Section,
    dark: bool,
    /// Los colores del aspecto de Rusty Files, si el notch lo sigue y es del
    /// lado de la ventana (D157, D383); `None`, los de su lado.
    followed: Option<&'static SettingsColors>,
    /// El material de detrás y la barra de título que tiene puestos (D485).
    frame: Frame,
    /// El tamaño del texto de Rusty Files (D384); multiplica la escala.
    zoom: f32,
    /// El marco está del revés, por el idioma (D220).
    turned: bool,
    simulate: bool,
    tracking: bool,
    ctl: Ctl,
    /// Los ajustes provisionales del último pintado (D133).
    preview: Option<Settings>,
    /// Cuánto se ha desplazado el panel derecho (dp).
    scroll: f32,
    /// El alto del contenido de la sección en el último frame: la rueda se
    /// acota con él antes de dibujar (D117).
    content_h: f32,
    /// Los monitores conectados (se releen con `WM_DISPLAYCHANGE`).
    displays: Vec<Connected>,
    /// Los dispositivos con batería que ve la app (`set_devices`).
    devices: Vec<notchi_core::devices::Device>,
    /// El foco del teclado acaba de moverse: el panel se desplaza hasta él.
    focus_moved: bool,
    /// El aviso de abajo ya estaba en el último fotograma.
    notice_seen: bool,
    /// Cuánto se ha desplazado la columna izquierda (dp), y si tiene que
    /// enseñar la sección elegida (tras las flechas o un enlace).
    sidebar_scroll: f32,
    sidebar_follow: bool,
    /// Se está usando el teclado: con el foco en la lista de secciones, la
    /// elegida lleva el anillo. Un clic lo quita.
    keyboard: bool,
    /// Lo escrito en el buscador (D166); con algo, el panel enseña los
    /// resultados.
    query: String,
    /// Enter en el buscador: al primer resultado.
    search_enter: bool,
    /// Un diálogo de archivo pedido por la ventana, para la app.
    request: Option<FileRequest>,
    /// Mis skins (D180): las guardadas, que la app lee al abrir la ventana y
    /// tras cada cambio, y el énfasis de Windows.
    skins: Vec<notchi_core::skin::SavedSkin>,
    windows_accent: Option<u32>,
    /// Lo que la ventana sabe del estado de la app (`set_live`).
    live: Live,
}

/// Lo de la app que la ventana enseña y no está en los ajustes (D181): las
/// listas de tareas, si el PC va con batería y si el cristal corre.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Live {
    pub lists: Vec<(u32, String)>,
    pub on_battery: bool,
    pub glass: bool,
    /// Se sigue a un Rusty Files con cristal (D386).
    pub rusty_glass: bool,
    /// Rusty Files escribe `look.json`: su letra y su tamaño se saben.
    pub rusty_look: bool,
    /// Las reglas (D186).
    pub rules: crate::app::RulesView,
    /// La versión que corre, para las novedades (D200).
    pub version: &'static str,
    /// Lo que no se está guardando, una línea por archivo (D390).
    pub unsaved: Vec<String>,
    /// Los recursos que este PC no da, de los que se han pedido o mirado.
    pub resources_gone: notchi_core::resources::Kinds,
    /// Las gráficas, los discos y los adaptadores de red que tiene.
    pub resource_parts: notchi_core::resource_prefs::Parts,
    /// Los reproductores vistos desde que arrancó Notchi (D531).
    pub players: Vec<notchi_core::players::Player>,
}

impl Live {
    /// Las novedades que lleva el exe, hasta la versión que corre.
    pub fn news(&self) -> Sheet {
        since(RELEASES, "", self.version)
    }
}

impl SettingsWindow {
    /// Si lo que enseña depende de lo que hay en este PC para Recursos del
    /// sistema: su sección, el buscador y "Todos los ajustes".
    pub fn wants_parts(&self) -> bool {
        !self.query.trim().is_empty() || matches!(self.section, Section::Resources | Section::Advanced)
    }

    /// Crea la ventana centrada en el monitor del notch y la trae al frente.
    /// Con `focus` a `false` (la bienvenida que se abre sola, D182) sale a la
    /// vista sin quitarle el teclado a la ventana de delante.
    /// `zoom` es el tamaño del texto de Rusty Files, si se sigue (D384).
    pub fn open(monitor: &MonitorInfo, simulate: bool, focus: bool, zoom: f32) -> Result<Self> {
        let win = Self::create(monitor, simulate, zoom)?;
        unsafe {
            if focus {
                let _ = ShowWindow(win.hwnd, SW_SHOW);
                let _ = SetForegroundWindow(win.hwnd);
            } else {
                let _ = ShowWindow(win.hwnd, SW_SHOWNOACTIVATE);
            }
        }
        Ok(win)
    }

    /// La ventana, sin enseñarla.
    fn create(monitor: &MonitorInfo, simulate: bool, zoom: f32) -> Result<Self> {
        let s = monitor.dpi as f32 / 96.0;
        let r = monitor.work;
        // Con el texto grande no se sale de la pantalla.
        let (w, h) = ((SIZE.0 * s) as i32, (SIZE.1 * s) as i32);
        let (w, h) = zoomed_size((w, h), zoom, (r.right - r.left, r.bottom - r.top));
        let x = r.left + ((r.right - r.left) - w) / 2;
        let y = r.top + ((r.bottom - r.top) - h) / 2;
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                SETTINGS_CLASS,
                w!("Notchi"),
                WS_OVERLAPPEDWINDOW,
                x,
                y,
                w,
                h,
                None,
                None,
                GetModuleHandleW(None)?,
                None,
            )?
        };
        let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
        let gfx = Gfx::software(dpi as f32 * zoom, hwnd)?;
        let mut win = Self {
            hwnd,
            guide: None,
            closing: false,
            welcome_after: false,
            gfx,
            input: Input::default(),
            hits: Vec::new(),
            section: Section::General,
            dark: windows_dark(simulate),
            turned: false,
            followed: None,
            frame: Frame::PLAIN,
            zoom,
            simulate,
            tracking: false,
            ctl: Ctl::default(),
            preview: None,
            scroll: 0.0,
            content_h: 0.0,
            displays: displays().on,
            devices: Vec::new(),
            focus_moved: false,
            notice_seen: false,
            sidebar_scroll: 0.0,
            sidebar_follow: false,
            keyboard: false,
            query: String::new(),
            search_enter: false,
            request: None,
            skins: Vec::new(),
            windows_accent: None,
            live: Live::default(),
        };
        win.apply_title_bar();
        win.face_language();
        Ok(win)
    }

    /// Enseña la bienvenida desde el primer paso, o el aspecto nuevo.
    pub fn show_guide(&mut self, guide: Guide) {
        // Minimizada no se vería (la cerraron desde la barra de tareas): sale
        // a la vista, sin tomar el foco.
        unsafe {
            if IsIconic(self.hwnd).as_bool() {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
        }
        self.clear_search();
        self.set_guide(Some(guide));
        self.invalidate();
    }

    /// Si enseña la bienvenida o el aspecto nuevo.
    pub fn guiding(&self) -> bool {
        self.guide.is_some()
    }

    /// Si enseña las novedades.
    pub fn showing_news(&self) -> bool {
        matches!(self.guide, Some(Guide::News(_)))
    }

    /// Las novedades que salen solas llevan detrás la bienvenida (D320).
    pub fn set_welcome_after(&mut self, on: bool) {
        self.welcome_after = on;
    }

    /// Van a cerrarla: si antes toca la bienvenida. Solo la primera vez; la
    /// que ya se hizo mientras tanto, desde General, no se repite.
    pub fn take_welcome(&mut self, s: &Settings) -> bool {
        std::mem::take(&mut self.welcome_after) && !s.welcome_done
    }

    /// Si un botón pidió cerrar la ventana en el último pintado.
    pub fn take_close(&mut self) -> bool {
        std::mem::take(&mut self.closing)
    }

    /// Cambia de paso (o vuelve a las secciones), desde arriba.
    fn set_guide(&mut self, guide: Option<Guide>) {
        self.guide = guide;
        self.scroll = 0.0;
        self.content_h = 0.0;
        self.sidebar_follow = true;
        self.ctl.close_menu();
        self.ctl.clear_focus();
        self.ctl.notice = None;
    }

    /// Hace lo que pide un botón de la bienvenida sobre `s`, los ajustes de
    /// este pintado.
    fn guide_act(&mut self, act: GuideAct, s: &mut Settings) {
        match act {
            GuideAct::Start => {
                // Hecha desde que se abre, como la que se abre sola (D182).
                s.welcome_done = true;
                self.set_guide(Some(Guide::Welcome(Step::Hello)));
            }
            GuideAct::Back | GuideAct::Next => {
                let on = act == GuideAct::Next;
                let to = match self.guide.take() {
                    Some(Guide::Welcome(step)) => {
                        if on {
                            step.passed(s);
                        }
                        Some(Guide::Welcome(step.go(on)))
                    }
                    Some(Guide::News(mut tour)) => {
                        tour.go(on);
                        Some(Guide::News(tour))
                    }
                    other => other,
                };
                self.set_guide(to);
            }
            GuideAct::Close => self.closing = true,
            GuideAct::News => self.set_guide(Some(Guide::news(&self.live.news()))),
            GuideAct::FullList => crate::shell::open_full_list(),
            GuideAct::Settings => {
                self.section = Section::General;
                self.set_guide(None);
            }
            GuideAct::Apply => {
                if let Some(Guide::Look(new)) = self.guide.take() {
                    let before = s.clone();
                    let keys = notchi_core::welcome::apply_look(s, &new);
                    self.section = Section::Appearance;
                    self.set_guide(None);
                    let text = notchi_core::t!("The new look is on.").to_string();
                    self.ctl.notice = Some(Notice {
                        text,
                        undo: Some((before, keys)),
                    });
                }
            }
        }
    }

    pub fn bring_to_front(&self) {
        unsafe {
            if IsIconic(self.hwnd).as_bool() {
                let _ = ShowWindow(self.hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(self.hwnd);
        }
    }

    fn apply_title_bar(&self) {
        let on = BOOL::from(self.dark);
        unsafe {
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_DARK,
                &on as *const BOOL as *const _,
                std::mem::size_of::<BOOL>() as u32,
            );
        }
    }

    /// Pide a Windows el material de detrás y la barra de título, si cambian.
    /// `false` si no sabe pintar ese material (Windows 10, o un 11 de los
    /// primeros): la ventana tiene que ir opaca.
    fn set_frame(&mut self, want: Frame) -> bool {
        if want == self.frame {
            return true;
        }
        let set = |what, v: u32| {
            // SAFETY: la ventana es nuestra y `v` vive durante la llamada, que
            // lee sus cuatro bytes.
            unsafe { DwmSetWindowAttribute(self.hwnd, what, &v as *const u32 as *const _, 4) }.is_ok()
        };
        if want.backdrop != self.frame.backdrop {
            if !set(DWMWA_BACKDROP, want.backdrop) && want.backdrop != 0 {
                crate::pinfo!("look: this Windows has no backdrop {} for the window; opaque", want.backdrop);
                return false;
            }
            crate::pinfo!("look: window backdrop {}", want.backdrop);
            // Con el marco por toda la ventana, Windows respeta su alfa.
            let m = if want.backdrop == 0 { 0 } else { -1 };
            let all = MARGINS {
                cxLeftWidth: m,
                cxRightWidth: m,
                cyTopHeight: m,
                cyBottomHeight: m,
            };
            // SAFETY: la ventana es nuestra y `all` vive durante la llamada.
            let _ = unsafe { DwmExtendFrameIntoClientArea(self.hwnd, &all) };
        }
        // Un Windows sin estos colores deja la barra clara u oscura.
        set(DWMWA_CAPTION, want.caption);
        set(DWMWA_CAPTION_TEXT, want.text);
        self.frame = want;
        true
    }

    /// El marco, hacia el lado del idioma de ahora: al abrir y al cambiarlo.
    fn face_language(&mut self) {
        let turned = Area::Settings.mirrors(notchi_core::i18n::lang().rtl());
        if self.turned != turned {
            self.turned = turned;
            turn_frame(self.hwnd, turned);
        }
    }

    /// Lo que se pinta ahora (D157, D383): la ventana toma el lado y los colores
    /// de Rusty Files, si se sigue.
    pub fn set_look(&mut self, p: &Painted) {
        self.look_side();
        // Si no está instalada, ya lo dice el notch en el log.
        self.gfx.kit.set_family(p.font.as_deref());
        self.set_zoom(p.zoom);
        let mut c = p.windows.filter(|_| p.dark == Some(self.dark));
        if let Some(c) = &mut c {
            // El material puede cambiar sin que cambie ningún color, y al revés.
            match p.window_veil {
                Some(veil) if self.set_frame(Frame::of(p.material, c)) => c.window = veil,
                _ => _ = self.set_frame(Frame::of(Material::Solid, c)),
            }
        } else {
            self.set_frame(Frame::PLAIN);
        }
        let c = c.map(kept);
        if c != self.followed {
            self.followed = c;
            self.invalidate();
        }
    }

    /// El tamaño del texto de Rusty Files (D384) agranda la ventana entera
    /// alrededor de su centro, sin salirse de la pantalla ni ponerse delante.
    fn set_zoom(&mut self, zoom: f32) {
        if zoom == self.zoom {
            return;
        }
        let by = zoom / self.zoom;
        self.zoom = zoom;
        self.gfx.set_dpi(self.gfx.scale() * 96.0 * by);
        let mut r = RECT::default();
        // SAFETY: la ventana es nuestra y los punteros son de esta función.
        unsafe {
            // Maximizada o minimizada, Windows ya sabe a qué tamaño volver.
            let loose = !IsZoomed(self.hwnd).as_bool() && !IsIconic(self.hwnd).as_bool();
            let there = loose && GetWindowRect(self.hwnd, &mut r).is_ok();
            let room = monitor_info(MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST));
            if let Some(m) = room.filter(|_| there) {
                let to = zoomed(px_rect(&r), by, px_rect(&m.work));
                let (w, h) = (to.right - to.left, to.bottom - to.top);
                let _ = SetWindowPos(self.hwnd, None, to.left, to.top, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
            }
        }
        self.invalidate();
    }

    /// El lado, claro u oscuro, que toca ahora.
    fn look_side(&mut self) {
        let dark = windows_dark(self.simulate);
        if dark != self.dark {
            self.dark = dark;
            self.apply_title_bar();
            self.invalidate();
        }
    }

    pub fn invalidate(&self) {
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, false);
        }
    }

    fn scale(&self) -> f32 {
        self.gfx.scale()
    }

    /// Lleva la ventana a `section` (`--settings=<sección>`, el engranaje de
    /// una página); una sección que no sale no cambia nada.
    pub fn show_section(&mut self, section: Section) {
        if !Section::visible().contains(&section) {
            return;
        }
        self.clear_search();
        self.guide = None;
        self.section = section;
        self.scroll = 0.0;
        self.content_h = 0.0;
        self.sidebar_follow = true;
        self.ctl.close_menu();
        self.ctl.clear_focus();
        self.invalidate();
    }

    /// Si es la ventana que el usuario tiene delante.
    pub fn in_front(&self) -> bool {
        unsafe { GetForegroundWindow() == self.hwnd }
    }

    /// Quita ese aviso, si es el que se ve: ya no es verdad.
    pub fn drop_notice(&mut self, text: &str) {
        if self.ctl.notice.as_ref().is_some_and(|n| n.text == text) {
            self.ctl.notice = None;
            self.invalidate();
        }
    }

    /// Lo último hecho fuera de la ventana (importar, exportar), con su
    /// "Deshacer" si lo tiene.
    pub fn set_notice(&mut self, text: String, undo: Option<(Settings, Vec<&'static str>)>) {
        self.ctl.notice = Some(Notice { text, undo });
        // El aviso, o una skin recién importada, pudo tapar el botón con el
        // foco: el panel vuelve a él.
        self.focus_moved = true;
        self.invalidate();
    }

    /// Mis skins (D180) y el énfasis de Windows, de la app.
    pub fn set_skins(&mut self, skins: Vec<notchi_core::skin::SavedSkin>, windows_accent: Option<u32>) {
        self.skins = skins;
        self.windows_accent = windows_accent;
        self.invalidate();
    }

    /// La skin guardada de la que sale la de ahora: "Guardar" la sobrescribe.
    pub fn set_skin_from(&mut self, id: Option<u32>) {
        self.ctl.skin_from = id;
    }

    /// La skin guardada de la que sale la de ahora.
    pub fn skin_from(&self) -> Option<u32> {
        self.ctl.skin_from
    }

    /// El énfasis de Windows, cuando la app lo vuelve a leer.
    pub fn set_windows_accent(&mut self, accent: Option<u32>) {
        if accent != self.windows_accent {
            self.windows_accent = accent;
            self.invalidate();
        }
    }

    /// El diálogo de archivo que pidió el último pintado.
    pub fn take_request(&mut self) -> Option<FileRequest> {
        self.request.take()
    }

    /// Si la app guardó la lista de `take_rules`.
    pub fn rules_saved(&mut self, saved: bool) {
        self.ctl.rules.settled(saved);
    }

    /// La lista de reglas que cambió en el último pintado (D186).
    pub fn take_rules(&mut self) -> Option<crate::app::RulesEdit> {
        self.ctl.rules.out.take()
    }

    /// La ruta elegida en "Examinar…" del editor de reglas.
    pub fn set_rule_path(&mut self, step: u8, path: String) {
        self.ctl.rules.set_path(step as usize, path);
        self.invalidate();
    }

    /// Vacía el buscador y le quita el teclado.
    fn clear_search(&mut self) {
        self.query.clear();
        if self.input.focused == Some(search_id()) {
            self.input.focused = None;
            self.input.edit = None;
        }
    }

    fn dip(&self, lp: LPARAM) -> Point {
        let mut x = (lp.0 & 0xffff) as u16 as i16 as i32;
        let y = ((lp.0 >> 16) & 0xffff) as u16 as i16 as f32;
        if self.turned {
            let mut rc = RECT::default();
            let _ = unsafe { GetClientRect(self.hwnd, &mut rc) };
            x = client_x(x, rc.right, true);
        }
        let s = self.scale();
        Point::new(x as f32 / s, y / s)
    }

    fn hit_at(&self, p: Point) -> Option<Hit> {
        self.hits.iter().rev().find(|h| h.rect.contains(p)).copied()
    }

    /// Lo que atiende la propia ventana; `Some(true)` en `.1` = el usuario
    /// pidió cerrarla. La pintura la pide la app (`paint`), que tiene los
    /// ajustes.
    pub fn handle(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) -> (Option<LRESULT>, bool) {
        match msg {
            WM_MOUSEMOVE => {
                if !self.tracking {
                    self.tracking = true;
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: self.hwnd,
                        dwHoverTime: 0,
                    };
                    unsafe {
                        let _ = TrackMouseEvent(&mut tme);
                    }
                }
                let before = self.input.mouse.get().and_then(|p| self.hit_at(p)).map(|h| h.id);
                let p = self.dip(lp);
                self.input.mouse.set(Some(p));
                // O9: solo si cambia el control bajo el puntero o se arrastra.
                if move_needs_paint(before, self.hit_at(p).map(|h| h.id), self.input.down) {
                    self.invalidate();
                }
                (Some(LRESULT(0)), false)
            }
            WM_MOUSELEAVE => {
                self.tracking = false;
                if !self.input.down {
                    self.input.mouse.set(None);
                }
                self.invalidate();
                (Some(LRESULT(0)), false)
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                // Con el ratón, el anillo del teclado sobra.
                self.ctl.clear_focus();
                self.keyboard = false;
                let p = self.dip(lp);
                // Un clic fuera del campo enfocado lo suelta.
                if self.input.focused.is_some() && self.hit_at(p).map(|h| h.id) != self.input.focused {
                    self.input.focused = None;
                    self.input.edit = None;
                }
                self.input.mouse.set(Some(p));
                self.input.down = true;
                self.input.just_pressed = true;
                self.input.press_pos = Some(p);
                self.input.pressed_id = self.hit_at(p).map(|h| h.id);
                unsafe {
                    SetCapture(self.hwnd);
                }
                self.invalidate();
                (Some(LRESULT(0)), false)
            }
            WM_LBUTTONUP => {
                let p = self.dip(lp);
                self.input.mouse.set(Some(p));
                if let Some(id) = self.input.pressed_id.take() {
                    if self.hit_at(p).map(|h| h.id) == Some(id) {
                        self.input.clicked = Some((id, MouseButton::Left));
                    }
                    self.input.released = Some((id, p));
                }
                self.input.down = false;
                unsafe {
                    let _ = ReleaseCapture();
                }
                self.invalidate();
                (Some(LRESULT(0)), false)
            }
            WM_MOUSEWHEEL => {
                let delta = ((wp.0 >> 16) & 0xffff) as u16 as i16 as f32 / 120.0;
                self.input.wheel += delta;
                self.invalidate();
                (Some(LRESULT(0)), false)
            }
            WM_SETCURSOR => {
                let hand = self
                    .input
                    .mouse
                    .get()
                    .and_then(|p| self.hit_at(p))
                    .is_some_and(|h| h.cursor == CursorKind::Hand);
                if (lp.0 & 0xffff) as u32 == HTCLIENT {
                    unsafe {
                        if let Ok(c) = LoadCursorW(None, if hand { IDC_HAND } else { IDC_ARROW }) {
                            SetCursor(c);
                        }
                    }
                    return (Some(LRESULT(1)), false);
                }
                (None, false)
            }
            // Una tecla que se queda pulsada no pasa las guías de largo, ni
            // cierra las novedades y sigue en la bienvenida (D490, D524).
            WM_KEYDOWN if lp.0 & KEY_REPEATED != 0 && self.once_per_press(wp.0 as u16) => (Some(LRESULT(0)), false),
            WM_KEYDOWN => self.key(wp.0 as u16),
            // Un campo de texto enfocado (los nombres del Pomodoro, D126).
            WM_CHAR if self.input.edit.is_some() => {
                if let Some(c) = char::from_u32(wp.0 as u32).filter(|c| !c.is_control()) {
                    self.input.keys.push(crate::ui::KeyInput::Char(c));
                    self.invalidate();
                }
                (Some(LRESULT(0)), false)
            }
            // Sin campo de texto, una letra con una lista abierta o con el
            // foco del teclado salta a la opción que empieza por ella.
            WM_CHAR if self.ctl.menu_open() || self.ctl.has_focus() => {
                if let Some(c) = char::from_u32(wp.0 as u32).filter(|c| c.is_alphanumeric()) {
                    self.ctl.typed = Some(c);
                    self.invalidate();
                }
                (Some(LRESULT(0)), false)
            }
            WM_CLOSE => (Some(LRESULT(0)), true),
            WM_TIMER if wp.0 == TIMER_ANIM || wp.0 == TIMER_ARM => {
                unsafe {
                    let _ = KillTimer(self.hwnd, wp.0);
                }
                self.invalidate();
                (Some(LRESULT(0)), false)
            }
            WM_SIZE => {
                // Minimizada no hay nada que pintar; al volver llega otro.
                if wp.0 as u32 != SIZE_MINIMIZED {
                    self.invalidate();
                }
                (None, false)
            }
            WM_GETMINMAXINFO => {
                // SAFETY: con WM_GETMINMAXINFO, lParam apunta a un MINMAXINFO válido.
                if let Some(mmi) = unsafe { (lp.0 as *mut MINMAXINFO).as_mut() } {
                    let s = self.scale();
                    // Con el texto grande, nunca más que la pantalla.
                    mmi.ptMinTrackSize = POINT {
                        x: ((MIN.0 * s) as i32).min(mmi.ptMaxSize.x),
                        y: ((MIN.1 * s) as i32).min(mmi.ptMaxSize.y),
                    };
                }
                (Some(LRESULT(0)), false)
            }
            WM_DPICHANGED => {
                let dpi = (wp.0 & 0xffff) as f32;
                self.gfx.set_dpi(dpi * self.zoom);
                // SAFETY: con WM_DPICHANGED, lParam apunta al rectángulo sugerido.
                if let Some(r) = unsafe { (lp.0 as *const RECT).as_ref() } {
                    unsafe {
                        let _ = SetWindowPos(
                            self.hwnd,
                            None,
                            r.left,
                            r.top,
                            r.right - r.left,
                            r.bottom - r.top,
                            SWP_NOZORDER | SWP_NOACTIVATE,
                        );
                    }
                }
                self.invalidate();
                (Some(LRESULT(0)), false)
            }
            // Otra ventana se llevó el ratón con el botón abajo: sin esto, un
            // deslizador o un contador seguirían "pulsados" para siempre.
            WM_CAPTURECHANGED | WM_CANCELMODE => {
                if msg == WM_CANCELMODE || HWND(lp.0 as _) != self.hwnd {
                    cancel_press(&mut self.input);
                    self.invalidate();
                }
                (None, false)
            }
            WM_DISPLAYCHANGE => {
                self.displays = displays().on;
                self.invalidate();
                (None, false)
            }
            WM_SETTINGCHANGE => {
                self.look_side();
                (None, false)
            }
            _ => (None, false),
        }
    }

    /// Lo que hace `vk` en las novedades y en la bienvenida sin ningún control
    /// con el foco, ni una lista abierta, ni un campo de texto: Enter y la
    /// flecha hacia delante, lo del botón principal (la flecha no cierra); la
    /// de atrás, Atrás.
    fn guide_key(&self, vk: u16) -> Option<GuideAct> {
        use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_LEFT, VK_RETURN, VK_RIGHT};
        if self.ctl.has_focus() || self.ctl.menu_open() || self.input.edit.is_some() {
            return None;
        }
        let last = match &self.guide {
            Some(Guide::News(tour)) => tour.is_last(),
            Some(Guide::Welcome(step)) => step.is_last(),
            _ => return None,
        };
        let k = VIRTUAL_KEY(vk);
        match k {
            VK_RETURN if last => Some(GuideAct::Close),
            VK_RETURN => Some(GuideAct::Next),
            VK_LEFT | VK_RIGHT if forward(k == VK_RIGHT, notchi_core::i18n::lang().rtl()) => Some(GuideAct::Next),
            VK_LEFT | VK_RIGHT => Some(GuideAct::Back),
            _ => None,
        }
    }

    /// Si `vk`, que sigue pulsada, ya hizo lo suyo: las teclas de las guías y,
    /// en cualquiera, Escape, que cerraría también la bienvenida que
    /// sale detrás de ellas, y esa no vuelve (D320).
    fn once_per_press(&self, vk: u16) -> bool {
        const ESCAPE: u16 = 0x1B;
        vk == ESCAPE && self.guiding() || self.guide_key(vk).is_some()
    }

    /// Una tecla (D107): Tab y Mayús+Tab mueven el foco; Espacio o Enter
    /// activan; izquierda y derecha mueven el control; arriba y abajo, sin
    /// control con el foco, cambian de sección. Escape cierra la lista
    /// desplegada y, si no hay, la ventana. En las novedades y en la
    /// bienvenida, además, Enter y las flechas pasan de pantalla (`guide_key`).
    fn key(&mut self, vk: u16) -> (Option<LRESULT>, bool) {
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        let done = (Some(LRESULT(0)), false);
        let k = VIRTUAL_KEY(vk);
        // Con un campo de texto enfocado, las teclas son suyas; Escape, Enter
        // y Tab lo sueltan (D126).
        if self.input.edit.is_some() {
            if matches!(k, VK_ESCAPE | VK_RETURN | VK_TAB) {
                // Enter en el buscador lleva al primer resultado.
                if k == VK_RETURN && self.input.focused == Some(search_id()) {
                    self.search_enter = true;
                }
                self.input.focused = None;
                self.input.edit = None;
                self.invalidate();
                if k != VK_TAB {
                    return done;
                }
            } else {
                let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
                let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                let key = if ctrl && k == VIRTUAL_KEY(0x56) {
                    crate::services::clipboard::read_text(self.hwnd).map(crate::ui::KeyInput::Paste)
                } else {
                    crate::ui::map_key(k, ctrl, shift)
                };
                if let Some(key) = key {
                    self.input.keys.push(key);
                }
                self.invalidate();
                return done;
            }
        }
        if k == VK_ESCAPE {
            if self.ctl.menu_open() {
                self.ctl.close_menu();
                self.invalidate();
                return done;
            }
            // Con algo buscado, Escape lo borra antes de cerrar.
            if !self.query.is_empty() {
                self.clear_search();
                self.scroll = 0.0;
                self.invalidate();
                return done;
            }
            return (Some(LRESULT(0)), true);
        }
        // Ctrl+F: al buscador (solo con la ventana delante: es su tecla, no
        // un atajo global).
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
        if ctrl && k == VIRTUAL_KEY(0x46) && self.guide.is_none() {
            self.ctl.close_menu();
            self.ctl.clear_focus();
            self.input.focus_field(search_id(), &self.query, SEARCH_MAX);
            self.invalidate();
            return done;
        }
        if let Some(act) = self.guide_key(vk) {
            self.ctl.guide = Some(act);
            self.invalidate();
            return done;
        }
        match k {
            VK_TAB => {
                let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                self.ctl.move_focus(shift);
                self.focus_moved = true;
            }
            VK_SPACE | VK_RETURN => self.ctl.key = Some(CtlKey::Activate),
            VK_LEFT | VK_RIGHT => {
                let next = forward(k == VK_RIGHT, notchi_core::i18n::lang().rtl());
                self.ctl.key = Some(if next { CtlKey::Next } else { CtlKey::Prev });
            }
            VK_UP | VK_DOWN if !self.ctl.has_focus() && self.guide.is_none() => {
                let list = Section::visible();
                let i = list.iter().position(|s| *s == self.section).unwrap_or(0);
                let n = list.len();
                let j = if k == VK_UP { (i + n - 1) % n } else { (i + 1) % n };
                self.clear_search();
                self.section = list[j];
                self.scroll = 0.0;
                self.content_h = 0.0;
                self.sidebar_follow = true;
                self.ctl.close_menu();
                self.ctl.clear_focus();
            }
            _ => return (None, false),
        }
        self.keyboard = true;
        self.invalidate();
        done
    }

    /// Los ajustes provisionales del último pintado: un deslizador del
    /// cristal arrastrándose (D133). None al soltarlo.
    pub fn take_preview(&mut self) -> Option<Settings> {
        self.preview.take()
    }

    /// Pinta la ventana (en `WM_PAINT`) con los ajustes de ahora; devuelve
    /// los ajustes nuevos si el usuario cambió algo.
    /// La lista de dispositivos de la sección Dispositivos; antes de `paint`.
    pub fn set_devices(&mut self, devices: Vec<notchi_core::devices::Device>) {
        self.devices = devices;
    }

    /// Las listas de tareas, la batería y el cristal (D181); antes de `paint`.
    pub fn set_live(&mut self, live: Live) {
        self.live = live;
    }

    pub fn paint(&mut self, settings: &Settings, now: f64) -> Option<Settings> {
        self.face_language();
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        let (pw, ph) = (rc.right - rc.left, rc.bottom - rc.top);
        if !has_room(pw, ph) {
            // Hay que decirle a Windows que ya está, o lo pediría sin parar.
            unsafe {
                let _ = ValidateRect(self.hwnd, None);
            }
            return None;
        }
        let mut out = None;
        let mut anim = false;
        let mut preview = false;
        let mut again = false;
        if self.gfx.set_surface(pw, ph).is_ok() {
            let s = self.scale();
            let size = (pw as f32 / s, ph as f32 / s);
            let full = RECT {
                left: 0,
                top: 0,
                right: pw,
                bottom: ph,
            };
            let c = self.followed.unwrap_or_else(|| colors(self.dark));
            self.hits.clear();
            if let Ok(mut canvas) = self.gfx.begin(full) {
                let mut ui = Ui::new(&mut canvas, &mut self.input, &mut self.hits, now);
                let turned = ui.facing(Area::Settings, Rect::new(0.0, 0.0, size.0, size.1));
                self.ctl.begin(c, now, size);
                // Con una lista abierta, la rueda es suya (se pinta al final).
                if self.ctl.menu_open() {
                    self.ctl.menu_wheel = std::mem::take(&mut ui.input.wheel);
                }
                self.ctl.guiding = self.guide.is_some();
                // La bienvenida (D182): sin columna ni buscador, y con sus
                // botones quietos abajo.
                if self.guide.is_some() {
                    ui.c.fill_rect(Rect::new(0.0, 0.0, size.0, size.1), c.window);
                } else {
                    let bar = Sidebar::new();
                    let side_wheel = ui.wheel_in(Rect::new(0.0, 0.0, SIDEBAR_W, size.1));
                    self.sidebar_scroll = clamp_scroll(self.sidebar_scroll - side_wheel * WHEEL_STEP, bar.content_h(), size.1);
                    if std::mem::take(&mut self.sidebar_follow) {
                        self.sidebar_scroll = bar.follow(self.section, self.sidebar_scroll, size.1);
                    }
                    let ring = self.keyboard && !self.ctl.has_focus();
                    let searching = !self.query.trim().is_empty();
                    let before_query = self.query.clone();
                    let picked = draw_window(
                        &mut ui,
                        c,
                        size,
                        &bar,
                        self.sidebar_scroll,
                        ring,
                        self.section,
                        searching,
                        &mut self.query,
                    );
                    if self.query != before_query {
                        self.scroll = 0.0;
                        self.content_h = 0.0;
                        self.ctl.close_menu();
                    }
                    // Pulsar una sección vacía el buscador.
                    if let Some(section) = picked {
                        if section != self.section || searching {
                            self.section = section;
                            self.scroll = 0.0;
                            self.content_h = 0.0;
                            self.ctl.close_menu();
                        }
                        self.query.clear();
                        if ui.input.focused == Some(search_id()) {
                            ui.input.focused = None;
                            ui.input.edit = None;
                        }
                    }
                }
                let section = self.section;
                let panel = if self.guide.is_some() {
                    guide_panel(size)
                } else {
                    Rect::new(SIDEBAR_W, 0.0, size.0 - SIDEBAR_W, size.1)
                };
                let view_h = panel.h;
                // Acotada antes de dibujar: si no, una sección que cabe entera
                // (o el final de una que no) se veía saltar un frame y volver.
                let wheel = ui.wheel_in(panel);
                if wheel != 0.0 {
                    self.scroll = clamp_scroll(self.scroll - wheel * WHEEL_STEP, self.content_h, view_h);
                }
                ui.c.clip(panel);
                let env = sections::Env {
                    displays: &self.displays,
                    devices: &self.devices,
                    skins: &self.skins,
                    windows_accent: self.windows_accent,
                    live: &self.live,
                };
                let (mut new, content_h) = if let Some(g) = &self.guide {
                    sections::draw_guide(&mut ui, &mut self.ctl, panel, self.scroll, g, settings, &env)
                } else if self.query.trim().is_empty() {
                    sections::draw(&mut ui, &mut self.ctl, panel, self.scroll, section, settings, &env)
                } else {
                    let enter = std::mem::take(&mut self.search_enter);
                    let h = sections::draw_results(&mut ui, &mut self.ctl, panel, self.scroll, &self.query, settings, &env, enter);
                    (None, h)
                };
                self.search_enter = false;
                // Lo quieto (el aviso y los botones de la bienvenida) tapa el
                // anillo de lo que se desplaza, y no se va hasta ello.
                self.ctl.draw_ring(&mut ui);
                let focus_rect = self.ctl.focus_rect;
                // Lo que se acaba de pulsar: el control con el foco o lo que
                // hay bajo el puntero (su sitio, si el botón ya no está).
                let pressed = focus_rect.map(|f| (f.y, f.bottom())).or_else(|| {
                    let p = ui.input.mouse.get().filter(|p| panel.contains(*p))?;
                    let at = ui.on_window(p);
                    let hit = ui.hits.iter().rev().find(|h| h.rect.contains(at));
                    Some(hit.map_or((p.y, p.y), |h| (h.rect.y, h.rect.bottom())))
                });
                // "Deshacer", quieto sobre el pie del panel.
                let now_settings = new.clone().unwrap_or_else(|| settings.clone());
                if let Some(undone) = sections::draw_notice(&mut ui, &mut self.ctl, panel, &now_settings) {
                    new = Some(undone);
                }
                ui.c.unclip();
                if let Some(g) = &self.guide {
                    let foot = Rect::new(0.0, view_h, size.0, sections::FOOTER_H);
                    sections::draw_footer(&mut ui, &mut self.ctl, foot, g);
                }
                self.ctl.finish(&mut ui);
                // Con el aviso a la vista, el panel útil acaba encima de él; si
                // acaba de salir y tapa el botón pulsado, el panel sube hasta
                // que se vea.
                let notice_h = if self.ctl.notice.is_some() {
                    sections::NOTICE_H + sections::NOTICE_GAP
                } else {
                    0.0
                };
                let useful_h = view_h - notice_h;
                let seen = std::mem::replace(&mut self.notice_seen, notice_h > 0.0);
                let lift = if seen || notice_h == 0.0 {
                    0.0
                } else {
                    notice_lift(pressed, useful_h)
                };
                // Un enlace pulsado: a su sección, y en el siguiente pintado
                // el panel baja hasta su fila.
                let went = self.ctl.goto.take();
                if let Some((to, row)) = went {
                    // Desde un resultado: el buscador se vacía (y el filtro
                    // de Todos los ajustes, que podría esconder la fila).
                    self.query.clear();
                    self.ctl.all_filter.clear();
                    if ui.input.focused == Some(search_id()) {
                        ui.input.focused = None;
                        ui.input.edit = None;
                    }
                    self.guide = None;
                    self.section = to;
                    self.scroll = 0.0;
                    self.content_h = 0.0;
                    self.ctl.close_menu();
                    self.ctl.clear_focus();
                    self.ctl.reveal = row;
                    self.sidebar_follow = true;
                    again = true;
                } else if let Some(f) = self.ctl.reveal_rect.take() {
                    self.scroll += reveal_scroll(f.y, f.bottom(), useful_h);
                }
                if went.is_none() {
                    self.ctl.reveal = None;
                }
                // Un deslizador del cristal que se arrastra: la app lo enseña ya (D133).
                self.preview = self.ctl.preview.take();
                // Si el foco del teclado cayó fuera de la vista, el panel baja o sube hasta él.
                let before = self.scroll;
                if std::mem::take(&mut self.focus_moved) {
                    if let Some(f) = focus_rect {
                        self.scroll += scroll_into_view(f.y - lift, f.bottom() - lift, useful_h);
                    }
                }
                self.scroll += lift;
                self.content_h = content_h;
                let clamped = clamp_scroll(self.scroll, content_h, view_h);
                again = again || clamped != before || ui.repaint_requested();
                self.scroll = clamped;
                anim = ui.anim_requested();
                preview = ui.live_fps().is_some();
                ui.unturn(turned);
                self.request = self.ctl.request.take().or(self.request.take());
                if let Some(act) = self.ctl.guide.take() {
                    let mut s = new.unwrap_or_else(|| settings.clone());
                    self.guide_act(act, &mut s);
                    new = (s != *settings).then_some(s);
                    again = true;
                }
                out = new;
                let _ = self.gfx.end();
            }
        }
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(self.hwnd, &mut ps);
            self.gfx.blit_to(hdc, ps.rcPaint, self.turned);
            let _ = EndPaint(self.hwnd, &ps);
        }
        // Lo que copió o cortó un campo de texto, al portapapeles.
        if let Some(t) = self.input.copy_out.take() {
            crate::services::clipboard::set_text(self.hwnd, &t);
        }
        self.input.end_frame();
        if again {
            self.invalidate();
        }
        if anim || preview {
            unsafe {
                SetTimer(self.hwnd, TIMER_ANIM, if anim { 16 } else { 67 }, None);
            }
        }
        // El botón armado se desarma solo: un pintado más pasados 3 s.
        if std::mem::take(&mut self.ctl.wake) {
            unsafe {
                SetTimer(self.hwnd, TIMER_ARM, (controls::ARM_S * 1000.0) as u32 + 50, None);
            }
        }
        out
    }
}

/// Si en `w`×`h` píxeles hay dónde pintar. Minimizada, la ventana mide 0×0 y
/// aún le llegan `WM_PAINT` (un temporizador, algo que cambió en la app): los
/// controles saldrían con anchos negativos, y lo desplazado y lo que se iba a
/// enseñar se acotaría a una vista sin alto (D521).
fn has_room(w: i32, h: i32) -> bool {
    w > 0 && h > 0
}

/// Otra ventana se llevó el ratón con el botón abajo (Alt+Tab, Win, UAC):
/// no llegará el `WM_LBUTTONUP`, así que se suelta aquí.
/// Un movimiento del ratón repinta solo si cambia el control bajo el
/// puntero (su resalte) o hay un botón pulsado (arrastre del deslizador, de
/// la barra). Pintar la ventana entera por software cuesta milisegundos, y
/// un ratón manda cientos de movimientos por segundo (O9).
fn move_needs_paint(before: Option<crate::ui::WidgetId>, after: Option<crate::ui::WidgetId>, down: bool) -> bool {
    down || before != after
}

fn cancel_press(input: &mut Input) {
    input.down = false;
    input.pressed_id = None;
    input.press_pos = None;
}

impl Drop for SettingsWindow {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// Dónde van los pasos de la bienvenida: centrados, sobre sus botones.
fn guide_panel(size: (f32, f32)) -> Rect {
    let w = (size.0 - 40.0).min(GUIDE_W);
    Rect::new((size.0 - w) / 2.0, 0.0, w, size.1 - sections::FOOTER_H)
}

/// El fondo y la columna izquierda: el título y el buscador quietos y debajo
/// la lista de secciones por grupos, desplazada `scroll` y recortada bajo el
/// buscador. `ring`: el anillo del teclado en la elegida; `searching`: el
/// panel enseña resultados y ninguna sección va resaltada. Devuelve la
/// sección pulsada.
#[allow(clippy::too_many_arguments)]
fn draw_window(
    ui: &mut Ui,
    c: &SettingsColors,
    size: (f32, f32),
    bar: &Sidebar,
    scroll: f32,
    ring: bool,
    current: Section,
    searching: bool,
    query: &mut String,
) -> Option<Section> {
    // Como la Configuración de Rusty Files (D145): un solo fondo, el título
    // arriba y la lista con iconos monocromos; la elegida, resaltada y con
    // la raya de énfasis a la izquierda.
    ui.c.fill_rect(Rect::new(0.0, 0.0, size.0, size.1), c.window);
    let title = TextStyle::new(20.0).weight(Weight::Semibold).color(c.text);
    ui.c.text(&TITLE, Rect::new(22.0, 16.0, SIDEBAR_W - 34.0, 32.0), &title);
    search_field(ui, c, query);
    let mut picked = None;
    let list = Rect::new(0.0, LIST_TOP, SIDEBAR_W, (size.1 - LIST_TOP).max(0.0));
    ui.c.clip(list);
    let label_st = TextStyle::new(12.0).weight(Weight::Semibold).color(c.text2);
    for (g, r) in bar.groups.iter().zip(&bar.layout.labels) {
        let r = r.offset(0.0, -scroll);
        ui.c.text(g.title(), Rect::new(r.x + 14.0, r.y + 8.0, r.w - 20.0, 18.0), &label_st);
    }
    for (i, (s, r)) in bar.sections.iter().zip(&bar.layout.items).enumerate() {
        let r = r.offset(0.0, -scroll);
        // Solo responde lo que se ve: no lo tapado por el título.
        let top = r.y.max(list.y);
        let bottom = r.bottom().min(list.bottom());
        let hovered = if bottom - top > 1.0 {
            let resp = ui.interact(wid_n("set.sec", i as u64), Rect::new(r.x, top, r.w, bottom - top), CursorKind::Hand);
            if resp.clicked {
                picked = Some(*s);
            }
            resp.hovered
        } else {
            false
        };
        let selected = *s == current && !searching;
        if selected {
            ui.c.fill_rrect(r, 4.0, c.hover);
            ui.c.fill_rrect(r, 4.0, c.hover);
            ui.c.fill_rrect(Rect::new(r.x, r.center().y - 8.0, 3.0, 16.0), 1.5, c.selected);
            if ring {
                ui.c.stroke_rrect(r.inset(-3.0, -3.0), 7.0, c.text, 2.0);
            }
        } else if hovered {
            ui.c.fill_rrect(r, 4.0, c.hover);
        }
        ui.c.icon(section_icon(*s), Rect::new(r.x + 14.0, r.center().y - 8.0, 16.0, 16.0), c.text);
        ui.c.text(
            s.title(),
            Rect::new(r.x + 44.0, r.y, r.w - 48.0, r.h),
            &TextStyle::new(14.0).color(c.text),
        );
    }
    ui.c.unclip();
    picked
}

/// El buscador bajo el título (D166), con la ✕ que lo vacía.
fn search_field(ui: &mut Ui, c: &SettingsColors, query: &mut String) {
    let r = Rect::new(14.0, SEARCH_Y, SIDEBAR_W - 28.0, SEARCH_H);
    let look = crate::ui::FieldLook {
        bg: c.hover,
        hover: c.hover,
        focus: c.card,
        border: c.selected,
        text: c.text,
        faint: c.text2,
        selection: c.selected.with_alpha(0.3),
        caret: c.text,
    };
    let placeholder = notchi_core::t!("Search settings");
    let field = if query.is_empty() {
        r
    } else {
        Rect::new(r.x, r.y, r.w - 30.0, r.h)
    };
    ui.text_field_with(search_id(), field, query, placeholder, SEARCH_MAX, &look);
    if !query.is_empty() {
        let x = Rect::new(r.right() - 26.0, r.center().y - 12.0, 24.0, 24.0);
        let resp = ui.interact(wid("set.search.clear"), x, CursorKind::Hand);
        if resp.hovered {
            ui.c.fill_rrect(x, 4.0, c.hover);
        }
        ui.c.icon(Icon::Close, x.inset(5.0, 5.0), c.text2);
        if resp.clicked {
            query.clear();
            ui.request_repaint();
        }
    }
}

#[cfg(test)]
pub use tests::hidden_window;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_move_repaints_only_when_what_is_under_the_pointer_changes() {
        // O9: antes cada WM_MOUSEMOVE repintaba la ventana entera.
        let (a, b) = (crate::ui::wid("a"), crate::ui::wid("b"));
        assert!(!move_needs_paint(Some(a), Some(a), false), "dentro del mismo control");
        assert!(!move_needs_paint(None, None, false), "por el fondo");
        assert!(move_needs_paint(Some(a), Some(b), false));
        assert!(move_needs_paint(None, Some(a), false));
        assert!(move_needs_paint(Some(a), None, false));
        assert!(move_needs_paint(Some(a), Some(a), true), "arrastrando (el deslizador)");
    }

    #[test]
    fn every_page_lays_out_in_a_window_without_room() {
        // Minimizada mide 0×0. Con la guarda de `paint` no se llega aquí, pero
        // ninguna página puede entrar en pánico por falta de sitio: el exe
        // acaba con él, notch incluido (D521).
        use crate::paint_bench::paint_window;
        assert!(!has_room(0, 0) && !has_room(0, 480) && !has_room(700, 0) && has_room(1, 1));
        let s = everything_on();
        let env = two_displays();
        for (w, h) in [(0, 0), (1, 1), (120, 0), (0, 600), (250, 40), (300, 600)] {
            let size = (w as f32, h as f32);
            let area = Rect::new(SIDEBAR_W, 0.0, size.0 - SIDEBAR_W, size.1);
            let begin = |ui: &mut Ui, ctl: &mut Ctl| {
                ctl.begin(colors(false), 0.0, size);
                ui.c.clip(area);
            };
            for section in Section::ALL {
                let mut ctl = Ctl::default();
                ctl.notice = Some(Notice {
                    text: "Un aviso".into(),
                    undo: Some((s.clone(), vec!["scale"])),
                });
                paint_window(w, h, |ui| {
                    let bar = Sidebar::new();
                    draw_window(ui, colors(false), size, &bar, 0.0, true, section, false, &mut String::new());
                    begin(ui, &mut ctl);
                    sections::draw(ui, &mut ctl, area, 0.0, section, &s, &env);
                    ctl.draw_ring(ui);
                    sections::draw_notice(ui, &mut ctl, area, &s);
                    ui.c.unclip();
                    ctl.finish(ui);
                });
                let query: String = section.title().chars().take(1).collect();
                paint_window(w, h, |ui| {
                    begin(ui, &mut ctl);
                    sections::draw_results(ui, &mut ctl, area, 0.0, &query, &s, &env, false);
                    ui.c.unclip();
                });
            }
            let steps = Step::ALL.into_iter().map(Guide::Welcome);
            let look = Guide::Look(Box::new(Settings::default()));
            for guide in steps.chain([look]).chain(screens_of(first_tour())) {
                paint_guide_in(size, &guide, &s, false);
            }
        }
    }

    #[test]
    fn a_minimized_window_is_left_as_it_was() {
        let client = |w: &SettingsWindow| {
            let mut r = RECT::default();
            // SAFETY: la ventana es de la prueba y `r`, de esta función.
            unsafe { GetClientRect(w.hwnd, &mut r) }.unwrap();
            (r.right, r.bottom)
        };
        let to = |w: &SettingsWindow, x: i32, y: i32| {
            // SAFETY: solo le cambia el tamaño, sin enseñarla.
            unsafe { SetWindowPos(w.hwnd, None, 0, 0, x, y, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOMOVE) }.unwrap();
        };
        let mut w = hidden_window();
        let s = Settings::default();
        for section in Section::visible() {
            w.show_section(section);
            to(&w, SIZE.0 as i32, SIZE.1 as i32);
            w.paint(&s, 0.0);
            w.scroll = clamp_scroll(60.0, w.content_h, client(&w).1 as f32 / w.scale());
            w.paint(&s, 0.1);
            let state = |w: &SettingsWindow| (w.scroll, w.content_h, w.sidebar_scroll, w.hits.len(), w.gfx.pixels().0);
            let was = state(&w);
            assert!(was.3 > 0, "{section:?}");
            // Lo que iba a enseñar espera a que se vea.
            w.focus_moved = true;
            // Sin alto dentro, como minimizada, y sin que salga en la barra de
            // tareas.
            to(&w, 0, 0);
            let (cw, ch) = client(&w);
            assert!(!has_room(cw, ch), "{cw}×{ch}");
            assert!(w.paint(&s, 0.2).is_none());
            assert_eq!(state(&w), was, "{section:?}");
            assert!(w.focus_moved, "{section:?}");
            to(&w, SIZE.0 as i32, SIZE.1 as i32);
            w.paint(&s, 0.3);
            assert!(!w.focus_moved);
            assert_eq!((w.scroll, w.hits.len()), (was.0, was.3), "{section:?}");
        }
    }

    #[test]
    fn losing_the_capture_lets_go() {
        let mut input = Input {
            down: true,
            pressed_id: Some(7),
            ..Input::default()
        };
        cancel_press(&mut input);
        assert!(!input.down);
        assert_eq!(input.pressed_id, None);
    }

    #[test]
    fn sections_in_english_have_their_own_titles() {
        let _en = notchi_core::i18n::scoped(notchi_core::i18n::Lang::EN);
        let t: Vec<&str> = Section::ALL.iter().map(|s| s.title()).collect();
        assert_eq!(
            t,
            [
                "General",
                "Language and region",
                "Notch",
                "Closed notch",
                "Display",
                "Appearance",
                "Pages",
                "Music & video",
                "Pomodoro",
                "Water and counters",
                "Tasks",
                "Shelf",
                "Clipboard",
                "Devices",
                "Desktops",
                "System resources",
                "Notifications and sounds",
                "Accessibility",
                "Rules and profiles",
                "Privacy and data",
                "Advanced",
                "About"
            ]
        );
        let g: Vec<&str> = Group::ALL.iter().map(|g| g.title()).collect();
        assert_eq!(g, ["Notchi", "Pages", "System"]);
    }

    #[test]
    fn the_sidebar_scrolls_to_the_chosen_section() {
        let bar = Sidebar::new();
        assert_eq!(bar.sections.len(), 22, "todas, con Escritorios y Recursos del sistema (0.3)");
        assert_eq!(bar.groups.len(), 3);
        let view = MIN.1;
        assert!(bar.content_h() > view, "con el alto mínimo no cabe: se desplaza");
        // La última, desde arriba: baja hasta verla entera.
        let last = *bar.sections.last().unwrap();
        let s = bar.follow(last, 0.0, view);
        let r = bar.layout.items[bar.sections.len() - 1];
        assert!(r.bottom() - s <= view - 8.0 + 1e-3 && s > 0.0);
        // La primera, desde abajo: vuelve a subir, bajo el título.
        let s2 = bar.follow(Section::General, s, view);
        assert!(bar.layout.items[0].y - s2 >= LIST_TOP);
        // Una que ya se ve no mueve nada.
        assert_eq!(bar.follow(Section::Notch, 0.0, view), 0.0);
    }

    #[test]
    fn sections_have_a_title_and_an_icon() {
        assert_eq!(Section::Display.title(), "Pantalla");
        assert_eq!(Section::Todo.title(), "Tareas");
        assert_eq!(Section::About.title(), "Acerca de");
        assert!(
            Section::ALL.iter().all(|s| s.title() != "Aplicaciones"),
            "sin el cajón de aplicaciones (D146)"
        );
        for (i, a) in Section::ALL.iter().enumerate() {
            assert!(!a.title().is_empty());
            for b in &Section::ALL[i + 1..] {
                assert_ne!(a.title(), b.title());
                assert_ne!(section_icon(*a), section_icon(*b), "{a:?} y {b:?}");
            }
        }
    }

    #[test]
    fn a_section_paints_without_a_window_and_records_its_texts() {
        // El banco de pintado sin pantalla (plan de internacionalización,
        // 4.5): la sección Agua entera, con sus textos y sus cajas.
        let settings = Settings::default();
        let mut ctl = Ctl::default();
        let size = (SIZE.0, SIZE.1);
        let area = Rect::new(SIDEBAR_W, 0.0, size.0 - SIDEBAR_W, size.1);
        let (drawn, _) = crate::paint_bench::paint(size.0 as i32, size.1 as i32, |ui| {
            ctl.begin(colors(false), 0.0, size);
            sections::draw(ui, &mut ctl, area, 0.0, Section::Water, &settings, &bare_env());
        });
        let title = drawn
            .iter()
            .find(|d| d.text == "Agua y contadores")
            .expect("el título de la sección");
        assert!(title.rect.x >= area.x, "{title:?}");
        for label in ["Objetivo diario", "Tamaño del trago", "Restablecer esta sección"] {
            assert!(drawn.iter().any(|d| d.text == label), "falta {label}: {drawn:?}");
        }
        assert!(
            drawn.iter().all(|d| d.rect.x >= area.x && d.rect.right() <= area.right() + 0.5),
            "{drawn:?}"
        );
    }

    fn bare_env() -> sections::Env<'static> {
        sections::Env {
            displays: &[],
            devices: &[],
            skins: &[],
            windows_accent: None,
            live: &BARE_LIVE,
        }
    }

    static BARE_LIVE: std::sync::LazyLock<Live> = std::sync::LazyLock::new(|| Live {
        // La gráfica, que no está: es la fila de recursos que más dice.
        resources_gone: notchi_core::resources::Kinds::of(&[notchi_core::resources::Kind::Gpu]),
        ..Live::default()
    });

    /// Un PC con dos pantallas iguales, una al lado de la otra.
    fn two_displays() -> sections::Env<'static> {
        static TWO: std::sync::LazyLock<Vec<Connected>> = std::sync::LazyLock::new(|| (0..2).map(display).collect());
        sections::Env {
            displays: &TWO,
            ..bare_env()
        }
    }

    fn display(i: i32) -> Connected {
        use notchi_core::displays::{PxRect, Screen};
        let rect = PxRect {
            left: 1920 * i,
            top: 0,
            right: 1920 * (i + 1),
            bottom: 1080,
        };
        Connected {
            id: format!("id{i}"),
            name: "AOC".into(),
            primary: i == 0,
            screen: Screen { rect, work: rect, dpi: 96 },
        }
    }

    /// Configuración > Pantalla con estas pantallas y, si acaso, un clic: sus
    /// textos y los ajustes cambiados.
    fn display_section(s: &Settings, env: &sections::Env, click: Option<WidgetId>) -> (Vec<String>, Option<Settings>) {
        let mut ctl = Ctl::default();
        let input = Input {
            clicked: click.map(|id| (id, MouseButton::Left)),
            ..Input::default()
        };
        let mut new = None;
        let (drawn, _) = crate::paint_bench::paint_with(640, 900, input, |ui| {
            ctl.begin(colors(false), 0.0, (640.0, 900.0));
            let area = Rect::new(0.0, 0.0, 640.0, 900.0);
            new = sections::draw(ui, &mut ctl, area, 0.0, Section::Display, s, env).0;
        });
        (drawn.into_iter().map(|d| d.text).collect(), new)
    }

    #[test]
    fn several_displays_are_offered_only_with_more_than_one() {
        // D355: con una sola pantalla la sección es la de siempre, también si
        // la opción quedó encendida.
        let _es = notchi_core::i18n::scoped(notchi_core::i18n::Lang::ES);
        let one = [display(0)];
        let alone = sections::Env {
            displays: &one,
            ..bare_env()
        };
        let mut s = Settings::default();
        let has = |texts: &[String], t: &str| texts.iter().any(|x| x == t);
        let (texts, _) = display_section(&s, &alone, None);
        assert!(has(&texts, "Seguir a la pantalla principal"));
        for t in ["Experimental", "Notch en varias pantallas", "Dónde salen los avisos"] {
            assert!(!has(&texts, t), "{t}");
        }
        // Con dos: el rótulo, la fila apagada y lo que significa.
        let (texts, new) = display_section(&s, &two_displays(), None);
        assert!(has(&texts, "Experimental") && has(&texts, "Notch en varias pantallas"));
        assert!(texts.iter().any(|t| t.contains("algo puede fallar")), "{texts:?}");
        assert!(!has(&texts, "Dónde salen los avisos"), "hay un solo notch");
        assert!(new.is_none(), "pintarla no cambia nada");
        // Encendida, y con una sola pantalla otra vez.
        s.displays.set_several(true, two_displays().displays);
        assert!(has(&display_section(&s, &two_displays(), None).0, "Dónde salen los avisos"));
        assert!(!has(&display_section(&s, &alone, None).0, "Experimental"));
    }

    #[test]
    fn several_displays_are_marked_on_the_drawing() {
        let env = two_displays();
        let press = |s: &Settings, id: WidgetId| display_section(s, &env, Some(id)).1;
        let (switch, second) = (wid("set.monitor.several"), crate::ui::wid_n("set.monitor", 1));
        let off = Settings::default();
        let on = press(&off, switch).expect("encendida");
        assert!(on.displays.several());
        assert_eq!(press(&on, switch).unwrap(), off, "apagarla deja lo que había");
        // Con la opción, un clic en una marcada la quita; sin ella, la lleva.
        let first = press(&on, second).unwrap();
        assert_eq!(first.displays.chosen, [env.displays[0].to_ref()]);
        assert!(!first.displays.several());
        let moved = press(&off, second).unwrap();
        assert_eq!(moved.displays.chosen, [env.displays[1].to_ref()]);
        // "Seguir a la principal" conserva la lista de varias (A153).
        let mut list = off.clone();
        list.displays.chosen = env.displays.iter().map(Connected::to_ref).collect();
        let back = press(&list, wid("set.monitor.main")).unwrap();
        assert_eq!(back.displays.chosen, list.displays.chosen);
        assert!(back.displays.several());
    }

    /// Siguiendo a Rusty Files (D384, D400), con una letra ancha, el texto al
    /// 125 % y la ventana en su mínimo, el rótulo, las dos filas y la nota de
    /// varias pantallas salen enteros en todos los idiomas y con sus colores.
    #[test]
    fn several_displays_take_the_look_of_rusty_files_uncut() {
        use notchi_core::{t, tf};
        let look = kept(SettingsColors {
            text: notchi_core::geom::Color::hex(0x112233),
            text2: notchi_core::geom::Color::hex(0x445566),
            ..*colors(false)
        });
        crate::gpu::TEST_FONT.set(Some("Verdana"));
        let mut bad = Vec::new();
        for lang in crate::paint_bench::langs() {
            let _l = notchi_core::i18n::scoped(lang);
            let head = notchi_core::settings_schema::EXPERIMENTAL.get();
            let note = t!(
                "Still being tested: each extra notch uses a bit more of your PC, and in rare cases something may fail. The next version will improve it."
            );
            for (width, zoom, fixed) in [
                (SIZE.0, 1.0, false),
                (SIZE.0, 1.25, true),
                (MIN.0, 1.25, false),
                (MIN.0, 1.25, true),
            ] {
                let env = two_displays();
                let mut s = Settings::default();
                s.displays.set_several(true, env.displays);
                s.displays.set_alerts(if fixed { 3 } else { 0 }, env.displays);
                let alerts = if fixed {
                    tf!("Display {n}", n = 2)
                } else {
                    t!("The one with the cursor").to_string()
                };
                let size = (width - 16.0, 900.0);
                let area = Rect::new(SIDEBAR_W, 0.0, size.0 - SIDEBAR_W, size.1);
                let px = |v: f32| (v * zoom) as i32;
                let (drawn, _) = crate::paint_bench::paint_at(96.0 * zoom, px(size.0), px(size.1), Input::default(), |ui| {
                    paint_display(ui, look, size, area, &s, &env);
                });
                let ours = [
                    head,
                    t!("Notch on several displays"),
                    t!("On all of them, or only on the ones you mark above"),
                    t!("Where notifications show"),
                    &alerts,
                    note,
                ];
                let what = format!("{} {width} al {zoom}", lang.tag());
                for text in ours {
                    let found: Vec<_> = drawn.iter().filter(|d| d.text == text).cloned().collect();
                    if found.is_empty() {
                        bad.push(format!("{what} no sale: {text}"));
                    }
                    bad.extend(crate::paint_bench::problems(&what, &found, Some(area)));
                }
                let color = |t: &str| drawn.iter().find(|d| d.text == t).map(|d| d.style.color);
                assert_eq!((color(head), color(note)), (Some(look.text), Some(look.text2)));
            }
        }
        crate::gpu::TEST_FONT.set(None);
        crate::paint_bench::report(bad.into_iter());
    }

    fn paint_display(ui: &mut Ui, c: &'static SettingsColors, size: (f32, f32), area: Rect, s: &Settings, env: &sections::Env) {
        let mut ctl = Ctl::default();
        ctl.begin(c, 0.0, size);
        sections::draw(ui, &mut ctl, area, 0.0, Section::Display, s, env);
    }

    /// "Mostrar en" de Escritorios (D362) va con el interruptor de varias
    /// pantallas (D355): sale al encenderlo, se va al apagarlo y no olvida lo
    /// elegido. En la sección y en el buscador.
    #[test]
    fn the_desktops_ask_where_only_with_the_notch_on_several_displays() {
        let _es = notchi_core::i18n::scoped(notchi_core::i18n::Lang::ES);
        let env = two_displays();
        let ask = notchi_core::t!("Show on");
        let shows = |s: &Settings, env: &sections::Env| {
            let area = Rect::new(0.0, 0.0, 640.0, 900.0);
            [false, true].map(|searching| {
                let mut ctl = Ctl::default();
                let (drawn, _) = crate::paint_bench::paint(640, 900, |ui| {
                    ctl.begin(colors(false), 0.0, (640.0, 900.0));
                    if searching {
                        sections::draw_results(ui, &mut ctl, area, 0.0, ask, s, env, false);
                    } else {
                        sections::draw(ui, &mut ctl, area, 0.0, Section::Desktops, s, env);
                    }
                });
                drawn.iter().any(|d| d.text == ask)
            })
        };
        let press = |s: &Settings| display_section(s, &env, Some(wid("set.monitor.several"))).1.unwrap();
        let mut off = Settings::default();
        off.desktops.show = notchi_core::displays::Show::Chosen;
        assert_eq!(shows(&off, &env), [false; 2], "dos pantallas y un notch");
        let on = press(&off);
        assert_eq!(shows(&on, &env), [true; 2]);
        assert_eq!(shows(&on, &bare_env()), [false; 2], "la otra, desconectada");
        // Quitar la segunda en el dibujo es apagarlo.
        let one = display_section(&on, &env, Some(crate::ui::wid_n("set.monitor", 1))).1.unwrap();
        assert_eq!(shows(&one, &env), [false; 2]);
        let back = press(&on);
        assert_eq!((shows(&back, &env), &back.desktops), ([false; 2], &off.desktops));
    }

    #[test]
    fn the_search_finds_only_the_rows_there_are() {
        let _es = notchi_core::i18n::scoped(notchi_core::i18n::Lang::ES);
        let found = |env: &sections::Env| {
            let mut ctl = Ctl::default();
            let (drawn, _) = crate::paint_bench::paint(640, 900, |ui| {
                ctl.begin(colors(false), 0.0, (640.0, 900.0));
                let area = Rect::new(0.0, 0.0, 640.0, 900.0);
                sections::draw_results(ui, &mut ctl, area, 0.0, "experimental", &Settings::default(), env, false);
            });
            drawn.iter().any(|d| d.text == "Notch en varias pantallas")
        };
        assert!(found(&two_displays()) && !found(&bare_env()));
    }

    #[test]
    fn a_resource_that_does_not_come_out_says_why() {
        use notchi_core::closed_layout::Piece;
        use notchi_core::resources::{Kind, Kinds};
        let said = |on_battery: bool, change: &dyn Fn(&mut Settings)| {
            let live = Live {
                on_battery,
                resources_gone: Kinds::of(&[Kind::Disk]),
                ..Live::default()
            };
            let mut s = Settings::default();
            s.closed.left = Piece::Resource(Kind::Disk);
            s.closed.right = Piece::Resource(Kind::Cpu);
            change(&mut s);
            let mut ctl = Ctl::default();
            let (drawn, _) = crate::paint_bench::paint(640, 900, |ui| {
                ctl.begin(colors(false), 0.0, (640.0, 900.0));
                let env = sections::Env { live: &live, ..bare_env() };
                sections::draw(ui, &mut ctl, Rect::new(0.0, 0.0, 640.0, 900.0), 0.0, Section::ClosedNotch, &s, &env);
            });
            let count = |t: &str| drawn.iter().filter(|d| d.text == t).count();
            [
                count(notchi_core::t!("This PC doesn't have it")),
                count(notchi_core::t!("Hidden on battery power")),
            ]
        };
        assert_eq!(said(false, &|_| ()), [1, 0]);
        assert_eq!(said(true, &|_| ()), [1, 1]);
        assert_eq!(said(true, &|s| s.battery_saver.resources = false), [1, 0]);
        assert_eq!(said(true, &|s| s.closed = Default::default()), [0, 0]);
    }

    #[test]
    fn the_browser_tab_goes_under_the_song_and_with_it() {
        let paint = |s: &Settings| {
            let (mut ctl, mut out) = (Ctl::default(), None);
            let input = Input {
                clicked: Some((crate::ui::wid("set.music.tab"), MouseButton::Left)),
                ..Input::default()
            };
            let (drawn, _) = crate::paint_bench::paint_with(640, 900, input, |ui| {
                ctl.begin(colors(false), 0.0, (640.0, 900.0));
                let area = Rect::new(0.0, 0.0, 640.0, 900.0);
                out = sections::draw(ui, &mut ctl, area, 0.0, Section::Music, s, &bare_env()).0;
            });
            (drawn, out)
        };
        let mut s = Settings::default();
        let (drawn, out) = paint(&s);
        let x = |t: &str| drawn.iter().find(|d| d.text == t).unwrap_or_else(|| panic!("falta {t}")).rect.x;
        let (song, tab) = (
            notchi_core::t!("Click the song to go to its app"),
            notchi_core::t!("Go to the browser tab"),
        );
        assert!(x(tab) >= x(song) + 20.0, "metida bajo la otra");
        assert!(!out.expect("responde").song_opens_tab);
        s.song_opens_app = false;
        let (drawn, out) = paint(&s);
        assert!(out.is_none(), "apagada la primera, no responde");
        assert!(drawn.iter().any(|d| d.text.ends_with(song) && d.text != song), "dice qué falta");
    }

    #[test]
    fn each_player_seen_has_its_choice() {
        use notchi_core::players::{set_use, Player, Use};
        let one = |app: &str, name: &str| Player {
            app: app.into(),
            name: name.into(),
        };
        let live = Live {
            players: vec![one("Spotify.exe", "Spotify"), one("MSEdge", "Edge")],
            ..Live::default()
        };
        let texts = |s: &Settings, live: &Live| {
            let mut ctl = Ctl::default();
            let (drawn, _) = crate::paint_bench::paint(640, 1200, |ui| {
                ctl.begin(colors(false), 0.0, (640.0, 1200.0));
                let env = sections::Env { live, ..bare_env() };
                sections::draw(ui, &mut ctl, Rect::new(0.0, 0.0, 640.0, 1200.0), 0.0, Section::Music, s, &env);
            });
            drawn.into_iter().map(|d| d.text).collect::<Vec<_>>()
        };
        let mut s = Settings::default();
        let has = |all: &[String], t: &str| all.iter().any(|x| x == t);
        let none = notchi_core::t!("Play something and its app will show up here.");
        assert!(has(&texts(&s, &Live::default()), none));
        let drawn = texts(&s, &live);
        assert!(has(&drawn, "Spotify") && has(&drawn, "Edge") && !has(&drawn, none), "{drawn:?}");
        assert_eq!(drawn.iter().filter(|t| *t == Use::Auto.label()).count(), 2);
        // Lo elegido sale aunque la app no se haya visto hoy.
        set_use(&mut s.players, &one("MSEdge", "Edge"), Use::Never);
        let drawn = texts(&s, &Live::default());
        assert!(has(&drawn, "Edge") && has(&drawn, Use::Never.label()), "{drawn:?}");
    }

    #[test]
    fn the_resources_are_chosen_and_moved_one_by_one() {
        use notchi_core::resources::Kind::{self, *};
        use notchi_core::resources::View;
        let paint = |s: &Settings, press: Option<crate::ui::WidgetId>| {
            let input = Input {
                clicked: press.map(|id| (id, MouseButton::Left)),
                ..Input::default()
            };
            let (mut ctl, mut out) = (Ctl::default(), None);
            let (drawn, _) = crate::paint_bench::paint_with(640, 900, input, |ui| {
                ctl.begin(colors(false), 0.0, (640.0, 900.0));
                out = sections::draw(
                    ui,
                    &mut ctl,
                    Rect::new(0.0, 0.0, 640.0, 900.0),
                    0.0,
                    Section::Resources,
                    s,
                    &bare_env(),
                )
                .0;
            });
            (drawn.into_iter().map(|d| d.text.to_string()).collect::<Vec<_>>(), out)
        };
        let s = Settings::default();
        let (texts, _) = paint(&s, None);
        // La lista va detrás de la muestra, que también los nombra.
        let list = texts.iter().position(|t| t == notchi_core::t!("What the page shows")).unwrap();
        let named: Vec<Kind> = texts[list..]
            .iter()
            .filter_map(|t| Kind::ALL.into_iter().find(|k| k.label() == t))
            // Detrás, los umbrales, que llevan los mismos nombres.
            .take(8)
            .collect();
        assert_eq!(named, [Cpu, Memory, Gpu, Network, Disk, Space, Battery, Uptime]);
        assert_eq!(texts.iter().filter(|t| *t == notchi_core::t!("This PC doesn't have it")).count(), 1);
        let after = |id: &str, n: u64| paint(&s, Some(wid_n(id, n))).1.map(|s| s.resources.show.kinds().to_vec());
        assert_eq!(after("set.res.show", Uptime as u64), Some(vec![Cpu, Memory, Gpu, Network, Uptime]));
        assert_eq!(after("set.res.show", Memory as u64), Some(vec![Cpu, Gpu, Network]));
        assert_eq!(after("set.res.down", 0), Some(vec![Memory, Cpu, Gpu, Network]));
        assert_eq!(after("set.res.up", 3), Some(vec![Cpu, Memory, Network, Gpu]));
        // La primera no sube y la última de las que salen no baja.
        assert_eq!((after("set.res.up", 0), after("set.res.down", 3)), (None, None));
        // La muestra: la vista elegida con los recursos elegidos, en su orden.
        let sample = |view: View, show: &[Kind]| {
            let mut s = Settings::default();
            s.resources.view = view.name().to_string();
            s.resources.show.set(show);
            let (texts, _) = paint(&s, None);
            let at = |text: &str| texts.iter().position(|t| t == text).unwrap();
            texts[at(view.label()) + 1..at(notchi_core::t!("What the page shows"))].to_vec()
        };
        for view in View::ALL {
            let t = sample(view, &[Space, Cpu]);
            assert!(
                t.iter().any(|t| t == Space.label()) && t.iter().any(|t| t == "78 %"),
                "{view:?} {t:?}"
            );
            assert!(!t.iter().any(|t| t == Memory.label()), "{view:?} {t:?}");
        }
        // La gráfica, que este PC no tiene, tampoco sale en la muestra.
        assert!(!sample(View::Bars, &[Gpu, Cpu]).iter().any(|t| t == Gpu.label()));
        let bars = sample(View::Bars, &[Memory]);
        assert!(bars.iter().any(|t| t.contains("GB")), "{bars:?}");
        assert_eq!(sample(View::Bars, &[]).last().unwrap(), notchi_core::t!("No resource chosen"));
    }

    /// La sección Recursos en este PC, sin pulsar nada: sus textos.
    fn resources_section(s: &Settings, live: &Live) -> Vec<String> {
        let mut ctl = Ctl::default();
        let (drawn, _) = crate::paint_bench::paint(640, 1600, |ui| {
            ctl.begin(colors(false), 0.0, (640.0, 1600.0));
            let env = sections::Env { live, ..bare_env() };
            sections::draw(ui, &mut ctl, Rect::new(0.0, 0.0, 640.0, 1600.0), 0.0, Section::Resources, s, &env);
        });
        drawn.into_iter().map(|d| d.text.to_string()).collect()
    }

    #[test]
    fn the_resources_section_only_offers_what_does_something_in_this_pc() {
        use notchi_core::resource_prefs::Parts;
        use notchi_core::resources::{Kind, Kinds, View};
        let has = |texts: &[String], t: &str| texts.iter().any(|x| x == t);
        let choices = [notchi_core::t!("Graphics card"), "Windows (C:)", notchi_core::t!("Network adapter")];
        let mut s = Settings::default();
        // Con uno de cada no se pregunta nada.
        let one = resources_section(&s, &Live::default());
        assert!(!choices.iter().any(|t| has(&one, t)), "{one:?}");
        assert!(has(&one, notchi_core::t!("How often it measures")) && has(&one, "100 Mb/s") != has(&one, "12 MB/s"));
        let two = Live {
            resource_parts: Parts::example(),
            ..Live::default()
        };
        let both = resources_section(&s, &two);
        assert!(choices.iter().all(|t| has(&both, t)), "{both:?}");
        // El elegido que ya no está sigue ahí para quitarlo.
        s.resources.disk = "Q".into();
        assert!(has(&resources_section(&s, &Live::default()), "Q:"));
        // Lo que este PC no da: la batería no se ofrece; la gráfica, que estaba
        // puesta, lo dice.
        let gone = Live {
            resources_gone: Kinds::of(&[Kind::Gpu, Kind::Battery]),
            ..Live::default()
        };
        let texts = resources_section(&s, &gone);
        assert!(!has(&texts, Kind::Battery.label()) && has(&texts, Kind::Gpu.label()));
        assert!(has(&texts, notchi_core::t!("This PC doesn't have it")));
        s.resources.show.set(&[Kind::Cpu, Kind::Battery]);
        let texts = resources_section(&s, &gone);
        assert!(has(&texts, Kind::Battery.label()) && !has(&texts, Kind::Gpu.label()));
        // "Seguir midiendo", solo con algo que tenga gráfica.
        let keep = notchi_core::t!("Keep measuring while closed");
        assert!(has(&texts, keep));
        s.resources.show.set(&[Kind::Uptime]);
        assert!(!has(&resources_section(&s, &gone), keep));
        // Ni con una vista sin gráficas (D415).
        s.resources.show.set(&[Kind::Cpu]);
        for view in View::ALL {
            s.resources.view = view.name().to_string();
            assert_eq!(
                has(&resources_section(&s, &gone), keep),
                matches!(view, View::Mixed | View::Graphs),
                "{view:?}"
            );
        }
    }

    #[test]
    fn the_resources_that_are_not_offered_are_not_found_either() {
        use notchi_core::resource_prefs::Parts;
        let title = notchi_core::t!("Network adapter");
        let found = |live: &Live, all: bool| {
            let mut ctl = Ctl::default();
            let area = Rect::new(0.0, 0.0, 640.0, 3000.0);
            let (drawn, _) = crate::paint_bench::paint(640, 3000, |ui| {
                ctl.begin(colors(false), 0.0, (640.0, 3000.0));
                let (s, env) = (Settings::default(), sections::Env { live, ..bare_env() });
                if all {
                    ctl.all_filter = title.to_string();
                    sections::draw(ui, &mut ctl, area, 0.0, Section::Advanced, &s, &env);
                } else {
                    sections::draw_results(ui, &mut ctl, area, 0.0, title, &s, &env, false);
                }
            });
            drawn.iter().filter(|d| d.text == title).count()
        };
        let two = Live {
            resource_parts: Parts::example(),
            ..Live::default()
        };
        assert_eq!((found(&Live::default(), false), found(&two, false)), (0, 1));
        assert_eq!(found(&two, true), found(&Live::default(), true) + 1, "en Todos los ajustes");
    }

    #[test]
    fn the_resources_section_fits_in_every_language() {
        // Con todo lo que puede ofrecer, con la letra de siempre y con una
        // ancha al 125 % (la de Rusty Files, D384), también de derecha a
        // izquierda, y sus filas en el buscador.
        use crate::paint_bench::{dump, langs, paint_at, problems, report};
        use notchi_core::resource_prefs::Parts;
        use notchi_core::resources::{Kind, Kinds};
        let live = Live {
            resource_parts: Parts::example(),
            resources_gone: Kinds::of(&[Kind::Gpu]),
            ..Live::default()
        };
        let s = everything_on();
        let mut bad = Vec::new();
        for (font, zoom, width) in [(None, 1.0, SIZE.0), (Some("Verdana"), 1.25, SIZE.0), (Some("Verdana"), 1.0, MIN.0)] {
            crate::gpu::TEST_FONT.set(font);
            // Con la letra ancha, los idiomas de verdad: el de pega alarga cada
            // nombre de una lista de tres y los de la muestra.
            for lang in langs().into_iter().filter(|l| font.is_none() || l.as_pseudo().is_none()) {
                let _l = notchi_core::i18n::scoped(lang);
                let size = (width - 16.0, 2900.0);
                let area = Rect::new(SIDEBAR_W, 0.0, size.0 - SIDEBAR_W, size.1);
                for warn in [true, false] {
                    let mut s = s.clone();
                    s.resources.warn = warn;
                    let mut ctl = Ctl::default();
                    let px = |v: f32| (v * zoom) as i32;
                    let (drawn, g) = paint_at(96.0 * zoom, px(size.0), px(size.1), Input::default(), |ui| {
                        ctl.begin(colors(false), 0.0, size);
                        let turned = ui.facing(notchi_core::mirror::Area::Settings, Rect::new(0.0, 0.0, size.0, size.1));
                        let env = sections::Env { live: &live, ..bare_env() };
                        sections::draw(ui, &mut ctl, area, 0.0, Section::Resources, &s, &env);
                        ui.unturn(turned);
                    });
                    let what = format!("recursos-{}-{zoom}-{width}-{warn}", lang.tag());
                    dump(&g, &what);
                    assert!(drawn.len() > 40, "{what}: {}", drawn.len());
                    bad.extend(problems(&what, &drawn, Some(seen_at(lang, area)).filter(|_| width == SIZE.0)));
                }
            }
        }
        crate::gpu::TEST_FONT.set(None);
        report(bad.into_iter());
    }

    #[test]
    fn the_order_of_all_the_pages_fits_in_the_search() {
        // Nueve páginas en una fila del buscador, en todos los idiomas, con la
        // letra de siempre y con una ancha de Rusty Files (D414).
        use crate::paint_bench::{dump, langs, paint_window, problems, report};
        let size = (SIZE.0 - 16.0, SIZE.1);
        let area = Rect::new(SIDEBAR_W, 0.0, size.0 - SIDEBAR_W, size.1);
        let s = everything_on();
        let e = notchi_core::settings_schema::entry("set.page.order").unwrap();
        let mut bad = Vec::new();
        for font in [None, Some("Verdana")] {
            crate::gpu::TEST_FONT.set(font);
            let live = Live {
                rusty_look: font.is_some(),
                ..Live::default()
            };
            let env = sections::Env { live: &live, ..bare_env() };
            for lang in langs() {
                let _l = notchi_core::i18n::scoped(lang);
                let (first, title) = (notchi_core::settings_schema::page_title("music"), e.title.text(&s));
                let mut ctl = Ctl::default();
                let (mut drawn, g) = paint_window(size.0 as i32, size.1 as i32, |ui| {
                    ctl.begin(colors(false), 0.0, size);
                    sections::draw_results(ui, &mut ctl, area, 0.0, &title, &s, &env, false);
                });
                dump(&g, &format!("orden-{}-{}", lang.tag(), font.unwrap_or("serie")));
                drawn.retain(|d| d.text.starts_with(&format!("{first}, ")));
                assert_eq!(drawn.len(), 1, "{lang:?}");
                bad.extend(problems(&format!("{} {font:?}", lang.tag()), &drawn, None));
            }
        }
        crate::gpu::TEST_FONT.set(None);
        report(bad.into_iter());
    }

    #[test]
    fn the_sections_of_the_new_pages_fit_with_a_wide_font() {
        // La letra de Rusty Files (D384), en la ventana de serie y en la más
        // estrecha.
        use crate::paint_bench::{paint_window, problems, report};
        crate::gpu::TEST_FONT.set(Some("Verdana"));
        let mut bad = Vec::new();
        let cases = ["en-US", "es-ES"].into_iter().flat_map(|t| [(t, SIZE.0), (t, MIN.0)]);
        for (section, (tag, width)) in cases.flat_map(|c| [(Section::Desktops, c), (Section::Resources, c)]) {
            let _l = notchi_core::i18n::scoped(notchi_core::i18n::Lang::from_tag(tag).unwrap());
            let area = Rect::new(SIDEBAR_W, 0.0, width - 16.0 - SIDEBAR_W, f32::MAX);
            let mut ctl = Ctl::default();
            let (_, mut g) = paint_window(width as i32 - 16, 2000, |ui| {
                ctl.begin(colors(false), 0.0, (width - 16.0, 2000.0));
                sections::draw(ui, &mut ctl, area, 0.0, section, &everything_on(), &two_displays());
            });
            crate::paint_bench::dump(&g, &format!("{section:?}-ancha-{tag}-{width}"));
            g.drawn.retain(|d| !d.text.contains("AOC"));
            assert!(g.drawn.len() > 6, "{:?}", g.drawn);
            bad.extend(problems(&format!("{section:?} {tag} {width}"), &g.drawn, Some(area)));
        }
        crate::gpu::TEST_FONT.set(None);
        report(bad.into_iter());
    }

    #[test]
    fn where_the_desktops_show_is_asked_only_with_two_notches() {
        // D362: una lista y, con "Las que yo elija", un interruptor por pantalla.
        use notchi_core::displays::Show;
        let paint = |s: &Settings, env: &sections::Env, press: Option<crate::ui::WidgetId>| {
            let input = Input {
                clicked: press.map(|id| (id, MouseButton::Left)),
                ..Input::default()
            };
            let (mut ctl, mut out) = (Ctl::default(), None);
            let (drawn, _) = crate::paint_bench::paint_with(640, 900, input, |ui| {
                ctl.begin(colors(false), 0.0, (640.0, 900.0));
                out = sections::draw(ui, &mut ctl, Rect::new(0.0, 0.0, 640.0, 900.0), 0.0, Section::Desktops, s, env).0;
            });
            (drawn.into_iter().map(|d| d.text.to_string()).collect::<Vec<_>>(), out)
        };
        let ask = notchi_core::t!("Show on");
        let mut s = Settings::default();
        s.desktops.show = Show::Chosen;
        let (one, _) = paint(&s, &bare_env(), None);
        assert!(!one.iter().any(|t| t == ask || t.contains("AOC")), "{one:?}");
        // Dos pantallas y un solo notch, lo de serie: no cambiaría nada.
        let (main, _) = paint(&s, &two_displays(), None);
        assert!(!main.iter().any(|t| t == ask || t.contains("AOC")), "{main:?}");
        s.displays.show = Show::All;
        let (two, _) = paint(&s, &two_displays(), None);
        assert!(two.iter().any(|t| t == ask), "{two:?}");
        assert_eq!(two.iter().filter(|t| t.contains("AOC")).count(), 2);
        // Al encender la segunda, la principal, que ya salía, se queda.
        let (_, out) = paint(&s, &two_displays(), Some(wid_n("set.desk.chosen", 1)));
        assert_eq!(out.expect("cambia").desktops.chosen.len(), 2);
        s.desktops.show = Show::Main;
        let (main, _) = paint(&s, &two_displays(), None);
        assert!(!main.iter().any(|t| t.contains("AOC")), "{main:?}");
    }

    #[test]
    fn the_skin_editor_and_my_skins_paint() {
        // El editor de la skin y Mis skins (D180), con una skin guardada que
        // es la de ahora y un color propio a medio escribir.
        use notchi_core::skin::{SavedSkin, Skin};
        let mut settings = Settings::default();
        settings.skin = Skin {
            name: "Atardecer".into(),
            ink: "#FFF4E0".into(),
            accent: "#12".into(),
            ..Skin::default()
        };
        let saved = [SavedSkin::from_settings(4, &settings)];
        let env = sections::Env {
            skins: &saved,
            ..bare_env()
        };
        let mut ctl = Ctl::default();
        let size = (SIZE.0, SIZE.1);
        let area = Rect::new(SIDEBAR_W, 0.0, size.0 - SIDEBAR_W, size.1 * 4.0);
        let (drawn, _) = crate::paint_bench::paint(size.0 as i32, (size.1 * 4.0) as i32, |ui| {
            ctl.begin(colors(false), 0.0, size);
            sections::draw(ui, &mut ctl, area, 0.0, Section::Appearance, &settings, &env);
        });
        for label in [
            "Editar la skin",
            "Fondo",
            "Texto e iconos",
            "Acentos",
            "Esquinas",
            "Mis skins",
            "Guardar",
            "Atardecer",
            "Duplicar",
            "Importar…",
        ] {
            assert!(drawn.iter().any(|d| d.text == label), "falta {label}");
        }
        assert!(drawn.iter().any(|d| d.text.contains("En uso")), "la guardada es la de ahora");
        assert!(drawn.iter().any(|d| d.text == "Personalizado"), "#12 es un color propio");
        assert!(
            drawn
                .iter()
                .all(|d| d.rect.x >= area.x - 0.5 && d.rect.right() <= area.right() + 0.5),
            "{:?}",
            drawn
                .iter()
                .filter(|d| d.rect.x < area.x || d.rect.right() > area.right())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn the_phase_8_rows_paint() {
        // Las filas P1 de la fase 8 (D181) en el banco de pintado: cada
        // sección con sus textos, dentro del panel.
        let mut settings = Settings::default();
        settings.pomodoro.focus_min = 40;
        assert!(notchi_core::pomodoro::save_preset(&mut settings));
        settings.devices.enabled = true;
        let live = Live {
            lists: vec![(1, "Personal".into()), (2, "Trabajo".into())],
            on_battery: true,
            glass: false,
            ..Live::default()
        };
        let env = sections::Env { live: &live, ..bare_env() };
        let size = (SIZE.0, SIZE.1);
        let area = Rect::new(SIDEBAR_W, 0.0, size.0 - SIDEBAR_W, size.1 * 4.0);
        for (section, labels) in [
            (
                Section::Pomodoro,
                &[
                    "Preajuste",
                    "40/5/15 min",
                    "Guardar como preajuste propio",
                    "Eliminar este preajuste",
                    "Color de la concentración",
                ][..],
            ),
            (Section::Water, &["Segundo tamaño", "Tercer tamaño", "Ninguno"][..]),
            (
                Section::Todo,
                &[
                    "Qué enseña la página",
                    "Hoy y atrasadas",
                    "Lista para las tareas nuevas",
                    "Personal",
                    "Avisar antes",
                ][..],
            ),
            (
                Section::Shelf,
                &[
                    "Un clic en una tarjeta",
                    "La abre",
                    "Elementos como mucho",
                    "100",
                    "Quitar todo del Estante",
                    "Quitar todo…",
                ][..],
            ),
            (
                Section::Clipboard,
                &[
                    "Borrar el historial",
                    "Borrar…",
                    "Tamaño del historial",
                    "50",
                    "Ancladas como mucho",
                    "20",
                ][..],
            ),
            (
                Section::Desktops,
                &["Títulos de las ventanas", "Si se desactiva, solo se ven los iconos"][..],
            ),
            (Section::ClosedNotch, &["Carácter", "Normal"][..]),
            (Section::Accessibility, &["Reducir el movimiento", "Desactivado"][..]),
            (
                Section::Advanced,
                &["Consumo", "Batería de los dispositivos", "Ahorro con batería", "Apagar el cristal"][..],
            ),
        ] {
            let mut ctl = Ctl::default();
            let (drawn, _) = crate::paint_bench::paint(size.0 as i32, (size.1 * 4.0) as i32, |ui| {
                ctl.begin(colors(false), 0.0, size);
                sections::draw(ui, &mut ctl, area, 0.0, section, &settings, &env);
            });
            for label in labels {
                assert!(drawn.iter().any(|d| d.text.contains(label)), "{section:?}: falta {label}");
            }
            assert!(
                drawn
                    .iter()
                    .all(|d| d.rect.x >= area.x - 0.5 && d.rect.right() <= area.right() + 0.5),
                "{section:?}: {:?}",
                drawn
                    .iter()
                    .filter(|d| d.rect.x < area.x - 0.5 || d.rect.right() > area.right() + 0.5)
                    .collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn the_phases_are_edited_one_by_one() {
        let mut s = Settings::default();
        notchi_core::pomodoro::set_by_phase(&mut s.pomodoro, true);
        s.pomodoro.phases[1].name = "Estirar".into();
        s.pomodoro.phases[1].color = "#4AB3FF".into();
        let mut ctl = Ctl::default();
        ctl.phase = 1;
        // Pinta la sección con un clic en `click`; devuelve sus textos y los
        // ajustes que deja.
        let mut paint = |s: &Settings, click: Option<crate::ui::WidgetId>, name: &str| {
            let size = (SIZE.0 - 16.0, 1500.0);
            let area = Rect::new(SIDEBAR_W, 0.0, size.0 - SIDEBAR_W, size.1);
            let input = Input {
                clicked: click.map(|id| (id, crate::ui::MouseButton::Left)),
                ..Default::default()
            };
            let mut out = None;
            let (drawn, g) = crate::paint_bench::paint_with(size.0 as i32, size.1 as i32, input, |ui| {
                ctl.begin(colors(false), 0.0, size);
                out = sections::draw(ui, &mut ctl, area, 0.0, Section::Pomodoro, s, &bare_env()).0;
            });
            crate::paint_bench::dump(&g, name);
            let texts: Vec<String> = drawn.into_iter().map(|d| d.text).collect();
            (texts, out.unwrap_or_else(|| s.clone()), ctl.phase)
        };
        let (texts, _, _) = paint(&s, None, "phases");
        for want in [
            "2 · Estirar · 5 min",
            "Descanso",
            "Personalizado",
            "Empieza sola",
            "Bajar",
            "Añadir una fase",
            "Eliminar",
        ] {
            assert!(texts.iter().any(|t| t == want), "falta {want}: {texts:?}");
        }
        let (_, down, at) = paint(&s, Some(wid_n("set.phase.do", 1)), "phases-down");
        assert_eq!((down.pomodoro.phases[2].name.as_str(), at), ("Estirar", 2));
        let (_, off, _) = paint(&down, Some(wid("set.phase.open")), "phases-open");
        assert!(!off.pomodoro.phases[2].open && off.pomodoro.phases[1].open);
        // Apagada, la lista no sale.
        s.pomodoro.by_phase = false;
        let (texts, _, _) = paint(&s, None, "phases-off");
        assert!(texts.iter().all(|t| t != "Añadir una fase"));
    }

    #[test]
    fn the_counters_are_edited_one_by_one() {
        let mut ctl = Ctl::default();
        let mut paint = |s: &Settings, click: Option<crate::ui::WidgetId>, name: &str| {
            let size = (SIZE.0 - 16.0, 2400.0);
            let area = Rect::new(SIDEBAR_W, 0.0, size.0 - SIDEBAR_W, size.1);
            let input = Input {
                clicked: click.map(|id| (id, crate::ui::MouseButton::Left)),
                ..Default::default()
            };
            let mut out = None;
            let (drawn, g) = crate::paint_bench::paint_with(size.0 as i32, size.1 as i32, input, |ui| {
                ctl.begin(colors(false), 0.0, size);
                out = sections::draw(ui, &mut ctl, area, 0.0, Section::Water, s, &bare_env()).0;
            });
            crate::paint_bench::dump(&g, name);
            let texts: Vec<String> = drawn.into_iter().map(|d| d.text).collect();
            (texts, out.unwrap_or_else(|| s.clone()), ctl.which)
        };
        let first = Settings::default();
        let (texts, one, _) = paint(&first, Some(wid("set.counter.first")), "counters-empty");
        assert!(texts.iter().any(|t| t == "Añadir un contador"), "{texts:?}");
        assert_eq!(one.counters.len(), 1);
        assert!(one.counters[0].id > 0);
        let id = one.counters[0].id;
        let mut s = one.clone();
        s.counters[0].name = "Café".into();
        s.counters[0].steps = [1, 2, 0];
        s.counters[0].goal = 4;
        s.counters[0].remind.on = true;
        let (texts, _, _) = paint(&s, None, "counters");
        for want in [
            "Café",
            "Icono",
            "Unidad",
            "Cada toque suma",
            "4",
            "Página propia",
            "Texto del recordatorio",
            "Eliminar",
        ] {
            assert!(texts.iter().any(|t| t == want), "falta {want}: {texts:?}");
        }
        // El icono, la página propia y las horas.
        let (_, x, _) = paint(&s, Some(wid_n("set.counter.icon", 1)), "counters-icon");
        assert_eq!(x.counters[0].icon, 1);
        let (_, x, _) = paint(&s, Some(wid("set.counter.page")), "counters-page");
        assert!(x.counters[0].own_page);
        // Añadir: uno vacío con otro id, detrás y elegido.
        let (_, two, at) = paint(&s, Some(wid_n("set.counter.do", 2)), "counters-add");
        assert_eq!((two.counters.len(), at), (2, 1));
        assert_ne!(two.counters[1].id, id);
        assert_eq!((two.counters[1].name.as_str(), two.counters[1].goal), ("", 0));
        assert_eq!(two.counters[0], s.counters[0]);
        // Los días del agua y los suyos son la misma fila.
        let monday = notchi_core::locale::current().week_order()[0] as u64;
        let (_, x, _) = paint(&two, Some(wid_n("set.counter.day", monday)), "counters-day");
        assert_eq!(x.counters[1].remind.days, 0, "sin recordatorio no hay días");
        let mut w = two.clone();
        w.water.reminders = true;
        let (_, x, _) = paint(&w, Some(wid_n("set.water.days", monday)), "counters-water-day");
        assert_eq!(x.water.days, 1 << monday);
    }

    /// La región se elige de la lista entera de Windows, que solo se pide al
    /// abrirla; elegirla pone sus formatos y se puede deshacer (D195).
    #[test]
    fn the_region_and_the_presets_set_every_format() {
        let _es = notchi_core::i18n::scoped(notchi_core::i18n::Lang::ES);
        let mut ctl = Ctl::default();
        let mut paint = |s: &Settings, click: Option<crate::ui::WidgetId>, name: &str| {
            let size = (SIZE.0 - 16.0, 2400.0);
            let area = Rect::new(SIDEBAR_W, 0.0, size.0 - SIDEBAR_W, size.1);
            let input = Input {
                clicked: click.map(|id| (id, crate::ui::MouseButton::Left)),
                ..Default::default()
            };
            let mut out = None;
            let (drawn, g) = crate::paint_bench::paint_with(size.0 as i32, size.1 as i32, input, |ui| {
                ctl.begin(colors(false), 0.0, size);
                let drawn = sections::draw(ui, &mut ctl, area, 0.0, Section::Language, s, &bare_env()).0;
                out = sections::draw_notice(ui, &mut ctl, area, s).or(drawn);
                ctl.finish(ui);
            });
            crate::paint_bench::dump(&g, name);
            let texts: Vec<String> = drawn.into_iter().map(|d| d.text).collect();
            (texts, out.unwrap_or_else(|| s.clone()).sanitized())
        };
        let mut s = Settings::default();
        s.time_format = notchi_core::settings::TimeFormat::H12;
        let (texts, _) = paint(&s, None, "idioma-y-region");
        assert!(texts.iter().any(|t| t == "Región de los formatos"), "{texts:?}");
        let region = wid("set.fmt.region");
        paint(&s, Some(region), "region-abierta-0");
        let (texts, _) = paint(&s, None, "region-abierta");
        let some = crate::winfmt::regions();
        assert!(some.iter().filter(|(_, n)| texts.contains(n)).count() > 5, "la lista: {texts:?}");
        // ISO 8601 y vuelta atrás.
        let (_, iso) = paint(&s, Some(wid_n("set.fmt.presets", 1)), "iso");
        assert_eq!(iso.formats.date_pattern, "yyyy-MM-dd");
        let (texts, back) = paint(&iso, Some(wid("set.notice.undo")), "iso-deshecho");
        assert_eq!(back, s, "{texts:?}");
        // Con una región y algo cambiado, el botón de volver a ella.
        let mut ja = s.clone();
        notchi_core::format_prefs::follow(&mut ja, "ja-JP");
        assert_eq!(ja.time_format, notchi_core::settings::TimeFormat::System);
        let name = crate::winfmt::region_name("ja-JP");
        let (texts, _) = paint(&ja, None, "region-japon");
        assert!(texts.contains(&name) && !texts.iter().any(|t| t == "Como su región"), "{texts:?}");
        ja.time_format = notchi_core::settings::TimeFormat::H24;
        let (_, whole) = paint(&ja, Some(wid_n("set.fmt.presets", 2)), "como-su-region");
        assert_eq!(whole.formats.region, "ja-JP");
        assert_eq!(whole.time_format, notchi_core::settings::TimeFormat::System);
    }

    /// Eliminar un contador, seguir cambiando cosas y pulsar "Deshacer":
    /// vuelve ese y no se pierde nada de lo demás.
    #[test]
    fn undoing_a_deleted_counter_keeps_the_rest() {
        let make = |id: u32| notchi_core::counter::Counter { id, ..Default::default() };
        let mut ctl = Ctl::default();
        let mut paint = |s: &Settings, click: crate::ui::WidgetId| {
            let area = Rect::new(SIDEBAR_W, 0.0, SIZE.0 - 16.0 - SIDEBAR_W, 2400.0);
            let input = Input {
                clicked: Some((click, crate::ui::MouseButton::Left)),
                ..Default::default()
            };
            let mut out = None;
            crate::paint_bench::paint_with(SIZE.0 as i32 - 16, 2400, input, |ui| {
                ctl.begin(colors(false), 0.0, (SIZE.0 - 16.0, 2400.0));
                let drawn = sections::draw(ui, &mut ctl, area, 0.0, Section::Water, s, &bare_env()).0;
                out = sections::draw_notice(ui, &mut ctl, area, s).or(drawn);
            });
            let notice = ctl.notice.as_ref().map(|n| n.text.clone());
            (out.unwrap_or_else(|| s.clone()).sanitized(), ctl.which, notice)
        };
        let mut s = Settings::default();
        s.counters = vec![make(5), make(7)];
        s.closed.left = notchi_core::closed_layout::Piece::Counter(5);
        let delete = wid_n("set.counter.do", 3);
        paint(&s, delete); // el primer clic solo lo arma
        let (mut one, _, notice) = paint(&s, delete);
        assert_eq!(one.counters, [make(7)]);
        assert!(notice.is_some());
        one.counters[0].goal = 9;
        one.counters.push(make(11));
        let undo = wid("set.notice.undo");
        // Con el cupo lleno no se pierde el aviso: dice por qué y sigue ahí.
        let mut full = one.clone();
        full.counters.extend((20..30).map(make));
        let (same, _, notice) = paint(&full, undo);
        assert_eq!(same, full);
        assert!(notice.is_some_and(|n| n.contains("12")));
        let (back, at, notice) = paint(&one, undo);
        assert_eq!(back.counters, [&[make(5)], &one.counters[..]].concat());
        assert_eq!(back.closed, s.closed);
        assert_eq!((at, notice), (0, None));
    }

    /// Lo mismo con los preajustes propios del Pomodoro, al borrar y al
    /// guardar.
    #[test]
    fn undoing_a_pomodoro_preset_keeps_the_rest() {
        use notchi_core::settings::PomodoroSettings;
        let make = |focus_min: u32| PomodoroSettings {
            focus_min,
            ..Default::default()
        };
        let mut ctl = Ctl::default();
        let mut paint = |s: &Settings, click: &str| {
            let area = Rect::new(SIDEBAR_W, 0.0, SIZE.0 - 16.0 - SIDEBAR_W, 2400.0);
            let input = Input {
                clicked: Some((wid(click), crate::ui::MouseButton::Left)),
                ..Default::default()
            };
            let mut out = None;
            crate::paint_bench::paint_with(SIZE.0 as i32 - 16, 2400, input, |ui| {
                ctl.begin(colors(false), 0.0, (SIZE.0 - 16.0, 2400.0));
                let drawn = sections::draw(ui, &mut ctl, area, 0.0, Section::Pomodoro, s, &bare_env()).0;
                out = sections::draw_notice(ui, &mut ctl, area, s).or(drawn);
            });
            let notice = ctl.notice.as_ref().map(|n| n.text.clone());
            (out.unwrap_or_else(|| s.clone()).sanitized(), notice)
        };
        let mut s = Settings::default();
        s.pomodoro_presets = vec![make(40), make(41)];
        s.pomodoro = make(40);
        let (mut one, notice) = paint(&s, "set.pomo.delete");
        assert_eq!(one.pomodoro_presets, [make(41)]);
        assert!(notice.is_some());
        one.pomodoro_presets.push(make(42));
        // Con el cupo lleno no se pierde el aviso: dice por qué y sigue ahí.
        let mut full = one.clone();
        full.pomodoro_presets.extend((50..56).map(make));
        let (same, notice) = paint(&full, "set.notice.undo");
        assert_eq!(same, full);
        assert!(notice.is_some_and(|n| n.contains('8')));
        let (back, notice) = paint(&one, "set.notice.undo");
        assert_eq!(back.pomodoro_presets, [make(40), make(41), make(42)]);
        assert_eq!(notice, None);
        // Guardar: deshacerlo quita ese, no los de después.
        s.pomodoro = make(45);
        let (mut one, notice) = paint(&s, "set.pomo.save");
        assert_eq!(one.pomodoro_presets.len(), 3);
        assert!(notice.is_some());
        one.pomodoro_presets.push(make(46));
        let (back, notice) = paint(&one, "set.notice.undo");
        assert_eq!(back.pomodoro_presets, [make(40), make(41), make(46)]);
        assert_eq!(notice, None);
    }

    /// Unos ajustes con todo encendido: las filas que dependen de otra salen
    /// con su explicación, y las que cambian de rótulo, con el largo.
    fn everything_on() -> Settings {
        let mut s = Settings::default();
        s.devices.enabled = true;
        s.water.reminders = true;
        notchi_core::pomodoro::set_by_phase(&mut s.pomodoro, true);
        let mut c = notchi_core::counter::Counter {
            id: 7,
            ..Default::default()
        };
        c.remind.on = true;
        s.counters.push(c);
        s.time_format = notchi_core::settings::TimeFormat::Custom;
        s.date_format = notchi_core::settings::DateFormat::Custom;
        s.workdays = notchi_core::settings::WORKDAYS_OWN | 0b1;
        s.formats.region = "ja-JP".into();
        s.displays.show = notchi_core::displays::Show::All;
        s.desktops.show = notchi_core::displays::Show::Chosen;
        s
    }

    /// Dónde se ve el panel `r` en `lang`: al otro lado, de derecha a
    /// izquierda.
    fn seen_at(lang: notchi_core::i18n::Lang, r: Rect) -> Rect {
        if lang.rtl() {
            r.mirrored(Rect::new(0.0, 0.0, SIZE.0 - 16.0, 1.0))
        } else {
            r
        }
    }

    /// La ventana a su tamaño de serie: la columna, el aspecto nuevo, cada
    /// sección (de serie y con todo encendido) y cada paso de la bienvenida, a
    /// `seen` con su nombre y el sitio que tienen sus textos. `SIZE` es la
    /// ventana entera: dentro quedan 16 dp menos, los de sus bordes.
    fn tour(lang: notchi_core::i18n::Lang, seen: &mut dyn FnMut(String, Gfx, Option<Rect>)) {
        tour_as(Shown::USUAL, lang, seen);
    }

    /// El tema de la ventana y el tamaño de su texto (D384).
    #[derive(Clone, Copy, PartialEq)]
    struct Shown {
        dark: bool,
        zoom: f32,
    }

    impl Shown {
        const USUAL: Shown = Shown { dark: false, zoom: 1.0 };

        /// Lo que se añade al nombre de sus imágenes; en lo de siempre, nada.
        fn mark(self) -> String {
            if self == Shown::USUAL {
                return String::new();
            }
            format!("-{}-{}", if self.dark { "oscuro" } else { "claro" }, self.zoom * 100.0)
        }
    }

    /// [`tour`] con otro tema o con el texto más grande.
    fn tour_as(shown: Shown, lang: notchi_core::i18n::Lang, seen: &mut dyn FnMut(String, Gfx, Option<Rect>)) {
        use crate::paint_bench::paint_window_at;
        let mark = shown.mark();
        let size = (SIZE.0 - 16.0, SIZE.1);
        let area = Rect::new(SIDEBAR_W, 0.0, size.0 - SIDEBAR_W, size.1);
        // Las secciones se pintan sin desplazar: por abajo no hay borde.
        let whole = Rect {
            h: f32::MAX,
            ..seen_at(lang, area)
        };
        let all = Rect::new(0.0, 0.0, SIZE.0, SIZE.1);
        let _l = notchi_core::i18n::scoped(lang);
        let tag = lang.tag();
        let (_, g) = paint_window_at(shown.zoom, size, Input::default(), |ui| {
            let c = colors(shown.dark);
            draw_window(
                ui,
                c,
                size,
                &Sidebar::new(),
                0.0,
                false,
                Section::General,
                false,
                &mut String::new(),
            );
        });
        crate::paint_bench::dump(&g, &format!("ajustes-lateral-{tag}{mark}"));
        seen("lateral".into(), g, None);
        let mut new = Settings::default();
        new.style = notchi_core::settings::Style::Smoke;
        let (_, g, _) = paint_guide_as(shown, SIZE, &Guide::Look(Box::new(new)), &Settings::legacy());
        crate::paint_bench::dump(&g, &format!("ajustes-aspecto-{tag}{mark}"));
        seen("aspecto".into(), g, Some(all));
        for (which, settings, env) in [
            ("de serie", Settings::default(), bare_env()),
            ("todo encendido", everything_on(), two_displays()),
        ] {
            for section in Section::ALL {
                let mut ctl = Ctl::default();
                // Los nombres propios no se traducen ni se acortan.
                let (_, mut g) = paint_window_at(shown.zoom, (size.0, 6000.0), Input::default(), |ui| {
                    let c = colors(shown.dark);
                    ui.c.fill_rect(Rect::new(0.0, 0.0, size.0, 6000.0), c.window);
                    ctl.begin(c, 0.0, (size.0, 6000.0));
                    sections::draw(ui, &mut ctl, area, 0.0, section, &settings, &env);
                });
                // Los nombres de las regiones los da Windows, en su idioma; los de
                // las pantallas, su fabricante.
                g.drawn
                    .retain(|d| d.text != crate::winfmt::region_name(&settings.formats.region) && !d.text.contains("AOC"));
                crate::paint_bench::dump(&g, &format!("ajustes-{section:?}-{}-{tag}{mark}", &which[..2]));
                seen(format!("{which} {section:?}"), g, Some(whole));
            }
            for step in Step::ALL {
                let (_, g, _) = paint_guide_as(shown, SIZE, &Guide::Welcome(step), &settings);
                crate::paint_bench::dump(&g, &format!("bienvenida-{step:?}-{}-{tag}{mark}", &which[..2]));
                seen(format!("{which} {step:?}"), g, Some(all));
            }
        }
        // Siguiendo a un Rusty Files con cristal, Apariencia lleva además sus
        // partes y la nota de las capturas (D382, D386).
        let _addon = notchi_core::addon::scoped(true);
        // Su nombre no se traduce.
        let mut g = with_rusty_as(shown, Section::Appearance, size, &Settings::default(), (true, true)).1;
        crate::paint_bench::dump(&g, &format!("ajustes-rusty-{tag}{mark}"));
        g.drawn.retain(|d| d.text != "Rusty Files");
        seen("Rusty Files".into(), g, Some(whole));
        let (_, mut g, _) = paint_guide_as(shown, SIZE, &Guide::Welcome(Step::Look), &Settings::default());
        crate::paint_bench::dump(&g, &format!("bienvenida-rusty-{tag}{mark}"));
        g.drawn.retain(|d| d.text != "Rusty Files");
        seen("Rusty Files, bienvenida".into(), g, Some(all));
    }

    /// Apariencia entera, con cristal o no en Rusty Files.
    fn rusty_appearance(size: (f32, f32), s: &Settings, live: (bool, bool)) -> (Vec<crate::gfx::Drawn>, Gfx) {
        with_rusty(Section::Appearance, size, s, live)
    }

    /// Una sección entera, con cristal o no en Rusty Files.
    fn with_rusty(section: Section, size: (f32, f32), s: &Settings, live: (bool, bool)) -> (Vec<crate::gfx::Drawn>, Gfx) {
        with_rusty_as(Shown::USUAL, section, size, s, live)
    }

    fn with_rusty_as(
        shown: Shown,
        section: Section,
        size: (f32, f32),
        s: &Settings,
        (glass, look): (bool, bool),
    ) -> (Vec<crate::gfx::Drawn>, Gfx) {
        let live = Live {
            rusty_glass: glass,
            rusty_look: look,
            ..Live::default()
        };
        let env = sections::Env { live: &live, ..bare_env() };
        let area = Rect::new(SIDEBAR_W, 0.0, size.0 - SIDEBAR_W, size.1);
        let mut ctl = Ctl::default();
        crate::paint_bench::paint_window_at(shown.zoom, (size.0, 6000.0), Input::default(), |ui| {
            ctl.begin(colors(shown.dark), 0.0, (size.0, 6000.0));
            sections::draw(ui, &mut ctl, area, 0.0, section, s, &env);
        })
    }

    #[test]
    fn notch_and_appearance_explain_the_smoked_glass_alike() {
        // Con el estilo que se pinta: siguiendo a un Rusty Files sin cristal
        // no hay nada que explicar, tampoco en Notch.
        use notchi_core::settings::Style;
        use notchi_core::settings_schema::GLASS_NEEDS_HIDING;
        let _addon = notchi_core::addon::scoped(true);
        for refused in [false, true] {
            let _no = notchi_core::capture::scoped(refused);
            for (follow, material, style, rusty, glass) in [
                (true, true, Style::Classic, true, true),
                (true, true, Style::Liquid, false, false),
                // Con el material propio, el cristal que se ve es el suyo (D481).
                (true, false, Style::Liquid, false, true),
                (true, false, Style::Classic, false, false),
                (false, true, Style::Classic, true, false),
                (false, true, Style::Liquid, false, true),
            ] {
                let mut s = Settings {
                    follow_rusty_skin: follow,
                    style,
                    ..Settings::default()
                };
                s.rusty.material = material;
                for section in [Section::Appearance, Section::Notch] {
                    let drawn = with_rusty(section, SIZE, &s, (rusty, true)).0;
                    let told = drawn.iter().filter(|d| d.text == *GLASS_NEEDS_HIDING).count();
                    assert_eq!(told, usize::from(refused && glass), "{section:?} {follow} {material} {style:?}");
                }
            }
        }
    }

    #[test]
    fn the_parts_of_rusty_files_show_only_while_it_is_followed() {
        use notchi_core::settings_schema::GLASS_NEEDS_HIDING;
        let has = |s: &Settings, glass: bool| {
            let drawn = rusty_appearance(SIZE, s, (glass, true)).0;
            let any = |t: &str| drawn.iter().any(|d| d.text == t);
            assert_eq!(any(notchi_core::t!("Font")), any(notchi_core::t!("Text size")));
            assert_eq!(any(notchi_core::t!("Font")), any(notchi_core::t!("Material")));
            (any("Rusty Files"), any(notchi_core::t!("Font")), any(&GLASS_NEEDS_HIDING))
        };
        let follow = |on: bool| Settings {
            follow_rusty_skin: on,
            ..Settings::default()
        };
        assert_eq!(has(&follow(true), true), (false, false, false), "suelto, nada");
        let _addon = notchi_core::addon::scoped(true);
        assert_eq!(has(&follow(false), true), (true, false, false), "con otro estilo, solo la baldosa");
        assert_eq!(has(&follow(true), false), (true, true, false));
        assert_eq!(has(&follow(true), true), (true, true, false), "se ve el cristal (D420)");
        let _no = notchi_core::capture::scoped(true);
        assert_eq!(has(&follow(true), true), (true, true, true));
        let hidden = Settings {
            hide_in_capture: true,
            ..follow(true)
        };
        assert_eq!(has(&hidden, true), (true, true, false), "ya se ve el cristal");
        // Un Rusty Files sin `look.json` no dice su letra ni su tamaño (D382).
        let old = rusty_appearance(SIZE, &follow(true), (false, false)).0;
        let any = |t: &str| old.iter().any(|d| d.text == t);
        assert!(any(notchi_core::t!("Accent")) && !any(notchi_core::t!("Font")) && !any(notchi_core::t!("Text size")));
        assert!(any(notchi_core::t!("Material")));
    }

    #[test]
    fn the_default_profile_of_the_window_brings_back_the_material() {
        use notchi_core::profiles::Profile;
        let _addon = notchi_core::addon::scoped(true);
        let mut s = Settings::default();
        s.choose_own_style(notchi_core::settings::Style::Smoke);
        let input = Input {
            clicked: Some((wid_n("set.profile", 0), MouseButton::Left)),
            ..Input::default()
        };
        let area = Rect::new(SIDEBAR_W, 0.0, SIZE.0 - SIDEBAR_W, 6000.0);
        let (mut ctl, mut out) = (Ctl::default(), None);
        crate::paint_bench::paint_with(SIZE.0 as i32, 6000, input, |ui| {
            ctl.begin(colors(false), 0.0, (SIZE.0, 6000.0));
            out = sections::draw(ui, &mut ctl, area, 0.0, Section::Rules, &s, &bare_env()).0;
        });
        let back = out.expect("Usar sale: no está en uso");
        assert!(back.follows_rusty_material() && Profile::Notchi.in_use(&back));
    }

    #[test]
    fn the_window_says_who_paints_the_notch_and_how_to_go_back() {
        use notchi_core::settings::Style;
        let _addon = notchi_core::addon::scoped(true);
        let press = |s: &Settings, id: Option<WidgetId>| {
            let input = Input {
                clicked: id.map(|id| (id, MouseButton::Left)),
                ..Input::default()
            };
            let live = Live {
                rusty_look: true,
                ..Live::default()
            };
            let env = sections::Env { live: &live, ..bare_env() };
            let area = Rect::new(SIDEBAR_W, 0.0, SIZE.0 - SIDEBAR_W, 3000.0);
            let (mut ctl, mut out) = (Ctl::default(), None);
            let (drawn, _) = crate::paint_bench::paint_with(SIZE.0 as i32, 6000, input, |ui| {
                ctl.begin(colors(false), 0.0, (SIZE.0, 6000.0));
                out = sections::draw(ui, &mut ctl, area, 0.0, Section::Appearance, s, &env).0;
            });
            let text: Vec<String> = drawn.into_iter().map(|d| d.text).collect();
            (out.unwrap_or_else(|| s.clone()), text)
        };
        let s = Settings::default();
        let own = notchi_core::t!("The notch's background is your own style; the rest still follows Rusty Files. Choose Rusty Files to use its background again, or turn everything off below to stop following it.");
        let (same, text) = press(&s, None);
        assert_eq!(same, s);
        assert!(!text.iter().any(|t| t == own));
        // Un estilo suyo apaga el material y nada más.
        let (mine, _) = press(&s, Some(wid_n("set.style", 2)));
        assert!(mine.style == Style::Frost && mine.follows_rusty() && !mine.rusty.material);
        assert!(mine.rusty.accent && mine.rusty.font && mine.rusty.text_size);
        let text = press(&mine, None).1;
        assert!(text.iter().any(|t| t == own), "dice cuál manda");
        for part in [notchi_core::t!("Material"), notchi_core::t!("Font")] {
            assert!(text.iter().any(|t| t == part), "{part} sigue ahí");
        }
        // Y la baldosa, o su interruptor, lo devuelven.
        for id in [wid("set.style.rusty"), wid("set.rusty.material")] {
            let back = press(&mine, Some(id)).0;
            assert!(back.follows_rusty_material() && back.style == Style::Frost);
        }
        // Todos los estilos se pueden elegir mientras se sigue.
        for i in 0..5 {
            assert!(!press(&s, Some(wid_n("set.style", i))).0.follows_rusty_material(), "{i}");
        }
    }

    /// Los ajustes tras pulsar `id` en Apariencia, o como estaban, y lo que
    /// se pinta antes de "Editar la skin".
    fn press_in_appearance(s: &Settings, id: Option<WidgetId>) -> (Settings, Vec<String>) {
        let area = Rect::new(SIDEBAR_W, 0.0, SIZE.0 - SIDEBAR_W, 3000.0);
        let input = Input {
            clicked: id.map(|id| (id, MouseButton::Left)),
            ..Input::default()
        };
        let mut ctl = Ctl::default();
        let mut out = None;
        let (drawn, _) = crate::paint_bench::paint_with(SIZE.0 as i32, 3000, input, |ui| {
            ctl.begin(colors(false), 0.0, (SIZE.0, 3000.0));
            out = sections::draw(ui, &mut ctl, area, 0.0, Section::Appearance, s, &bare_env()).0;
        });
        let edit = drawn.iter().find(|d| d.text == notchi_core::t!("Edit the skin")).unwrap().rect.y;
        let above = drawn.iter().filter(|d| d.rect.y < edit).map(|d| d.text.clone()).collect();
        (out.unwrap_or_else(|| s.clone()), above)
    }

    #[test]
    fn every_style_can_be_hidden_in_captures_from_appearance() {
        // D222: con cualquier estilo, y elegir uno no la cambia.
        use notchi_core::settings::Style;
        use notchi_core::settings_schema::GLASS_NEEDS_HIDING;
        for style in [Style::Classic, Style::Smoke, Style::Frost, Style::Liquid, Style::Light] {
            let s = Settings {
                style,
                ..Settings::default()
            };
            let (same, above) = press_in_appearance(&s, None);
            assert_eq!(same, s);
            assert!(above.iter().any(|t| t == notchi_core::t!("Hide in screenshots")), "{style:?}");
            assert!(!above.iter().any(|t| *t == *GLASS_NEEDS_HIDING), "{style:?}");
            let hidden = press_in_appearance(&s, Some(wid("set.link.capture"))).0;
            let want = Settings {
                hide_in_capture: true,
                ..s.clone()
            };
            assert_eq!(hidden, want, "{style:?}");
            assert_eq!(press_in_appearance(&want, Some(wid("set.link.capture"))).0, s, "y se quita");
            // Donde Windows no deja las dos cosas, el cristal lo dice (D386).
            let _no = notchi_core::capture::scoped(true);
            let told = |s: &Settings| press_in_appearance(s, None).1.iter().any(|t| *t == *GLASS_NEEDS_HIDING);
            assert_eq!((told(&s), told(&want)), (style.is_glass(), false), "{style:?}");
        }
        let liquid = press_in_appearance(&Settings::default(), Some(wid_n("set.style", 3))).0;
        assert_eq!((liquid.style, liquid.hide_in_capture), (Style::Liquid, false));
    }

    #[test]
    fn no_text_of_the_window_is_cut() {
        // Ningún título, explicación, valor ni botón acaba en "…", en ningún
        // idioma.
        use crate::paint_bench::{langs, problems, report};
        let mut bad = Vec::new();
        for lang in langs() {
            tour(lang, &mut |name, g, room| {
                bad.extend(problems(&format!("{} {name}", lang.tag()), &g.drawn, room));
            });
        }
        report(bad.into_iter());
    }

    /// La ventana entera en oscuro y con el texto más grande, y las novedades
    /// igual: solo con `NOTCHI_DUMP`. En claro y al 100 % ya la dejan los
    /// demás, en todos los idiomas.
    #[test]
    fn every_dump_of_the_window_dark_and_bigger() {
        use notchi_core::i18n::Lang;
        if !crate::paint_bench::dumping() {
            return;
        }
        let arabic = crate::paint_bench::turned_pair()[1];
        for (lang, dark, zoom) in [
            (Lang::ES, true, 1.0),
            (Lang::ES, false, 1.25),
            (Lang::ES, false, 1.5),
            (Lang::ES, true, 1.5),
            (arabic, true, 1.25),
        ] {
            let shown = Shown { dark, zoom };
            tour_as(shown, lang, &mut |_, _, _| {});
            let _l = notchi_core::i18n::scoped(lang);
            for (i, screen) in news_screens().iter().enumerate() {
                let (_, g, _) = paint_guide_as(shown, SIZE, screen, &Settings::default());
                crate::paint_bench::dump(&g, &format!("novedades-tour-{}-{}{}", i + 1, lang.tag(), shown.mark()));
            }
        }
    }

    /// Una lista abierta (corta y larga, con el puntero en una opción o no), un
    /// campo con el foco, el foco del teclado y el buscador: solo con
    /// `NOTCHI_DUMP`.
    #[test]
    fn every_dump_of_an_open_list_and_a_focused_field() {
        use crate::paint_bench::{dump, dumping, paint_window_at};
        if !dumping() {
            return;
        }
        let _es = notchi_core::i18n::scoped(notchi_core::i18n::Lang::ES);
        let mut s = everything_on();
        s.counters[0].name = "Café".into();
        let size = (SIZE.0 - 16.0, 2400.0);
        let area = Rect::new(SIDEBAR_W, 0.0, size.0 - SIDEBAR_W, size.1);
        for (dark, zoom) in [(false, 1.0), (true, 1.0), (false, 1.25), (true, 1.5)] {
            let shown = Shown { dark, zoom };
            let mark = shown.mark();
            let page = |ctl: &mut Ctl, section, input: Input| {
                let (_, g) = paint_window_at(zoom, size, input, |ui| {
                    let c = colors(dark);
                    ui.c.fill_rect(Rect::new(0.0, 0.0, size.0, size.1), c.window);
                    ctl.begin(c, 0.0, size);
                    sections::draw(ui, ctl, area, 0.0, section, &s, &bare_env());
                    ctl.finish(ui);
                });
                g
            };
            for (name, id) in [("corta", wid("set.time_format")), ("larga", wid("set.fmt.region"))] {
                let mut ctl = Ctl::default();
                let click = Input {
                    clicked: Some((id, MouseButton::Left)),
                    ..Input::default()
                };
                page(&mut ctl, Section::Language, click);
                assert!(ctl.menu_open(), "{name}: no se abrió");
                let g = page(&mut ctl, Section::Language, Input::default());
                dump(&g, &format!("lista-abierta-{name}{mark}"));
                // Las últimas zonas son las opciones: el puntero, en la penúltima.
                let over = Input {
                    mouse: Some(g.zones[g.zones.len() - 2].rect.center()).into(),
                    ..Input::default()
                };
                let g = page(&mut ctl, Section::Language, over);
                dump(&g, &format!("lista-abierta-{name}-encima{mark}"));
            }
            // El nombre del contador 7, como lo identifica su sección.
            let mut typing = Input::default();
            typing.focus_field(wid_n("set.counter.row", 7 << 8), "Café", notchi_core::counter::NAME_MAX);
            let g = page(&mut Ctl::default(), Section::Water, typing);
            dump(&g, &format!("campo-con-foco{mark}"));
            let mut ctl = Ctl::default();
            page(&mut ctl, Section::Water, Input::default());
            ctl.move_focus(false);
            let g = page(&mut ctl, Section::Water, Input::default());
            dump(&g, &format!("foco-del-teclado{mark}"));
            let mut typing = Input::default();
            typing.focus_field(search_id(), "agua", SEARCH_MAX);
            let window = (size.0, SIZE.1);
            let (_, g) = paint_window_at(zoom, window, typing, |ui| {
                let mut query = "agua".to_string();
                let bar = Sidebar::new();
                draw_window(ui, colors(dark), window, &bar, 0.0, false, Section::General, true, &mut query);
            });
            dump(&g, &format!("buscador-con-foco{mark}"));
        }
    }

    #[test]
    fn every_page_of_the_window_is_the_mirror_of_the_other() {
        // Los textos, los controles, los iconos y las zonas de clic, uno a
        // uno; y las novedades, con sus muestras del notch.
        use crate::paint_bench::{report, turned_pair, unmirrored, Boxes};
        crate::clock::stop();
        let [straight, turned] = turned_pair().map(|l| {
            let mut all = Vec::new();
            tour(l, &mut |name, g, _| {
                let w = g.pixels().0 as f32;
                all.push((name, Boxes::of(&g), w));
            });
            let _l = notchi_core::i18n::scoped(l);
            for (n, screen) in news_screens().iter().enumerate() {
                let (_, g, _) = paint_guide_in(SIZE, screen, &Settings::default(), false);
                all.push((format!("novedades {}", n + 1), Boxes::of(&g), SIZE.0));
            }
            all
        });
        assert_eq!(straight.len(), turned.len());
        let mut kept = 0;
        let mut bad = Vec::new();
        for ((name, a, w), (_, b, _)) in straight.iter().zip(&turned) {
            kept += b.upright.len();
            bad.extend(unmirrored(name, a, b, *w));
        }
        // Los notch cerrados de muestra, con sus lados en su sitio.
        assert!(kept > 4, "{kept}");
        report(bad.into_iter());
    }

    /// La ventana de verdad, sin enseñarla.
    pub fn hidden_window() -> SettingsWindow {
        crate::window::register_quiet_classes();
        let work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        let monitor = MonitorInfo {
            handle: 0,
            rect: work,
            work,
            dpi: 96,
        };
        SettingsWindow::create(&monitor, true, 1.0).expect("ventana")
    }

    #[test]
    fn the_window_follows_the_look_of_rusty_files_while_open() {
        use notchi_core::rusty_look::{paint, RustyLook};
        let folder = std::env::temp_dir().join(format!("notchi-window-look-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("look.json");
        crate::rusty::pin(Some(file.clone()));
        let mut w = hidden_window();
        let s = Settings {
            follow_rusty_skin: true,
            ..Settings::default()
        };
        for bytes in [
            &include_bytes!("../../../core/tests/look/black.json")[..],
            &include_bytes!("../../../core/tests/look/light-mica.json")[..],
        ] {
            std::fs::write(&file, bytes).unwrap();
            assert!(crate::rusty::reread());
            let l = RustyLook::parse(bytes).unwrap();
            let p = paint(&s, None, Some(&l), None);
            w.set_look(&p);
            // Sus colores; el de la ventana, con su alfa si Windows pinta el
            // material (D485).
            let mut now = *w.followed.unwrap();
            if w.frame.backdrop != 0 {
                assert_eq!(Some(now.window), p.window_veil);
                now.window = p.windows.unwrap().window;
            }
            assert_eq!((w.dark, Some(now)), (l.theme.is_dark(), p.windows));
            // Los mismos colores no se guardan dos veces.
            let before = w.followed.unwrap();
            w.set_look(&p);
            assert!(std::ptr::eq(before, w.followed.unwrap()));
            // Sin seguirlo, el lado de Rusty Files con los colores de Notchi.
            w.set_look(&paint(&Settings::default(), None, Some(&l), None));
            assert_eq!((w.dark, w.followed), (l.theme.is_dark(), None));
        }
        crate::rusty::pin(None);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_window_takes_the_material_of_rusty_files_and_gives_it_back() {
        use notchi_core::rusty_look::{paint, RustyLook};
        let folder = std::env::temp_dir().join(format!("notchi-window-material-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("look.json");
        crate::rusty::pin(Some(file.clone()));
        let mut w = hidden_window();
        let s = Settings {
            follow_rusty_skin: true,
            ..Settings::default()
        };
        let look = |material: &str| {
            let v = serde_json::json!({"theme": "dark", "material": material, "colors": {"window": "#20202066", "text": "#FFFFFF"}});
            // El lado de la ventana sale del archivo que hay.
            std::fs::write(&file, v.to_string()).unwrap();
            assert!(crate::rusty::reread());
            RustyLook::parse(v.to_string().as_bytes()).unwrap()
        };
        // El alfa de una esquina de lo pintado: lo que deja ver la ventana.
        let corner = |w: &mut SettingsWindow| {
            w.paint(&Settings::default(), 0.0);
            w.gfx.pixels().2[3]
        };
        assert_eq!((w.frame, corner(&mut w)), (Frame::PLAIN, 255));
        let mut kinds = Vec::new();
        for (material, kind) in [("mica", 2), ("mica_alt", 4), ("acrylic", 3), ("glass", 3), ("solid", 0)] {
            w.set_look(&paint(&s, None, Some(&look(material)), None));
            let through = w.frame.backdrop != 0;
            // Un Windows que no lo pinte la deja opaca, no transparente.
            assert!(w.frame.backdrop == kind || !through, "{material}: {:?}", w.frame);
            let alpha = corner(&mut w);
            assert_eq!(alpha, if through { 0x66 } else { 255 }, "{material}");
            // Los mismos colores con otro material también cambian la ventana.
            kinds.push(w.frame);
            if !through {
                assert_eq!((w.frame.caption, w.frame.text), (0x202020, 0xFFFFFF), "{material}: su barra");
            }
            // Las tarjetas siguen opacas.
            assert_eq!(w.followed.unwrap().card.a, 1.0);
        }
        if kinds[0].backdrop != 0 {
            assert!(kinds[0] != kinds[1] && kinds[1] != kinds[2], "{kinds:?}");
        }
        // Con el material apagado, sus colores y opaca; sin seguirlo, la de
        // siempre.
        let mut off = s.clone();
        off.rusty.material = false;
        let acrylic = look("acrylic");
        w.set_look(&paint(&off, None, Some(&acrylic), None));
        assert_eq!((w.frame.backdrop, corner(&mut w)), (0, 255));
        w.set_look(&paint(&Settings::legacy(), None, Some(&acrylic), None));
        assert_eq!((w.frame, w.followed), (Frame::PLAIN, None));
        assert_eq!(corner(&mut w), 255);
        crate::rusty::pin(None);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_text_size_of_rusty_files_grows_the_open_window_and_back() {
        let rect = |w: &SettingsWindow| {
            let mut r = RECT::default();
            // SAFETY: la ventana es de la prueba y `r`, de esta función.
            unsafe { GetWindowRect(w.hwnd, &mut r) }.unwrap();
            (r.left, r.top, r.right - r.left, r.bottom - r.top)
        };
        let mut w = hidden_window();
        // SAFETY: solo la quita de los bordes, sin enseñarla.
        unsafe { SetWindowPos(w.hwnd, None, 40, 20, 480, 360, SWP_NOZORDER | SWP_NOACTIVATE) }.unwrap();
        let (was, scale) = (rect(&w), w.gfx.scale());
        // SAFETY: solo pregunta.
        let front = unsafe { GetForegroundWindow() };
        for _ in 0..10 {
            w.set_zoom(1.125);
            let now = rect(&w);
            assert!((w.gfx.scale() - scale * 1.125).abs() < 1e-4);
            assert_eq!((now.2, now.3), (540, 405));
            assert!((now.0 - 10).abs() <= 6 && now.1 >= 0, "alrededor de su centro: {now:?}");
            w.set_zoom(1.0);
        }
        let now = rect(&w);
        assert_eq!((now.2, now.3), (was.2, was.3), "vuelve a su tamaño");
        assert!((w.gfx.scale() - scale).abs() < 1e-4);
        assert!(!unsafe { IsWindowVisible(w.hwnd) }.as_bool());
        // SAFETY: solo pregunta.
        assert_ne!(unsafe { GetForegroundWindow() }, w.hwnd, "sin tomar el foco ({front:?})");
    }

    #[test]
    fn closing_the_news_brings_the_welcome_once_in_the_same_window() {
        // D320 y D490: las novedades que salieron solas, pasadas enteras hasta
        // Terminar o cerradas a medias con Saltar, Escape o la ✕ (o desde la
        // barra de tareas), pasan a la bienvenida en la misma ventana. Cerrarla
        // a medias la cierra ya.
        let old = r#"{"settings_version":6,"scale":1.3,"style":"Smoke","autostart":false,"language":"fr-FR","lyrics_online":false}"#;
        let mine: Settings = serde_json::from_str(old).unwrap();
        let done = Settings {
            welcome_done: true,
            ..mine.clone()
        };
        let mut win = hidden_window();
        // Cada forma de pedir que se cierre; `true`, si se pidió.
        let press = |win: &mut SettingsWindow, s: &Settings, n: u64| {
            win.input.clicked = Some((wid_n("guide.button", n), MouseButton::Left));
            assert!(win.paint(s, 0.0).is_none(), "ningún botón cambia un ajuste");
            win.take_close()
        };
        let whole = |win: &mut SettingsWindow, s: &Settings| {
            for _ in 1..first_tour().place().1 {
                assert!(!press(win, s, 0) && win.showing_news(), "Continuar no cierra");
            }
            press(win, s, 0)
        };
        let skip = |win: &mut SettingsWindow, s: &Settings| !press(win, s, 0) && press(win, s, 1);
        let escape = |win: &mut SettingsWindow, _: &Settings| win.handle(WM_KEYDOWN, WPARAM(0x1B), LPARAM(0)).1;
        let cross = |win: &mut SettingsWindow, _: &Settings| win.handle(WM_CLOSE, WPARAM(0), LPARAM(0)).1;
        type Ask<'a> = &'a dyn Fn(&mut SettingsWindow, &Settings) -> bool;
        let ways: [Ask; 4] = [&whole, &skip, &escape, &cross];
        for ask in ways {
            win.show_guide(first_news());
            win.set_welcome_after(true);
            for _ in 0..3 {
                win.paint(&mine, 0.0);
                assert!(win.showing_news() && !win.take_close(), "sin cerrarlas no pasa nada");
            }
            assert!(ask(&mut win, &mine));
            assert!(win.take_welcome(&mine), "toca la bienvenida");
            // Lo que hace entonces `App::open_welcome`.
            win.show_guide(Guide::Welcome(Step::Hello));
            assert!(win.paint(&done, 0.0).is_none());
            assert_eq!(win.guide, Some(Guide::Welcome(Step::Hello)));
            // El Escape que cerró las novedades, aún pulsado, no se la lleva.
            for _ in 0..3 {
                assert!(!win.handle(WM_KEYDOWN, WPARAM(0x1B), LPARAM(KEY_REPEATED)).1);
            }
            // A medias: se cierra, y no vuelve aunque no constara como hecha.
            assert!(escape(&mut win, &done));
            assert!(!win.take_welcome(&done) && !win.take_welcome(&mine));
        }
        // Hecha entretanto desde General, no se repite.
        win.show_guide(first_news());
        win.set_welcome_after(true);
        assert!(!win.take_welcome(&done));
        // Abiertas a mano desde Acerca de, no la traen: nadie la pidió.
        win.show_section(Section::About);
        win.guide_act(GuideAct::News, &mut mine.clone());
        assert!(win.showing_news() && escape(&mut win, &mine));
        assert!(!win.take_welcome(&mine));
        // De las novedades a una sección (desde el notch o la bandeja), y
        // cerrar ahí: también toca.
        win.show_guide(first_news());
        win.set_welcome_after(true);
        win.show_section(Section::Music);
        win.paint(&mine, 0.0);
        assert!(!win.guiding() && cross(&mut win, &mine) && win.take_welcome(&mine));
    }

    /// Por qué pantalla van las novedades de `win`.
    fn news_at(win: &SettingsWindow) -> Option<usize> {
        match &win.guide {
            Some(Guide::News(tour)) => Some(tour.place().0),
            _ => None,
        }
    }

    #[test]
    fn the_keys_go_through_the_news_like_their_buttons() {
        // D490: Enter y la flecha hacia delante pasan a la siguiente; la de
        // atrás vuelve; Enter en la última cierra. Al revés en los idiomas de
        // derecha a izquierda.
        let s = Settings::default();
        let mut win = hidden_window();
        const ENTER: usize = 0x0D;
        let press = |win: &mut SettingsWindow, vk: usize, held: isize| {
            assert!(win.handle(WM_KEYDOWN, WPARAM(vk), LPARAM(held)).0.is_some());
            assert!(win.paint(&s, 0.0).is_none());
            win.take_close()
        };
        for (tag, on, back) in [("es-ES", 0x27, 0x25), ("ar-SA", 0x25, 0x27)] {
            let _l = notchi_core::i18n::scoped(notchi_core::i18n::Lang::from_tag(tag).unwrap());
            win.show_guide(first_news());
            win.paint(&s, 0.0);
            press(&mut win, back, 0);
            assert_eq!(news_at(&win), Some(1), "{tag}: antes de la primera no hay nada");
            press(&mut win, on, 0);
            press(&mut win, ENTER, 0);
            assert_eq!(news_at(&win), Some(3), "{tag}");
            press(&mut win, back, 0);
            assert_eq!(news_at(&win), Some(2), "{tag}");
            // Dejarla pulsada no las pasa de largo.
            for vk in [ENTER, on, back] {
                press(&mut win, vk, KEY_REPEATED);
                assert_eq!(news_at(&win), Some(2), "{tag}");
            }
            let total = first_tour().place().1;
            for _ in 0..total + 3 {
                assert!(!press(&mut win, on, 0), "{tag}: la flecha no cierra");
            }
            assert_eq!(news_at(&win), Some(total), "{tag}");
            assert!(!press(&mut win, ENTER, KEY_REPEATED) && press(&mut win, ENTER, 0), "{tag}");
        }
        // Escape cierra, también una sola vez por pulsación.
        win.show_guide(first_news());
        win.paint(&s, 0.0);
        assert!(!win.handle(WM_KEYDOWN, WPARAM(0x1B), LPARAM(KEY_REPEATED)).1);
        assert!(win.handle(WM_KEYDOWN, WPARAM(0x1B), LPARAM(0)).1);
        // Con un control enfocado, la tecla es suya.
        win.show_guide(first_news());
        win.paint(&s, 0.0);
        press(&mut win, 0x09, 0);
        assert!(win.ctl.has_focus());
        press(&mut win, 0x27, 0);
        assert_eq!(news_at(&win), Some(1));
        // El tabulador: Continuar y Saltar.
        win.show_guide(first_news());
        win.paint(&s, 0.0);
        for _ in 0..2 {
            assert!(!press(&mut win, 0x09, 0));
        }
        assert!(press(&mut win, ENTER, 0), "Saltar cierra");
        assert_eq!(news_at(&win), Some(1));
    }

    #[test]
    fn the_keys_go_through_the_welcome_like_its_buttons() {
        // D524: como en las novedades. Las flechas no la cierran ni la sacan a
        // las secciones, y pasar de los permisos con el teclado cuenta igual
        // que con Siguiente.
        const ENTER: usize = 0x0D;
        let mut win = hidden_window();
        let press = |win: &mut SettingsWindow, s: &mut Settings, vk: usize, held: isize| {
            assert!(win.handle(WM_KEYDOWN, WPARAM(vk), LPARAM(held)).0.is_some());
            if let Some(new) = win.paint(s, 0.0) {
                *s = new;
            }
            (win.guide.clone(), win.take_close())
        };
        let at = |step: Step| (Some(Guide::Welcome(step)), false);
        for (tag, on, back) in [("es-ES", 0x27, 0x25), ("ar-SA", 0x25, 0x27)] {
            let _l = notchi_core::i18n::scoped(notchi_core::i18n::Lang::from_tag(tag).unwrap());
            let mut s = Settings::default();
            let was = s.clone();
            win.show_guide(Guide::Welcome(Step::Hello));
            win.paint(&s, 0.0);
            assert_eq!(press(&mut win, &mut s, back, 0), at(Step::Hello), "{tag}");
            assert_eq!(press(&mut win, &mut s, ENTER, 0), at(Step::Look), "{tag}");
            assert_eq!(press(&mut win, &mut s, on, 0), at(Step::Pages), "{tag}");
            assert_eq!(press(&mut win, &mut s, back, 0), at(Step::Look), "{tag}");
            // Dejarla pulsada no los pasa de largo.
            for vk in [ENTER, on, back] {
                assert_eq!(press(&mut win, &mut s, vk, KEY_REPEATED), at(Step::Look), "{tag}");
            }
            press(&mut win, &mut s, on, 0);
            assert_eq!(press(&mut win, &mut s, on, 0), at(Step::Permissions), "{tag}");
            assert!(!s.autostart_asked, "{tag}");
            for _ in 0..3 {
                assert_eq!(press(&mut win, &mut s, on, 0), at(Step::Done), "{tag}: la flecha no cierra");
            }
            assert_eq!(notchi_core::settings_edit::changed_keys(&was, &s), ["autostart_asked"], "{tag}");
            assert_eq!(press(&mut win, &mut s, ENTER, KEY_REPEATED), at(Step::Done), "{tag}");
            assert!(press(&mut win, &mut s, ENTER, 0).1, "{tag}: Enter en el último es Terminar");
        }
        // Con un control enfocado, la tecla es suya.
        let mut s = Settings::default();
        win.show_guide(Guide::Welcome(Step::Hello));
        win.paint(&s, 0.0);
        press(&mut win, &mut s, 0x09, 0);
        assert!(win.ctl.has_focus());
        assert_eq!(press(&mut win, &mut s, 0x27, 0).0, Some(Guide::Welcome(Step::Hello)));
    }

    #[test]
    fn the_buttons_go_through_the_news_and_back() {
        let s = Settings::default();
        let mut win = hidden_window();
        win.show_guide(first_news());
        let press = |win: &mut SettingsWindow, n: u64| {
            win.paint(&s, 0.0);
            win.scroll = 30.0;
            win.input.clicked = Some((wid_n("guide.button", n), MouseButton::Left));
            win.paint(&s, 0.0);
            assert!(!win.take_close());
            (news_at(win).unwrap(), win.scroll)
        };
        // Cada pantalla, desde arriba.
        assert_eq!(press(&mut win, 0), (2, 0.0));
        assert_eq!(press(&mut win, 0), (3, 0.0));
        assert_eq!(press(&mut win, 2), (2, 0.0));
        // Abrirlas otra vez empieza por la primera.
        win.show_guide(first_news());
        assert_eq!(news_at(&win), Some(1));
    }

    #[test]
    fn the_news_of_clicking_the_song_show_a_song() {
        let (drawn, _, _) = paint_guide(&news_screens()[10], &Settings::default(), false);
        let has = |t: &str| drawn.iter().any(|d| d.text == t);
        assert!(has(notchi_core::closed_formats::SAMPLE_SONG.get()) && !has("No suena nada"));
    }

    #[test]
    fn the_screen_of_rusty_files_is_only_for_its_addon() {
        let sheet = since(RELEASES, "0.2.0", "0.3.0");
        for (addon, total) in [(true, 13), (false, 12)] {
            let _on = notchi_core::addon::scoped(addon);
            let Guide::News(tour) = Guide::news(&sheet) else { unreachable!() };
            assert_eq!(tour.place(), (1, total));
        }
    }

    #[test]
    fn going_through_the_welcome_changes_no_setting_there_was() {
        // D320: quien actualiza la recorre con Siguiente y sus ajustes siguen
        // como estaban, también lo que pregunta El aspecto (D222, D461).
        let old = r#"{"settings_version":6,"scale":1.3,"style":"Smoke","autostart":false,"language":"fr-FR","lyrics_online":false}"#;
        let old: Settings = serde_json::from_str(old).unwrap();
        for (hidden, cover) in [(false, true), (true, false), (true, true), (false, false)] {
            let mut before = old.clone();
            before.hide_in_capture = hidden;
            before.closed.cover = cover;
            let mut mine = before.clone();
            let mut win = hidden_window();
            win.show_guide(Guide::Welcome(Step::Hello));
            for next in &Step::ALL[1..] {
                win.paint(&mine, 0.0);
                win.input.clicked = Some((wid_n("guide.button", 0), MouseButton::Left));
                if let Some(new) = win.paint(&mine, 0.0) {
                    mine = new;
                }
                assert_eq!(win.guide, Some(Guide::Welcome(*next)));
            }
            assert!(win.paint(&mine, 0.0).is_none());
            assert_eq!(notchi_core::settings_edit::changed_keys(&before, &mine), ["autostart_asked"]);
        }
    }

    #[test]
    fn the_autostart_switch_gives_its_order_wherever_it_is() {
        // El caso de un usuario de la 0.2.0: como complemento, lo guardado dice
        // sí, la clave Run está vacía y la ventana lo enseña apagado (D182).
        use notchi_core::addon::autostart_edit;
        let mut win = hidden_window();
        let click = |win: &mut SettingsWindow, s: &Settings, id: WidgetId| {
            // Dos pintados antes, para que el sitio de cada fila ya se sepa.
            for _ in 0..2 {
                assert!(win.paint(s, 0.0).is_none(), "pintar no cambia nada");
            }
            win.input.clicked = Some((id, MouseButton::Left));
            win.paint(s, 0.0)
        };
        for (shown, saved) in [(false, true), (true, false), (false, false), (true, true)] {
            let s = Settings {
                autostart: shown,
                ..Settings::default()
            };
            for place in ["General", "Todos los ajustes", "el buscador", "la bienvenida"] {
                win.guide = None;
                win.query.clear();
                win.show_section(Section::General);
                match place {
                    "Todos los ajustes" => {
                        win.show_section(Section::Advanced);
                        win.ctl.all_filter = "autostart".into();
                        // Puede quedar bajo el borde: se baja hasta ella.
                        win.ctl.reveal = Some("set.autostart");
                    }
                    // Un resultado lleva a su fila, sin tocarla.
                    "el buscador" => {
                        win.show_section(Section::About);
                        win.query = "autostart".into();
                        assert!(click(&mut win, &s, wid_n("set.search.hit", 0)).is_none());
                        assert_eq!((win.section, win.query.as_str()), (Section::General, ""));
                    }
                    "la bienvenida" => win.show_guide(Guide::Welcome(Step::Permissions)),
                    _ => {}
                }
                let new = click(&mut win, &s, wid("set.autostart")).unwrap_or_else(|| panic!("{place}: no hizo nada"));
                let order = autostart_edit(shown, new.autostart, saved);
                assert_eq!(order, (!shown, Some(!shown)), "{place}: enseñado {shown}, guardado {saved}");
            }
            // Restablecer y pasar de paso no son tocarlo: ni orden ni cambio.
            win.guide = None;
            win.show_section(Section::General);
            let quiet = |new: Option<Settings>, what: &str| {
                let edited = new.map_or(shown, |n| n.autostart);
                assert_eq!(autostart_edit(shown, edited, saved), (saved, None), "{what}");
            };
            let new = click(&mut win, &s, wid("set.reset_section"));
            quiet(new, "restablecer la sección");
            win.show_guide(Guide::Welcome(Step::Permissions));
            let new = click(&mut win, &s, wid_n("guide.button", 0));
            assert!(new.as_ref().is_some_and(|n| n.autostart_asked));
            quiet(new, "seguir en la bienvenida");
        }
    }

    #[test]
    fn a_refused_autostart_says_so_until_it_is_allowed() {
        let mut win = hidden_window();
        let line = crate::activities::autostart_refused_line();
        let s = Settings::default();
        win.paint(&s, 0.0);
        win.set_notice(line.clone(), None);
        win.paint(&s, 0.0);
        assert!(win.gfx.drawn.iter().any(|d| d.text == line));
        // El aviso de otra cosa no se quita por eso.
        win.drop_notice(&line);
        assert!(win.ctl.notice.is_none());
        win.set_notice("otro".into(), None);
        win.drop_notice(&line);
        assert!(win.ctl.notice.is_some());
    }

    #[test]
    fn a_click_lands_on_what_is_seen_there_whatever_the_frame() {
        // La ventana de verdad, sin enseñarla: se busca en lo pintado un punto
        // de la pantalla, Windows lo pasa a coordenadas de la ventana (las del
        // ratón, que con el marco del revés cuentan desde la derecha) y el
        // mensaje tiene que acabar en lo que se ve ahí. También al cambiar de
        // idioma con ella abierta.
        use windows::Win32::Graphics::Gdi::{ClientToScreen, GetDC, GetLayout, ReleaseDC, ScreenToClient, LAYOUT_RTL};
        let [straight, turned] = crate::paint_bench::turned_pair();
        let mut win = {
            let _l = notchi_core::i18n::scoped(straight);
            hidden_window()
        };
        let s = win.scale();
        let settings = Settings::default();
        for lang in [straight, turned, straight] {
            let _l = notchi_core::i18n::scoped(lang);
            win.show_section(Section::General);
            win.paint(&settings, 0.0);
            win.gfx.drawn.clear();
            win.paint(&settings, 0.0);
            assert_eq!(win.turned, lang.rtl());
            let w = win.gfx.pixels().0 as i32;
            unsafe {
                let dc = GetDC(win.hwnd);
                assert_eq!(GetLayout(dc) == LAYOUT_RTL.0, lang.rtl());
                ReleaseDC(win.hwnd, dc);
            }
            // El borde izquierdo de lo de dentro, en la pantalla.
            let corner = |x: i32| {
                let mut p = POINT { x, y: 0 };
                let _ = unsafe { ClientToScreen(win.hwnd, &mut p) };
                p
            };
            let (a, b) = (corner(0), corner(w));
            assert_eq!(b.x < a.x, lang.rtl(), "el origen, a la derecha");
            let left = a.x.min(b.x);
            // El mensaje que manda Windows con el ratón en ese punto.
            let message = |p: Point| {
                let mut at = POINT {
                    x: left + (p.x * s) as i32,
                    y: a.y + (p.y * s) as i32,
                };
                let _ = unsafe { ScreenToClient(win.hwnd, &mut at) };
                LPARAM(((at.y << 16) | (at.x & 0xffff)) as isize)
            };
            // Cada zona, en su centro y junto a sus dos bordes.
            for h in win.hits.clone() {
                for x in [h.rect.x + 2.0, h.rect.center().x, h.rect.right() - 2.0] {
                    let p = Point::new(x, h.rect.center().y);
                    let got = win.dip(message(p));
                    // Menos de un píxel: lo que se pierde al redondear.
                    assert!((got.x - p.x).abs() * s < 1.0 && (got.y - p.y).abs() * s < 1.0, "{p:?} {got:?}");
                }
            }
            // Y un clic en el rótulo de una sección, donde se lee.
            // Una con el rótulo distinto de todos: las letras de pega se repiten.
            let once = |t: &str| win.gfx.drawn.iter().filter(|d| d.text == t).count() == 1;
            let goal = *Section::visible()
                .iter()
                .find(|s| **s != Section::General && once(s.title()))
                .expect("una sección");
            let ink = win.gfx.drawn.iter().find(|d| d.text == goal.title()).unwrap().ink;
            assert_eq!(ink.center().x * s > w as f32 / 2.0, lang.rtl());
            let lp = message(ink.center());
            for m in [WM_MOUSEMOVE, WM_LBUTTONDOWN, WM_LBUTTONUP] {
                win.handle(m, WPARAM(0), lp);
            }
            win.paint(&settings, 0.0);
            assert!(win.section == goal, "{}: {:?}, no {goal:?}", lang.tag(), win.section);
        }
        unsafe {
            let _ = DestroyWindow(win.hwnd);
        }
    }

    #[test]
    fn the_window_is_copied_the_same_whatever_its_frame() {
        // Un contexto con el orden de una ventana del revés: sin deshacerlo,
        // `BitBlt` volcaría la imagen.
        use windows::Win32::Graphics::Gdi::*;
        let (_, g) = crate::paint_bench::paint(60, 20, |ui| {
            ui.c.fill_rect(Rect::new(0.0, 0.0, 60.0, 20.0), notchi_core::geom::palette::BLUE);
            ui.c.fill_rect(Rect::new(0.0, 0.0, 10.0, 20.0), notchi_core::geom::Color::white(1.0));
        });
        for turned in [false, true] {
            unsafe {
                let screen = GetDC(None);
                let dc = CreateCompatibleDC(screen);
                let bmp = CreateCompatibleBitmap(screen, 60, 20);
                ReleaseDC(None, screen);
                let old = SelectObject(dc, bmp);
                if turned {
                    SetLayout(dc, LAYOUT_RTL);
                }
                // Solo se pide repintar los 20 px de la izquierda de la pantalla.
                let part = if turned { (40, 60) } else { (0, 20) };
                let part = RECT {
                    left: part.0,
                    top: 0,
                    right: part.1,
                    bottom: 20,
                };
                g.blit_to(dc, part, turned);
                SetLayout(dc, DC_LAYOUT(0));
                let at = |x: i32| GetPixel(dc, x, 10).0 & 0xff_ffff;
                assert_eq!(at(0), 0xff_ffff, "{turned}");
                assert_eq!(at(9), 0xff_ffff, "{turned}");
                assert!(at(10) != 0xff_ffff && at(10) != 0 && at(19) == at(10), "{turned}");
                assert_eq!((at(20), at(59)), (0, 0), "{turned}: lo que no se pidió");
                SelectObject(dc, old);
                let _ = DeleteObject(bmp);
                let _ = DeleteDC(dc);
            }
        }
    }

    #[test]
    fn an_open_list_is_the_mirror_of_the_other_and_picks_what_is_pressed() {
        use crate::paint_bench::{paint_with, problems, report, turned_pair, unmirrored, Boxes};
        let size = (400.0, 700.0);
        let all = Rect::new(0.0, 0.0, size.0, size.1);
        let boxes = turned_pair().map(|lang| {
            let _l = notchi_core::i18n::scoped(lang);
            let labels: Vec<String> = (0..20).map(|i| notchi_core::tf!("Every {n}", n = i)).collect();
            let labels: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();
            let mut ctl = Ctl::default();
            let mut show = |click: Option<Point>, hits: &[Hit]| {
                let input = Input {
                    clicked: click.map(|p| (hits.iter().rev().find(|h| h.rect.contains(p)).unwrap().id, MouseButton::Left)),
                    mouse: click.into(),
                    ..Input::default()
                };
                let mut picked = None;
                let (drawn, mut g) = paint_with(size.0 as i32, size.1 as i32, input, |ui| {
                    let t = ui.facing(Area::Settings, all);
                    ctl.begin(colors(false), 0.0, size);
                    let slot = Rect::new(200.0, 20.0, 180.0, 30.0);
                    picked = controls::dropdown(ui, &mut ctl, 7, slot, &labels, 2);
                    ctl.finish(ui);
                    ui.unturn(t);
                });
                g.drawn = drawn;
                (g, picked)
            };
            let (g, _) = show(None, &[]);
            let button = g.zones[0].rect.center();
            show(Some(button), &g.zones);
            let (g, _) = show(None, &[]);
            crate::paint_bench::dump(&g, &format!("lista-{}", lang.tag()));
            assert!(g.drawn.len() > 5, "abierta");
            report(problems(&format!("{} lista", lang.tag()), &g.drawn[1..], Some(all)).into_iter());
            // Pulsada la quinta que se ve, donde se ve (la tercera es la elegida).
            let fifth = g.drawn[5].ink.center();
            show(Some(fifth), &g.zones);
            let want = labels.iter().position(|l| *l == g.drawn[5].text);
            assert!(want.is_some() && show(None, &[]).1 == want, "{want:?}");
            Boxes::of(&g)
        });
        report(unmirrored("lista", &boxes[0], &boxes[1], size.0).into_iter());
    }

    #[test]
    fn the_figure_of_every_slider_moves_with_its_knob() {
        // La cifra de la fila se pintaba con el valor guardado: no cambiaba
        // hasta soltar. Arrastrando a un sitio, su fila dice lo mismo que
        // tras soltar ahí.
        use notchi_core::settings::Style;
        use notchi_core::settings_schema::{entries, Control, Entry, Label};
        let _es = notchi_core::i18n::scoped(notchi_core::i18n::Lang::ES);
        let size = (640.0, 5000.0);
        let area = Rect::new(0.0, 0.0, size.0, size.1);
        // De "Todos los ajustes", solo las filas del tamaño, del cristal y de
        // la skin que diga el filtro.
        let page = |(section, filter): (Section, &str), s: &Settings, input: Input| {
            let mut ctl = Ctl::default();
            ctl.all_filter = filter.into();
            let mut new = None;
            let (drawn, g) = crate::paint_bench::paint_with(size.0 as i32, size.1 as i32, input, |ui| {
                ctl.begin(colors(false), 0.0, size);
                new = sections::draw(ui, &mut ctl, area, 0.0, section, s, &bare_env()).0;
            });
            (drawn, g.zones.clone(), new)
        };
        // Lo escrito en la fila de un control, a su izquierda.
        let row = |drawn: &[crate::gfx::Drawn], zone: Rect| -> Vec<String> {
            let near = |r: Rect| (r.center().y - zone.center().y).abs() < 32.0 && r.x < zone.x;
            drawn.iter().filter(|d| near(d.rect)).map(|d| d.text.clone()).collect()
        };
        let sliders: Vec<&Entry> = entries().iter().filter(|e| matches!(e.control, Control::Slider { .. })).collect();
        let knobs = ["blur", "see_through", "lens", "rim", "dispersion", "saturation", "shadow"];
        let mut ids: Vec<(WidgetId, String)> = sliders.iter().map(|e| (wid(e.id), e.id.to_string())).collect();
        ids.extend(knobs.iter().map(|k| format!("set.glass.{k}")).map(|k| (wid(&k), k)));
        // Los de explicación fija no llevan cifra en su sección.
        let fixed: Vec<WidgetId> = sliders
            .iter()
            .filter(|e| !matches!(e.subtitle, Some(Label::Dynamic(_))))
            .map(|e| wid(e.id))
            .collect();
        let mut seen = std::collections::BTreeSet::new();
        let mut still = Vec::new();
        let all = |filter| (Section::Advanced, filter);
        let of_the_glass: &[(Section, &str)] = &[(Section::Appearance, "")];
        let places: [(Style, &[(Section, &str)]); 3] = [
            (
                Style::Classic,
                &[
                    (Section::Display, ""),
                    (Section::Appearance, ""),
                    (Section::Music, ""),
                    all("visualizer."),
                    all("scale"),
                    all("skin."),
                    all("frost_glass."),
                    all("liquid_glass."),
                ],
            ),
            (Style::Frost, of_the_glass),
            (Style::Liquid, of_the_glass),
        ];
        for (style, pages) in places {
            let s = Settings {
                style,
                ..Settings::default()
            };
            for &section in pages {
                let (at_rest, zones, _) = page(section, &s, Input::default());
                for (id, name) in &ids {
                    let Some(zone) = zones.iter().find(|h| h.id == *id).map(|h| h.rect) else {
                        continue;
                    };
                    seen.insert(name.clone());
                    for part in [0.2, 0.9] {
                        let p = Point::new(zone.x + zone.w * part, zone.center().y);
                        let held = Input {
                            mouse: Some(p).into(),
                            press_pos: Some(p),
                            down: true,
                            pressed_id: Some(*id),
                            ..Input::default()
                        };
                        let released = Input {
                            mouse: Some(p).into(),
                            released: Some((*id, p)),
                            ..Input::default()
                        };
                        let (live, _, early) = page(section, &s, held);
                        assert!(early.is_none(), "{name}: arrastrar no guarda");
                        let (dropped, _, new) = page(section, &s, released);
                        let new = new.unwrap_or_else(|| s.clone());
                        let after = row(&page(section, &new, Input::default()).0, zone);
                        let what = format!("{section:?} {style:?} {name} {part}");
                        if new != s && (section.0 == Section::Advanced || !fixed.contains(id)) {
                            assert_ne!(after, row(&at_rest, zone), "{what}: la fila no lleva cifra");
                        }
                        for (when, drawn) in [("arrastrando", &live), ("al soltar", &dropped)] {
                            let now = row(drawn, zone);
                            if now != after {
                                still.push(format!("{what} {when}: {now:?}, y no {after:?}"));
                            }
                        }
                    }
                }
            }
        }
        let missing: Vec<_> = ids.iter().map(|(_, n)| n).filter(|n| !seen.contains(*n)).collect();
        assert!(missing.is_empty(), "sin probar: {missing:?}");
        assert!(still.is_empty(), "{} quietas:\n{}", still.len(), still.join("\n"));
    }

    #[test]
    fn the_arrows_of_a_slider_follow_the_mirror() {
        // La flecha derecha lleva a donde apunta: a menos, en una pista que
        // crece hacia la izquierda.
        use notchi_core::mirror::forward;
        for lang in crate::paint_bench::turned_pair() {
            let _l = notchi_core::i18n::scoped(lang);
            let slot = Rect::new(20.0, 0.0, 200.0, 30.0);
            let mut ctl = Ctl::default();
            let knob = |ctl: &mut Ctl, x: f32| {
                let input = Input {
                    released: Some((1, Point::new(x, 15.0))),
                    ..Input::default()
                };
                let mut done = None;
                crate::paint_bench::paint_with(240, 30, input, |ui| {
                    let t = ui.facing(Area::Settings, Rect::new(0.0, 0.0, 240.0, 30.0));
                    ctl.begin(colors(false), 0.0, (240.0, 30.0));
                    done = controls::slider_live(ui, ctl, 1, slot, 0.5, (0.0, 1.0, 0.1)).done;
                    ui.unturn(t);
                });
                done.expect("se movió")
            };
            let right = knob(&mut ctl, 200.0) > 0.5;
            assert_eq!(right, forward(true, lang.rtl()), "{}", lang.tag());
            assert_eq!(right, !lang.rtl());
        }
    }

    #[test]
    fn the_results_the_notice_and_every_option_fit() {
        use crate::gfx::TextStyle;
        use crate::paint_bench::{langs, paint, paint_window, problems, report, untranslated};
        use notchi_core::settings_schema::{entries, Control};
        let size = (SIZE.0 - 16.0, SIZE.1);
        let area = Rect::new(SIDEBAR_W, 0.0, size.0 - SIDEBAR_W, size.1);
        let s = everything_on();
        let live = Live {
            rusty_look: true,
            ..Live::default()
        };
        let env = sections::Env {
            live: &live,
            ..two_displays()
        };
        let mut bad = Vec::new();
        for lang in langs() {
            let _l = notchi_core::i18n::scoped(lang);
            let tag = lang.tag();
            // Cada resultado que da la primera letra de cada sección.
            for section in Section::ALL {
                let query: String = section.title().trim_start_matches('[').chars().take(1).collect();
                let mut ctl = Ctl::default();
                let (drawn, g) = paint_window(size.0 as i32, size.1 as i32, |ui| {
                    ctl.begin(colors(false), 0.0, size);
                    sections::draw_results(ui, &mut ctl, area, 0.0, &query, &s, &env, false);
                });
                crate::paint_bench::dump(&g, &format!("resultados-{section:?}-{tag}"));
                // El idioma y la región se enseñan con su código.
                let drawn: Vec<_> = drawn.into_iter().filter(|d| !["en", "ja-JP"].contains(&&*d.text)).collect();
                bad.extend(problems(&format!("{tag} resultados"), &drawn, None));
            }
            let undo = || Some((s.clone(), vec!["scale"]));
            for (text, undo) in [
                (notchi_core::tf!("Reset: {n} settings are back to their defaults.", n = 199), undo()),
                (notchi_core::tf!("There are already {n}: delete one to make room.", n = 100), undo()),
                (crate::activities::autostart_refused_line(), None),
            ] {
                let mut ctl = Ctl::default();
                ctl.notice = Some(controls::Notice { text, undo });
                let (drawn, g) = paint_window(size.0 as i32, size.1 as i32, |ui| {
                    ctl.begin(colors(false), 0.0, size);
                    sections::draw_notice(ui, &mut ctl, area, &s);
                });
                crate::paint_bench::dump(&g, &format!("aviso-{tag}"));
                bad.extend(problems(&format!("{tag} aviso"), &drawn, Some(seen_at(lang, area))));
            }
            // Las opciones de cada lista, también las que no están elegidas:
            // la lista mide 280 dp como mucho y 40 son de sus flechas. Las de
            // los formatos son muestras: "AM, PM", "25m".
            let long = lang.as_pseudo() == Some(notchi_core::pseudo::Pseudo::Long);
            paint(10, 10, |ui| {
                for e in entries() {
                    let Control::Choice { labels, .. } = e.control else { continue };
                    for l in labels() {
                        if !ui.c.fits(l, &TextStyle::new(14.0), 240.0) {
                            bad.push(format!("{tag} {} opción cortada: {l}", e.id));
                        }
                        let sample = e.id.starts_with("set.fmt.") || e.id == "set.time_format";
                        if long && !sample && untranslated(l) {
                            bad.push(format!("{} opción sin traducir: {l}", e.id));
                        }
                    }
                }
            });
        }
        report(bad.into_iter());
    }

    #[test]
    fn every_section_says_what_is_not_being_saved() {
        // Encima de cualquier sección y solo mientras dure (D390), sin cortar
        // ninguna causa en ningún idioma.
        use crate::paint_bench::{dump, langs, paint_window, problems, report};
        use notchi_core::unsaved::{title, Cause, File, Unsaved};
        let size = (SIZE.0 - 16.0, SIZE.1);
        let area = Rect::new(SIDEBAR_W, 0.0, size.0 - SIDEBAR_W, size.1);
        let s = Settings::default();
        let page = |section, env: &sections::Env| {
            let mut ctl = Ctl::default();
            paint_window(size.0 as i32, size.1 as i32, |ui| {
                ctl.begin(colors(false), 0.0, size);
                sections::draw(ui, &mut ctl, area, 0.0, section, &s, env);
            })
        };
        let mut bad = Vec::new();
        for lang in langs() {
            let _l = notchi_core::i18n::scoped(lang);
            let tag = lang.tag();
            for (a, b) in [
                (Cause::DiskFull, Cause::Newer),
                (Cause::Protected, Cause::NoFolder),
                (Cause::Blocked, Cause::Blocked),
            ] {
                let mut u = Unsaved::default();
                u.set(File::Settings, Some(a));
                u.set(File::Data, Some(b));
                let mut env = bare_env();
                let live = Live {
                    unsaved: u.lines(),
                    ..Live::default()
                };
                env.live = &live;
                let (drawn, g) = page(Section::General, &env);
                dump(&g, &format!("sin-guardar-{}-{tag}", a.name()));
                assert!(drawn.iter().any(|d| d.text == title()), "{tag}");
                bad.extend(problems(&format!("{tag} sin guardar"), &drawn, Some(seen_at(lang, area))));
            }
        }
        report(bad.into_iter());
        let live = Live {
            unsaved: vec!["data.json · x".into()],
            ..Live::default()
        };
        for section in Section::ALL {
            let mut env = bare_env();
            assert!(
                !page(section, &env).0.iter().any(|d| d.text == title()),
                "{section:?}: nada que decir"
            );
            env.live = &live;
            assert!(page(section, &env).0.iter().any(|d| d.text == title()), "{section:?}");
        }
    }

    #[test]
    fn all_settings_asks_where_only_with_more_than_one_notch() {
        use notchi_core::displays::Show;
        let two = two_displays();
        let shown = |s: &Settings, env: &sections::Env, filter: &str| {
            let mut ctl = Ctl::default();
            ctl.all_filter = filter.into();
            let (drawn, _) = crate::paint_bench::paint(640, 900, |ui| {
                ctl.begin(colors(false), 0.0, (640.0, 900.0));
                sections::draw(ui, &mut ctl, Rect::new(0.0, 0.0, 640.0, 900.0), 0.0, Section::Advanced, s, env);
            });
            !drawn.iter().any(|d| d.text == notchi_core::t!("No setting matches."))
        };
        let one = Settings::default();
        let mut all = Settings::default();
        all.displays.show = Show::All;
        all.desktops.show = Show::Chosen;
        for key in ["displays.alerts", "desktops.show", "desktops.chosen"] {
            assert!(!shown(&one, &two, key), "{key}: no haría nada");
            assert!(!shown(&all, &bare_env(), key), "{key}: una pantalla");
            assert!(shown(&all, &two, key), "{key}");
        }
        // El interruptor está siempre (D355).
        assert!(shown(&one, &bare_env(), "displays.show"));
    }

    #[test]
    fn verify_clicks_the_filter_where_it_is() {
        // Una fila nueva en Avanzado mueve el filtro, y `tools/verify.py` lo
        // pulsaba donde estaba antes (visto con Recursos del sistema, D471).
        let tool = concat!(env!("CARGO_MANIFEST_DIR"), "/../tools/verify.py");
        // El árbol que se sube a Rusty Files no la lleva (`exportar_rusty.sh`).
        let Ok(tool) = std::fs::read_to_string(tool) else { return };
        let told = tool.lines().find_map(|l| l.strip_prefix("FILTER_Y = ")).expect("FILTER_Y");
        let told: f32 = told.trim().parse().unwrap();
        let mut win = hidden_window();
        win.show_section(Section::Advanced);
        let s = Settings::default();
        win.paint(&s, 0.0);
        // Los 20 pasos de rueda de la prueba.
        win.scroll = 20.0 * WHEEL_STEP;
        win.paint(&s, 0.0);
        let filter = win.hits.iter().find(|h| h.id == wid("set.all.filter")).expect("a la vista");
        let y = filter.rect.y + win.scroll;
        assert!((y - told).abs() < 2.0, "FILTER_Y dice {told} y está en {y}");
    }

    #[test]
    fn all_settings_says_what_each_limit_costs_without_cutting_it() {
        // Con el número más largo posible en cada contador (D187).
        use notchi_core::settings_schema::{entries, Control};
        let size = (SIZE.0 - 16.0, 2400.0);
        let area = Rect::new(SIDEBAR_W, 0.0, size.0 - SIDEBAR_W, size.1);
        let mut settings = Settings::default();
        let limits: Vec<_> = entries()
            .iter()
            .filter(|e| e.keys.first().is_some_and(|k| k.starts_with("limits.")))
            .collect();
        for e in &limits {
            let Control::Stepper { range, set, .. } = e.control else {
                panic!("{}", e.id)
            };
            let max = range(&settings).1;
            set(&mut settings, max);
        }
        let mut bad = Vec::new();
        for lang in crate::paint_bench::langs() {
            let _l = notchi_core::i18n::scoped(lang);
            let tag = lang.tag();
            let mut ctl = Ctl::default();
            ctl.all_filter = "limits.".into();
            let (drawn, g) = crate::paint_bench::paint_window(size.0 as i32, size.1 as i32, |ui| {
                ctl.begin(colors(false), 0.0, size);
                sections::draw(ui, &mut ctl, area, 0.0, Section::Advanced, &settings, &bare_env());
            });
            crate::paint_bench::dump(&g, &format!("limites-{tag}"));
            for e in &limits {
                let cost = e.subtitle.unwrap().text(&settings);
                assert!(drawn.iter().any(|d| d.text.ends_with(&cost)), "{tag}: falta {}", e.id);
            }
            bad.extend(crate::paint_bench::problems(
                &format!("{tag} límites"),
                &drawn,
                Some(seen_at(lang, area)),
            ));
        }
        crate::paint_bench::report(bad.into_iter());
    }

    /// Pinta un paso (o el aspecto nuevo) con sus botones, sin ventana.
    fn paint_guide(guide: &Guide, settings: &Settings, dark: bool) -> (Vec<crate::gfx::Drawn>, Gfx, f32) {
        paint_guide_in(SIZE, guide, settings, dark)
    }

    /// Lo mismo, con la ventana de `size`.
    fn paint_guide_in(size: (f32, f32), guide: &Guide, settings: &Settings, dark: bool) -> (Vec<crate::gfx::Drawn>, Gfx, f32) {
        paint_guide_as(Shown { dark, zoom: 1.0 }, size, guide, settings)
    }

    fn paint_guide_as(shown: Shown, size: (f32, f32), guide: &Guide, settings: &Settings) -> (Vec<crate::gfx::Drawn>, Gfx, f32) {
        let panel = guide_panel(size);
        let mut ctl = Ctl::default();
        ctl.guiding = true;
        let mut content = 0.0;
        let (drawn, g) = crate::paint_bench::paint_window_at(shown.zoom, size, Input::default(), |ui| {
            ctl.begin(colors(shown.dark), 0.0, size);
            ui.c.fill_rect(Rect::new(0.0, 0.0, size.0, size.1), ctl.c().window);
            ui.c.clip(panel);
            let (changed, h) = sections::draw_guide(ui, &mut ctl, panel, 0.0, guide, settings, &bare_env());
            assert!(changed.is_none(), "pintar no cambia nada");
            content = h;
            ui.c.unclip();
            let foot = Rect::new(0.0, panel.h, size.0, sections::FOOTER_H);
            sections::draw_footer(ui, &mut ctl, foot, guide);
        });
        (drawn, g, content)
    }

    /// Los textos que no caben en su caja o se salen de la ventana.
    fn guide_overflows(drawn: &[crate::gfx::Drawn]) -> Vec<&crate::gfx::Drawn> {
        drawn.iter().filter(|d| d.rect.x < 0.0 || d.rect.right() > SIZE.0 + 0.5).collect()
    }

    /// Las novedades de la primera versión que las trae, con las de quien usa
    /// Rusty Files.
    fn first_tour() -> Tour {
        Tour::new(&since(RELEASES, "0.2.0", "0.3.0"), true)
    }

    fn first_news() -> Guide {
        Guide::News(first_tour())
    }

    /// Cada pantalla de `tour`.
    fn screens_of(mut tour: Tour) -> Vec<Guide> {
        let all = (0..tour.place().1).map(|_| {
            let now = Guide::News(tour.clone());
            tour.go(true);
            now
        });
        all.collect()
    }

    fn news_screens() -> Vec<Guide> {
        screens_of(first_tour())
    }

    /// Lo que queda dentro de una ventana de `size`, sin su marco.
    fn inside(size: (f32, f32)) -> (f32, f32) {
        (size.0 - 16.0, size.1 - 40.0)
    }

    #[test]
    fn the_news_paint_in_the_three_languages_with_nothing_cut() {
        // D490: en cada pantalla, el título de la ventana, la versión, por cuál
        // va, su novedad con su muestra y los botones; en la última, el
        // consejo.
        use notchi_core::i18n::{scoped, Lang};
        let total = first_tour().place().1;
        for (tag, words) in [
            (
                "en-US",
                ["What's new in Notchi", "Continue", "Skip", "Back", "Finish", "Full list on GitHub"],
            ),
            (
                "es-ES",
                [
                    "Novedades de Notchi",
                    "Continuar",
                    "Saltar",
                    "Atrás",
                    "Terminar",
                    "Lista completa en GitHub",
                ],
            ),
            ("fr-FR", [""; 6]),
        ] {
            let _l = scoped(Lang::from_tag(tag).unwrap());
            // En francés, lo que diga su catálogo, que puede no tenerlo aún (D229).
            let [title, on, skip, back, finish, list] = match tag {
                "fr-FR" => [
                    notchi_core::t!("What's new in Notchi"),
                    notchi_core::t!("Continue"),
                    notchi_core::t!("Skip"),
                    notchi_core::t!("Back"),
                    notchi_core::t!("Finish"),
                    notchi_core::t!("Full list on GitHub"),
                ],
                _ => words,
            };
            for (name, size) in [("", inside(SIZE)), ("-min", inside(MIN))] {
                for (i, dark) in (0..total).flat_map(|i| [(i, false), (i, true)]) {
                    let guide = &news_screens()[i];
                    let Guide::News(tour) = guide else { unreachable!() };
                    let screen = *tour.screen().unwrap();
                    let (drawn, g, h) = paint_guide_in(size, guide, &Settings::default(), dark);
                    let theme = if dark { "oscuro" } else { "claro" };
                    let what = format!("novedades-{}-{tag}-{theme}{name}", i + 1);
                    crate::paint_bench::dump(&g, &what);
                    let has = |t: &str| drawn.iter().any(|d| d.text == t);
                    let version = notchi_core::tf!("Version {version}", version = "0.3.0");
                    let place = notchi_core::tf!("{n} of {total}", n = i + 1, total = total);
                    let (item, last) = (screen.item, i + 1 == total);
                    for t in [title, &version, &place, &item.title, &item.text] {
                        assert!(has(t), "{what}: {t}");
                    }
                    assert_eq!(
                        [on, skip, back, finish, list].map(has),
                        [!last, !last, i > 0, last, last],
                        "{what}: sus botones"
                    );
                    assert_eq!(screen.tip.is_some(), last);
                    if let Some(tip) = screen.tip {
                        let at = |t: &str| drawn.iter().find(|d| d.text == t).unwrap().rect;
                        let (text, note) = (at(&item.text), at(&tip));
                        assert!(note.y >= text.bottom(), "{what}: {note:?} pisa {text:?}");
                    }
                    assert!(guide_overflows(&drawn).is_empty(), "{what}");
                    let room = guide_panel(size).h;
                    assert!(h <= room, "{what}: hay que bajar {} dp", h - room);
                }
            }
        }
    }

    #[test]
    fn every_screen_of_the_news_fits_in_every_language() {
        // Todas, en los 69 idiomas y en los de pega (D202), en la ventana de
        // serie y al mínimo: nada cortado y sin bajar para leerlas.
        news_fit(&crate::paint_bench::langs(), None, 1.0);
    }

    #[test]
    fn every_screen_of_the_news_fits_with_the_text_of_rusty_files() {
        // Con una letra ancha y el texto al 125 % (D384), en los 69 idiomas.
        news_fit(&notchi_core::i18n::Lang::all().collect::<Vec<_>>(), Some("Verdana"), 1.25);
    }

    /// Reparte los idiomas en hilos, que son miles de pintados: el idioma y la
    /// letra de prueba son de cada hilo.
    fn news_fit(langs: &[notchi_core::i18n::Lang], font: Option<&'static str>, zoom: f32) {
        let mut bad = Vec::new();
        std::thread::scope(|t| {
            let some = langs.chunks(langs.len().div_ceil(4));
            let jobs: Vec<_> = some.map(|l| t.spawn(move || news_problems(l, font, zoom))).collect();
            bad.extend(jobs.into_iter().flat_map(|j| j.join().unwrap()));
        });
        crate::paint_bench::report(bad.into_iter());
    }

    /// Lo que no cabe en las pantallas de las novedades, en estos idiomas, con
    /// esta letra y el texto a `zoom`.
    fn news_problems(langs: &[notchi_core::i18n::Lang], font: Option<&'static str>, zoom: f32) -> Vec<String> {
        use crate::paint_bench::{dump, paint_at, problems};
        crate::gpu::TEST_FONT.set(font);
        // Todo lo que puede estar apagado, con la frase de dónde se enciende.
        let mut s = Settings::default();
        (s.closed.cover, s.follow_rusty_skin) = (false, false);
        let mut bad = Vec::new();
        for lang in langs {
            let _l = notchi_core::i18n::scoped(*lang);
            for (i, guide) in news_screens().iter().enumerate() {
                for size in [inside(SIZE), inside(MIN)] {
                    let all = Rect::new(0.0, 0.0, size.0, size.1);
                    let panel = guide_panel(size);
                    let px = |v: f32| (v * zoom) as i32;
                    let mut h = 0.0;
                    let (drawn, g) = paint_at(96.0 * zoom, px(size.0), px(size.1), Input::default(), |ui| {
                        let turned = ui.facing(notchi_core::mirror::Area::Settings, all);
                        let mut ctl = Ctl::default();
                        ctl.guiding = true;
                        ctl.begin(colors(false), 0.0, size);
                        ui.c.fill_rect(all, ctl.c().window);
                        h = sections::draw_guide(ui, &mut ctl, panel, 0.0, guide, &s, &bare_env()).1;
                        let foot = Rect::new(0.0, panel.h, size.0, sections::FOOTER_H);
                        sections::draw_footer(ui, &mut ctl, foot, guide);
                        ui.unturn(turned);
                    });
                    let what = format!("{} novedades {} a {} ×{zoom}", lang.tag(), i + 1, size.0);
                    dump(&g, &format!("novedades-todas-{}-{}-{}-{zoom}", i + 1, lang.tag(), size.0));
                    bad.extend(problems(&what, &drawn, Some(all)));
                    bad.extend(footer_clashes(&what, &drawn, panel.h));
                    if h > panel.h {
                        bad.push(format!("{what} hay que bajar {} dp", h - panel.h));
                    }
                }
            }
        }
        crate::gpu::TEST_FONT.set(None);
        bad
    }

    /// Los textos del pie que se pisan.
    fn footer_clashes(what: &str, drawn: &[crate::gfx::Drawn], top: f32) -> Vec<String> {
        let mut foot: Vec<_> = drawn.iter().filter(|d| d.rect.y >= top).collect();
        foot.sort_by(|a, b| a.rect.x.total_cmp(&b.rect.x));
        foot.windows(2)
            .filter(|w| w[0].rect.right() > w[1].rect.x)
            .map(|w| format!("{what} «{}» pisa «{}»", w[0].text, w[1].text))
            .collect()
    }

    #[test]
    fn several_versions_go_newest_first_each_with_its_label() {
        // Quien se saltó varias (D200): cada pantalla dice su versión, y la
        // última de todas, que lo de las que ya no van en el exe está en GitHub.
        let one = since(RELEASES, "0.2.0", "0.3.0").releases[0];
        let sheet = Sheet {
            releases: vec![one, one],
            older: true,
            welcome: false,
        };
        let all = screens_of(Tour::new(&sheet, true));
        assert_eq!(all.len(), 26);
        for (i, guide) in all.iter().enumerate() {
            let (drawn, _, h) = paint_guide_in(inside(SIZE), guide, &Settings::default(), true);
            let has = |t: &str| drawn.iter().any(|d| d.text == t);
            assert!(has("Versión 0.3.0") && has(&format!("{} de 26", i + 1)), "{i}");
            assert_eq!(has("Lo de versiones anteriores está en GitHub."), i == 25, "{i}");
            assert_eq!(has(one_tip()), i == 12 || i == 25, "{i}");
            assert!(h <= guide_panel(inside(SIZE)).h, "{i}: {h}");
        }
    }

    /// El consejo de la 0.3.0.
    fn one_tip() -> &'static str {
        match &since(RELEASES, "0.2.0", "0.3.0").releases[0].what {
            notchi_core::news::What::News { tip: Some(tip), .. } => tip.get(),
            _ => unreachable!(),
        }
    }

    #[test]
    fn every_sample_paints_and_takes_no_click() {
        // D200: cada muestra pinta algo en su tarjeta; no deja zonas que
        // pulsar, ni coge el ratón ni lo que se escribe.
        // Vale cualquier página: una novedad nueva la pide por su clave.
        use notchi_core::closed_formats::Format;
        use notchi_core::closed_layout::Piece;
        use notchi_core::news::Scene;
        let mut all = vec![
            Scene::Closed(&[[Piece::Time, Piece::Nothing, Piece::Equalizer]]),
            Scene::Formats(&[Format::Full, Format::Icon, Format::Number]),
            Scene::Headphones,
            Scene::Counter,
            Scene::LongTitle,
            Scene::Levels(&[0, 1, 3]),
            Scene::RustyLook,
        ];
        all.extend(notchi_core::settings::PAGE_KEYS.map(Scene::Page));
        for scene in all {
            let card = Rect::new(20.0, 10.0, 612.0, 200.0);
            let mut left = (1, 1.0);
            let (_, g) = crate::paint_bench::paint(652, 220, |ui| {
                ui.input.mouse.set(Some(card.center()));
                ui.input.wheel = 1.0;
                sections::news::draw_scene(ui, scene, card, Color::hex(0x222222));
                left = (ui.hits.len(), ui.input.wheel);
            });
            assert_eq!(left, (0, 1.0), "{scene:?}");
            let (_, _, px) = g.pixels();
            assert!(px.iter().any(|v| *v > 40), "{scene:?}: no pinta nada");
        }
    }

    #[test]
    fn a_new_item_only_needs_its_entry_in_the_list() {
        // Sin muestra, sin botón y sin consejo: sale su texto y no
        // queda un hueco. Nada de esto toca el código de la ventana.
        use notchi_core::news::{Item, Release, What};
        static ONE: Release = Release {
            version: "9.9.0",
            what: What::News {
                items: &[Item {
                    title: Text::new("Tasks"),
                    text: Text::new("Water"),
                    scene: None,
                    off: None,
                    addon: false,
                }],
                tip: None,
            },
        };
        let sheet = Sheet {
            releases: vec![&ONE],
            ..Sheet::default()
        };
        let (drawn, _, _) = paint_guide(&Guide::news(&sheet), &Settings::default(), false);
        let at = |t: &str| drawn.iter().find(|d| d.text == t).unwrap().rect;
        let (title, text) = (at(notchi_core::t!("Tasks")), at(notchi_core::t!("Water")));
        assert!(title.y < text.y && text.y < 140.0, "{title:?} {text:?}");
    }

    #[test]
    fn a_release_without_a_tip_leaves_no_gap() {
        use notchi_core::news::{Item, Release, What};
        const ITEMS: &[Item] = &[Item {
            title: Text::new("Tasks"),
            text: Text::new("Water"),
            scene: None,
            off: None,
            addon: false,
        }];
        const fn release(tip: Option<Text>) -> Release {
            Release {
                version: "9.9.0",
                what: What::News { items: ITEMS, tip },
            }
        }
        static BARE: Release = release(None);
        static TIPPED: Release = release(Some(Text::new("Water")));
        let height = |r: &'static Release| {
            let sheet = Sheet {
                releases: vec![r],
                ..Sheet::default()
            };
            paint_guide(&Guide::news(&sheet), &Settings::default(), false).2
        };
        assert!(height(&TIPPED) > height(&BARE));
    }

    /// Lo que pide el botón `id` de la pantalla `n` de las novedades al pulsarlo.
    fn press_in_news(s: &Settings, n: usize, id: WidgetId) -> Ctl {
        let input = Input {
            clicked: Some((id, MouseButton::Left)),
            ..Input::default()
        };
        let guide = &news_screens()[n];
        let mut ctl = Ctl::default();
        crate::paint_bench::paint_with(SIZE.0 as i32, SIZE.1 as i32, input, |ui| {
            ctl.begin(colors(false), 0.0, SIZE);
            let (changed, _) = sections::draw_guide(ui, &mut ctl, guide_panel(SIZE), 0.0, guide, s, &bare_env());
            assert!(changed.is_none(), "ningún botón cambia un ajuste");
            let foot = Rect::new(0.0, guide_panel(SIZE).h, SIZE.0, sections::FOOTER_H);
            sections::draw_footer(ui, &mut ctl, foot, guide);
        });
        ctl
    }

    #[test]
    fn the_news_have_no_button_but_the_ones_below() {
        // D490: "en novedades solo mostramos novedades". Las pantallas no
        // llevan nada que se pulse, tampoco con todas las páginas encendidas.
        // Lo que está apagado dice dónde se enciende.
        let mut s = Settings::default();
        (s.closed.cover, s.follow_rusty_skin) = (false, false);
        let mut on = everything_on();
        (on.pages.desktops, on.pages.resources) = (true, true);
        for s in [&s, &on] {
            for (n, guide) in news_screens().iter().enumerate() {
                crate::paint_bench::paint(SIZE.0 as i32, SIZE.1 as i32, |ui| {
                    let mut ctl = Ctl::default();
                    ctl.begin(colors(false), 0.0, SIZE);
                    sections::draw_guide(ui, &mut ctl, guide_panel(SIZE), 0.0, guide, s, &bare_env());
                    assert!(ui.hits.is_empty(), "{n}: algo se pulsa");
                });
            }
        }
        let told = |s: &Settings, n: usize| {
            let (drawn, _, _) = paint_guide(&news_screens()[n], s, false);
            let line = drawn.iter().find(|d| d.text.starts_with("Se enciende en "));
            line.map(|d| d.text.clone())
        };
        assert_eq!(
            [0, 1, 4, 5, 8, 9].map(|n| told(&s, n).unwrap()),
            [
                "Se enciende en Configuración > Escritorios.",
                "Se enciende en Configuración > Recursos del sistema.",
                "Se enciende en Configuración > Reglas y perfiles.",
                "Se enciende en Configuración > Apariencia.",
                "Se enciende en Configuración > Música y vídeo.",
                "Se enciende en Configuración > Notch cerrado.",
            ]
        );
        assert!([2, 3, 6, 7, 11, 12].iter().all(|n| told(&s, *n).is_none()));
        (s.pages.desktops, s.closed.cover) = (true, true);
        assert!([0, 9].iter().all(|n| told(&s, *n).is_none()));
        s.song_opens_app = false;
        assert_eq!(told(&s, 10).unwrap(), "Se enciende en Configuración > Música y vídeo.");
        // Y los de abajo: en la primera, en medio y en la última.
        let foot = |n: usize| [0, 1, 2].map(|b| press_in_news(&s, n, wid_n("guide.button", b)).guide);
        assert_eq!(foot(0), [Some(GuideAct::Next), Some(GuideAct::Close), None]);
        assert_eq!(foot(4), [Some(GuideAct::Next), Some(GuideAct::Close), Some(GuideAct::Back)]);
        assert_eq!(foot(12), [Some(GuideAct::Close), Some(GuideAct::FullList), Some(GuideAct::Back)]);
    }

    /// Cómo queda la sección tras un enlace a `id`, con la ventana de `size`:
    /// lo que se pinta y dónde cae aquello a lo que lleva.
    fn arrive(section: Section, id: &'static str, s: &Settings, size: (f32, f32)) -> (Vec<crate::gfx::Drawn>, Rect) {
        let panel = Rect::new(SIDEBAR_W, 0.0, size.0 - SIDEBAR_W, size.1);
        let paint = |scroll: f32| {
            let mut ctl = Ctl::default();
            ctl.reveal = Some(id);
            let mut h = 0.0;
            let (drawn, _) = crate::paint_bench::paint(size.0 as i32, size.1 as i32, |ui| {
                ctl.begin(colors(false), 0.0, size);
                h = sections::draw(ui, &mut ctl, panel, scroll, section, s, &bare_env()).1;
            });
            let r = ctl.reveal_rect.unwrap_or_else(|| panic!("{id}: no se sabe dónde está"));
            (drawn, r, h)
        };
        let (_, r, h) = paint(0.0);
        let (drawn, r, _) = paint(clamp_scroll(reveal_scroll(r.y, r.bottom(), size.1), h, size.1));
        (drawn, r)
    }

    #[test]
    fn every_link_to_a_block_shows_it_from_its_start() {
        // Los demás enlaces ("Qué está en marcha", el buscador y las filas
        // con enlace) llegan igual: entero, o desde arriba si no cabe.
        use notchi_core::settings_schema::{blocks, Block};
        let mut s = Settings::default();
        s.counters = vec![Default::default(); 3];
        for section in Section::ALL {
            for b in blocks(section) {
                let Block::Special(_, ids) = b else { continue };
                for id in ids.iter() {
                    for size in [SIZE, MIN] {
                        let (_, r) = arrive(section, id, &s, size);
                        let whole = r.y >= 0.0 && r.bottom() <= size.1;
                        let from_top = r.h > size.1 - 48.0 && (0.0..=size.1 / 2.0).contains(&r.y);
                        assert!(whole || from_top, "{id} a {size:?}: {r:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn about_offers_the_news_only_if_there_are_any() {
        // D200: "Novedades" · Ver, con todas las que lleva el exe hasta la
        // versión que corre; sin ninguna, la fila no sale.
        let about = |version: &'static str| {
            let live = Live {
                version,
                ..Live::default()
            };
            let env = sections::Env { live: &live, ..bare_env() };
            let mut ctl = Ctl::default();
            let input = Input {
                clicked: Some((wid("set.about.news"), MouseButton::Left)),
                ..Input::default()
            };
            let (drawn, _) = crate::paint_bench::paint_with(640, 900, input, |ui| {
                ctl.begin(colors(false), 0.0, (640.0, 900.0));
                let area = Rect::new(0.0, 0.0, 640.0, 900.0);
                sections::draw(ui, &mut ctl, area, 0.0, Section::About, &Settings::default(), &env);
            });
            (drawn.iter().any(|d| d.text == "Novedades"), ctl.guide)
        };
        assert_eq!(about("0.3.0"), (true, Some(GuideAct::News)));
        assert_eq!(about("0.2.0"), (false, None));
    }

    #[test]
    fn every_step_of_the_welcome_paints_in_the_three_languages() {
        // Los cinco pasos (6.17, D185) con su título, por qué paso va y sus
        // botones; ninguno obliga a nada: se cierra con la ✕ o Escape, y ya
        // no hay "Usar lo de serie".
        use notchi_core::i18n::{scoped, Lang};
        for (tag, done, defaults) in [
            ("es-ES", "Terminar", "Usar lo de serie"),
            ("en-US", "Finish", "Use the defaults"),
            ("fr-FR", "", "Garder les valeurs par défaut"),
        ] {
            let _l = scoped(Lang::from_tag(tag).unwrap());
            // Lo que diga su catálogo, que puede no tenerlo aún (D229).
            let done = if done.is_empty() { notchi_core::t!("Finish") } else { done };
            for (i, step) in Step::ALL.into_iter().enumerate() {
                for dark in [false, true] {
                    let (drawn, g, h) = paint_guide(&Guide::Welcome(step), &Settings::default(), dark);
                    let has = |t: &str| drawn.iter().any(|d| d.text == t);
                    assert!(has(step.title()), "{tag} {step:?}");
                    let count = notchi_core::tf!("{n} of {total}", n = i + 1, total = 5);
                    assert!(has(&count), "{tag} {step:?}");
                    assert_eq!(has(notchi_core::t!("Back")), i > 0, "{tag} {step:?}");
                    assert_eq!(has(notchi_core::t!("Next")), step != Step::Done, "{tag} {step:?}");
                    assert_eq!(has(done), step == Step::Done, "{tag} {step:?}");
                    assert!(!has(defaults), "{tag} {step:?}");
                    assert!(guide_overflows(&drawn).is_empty(), "{tag} {step:?}: {:?}", guide_overflows(&drawn));
                    let name = format!("bienvenida-{}-{tag}-{}", i + 1, if dark { "oscuro" } else { "claro" });
                    crate::paint_bench::dump(&g, &name);
                    // El paso entero, si hay que bajar para verlo.
                    if h > SIZE.1 - sections::FOOTER_H {
                        let tall = (SIZE.0, h + sections::FOOTER_H);
                        let (_, g, _) = paint_guide_in(tall, &Guide::Welcome(step), &Settings::default(), dark);
                        crate::paint_bench::dump(&g, &format!("{name}-entero"));
                    }
                }
            }
        }
    }

    #[test]
    fn the_welcome_offers_the_language_at_once_in_every_language() {
        // El primer paso sale ya en el idioma detectado, con la fila para
        // cambiarlo a la vista sin bajar (4.7 del plan de idiomas).
        // Sin elegir nada, el de la interfaz es el que da "Sistema".
        use notchi_core::i18n::{scoped, Lang};
        let mut bad = Vec::new();
        for lang in Lang::all() {
            let _l = scoped(lang);
            crate::language::pin_system(Some(lang));
            for size in [SIZE, MIN] {
                let (drawn, _, _) = paint_guide_in(size, &Guide::Welcome(Step::Hello), &Settings::default(), false);
                let system = notchi_core::tf!("System ({lang})", lang = lang.native_name());
                let bottom = size.1 - 40.0 - sections::FOOTER_H;
                for text in [notchi_core::t!("Language"), &system] {
                    if !drawn.iter().any(|d| d.text == text && !d.cut && d.rect.bottom() <= bottom) {
                        bad.push(format!("{lang:?} {size:?}: «{text}»"));
                    }
                }
            }
        }
        crate::language::pin_system(None);
        assert!(bad.is_empty(), "{bad:#?}");
    }

    /// Lo que se ve de un paso sin bajar: la ventana de serie, menos su barra
    /// de título.
    fn seen_first(drawn: &[crate::gfx::Drawn], text: &str) -> bool {
        let bottom = SIZE.1 - 40.0 - sections::FOOTER_H;
        drawn.iter().any(|d| d.text == text && d.rect.bottom() <= bottom)
    }

    #[test]
    fn the_look_step_has_its_options_under_the_styles() {
        // D185: ajustar el aspecto desde el principio, sin buscarlo, y decir
        // que se puede dejar para más tarde.
        let _es = notchi_core::i18n::scoped(notchi_core::i18n::Lang::ES);
        let mut s = Settings::default();
        let (drawn, _, _) = paint_guide(&Guide::Welcome(Step::Look), &s, false);
        let y = |t: &str| drawn.iter().find(|d| d.text == t).unwrap_or_else(|| panic!("falta {t}")).rect.y;
        assert!(y("Clásico") < y("Editar la skin") && y("Editar la skin") < y("Acentos") && y("Acentos") < y("Forma"));
        assert!(seen_first(&drawn, "Editar la skin"), "queda bajo el borde de la ventana");
        assert!(drawn.iter().any(|d| d.text.contains("más tarde, en Configuración > Apariencia")));
        assert!(!drawn.iter().any(|d| d.text == "Mis skins" || d.text == "Relacionado"));
        // Con un cristal, sus ajustes van justo debajo.
        s.choose_style(notchi_core::settings::Style::Liquid);
        let (drawn, _, h) = paint_guide(&Guide::Welcome(Step::Look), &s, false);
        let y = |t: &str| drawn.iter().find(|d| d.text == t).unwrap_or_else(|| panic!("falta {t}")).rect.y;
        assert!(y("Cristal líquido") < y("Editar la skin"));
        assert!(seen_first(&drawn, "Cristal líquido"));
        let (_, g, _) = paint_guide_in((SIZE.0, h + sections::FOOTER_H), &Guide::Welcome(Step::Look), &s, false);
        crate::paint_bench::dump(&g, "bienvenida-2-es-ES-liquido-entero");
    }

    #[test]
    fn the_welcome_asks_for_the_cover_or_the_battery() {
        // D461: las dos dibujadas, con la de ahora marcada, sin bajar.
        use notchi_core::closed_layout::Piece;
        let _es = notchi_core::i18n::scoped(notchi_core::i18n::Lang::ES);
        let mut win = hidden_window();
        win.show_guide(Guide::Welcome(Step::Look));
        let click = |win: &mut SettingsWindow, s: &Settings, i: u64| {
            for _ in 0..2 {
                assert!(win.paint(s, 0.0).is_none(), "pintar no cambia nada");
            }
            win.input.clicked = Some((wid_n("set.closed.cover", i), MouseButton::Left));
            win.paint(s, 0.0)
        };
        let s = Settings::default();
        assert!(click(&mut win, &s, 0).is_none(), "ya está elegida");
        let off = click(&mut win, &s, 1).expect("la batería");
        assert_eq!(notchi_core::settings_edit::changed_keys(&s, &off), ["closed.cover"]);
        assert!(click(&mut win, &off, 1).is_none(), "la marcada es la de ahora");
        assert!(click(&mut win, &off, 0).expect("la carátula").closed.cover);
        let (drawn, _, _) = paint_guide(&Guide::Welcome(Step::Look), &s, false);
        for t in ["Con música", Piece::Cover.label(), Piece::Battery.label()] {
            assert!(seen_first(&drawn, t), "{t}: {drawn:?}");
        }
        // Quien tiene otra cosa en ese sitio ve por qué no puede.
        let mut mine = s.clone();
        mine.closed.left = Piece::Date;
        assert!(click(&mut win, &mine, 1).is_none());
        let (drawn, g, _) = paint_guide(&Guide::Welcome(Step::Look), &mine, false);
        assert!(seen_first(&drawn, &notchi_core::settings_schema::COVER_PLACE), "{drawn:?}");
        crate::paint_bench::dump(&g, "bienvenida-2-es-ES-sin-sitio");
        // Sin nadie que mire lo que suena tampoco, y dice lo mismo que su fila
        // de Notch cerrado.
        let mut deaf = s.clone();
        deaf.pages.music = false;
        deaf.closed.right = Piece::Nothing;
        assert!((0..2).all(|i| click(&mut win, &deaf, i).is_none()));
        let row = notchi_core::settings_schema::entry("set.closed.cover").unwrap();
        let why = row.needs.unwrap().why.text(&deaf);
        let (drawn, _, _) = paint_guide(&Guide::Welcome(Step::Look), &deaf, false);
        assert!(!row.enabled(&deaf) && seen_first(&drawn, &why), "{why}: {drawn:?}");
        // Puesta como pieza ya se ve, diga lo que diga `cover`: no hay nada que
        // elegir, y la carátula es la de ahora.
        for cover in [true, false] {
            let mut piece = s.clone();
            piece.closed.cover = cover;
            piece.closed.while_music.piece = Piece::Cover;
            assert!((0..2).all(|i| click(&mut win, &piece, i).is_none()));
            let (drawn, _, _) = paint_guide(&Guide::Welcome(Step::Look), &piece, false);
            assert!(seen_first(&drawn, "Con música") && seen_first(&drawn, Piece::Cover.label()));
            assert!(!drawn.iter().any(|d| d.text == Piece::Battery.label()), "{drawn:?}");
        }
    }

    #[test]
    fn the_cover_is_not_glued_to_the_glass() {
        // Bajo los ajustes del cristal es otro grupo, también con el resto de
        // Rusty Files y el material propio (D481).
        use notchi_core::settings::Style;
        let _es = notchi_core::i18n::scoped(notchi_core::i18n::Lang::ES);
        let _addon = notchi_core::addon::scoped(true);
        let gap = |follow: bool, material: bool, style: Style| {
            let mut s = Settings {
                follow_rusty_skin: follow,
                style,
                ..Settings::default()
            };
            s.rusty.material = material;
            let (drawn, _, _) = paint_guide(&Guide::Welcome(Step::Look), &s, false);
            let at = drawn.iter().find(|d| d.text == "Notch cerrado").unwrap().rect.y;
            let above = drawn.iter().map(|d| d.rect.bottom()).filter(|b| *b <= at);
            at - above.fold(0.0, f32::max)
        };
        let own = gap(false, true, Style::Liquid);
        assert!(own > gap(false, true, Style::Classic) + 10.0);
        assert_eq!(gap(true, false, Style::Liquid), own);
    }

    #[test]
    fn the_questions_of_the_look_step_fit_together_in_every_language() {
        // La de las capturas (D222) y la de la carátula (D461), en los 69, con
        // la letra de siempre y con una ancha, en la ventana de serie y en la
        // más pequeña, y al 125 %.
        use notchi_core::closed_layout::Piece;
        use notchi_core::i18n::{scoped, Lang};
        let mut dated = Settings::default();
        dated.closed.left = Piece::Date;
        let mut deaf = Settings::default();
        deaf.pages.music = false;
        deaf.closed.right = Piece::Nothing;
        let row = notchi_core::settings_schema::entry("set.closed.cover").unwrap();
        let mut bad = Vec::new();
        for font in [None, Some("Verdana")] {
            crate::gpu::TEST_FONT.set(font);
            for lang in Lang::all() {
                let _l = scoped(lang);
                for (size, dpi) in [(SIZE, 96.0), (MIN, 96.0), (MIN, 120.0)] {
                    for s in [&Settings::default(), &dated, &deaf] {
                        let px = |v: f32| (v * dpi / 96.0) as i32;
                        let panel = guide_panel(size);
                        let (drawn, _) = crate::paint_bench::paint_at(dpi, px(size.0), px(size.1), Input::default(), |ui| {
                            let mut ctl = Ctl::default();
                            ctl.begin(colors(false), 0.0, size);
                            sections::draw_guide(ui, &mut ctl, panel, 0.0, &Guide::Welcome(Step::Look), s, &bare_env());
                        });
                        // Sin poder elegirla, por qué, y solo la carátula.
                        let choice = row.enabled(s);
                        let why = row.needs.unwrap().why.text(s);
                        let sub = if choice { notchi_core::t!("With music") } else { &why };
                        let capture = [
                            notchi_core::t!("Hide in screenshots"),
                            notchi_core::t!("Screenshots, recordings and video calls don't show it"),
                        ];
                        let mut cover = vec![notchi_core::t!("Closed notch"), sub, Piece::Cover.label()];
                        cover.extend(choice.then(|| Piece::Battery.label()));
                        // Cada una entera, y la segunda debajo de la primera.
                        let mut ends = [f32::MIN, f32::MAX];
                        for t in capture.into_iter().chain(cover) {
                            let Some(d) = drawn.iter().find(|d| d.text == t && !d.cut) else {
                                bad.push(format!("{lang:?} {font:?} {size:?} {dpi}: «{t}»"));
                                continue;
                            };
                            if capture.contains(&t) {
                                ends[0] = ends[0].max(d.rect.bottom());
                            } else {
                                ends[1] = ends[1].min(d.rect.y);
                            }
                        }
                        if ends[0] > ends[1] {
                            bad.push(format!("{lang:?} {font:?} {size:?} {dpi}: se pisan {ends:?}"));
                        }
                        if size == SIZE && !seen_first(&drawn, Piece::Cover.label()) {
                            bad.push(format!("{lang:?} {font:?}: hay que bajar para ver la carátula"));
                        }
                    }
                }
            }
        }
        crate::gpu::TEST_FONT.set(None);
        assert!(bad.is_empty(), "{bad:#?}");
    }

    #[test]
    fn a_page_shows_what_it_needs_under_its_row_while_it_is_on() {
        // D185: el ajuste mínimo de una página, bajo su fila y solo con ella
        // encendida; en Configuración > Páginas, no.
        let _es = notchi_core::i18n::scoped(notchi_core::i18n::Lang::ES);
        let (goal, battery) = ("Objetivo diario", "Leer la batería de los dispositivos inalámbricos");
        let mut s = Settings::default();
        let (drawn, _, _) = paint_guide(&Guide::Welcome(Step::Pages), &s, false);
        let y = |t: &str| drawn.iter().find(|d| d.text == t).map(|d| d.rect.y);
        assert!(y("Agua") < y(goal) && y(goal) < y("Estante"), "{drawn:?}");
        assert!(y(battery).is_none(), "Dispositivos nace apagada");
        assert!(seen_first(&drawn, goal));
        s.pages.water = false;
        s.pages.devices = true;
        let (drawn, g, _) = paint_guide(&Guide::Welcome(Step::Pages), &s, false);
        let y = |t: &str| drawn.iter().find(|d| d.text == t).map(|d| d.rect.y);
        assert!(y(goal).is_none());
        assert!(y("Dispositivos") < y(battery) && y(battery).is_some());
        crate::paint_bench::dump(&g, "bienvenida-3-es-ES-dispositivos");
        let mut ctl = Ctl::default();
        let area = Rect::new(SIDEBAR_W, 0.0, SIZE.0 - SIDEBAR_W, SIZE.1);
        let (drawn, _) = crate::paint_bench::paint(SIZE.0 as i32, SIZE.1 as i32, |ui| {
            ctl.begin(colors(false), 0.0, SIZE);
            sections::draw(ui, &mut ctl, area, 0.0, Section::Pages, &s, &bare_env());
        });
        assert!(!drawn.iter().any(|d| d.text == goal || d.text == battery));
    }

    #[test]
    fn the_names_of_the_styles_do_not_touch_the_border_of_their_card() {
        // En la bienvenida las miniaturas son más grandes que en Apariencia:
        // bajo los nombres queda aire antes del borde de la tarjeta.
        let _es = notchi_core::i18n::scoped(notchi_core::i18n::Lang::ES);
        let (drawn, g, _) = paint_guide(&Guide::Welcome(Step::Look), &Settings::default(), false);
        let name = drawn.iter().find(|d| d.text == "Esmerilado").expect("el nombre de un estilo");
        let (w, _, px) = g.pixels();
        let row = |y: f32| {
            let at = (y as usize * w as usize + name.rect.center().x as usize) * 4;
            [px[at], px[at + 1], px[at + 2]]
        };
        let card = row(name.rect.y - 5.0);
        for dy in 1..12 {
            assert_eq!(row(name.rect.bottom() + dy as f32), card, "el borde está a {dy} dp del nombre");
        }
    }

    #[test]
    fn the_new_look_lists_what_would_change() {
        let _es = notchi_core::i18n::scoped(notchi_core::i18n::Lang::ES);
        let mut new = Settings::legacy();
        new.style = notchi_core::settings::Style::Smoke;
        new.closed.center = notchi_core::closed_layout::Piece::DateTime;
        let mut mine = Settings::legacy();
        mine.scale = 1.2;
        let (drawn, g, _) = paint_guide(&Guide::Look(Box::new(new)), &mine, false);
        for label in [
            "Aspecto de serie nuevo",
            "Ahora",
            "Nuevo",
            "Clásico → Ahumado",
            "Aplicar",
            "Ahora no",
        ] {
            assert!(drawn.iter().any(|d| d.text == label), "falta {label}: {drawn:?}");
        }
        assert!(guide_overflows(&drawn).is_empty());
        crate::paint_bench::dump(&g, "aspecto-nuevo");
    }

    #[test]
    fn the_profiles_paint_with_the_one_in_use() {
        let _es = notchi_core::i18n::scoped(notchi_core::i18n::Lang::ES);
        let size = (SIZE.0, SIZE.1);
        let area = Rect::new(SIDEBAR_W, 0.0, size.0 - SIDEBAR_W, size.1);
        let mut ctl = Ctl::default();
        let (drawn, g) = crate::paint_bench::paint(size.0 as i32, size.1 as i32, |ui| {
            ctl.begin(colors(false), 0.0, size);
            sections::draw(ui, &mut ctl, area, 0.0, Section::Rules, &Settings::default(), &bare_env());
        });
        let count = |t: &str| drawn.iter().filter(|d| d.text == t).count();
        assert_eq!((count("En uso"), count("Usar")), (1, 4), "{drawn:?}");
        assert_eq!((count("Notchi"), count("Ligero"), count("Solo reloj")), (1, 1, 1));
        crate::paint_bench::dump(&g, "perfiles");
    }

    /// Pinta Reglas y perfiles con estas reglas y lo que haga `prepare`.
    fn paint_rules(
        view: crate::app::RulesView,
        settings: &Settings,
        h: f32,
        prepare: impl FnOnce(&mut sections::rules::RulesUi),
    ) -> (Vec<crate::gfx::Drawn>, Gfx) {
        let size = (SIZE.0 - 16.0, h);
        let area = Rect::new(SIDEBAR_W, 0.0, size.0 - SIDEBAR_W, size.1);
        let live = Live {
            rules: view,
            ..Live::default()
        };
        let mut ctl = Ctl::default();
        prepare(&mut ctl.rules);
        crate::paint_bench::paint_window(size.0 as i32, h as i32, |ui| {
            let c = colors(false);
            ui.c.fill_rect(Rect::new(0.0, 0.0, size.0, size.1), c.window);
            ctl.begin(c, 0.0, size);
            let env = sections::Env { live: &live, ..bare_env() };
            sections::draw(ui, &mut ctl, area, 0.0, Section::Rules, settings, &env);
        })
    }

    fn rules_view(rules: Vec<notchi_core::rules::Rule>) -> crate::app::RulesView {
        crate::app::RulesView {
            ran: vec![None; rules.len()],
            rules,
            ..Default::default()
        }
    }

    const LONG: &str = r"C:\Πρόγραμμα\Ένας φάκελος με αρκετά μεγάλο όνομα\Άλλος φάκελος που επίσης έχει\Ένα πρόγραμμα με όνομα.exe";

    fn opening_rule() -> notchi_core::rules::Rule {
        use notchi_core::rules::{Rule, Step};
        Rule {
            then: vec![
                Step::Open(LONG.into()),
                Step::Notice("Ένα κείμενο που φτάνει ακριβώς μέχρι τα ογδόντα γράμματα που επιτρέπονται σήμερα".into()),
            ],
            ..Rule::new()
        }
    }

    #[test]
    fn the_rules_paint_whole_in_the_three_languages() {
        use notchi_core::rules::{examples, Rule, Step, STEPS, TRIGGERS};
        let s = Settings::default();
        let mut bad = Vec::new();
        for lang in crate::paint_bench::langs() {
            let _l = notchi_core::i18n::scoped(lang);
            let tag = lang.tag();
            let mut look = |what: &str, (drawn, g): (Vec<crate::gfx::Drawn>, Gfx)| {
                bad.extend(crate::paint_bench::problems(&format!("{tag} {what}"), &drawn, None));
                crate::paint_bench::dump(&g, &format!("{what}-{tag}"));
            };
            let mut list = examples();
            list[0].on = true;
            list.push(opening_rule());
            let mut view = rules_view(list);
            view.ran[0] = Some(notchi_core::datetime::at_minute(
                notchi_core::datetime::Date::from_days(20_000),
                632,
            ));
            look("reglas-lista", paint_rules(view.clone(), &s, 1800.0, |_| {}));
            look("reglas-pregunta", paint_rules(view.clone(), &s, 600.0, |r| r.ask(6)));
            view.problem = Some(crate::rules::Problem::Skipped(3));
            view.rules.clear();
            look("reglas-problema", paint_rules(view, &s, 600.0, |_| {}));
            // El editor, con cada disparador y cada cosa que hacer.
            for i in 0..TRIGGERS.len().max(STEPS.len()) {
                let step = STEPS[i % STEPS.len()].0.clone();
                let rule = Rule {
                    when: TRIGGERS[i % TRIGGERS.len()].0,
                    cond: notchi_core::rules::Cond {
                        hours: Some((540, 1080)),
                        days: 0b0011110,
                        ..Default::default()
                    },
                    then: vec![step, Step::Do(notchi_core::actions::Action::Pomodoro)],
                    ..Rule::new()
                };
                let view = rules_view(vec![rule.clone(), rule.clone(), rule.clone()]);
                look(
                    &format!("reglas-editor-{i:02}"),
                    paint_rules(view, &s, 1100.0, |r| r.edit(Some(1), rule)),
                );
            }
        }
        crate::paint_bench::report(bad.into_iter());
    }

    #[test]
    fn a_rule_that_opens_shows_its_whole_path_before_it_can_be_turned_on() {
        let _es = notchi_core::i18n::scoped(notchi_core::i18n::Lang::ES);
        let s = Settings::default();
        let (drawn, _) = paint_rules(rules_view(vec![opening_rule()]), &s, 600.0, |r| r.ask(0));
        let path = drawn.iter().find(|d| d.text.contains(LONG)).expect("la ruta entera");
        assert!(!path.cut, "{path:?}");
        assert!(drawn.iter().any(|d| d.text == "Encenderla"), "{drawn:?}");
        // En la lista sale apagada, aunque el archivo diga que está encendida.
        let (drawn, _) = paint_rules(rules_view(vec![opening_rule()]), &s, 900.0, |_| {});
        assert!(drawn.iter().any(|d| d.text.starts_with("Abre algo")), "{drawn:?}");
    }
}

/// La ventana de Configuración para el README, pintada sin abrirla.
#[cfg(test)]
mod readme_shots {
    use super::*;

    fn shot(section: Section, dark: bool, lang: notchi_core::i18n::Lang, name: &str) {
        if std::env::var_os("NOTCHI_DUMP").is_none() {
            return;
        }
        let _l = notchi_core::i18n::scoped(lang);
        let _hour = crate::clock::fixed();
        let live = Live::default();
        let env = sections::Env {
            displays: &[],
            devices: &[],
            skins: &[],
            windows_accent: None,
            live: &live,
        };
        let k = 2;
        let mut g = Gfx::software(96.0 * k as f32, HWND::default()).expect("Direct2D por software");
        let (pw, ph) = (SIZE.0 as i32 * k, SIZE.1 as i32 * k);
        g.set_surface(pw, ph).expect("DIB");
        let full = RECT {
            left: 0,
            top: 0,
            right: pw,
            bottom: ph,
        };
        let c = colors(dark);
        let (mut input, mut hits, mut ctl) = (Input::default(), Vec::new(), Ctl::default());
        for i in 0..30 {
            let mut canvas = g.begin(full).expect("begin");
            hits.clear();
            let now = i as f64 * 0.05;
            let mut ui = Ui::new(&mut canvas, &mut input, &mut hits, now);
            ctl.begin(c, now, SIZE);
            draw_window(&mut ui, c, SIZE, &Sidebar::new(), 0.0, false, section, false, &mut String::new());
            let panel = Rect::new(SIDEBAR_W, 0.0, SIZE.0 - SIDEBAR_W, SIZE.1);
            ui.c.clip(panel);
            let mut st = Settings::default();
            st.style = notchi_core::settings::Style::Liquid;
            sections::draw(&mut ui, &mut ctl, panel, 0.0, section, &st, &env);
            ui.c.unclip();
            ctl.finish(&mut ui);
            drop(canvas);
            g.end().expect("end");
        }
        crate::paint_bench::dump(&g, name);
    }

    #[test]
    fn readme_settings_en() {
        for (dark, t) in [(false, "light"), (true, "dark")] {
            shot(
                Section::Appearance,
                dark,
                notchi_core::i18n::Lang::EN,
                &format!("settings-look-{t}-en"),
            );
        }
    }

    #[test]
    fn readme_settings_es() {
        for (dark, t) in [(false, "light"), (true, "dark")] {
            shot(
                Section::Appearance,
                dark,
                notchi_core::i18n::Lang::ES,
                &format!("settings-look-{t}-es"),
            );
        }
    }
}
