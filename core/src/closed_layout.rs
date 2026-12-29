//! El notch cerrado a medida (plan de Configuración, 6.1; D175): qué pieza va
//! en cada una de las tres ranuras, qué la sustituye mientras pasa algo, cuánto
//! mide el notch y dónde va cada pieza cuando no cabe todo. Puro: la app mide
//! los textos y pinta.

use crate::closed_formats::Formats;
use crate::i18n::Text;
use crate::resources::Kind;
use serde::{Serialize, Serializer};
use serde_json::Value;

/// Lo que puede ir en una ranura.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Piece {
    #[default]
    Nothing,
    Time,
    TimeSeconds,
    Date,
    DateTime,
    Battery,
    Equalizer,
    /// La miniatura de un vídeo.
    VideoThumb,
    /// La carátula de una canción (D461).
    Cover,
    Song,
    Pomodoro,
    PomodoroSeconds,
    Water,
    Tasks,
    DeviceBattery,
    /// Un recurso del PC, de [`Kind::PIECES`] (D372).
    Resource(Kind),
    /// Un contador del usuario, por su id (D194).
    Counter(u32),
}

/// El prefijo del nombre de un contador en el archivo.
const COUNTER: &str = "counter=";

/// La primera opción de una regla de "Comportamiento predeterminado".
pub const NO_CHANGE: Text = Text::new("No change");

impl Piece {
    /// Las que hay siempre, en su orden, con su nombre en el archivo y el de
    /// Configuración; detrás van los contadores.
    pub const ALL: [(Piece, &str, Text); 20] = [
        (Piece::Nothing, "nothing", Text::new("Nothing")),
        (Piece::Time, "time", Text::new("Time")),
        (Piece::TimeSeconds, "time_seconds", Text::new("Time with seconds")),
        (Piece::Date, "date", Text::new("Date")),
        (Piece::DateTime, "date_time", Text::new("Date and time")),
        (Piece::Battery, "battery", Text::new("PC battery")),
        (Piece::Equalizer, "equalizer", Text::new("Equalizer")),
        (Piece::VideoThumb, "video_thumb", Text::new("Video thumbnail")),
        (Piece::Cover, "cover", Text::new("Song cover")),
        (Piece::Song, "song", Text::new("Song")),
        (Piece::Pomodoro, "pomodoro", Text::new("Pomodoro")),
        (Piece::PomodoroSeconds, "pomodoro_seconds", Text::new("Pomodoro with seconds")),
        (Piece::Water, "water", Text::new("Water")),
        (Piece::Tasks, "tasks", Text::new("Tasks left today")),
        (Piece::DeviceBattery, "device_battery", Text::new("Device battery")),
        (Piece::Resource(Kind::Cpu), "cpu", Text::new("Processor")),
        (Piece::Resource(Kind::Memory), "memory", Text::new("Memory")),
        (Piece::Resource(Kind::Network), "network", Text::new("Network")),
        (Piece::Resource(Kind::Disk), "disk", Text::new("Disk")),
        (Piece::Resource(Kind::Space), "space", Text::new("Disk space")),
    ];

    pub fn name(self) -> String {
        match (self, self.index(&[])) {
            (Piece::Counter(id), _) => format!("{COUNTER}{id}"),
            (_, i) => Piece::ALL[i].1.to_string(),
        }
    }

    /// Las opciones de una ranura: las de siempre y los contadores.
    pub fn labels(counters: &[crate::counter::Counter]) -> Vec<&str> {
        let own = counters.iter().map(|c| c.title());
        Piece::ALL.iter().map(|p| p.2.get()).chain(own).collect()
    }

    /// Su nombre en Configuración; un contador lleva el suyo.
    pub fn label(self) -> &'static str {
        Piece::ALL[self.index(&[])].2.get()
    }

    /// Su sitio entre esas opciones; un contador que no está, Nada.
    pub fn index(self, counters: &[crate::counter::Counter]) -> usize {
        match self {
            Piece::Counter(id) => counters.iter().position(|c| c.id == id).map_or(0, |i| Piece::ALL.len() + i),
            p => Piece::ALL.iter().position(|q| q.0 == p).unwrap_or(0),
        }
    }

    pub fn from_index(i: usize, counters: &[crate::counter::Counter]) -> Piece {
        let own = |c: &crate::counter::Counter| Piece::Counter(c.id);
        let own = i.checked_sub(Piece::ALL.len()).and_then(|i| counters.get(i)).map(own);
        Piece::ALL.get(i).map(|p| p.0).or(own).unwrap_or_default()
    }

    /// La pieza de un nombre del archivo; uno desconocido es Nada.
    pub fn from_name(s: &str) -> Piece {
        if let Some(id) = s.strip_prefix(COUNTER) {
            return id.parse().map_or(Piece::Nothing, Piece::Counter);
        }
        Piece::ALL.iter().find(|p| p.1 == s).map_or(Piece::Nothing, |p| p.0)
    }

    /// Si se pinta como un texto (que la app mide).
    pub fn is_text(self) -> bool {
        matches!(
            self,
            Piece::Time
                | Piece::TimeSeconds
                | Piece::Date
                | Piece::DateTime
                | Piece::Song
                | Piece::Pomodoro
                | Piece::PomodoroSeconds
                | Piece::Tasks
                | Piece::Resource(_)
        )
    }

    /// Si puesta en una ranura necesita saber lo que suena.
    pub fn watches_media(self) -> bool {
        matches!(self, Piece::Equalizer | Piece::Song | Piece::Cover)
    }

    /// El recurso que enseña, si es de esas.
    pub fn resource(self) -> Option<Kind> {
        match self {
            Piece::Resource(k) => Some(k),
            _ => None,
        }
    }
}

names! {
    /// Una de las tres ranuras. Sus nombres son también los títulos de sus filas.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum Slot {
        Left = "left" => Text::new("Left"),
        #[default]
        Center = "center" => Text::new("Center"),
        Right = "right" => Text::new("Right"),
    }
}

pub const SLOT_LABELS: [Text; 3] = Slot::LABELS;

impl Slot {
    pub fn from_index(i: usize) -> Slot {
        Slot::ALL.get(i).copied().unwrap_or_default()
    }
}

names! {
    /// El ancho del notch cerrado.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum Width {
        /// Lo que pidan las piezas: como mínimo [`NORMAL_W`], como mucho [`AUTO_MAX`].
        #[default]
        Auto = "auto" => Text::new("Automatic"),
        Compact = "compact" => Text::new("Compact"),
        Normal = "normal" => Text::new("Normal"),
        Wide = "wide" => Text::new("Wide"),
    }
}

pub const WIDTH_LABELS: [Text; 4] = Width::LABELS;

names! {
    /// Cuánto se queda la carátula de una canción en pausa antes de que vuelva
    /// la batería que tapa (D612).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum CoverPause {
        AtOnce = "at_once",
        One = "1",
        Three = "3",
        Five = "5",
        Ten = "10",
        Thirty = "30",
        Never = "never",
    }
}

impl CoverPause {
    /// En minutos; sin ellos, no vuelve hasta que se cierre el reproductor.
    pub fn minutes(self) -> Option<u32> {
        match self {
            CoverPause::AtOnce => Some(0),
            CoverPause::Never => None,
            n => n.name().parse().ok(),
        }
    }
}

/// La canción que Notchi oyó sonar y ahora está en pausa: su carátula se queda
/// un rato en el sitio de la batería (D612). El reloj, en segundos monótonos,
/// lo pone quien llama.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CoverHold {
    /// La app que sonó.
    app: String,
    state: Hold,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Hold {
    /// Nada que sonara: ni una canción ya en pausa al llegar, ni un vídeo.
    #[default]
    Nothing,
    Playing,
    /// En pausa desde `since`; `back`: la batería volvió y ya no se va aunque
    /// cambie el plazo.
    Paused {
        since: f64,
        back: bool,
    },
}

impl CoverHold {
    /// Lo que hay ahora: la app, si suena y si es un vídeo. La pausa cuenta
    /// desde la primera vez que se ve; otra canción de la misma app, sin sonar,
    /// no la empieza de nuevo.
    pub fn hear(&mut self, now: f64, session: Option<(&str, bool, bool)>) {
        let same = session.is_some_and(|(app, ..)| app == self.app);
        self.state = match (session, self.state) {
            (Some((_, true, false)), _) => Hold::Playing,
            (Some((_, false, false)), Hold::Playing) if same => Hold::Paused { since: now, back: false },
            (Some((_, false, false)), paused) if same => paused,
            _ => Hold::Nothing,
        };
        if let Some((app, ..)) = session.filter(|_| !same) {
            self.app = app.to_string();
        }
    }

    /// Si hay una canción en pausa que sonó.
    pub fn held(&self) -> bool {
        matches!(self.state, Hold::Paused { .. })
    }

    /// Si ya le toca volver a la batería, con el plazo de ahora.
    pub fn battery_due(&self, now: f64, wait: CoverPause) -> bool {
        match self.state {
            Hold::Paused { since, back } => back || wait.minutes().is_some_and(|m| now - since >= m as f64 * 60.0),
            _ => false,
        }
    }

    /// Dentro de cuántos segundos vuelve la batería, si va a volver.
    pub fn wake(&self, now: f64, wait: CoverPause) -> Option<f64> {
        match self.state {
            Hold::Paused { since, .. } if !self.battery_due(now, wait) => wait.minutes().map(|m| since + m as f64 * 60.0 - now),
            _ => None,
        }
    }

    /// Cambió el cargador, y con él el plazo, que hasta ahora era `was`. Si la
    /// batería ya había vuelto se queda, aunque el nuevo sea más largo.
    pub fn power_changed(&mut self, now: f64, was: CoverPause) {
        let due = self.battery_due(now, was);
        if let Hold::Paused { back, .. } = &mut self.state {
            *back = due;
        }
    }
}

impl Serialize for Piece {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.name())
    }
}

/// Una regla de "Comportamiento predeterminado": qué pieza toma qué ranura mientras dura.
/// Con `piece` en Nada, nada cambia.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Swap {
    pub piece: Piece,
    pub slot: Slot,
}

impl Swap {
    fn from_value(v: Option<&Value>, d: Swap) -> Swap {
        let Some(v) = v.filter(|v| v.is_object()) else { return d };
        Swap {
            piece: v.get("piece").and_then(Value::as_str).map_or(d.piece, Piece::from_name),
            slot: Slot::read(v.get("slot")).unwrap_or(d.slot),
        }
    }
}

/// `settings.json` > `closed` (v9).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct ClosedSettings {
    pub left: Piece,
    pub center: Piece,
    pub right: Piece,
    pub width: Width,
    /// La carátula de la canción que suena, en el sitio de la batería (v27,
    /// D461).
    pub cover: bool,
    /// Cuánto se queda en pausa, con el cargador puesto y con batería (v33,
    /// D612).
    pub cover_pause: CoverPause,
    pub cover_pause_battery: CoverPause,
    pub while_pomodoro: Swap,
    pub while_music: Swap,
    pub while_video: Swap,
    /// Cómo se escribe cada pieza (v32).
    pub formats: Formats,
    /// Frames por segundo del ecualizador en el notch cerrado (8..=30).
    pub equalizer_fps: u8,
}

impl Default for ClosedSettings {
    /// De momento, lo de siempre (lo que da la migración de los valores de
    /// serie de la v8); los definitivos los elige el propietario (fase 9).
    fn default() -> Self {
        ClosedSettings::migrated(false, true, true)
    }
}

/// Lo que está pasando, para las reglas de "Comportamiento predeterminado".
#[derive(Clone, Copy, Debug, Default)]
pub struct Happening {
    pub pomodoro: bool,
    pub music: bool,
    pub video: bool,
    /// Hay carátula de la canción, o se le guarda el sitio.
    pub cover: bool,
    /// En pausa una canción que sonó ([`CoverHold::held`]).
    pub held: bool,
    /// Lleva en pausa lo suyo: donde haya una batería, vuelve ella.
    pub battery_back: bool,
}

impl ClosedSettings {
    /// Las ranuras de un archivo de la v8: la batería a la izquierda, la hora
    /// (o la fecha y la hora) en el centro, el ecualizador a la derecha y, con
    /// un vídeo, su miniatura en el sitio de la batería (D126, D158, D161).
    pub fn migrated(clock_date: bool, equalizer: bool, video_thumb: bool) -> ClosedSettings {
        let none = Swap::default();
        ClosedSettings {
            left: Piece::Battery,
            center: if clock_date { Piece::DateTime } else { Piece::Time },
            right: if equalizer { Piece::Equalizer } else { Piece::Nothing },
            width: Width::Auto,
            cover: video_thumb,
            cover_pause: CoverPause::Ten,
            cover_pause_battery: CoverPause::Three,
            while_pomodoro: none,
            while_music: none,
            while_video: if video_thumb {
                Swap {
                    piece: Piece::VideoThumb,
                    slot: Slot::Left,
                }
            } else {
                none
            },
            formats: Formats::default(),
            equalizer_fps: crate::equalizer::FPS_MIN,
        }
    }

    /// Lectura tolerante (D103): lo que falta toma el de serie; un nombre que
    /// no se conoce es Nada.
    #[inline(never)]
    pub fn from_value(v: &Value) -> ClosedSettings {
        let d = ClosedSettings::default();
        if !v.is_object() {
            return d;
        }
        let piece = |k: &str, d: Piece| v.get(k).and_then(Value::as_str).map_or(d, Piece::from_name);
        let eq_fps = v
            .get("equalizer_fps")
            .and_then(Value::as_u64)
            .map_or(d.equalizer_fps, |n| {
                n.clamp(crate::equalizer::FPS_MIN as u64, crate::equalizer::FPS_MAX as u64) as u8
            });
        ClosedSettings {
            left: piece("left", d.left),
            center: piece("center", d.center),
            right: piece("right", d.right),
            width: Width::read(v.get("width")).unwrap_or(d.width),
            cover: v.get("cover").and_then(Value::as_bool).unwrap_or(d.cover),
            cover_pause: CoverPause::read(v.get("cover_pause")).unwrap_or(d.cover_pause),
            cover_pause_battery: CoverPause::read(v.get("cover_pause_battery")).unwrap_or(d.cover_pause_battery),
            while_pomodoro: Swap::from_value(v.get("while_pomodoro"), d.while_pomodoro),
            while_music: Swap::from_value(v.get("while_music"), d.while_music),
            while_video: Swap::from_value(v.get("while_video"), d.while_video),
            formats: Formats::from_value(v.get("formats")),
            equalizer_fps: eq_fps,
        }
    }

    /// La pieza de cada ranura con lo que pasa ahora: las reglas se aplican en
    /// orden (la carátula, Pomodoro, música, vídeo) y la última gana en su
    /// ranura. Una que pide una imagen que no hay no se aplica. En pausa la
    /// carátula se queda, hasta que le toque volver a la batería que tape.
    pub fn effective(&self, now: Happening) -> [Piece; 3] {
        let mut out = [self.left, self.center, self.right];
        let stays = now.held && !(now.battery_back && self.cover_hides_battery());
        if let Some(at) = self.cover_slot().filter(|_| self.cover && now.cover && (now.music || stays)) {
            out[at as usize] = Piece::Cover;
        }
        for (on, swap) in [
            (now.pomodoro, self.while_pomodoro),
            (now.music, self.while_music),
            (now.video, self.while_video),
        ] {
            let there = match swap.piece {
                Piece::Nothing => false,
                Piece::VideoThumb => now.video,
                Piece::Cover => now.cover,
                _ => true,
            };
            if on && there {
                out[swap.slot as usize] = swap.piece;
            }
        }
        out
    }

    /// Dónde sale la carátula con `cover`: donde esté la batería o, sin ella,
    /// a la izquierda si está vacía. En ningún sitio si taparía otra pieza, o
    /// si ya se eligió la carátula en una ranura o con música.
    pub fn cover_slot(&self) -> Option<Slot> {
        if self.cover_piece() {
            return None;
        }
        let slots = [self.left, self.center, self.right];
        let battery = slots.iter().position(|p| *p == Piece::Battery);
        battery.or((self.left == Piece::Nothing).then_some(0)).map(Slot::from_index)
    }

    /// Si la carátula de `cover` sale encima de una batería, y no en la
    /// izquierda vacía: solo entonces hay algo que devolver.
    pub fn cover_hides_battery(&self) -> bool {
        self.cover && self.cover_slot().is_some() && [self.left, self.center, self.right].contains(&Piece::Battery)
    }

    /// Cuánto se queda la carátula en pausa según de dónde tome la corriente.
    pub fn cover_wait(&self, on_battery: bool) -> CoverPause {
        if on_battery {
            self.cover_pause_battery
        } else {
            self.cover_pause
        }
    }

    /// Si con `cover` la carátula tiene sitio, o ya se eligió como pieza.
    pub fn cover_fits(&self) -> bool {
        self.cover_slot().is_some() || self.cover_piece()
    }

    /// Si se eligió como pieza, en una ranura o con música: entonces `cover`
    /// no cambia nada.
    pub fn cover_piece(&self) -> bool {
        self.while_music.piece == Piece::Cover || [self.left, self.center, self.right].contains(&Piece::Cover)
    }

    /// La v27 enseña también la carátula de una canción (D461): se enciende a
    /// quien tenía la miniatura del vídeo y no había tocado ese sitio ni lo que
    /// pasa con música.
    pub fn with_cover(self) -> ClosedSettings {
        ClosedSettings {
            cover: self.while_video.piece == Piece::VideoThumb
                && self.while_music.piece == Piece::Nothing
                && matches!(self.left, Piece::Battery | Piece::Nothing),
            ..self
        }
    }

    /// Lo mismo sin el ecualizador (el ahorro con batería, D181): sus ranuras
    /// y sus reglas se quedan en Nada.
    pub fn without_equalizer(self) -> ClosedSettings {
        self.only(|p| p != Piece::Equalizer)
    }

    /// Lo mismo sin los recursos del PC.
    pub fn without_resources(self) -> ClosedSettings {
        self.only(|p| p.resource().is_none())
    }

    /// Si alguna ranura o regla enseña un recurso del PC.
    pub fn measures(&self) -> bool {
        self.without_resources() != *self
    }

    /// Las piezas de las tres ranuras y de las tres reglas.
    pub fn pieces_mut(&mut self) -> [&mut Piece; 6] {
        [
            &mut self.left,
            &mut self.center,
            &mut self.right,
            &mut self.while_pomodoro.piece,
            &mut self.while_music.piece,
            &mut self.while_video.piece,
        ]
    }

    /// Deja en Nada las ranuras y las reglas cuya pieza no pasa `keep`.
    pub fn only(mut self, keep: impl Fn(Piece) -> bool) -> ClosedSettings {
        for p in self.pieces_mut() {
            if !keep(*p) {
                *p = Piece::Nothing;
            }
        }
        self
    }

    /// Si alguna pieza o regla necesita saber lo que suena (el servicio de
    /// medios): el ecualizador o la canción en una ranura, o algo con música.
    /// La miniatura no lo arranca por sí sola (D161), ni la carátula de
    /// `cover` (D461); elegida como pieza, sí.
    pub fn watches_media(&self) -> bool {
        [self.left, self.center, self.right].iter().any(|p| p.watches_media()) || self.while_music.piece != Piece::Nothing
    }
}

/// Lo que ocupa una pieza en el notch (dp): su ancho, a cuánto de su borde
/// empieza en una ranura de lado y cuánto reserva allí.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Need {
    pub w: f32,
    pub inset: f32,
    pub reserve: f32,
    /// Un texto: en un lado encoge antes de quitarse.
    pub text: bool,
    /// Lo menos en lo que se ve: un rótulo, encogido y entero (D201); un texto
    /// del usuario, cortado con "…"; lo demás, lo que mide.
    pub least: f32,
    /// Lo más que mide en un lado, si es un texto.
    pub most: f32,
}

impl Need {
    /// El texto es del usuario: antes de quitarse, se corta con "…".
    pub fn user(self) -> Need {
        Need {
            least: self.w.min(MIN_SIDE_TEXT),
            ..self
        }
    }

    /// El usuario eligió escribirlo más largo que de serie: en un lado le cabe
    /// más, o elegirlo no se notaría (D537).
    pub fn roomy(self) -> Need {
        Need {
            most: SIDE_ROOMY_MAX,
            ..self
        }
    }

    /// Con sitio, además, para una marca de `w` dp junto al texto: ella no
    /// encoge.
    pub fn marked(self, w: f32) -> Need {
        Need {
            w: self.w + w,
            reserve: self.reserve + w,
            least: self.least + w,
            ..self
        }
    }
}

/// El ancho de siempre del notch cerrado y los fijos.
pub const NORMAL_W: f32 = 150.0;
pub const COMPACT_W: f32 = 120.0;
pub const WIDE_W: f32 = 220.0;
/// Lo más que crece en Automático (la ventana mide 520 dp).
pub const AUTO_MAX: f32 = 460.0;
/// Lo que se deja a cada lado aunque no haya pieza.
const MIN_SIDE: f32 = 12.0;
/// El aire alrededor de la pieza del centro (8 dp a cada lado).
const CENTER_AIR: f32 = 16.0;
/// Lo más que mide un texto en un lado, y lo menos que se le deja a uno del
/// usuario, cortado con "…", antes de quitarlo.
const SIDE_TEXT_MAX: f32 = 120.0;
/// Lo mismo, con un formato que no es el de serie.
const SIDE_ROOMY_MAX: f32 = 180.0;
const MIN_SIDE_TEXT: f32 = 22.0;
/// Lo más que se encoge un rótulo (D201).
const LEAST: f32 = crate::fit::LEAST;
/// Lo que un texto de lado reserva además de su ancho: 12 dp del borde y 8
/// de aire hacia el centro.
const SIDE_TEXT_PAD: f32 = 20.0;

/// Lo que pide `p`. `shown` dice si ahora tiene algo que enseñar y `text_w`
/// lo que mide su texto. Un texto o la miniatura sin nada que enseñar no
/// ocupan; la batería, el ecualizador, el agua y la batería de un
/// dispositivo guardan su sitio siempre, para que el notch no cambie de ancho
/// cada vez que empieza o para algo.
pub fn need(p: Piece, shown: bool, text_w: f32) -> Need {
    let n = |w: f32, inset: f32, reserve: f32| Need {
        w,
        inset,
        reserve,
        text: false,
        least: w,
        most: w,
    };
    match p {
        Piece::Nothing => Need::default(),
        _ if !shown && (p.is_text() || matches!(p, Piece::VideoThumb | Piece::Cover)) => Need::default(),
        Piece::Equalizer => n(19.0, 9.5, 30.0),
        Piece::VideoThumb => n(35.5, 10.0, 52.0),
        // Cuadrada, y con el mismo aire: con la hora, el notch no se ensancha.
        Piece::Cover => n(20.0, 10.0, 36.5),
        Piece::Battery | Piece::Water | Piece::DeviceBattery | Piece::Counter(_) => n(15.0, 12.5, 30.0),
        Piece::Song => label(text_w).user(),
        _ => label(text_w),
    }
}

/// Lo que pide un texto de `text_w` dp, sea de la pieza que sea: la batería, un
/// contador y lo que lleva anillo también se pueden escribir.
pub fn label(text_w: f32) -> Need {
    let w = if text_w.is_finite() { text_w.max(0.0).ceil() } else { 0.0 };
    Need {
        w,
        inset: 12.0,
        reserve: w + SIDE_TEXT_PAD,
        text: true,
        least: w * LEAST,
        most: SIDE_TEXT_MAX,
    }
}

/// Lo que pide la pieza de un lado: un texto, como mucho `Need::most`, y
/// nada un rótulo que ni encogido cabe ahí.
/// `wanted_width` y `place` miden los lados con esta misma regla.
fn side_need(n: Need) -> Need {
    if n.text && !crate::fit::fits(n.least, n.most) {
        Need::default()
    } else if n.text && n.w > n.most {
        Need {
            w: n.most,
            reserve: n.most + SIDE_TEXT_PAD,
            ..n
        }
    } else {
        n
    }
}

/// Lo que reservan los lados que se quedan, y lo menos a lo que pueden
/// encoger (un texto, hasta su `least`).
fn side_of(n: &[Need; 3], keep: [bool; 3]) -> (f32, f32) {
    let r = |i: usize| if keep[i] { n[i].reserve } else { 0.0 };
    let floor = |i: usize| match keep[i] {
        false => 0.0,
        true if n[i].text => n[i].reserve.min(n[i].least + SIDE_TEXT_PAD),
        true => n[i].reserve,
    };
    (r(0).max(r(2)).max(MIN_SIDE), floor(0).max(floor(2)).max(MIN_SIDE))
}

/// El ancho que quiere el notch con estas piezas.
pub fn wanted_width(mode: Width, n: &[Need; 3]) -> f32 {
    let n = &[side_need(n[0]), n[1], side_need(n[2])];
    match mode {
        Width::Compact => COMPACT_W,
        Width::Normal => NORMAL_W,
        Width::Wide => WIDE_W,
        Width::Auto => {
            let center = if n[1].w > 0.0 { n[1].w + CENTER_AIR } else { 0.0 };
            let w = 2.0 * side_of(n, [true; 3]).0 + center;
            if w.is_finite() {
                w.clamp(NORMAL_W, AUTO_MAX)
            } else {
                NORMAL_W
            }
        }
    }
}

/// Dónde va cada pieza (x desde el borde izquierdo y ancho) en un notch de
/// `body_w` dp; `None` si no va. Las de los lados se colocan desde su borde y
/// reservan lo mismo a los dos lados, para que el centro quede centrado; el
/// centro tiene lo que queda. Si al centro no le llega (`Need::least`), o los
/// lados se pisan, se quita la pieza del lado que más reserva (a igualdad, la
/// de la derecha), y luego la otra; la del centro solo se quita si no cabe ni
/// sola. Un texto de lado mide como mucho 120 dp y, antes de quitarse, encoge:
/// un rótulo hasta el 85 %, y uno del usuario hasta 22 dp, cortado con "…".
pub fn place(body_w: f32, n: &[Need; 3]) -> [Option<(f32, f32)>; 3] {
    let n = &[side_need(n[0]), n[1], side_need(n[2])];
    let center = n[1].w > 0.0 && crate::fit::fits(n[1].least, body_w - 2.0 * MIN_SIDE);
    let mut keep = [n[0].reserve > 0.0, center, n[2].reserve > 0.0];
    let room = |keep: [bool; 3]| {
        let center = if keep[1] { n[1].least } else { 0.0 };
        (body_w - center) / 2.0
    };
    let mut side = side_of(n, keep);
    while (keep[0] || keep[2]) && side.1 > room(keep) {
        let drop_right = keep[2] && (!keep[0] || n[2].reserve >= n[0].reserve);
        keep[if drop_right { 2 } else { 0 }] = false;
        side = side_of(n, keep);
    }
    // Lo que reservan los lados, encogido lo justo para que quepa el centro.
    let side = if keep[0] || keep[2] {
        side.0.min(room(keep)).max(side.1)
    } else {
        side.0
    };
    let width = |i: usize| if n[i].text { n[i].w.min(side - SIDE_TEXT_PAD) } else { n[i].w };
    let center_w = body_w - 2.0 * side;
    [
        keep[0].then(|| (n[0].inset, width(0))),
        (keep[1] && center_w > 0.0).then_some((side, center_w)),
        keep[2].then(|| (body_w - n[2].inset - width(2), width(2))),
    ]
}

/// Dentro de cuántos segundos cambia algo de lo que se ve en el notch cerrado
/// sin que llegue un evento: el segundo siguiente con la hora o el Pomodoro
/// con segundos, el minuto de cuenta siguiente con el Pomodoro; nada con el
/// notch escondido (`visible` falso). `wall` es la
/// hora de pared en segundos y `pomodoro_left`, lo que le queda si corre.
pub fn next_tick(visible: bool, shown: &[Piece; 3], wall: f64, pomodoro_left: Option<f64>) -> Option<f64> {
    // Escondido (pantalla completa, sesión bloqueada) no se pinta nada.
    if !visible {
        return None;
    }
    let to_next = |t: f64, step: f64| {
        let r = t.rem_euclid(step);
        if r < 1e-3 {
            step
        } else {
            r
        }
    };
    let mut out: Option<f64> = None;
    for p in shown {
        let t = match (p, pomodoro_left) {
            (Piece::TimeSeconds, _) if wall.is_finite() => Some(1.0 - wall.rem_euclid(1.0)),
            (Piece::PomodoroSeconds, Some(l)) if l > 0.0 => Some(to_next(l, 1.0)),
            (Piece::Pomodoro, Some(l)) if l > 0.0 => Some(to_next(l, 60.0)),
            _ => None,
        };
        if let Some(t) = t {
            out = Some(out.map_or(t, |o: f64| o.min(t)));
        }
    }
    out
}

/// Los minutos que enseña el Pomodoro: los que empiezan a contar ("12 min"
/// hasta que quedan 11 min justos).
pub fn pomodoro_minutes(left: f64) -> u32 {
    (left.max(0.0) / 60.0 - 1e-6).ceil().max(0.0) as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_label_is_whole_or_is_not_there() {
        // La fecha a la izquierda y la hora en el centro, en Normal: a cada
        // lado le quedan unos 60 dp.
        let with = |date: f32, mode: Width| {
            let n = [need(Piece::Date, true, date), need(Piece::Time, true, 38.0), Need::default()];
            place(wanted_width(mode, &n), &n)
        };
        let whole = |at: Option<(f32, f32)>, w: f32| at.is_some_and(|a| crate::fit::fits(w * LEAST, a.1));
        for mode in Width::ALL {
            for date in [30.0, 38.0, 60.0, 90.0, 130.0, 170.0] {
                let [l, c, _] = with(date, mode);
                assert!(l.is_none() || whole(l, date), "{mode:?} {date}: {l:?}");
                assert!(whole(c, 38.0), "{mode:?} {date}: la hora, {c:?}");
            }
        }
        assert!(with(38.0, Width::Normal)[0].is_some());
        assert!(with(80.0, Width::Normal)[0].is_none(), "cortada no se queda");
        assert!(with(140.0, Width::Auto)[0].is_some(), "encogida cabe en 120");
        assert!(with(143.0, Width::Auto)[0].is_none());
        // Lo que no se verá tampoco ensancha el notch.
        let n = [need(Piece::Date, true, 143.0), need(Piece::Time, true, 38.0), Need::default()];
        assert_eq!(wanted_width(Width::Auto, &n), NORMAL_W);
        // En el centro, un rótulo que no cabe ni solo deja su sitio a los lados.
        let n = [
            need(Piece::Battery, true, 0.0),
            need(Piece::DateTime, true, 250.0),
            need(Piece::Equalizer, true, 0.0),
        ];
        let [l, c, r] = place(COMPACT_W, &n);
        assert!(l.is_some() && c.is_none() && r.is_some());
        // Uno que cabe solo gana a los lados.
        let n = [need(Piece::Battery, true, 0.0), need(Piece::DateTime, true, 100.0), Need::default()];
        let [l, c, _] = place(COMPACT_W, &n);
        assert!(l.is_none() && whole(c, 100.0), "{c:?}");
        // El texto del usuario se corta con "…" y se queda.
        let n = [
            need(Piece::Time, true, 300.0).user(),
            need(Piece::Time, true, 38.0),
            Need::default(),
        ];
        assert!(place(NORMAL_W, &n)[0].is_some());
    }

    #[test]
    fn pieces_round_trip_by_name() {
        for (p, ..) in Piece::ALL {
            assert_eq!(Piece::from_name(&p.name()), p);
            assert_eq!(serde_json::to_value(p).unwrap(), json!(p.name()));
        }
        for (name, p) in [
            ("counter=7", Piece::Counter(7)),
            ("counter=4294967295", Piece::Counter(u32::MAX)),
            ("counter=-1", Piece::Nothing),
            ("counter=", Piece::Nothing),
        ] {
            assert_eq!(Piece::from_name(name), p, "{name}");
        }
        assert_eq!(serde_json::to_value(Piece::Counter(7)).unwrap(), json!("counter=7"));
        let c = ClosedSettings {
            left: Piece::Song,
            center: Piece::PomodoroSeconds,
            right: Piece::DeviceBattery,
            width: Width::Wide,
            cover: false,
            cover_pause: CoverPause::Never,
            cover_pause_battery: CoverPause::AtOnce,
            while_pomodoro: Swap {
                piece: Piece::Pomodoro,
                slot: Slot::Right,
            },
            while_music: Swap {
                piece: Piece::Equalizer,
                slot: Slot::Left,
            },
            while_video: Swap::default(),
            formats: Formats::default(),
            equalizer_fps: 24,
        };
        assert_eq!(ClosedSettings::from_value(&serde_json::to_value(c).unwrap()), c);
    }

    #[test]
    fn the_resources_are_five_pieces_chosen_one_by_one() {
        for (name, k) in [
            ("cpu", Kind::Cpu),
            ("memory", Kind::Memory),
            ("network", Kind::Network),
            ("disk", Kind::Disk),
            ("space", Kind::Space),
        ] {
            let p = Piece::Resource(k);
            assert_eq!((Piece::from_name(name), p.name()), (p, name.to_string()));
            let i = p.index(&[]);
            assert_eq!(Piece::labels(&[])[i], k.label(), "se llaman como en su página");
            assert_eq!(Piece::from_index(i, &[]), p);
        }
        // La gráfica no puede serlo (D411); a mano, es Nada.
        assert_eq!(Piece::from_name("gpu"), Piece::Nothing);
        // Ninguna viene puesta.
        assert!(!ClosedSettings::default().measures());
        let mut c = ClosedSettings::default();
        c.while_music.piece = Piece::Resource(Kind::Cpu);
        assert!(c.measures() && !c.without_resources().measures());
        assert_eq!(c.without_resources(), ClosedSettings::default());
    }

    #[test]
    fn a_format_longer_than_the_usual_has_more_room_at_a_side() {
        let alone = |n: Need| {
            let n = [n, Need::default(), Need::default()];
            place(wanted_width(Width::Auto, &n), &n)[0]
        };
        assert_eq!(alone(label(160.0)), None, "de serie, a su forma corta");
        assert_eq!(alone(label(160.0).roomy()), Some((12.0, 160.0)));
        assert_eq!(alone(label(230.0).roomy()), None, "también tiene un tope");
        // Con otra pieza corta en el centro sigue cabiendo.
        let n = [label(160.0).roomy(), label(38.0), Need::default()];
        assert!(place(wanted_width(Width::Auto, &n), &n).iter().take(2).all(Option::is_some));
    }

    #[test]
    fn a_resource_keeps_room_for_its_longest_figure_and_its_mark() {
        let cpu = Piece::Resource(Kind::Cpu);
        let n = need(cpu, true, 64.2).marked(14.0);
        assert_eq!((n.w, n.reserve, n.text), (79.0, 99.0, true));
        // El triángulo no encoge con el texto.
        assert!((n.least - (65.0 * LEAST + 14.0)).abs() < 1e-3);
        // En el lado, lo que se le da llega siempre para los dos.
        for mode in Width::ALL {
            for right in [Need::default(), n, need(Piece::Battery, true, 0.0)] {
                let all = [n, need(Piece::Time, true, 38.0), right];
                let [l, ..] = place(wanted_width(mode, &all), &all);
                assert!(l.is_none_or(|(_, w)| w >= n.least - 1e-3), "{mode:?}: {l:?}");
            }
        }
        // La que este PC no da no ocupa nada.
        assert_eq!(need(cpu, false, 64.0), Need::default());
    }

    #[test]
    fn unknown_names_are_nothing() {
        assert_eq!(Piece::from_name("hologram"), Piece::Nothing);
        let c = ClosedSettings::from_value(&json!({"left": "hologram", "width": "huge", "while_music": {"piece": 3, "slot": "up"}}));
        assert_eq!(c.left, Piece::Nothing, "un nombre desconocido es Nada");
        let d = ClosedSettings::default();
        assert_eq!(c.width, d.width, "un ancho desconocido, el de serie");
        assert_eq!(c.while_music, d.while_music, "lo que no es texto, el de serie");
        assert_eq!(c.center, d.center, "lo que falta, el de serie");
    }

    #[test]
    fn a_broken_closed_reads_as_default() {
        for v in [json!(null), json!(7), json!("left"), json!([1, 2])] {
            assert_eq!(ClosedSettings::from_value(&v), ClosedSettings::default());
        }
    }

    #[test]
    fn v8_switches_migrate_to_the_old_notch() {
        for bits in 0..8u8 {
            let (date, eq, thumb) = (bits & 1 != 0, bits & 2 != 0, bits & 4 != 0);
            let c = ClosedSettings::migrated(date, eq, thumb);
            assert_eq!(c.left, Piece::Battery);
            assert_eq!(c.center, if date { Piece::DateTime } else { Piece::Time });
            assert_eq!(c.right, if eq { Piece::Equalizer } else { Piece::Nothing });
            assert_eq!(c.width, Width::Auto);
            let video = Happening {
                video: true,
                music: true,
                pomodoro: true,
                cover: false,
                ..Happening::default()
            };
            let left = if thumb { Piece::VideoThumb } else { Piece::Battery };
            assert_eq!(c.effective(video)[0], left, "{bits:03b}");
            assert_eq!(c.effective(Happening::default()), [c.left, c.center, c.right]);
        }
        assert_eq!(ClosedSettings::default(), ClosedSettings::migrated(false, true, true));
    }

    #[test]
    fn swaps_apply_in_order() {
        let mut c = ClosedSettings {
            while_pomodoro: Swap {
                piece: Piece::Pomodoro,
                slot: Slot::Center,
            },
            while_music: Swap {
                piece: Piece::Song,
                slot: Slot::Center,
            },
            ..ClosedSettings::default()
        };
        let all = Happening {
            pomodoro: true,
            music: true,
            video: false,
            cover: true,
            ..Happening::default()
        };
        assert_eq!(c.effective(all)[1], Piece::Song, "la música va después del Pomodoro");
        let pomo = Happening {
            pomodoro: true,
            ..Happening::default()
        };
        assert_eq!(c.effective(pomo)[1], Piece::Pomodoro);
        c.while_video = Swap {
            piece: Piece::VideoThumb,
            slot: Slot::Center,
        };
        let video = Happening { video: true, ..all };
        assert_eq!(c.effective(video)[1], Piece::VideoThumb, "el vídeo, el último");
    }

    /// Lo que pedía el notch de antes: la pila y el ecualizador reservan 30
    /// a cada lado, la miniatura 52, y el texto tiene 8 de aire a cada lado.
    fn old_width(text_w: f32, side: f32) -> f32 {
        (text_w.ceil() + 2.0 * side + 16.0).max(150.0)
    }

    #[test]
    fn auto_width_is_the_old_formula() {
        for text_w in [0.4, 38.0, 120.3, 180.0, 260.0] {
            let n = [
                need(Piece::Battery, true, 0.0),
                need(Piece::Time, true, text_w),
                need(Piece::Equalizer, false, 0.0),
            ];
            assert_eq!(wanted_width(Width::Auto, &n), old_width(text_w, 30.0), "{text_w}");
            let n = [
                need(Piece::VideoThumb, true, 0.0),
                need(Piece::DateTime, true, text_w),
                Need::default(),
            ];
            assert_eq!(wanted_width(Width::Auto, &n), old_width(text_w, 52.0), "{text_w}");
        }
        let huge = [Need::default(), need(Piece::Song, true, 5000.0), Need::default()];
        assert_eq!(wanted_width(Width::Auto, &huge), AUTO_MAX);
        let nan = [Need::default(), need(Piece::Song, true, f32::NAN), Need::default()];
        assert_eq!(wanted_width(Width::Auto, &nan), NORMAL_W);
        assert_eq!(wanted_width(Width::Compact, &huge), COMPACT_W);
        assert_eq!(wanted_width(Width::Normal, &huge), NORMAL_W);
        assert_eq!(wanted_width(Width::Wide, &huge), WIDE_W);
    }

    #[test]
    fn side_pieces_sit_where_they_did() {
        // La pila centrada a 20 dp, el ecualizador a 19 del borde derecho, la
        // miniatura desde x = 10 y la hora entre los dos (`draw_closed` de antes).
        let n = [
            need(Piece::Battery, true, 0.0),
            need(Piece::Time, true, 38.0),
            need(Piece::Equalizer, true, 0.0),
        ];
        let [l, c, r] = place(150.0, &n);
        let (lx, lw) = l.unwrap();
        assert_eq!(lx + lw / 2.0, 20.0);
        let (rx, rw) = r.unwrap();
        assert_eq!(rx + rw / 2.0, 150.0 - 19.0);
        assert_eq!(c, Some((30.0, 90.0)));
        let n = [
            need(Piece::VideoThumb, true, 0.0),
            need(Piece::Time, true, 38.0),
            need(Piece::Nothing, true, 0.0),
        ];
        let [l, c, r] = place(158.0, &n);
        assert_eq!(l, Some((10.0, 35.5)));
        assert_eq!(c, Some((52.0, 54.0)));
        assert_eq!(r, None);
    }

    #[test]
    fn fixed_widths_cut_by_the_rule() {
        // Una canción larga en Compacto: el texto se corta, las piezas de los
        // lados se quedan.
        let n = [
            need(Piece::Battery, true, 0.0),
            need(Piece::Song, true, 250.0),
            need(Piece::Equalizer, true, 0.0),
        ];
        let [l, c, r] = place(COMPACT_W, &n);
        assert!(l.is_some() && r.is_some());
        assert_eq!(c, Some((30.0, 60.0)));
        // Dos textos del usuario a los lados en Compacto: encogen, cortados con
        // "…".
        let n = [
            need(Piece::Song, true, 38.0),
            need(Piece::Song, true, 300.0),
            need(Piece::Song, true, 38.0),
        ];
        let [l, c, r] = place(COMPACT_W, &n);
        assert_eq!(l, Some((12.0, 29.0)), "los textos de los lados encogen antes de quitarse");
        assert_eq!(r, Some((79.0, 29.0)));
        assert_eq!(c, Some((49.0, 22.0)), "y el centro se queda con sus 22 dp");
        // En 90 dp ni encogidos caben: se va la derecha (a igualdad) y luego
        // la izquierda, y el centro tiene lo que queda.
        let [l, c, r] = place(90.0, &n);
        assert!(l.is_none() && r.is_none(), "{l:?} {r:?}");
        assert_eq!(c, Some((MIN_SIDE, 90.0 - 2.0 * MIN_SIDE)));
        // Gana el que reserva menos.
        let n = [
            need(Piece::VideoThumb, true, 0.0),
            need(Piece::Time, true, 38.0),
            need(Piece::Battery, true, 0.0),
        ];
        let [l, _, r] = place(110.0, &n);
        assert!(l.is_none() && r.is_some(), "se quita la miniatura, que reserva más");
    }

    #[test]
    fn the_widest_pieces_never_overlap() {
        let wide = [
            Piece::VideoThumb,
            Piece::Song,
            Piece::DateTime,
            Piece::Equalizer,
            Piece::Battery,
            Piece::Nothing,
        ];
        for &a in &wide {
            for &b in &wide {
                for &c in &wide {
                    for mode in Width::ALL {
                        let n = [need(a, true, 400.0), need(b, true, 400.0), need(c, true, 400.0)];
                        let w = wanted_width(mode, &n);
                        assert!((COMPACT_W..=AUTO_MAX).contains(&w));
                        let mut spans: Vec<(f32, f32)> = place(w, &n).iter().flatten().copied().collect();
                        spans.sort_by(|x, y| x.0.total_cmp(&y.0));
                        for s in &spans {
                            assert!(s.0 >= 0.0 && s.0 + s.1 <= w + 1e-3, "{a:?} {b:?} {c:?} {mode:?}: {s:?} en {w}");
                        }
                        for p in spans.windows(2) {
                            assert!(p[0].0 + p[0].1 <= p[1].0 + 1e-3, "{a:?} {b:?} {c:?} {mode:?}: se pisan {p:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_long_side_text_is_cut_not_dropped() {
        // Una canción de 400 dp a la izquierda: en cada ancho se ve cortada, el
        // centro sigue y el notch no se va a 460 dp casi vacío.
        let n = [
            need(Piece::Song, true, 400.0),
            need(Piece::Time, true, 38.0),
            need(Piece::Battery, true, 0.0),
        ];
        for mode in Width::ALL {
            let w = wanted_width(mode, &n);
            assert!(w <= 2.0 * (SIDE_TEXT_MAX + SIDE_TEXT_PAD) + 38.0 + CENTER_AIR, "{mode:?}: {w}");
            let [l, c, r] = place(w, &n);
            let (lx, lw) = l.unwrap_or_else(|| panic!("{mode:?}: la canción desaparece en {w}"));
            assert!(lw >= MIN_SIDE_TEXT && lw <= SIDE_TEXT_MAX, "{mode:?}: {lw}");
            let (cx, cw) = c.unwrap_or_else(|| panic!("{mode:?}: sin centro en {w}"));
            assert!(lx + lw <= cx && cw >= LEAST * 38.0, "{mode:?}: {l:?} {c:?}");
            if let Some((rx, _)) = r {
                assert!(cx + cw <= rx, "{mode:?}: {c:?} {r:?}");
            }
        }
        // Sola en un lado, en Compacto, también se ve.
        let alone = [Need::default(), Need::default(), need(Piece::Song, true, 400.0)];
        let [_, _, r] = place(COMPACT_W, &alone);
        let (rx, rw) = r.expect("la canción sola se ve");
        assert!(rw >= MIN_SIDE_TEXT && rx + rw <= COMPACT_W);
    }

    #[test]
    fn ticks_stop_while_the_notch_is_hidden() {
        let s = [Piece::TimeSeconds, Piece::PomodoroSeconds, Piece::Pomodoro];
        assert!(next_tick(true, &s, 10.5, Some(100.0)).is_some());
        assert_eq!(
            next_tick(false, &s, 10.5, Some(100.0)),
            None,
            "en pantalla completa o bloqueado, nada"
        );
    }

    #[test]
    fn next_tick_for_seconds_and_pomodoro() {
        let t = [Piece::Time, Piece::Date, Piece::Battery];
        assert_eq!(next_tick(true, &t, 100.25, Some(30.0)), None, "sin segundos ni Pomodoro, nada");
        let s = [Piece::Nothing, Piece::TimeSeconds, Piece::Nothing];
        assert!((next_tick(true, &s, 100.25, None).unwrap() - 0.75).abs() < 1e-9);
        let p = [Piece::Pomodoro, Piece::Nothing, Piece::Nothing];
        assert!((next_tick(true, &p, 0.0, Some(125.5)).unwrap() - 5.5).abs() < 1e-9);
        assert_eq!(
            next_tick(true, &p, 0.0, Some(120.0)),
            Some(60.0),
            "en la frontera, el minuto entero"
        );
        assert_eq!(next_tick(true, &p, 0.0, None), None, "parado, nada");
        let ps = [Piece::PomodoroSeconds, Piece::Pomodoro, Piece::Nothing];
        assert!((next_tick(true, &ps, 0.0, Some(125.5)).unwrap() - 0.5).abs() < 1e-9);
        assert_eq!(pomodoro_minutes(1500.0), 25);
        assert_eq!(pomodoro_minutes(1499.0), 25);
        assert_eq!(pomodoro_minutes(1440.0), 24);
        assert_eq!(pomodoro_minutes(0.5), 1);
        assert_eq!(pomodoro_minutes(0.0), 0);
    }

    #[test]
    fn a_song_shows_its_cover_where_the_battery_is() {
        let song = Happening {
            music: true,
            cover: true,
            ..Happening::default()
        };
        let c = ClosedSettings::default();
        assert!(c.cover, "de serie, sí (D461)");
        assert_eq!(c.effective(song), [Piece::Cover, c.center, c.right]);
        assert_eq!(
            c.effective(Happening { cover: false, ..song }),
            [c.left, c.center, c.right],
            "sin carátula"
        );
        assert_eq!(
            c.effective(Happening { music: false, ..song })[0],
            Piece::Battery,
            "en pausa sin haberla oído"
        );
        let off = ClosedSettings { cover: false, ..c };
        assert_eq!(off.effective(song)[0], Piece::Battery, "apagada, la batería");
        // Con la hora el notch no cambia de ancho.
        let n = [
            need(Piece::Cover, true, 0.0),
            need(Piece::Time, true, 38.0),
            need(Piece::Equalizer, true, 0.0),
        ];
        assert_eq!(wanted_width(Width::Auto, &n), NORMAL_W);
        assert_eq!(place(NORMAL_W, &n)[0], Some((10.0, 20.0)));
        assert_eq!(need(Piece::Cover, false, 0.0), Need::default());
    }

    /// Una canción de `app` que sonó y se pausó en el segundo `at`.
    fn paused(at: f64) -> CoverHold {
        let mut h = CoverHold::default();
        h.hear(at - 5.0, Some(("app", true, false)));
        h.hear(at, Some(("app", false, false)));
        h
    }

    /// Lo que sale a la izquierda con esa canción en pausa.
    fn left_with(c: &ClosedSettings, h: &CoverHold, now: f64, has_battery: bool, on_battery: bool) -> Piece {
        c.effective(Happening {
            cover: true,
            held: h.held(),
            battery_back: has_battery && h.battery_due(now, c.cover_wait(on_battery)),
            ..Happening::default()
        })[0]
    }

    #[test]
    fn a_paused_cover_stays_its_time_and_then_the_battery_is_back() {
        let c = ClosedSettings::default();
        assert_eq!((c.cover_pause, c.cover_pause_battery), (CoverPause::Ten, CoverPause::Three));
        let h = paused(100.0);
        // Enchufado, 10 minutos; con batería, 3.
        for (on_battery, wait) in [(false, 600.0), (true, 180.0)] {
            let left = |t: f64| left_with(&c, &h, 100.0 + t, true, on_battery);
            assert_eq!(left(0.0), Piece::Cover);
            assert_eq!(left(wait - 1.0), Piece::Cover, "{on_battery}");
            assert_eq!(left(wait), Piece::Battery, "{on_battery}");
            assert_eq!(h.wake(101.0, c.cover_wait(on_battery)), Some(wait - 1.0));
            assert_eq!(h.wake(100.0 + wait, c.cover_wait(on_battery)), None, "ya volvió");
        }
    }

    #[test]
    fn every_wait_does_what_it_says_plugged_in_or_not() {
        let minutes = CoverPause::ALL.map(CoverPause::minutes);
        assert_eq!(minutes, [Some(0), Some(1), Some(3), Some(5), Some(10), Some(30), None]);
        let h = paused(50.0);
        for wait in CoverPause::ALL {
            for on_battery in [false, true] {
                let mut c = ClosedSettings::default();
                *(if on_battery {
                    &mut c.cover_pause_battery
                } else {
                    &mut c.cover_pause
                }) = wait;
                let left = |t: f64| left_with(&c, &h, 50.0 + t, true, on_battery);
                match wait.minutes() {
                    Some(m) => {
                        let s = m as f64 * 60.0;
                        assert!(m == 0 || left(s - 1.0) == Piece::Cover, "{wait:?}");
                        assert_eq!(left(s), Piece::Battery, "{wait:?}");
                        assert_eq!(h.wake(50.0, wait), (m > 0).then_some(s), "{wait:?}");
                    }
                    None => {
                        assert_eq!(left(1e7), Piece::Cover);
                        assert_eq!(h.wake(50.0, wait), None);
                    }
                }
            }
        }
    }

    #[test]
    fn the_charger_changes_the_wait_of_the_same_pause() {
        let c = ClosedSettings::default();
        // Cinco minutos enchufado y se desenchufa: ya pasaron los tres.
        let mut h = paused(0.0);
        assert_eq!(left_with(&c, &h, 300.0, true, false), Piece::Cover);
        h.power_changed(300.0, c.cover_wait(false));
        assert_eq!(left_with(&c, &h, 300.0, true, true), Piece::Battery);
        // Se vuelve a enchufar: no vuelve la carátula, ni con más plazo.
        h.power_changed(310.0, c.cover_wait(true));
        assert_eq!(left_with(&c, &h, 310.0, true, false), Piece::Battery);
        assert_eq!(h.wake(310.0, c.cover_wait(false)), None);
        assert!(h.battery_due(310.0, CoverPause::Never));
        // Hasta que suena.
        h.hear(320.0, Some(("app", true, false)));
        h.hear(330.0, Some(("app", false, false)));
        assert_eq!(left_with(&c, &h, 330.0, true, false), Piece::Cover);
        assert_eq!(h.wake(330.0, CoverPause::Ten), Some(600.0), "el plazo entero");
        // Un cambio antes de que vuelva la batería solo cambia el plazo.
        let mut h = paused(0.0);
        h.power_changed(60.0, c.cover_wait(false));
        assert_eq!(h.wake(60.0, c.cover_wait(true)), Some(120.0));
        h.power_changed(120.0, c.cover_wait(true));
        assert_eq!(h.wake(120.0, c.cover_wait(false)), Some(480.0));
    }

    #[test]
    fn only_a_song_that_played_is_held() {
        let song = |app, playing| Some((app, playing, false));
        // Ya estaba en pausa al arrancar.
        let mut h = CoverHold::default();
        h.hear(0.0, song("a", false));
        assert!(!h.held() && !h.battery_due(1e6, CoverPause::Ten) && h.wake(0.0, CoverPause::Ten).is_none());
        // Sonando no hay nada que contar.
        h.hear(1.0, song("a", true));
        assert!(!h.held() && h.wake(1.0, CoverPause::Ten).is_none());
        // Otra canción de la misma app, o el mismo informe otra vez: la pausa
        // es la de antes.
        h.hear(10.0, song("a", false));
        h.hear(70.0, song("a", false));
        assert_eq!(h.wake(70.0, CoverPause::Ten), Some(540.0));
        // Otra app en pausa: esa no la oyó, y volver a la primera no la guarda.
        h.hear(80.0, song("b", false));
        assert!(!h.held());
        h.hear(81.0, song("a", false));
        assert!(!h.held());
        // La sesión se fue.
        let mut h = paused(0.0);
        h.hear(1.0, None);
        assert!(!h.held());
        h.hear(2.0, song("app", false));
        assert!(!h.held());
        // Otra app sonando, y su pausa.
        let mut h = paused(0.0);
        h.hear(5.0, song("b", true));
        h.hear(9.0, song("b", false));
        assert_eq!(h.wake(9.0, CoverPause::One), Some(60.0));
        // Un vídeo no es una canción, suene o no.
        for playing in [true, false] {
            let mut h = paused(0.0);
            h.hear(1.0, Some(("app", playing, true)));
            h.hear(2.0, song("app", false));
            assert!(!h.held());
        }
    }

    #[test]
    fn with_no_battery_under_it_the_cover_does_not_leave() {
        let h = paused(0.0);
        let c = ClosedSettings::default();
        assert!(c.cover_hides_battery());
        assert_eq!(left_with(&c, &h, 1e6, false, false), Piece::Cover, "un PC sin batería");
        let empty = ClosedSettings { left: Piece::Nothing, ..c };
        assert!(!empty.cover_hides_battery());
        assert_eq!(left_with(&empty, &h, 1e6, true, false), Piece::Cover, "la izquierda vacía");
        // Apagada, o elegida como pieza: nada que devolver.
        let off = ClosedSettings { cover: false, ..c };
        assert!(!off.cover_hides_battery());
        assert_eq!(left_with(&off, &h, 1.0, true, false), Piece::Battery);
        let piece = ClosedSettings { right: Piece::Cover, ..c };
        assert!(!piece.cover_hides_battery());
        assert_eq!(left_with(&piece, &h, 1.0, true, false), Piece::Battery);
    }

    #[test]
    fn what_was_chosen_for_that_place_beats_the_paused_cover() {
        let mut c = ClosedSettings::default();
        c.while_pomodoro = Swap {
            piece: Piece::Pomodoro,
            slot: Slot::Left,
        };
        c.while_music = Swap {
            piece: Piece::Song,
            slot: Slot::Center,
        };
        let held = Happening {
            held: true,
            cover: true,
            ..Happening::default()
        };
        assert_eq!(
            c.effective(held),
            [Piece::Cover, Piece::Time, Piece::Equalizer],
            "lo de «Con música» se va"
        );
        let both = Happening { pomodoro: true, ..held };
        assert_eq!(c.effective(both)[0], Piece::Pomodoro);
        // Un vídeo en pausa, como siempre.
        let video = Happening {
            video: true,
            ..Happening::default()
        };
        assert_eq!(c.effective(video)[0], Piece::VideoThumb);
        assert_eq!(c.effective(Happening { cover: false, ..held })[0], Piece::Battery, "sin carátula");
    }

    #[test]
    fn the_cover_hides_only_the_battery() {
        let at = |left, center, right| {
            ClosedSettings {
                left,
                center,
                right,
                ..ClosedSettings::default()
            }
            .cover_slot()
        };
        use Piece::*;
        assert_eq!(at(Battery, Time, Equalizer), Some(Slot::Left));
        assert_eq!(at(Date, Time, Battery), Some(Slot::Right));
        assert_eq!(at(Nothing, Time, Equalizer), Some(Slot::Left));
        assert_eq!(at(Date, Time, Nothing), None, "no se abre un sitio a la derecha");
        assert_eq!(at(Date, Time, Equalizer), None);
        assert_eq!(at(Battery, Time, Cover), None, "ya sale en el suyo");
        // Lo elegido con música gana en su ranura y convive en las demás.
        let song = Happening {
            music: true,
            cover: true,
            ..Happening::default()
        };
        let mut c = ClosedSettings::default();
        c.while_music = Swap {
            piece: Song,
            slot: Slot::Center,
        };
        assert_eq!(c.effective(song), [Cover, Song, Equalizer]);
        c.while_music.slot = Slot::Left;
        assert_eq!(c.effective(song)[0], Song);
        // Como regla, donde se diga, y solo si la hay.
        c.while_music = Swap {
            piece: Cover,
            slot: Slot::Right,
        };
        assert_eq!(c.effective(song), [Battery, Time, Cover]);
        assert_eq!(c.effective(Happening { cover: false, ..song }), [Battery, Time, Equalizer]);
    }

    #[test]
    fn the_cover_comes_only_to_who_had_left_that_place_alone() {
        let had = ClosedSettings::migrated(false, true, true);
        assert!(had.with_cover().cover);
        assert!(
            !ClosedSettings::migrated(false, true, false).with_cover().cover,
            "había quitado la del vídeo"
        );
        let mut c = had;
        c.while_music.piece = Piece::Song;
        assert!(!c.with_cover().cover, "ya había elegido algo con música");
        let c = ClosedSettings { left: Piece::Date, ..had };
        assert!(!c.with_cover().cover, "ya tenía otra cosa ahí");
        assert_eq!(
            ClosedSettings {
                cover: true,
                ..c.with_cover()
            },
            c,
            "lo demás no se toca"
        );
    }

    #[test]
    fn media_only_with_music_pieces() {
        let mut c = ClosedSettings::migrated(true, false, true);
        assert!(
            c.cover && !c.watches_media(),
            "ni la miniatura ni la carátula arrancan el servicio (D161, D461)"
        );
        c.right = Piece::Cover;
        assert!(c.watches_media(), "elegida a mano, sí");
        c.right = Piece::Nothing;
        c.center = Piece::Song;
        assert!(c.watches_media());
        c.center = Piece::Time;
        c.while_music.piece = Piece::Pomodoro;
        assert!(c.watches_media(), "una regla con música necesita saber si suena");
        assert!(ClosedSettings::default().watches_media(), "el ecualizador de serie");
    }
}
