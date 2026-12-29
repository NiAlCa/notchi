//! Estado compartido entre la app, las páginas y las actividades (sección 5.4 del diseño).

use crate::commands::Command;
use crate::events::LyricsResult;
use crate::gfx::Image;
use crate::pages::PageKind;
use notchi_core::datetime::LocalDateTime;
use notchi_core::geom::Color;
use notchi_core::lrc::Lyrics;
use notchi_core::music_watch::Heard;
use notchi_core::nowplaying::{media_kind, MediaKind};
use notchi_core::pomodoro::Pomodoro;
use notchi_core::settings::Settings;
use notchi_core::store::Store;
use notchi_core::timeline::Timeline;
use notchi_core::timer::Timer;

/// Lo que el notch muestra ahora mismo.
#[derive(Clone, Debug, PartialEq)]
pub enum Mode {
    /// Reposo: la mascota "Bolitas" en vez del cerrado (D101).
    Rest,
    /// Cerrado: reloj, batería, ecualizador.
    Closed,
    /// Abierto en una página.
    Open(PageKind),
    /// Letras: submodo de Música a 520 dp (plan posterior).
    Lyrics,
    /// Un aviso breve: de momento, el recordatorio de agua.
    Peek(PeekKind),
    /// Un HUD de teclado (plan posterior).
    Hud(HudKind),
    /// El planificador: el notch crece hasta `View::planner_size` y la
    /// ventana se agranda mientras está abierto (D62).
    Planner,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PeekKind {
    /// El recordatorio de un contador, por su id (0 = el Agua; D52, D194):
    /// con un botón que apunta; dura lo de `alerts` (20 s de serie).
    Counter(u32),
    /// "Time's up" de una tarea (spec 6.4, D75): Snooze y Done.
    Task(u64),
    /// "¿Iniciar Notchi con Windows?", una vez, como complemento de Rusty
    /// Files (D510): No y Sí.
    AskAutostart,
    /// "Bienvenido a Notchi", con Configurar: la bienvenida, cuando no toca
    /// abrir su ventana (D182).
    Welcome,
    /// El aspecto de serie nuevo, una vez, a quien venía de antes: Ahora no y
    /// Ver (D182).
    NewLook,
    /// Algo no se está guardando, una vez por causa; Configuración lo dice
    /// mientras dure (D390).
    Unsaved(notchi_core::unsaved::Cause),
    /// Se tocó "Iniciar con Windows" y Windows o el antivirus no lo dejaron,
    /// sin Configuración delante para decirlo (D450).
    AutostartRefused,
    /// El cargador entró (`charging`) o salió, con el porcentaje si se sabe.
    Charger { charging: bool, percent: Option<u8> },
    /// Unos auriculares Bluetooth se conectaron.
    Headphones { name: String, battery: Option<u8> },
    /// Internet se perdió o volvió (`name`: la Wi-Fi; None con cable).
    Network { online: bool, name: Option<String> },
    /// Un dispositivo bajó del umbral de batería (spec de dispositivos, 6.4).
    LowBattery {
        name: String,
        kind: notchi_core::devices::DeviceKind,
        percent: u8,
    },
    /// Empieza una canción (aviso nuevo, apagado de serie; D179).
    Song { title: String, artist: String },
    /// La batería del equipo baja (`low`) o llena (D179).
    PcBattery { low: bool, percent: u8 },
    /// El de una regla, con el texto que escribió el usuario (D186).
    Rule { text: String },
}

/// Un HUD compacto de 220×36 (spec de avisos y HUDs, 5.2; D92).
#[derive(Clone, Debug, PartialEq)]
pub enum HudKind {
    Volume {
        level: u8,
        muted: bool,
    },
    Brightness(u8),
    CapsLock(bool),
    /// El nombre corto ("SPA") y el de la distribución ("Spanish").
    Language {
        short: String,
        layout: String,
    },
}

/// Estado de energía del PC (batería y cargador).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PowerState {
    pub percent: Option<u8>,
    /// La batería se está cargando (el rayo del anillo).
    pub charging: bool,
    pub has_battery: bool,
    /// El cargador está enchufado (`ACLineStatus`), cargue o no: con la
    /// batería llena o un límite de carga, `charging` se apaga (D89).
    pub ac_online: bool,
}

/// La sesión multimedia que el notch muestra (sección 5.7 del diseño).
#[derive(Clone, Debug)]
pub struct MediaSession {
    /// AUMID o nombre del exe que informa a los controles multimedia.
    pub app_id: String,
    /// Nombre legible del reproductor ("Spotify", "YouTube").
    pub app_name: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub art: Option<Image>,
    /// Color de acento sacado de la carátula.
    pub art_color: Option<Color>,
    pub timeline: Timeline,
    pub can_prev: bool,
    pub can_next: bool,
    pub can_play_pause: bool,
    pub can_seek: bool,
    /// La app informa que es un vídeo (los navegadores Chromium no lo hacen).
    pub reported_video: bool,
    /// Suena sin título: `title` es el nombre de la app (D160).
    pub untitled: bool,
    /// Viene detrás de un vídeo y aún no se sabe su miniatura:
    /// mientras, se enseña como vídeo, para no cambiar dos veces de disposición.
    pub video_pending: bool,
    /// Ya llegó su carátula, o se sabe que no la tiene. Mientras no, `art` es la
    /// de la anterior, si la había (D615).
    pub art_known: bool,
    /// Identifica la canción: carátulas y letras que lleguen tarde para otra
    /// clave se descartan.
    pub track_key: String,
}

impl MediaSession {
    /// La identidad de una canción: título y artista. El álbum no cuenta
    /// (O28, D122): YouTube Music lo publica un momento después, y con él en
    /// la clave la canción "cambiaba" (carátula decodificada dos veces, la
    /// letra pedida de nuevo).
    pub fn make_track_key(title: &str, artist: &str, _album: &str) -> String {
        format!("{}\u{1}{}", title.trim(), artist.trim())
    }

    pub fn is_playing(&self) -> bool {
        self.timeline.playing
    }

    /// Si se enseña como un vídeo (D156). La miniatura llega después que el
    /// título, y con ella puede pasar de canción a vídeo.
    /// Lo que oyen las reglas de música: un vídeo no lo es, y sin carátula aún
    /// no se sabe si lo es (D156).
    pub fn heard(&self) -> Heard<'_> {
        if !self.is_playing() || self.is_video() {
            Heard::Nothing
        } else if !self.art_known {
            Heard::Unsure
        } else {
            Heard::Music((!self.untitled && !self.title.is_empty()).then_some(self.track_key.as_str()))
        }
    }

    /// Hay carátula o miniatura que enseñar.
    pub fn has_cover(&self) -> bool {
        self.art.is_some()
    }

    pub fn is_video(&self) -> bool {
        let art = self.art.as_ref().map(|a| (a.width, a.height));
        self.video_pending || media_kind(self.reported_video, art) == MediaKind::Video
    }
}

/// En qué punto está la búsqueda de la letra de la canción actual.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum LyricsStatus {
    #[default]
    Idle,
    Loading,
    Found,
    Instrumental,
    NotFound,
    Error(String),
}

/// La letra de la canción actual (sección 5.8 del diseño).
#[derive(Clone, Debug, Default)]
pub struct LyricsState {
    pub track_key: String,
    pub status: LyricsStatus,
    pub lyrics: Option<Lyrics>,
    /// De dónde salió ("LRCLIB").
    #[allow(dead_code)] // va en el `Debug` del log; la interfaz aún no lo muestra (D23)
    pub source: String,
}

/// Volumen maestro de Windows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VolumeState {
    /// 0..=1.
    pub level: f32,
    pub muted: bool,
    /// Ya se recibió un primer informe.
    pub known: bool,
}

/// Aplica un informe de la sesión multimedia. Devuelve `true` si cambió la
/// canción (o apareció o desapareció la sesión): entonces la letra se
/// reinicia; la carátula de antes se queda hasta saberse la suya (D615).
pub fn apply_media(st: &mut AppState, session: Option<MediaSession>) -> bool {
    let changed = match (&st.media, &session) {
        (None, None) => false,
        (Some(a), Some(b)) => a.track_key != b.track_key,
        _ => true,
    };
    match (st.media.take(), session) {
        (Some(old), Some(mut new)) if !changed => {
            if new.art.is_none() {
                new.art = old.art;
                new.art_color = old.art_color;
                new.video_pending = old.video_pending;
                new.art_known = old.art_known;
            }
            st.media = Some(new);
        }
        (Some(old), Some(mut new)) => {
            // Hasta saber la suya, la de antes y en su disposición (D615).
            if new.art.is_none() && !new.art_known {
                new.video_pending = old.is_video() && old.art.is_some();
                new.art_color = old.art_color;
                new.art = old.art;
            }
            st.media = Some(new);
        }
        (_, new) => st.media = new,
    }
    if changed {
        st.lyrics = LyricsState::default();
    }
    changed
}

/// Carátula para `track_key`: solo entra si sigue siendo la canción actual.
pub fn apply_art(st: &mut AppState, track_key: &str, art: Option<Image>) {
    if let Some(m) = st.media.as_mut().filter(|m| m.track_key == track_key) {
        m.art_color = art.as_ref().map(|a| a.accent_color().for_island_accent());
        m.art = art;
        m.video_pending = false;
        m.art_known = true;
    }
}

/// Resultado de la búsqueda de letra para `track_key`: solo entra si sigue
/// siendo la canción actual.
pub fn apply_lyrics(st: &mut AppState, track_key: &str, result: LyricsResult) {
    if st.media.as_ref().is_none_or(|m| m.track_key != track_key) {
        return;
    }
    let (status, lyrics, source) = match result {
        LyricsResult::Found { lyrics, source } => (LyricsStatus::Found, Some(lyrics), source),
        LyricsResult::Instrumental => (LyricsStatus::Instrumental, None, String::new()),
        LyricsResult::NotFound => (LyricsStatus::NotFound, None, String::new()),
        LyricsResult::Error(e) => (LyricsStatus::Error(e), None, String::new()),
    };
    st.lyrics = LyricsState {
        track_key: track_key.to_string(),
        status,
        lyrics,
        source,
    };
}

/// Estado transitorio de las páginas (desplazamientos, campos de texto…).
#[derive(Debug, Default)]
pub struct PageUiState {
    pub header: crate::pages::header::HeaderUi,
    pub music: crate::pages::music::MusicUi,
    pub lyrics: crate::pages::lyrics::LyricsUi,
    pub todo: crate::pages::todo::TodoUi,
    pub planner: crate::pages::planner::PlannerUi,
    pub shelf: crate::pages::shelf::ShelfUi,
    pub clipboard: crate::pages::clipboard::ClipUi,
    pub desktops: crate::pages::desktops::DesktopsUi,
    /// La primera fila que se ve de la lista de Recursos (la rueda la mueve).
    pub resources_first: usize,
}

impl PageUiState {
    /// Lo que se anima en las páginas sigue desde `t` si su último frame es
    /// anterior; lo que aún no se ha pintado no tiene desde cuándo.
    pub fn resume_from(&mut self, t: f64) {
        for last in [&mut self.header.last_t, &mut self.music.last_t] {
            if *last != 0.0 {
                *last = last.max(t);
            }
        }
    }
}

/// Lo que enseña un notch: es suyo, no de la app (D310).
pub struct View {
    /// Su pantalla.
    pub on: notchi_core::displays::DisplayRef,
    /// La página encendida que no sale en esta pantalla, si la hay: la de
    /// escritorios con "Mostrar en" (D362). La decide `App::place_desktops`.
    pub without: Option<PageKind>,
    pub page: PageKind,
    /// El contador que enseña la página de los contadores, por su id (D194);
    /// uno que ya no va en ella, el primero (`pages::counter_on`).
    pub counter: u32,
    /// El ancho que piden las piezas del notch cerrado (D126, D175): lo apunta
    /// el dibujo y lo usa la geometría del frame siguiente.
    pub closed_w: f32,
    /// Las piezas que se ven en el notch cerrado (Nada donde no hay): las de
    /// segundos y el Pomodoro arman `TIMER_CLOSED`.
    pub closed_seen: [notchi_core::closed_layout::Piece; 3],
    /// Lo opaca que es la placa de los puntos de página sobre el cristal de
    /// este frame (0: no hace falta, D613).
    pub plate: f32,
    /// Tamaño del planificador en dp: 760×460, o menos si no cabe en el área
    /// de trabajo del monitor (lo calcula `layout_surface`).
    pub planner_size: (f32, f32),
    /// Un arrastre de archivos está sobre el notch: lo que pasaría al
    /// soltarlo (la página Shelf enseña la zona de soltar, D83).
    pub drop_zone: Option<notchi_core::shelf::DropVerdict>,
}

impl View {
    /// El de un notch recién creado en la pantalla `on`, con la página de la
    /// última vez en cualquiera de ellos.
    pub fn on(st: &AppState, on: notchi_core::displays::DisplayRef) -> Self {
        let page = PageKind::from_key(&st.store.last_page).unwrap_or(PageKind::Music);
        Self {
            // La página guardada puede estar apagada (D104).
            page: crate::pages::next_enabled_page(page, &st.settings, None),
            on,
            without: None,
            counter: notchi_core::counter::WATER,
            closed_w: 0.0,
            closed_seen: [notchi_core::closed_layout::Piece::Nothing; 3],
            plate: 0.0,
            planner_size: (crate::pages::PLANNER_W, crate::pages::PLANNER_H),
            drop_zone: None,
        }
    }

    /// El de una pantalla cualquiera, para los bancos de pintado.
    #[cfg(test)]
    pub fn new(st: &AppState) -> Self {
        Self::on(st, Default::default())
    }
}

pub struct AppState {
    pub settings: Settings,
    pub store: Store,
    pub power: PowerState,
    pub ui: PageUiState,
    pub cmds: Vec<Command>,
    /// Sube con cada cambio de `store` que se guarda: las vistas calculadas
    /// de las tareas se rehacen solo entonces (O25).
    pub store_rev: u64,
    /// El título de la canción del notch cerrado, que se desplaza una vez.
    pub closed_title: notchi_core::marquee::Pass,
    /// El movimiento va reducido (D181): lo pone cada frame.
    pub calm: bool,
    /// Segundos monotónicos del frame actual.
    pub now: f64,
    pub eq_peak: Option<f32>,
    pub eq_next: f64,
    pub eq_accent: Option<Color>,
    /// Hora local del frame actual.
    pub local: LocalDateTime,
    /// Reloj de pared del frame actual (segundos Unix), el del Pomodoro.
    pub wall: f64,
    /// El Pomodoro.
    pub pomodoro: Pomodoro,
    /// La cuenta atrás, el cronómetro y cuál se ve. Lo que está contando se
    /// guarda en `store.timer` (`App::keep_timers`) y vuelve al arrancar
    /// (D189).
    pub timer: Timer,
    /// Lo que dice la clave Run (None hasta que se lee).
    pub autostart: Option<bool>,
    /// La sesión multimedia activa, si hay.
    pub media: Option<MediaSession>,
    /// La canción en pausa que sonó, y desde cuándo (D612).
    pub cover_hold: notchi_core::closed_layout::CoverHold,
    pub lyrics: LyricsState,
    pub volume: VolumeState,
    /// Lo que se sabe de cada ruta del Shelf (tamaño, carpeta, si falta),
    /// por ruta tal como está guardada; vacío hasta que el trabajador
    /// contesta.
    pub shelf_info: std::collections::HashMap<String, notchi_core::shelf::PathInfo>,
    /// La mascota, mientras el notch está en reposo (D101).
    pub mascot: Option<notchi_core::mascot::Mascot>,
    /// La batería de los dispositivos, unidas sus fuentes.
    pub devices: notchi_core::devices::DeviceBook,
    /// Qué dispositivos ya avisaron de batería baja.
    pub low_battery: notchi_core::devices::alert::LowBatteryWatch,
    /// Cuándo se pidió la última ronda de lecturas (segundos monótonos).
    pub devices_round_s: Option<f64>,
    /// Miniaturas del Shelf por ruta: la ruta está desde que se pide, con
    /// None mientras se espera o si no hay miniatura (D84).
    pub shelf_thumbs: std::collections::HashMap<String, Option<Image>>,
    /// El historial del portapapeles (D142): en memoria; en `clipboard.json`
    /// solo con `keep_clipboard`.
    pub clips: notchi_core::cliphist::ClipHistory,
    /// La última foto de los escritorios: solo mientras su página se ve (D361).
    pub desktops: Option<std::sync::Arc<notchi_core::desktops::Board>>,
    /// Si aquí se puede cambiar de escritorio, por lo que ha pasado al intentarlo.
    pub desktop_means: notchi_core::desktops::Means,
    /// Iconos de las apps de esa página, por programa, como `shelf_thumbs`.
    pub app_icons: std::collections::HashMap<String, Option<Image>>,
    /// Lo que enseña la página de recursos (`App::show_resources`).
    pub resources: crate::pages::resources::Board,
    /// Los recursos del notch cerrado, los que se han pedido alguna vez; `None`,
    /// este PC no lo da.
    pub chips: notchi_core::resources::Chips,
}

impl AppState {
    /// Apunta si la canción de `media` suena o se quedó en pausa (D612): con
    /// cada informe que pueda cambiarlo.
    pub fn hear_cover(&mut self, now: f64) {
        let m = self.media.as_ref();
        self.cover_hold
            .hear(now, m.map(|m| (m.app_id.as_str(), m.is_playing(), m.is_video())));
    }

    /// Si el PC va con batería.
    pub fn on_battery(&self) -> bool {
        notchi_core::settings::on_battery(self.power.has_battery, self.power.ac_online)
    }

    /// Dentro de cuántos segundos deja la carátula en pausa su sitio a la
    /// batería, si la hay debajo y va a volver.
    pub fn cover_wake(&self, now: f64) -> Option<f64> {
        let on_battery = self.on_battery();
        let c = self.settings.closed_live(on_battery);
        let left = self.cover_hold.wake(now, c.cover_wait(on_battery))?;
        (self.power.has_battery && c.cover_hides_battery()).then_some(left)
    }

    /// Olvida los dispositivos (al apagar su batería): sin anillos fantasma
    /// al volver a encenderla.
    pub fn forget_devices(&mut self) {
        self.devices.clear();
        self.low_battery = Default::default();
        self.devices_round_s = None;
    }

    /// Pasa los límites de los ajustes a lo que los cumple (D187): al
    /// arrancar y cada vez que cambian los ajustes.
    pub fn apply_limits(&mut self) {
        let l = self.settings.limits;
        self.store.shelf.limits = l;
        self.store.todo.limits = l;
        self.clips.limits = l;
    }

    pub fn new(settings: Settings, store: Store) -> Self {
        let pomodoro = Pomodoro::new(settings.pomodoro.clone());
        let mut st = Self {
            settings,
            store,
            power: PowerState::default(),
            ui: PageUiState::default(),
            cmds: Vec::new(),
            store_rev: 0,
            closed_title: Default::default(),
            calm: false,
            now: 0.0,
            eq_peak: None,
            eq_next: 0.,
            eq_accent: None,
            local: LocalDateTime::default(),
            wall: 0.0,
            pomodoro,
            timer: Timer::default(),
            autostart: None,
            media: None,
            cover_hold: Default::default(),
            lyrics: LyricsState::default(),
            volume: VolumeState::default(),
            shelf_info: std::collections::HashMap::new(),
            mascot: None,
            devices: Default::default(),
            low_battery: Default::default(),
            devices_round_s: None,
            shelf_thumbs: std::collections::HashMap::new(),
            clips: Default::default(),
            desktops: None,
            desktop_means: Default::default(),
            app_icons: std::collections::HashMap::new(),
            resources: Default::default(),
            chips: Vec::new(),
        };
        st.apply_limits();
        st
    }

    pub fn cmd(&mut self, c: Command) {
        self.cmds.push(c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::LyricsResult;
    use crate::gfx::ImageData;
    use notchi_core::lrc::Lyrics;

    #[test]
    fn startup_page_skips_a_turned_off_page() {
        let mut settings = Settings::default();
        settings.pages.water = false;
        let store = Store {
            last_page: "water".into(),
            ..Store::default()
        };
        assert_eq!(View::new(&AppState::new(settings, store)).page, PageKind::Shelf);
    }

    fn session(title: &str, artist: &str) -> MediaSession {
        MediaSession {
            app_id: "Spotify.exe".into(),
            app_name: "Spotify".into(),
            title: title.into(),
            artist: artist.into(),
            album: String::new(),
            art: None,
            art_color: None,
            timeline: Timeline::default(),
            can_prev: true,
            can_next: true,
            can_play_pause: true,
            can_seek: true,
            reported_video: false,
            untitled: false,
            video_pending: false,
            art_known: false,
            track_key: MediaSession::make_track_key(title, artist, ""),
        }
    }

    /// Una imagen negra de `w`×`h`.
    fn art(w: u32, h: u32) -> Option<Image> {
        Some(ImageData::new(w, h, vec![0; (w * h * 4) as usize]))
    }

    #[test]
    fn a_wide_thumbnail_turns_the_session_into_a_video() {
        let mut st = AppState::new(Settings::default(), Store::default());
        let a = session("A", "X");
        apply_media(&mut st, Some(a.clone()));
        assert!(!st.media.as_ref().unwrap().is_video());
        apply_art(&mut st, &a.track_key, art(110, 62));
        assert!(st.media.as_ref().unwrap().is_video());
        // Un informe nuevo de la misma pista no lo devuelve a música.
        apply_media(&mut st, Some(a));
        assert!(st.media.as_ref().unwrap().is_video());
    }

    #[test]
    fn a_session_is_music_only_once_its_art_is_known() {
        let mut st = AppState::new(Settings::default(), Store::default());
        let mut a = session("A", "X");
        apply_media(&mut st, Some(a.clone()));
        let heard = |st: &AppState| format!("{:?}", st.media.as_ref().unwrap().heard());
        assert_eq!(heard(&st), "Nothing", "en pausa");
        a.timeline.playing = true;
        apply_media(&mut st, Some(a.clone()));
        assert_eq!(heard(&st), "Unsure");
        // La miniatura de un vídeo.
        apply_art(&mut st, &a.track_key, art(110, 62));
        assert_eq!(heard(&st), "Nothing");
        // Otro informe de la misma con carátula cuadrada, o sin ella.
        apply_art(&mut st, &a.track_key, None);
        apply_media(&mut st, Some(a.clone()));
        assert_eq!(heard(&st), format!("Music(Some({:?}))", a.track_key));
        // La siguiente vuelve a empezar; una sin título no dice cuál es.
        let mut b = session("B", "X");
        (b.timeline.playing, b.untitled) = (true, true);
        apply_media(&mut st, Some(b.clone()));
        assert_eq!(heard(&st), "Unsure");
        apply_art(&mut st, &b.track_key, art(62, 62));
        assert_eq!(heard(&st), "Music(None)");
    }

    #[test]
    fn the_next_video_does_not_flash_as_a_song() {
        let mut st = AppState::new(Settings::default(), Store::default());
        apply_media(&mut st, Some(session("A", "X")));
        apply_art(&mut st, &session("A", "X").track_key, art(110, 62));
        // La siguiente de la misma app sigue como vídeo hasta saberse...
        let b = session("B", "X");
        apply_media(&mut st, Some(b.clone()));
        assert!(st.media.as_ref().unwrap().is_video());
        apply_media(&mut st, Some(b.clone()));
        assert!(st.media.as_ref().unwrap().is_video(), "otro informe de la misma");
        // ...y con su carátula cuadrada es una canción.
        apply_art(&mut st, &b.track_key, art(62, 62));
        assert!(!st.media.as_ref().unwrap().is_video());
    }

    #[test]
    fn the_next_song_keeps_the_place_of_the_cover() {
        let mut st = AppState::new(Settings::default(), Store::default());
        apply_media(&mut st, Some(session("A", "X")));
        assert!(!st.media.as_ref().unwrap().has_cover(), "la primera, cuando llega");
        apply_art(&mut st, &session("A", "X").track_key, art(62, 62));
        let color = st.media.as_ref().unwrap().art_color;
        // Aunque la siguiente suene en otra aplicación.
        let mut b = session("B", "X");
        b.app_id = "otra.exe".into();
        apply_media(&mut st, Some(b.clone()));
        apply_media(&mut st, Some(b.clone()));
        let m = st.media.as_ref().unwrap();
        assert!(m.has_cover() && !m.art_known && !m.is_video(), "la de antes");
        assert!(m.art_color.is_some() && m.art_color == color);
        apply_art(&mut st, &b.track_key, None);
        assert!(!st.media.as_ref().unwrap().has_cover(), "no tiene: la de antes se va");
        apply_media(&mut st, Some(session("C", "X")));
        assert!(!st.media.as_ref().unwrap().has_cover(), "ni se guarda para la siguiente");
        // La sesión se cerró de verdad: no queda nada.
        apply_art(&mut st, &session("C", "X").track_key, art(62, 62));
        apply_media(&mut st, None);
        apply_media(&mut st, Some(session("D", "X")));
        assert!(!st.media.as_ref().unwrap().has_cover());
    }

    #[test]
    fn a_video_without_thumbnail_leaves_nothing_to_hold() {
        let mut st = AppState::new(Settings::default(), Store::default());
        let mut a = session("A", "X");
        a.reported_video = true;
        apply_media(&mut st, Some(a));
        // La anterior no enseñaba miniatura: no hay sitio que guardar.
        apply_media(&mut st, Some(session("B", "X")));
        assert!(!st.media.as_ref().unwrap().video_pending);
    }

    #[test]
    fn a_track_without_art_after_a_video_is_a_song() {
        let mut st = AppState::new(Settings::default(), Store::default());
        apply_media(&mut st, Some(session("A", "X")));
        apply_art(&mut st, &session("A", "X").track_key, art(110, 62));
        let b = session("B", "X");
        apply_media(&mut st, Some(b.clone()));
        apply_art(&mut st, &b.track_key, None);
        assert!(!st.media.as_ref().unwrap().is_video());
    }

    #[test]
    fn a_song_with_the_last_videos_thumbnail_is_corrected() {
        // Algunos reproductores publican primero la miniatura anterior.
        let mut st = AppState::new(Settings::default(), Store::default());
        let a = session("A", "X");
        apply_media(&mut st, Some(a.clone()));
        apply_art(&mut st, &a.track_key, art(110, 62));
        apply_art(&mut st, &a.track_key, art(62, 62));
        assert!(!st.media.as_ref().unwrap().is_video());
    }

    #[test]
    fn a_reported_video_needs_no_thumbnail() {
        let mut v = session("A", "X");
        v.reported_video = true;
        assert!(v.is_video());
        v.art = art(62, 62);
        assert!(v.is_video());
    }

    #[test]
    fn a_new_track_resets_lyrics_and_keeps_the_art_until_its_own() {
        let mut st = AppState::new(Settings::default(), Store::default());
        let a = session("A", "X");
        assert!(apply_media(&mut st, Some(a.clone())));
        apply_art(&mut st, &a.track_key, Some(ImageData::new(1, 1, vec![0, 0, 0, 255])));
        assert!(st.media.as_ref().unwrap().art.is_some());
        // Misma canción, informe nuevo sin carátula: la conserva.
        assert!(!apply_media(&mut st, Some(session("A", "X"))));
        assert!(st.media.as_ref().unwrap().art.is_some());
        // Otra canción: letra fuera, y la carátula de antes hasta la suya.
        st.lyrics.status = LyricsStatus::Found;
        assert!(apply_media(&mut st, Some(session("B", "X"))));
        assert!(st.media.as_ref().is_some_and(|m| m.art.is_some() && !m.art_known));
        assert_eq!(st.lyrics.status, LyricsStatus::Idle);
    }

    #[test]
    fn an_album_that_arrives_late_is_the_same_song() {
        assert_eq!(
            MediaSession::make_track_key("A", "X", "Álbum"),
            MediaSession::make_track_key("A", "X", "")
        );
        assert_ne!(
            MediaSession::make_track_key("A", "X", ""),
            MediaSession::make_track_key("A", "Y", "")
        );
    }

    #[test]
    fn late_art_and_lyrics_for_an_old_track_are_dropped() {
        let mut st = AppState::new(Settings::default(), Store::default());
        apply_media(&mut st, Some(session("B", "X")));
        let old = MediaSession::make_track_key("A", "X", "");
        apply_art(&mut st, &old, Some(ImageData::new(1, 1, vec![0; 4])));
        assert!(st.media.as_ref().unwrap().art.is_none());
        apply_lyrics(
            &mut st,
            &old,
            LyricsResult::Found {
                lyrics: Lyrics::plain("la\nla\nla\nla"),
                source: "LRCLIB".into(),
            },
        );
        assert_eq!(st.lyrics.status, LyricsStatus::Idle);
        // Para la canción actual sí entra.
        let cur = st.media.as_ref().unwrap().track_key.clone();
        apply_lyrics(&mut st, &cur, LyricsResult::Instrumental);
        assert_eq!(st.lyrics.status, LyricsStatus::Instrumental);
    }

    #[test]
    fn nothing_playing_clears_everything() {
        let mut st = AppState::new(Settings::default(), Store::default());
        apply_media(&mut st, Some(session("A", "X")));
        st.lyrics.status = LyricsStatus::Loading;
        assert!(apply_media(&mut st, None));
        assert!(st.media.is_none() && st.lyrics.lyrics.is_none());
        assert_eq!(st.lyrics.status, LyricsStatus::Idle);
    }
}

#[cfg(test)]
mod device_tests {
    use super::*;
    use notchi_core::devices::{Battery, DeviceId, DeviceKind, DeviceReading, Source};

    #[test]
    fn forget_devices_clears_all() {
        let mut st = AppState::new(Settings::default(), Store::default());
        st.devices.upsert(
            DeviceReading {
                id: DeviceId("ctr:x".into()),
                source: Source::Vendor,
                name: "X".into(),
                kind: DeviceKind::Mouse,
                battery: Some(Battery {
                    percent: 5,
                    charging: None,
                }),
                asleep: false,
            },
            1.0,
        );
        st.devices_round_s = Some(1.0);
        st.forget_devices();
        assert!(st.devices.all().is_empty());
        assert_eq!(st.devices_round_s, None);
    }
}
