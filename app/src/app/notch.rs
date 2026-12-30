//! Un notch: su ventana y todo lo que es suyo y no de la app. Los servicios,
//! los ajustes, las reglas y los avisos siguen en `App`, que atiende al que
//! tiene en `App::n` (D310).

use super::*;
use notchi_core::displays::Connected;

/// Con qué se dibujó un frame: si cambia, el siguiente es otro.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct DrawnAs {
    pub(super) scale: f32,
    pub(super) surface: Surface,
    pub(super) rtl: bool,
}

pub(super) struct Notch {
    pub(super) hwnd: HWND,
    /// Lo que enseña.
    pub(super) view: View,
    pub(super) input: Input,
    pub(super) hits: Vec<Hit>,
    /// El puntero está sobre la parte de la ventana que coge el ratón.
    pub(super) hovering: bool,
    pub(super) hover: HoverFsm,
    /// La pulsación actual empezó como doble clic (su clic se ignora).
    pub(super) dbl_press: bool,
    /// Un clic sobre el notch cerrado espera a `TIMER_CLICK` (D177).
    pub(super) click_wait: bool,
    /// Dónde estaba el puntero cuando terminó el último aviso: un
    /// `WM_MOUSEMOVE` en ese mismo punto no es un movimiento (D78).
    pub(super) peek_end_at: Option<Point>,
    /// Muescas de rueda acumuladas para cambiar de página.
    pub(super) wheel_acc: f32,
    pub(super) wheel_t: f64,
    pub(super) page_switch_t: f64,
    /// Cuándo cerró el notch por última vez el puntero al salir.
    pub(super) left_at: f64,
    pub(super) island: Island,
    pub(super) mode: Mode,
    pub(super) expanded: bool,
    /// El planificador está abierto (`Mode::Planner`).
    pub(super) planner_open: bool,
    /// El último frame tuvo movimiento real (contorno, animación, comandos).
    pub(super) last_motion: bool,
    /// Tiempo de animación del último frame (el vblank en que se mostró).
    pub(super) last_frame_t: f64,
    pub(super) drawn_as: DrawnAs,
    /// Hubo movimientos del puntero que no pintaron desde el último frame.
    pub(super) skipped: bool,
    pub(super) shown: bool,
    /// La página Shelf se veía en el frame anterior (al pasar a verse se
    /// comprueban sus rutas, D84).
    pub(super) shelf_visible: bool,
    /// Contenido del modo anterior, desapareciendo mientras el contorno cambia:
    /// (modo, instante de inicio, su geometría, la opacidad desde la que se funde).
    pub(super) outgoing: Option<(Mode, f64, Geom, f32)>,
    /// Escondido: algo a pantalla completa cubre su monitor (D93).
    pub(super) fullscreen: bool,
    /// Progreso de entrada y salida del HUD a pantalla completa.
    pub(super) hud_progress: f32,
    pub(super) hud_sampled: bool,
    pub(super) hud_wait_since: Option<f64>,
    /// Su pantalla ya no está: escondido hasta que vuelva o se quite (D341).
    pub(super) away: bool,
    pub(super) gfx: Gfx,
    /// La ventana tiene el tamaño del planificador: desde que se abre hasta
    /// que el contorno se asienta tras cerrarlo (D62).
    pub(super) big_surface: bool,
    pub(super) surface: Surface,
    /// Centro de la superficie en dp (de donde cuelga el notch).
    pub(super) cx: f32,
    /// Píxeles del lienzo dibujados el frame anterior (el siguiente los limpia).
    pub(super) prev_canvas_px: Option<RECT>,
    /// Renderer GPU: la última máscara de clics enviada a la ventana, y cuándo.
    pub(super) mask: Option<(HitMask, f64)>,
    pub(super) text_focus: bool,
    /// El cursor del campo enfocado en el último frame (dp), para el IME.
    pub(super) ime_caret: Option<Rect>,
    /// El teclado prestado: a quién se devuelve (D290).
    pub(super) keyboard: Keyboard,
    /// Una pulsación fuera de un campo quitó el cursor: el teclado vuelve a
    /// la otra ventana al terminar el clic, no al pulsar (D79).
    pub(super) blur_on_release: bool,
    /// Surrogate alto pendiente de WM_CHAR.
    pub(super) high_surrogate: Option<u16>,
    pub(super) monitor: MonitorInfo,
    /// Su pantalla es la principal.
    pub(super) primary: bool,
    /// Qué puesto tiene entre los notches (`displays::Resolved::on`).
    pub(super) order: usize,
    /// Enseña el aviso o el HUD de ahora (`App::peek`, `App::hud`; D351).
    pub(super) alert: bool,
    pub(super) clock: FrameClock,
    /// El último cristal dibujado era claro: tinta oscura, también mientras
    /// está congelado (D133).
    pub(super) glass_dark_ink: bool,
    /// El último frame llevaba el cristal vivo, y se puede guardar.
    pub(super) glass_seen: bool,
    /// Lo que espera a su primer cristal, desde que está a la vista (A413).
    pub(super) first_glass: notchi_core::glass::FirstGlass,
    /// El estilo del último frame, y si falta dibujar una vez el cristal del
    /// nuevo aunque la mascota duerma (A413).
    pub(super) drawn_style: Option<notchi_core::settings::Style>,
    pub(super) glass_due: bool,
    /// Con qué se pinta mientras espera: lo de antes, si venía de un estilo sin
    /// cristal; si no había nada a la vista, sigue sin verse.
    pub(super) held: Option<notchi_core::look::Look>,
    /// El cristal del Esmerilado y el Líquido: la copia de la pantalla y la
    /// exclusión de las capturas (D113).
    pub(super) glass: crate::glass::Glass,
}

impl Notch {
    /// El de la ventana `hwnd` en la pantalla `on`, cerrado y sin nada
    /// empezado. `gpu`, la de todos. `scale`, el tamaño del notch
    /// (`Painted::scale`): multiplica la escala del monitor.
    pub(super) fn new(
        hwnd: HWND,
        gpu: &Rc<GpuShared>,
        (monitor, on): (MonitorInfo, &Connected),
        st: &AppState,
        scale: f32,
    ) -> Result<Box<Self>> {
        let gfx = Gfx::new(monitor.dpi as f32 * scale, hwnd, gpu)?;
        let view = View::on(st, on.to_ref());
        Ok(Box::new(Self {
            hwnd,
            input: Input::default(),
            hits: Vec::new(),
            hovering: false,
            hover: HoverFsm::new(),
            dbl_press: false,
            click_wait: false,
            peek_end_at: None,
            wheel_acc: 0.0,
            wheel_t: 0.0,
            page_switch_t: 0.0,
            left_at: f64::NEG_INFINITY,
            island: Island::new(geom_for_mode(&Mode::Closed, st, &view, false)),
            view,
            mode: Mode::Closed,
            expanded: false,
            planner_open: false,
            last_motion: false,
            last_frame_t: 0.0,
            drawn_as: DrawnAs::default(),
            skipped: false,
            shown: false,
            shelf_visible: false,
            outgoing: None,
            fullscreen: false,
            hud_progress: 0.0,
            hud_sampled: false,
            hud_wait_since: None,
            away: false,
            gfx,
            big_surface: false,
            surface: Surface::default(),
            cx: 0.0,
            prev_canvas_px: None,
            mask: None,
            text_focus: false,
            ime_caret: None,
            keyboard: Keyboard::new(hwnd),
            blur_on_release: false,
            high_surrogate: None,
            monitor,
            primary: on.primary,
            order: 0,
            alert: false,
            clock: FrameClock::start(SendHwnd::new(hwnd), monitor.handle),
            glass_dark_ink: false,
            glass_seen: false,
            first_glass: Default::default(),
            drawn_style: None,
            glass_due: false,
            held: None,
            glass: crate::glass::Glass::new(glass_capture_test(
                std::env::var("STABAR_SIMULATE").ok().as_deref(),
                std::env::var("STABAR_GLASS_CAPTURE").ok().as_deref(),
            )),
        }))
    }

    /// No se ve: algo a pantalla completa lo tapa, o su pantalla no está.
    pub(super) fn hidden(&self) -> bool {
        self.fullscreen || self.away
    }
}
