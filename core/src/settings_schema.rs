//! La tabla de los ajustes (plan de Configuración, sección 8; D164): una
//! entrada por ajuste con qué es, en qué sección vive, de qué depende, qué
//! control lo cambia y cómo se lee y se escribe; y, por sección, en qué orden
//! se pintan sus rótulos, tarjetas, notas y filas especiales. La ventana de
//! Configuración se pinta recorriendo esta tabla, y de ella saldrán el
//! buscador, "Restablecer", "Todos los ajustes" y los perfiles.
//!
//! Las filas especiales (las pantallas, las baldosas de estilo, el cristal,
//! la lista de páginas y la de dispositivos) tienen aquí su entrada y su
//! sitio, pero las pinta su propio código en la app (`Block::Special`).

use crate::actions::{click_labels, open_page_labels, wheel_labels, OpenPage, Wheel, CLICK_CHOICES};
use crate::closed_formats;
use crate::closed_layout::{CoverPause, Piece, Slot, Width, NO_CHANGE, SLOT_LABELS, WIDTH_LABELS};
use crate::displays::Show;
use crate::format_prefs::{self, Pick};
use crate::glass_prefs::{
    shown_percent, BlurQuality, Fluency, GlassMode, GlassPrefs, BLUR, DISPERSION, LENS, RIM, SATURATION, SEE_THROUGH, SHADOW,
};
use crate::i18n::{kept, percent, Text};
use crate::limits::Limit;
use crate::notify::{sound_at, sound_index, sound_labels, Kind, Length, Sound, LENGTHS, OWN_MS_RANGE, PCT_RANGE, SOUNDS};
use crate::patterns::{Kind as Pattern, Problem, PATTERN_KEPT};
use crate::pomodoro::{phase_name, set_by_phase, Phase, ROUNDS_MAX};
use crate::resource_prefs::{PartKind, Parts, ResourcePrefs, CLOSED_EVERY_S, EVERY_S, WARN_RANGE};
use crate::resources::{Kind as Resource, View};
use crate::settings::{
    DateFormat, FirstWeekday, HoverClose, HoverOpen, MascotCharacter, ReduceMotion, Settings, ShelfClick, Style, TimeFormat, TodoLead,
    TodoShow, Units, DELAY_MAX_MS, LEAD_MAX_MIN, LOW_THRESHOLD_RANGE, MASCOT_AFTER_OPTIONS, WORKDAYS_OWN, WORKDAY_PRESETS,
};
use crate::settings_layout::water_hour_ranges;
use crate::shown_as::{self, Thing};
use crate::todo::TaskOrder;

/// Dónde sale la página Escritorios, en el orden de su lista.
const DESKTOPS_ON: [Show; 3] = [Show::All, Show::Main, Show::Chosen];

/// Las secciones de la columna izquierda, cada una con su grupo, su nombre
/// estable, su título y sus bloques.
macro_rules! sections {
    ($($(#[$doc:meta])* ($name:ident, $group:ident, $key:literal, $title:expr, $blocks:ident)),+ $(,)?) => {
        /// Las secciones de la columna izquierda, en su orden y por grupos (plan
        /// de Configuración, sección 5). Las que aún no tienen filas no salen
        /// ([`Section::visible`]).
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Section {
            $($(#[$doc])* $name),+
        }

        impl Section {
            pub const ALL: [Section; 22] = [$(Section::$name),+];

            fn row(self) -> (Group, &'static str, Text, &'static [Block]) {
                match self {
                    $(Section::$name => (Group::$group, $key, $title, $blocks)),+
                }
            }
        }
    };
}

sections![
    (General, Notchi, "general", Text::new("General"), GENERAL),
    /// Idioma y región (7.1b).
    (Language, Notchi, "language", Text::new("Language and region"), LANGUAGE),
    /// Cómo se abre, se cierra y se esconde el notch (7.2).
    (Notch, Notchi, "notch", Text::new("Notch"), NOTCH),
    /// Lo que enseña el notch cerrado, su forma y la mascota (7.3).
    (ClosedNotch, Notchi, "closed", Text::new("Closed notch"), CLOSED_NOTCH),
    (Display, Notchi, "display", Text::new("Display"), DISPLAY),
    (Appearance, Notchi, "appearance", Text::new("Appearance"), APPEARANCE),
    (Pages, Pages, "pages", Text::new("Pages"), PAGES),
    (Music, Pages, "music", Text::new("Music & video"), MUSIC),
    (Pomodoro, Pages, "pomodoro", Text::new("Pomodoro"), POMODORO),
    (Water, Pages, "water", Text::new("Water and counters"), WATER),
    (Todo, Pages, "todo", Text::new("Tasks"), TODO),
    (Shelf, Pages, "shelf", Text::new("Shelf"), SHELF),
    (Clipboard, Pages, "clipboard", Text::new("Clipboard"), CLIPBOARD),
    /// La batería de los dispositivos (spec de dispositivos, 6.3).
    (Devices, Pages, "devices", Text::new("Devices"), DEVICES),
    /// Los escritorios virtuales (spec de escritorios, 6).
    (Desktops, Pages, "desktops", Text::new("Desktops"), DESKTOPS),
    /// Cómo va el PC (spec de recursos, 5.2).
    (Resources, Pages, "resources", Text::new("System resources"), RESOURCES),
    /// Avisos y sonidos (7.14).
    (Notices, System, "notices", Text::new("Notifications and sounds"), NOTICES),
    (Accessibility, System, "accessibility", Text::new("Accessibility"), ACCESSIBILITY),
    /// Reglas y perfiles (7.16).
    (Rules, System, "rules", Text::new("Rules and profiles"), RULES),
    /// Privacidad y datos (7.17).
    (Privacy, System, "privacy", Text::new("Privacy and data"), PRIVACY),
    (Advanced, System, "advanced", Text::new("Advanced"), ADVANCED),
    (About, System, "about", Text::new("About"), ABOUT),
];

/// Los tres grupos de la columna izquierda, con su rótulo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Notchi,
    Pages,
    System,
}

impl Group {
    pub const ALL: [Group; 3] = [Group::Notchi, Group::Pages, Group::System];

    pub fn title(self) -> &'static str {
        match self {
            Group::Notchi => "Notchi",
            Group::Pages => crate::t!("Pages"),
            Group::System => crate::t!("System"),
        }
    }
}

impl Section {
    pub fn title(self) -> &'static str {
        self.row().2.get()
    }

    pub fn group(self) -> Group {
        self.row().0
    }

    /// Las secciones que salen en la columna, en su orden: las que tienen
    /// algo que pintar.
    pub fn visible() -> Vec<Section> {
        Section::ALL.iter().copied().filter(|s| !blocks(*s).is_empty()).collect()
    }

    /// Su nombre estable, el de `notchi.exe --settings=<sección>`: el de su
    /// página en las de página (`PAGE_KEYS`).
    pub fn key(self) -> &'static str {
        self.row().1
    }

    /// La sección de un nombre de [`Section::key`], sin mirar mayúsculas.
    pub fn from_key(key: &str) -> Option<Section> {
        Section::ALL.iter().copied().find(|s| s.key().eq_ignore_ascii_case(key.trim()))
    }
}

/// La sección de cada página (`PAGE_KEYS`): adonde lleva su › en Páginas.
pub fn page_section(page: &str) -> Section {
    let own = |s: &Section| s.group() == Group::Pages && s.key() == page;
    Section::ALL.into_iter().find(own).unwrap_or(Section::Pages)
}

/// El nombre de una página: el de su sección, salvo el Agua, que comparte la
/// suya con los contadores (D194).
pub fn page_title(page: &str) -> &'static str {
    match page_section(page) {
        Section::Water => crate::t!("Water"),
        s => s.title(),
    }
}

/// Dónde se ve un ajuste (regla 4 del plan): en su sección, tras "Más
/// opciones" (todavía no hay ninguno), solo en "Todos los ajustes" o en
/// ningún sitio (lo que la app apunta para sí).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    Shown,
    More,
    AllSettings,
    Internal,
}

/// El icono monocromo de una fila; la app lo traduce a su `Icon`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    Battery,
    Bell,
    Bolt,
    CapsLock,
    Clipboard,
    Desktops,
    Drop,
    Headphones,
    Keyboard,
    ListChecks,
    Music,
    Resources,
    Sun,
    Timer,
    Tray,
    Volume,
    Wifi,
}

/// Un texto de la fila: fijo, o hecho con los ajustes de ahora (el nombre
/// de una fase, el porcentaje del tamaño).
#[derive(Clone, Copy)]
pub enum Label {
    Text(Text),
    Dynamic(fn(&Settings) -> String),
}

impl Label {
    pub fn text(&self, s: &Settings) -> String {
        match self {
            Label::Text(t) => t.get().to_string(),
            Label::Dynamic(f) => f(s),
        }
    }
}

/// Las filas que pinta la app con su propio código dentro de una tarjeta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CustomRow {
    /// "Idioma": la primera opción lleva el idioma del sistema.
    Language,
    /// "Seguir a la pantalla principal": depende de las pantallas conectadas.
    FollowMain,
    /// "Un notch en varias pantallas" (D355): solo con más de una conectada.
    SeveralDisplays,
    /// "Dónde salen los avisos": en la del cursor, en todas o en una de las
    /// conectadas; solo con más de un notch.
    AlertsOn,
    Version,
    DataFolder,
    LogsFolder,
    Licenses,
    /// "Exportar la configuración": pide a la app el diálogo de guardar.
    Export,
    /// "Importar la configuración": pide a la app el diálogo de abrir.
    Import,
    /// "Restablecer toda la configuración", con una segunda pulsación.
    ResetAll,
    /// Probar el sonido general de los avisos (D179).
    TestSound,
    /// "Preajuste" del Pomodoro: los de serie, los propios y "Personalizado"
    /// (D181).
    PomoPreset,
    /// "Guardar como preajuste propio".
    SavePreset,
    /// "Eliminar este preajuste", con "Deshacer".
    DeletePreset,
    /// "Lista para las tareas nuevas": las listas de `data.json`.
    DefaultList,
    /// "Quitar todo del Estante", con una segunda pulsación.
    ClearShelf,
    /// "Borrar el historial" del portapapeles, con una segunda pulsación.
    ClearClipboard,
    /// "Volver a ver la bienvenida" (D182).
    Welcome,
    /// "Novedades": las de cada versión que lleva el exe (D200).
    News,
    /// Los días de los recordatorios del agua (D194).
    WaterDays,
    /// "Región de formatos": las regiones que conoce Windows (D195).
    FormatRegion,
    /// Los preajustes de los formatos, cada uno con su botón (D195).
    FormatPresets,
    /// La gráfica, el disco o el adaptador de red que se mide: los de este PC
    /// (D470).
    Part(PartKind),
    /// Los días laborables, uno a uno (D195).
    WorkDays,
}

/// Cómo se cambia un ajuste en su fila.
#[derive(Clone, Copy)]
pub enum Control {
    Switch {
        get: fn(&Settings) -> bool,
        set: fn(&mut Settings, bool),
    },
    /// Una lista desplegable; `get` da la opción elegida.
    Choice {
        labels: fn() -> Vec<&'static str>,
        get: fn(&Settings) -> usize,
        set: fn(&mut Settings, usize),
    },
    /// Lo que va en una ranura del notch cerrado: la lista de
    /// [`piece_labels`]; `field` es la pieza elegida.
    Piece {
        swap: bool,
        field: fn(&mut Settings) -> &mut Piece,
    },
    /// Cómo se escribe la pieza de `field`: los formatos de
    /// [`closed_formats::offered`], cada uno con su ejemplo.
    Format {
        field: fn(&mut Settings) -> &mut Piece,
    },
    /// El contador − +: rango (mínimo, máximo, paso) y el número escrito.
    Stepper {
        range: fn(&Settings) -> (u32, u32, u32),
        get: fn(&Settings) -> u32,
        set: fn(&mut Settings, u32),
        label: fn(&Settings) -> String,
    },
    /// El deslizador: (mínimo, máximo, paso).
    Slider {
        range: (f32, f32, f32),
        get: fn(&Settings) -> f32,
        set: fn(&mut Settings, f32),
    },
    /// Un campo de texto; vacío enseña `placeholder`.
    Text {
        max: fn(&Settings) -> usize,
        field: fn(&mut Settings) -> &mut String,
        placeholder: fn() -> &'static str,
    },
    /// Un color de la skin (D180): la lista de `skin::color_labels` (con "El
    /// de Windows" si es un acento) y, con "Personalizado", el campo
    /// `#RRGGBB` junto a ella; `field` es el texto del color.
    Color {
        accent: bool,
        field: fn(&mut Settings) -> &mut String,
    },
    Custom(CustomRow),
    /// Una fila que no es un ajuste y lleva a la fila `id` de otra sección
    /// (regla "un ajuste, un sitio").
    Link(&'static str),
    /// Sin fila propia: la pinta un bloque especial o no se pinta.
    Special,
}

/// El valor de un ajuste, para compararlo con el de serie.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Bool(bool),
    Index(usize),
    Int(u32),
    Float(f32),
    Text(String),
}

/// De qué depende una fila: si `on` es falso, la fila sale atenuada, con
/// `why` debajo, y su control no responde (regla de dependencias, plan 5).
#[derive(Clone, Copy)]
pub struct Needs {
    pub on: fn(&Settings) -> bool,
    pub why: Label,
}

/// Un ajuste de la tabla.
#[derive(Clone, Copy)]
pub struct Entry {
    /// El identificador de su control (`set.…`, el que usan los widgets).
    pub id: &'static str,
    /// Las claves de `settings.json` que cambia, con puntos para las
    /// anidadas (`pomodoro.focus_min`); una clave cubre todo lo de debajo
    /// (`frost_glass`). Vacío si no es un ajuste (la versión, un preajuste).
    pub keys: &'static [&'static str],
    pub section: Section,
    pub layer: Layer,
    pub title: Label,
    pub subtitle: Option<Label>,
    pub icon: Option<Glyph>,
    pub control: Control,
    /// De qué depende; `None`, de nada.
    pub needs: Option<Needs>,
    /// Es una parte de la fila de encima: en su tarjeta va metida bajo ella.
    pub part: bool,
    /// Más palabras con las que se encuentra en el buscador (las dos
    /// lenguas), además de su título, su explicación y sus claves.
    pub words: Option<Text>,
}

impl Entry {
    const fn new(id: &'static str, keys: &'static [&'static str], section: Section, title: Text, control: Control) -> Entry {
        Entry {
            id,
            keys,
            section,
            layer: Layer::Shown,
            title: Label::Text(title),
            subtitle: None,
            icon: None,
            control,
            needs: None,
            part: false,
            words: None,
        }
    }

    /// Una fila de enlace a la fila `to` de otra sección.
    const fn link(id: &'static str, section: Section, title: Text, to: &'static str) -> Entry {
        Entry::new(id, &[], section, title, Control::Link(to))
    }

    const fn sub(self, t: Text) -> Entry {
        Entry {
            subtitle: Some(Label::Text(t)),
            ..self
        }
    }

    const fn sub_with(self, f: fn(&Settings) -> String) -> Entry {
        Entry {
            subtitle: Some(Label::Dynamic(f)),
            ..self
        }
    }

    const fn titled(self, f: fn(&Settings) -> String) -> Entry {
        Entry {
            title: Label::Dynamic(f),
            ..self
        }
    }

    const fn icon(self, g: Glyph) -> Entry {
        Entry { icon: Some(g), ..self }
    }

    const fn words(self, w: Text) -> Entry {
        Entry { words: Some(w), ..self }
    }

    const fn layer(self, layer: Layer) -> Entry {
        Entry { layer, ..self }
    }

    const fn part(self) -> Entry {
        Entry { part: true, ..self }
    }

    const fn needs(self, on: fn(&Settings) -> bool, why: Text) -> Entry {
        Entry {
            needs: Some(Needs { on, why: Label::Text(why) }),
            ..self
        }
    }

    const fn needs_with(self, on: fn(&Settings) -> bool, why: fn(&Settings) -> String) -> Entry {
        Entry {
            needs: Some(Needs {
                on,
                why: Label::Dynamic(why),
            }),
            ..self
        }
    }

    /// Si su control responde con estos ajustes (si no, sale atenuada).
    pub fn enabled(&self, s: &Settings) -> bool {
        self.needs.is_none_or(|n| (n.on)(s))
    }

    /// Su valor con estos ajustes, si su control lo tiene.
    pub fn value(&self, s: &Settings) -> Option<Value> {
        Some(match self.control {
            Control::Switch { get, .. } => Value::Bool(get(s)),
            Control::Choice { get, .. } => Value::Index(get(s)),
            Control::Piece { field, .. } => Value::Index(field(&mut s.clone()).index(&s.counters)),
            Control::Format { field } => Value::Index(format_at(s, *field(&mut s.clone()))?),
            Control::Stepper { get, .. } => Value::Int(get(s)),
            Control::Slider { get, .. } => Value::Float(get(s)),
            Control::Text { field, .. } | Control::Color { field, .. } => Value::Text(field(&mut s.clone()).clone()),
            Control::Custom(CustomRow::WaterDays) => Value::Int(s.water.days as u32),
            Control::Custom(CustomRow::WorkDays) => Value::Int((s.workdays & !WORKDAYS_OWN) as u32),
            Control::Custom(CustomRow::FormatRegion) => Value::Text(s.formats.region.clone()),
            Control::Custom(CustomRow::Part(p)) => Value::Text(part_text(s, p)),
            Control::Custom(_) | Control::Special | Control::Link(_) => return None,
        })
    }

    /// Su valor de serie (el de `Settings::default()`).
    pub fn default_value(&self) -> Option<Value> {
        self.value(&Settings::default())
    }

    /// La sección donde se ve su fila: la suya, o Avanzado si solo sale en
    /// "Todos los ajustes".
    pub fn home(&self) -> Section {
        match self.layer {
            Layer::AllSettings => Section::Advanced,
            _ => self.section,
        }
    }
}

/// Lo que dice un interruptor a su lado y en las filas que enseñan su valor.
pub const ON: Text = Text::new("On");
pub const OFF: Text = Text::new("Off");

pub fn on_off(on: bool) -> &'static str {
    if on {
        ON.get()
    } else {
        OFF.get()
    }
}

/// Lo elegido, sin mirar qué hay en el PC.
fn part_text(s: &Settings, pick: PartKind) -> String {
    let (mut all, at) = s.resources.options(pick, &Parts::default());
    all.swap_remove(at)
}

/// Cuál de los formatos que se ofrecen para `p` es el elegido; `None`, solo
/// tiene uno.
fn format_at(s: &Settings, p: Piece) -> Option<usize> {
    let chosen = s.closed.formats.get(p);
    closed_formats::offered(p, s).iter().position(|f| *f == chosen)
}

/// El valor de una fila escrito como se ve en ella (Activado, la opción
/// elegida, el número); vacío si no tiene control con valor.
pub fn value_text(e: &Entry, s: &Settings) -> String {
    match e.control {
        Control::Switch { get, .. } => on_off(get(s)).to_string(),
        Control::Choice { labels, get, .. } => labels().get(get(s)).copied().unwrap_or("").to_string(),
        Control::Piece { swap, field } => {
            let i = field(&mut s.clone()).index(&s.counters);
            piece_labels(s, swap)[i].to_string()
        }
        Control::Format { field } => {
            let p = *field(&mut s.clone());
            format_at(s, p).map_or(String::new(), |_| closed_formats::label(p, s.closed.formats.get(p), s))
        }
        Control::Stepper { label, .. } => label(s),
        // El valor con su unidad es lo que dice la fila; las de explicación
        // fija son medidas en dp.
        Control::Slider { get, .. } => match e.subtitle {
            Some(Label::Dynamic(f)) => f(s),
            _ => crate::tf!("{n} dp", n = crate::i18n::decimal(get(s) as f64, 0)),
        },
        Control::Text { field, .. } => field(&mut s.clone()).clone(),
        Control::Color { accent, field } => {
            let text = field(&mut s.clone()).clone();
            let i = crate::skin::color_index(&text, accent);
            let labels = crate::skin::color_labels(accent);
            if i + 1 == labels.len() {
                text
            } else {
                labels[i].to_string()
            }
        }
        Control::Custom(CustomRow::WaterDays) => crate::rules::day_names(s.water.days),
        Control::Custom(CustomRow::Part(p)) => part_text(s, p),
        Control::Custom(CustomRow::WorkDays) => match s.workdays & !WORKDAYS_OWN {
            0 => crate::t!("Like Windows").to_string(),
            days => crate::rules::day_names(days),
        },
        Control::Custom(CustomRow::FormatRegion) => match s.formats.region.as_str() {
            "" => crate::t!("Like Windows").to_string(),
            tag => tag.to_string(),
        },
        Control::Custom(_) | Control::Special | Control::Link(_) => String::new(),
    }
}

/// Las claves que ni "Restablecer" ni importar tocan (los contadores, sí los
/// de un archivo que los trae: `settings_edit::import`): "Iniciar con Windows"
/// es de este PC y, como complemento, no se escribe sin un Sí (D510); las
/// demás las lleva la app. Las reglas dadas por buenas valen solo en este PC
/// y solo con un sí del usuario, y las que el usuario apagó no vuelven a
/// correr sin que él las encienda (D186). Los contadores no son un gusto: los
/// hizo el usuario y sus toques están en `data.json` (D194).
pub const KEPT: [&str; 9] = [
    "settings_version",
    "autostart",
    "autostart_asked",
    "welcome_done",
    "look_offered",
    "news_seen",
    "rules",
    "rules_ok",
    "counters",
];

/// Las claves que vuelven a su valor de serie con "Restablecer esta
/// sección": las de sus filas a la vista, sin las de [`KEPT`].
pub fn section_keys(section: Section) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for e in ENTRIES
        .iter()
        .filter(|e| e.section == section && matches!(e.layer, Layer::Shown | Layer::More))
    {
        for k in e.keys {
            if !KEPT.contains(k) && !out.contains(k) {
                out.push(k);
            }
        }
    }
    out
}

/// Lo que se pinta en una sección, de arriba abajo.
#[derive(Clone, Copy)]
pub enum Block {
    /// El rótulo de un grupo de tarjetas.
    Header(Text),
    /// Una tarjeta con una fila por entrada (las que no salen se saltan).
    Card(&'static [&'static str]),
    /// La nota gris de debajo; con condición, solo cuando se cumple.
    Note(Text, Option<fn(&Settings) -> bool>),
    /// Lo que pinta la app con su código, con las entradas que cubre.
    Special(Special, &'static [&'static str]),
}

/// Las filas especiales.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Special {
    /// El dibujo de las pantallas, para elegir dónde va el notch.
    Monitors,
    /// Lo de tener más de un notch, bajo su rótulo "Experimental" (D355).
    SeveralDisplays,
    /// Las baldosas de los estilos y la de Rusty Files (D112, D157).
    Styles,
    /// "Ocultar en capturas" bajo los estilos, con cualquiera (D222).
    Capture,
    /// Por qué el cristal que se ve es ahumado, si toca ([`glass_needs_hiding`]).
    GlassNote,
    /// Los ajustes del cristal elegido (D133).
    Glass,
    /// Las páginas, con su interruptor y sus flechas de orden (D128).
    PageList,
    /// Los dispositivos detectados, cada uno con "Mostrar".
    DeviceList,
    /// Los reproductores vistos, cada uno con "Automático", "Preferido" o
    /// "Nunca" (D531).
    PlayerList,
    /// En qué pantallas sale la página Escritorios, si se eligen (D362).
    DesktopsOn,
    /// Los recursos de la página, cada uno con su interruptor y en su orden
    /// (D374).
    ResourceList,
    /// La página de recursos como quedará, con cifras inventadas (D371).
    ResourceSample,
    /// Avanzado > Todos los ajustes: cada valor de `settings.json` (6.8).
    AllSettings,
    /// La vista previa del notch cerrado, con sus ranuras (D175).
    ClosedPreview,
    EqualizerPreview,
    /// La carátula o lo que tapa, dibujadas para elegir (la bienvenida, D461).
    CoverChoice,
    /// Mis skins: guardar la de ahora, la lista con Duplicar, Exportar y
    /// Eliminar, e Importar (D180).
    MySkins,
    /// "Qué está en marcha": los servicios encendidos y qué los enciende
    /// (6.7, D181).
    Running,
    /// Los perfiles hechos, cada uno con lo que cambia y "Usar" (D182).
    Profiles,
    /// La lista de reglas y su editor (6.9, D186).
    Rules,
    /// La lista de fases del Pomodoro y su editor, con "Fase a fase" (D189).
    Phases,
    /// Las órdenes por línea de comandos: la lista y Copiar (6.14, D186).
    Commands,
    /// Los contadores del usuario y su editor (6.11, D194).
    Counters,
    /// Todos los formatos en una línea, con la fecha y la hora de ahora (D195).
    FormatSample,
}

/// Todas las entradas.
pub fn entries() -> &'static [Entry] {
    ENTRIES
}

/// La entrada de `id`.
pub fn entry(id: &str) -> Option<&'static Entry> {
    ENTRIES.iter().find(|e| e.id == id)
}

/// Los bloques de `section`, en orden.
pub fn blocks(section: Section) -> &'static [Block] {
    section.row().3
}

/// El rótulo de lo que todavía se está probando (D354).
pub const EXPERIMENTAL: Text = Text::new("Experimental");
const CHOOSE_CUSTOM: Text = Text::new("Choose Custom to set it");
const QUIET_FIRST: Text = Text::new("Turn on Quiet hours to choose it");
const GESTURE_WORDS: Text = Text::new("gesture mouse button scroll action");

/// Lo que tarda en salir la mascota: "30 s", "1 min", "1.5 min".
fn after_label(secs: u32) -> &'static str {
    match secs {
        90 => crate::t!("1.5 min"),
        s if s % 60 == 0 => crate::i18n::kept(crate::i18n::minutes(s as u64 / 60)),
        s => crate::i18n::kept(crate::tf!("{n} s", n = s)),
    }
}

/// Un retardo en segundos: `"0.35 s"`.
fn seconds(ms: u32) -> String {
    let n = crate::i18n::decimal(ms as f64 / 1000.0, if ms.is_multiple_of(100) { 1 } else { 2 });
    crate::tf!("{n} s", n)
}

/// "5 s".
fn whole_seconds(n: u32) -> String {
    crate::tf!("{n} s", n = crate::locale::current().int(n.into()))
}

/// Lo que se puede elegir en los umbrales de los avisos de Recursos.
const WARN_STEPS: (u32, u32, u32) = (WARN_RANGE.0 as u32, WARN_RANGE.1 as u32, 5);
const TURN_ON_WARNING: Text = Text::new("Turn on the warning to choose it");

/// Las piezas del notch cerrado y los contadores (`Piece::labels`), con "Nada"
/// (ranuras) o "Nada cambia" (reglas de "Comportamiento predeterminado", `swap`) delante.
pub fn piece_labels(s: &Settings, swap: bool) -> Vec<&str> {
    let mut l = Piece::labels(&s.counters);
    if swap {
        l[0] = NO_CHANGE.get();
    }
    l
}

const NO_MEDIA: Text = Text::new("Turn on the Music & video page or the equalizer to use it");
/// Por qué la carátula no saldría aunque se encienda (D461).
pub const COVER_PLACE: Text = Text::new("To use it, show the battery, or nothing on the left");
/// La fila que elige cómo se escribe la pieza de encima.
const FORMAT: Text = Text::new("Format");
const PIECE_WORDS: Text =
    Text::new("slot battery clock time seconds date equalizer thumbnail song water tasks cpu ram processor memory network disk");

/// Los días de "Primer día de la semana", en el orden de la semana; en
/// `FirstWeekday` van por cuándo llegaron.
const FIRST_DAYS: [FirstWeekday; 8] = [
    FirstWeekday::System,
    FirstWeekday::Monday,
    FirstWeekday::Tuesday,
    FirstWeekday::Wednesday,
    FirstWeekday::Thursday,
    FirstWeekday::Friday,
    FirstWeekday::Saturday,
    FirstWeekday::Sunday,
];
/// "Personalizado" en la lista de los días laborables.
const OWN_WORKDAYS: usize = WORKDAY_PRESETS.len() + 1;

fn workdays_index(s: &Settings) -> usize {
    match s.workdays {
        0 => 0,
        w => WORKDAY_PRESETS.iter().position(|p| *p == w).map_or(OWN_WORKDAYS, |i| i + 1),
    }
}

/// "Personalizado" empieza con los días de ahora.
fn choose_workdays(s: &mut Settings, i: usize) {
    s.workdays = match i {
        OWN_WORKDAYS if s.workdays & !WORKDAYS_OWN == 0 => crate::locale::current().workdays | WORKDAYS_OWN,
        OWN_WORKDAYS => s.workdays | WORKDAYS_OWN,
        i => i.checked_sub(1).and_then(|j| WORKDAY_PRESETS.get(j)).copied().unwrap_or(0),
    };
}

/// Lo que explica la fila de un patrón, o lo que le pasa al que hay escrito
/// (D195).
#[inline(never)]
fn pattern_help(s: &Settings, kind: Pattern) -> String {
    match (format_prefs::problem(s, kind), kind) {
        (Some(Problem::Empty), _) => crate::t!("Empty: the Windows format is used"),
        (Some(Problem::Invalid), _) => crate::t!("It doesn't work as a pattern: the Windows format is used"),
        (Some(Problem::Long), _) => crate::t!("Too long: only the first 40 characters are used"),
        (None, Pattern::Time) => crate::t!("H 24 h, h 12 h, mm minutes, tt AM or PM; words in 'quotes'"),
        (None, Pattern::Date) => crate::t!("d day, M month, y year, ddd and MMM names; words in 'quotes'"),
    }
    .to_string()
}

const OWN_PATTERN: Text = Text::new("Your own pattern decides it");

fn minutes(n: u32) -> String {
    crate::i18n::minutes(n as u64)
}

fn ml(n: u32) -> String {
    crate::water::fmt_amount(n)
}

/// Un tamaño de trago de más, o "Ninguno" sin botón.
fn sip_or_off(n: u32) -> String {
    if n == 0 {
        crate::t!("None").to_string()
    } else {
        ml(n)
    }
}

/// Un tamaño de trago de más: 0 (sin botón) o al menos 50 ml.
fn extra_sip(v: u32) -> u32 {
    if v == 0 {
        0
    } else {
        v.max(50)
    }
}

const TURN_ON_MASCOT: Text = Text::new("Turn on the mascot to choose it");
const TURN_ON_TASK_ALERTS: Text = Text::new("Turn on \"It's time\" alerts to choose it");

const SHOWN_WORDS: Text = Text::new("Format");
const NOTICE_WORDS: Text = Text::new("notification alert sound chime do not disturb");

/// El ciclo del Pomodoro es el de siempre, no una lista.
fn usual_cycle(s: &Settings) -> bool {
    !s.pomodoro.by_phase
}

const IN_THE_LIST: Text = Text::new("Each phase of your list has its own");

/// La duración propia de un aviso, o la general entre paréntesis.
fn own_length(s: &Settings, k: Kind) -> String {
    match s.alerts.each(k).ms {
        0 => crate::tf!("Same as all ({n})", n = seconds(s.alerts.ms(k))),
        ms => seconds(ms),
    }
}

/// Una fila que pinta la app (`CustomRow`), con las claves que cambia.
macro_rules! custom {
    ($id:literal, $section:ident, $en:literal, $row:expr $(, $key:literal)*) => {
        Entry::new($id, &[$($key),*], Section::$section, Text::new($en), Control::Custom($row))
    };
}

/// Lo que pinta un bloque especial (o nadie), con las claves que cambia.
macro_rules! special {
    ($id:literal, $section:ident, $en:literal $(, $key:literal)*) => {
        Entry::new($id, &[$($key),*], Section::$section, Text::new($en), Control::Special)
    };
}

/// La clave de `settings.json` de un campo: su nombre, con puntos.
macro_rules! key {
    ($first:ident $(. $rest:ident)*) => {
        concat!(stringify!($first) $(, ".", stringify!($rest))*)
    };
}

/// La fila de un campo de los ajustes: su clave sale del nombre del campo.
macro_rules! row {
    ($id:literal, $section:ident, $en:literal, $($field:ident).+, $control:expr) => {
        Entry::new($id, &[key!($($field).+)], Section::$section, Text::new($en), $control)
    };
}

/// Una fila que lleva a la fila `to` de otra sección.
macro_rules! link {
    ($id:literal, $section:ident, $en:literal, $to:literal) => {
        Entry::link($id, Section::$section, Text::new($en), $to)
    };
}

/// Un valor que la app apunta para sí, sin fila.
macro_rules! internal {
    ($id:literal, $section:ident, $en:literal, $($field:ident).+) => {
        row!($id, $section, $en, $($field).+, Control::Special).layer(Layer::Internal)
    };
}

/// Dónde está `v` en `all`, o `unknown` si no está.
fn index_of<T: PartialEq>(all: &[T], v: &T, unknown: usize) -> usize {
    all.iter().position(|x| x == v).unwrap_or(unknown)
}

/// Una lista desplegable sobre un campo: los valores que puede tomar y, en
/// el mismo orden, cómo se llaman: sus textos, `by` con lo que da el de cada
/// valor, o una función que los da todos. Un valor que no está enseña la
/// primera opción, o la de `or(n)`.
macro_rules! choice {
    ($id:literal, $section:ident, $en:literal, $($field:ident).+, $all:expr, [$($label:expr),+ $(,)?] $(, or($unknown:literal))?) => {
        choice!($id, $section, $en, $($field).+, $all, || vec![$($label),+] $(, or($unknown))?)
    };
    ($id:literal, $section:ident, $en:literal, $($field:ident).+, $all:expr, by($label:expr) $(, or($unknown:literal))?) => {
        choice!($id, $section, $en, $($field).+, $all, || $all.iter().map(|x| $label(*x)).collect() $(, or($unknown))?)
    };
    ($id:literal, $section:ident, $en:literal, $($field:ident).+, $all:expr, $labels:expr) => {
        choice!($id, $section, $en, $($field).+, $all, $labels, or(0))
    };
    ($id:literal, $section:ident, $en:literal, $($field:ident).+, $all:expr, $labels:expr, or($unknown:literal)) => {
        row!(
            $id,
            $section,
            $en,
            $($field).+,
            Control::Choice {
                labels: $labels,
                get: |s| index_of(&$all, &s.$($field).+, $unknown),
                set: |s, i| s.$($field).+ = $all[i],
            }
        )
    };
}

/// La ranura donde va la pieza de una regla de "Comportamiento predeterminado".
macro_rules! slot {
    ($id:literal, $rule:ident) => {
        choice!(
            $id,
            ClosedNotch,
            "Where it goes",
            closed.$rule.slot,
            Slot::ALL,
            by(|p| SLOT_LABELS[p as usize].get())
        )
        .needs(
            |s| s.closed.$rule.piece != Piece::Nothing,
            Text::new("Choose what shows to place it"),
        )
    };
}

/// El formato de la pieza elegida en un sitio.
macro_rules! piece_format {
    ($id:literal, $($field:ident).+) => {
        Entry::new(
            $id,
            &["closed.formats"],
            Section::ClosedNotch,
            FORMAT,
            Control::Format {
                field: |s| &mut s.$($field).+,
            },
        )
    };
}

/// Un deslizador sobre un campo.
macro_rules! slider {
    ($id:literal, $section:ident, $en:literal, $($field:ident).+, $range:expr) => {
        row!(
            $id,
            $section,
            $en,
            $($field).+,
            Control::Slider {
                range: $range,
                get: |s| s.$($field).+,
                set: |s, v| s.$($field).+ = v,
            }
        )
    };
}

/// Un deslizador de un factor: se guarda en centésimas y su explicación es el
/// porcentaje.
macro_rules! percent_slider {
    ($id:literal, $section:ident, $en:literal, $($field:ident).+, $range:expr) => {
        row!(
            $id,
            $section,
            $en,
            $($field).+,
            Control::Slider {
                range: $range,
                get: |s| s.$($field).+,
                set: |s, v| s.$($field).+ = (v * 100.0).round() / 100.0,
            }
        )
        .sub_with(|s| percent((s.$($field).+ * 100.0).round() as u32))
    };
}

/// Lo que va en una ranura del notch cerrado o, con `swap`, lo que la
/// sustituye mientras pasa algo.
macro_rules! piece {
    ($id:literal, $title:expr, $($field:ident).+, $swap:literal) => {
        Entry::new(
            $id,
            &[key!($($field).+)],
            Section::ClosedNotch,
            $title,
            Control::Piece {
                swap: $swap,
                field: |s| &mut s.$($field).+,
            },
        )
    };
}

/// Un campo de texto: lo que cabe en él y lo que enseña vacío.
macro_rules! text {
    ($id:literal, $section:ident, $en:literal, $($field:ident).+, $max:expr, $placeholder:expr) => {
        row!(
            $id,
            $section,
            $en,
            $($field).+,
            Control::Text {
                max: $max,
                field: |s| &mut s.$($field).+,
                placeholder: $placeholder,
            }
        )
    };
}

/// La acción de un clic, con la lista de `actions::CLICK_CHOICES`.
macro_rules! click {
    ($id:literal, $en:literal, $field:ident) => {
        choice!($id, Notch, $en, actions.$field, CLICK_CHOICES, click_labels).words(GESTURE_WORDS)
    };
}

/// Una elección de `formats` (D195): sus opciones las pone `format_prefs`.
macro_rules! pick {
    ($id:literal, $en:literal, $field:ident, $pick:ident) => {
        row!(
            $id,
            Language,
            $en,
            formats.$field,
            Control::Choice {
                labels: || format_prefs::labels(Pick::$pick),
                get: |s| s.formats.get(Pick::$pick),
                set: |s, i| s.formats.set(Pick::$pick, i),
            }
        )
    };
}

/// Cómo se escribe una cosa (`shown_as`): sus ejemplos los pone la tabla.
macro_rules! shown {
    // Atenuada mientras lo que escribe está apagado (`$name`, si no se llama
    // como la fila).
    ($id:literal, $section:ident, $en:literal, $field:ident, $thing:ident, if $on:expr) => {
        shown!($id, $section, $en, $field, $thing, if $on, $en)
    };
    ($id:literal, $section:ident, $en:literal, $field:ident, $thing:ident, if $on:expr, $name:literal) => {
        shown!($id, $section, $en, $field, $thing).needs_with($on, |_| crate::tf!("Turn on: {name}", name = crate::t!($name)))
    };
    ($id:literal, $section:ident, $en:literal, $field:ident, $thing:ident) => {
        row!(
            $id,
            $section,
            $en,
            shown_as.$field,
            Control::Choice {
                labels: || shown_as::labels(Thing::$thing),
                get: |s| s.shown_as.get(Thing::$thing),
                set: |s, i| s.shown_as.set(Thing::$thing, i),
            }
        )
        .words(SHOWN_WORDS)
    };
}

/// Un aviso con su interruptor en la tabla de avisos: una lista Apagado,
/// Sin sonido, El general o un sonido de Windows (D179).
macro_rules! notice {
    ($id:literal, $en:literal, $group:ident.$notice:ident, $kind:ident) => {
        Entry::new(
            $id,
            &[key!($group.$notice), key!(alerts.each.$notice.sound)],
            Section::Notices,
            Text::new($en),
            Control::Choice {
                labels: || sound_labels(true),
                get: |s| {
                    if s.$group.$notice {
                        1 + sound_index(s.alerts.each(Kind::$kind).sound)
                    } else {
                        0
                    }
                },
                set: |s, i| {
                    s.$group.$notice = i > 0;
                    if i > 0 {
                        s.alerts.each_mut(Kind::$kind).sound = sound_at(i - 1);
                    }
                },
            },
        )
        .words(NOTICE_WORDS)
    };
}

/// El sonido de un aviso que sale o no desde su propia sección.
macro_rules! notice_sound {
    ($id:literal, $en:literal, $notice:ident, $kind:ident) => {
        row!(
            $id,
            Notices,
            $en,
            alerts.each.$notice.sound,
            Control::Choice {
                labels: || sound_labels(false),
                get: |s| sound_index(s.alerts.each(Kind::$kind).sound),
                set: |s, i| s.alerts.each_mut(Kind::$kind).sound = sound_at(i),
            }
        )
        .words(NOTICE_WORDS)
    };
}

/// La duración propia de un aviso, en Todos los ajustes (0 = la general).
macro_rules! notice_ms {
    ($id:literal, $en:literal, $notice:ident, $kind:ident) => {
        row!(
            $id,
            Notices,
            $en,
            alerts.each.$notice.ms,
            Control::Stepper {
                range: |_| (0, OWN_MS_RANGE.1, OWN_MS_RANGE.0),
                get: |s| s.alerts.each(Kind::$kind).ms,
                set: |s, v| s.alerts.each_mut(Kind::$kind).ms = if v == 0 { 0 } else { v.max(OWN_MS_RANGE.0) },
                label: |s| own_length(s, Kind::$kind),
            }
        )
        .layer(Layer::AllSettings)
    };
}

/// Un límite (D187): su contador; debajo, su fila dice lo que cuesta subirlo.
macro_rules! limit {
    ($id:literal, $section:ident, $en:literal, $key:ident, $limit:ident) => {
        row!(
            $id,
            $section,
            $en,
            limits.$key,
            Control::Stepper {
                range: |_| Limit::$limit.range(),
                get: |s| s.limits.get(Limit::$limit) as u32,
                set: |s, v| s.limits.set(Limit::$limit, v),
                label: |s| crate::locale::current().int(s.limits.get(Limit::$limit) as u64),
            }
        )
        .words(LIMIT_WORDS)
    };
}

/// Un interruptor sobre un campo `bool`.
macro_rules! switch {
    ($id:literal, $section:ident, $en:literal, $($field:ident).+) => {
        row!(
            $id,
            $section,
            $en,
            $($field).+,
            Control::Switch {
                get: |s| s.$($field).+,
                set: |s, v| s.$($field).+ = v,
            }
        )
    };
}

/// Si el notch sabe lo que suena, para las imágenes del cerrado (D161).
fn watches_media(s: &Settings) -> bool {
    s.pages.music || s.closed.watches_media()
}

/// Si la carátula de una canción sale sola en el notch cerrado: lo que se elige
/// para la pausa es una parte de eso (D612).
fn shows_cover(s: &Settings) -> bool {
    s.closed.cover && s.closed.cover_fits() && watches_media(s)
}

/// Por qué no: lo que diga su fila o, si solo está apagada, encenderla.
fn cover_first(s: &Settings) -> String {
    let Some(cover) = entry("set.closed.cover") else {
        return String::new();
    };
    match cover.needs.filter(|_| !cover.enabled(s)) {
        Some(n) => n.why.text(s),
        None => crate::tf!("Turn on: {name}", name = cover.title.text(s)),
    }
}

fn cover_pause_label(wait: CoverPause) -> &'static str {
    match wait.minutes() {
        Some(0) => crate::t!("Right away"),
        Some(n) => crate::i18n::kept(minutes(n)),
        None => crate::t!("Never"),
    }
}

/// Una hora en punto con el formato de la región: "9:00 AM" (D247).
fn hour_label(h: u32) -> String {
    crate::locale::current().hour(h)
}

/// Un contador − + sobre un campo entero, con rango fijo; `label` escribe su
/// valor.
macro_rules! stepper {
    ($id:literal, $section:ident, $en:literal, $($field:ident).+, $range:expr, $label:expr) => {
        row!(
            $id,
            $section,
            $en,
            $($field).+,
            Control::Stepper {
                range: |_| $range,
                get: |s| s.$($field).+ as u32,
                set: |s, v| s.$($field).+ = v as _,
                label: |s| $label(s.$($field).+ as u32),
            }
        )
    };
}

const LIMIT_WORDS: Text = Text::new("limit maximum capacity size how many");

/// Un interruptor de página: el mismo en Páginas y en la sección de la
/// página. La última encendida no se apaga, salvo con un contador.
macro_rules! page_switch {
    ($id:literal, $section:ident, $en:literal, $page:ident) => {
        Entry::new(
            $id,
            &[key!(pages.$page)],
            Section::$section,
            Text::new($en),
            Control::Switch {
                get: |s| s.pages.$page,
                set: |s, v| {
                    s.pages.$page = v;
                    if !s.some_page() {
                        s.pages.$page = true;
                    }
                },
            },
        )
    };
}

/// "Mostrar la página en el notch", arriba de cada sección de página.
macro_rules! show_page {
    ($id:literal, $section:ident, $page:ident) => {
        page_switch!($id, $section, "Show the page on the notch", $page)
    };
}

const MODES: [GlassMode; 3] = [GlassMode::Auto, GlassMode::Dark, GlassMode::Light];
const FLUENCIES: [Fluency; 4] = [Fluency::Saver, Fluency::Normal, Fluency::High, Fluency::Max];
const QUALITIES: [BlurQuality; 3] = [BlurQuality::Fast, BlurQuality::Balanced, BlurQuality::Best];

/// Un ajuste de los dos cristales: la fila del Esmerilado y la del Líquido.
macro_rules! glass {
    ($id:literal, $field:ident, $frost:expr, $liquid:expr, $kind:ident($($arg:tt)*)) => {
        [
            glass!(@$kind concat!("set.frost.", $id), frost_glass.$field, $frost, Style::Frost, $($arg)*),
            glass!(@$kind concat!("set.liquid.", $id), liquid_glass.$field, $liquid, Style::Liquid, $($arg)*),
        ]
    };
    (@row $id:expr, $glass:ident.$field:ident, $title:expr, $control:expr) => {
        Entry::new($id, &[key!($glass.$field)], Section::Appearance, $title, $control)
    };
    // Con el porcentaje sobre el de serie, como en Apariencia.
    (@slider $id:expr, $glass:ident.$field:ident, $title:expr, $style:expr, $range:ident) => {
        glass!(@row $id, $glass.$field, $title, Control::Slider {
            range: ($range.min, $range.max, $range.step),
            get: |s| s.$glass.$field,
            set: |s, v| s.$glass.$field = v,
        })
        .sub_with(|s| percent(shown_percent(s.$glass.$field, GlassPrefs::defaults($style).$field, $range)))
    };
    (@choice $id:expr, $glass:ident.$field:ident, $title:expr, $style:expr, $all:ident, [$($label:expr),+]) => {
        glass!(@row $id, $glass.$field, $title, Control::Choice {
            labels: || vec![$($label),+],
            get: |s| index_of(&$all, &s.$glass.$field, 0),
            set: |s, i| s.$glass.$field = $all[i],
        })
    };
    (@switch $id:expr, $glass:ident.$field:ident, $title:expr, $style:expr,) => {
        glass!(@row $id, $glass.$field, $title, Control::Switch {
            get: |s| s.$glass.$field,
            set: |s, v| s.$glass.$field = v,
        })
    };
}

/// El editor de la skin (D180): con la de Rusty Files manda ella.
const NOT_RUSTY: Text = Text::new("Choose a style other than Rusty Files to edit it");
const AS_IN_RUSTY: Text = Text::new("Same as in Rusty Files");
/// Por qué un cristal se ve ahumado, donde Windows no sabe dejar el notch
/// fuera de una sola captura (D386, D420): bajo "Ocultar en capturas", en
/// Notch y en Apariencia.
pub const GLASS_NEEDS_HIDING: Text =
    Text::new("If the notch isn't hidden from captures, Frosted and Liquid look like Smoked: the glass has to copy what's behind it without copying itself.");

/// Si toca decirlo con estos ajustes. `glass`: el estilo que se ve es de
/// cristal, el suyo o el de Rusty Files.
pub fn glass_needs_hiding(s: &Settings, glass: bool) -> bool {
    glass && crate::capture::copy_from(s.hide_in_capture, crate::capture::list_refused()).is_none()
}

/// Las filas de las partes de Rusty Files, que solo salen mientras se sigue.
pub const RUSTY_PARTS: [&str; 4] = ["set.rusty.material", "set.rusty.accent", "set.rusty.font", "set.rusty.text_size"];
/// De ellas, las que ahora hacen algo: ninguna si no se eligió seguirlo, y solo
/// el material y el énfasis con un Rusty Files que no escribe `look.json`
/// (`look`), que no dice su letra ni su tamaño. Con todas apagadas no se sigue
/// nada (D482), pero las filas siguen ahí para volver.
pub fn rusty_parts(s: &Settings, look: bool) -> &'static [&'static str] {
    match (s.chose_rusty(), look) {
        (false, _) => &[],
        (true, false) => &RUSTY_PARTS[..2],
        (true, true) => &RUSTY_PARTS,
    }
}
const SKIN_WORDS: Text = Text::new("skin theme colour color custom editor");

fn skin_editable(s: &Settings) -> bool {
    !s.follows_rusty_material()
}

/// El acento de la skin: con el de Rusty Files encendido, manda el suyo.
fn skin_accent(s: &Settings) -> bool {
    skin_editable(s) && !s.follows_rusty_accent()
}

fn skin_accent_why(s: &Settings) -> String {
    if skin_editable(s) {
        crate::t!("Turn off following Rusty Files' accent to edit it").to_string()
    } else {
        NOT_RUSTY.get().to_string()
    }
}

/// El fondo y el borde, solo sin cristal: con cristal los pinta el cristal.
fn skin_solid(s: &Settings) -> bool {
    skin_editable(s) && !s.style.is_glass()
}

fn skin_solid_why(s: &Settings) -> String {
    if !skin_editable(s) {
        NOT_RUSTY.get().to_string()
    } else {
        crate::t!("With glass, the glass paints it").to_string()
    }
}

/// Una opacidad de la skin que vuelve a "como el estilo" si se deja en la
/// del estilo.
fn skin_alpha(v: f32, stock: f32) -> Option<f32> {
    let v = (v * 100.0).round() / 100.0;
    ((v - stock).abs() > 0.004).then_some(v)
}

/// Un color de la skin.
macro_rules! skin_color {
    ($id:literal, $en:literal, $field:ident, $accent:expr, $solid:expr) => {{
        let color = Control::Color {
            accent: $accent,
            field: |s| &mut s.skin.$field,
        };
        let e = row!($id, Appearance, $en, skin.$field, color).words(SKIN_WORDS);
        if $solid {
            e.needs_with(skin_solid, skin_solid_why)
        } else {
            e.needs(skin_editable, NOT_RUSTY)
        }
    }};
}

/// La opacidad de una parte de la skin; sin elegir, la del estilo.
macro_rules! skin_alpha {
    ($id:literal, $en:literal, $field:ident, $part:ident) => {
        row!(
            $id,
            Appearance,
            $en,
            skin.$field,
            Control::Slider {
                range: (0.0, 1.0, 0.05),
                get: |s| s.skin.$field.unwrap_or(crate::look::look_for(s.style).$part.a),
                set: |s, v| s.skin.$field = skin_alpha(v, crate::look::look_for(s.style).$part.a),
            }
        )
        .sub_with(|s| percent((s.skin.$field.unwrap_or(crate::look::look_for(s.style).$part.a) * 100.0).round() as u32))
        .needs_with(skin_solid, skin_solid_why)
    };
}

const READ_BATTERY: Text = Text::new("Turn on battery reading to use it");
const CHOOSE_WITH_REMINDERS: Text = Text::new("Turn on reminders to choose it");

const ROWS: &[Entry] = &[
    // General
    switch!("set.autostart", General, "Start with Windows", autostart).words(Text::new("startup boot login")),
    choice!(
        "set.hover",
        Notch,
        "Open the notch",
        hover,
        HoverOpen::NAMED,
        [
            crate::t!("Fast"),
            crate::t!("Normal"),
            crate::t!("Slow"),
            crate::t!("Click only"),
            crate::t!("Custom"),
        ],
        or(1)
    )
    .sub(Text::new("When the pointer reaches it"))
    .words(Text::new("delay speed hover pointer mouse")),
    stepper!(
        "set.hover.ms",
        Notch,
        "Opening delay",
        open_close.open_ms,
        (0, DELAY_MAX_MS, 50),
        seconds
    )
    .needs(|s| s.hover == HoverOpen::Custom, CHOOSE_CUSTOM),
    choice!(
        "set.close",
        Notch,
        "Close the notch",
        open_close.close,
        HoverClose::ALL,
        [
            crate::t!("Fast"),
            crate::t!("Normal"),
            crate::t!("Slow"),
            crate::t!("Never"),
            crate::t!("Custom"),
        ],
        or(1)
    )
    .sub_with(|s| {
        if s.open_close.close == HoverClose::Never {
            crate::t!("Click an empty part of the notch to close it")
        } else {
            crate::t!("When the pointer leaves it")
        }
        .to_string()
    })
    .words(Text::new("delay speed hover pointer mouse")),
    stepper!(
        "set.close.ms",
        Notch,
        "Closing delay",
        open_close.close_ms,
        (0, DELAY_MAX_MS, 50),
        seconds
    )
    .needs(|s| s.open_close.close == HoverClose::Custom, CHOOSE_CUSTOM),
    // Qué página sale al abrir (6.6 del plan, D177).
    Entry::new(
        "set.open_page",
        &["open_close.page"],
        Section::Notch,
        Text::new("Page when opening"),
        Control::Choice {
            labels: open_page_labels,
            get: |s| s.open_close.page.index(),
            set: |s, i| s.open_close.page = OpenPage::from_index(i),
        },
    )
    .sub(Text::new("Smart: what's playing, Pomodoro, overdue tasks or the last page")),
    switch!("set.lift", ClosedNotch, "Lift on hover", lift_on_hover).sub(Text::new("The closed notch grows a little under the pointer")),
    // La acción de cada gesto (6.2 del plan, D177; el clic derecho, D135).
    click!("set.right_click", "Right-click on the notch", right_click),
    click!("set.middle_click", "Middle-click on the notch", middle_click),
    click!("set.double_click", "Double-click on the closed notch", double_click)
        .sub(Text::new("A single click then waits a moment to tell them apart")),
    choice!(
        "set.wheel",
        Notch,
        "Wheel on the closed notch",
        actions.wheel,
        Wheel::ALL,
        wheel_labels
    )
    .words(GESTURE_WORDS),
    // El idioma de la interfaz (D147): "Sistema" sigue a Rusty Files o a
    // Windows; los nombres de los idiomas van en su propio idioma.
    custom!(
        "set.language",
        Language,
        "Language",
        CustomRow::Language,
        "language",
        "language_chosen"
    )
    .words(Text::new("translate english spanish")),
    internal!("set.autostart_asked", General, "Start with Windows already asked", autostart_asked),
    // La bienvenida y el aspecto de serie ya ofrecido (D182).
    custom!("set.welcome", General, "See the welcome again", CustomRow::Welcome)
        .sub(Text::new("The first steps, one by one; your settings stay as they are"))
        .words(Text::new("tour guide first steps tutorial start")),
    internal!("set.welcome_done", General, "Welcome already seen", welcome_done),
    internal!("set.look_offered", General, "Last new look offered", look_offered),
    internal!("set.news_seen", About, "Last version whose news were shown", news_seen),
    // Reglas y perfiles (7.16; D182, D186).
    switch!("set.rules", Rules, "Rules", rules).sub(Text::new("When something happens, Notchi does what you say")),
    special!("set.rules.list", Rules, "Your rules").words(Text::new("automation when then trigger schedule reminder open program")),
    internal!("set.rules_ok", Rules, "Rules that may open programs", rules_ok),
    special!("set.commands", Rules, "Commands from outside").words(Text::new("command line terminal shortcut script")),
    special!("set.profiles", Rules, "Profiles").words(Text::new("light saving minimum usage default look")),
    internal!("set.version", About, "Settings file version", settings_version),
    // Pantalla
    special!("set.monitor", Display, "Notch display", "displays.show", "displays.chosen"),
    custom!(
        "set.monitor.main",
        Display,
        "Follow the main display",
        CustomRow::FollowMain,
        "displays.show",
        "displays.chosen"
    )
    .sub(Text::new("If the main display changes, the notch moves with it")),
    custom!(
        "set.monitor.several",
        Display,
        "Notch on several displays",
        CustomRow::SeveralDisplays,
        "displays.show",
        "displays.chosen"
    )
    .sub(Text::new("On all of them, or only on the ones you mark above"))
    .words(EXPERIMENTAL),
    custom!(
        "set.monitor.alerts",
        Display,
        "Where notifications show",
        CustomRow::AlertsOn,
        "displays.alerts",
        "displays.alerts_on"
    ),
    percent_slider!("set.scale", Display, "Notch size", scale, (0.8, 1.6, 0.05)).words(Text::new("big small scale zoom")),
    // Apariencia
    special!("set.style", Appearance, "Style", "style").words(Text::new("theme skin color glass")),
    special!("set.style.rusty", Appearance, "Follow the Rusty Files skin", "follow_rusty_skin"),
    // Lo que se sigue de Rusty Files, por partes (D382): bajo las baldosas,
    // solo si se eligió seguirlo.
    switch!("set.rusty.material", Appearance, "Material", rusty.material)
        .sub(AS_IN_RUSTY)
        .words(Text::new("transparent blur")),
    switch!("set.rusty.accent", Appearance, "Accent", rusty.accent).sub(AS_IN_RUSTY),
    switch!("set.rusty.font", Appearance, "Font", rusty.font).sub(AS_IN_RUSTY),
    switch!("set.rusty.text_size", Appearance, "Text size", rusty.text_size)
        .sub(AS_IN_RUSTY)
        .words(Text::new("big small scale zoom")),
    special!("set.glass", Appearance, "Glass", "frost_glass", "liquid_glass").words(Text::new("transparent blur")),
    // Editar la skin (D180).
    text!(
        "set.skin.name",
        Appearance,
        "Name",
        skin.name,
        |_| crate::skin::NAME_MAX,
        || crate::t!("My skin")
    )
    .sub(Text::new("The name it is saved with in My skins"))
    .words(SKIN_WORDS)
    .needs(skin_editable, NOT_RUSTY),
    skin_color!("set.skin.ground", "Background", ground, false, true),
    skin_alpha!("set.skin.ground_alpha", "Background opacity", ground_alpha, ground).words(Text::new("transparent translucent")),
    skin_color!("set.skin.ink", "Text and icons", ink, false, false),
    percent_slider!(
        "set.skin.dim",
        Appearance,
        "Secondary text dimming",
        skin.dim,
        crate::skin::DIM_RANGE
    )
    .words(SKIN_WORDS)
    .needs(skin_editable, NOT_RUSTY),
    skin_color!("set.skin.border", "Border", border, false, true),
    skin_alpha!("set.skin.border_alpha", "Border opacity", border_alpha, border).words(SKIN_WORDS),
    slider!(
        "set.skin.border_w",
        Appearance,
        "Border width",
        skin.border_w,
        crate::skin::BORDER_W_RANGE
    )
    .sub_with(|s| crate::tf!("{n} dp", n = crate::i18n::decimal(s.skin.border_w as f64, 1)))
    .words(Text::new("outline edge stroke"))
    .needs_with(skin_solid, skin_solid_why),
    skin_color!("set.skin.accent", "Accent", accent, true, false)
        .sub(Text::new("Notchi's blue: buttons, Music and Clipboard"))
        .needs_with(skin_accent, skin_accent_why),
    skin_color!("set.skin.focus", "Pomodoro focus", focus, true, false),
    skin_color!("set.skin.rest", "Pomodoro break", rest, true, false),
    skin_color!("set.skin.water", "Water", water, true, false),
    percent_slider!("set.skin.corners", Appearance, "Corners", skin.corners, crate::skin::CORNERS_RANGE)
        .words(Text::new("shape radius round square"))
        .needs(skin_editable, NOT_RUSTY),
    slider!(
        "set.skin.shoulders",
        Appearance,
        "Shoulders",
        skin.shoulders,
        crate::skin::SHOULDERS_RANGE
    )
    .sub(Text::new("The curves that join the notch to the top edge"))
    .words(Text::new("shape ears"))
    .needs(skin_editable, NOT_RUSTY),
    special!("set.skin.mine", Appearance, "My skins").words(Text::new("skin save export import share notchiskin")),
    switch!("set.minimal", ClosedNotch, "Minimal", minimal)
        .sub(Text::new("The closed notch shrinks to a thin line"))
        .words(Text::new("line thin small")),
    choice!(
        "set.time_format",
        Language,
        "Time format",
        time_format,
        TimeFormat::NAMED,
        [crate::t!("Like Windows"), "24 h", "12 h", crate::t!("Custom")]
    )
    .words(Text::new("clock")),
    text!(
        "set.fmt.time",
        Language,
        "Time pattern",
        formats.time_pattern,
        |_| PATTERN_KEPT,
        || "HH:mm"
    )
    .sub_with(|s| pattern_help(s, Pattern::Time))
    .words(Text::new("custom clock separator"))
    .needs(|s| s.time_format == TimeFormat::Custom, CHOOSE_CUSTOM),
    pick!("set.fmt.zero", "Zero before the hour", hour_zero, HourZero).needs(|s| s.time_format != TimeFormat::Custom, OWN_PATTERN),
    pick!("set.fmt.am_pm", "AM and PM", am_pm, AmPm).words(Text::new("12 h morning afternoon")),
    link!(
        "set.link.seconds",
        Language,
        "Seconds: the clock piece with seconds",
        "set.closed.center"
    ),
    choice!(
        "set.date_format",
        Language,
        "Date format",
        date_format,
        DateFormat::NAMED,
        [
            crate::t!("Full", ctx = "date format"),
            crate::t!("Short"),
            crate::t!("Day and month"),
            crate::t!("Numbers"),
            crate::t!("Custom"),
        ]
    )
    .words(Text::new("clock calendar")),
    text!(
        "set.fmt.date",
        Language,
        "Date pattern",
        formats.date_pattern,
        |_| PATTERN_KEPT,
        || "ddd d MMM yyyy"
    )
    .sub_with(|s| pattern_help(s, Pattern::Date))
    .words(Text::new("custom day month year"))
    .needs(|s| s.date_format == DateFormat::Custom, CHOOSE_CUSTOM),
    pick!("set.fmt.order", "Date order", date_order, DateOrder)
        .words(Text::new("day month year"))
        .needs(|s| s.date_format != DateFormat::Custom, OWN_PATTERN),
    pick!("set.fmt.separator", "Date separator", date_separator, DateSeparator)
        .sub(Text::new("When the month is a number"))
        .needs(|s| s.date_format != DateFormat::Custom, OWN_PATTERN),
    pick!("set.fmt.month", "The month", date_month, DateMonth).needs(|s| s.date_format != DateFormat::Custom, OWN_PATTERN),
    pick!("set.fmt.year", "The year", date_year, DateYear).needs(|s| s.date_format != DateFormat::Custom, OWN_PATTERN),
    custom!(
        "set.fmt.region",
        Language,
        "Region for the formats",
        CustomRow::FormatRegion,
        "formats.region"
    )
    .sub(Text::new("The other formats follow it"))
    .words(Text::new("country locale")),
    custom!("set.fmt.presets", Language, "Set all the formats", CustomRow::FormatPresets).words(Text::new("preset ISO 8601 windows")),
    pick!("set.fmt.calendar", "Calendar", calendar, Calendar)
        .sub(Text::new("For today's date"))
        .words(Text::new("islamic persian hebrew thai japanese gregorian")),
    pick!("set.fmt.second", "Second calendar", second_calendar, SecondCalendar)
        .sub(Text::new("On each day of the planner"))
        .words(Text::new("islamic persian hebrew thai japanese")),
    pick!("set.fmt.week", "Week number", week_number, WeekNumber).sub(Text::new("On the planner's calendar")),
    pick!("set.fmt.decimal", "Decimals", decimal, Decimal).words(Text::new("comma point separator")),
    pick!("set.fmt.thousands", "Thousands", thousands, Thousands).words(Text::new("comma point separator")),
    pick!("set.fmt.grouping", "Digit grouping", grouping, Grouping).words(Text::new("lakh crore indian")),
    pick!("set.fmt.digits", "Digits", digits, Digits).words(Text::new("arabic persian numerals")),
    pick!("set.fmt.percent", "Percentages", percent, Percent),
    pick!("set.fmt.size", "File sizes", file_size, FileSize).words(Text::new("KB MB GB KiB MiB")),
    pick!("set.fmt.duration", "Durations", durations, Durations).words(Text::new("minutes hours")),
    // La semana y las unidades (fase 2 de internacionalización, D173): con
    // "Sistema", lo que diga la región de Windows.
    choice!(
        "set.first_day",
        Language,
        "First day of the week",
        first_weekday,
        FIRST_DAYS,
        [
            crate::t!("Like Windows"),
            crate::t!("Monday", ctx = "first day of the week"),
            crate::t!("Tuesday", ctx = "first day of the week"),
            crate::t!("Wednesday", ctx = "first day of the week"),
            crate::t!("Thursday", ctx = "first day of the week"),
            crate::t!("Friday", ctx = "first day of the week"),
            crate::t!("Saturday", ctx = "first day of the week"),
            crate::t!("Sunday", ctx = "first day of the week"),
        ]
    )
    .sub(Text::new("Where the calendar's weeks begin"))
    .words(Text::new("week monday sunday saturday calendar start")),
    Entry::new(
        "set.workdays",
        &["workdays"],
        Section::Language,
        Text::new("Workdays"),
        Control::Choice {
            labels: || {
                vec![
                    crate::t!("Like Windows"),
                    crate::t!("Monday to Friday"),
                    crate::t!("Sunday to Thursday"),
                    crate::t!("Monday to Saturday"),
                    crate::t!("Saturday to Thursday"),
                    crate::t!("Custom"),
                ]
            },
            get: workdays_index,
            set: choose_workdays,
        },
    )
    .sub(Text::new("Tasks that repeat on workdays follow them"))
    .words(Text::new("weekend weekdays work repeat tasks")),
    custom!("set.workdays.days", Language, "Which days", CustomRow::WorkDays, "workdays")
        .needs(|s| workdays_index(s) == OWN_WORKDAYS, CHOOSE_CUSTOM),
    choice!(
        "set.units",
        Language,
        "Units",
        units,
        Units::NAMED,
        [
            crate::t!("Like Windows"),
            crate::t!("Metric (ml, L)"),
            crate::t!("US (fl oz)"),
            crate::t!("Imperial (fl oz)"),
            crate::t!("Cups (240 ml)"),
        ]
    )
    .sub(Text::new("For the water"))
    .words(Text::new("metric ounces liters litres water ml oz imperial measure")),
    switch!("set.capture", Notch, "In screenshots and screen sharing", hide_in_capture)
        .sub(Text::new("Screenshots, recordings and video calls don't show it"))
        .words(Text::new("privacy record share hide")),
    switch!("set.fullscreen", Notch, "In full screen", hide_fullscreen)
        .sub(Text::new("Games, videos and presentations"))
        .words(Text::new("hide")),
    // Páginas: el orden de PAGE_KEYS (la lista especial las busca así).
    page_switch!("set.page.music", Pages, "Music & video", music).icon(Glyph::Music),
    page_switch!("set.page.pomodoro", Pages, "Pomodoro", pomodoro).icon(Glyph::Timer),
    page_switch!("set.page.water", Pages, "Water", water).icon(Glyph::Drop),
    page_switch!("set.page.shelf", Pages, "Shelf", shelf).icon(Glyph::Tray),
    page_switch!("set.page.todo", Pages, "Tasks", todo).icon(Glyph::ListChecks),
    page_switch!("set.page.devices", Pages, "Devices", devices).icon(Glyph::Battery),
    page_switch!("set.page.clipboard", Pages, "Clipboard", clipboard).icon(Glyph::Clipboard),
    page_switch!("set.page.desktops", Pages, "Desktops", desktops).icon(Glyph::Desktops),
    page_switch!("set.page.resources", Pages, "System resources", resources).icon(Glyph::Resources),
    special!("set.page.order", Pages, "Page order", "pages.order"),
    // El historial del portapapeles (D142): de serie, solo en memoria.
    switch!("set.clip.keep", Clipboard, "Save clipboard history", keep_clipboard)
        .icon(Glyph::Clipboard)
        .sub(Text::new("Otherwise it's cleared when Notchi closes"))
        .words(Text::new("disk save")),
    // Avisos y sonidos (D179). No molestar.
    switch!("set.al.paused", Notices, "Pause notifications", alerts.paused)
        .sub(Text::new("Until you turn it off; also in the tray menu"))
        .words(NOTICE_WORDS),
    switch!("set.al.quiet", Notices, "Quiet hours", alerts.quiet).words(NOTICE_WORDS),
    stepper!("set.al.from", Notices, "From", alerts.quiet_from, (0, 23, 1), hour_label).needs(|s| s.alerts.quiet, QUIET_FIRST),
    stepper!("set.al.to", Notices, "To", alerts.quiet_to, (0, 23, 1), hour_label).needs(|s| s.alerts.quiet, QUIET_FIRST),
    switch!("set.al.windows", Notices, "Follow Windows' Do not disturb", alerts.follow_windows)
        .sub(Text::new("Also with a presentation or a full-screen app"))
        .words(NOTICE_WORDS),
    switch!("set.al.focus", Notices, "During Pomodoro focus", alerts.during_focus).words(NOTICE_WORDS),
    // Sonido y duración.
    choice!("set.al.sound", Notices, "Sound", alerts.sound, SOUNDS, by(Sound::label))
        .sub(Text::new("Windows sounds, at Windows' volume"))
        .words(NOTICE_WORDS),
    custom!("set.al.test", Notices, "Try the sound", CustomRow::TestSound),
    choice!(
        "set.al.length",
        Notices,
        "How long they last",
        alerts.length,
        LENGTHS,
        by(Length::label),
        or(1)
    )
    .words(Text::new("duration time seconds")),
    stepper!(
        "set.al.pct",
        Notices,
        "Custom length",
        alerts.length_pct,
        (PCT_RANGE.0, PCT_RANGE.1, 25),
        percent
    )
    .sub(Text::new("Of the normal length"))
    .needs(|s| s.alerts.length == Length::Custom, CHOOSE_CUSTOM),
    // La tabla: del sistema.
    notice!("set.n.charger", "Charger", notices.charger, Charger).icon(Glyph::Bolt),
    notice!("set.n.headphones", "Headphones", notices.headphones, Headphones).icon(Glyph::Headphones),
    notice!("set.n.network", "Internet", notices.network, Network).icon(Glyph::Wifi),
    notice!("set.n.pc_battery", "Computer battery", alerts.pc_battery, PcBattery)
        .icon(Glyph::Battery)
        .sub(Text::new("Below 20% unplugged, or full while charging")),
    switch!("set.n.song", Notices, "New song", alerts.song)
        .icon(Glyph::Music)
        .sub(Text::new("Title and artist when a song starts")),
    switch!("set.h.volume", Notices, "Volume", huds.volume).icon(Glyph::Volume),
    switch!("set.h.brightness", Notices, "Brightness", huds.brightness).icon(Glyph::Sun),
    switch!("set.h.caps", Notices, "Caps Lock", huds.caps_lock).icon(Glyph::CapsLock),
    switch!("set.h.language", Notices, "Keyboard language", huds.language).icon(Glyph::Keyboard),
    // Los recordatorios: salen o no desde su sección; aquí, su sonido.
    notice_sound!("set.al.s.pomodoro", "Pomodoro phase end", pomodoro, PomodoroEnd).icon(Glyph::Timer),
    notice_sound!("set.al.s.water", "Water and counters", water, Water)
        .icon(Glyph::Drop)
        .needs(
            |s| s.reminds(),
            Text::new("Turn on the reminders of the water or a counter to choose it"),
        ),
    notice_sound!("set.al.s.task", "\"It's time\"", task, Task)
        .icon(Glyph::ListChecks)
        .needs(
            |s| s.pages.todo && s.todo.alerts,
            Text::new("Turn on \"It's time\" alerts to choose it"),
        ),
    notice_sound!("set.al.s.low_battery", "Device low battery", low_battery, LowBattery)
        .icon(Glyph::Battery)
        .needs(
            |s| s.devices.enabled && s.devices.low_alert,
            Text::new("Turn on the low battery alert to choose it"),
        ),
    // La duración propia de cada aviso, solo en Todos los ajustes.
    notice_ms!("set.al.ms.charger", "Charger: length", charger, Charger),
    notice_ms!("set.al.ms.headphones", "Headphones: length", headphones, Headphones),
    notice_ms!("set.al.ms.network", "Internet: length", network, Network),
    notice_ms!("set.al.ms.pc_battery", "Computer battery: length", pc_battery, PcBattery),
    notice_ms!("set.al.ms.song", "New song: length", song, Song),
    notice_ms!("set.al.ms.volume", "Volume: length", volume, Volume),
    notice_ms!("set.al.ms.brightness", "Brightness: length", brightness, Brightness),
    notice_ms!("set.al.ms.caps_lock", "Caps Lock: length", caps_lock, CapsLock),
    notice_ms!("set.al.ms.language", "Keyboard language: length", language, Language),
    notice_ms!("set.al.ms.pomodoro", "Pomodoro phase end: open for", pomodoro, PomodoroEnd),
    notice_ms!("set.al.ms.water", "Water reminder: length", water, Water),
    notice_ms!("set.al.ms.task", "\"It's time\": length", task, Task),
    notice_ms!("set.al.ms.low_battery", "Device low battery: length", low_battery, LowBattery),
    // Dispositivos
    switch!("set.dev.enabled", Devices, "Read the battery of wireless devices", devices.enabled)
        .icon(Glyph::Battery)
        .sub(Text::new("Asks the devices every few minutes"))
        .words(Text::new("mouse headset keyboard controller Bluetooth")),
    switch!("set.dev.bar", Devices, "Show in the bar", devices.in_bar).needs(|s| s.devices.enabled, READ_BATTERY),
    show_page!("set.dev.page", Devices, devices),
    switch!("set.dev.alert", Devices, "Low battery alert", devices.low_alert)
        .icon(Glyph::Bell)
        .needs(|s| s.devices.enabled, READ_BATTERY),
    stepper!(
        "set.dev.threshold",
        Devices,
        "Threshold",
        devices.low_threshold,
        (LOW_THRESHOLD_RANGE.0 as u32, LOW_THRESHOLD_RANGE.1 as u32, 5),
        percent
    )
    .needs_with(
        |s| s.devices.enabled && s.devices.low_alert,
        |s| {
            if s.devices.enabled {
                crate::t!("Turn on the low battery alert to choose it").to_string()
            } else {
                READ_BATTERY.get().to_string()
            }
        },
    ),
    special!("set.dev.show", Devices, "Hidden devices", "devices.hidden"),
    // Mascota
    switch!("set.mascot", ClosedNotch, "Mascot", mascot)
        .sub(Text::new("Appears on the notch when you're away from the PC"))
        .words(Text::new("Bolitas")),
    choice!(
        "set.mascot.after",
        ClosedNotch,
        "Appears after",
        mascot_after_s,
        MASCOT_AFTER_OPTIONS,
        by(after_label),
        or(2)
    )
    .needs(|s| s.mascot, TURN_ON_MASCOT),
    choice!(
        "set.mascot.character",
        ClosedNotch,
        "Character",
        mascot_character,
        MascotCharacter::NAMED,
        [crate::t!("Calm"), crate::t!("Normal"), crate::t!("Restless")]
    )
    .sub(Text::new("How often it blinks and looks around"))
    .needs(|s| s.mascot, TURN_ON_MASCOT),
    // Accesibilidad (7.15, D181).
    choice!(
        "set.reduce_motion",
        Accessibility,
        "Reduce motion",
        reduce_motion,
        ReduceMotion::NAMED,
        [crate::t!("Like Windows"), ON.get(), OFF.get()]
    )
    .sub(Text::new("The notch changes size without bouncing"))
    .words(Text::new("animation movement accessibility bounce")),
    // Música y vídeo
    switch!("set.lyrics", Music, "Lyrics", lyrics_online)
        .sub(Text::new("Synced lyrics on the Music page"))
        .words(Text::new("LRCLIB karaoke internet")),
    choice!(
        "set.eq.style",
        Music,
        "Bar style",
        visualizer.style,
        [0, 1, 2, 3],
        [crate::t!("Classic"), crate::t!("Wave"), crate::t!("Mirrored"), crate::t!("Dots")]
    ),
    switch!("set.eq.reactive", Music, "React to output volume", visualizer.reactive)
        .sub(Text::new("Uses the current audio level from all apps")),
    switch!("set.eq.artwork", Music, "Match album artwork", visualizer.artwork),
    switch!("set.eq.gradient", Music, "Artwork gradient", visualizer.gradient)
        .needs(|s| s.visualizer.artwork, Text::new("Turn on Match album artwork")),
    row!(
        "set.eq.color",
        Music,
        "Bar color",
        visualizer.color,
        Control::Color {
            accent: true,
            field: |s| &mut s.visualizer.color
        }
    )
    .sub(Text::new("Also used when artwork is missing")),
    choice!(
        "set.eq.fps",
        Music,
        "Frame rate on AC",
        visualizer.fps,
        [15, 30, 60],
        ["15", "30", "60"]
    ),
    choice!(
        "set.eq.battery_fps",
        Music,
        "Frame rate on battery",
        visualizer.battery_fps,
        [15, 30, 60],
        ["15", "30", "60"]
    ),
    percent_slider!("set.eq.speed", Music, "Animation speed", visualizer.speed, (0.5, 2.0, 0.1)),
    slider!("set.eq.bars", Music, "Number of bars", visualizer.bars, (3., 12., 1.)).sub_with(|s| format!("{}", s.visualizer.bars)),
    slider!("set.eq.thickness", Music, "Bar thickness", visualizer.thickness, (1., 4., 0.2))
        .sub_with(|s| format!("{}", s.visualizer.thickness)),
    slider!("set.eq.gap", Music, "Spacing", visualizer.gap, (0.5, 3., 0.25)).sub_with(|s| format!("{}", s.visualizer.gap)),
    slider!("set.eq.height", Music, "Bar height", visualizer.height, (6., 18., 1.)).sub_with(|s| format!("{}", s.visualizer.height)),
    switch!("set.music.scroll", Music, "Scroll long titles", scroll_titles)
        .sub(Text::new("Once, when the song changes or the notch opens"))
        .words(Text::new("song artist marquee text move")),
    // Ir a lo que suena (D526, D527): la pestaña es una parte de lo primero
    // (D532), también para el botón de un vídeo, que sale siempre.
    switch!("set.music.open", Music, "Click the song to go to its app", song_opens_app)
        .sub(Text::new("Brings its window to the front, with a video too")),
    switch!("set.music.tab", Music, "Go to the browser tab", song_opens_tab)
        .sub(Text::new("When what's playing is in a tab you're not looking at"))
        .needs_with(
            |s| s.song_opens_app,
            |s| {
                let name = entry("set.music.open").map(|e| e.title.text(s)).unwrap_or_default();
                crate::tf!("Turn on: {name}", name)
            },
        )
        .part(),
    special!("set.music.players", Music, "Players", "players").words(Text::new("app browser ignore block favorite preferred source")),
    // El notch cerrado a medida (D175): tres ranuras, el ancho y lo que las
    // sustituye mientras pasa algo.
    // El formato es de la pieza y no del sitio: en "Todos los ajustes" sale una
    // sola fila, con los de todas.
    row!("set.closed.formats", ClosedNotch, "Format", closed.formats, Control::Special).words(PIECE_WORDS),
    piece!("set.closed.left", SLOT_LABELS[0], closed.left, false).words(PIECE_WORDS),
    piece_format!("set.closed.left.format", closed.left),
    piece!("set.closed.center", SLOT_LABELS[1], closed.center, false).words(PIECE_WORDS),
    piece_format!("set.closed.center.format", closed.center),
    piece!("set.closed.right", SLOT_LABELS[2], closed.right, false).words(PIECE_WORDS),
    piece_format!("set.closed.right.format", closed.right),
    choice!(
        "set.closed.width",
        ClosedNotch,
        "Width",
        closed.width,
        Width::ALL,
        by(|w| WIDTH_LABELS[w as usize].get())
    )
    .words(Text::new("size narrow wide")),
    piece!(
        "set.closed.pomodoro",
        Text::new("With the Pomodoro running"),
        closed.while_pomodoro.piece,
        true
    ),
    piece_format!("set.closed.pomodoro.format", closed.while_pomodoro.piece),
    slot!("set.closed.pomodoro.slot", while_pomodoro),
    // Sin nadie que mire lo que suena, o sin su sitio, no saldría (D461).
    switch!("set.closed.cover", ClosedNotch, "Song cover with music", closed.cover)
        .sub(Text::new("In the battery's place"))
        .needs_with(
            |s| watches_media(s) && s.closed.cover_fits(),
            |s| if watches_media(s) { COVER_PLACE.get() } else { NO_MEDIA.get() }.to_string(),
        ),
    // En pausa se queda un rato, distinto según de dónde tome la corriente
    // (D612).
    choice!(
        "set.closed.cover.pause",
        ClosedNotch,
        "Bring back the battery when paused",
        closed.cover_pause,
        CoverPause::ALL,
        by(cover_pause_label),
        or(4)
    )
    .sub(Text::new("With the charger plugged in"))
    .needs_with(shows_cover, cover_first)
    .part(),
    choice!(
        "set.closed.cover.pause_battery",
        ClosedNotch,
        "When paused, on battery power",
        closed.cover_pause_battery,
        CoverPause::ALL,
        by(cover_pause_label),
        or(2)
    )
    .needs_with(shows_cover, cover_first)
    .part(),
    piece!("set.closed.music", Text::new("With music"), closed.while_music.piece, true),
    piece_format!("set.closed.music.format", closed.while_music.piece),
    slot!("set.closed.music.slot", while_music),
    // Sin la página ni una pieza de música nadie mira lo que suena: la regla
    // del vídeo no podría saltar, y su fila se atenúa (D161, D165).
    piece!("set.closed.video", Text::new("With a video"), closed.while_video.piece, true).needs(watches_media, NO_MEDIA),
    piece_format!("set.closed.video.format", closed.while_video.piece).needs(watches_media, NO_MEDIA),
    slot!("set.closed.video.slot", while_video),
    // Lo cambia el botón de la página; aquí solo para "Todos los ajustes".
    switch!("set.lyrics_mode", Music, "Open in Lyrics mode", lyrics_mode).layer(Layer::AllSettings),
    // Pomodoro. El preajuste rellena todo; tocar cualquier valor lo deja en
    // "Personalizado" (D126).
    // Los propios van tras los de serie (D181).
    custom!("set.pomo.preset", Pomodoro, "Preset", CustomRow::PomoPreset).sub(Text::new("Sets everything at once")),
    custom!("set.pomo.save", Pomodoro, "Save as my preset", CustomRow::SavePreset)
        .sub(Text::new("Durations, names and what starts on its own")),
    custom!("set.pomo.delete", Pomodoro, "Delete this preset", CustomRow::DeletePreset).sub(Text::new("Only the ones you saved")),
    // Se guardan con "Guardar" y no vuelven con "Restablecer esta sección".
    internal!("set.pomo.mine", Pomodoro, "My presets", pomodoro_presets).layer(Layer::AllSettings),
    // El ciclo fase a fase y las vueltas (D189).
    stepper!(
        "set.pomo.rounds",
        Pomodoro,
        "Repeat the cycle",
        pomodoro.rounds,
        (0, ROUNDS_MAX, 1),
        |n: u32| match n {
            0 => crate::t!("Without end").to_string(),
            n => crate::tn!("{n} time", "{n} times", n),
        }
    ),
    Entry::new(
        "set.pomo.by_phase",
        &["pomodoro.by_phase", "pomodoro.phases"],
        Section::Pomodoro,
        Text::new("Phase by phase"),
        Control::Switch {
            get: |s| s.pomodoro.by_phase,
            set: |s, on| set_by_phase(&mut s.pomodoro, on),
        },
    )
    .sub(Text::new("Your own list of phases, each with its name, time, color and sound"))
    .words(Text::new("cycle timer countdown stopwatch steps order")),
    // Sin claves: son de la fila de arriba.
    special!("set.pomo.phases", Pomodoro, "Phase"),
    // Los nombres de las fases; vacíos, los de siempre.
    text!(
        "set.pomo.name.focus",
        Pomodoro,
        "Focus name",
        pomodoro.focus_name,
        |s| s.limits.get(Limit::PhaseName),
        || Phase::Focus.label()
    )
    .needs(usual_cycle, IN_THE_LIST),
    text!(
        "set.pomo.name.short",
        Pomodoro,
        "Break name",
        pomodoro.short_name,
        |s| s.limits.get(Limit::PhaseName),
        || Phase::ShortBreak.label()
    )
    .needs(usual_cycle, IN_THE_LIST),
    text!(
        "set.pomo.name.long",
        Pomodoro,
        "Long break name",
        pomodoro.long_name,
        |s| s.limits.get(Limit::PhaseName),
        || Phase::LongBreak.label()
    )
    .needs(usual_cycle, IN_THE_LIST),
    stepper!("set.pomo.focus", Pomodoro, "Focus", pomodoro.focus_min, (1, 120, 5), minutes)
        .titled(|s| phase_name(&s.pomodoro, Phase::Focus).to_string())
        .needs(usual_cycle, IN_THE_LIST),
    stepper!("set.pomo.short", Pomodoro, "Break", pomodoro.short_min, (1, 60, 1), minutes)
        .titled(|s| phase_name(&s.pomodoro, Phase::ShortBreak).to_string())
        .needs(usual_cycle, IN_THE_LIST),
    stepper!("set.pomo.long", Pomodoro, "Long break", pomodoro.long_min, (1, 60, 5), minutes)
        .titled(|s| phase_name(&s.pomodoro, Phase::LongBreak).to_string())
        .needs(usual_cycle, IN_THE_LIST),
    stepper!(
        "set.pomo.every",
        Pomodoro,
        "Long break",
        pomodoro.long_every,
        (0, 8, 1),
        |n: u32| match n {
            0 => crate::t!("Never").to_string(),
            1 => crate::t!("Every time").to_string(),
            n => crate::tf!("Every {n}", n),
        }
    )
    .needs(usual_cycle, IN_THE_LIST),
    switch!("set.pomo.auto", Pomodoro, "Breaks start on their own", pomodoro.auto_breaks).needs(usual_cycle, IN_THE_LIST),
    switch!("set.pomo.autofocus", Pomodoro, "Focus starts on its own", pomodoro.auto_focus).needs(usual_cycle, IN_THE_LIST),
    switch!("set.pomo.launch", Pomodoro, "Start when Notchi opens", pomodoro.start_on_launch)
        .sub(Text::new("Notchi starts with Windows, so focus begins as soon as you sit down")),
    switch!(
        "set.pomo.open",
        Pomodoro,
        "Open the notch when each phase ends",
        pomodoro.open_on_end
    )
    .sub_with(|s| {
        if usual_cycle(s) {
            crate::t!("And when a countdown ends")
        } else {
            crate::t!("Only for the countdown: each phase of your list has its own")
        }
        .to_string()
    }),
    // Agua
    stepper!("set.water.goal", Water, "Daily goal", water.goal_ml, (250, 5000, 250), ml),
    stepper!("set.water.sip", Water, "Sip size", water.sip_ml, (50, 1000, 50), ml),
    // Más tamaños, más botones en la página (D181); 0 = sin botón.
    Entry::new(
        "set.water.sip2",
        &["water.sip2_ml"],
        Section::Water,
        Text::new("Second size"),
        Control::Stepper {
            range: |_| (0, 1000, 50),
            get: |s| s.water.sip2_ml,
            set: |s, v| s.water.sip2_ml = extra_sip(v),
            label: |s| sip_or_off(s.water.sip2_ml),
        },
    )
    .sub(Text::new("With more than one size, the page shows a button for each")),
    Entry::new(
        "set.water.sip3",
        &["water.sip3_ml"],
        Section::Water,
        Text::new("Third size"),
        Control::Stepper {
            range: |_| (0, 1000, 50),
            get: |s| s.water.sip3_ml,
            set: |s, v| s.water.sip3_ml = extra_sip(v),
            label: |s| sip_or_off(s.water.sip3_ml),
        },
    ),
    switch!("set.water.reminders", Water, "Reminders", water.reminders),
    // Cada hora se para antes de la otra: nunca se cruzan (D108).
    Entry::new(
        "set.water.from",
        &["water.from_hour"],
        Section::Water,
        Text::new("From"),
        Control::Stepper {
            range: |s| {
                let (r, _) = water_hour_ranges(s.water.from_hour, s.water.to_hour);
                (r.0, r.1, 1)
            },
            get: |s| s.water.from_hour as u32,
            set: |s, v| s.water.from_hour = v as u8,
            label: |s| hour_label(s.water.from_hour as u32),
        },
    )
    .needs(|s| s.water.reminders, CHOOSE_WITH_REMINDERS),
    Entry::new(
        "set.water.to",
        &["water.to_hour"],
        Section::Water,
        Text::new("Until"),
        Control::Stepper {
            range: |s| {
                let (_, r) = water_hour_ranges(s.water.from_hour, s.water.to_hour);
                (r.0, r.1, 1)
            },
            get: |s| s.water.to_hour as u32,
            set: |s, v| s.water.to_hour = v as u8,
            label: |s| hour_label(s.water.to_hour as u32),
        },
    )
    .needs(|s| s.water.reminders, CHOOSE_WITH_REMINDERS),
    stepper!("set.water.every", Water, "Every", water.every_min, (15, 240, 15), minutes)
        .needs(|s| s.water.reminders, CHOOSE_WITH_REMINDERS),
    custom!("set.water.days", Water, "Only on these days", CustomRow::WaterDays, "water.days")
        .needs(|s| s.water.reminders, CHOOSE_WITH_REMINDERS),
    text!(
        "set.water.text",
        Water,
        "Reminder text",
        water.text,
        |_| crate::counter::TEXT_MAX,
        || crate::t!("Time to drink some water")
    )
    .needs(|s| s.water.reminders, CHOOSE_WITH_REMINDERS),
    // Los contadores del usuario (D194): no vuelven con "Restablecer esta
    // sección".
    special!("set.counters.list", Water, "Your counters").words(Text::new("count coffee breaks pills steps habit goal tracker")),
    internal!("set.counters", Water, "Your counters", counters).layer(Layer::AllSettings),
    // Tareas
    switch!("set.todo.alerts", Todo, "\"It's time\" alerts", todo.alerts).sub(Text::new("An alert when a task's time comes")),
    stepper!("set.todo.snooze", Todo, "Snooze", todo.snooze_min, (1, 60, 5), minutes).needs(|s| s.todo.alerts, TURN_ON_TASK_ALERTS),
    choice!(
        "set.todo.show",
        Todo,
        "What the page shows",
        todo.show,
        TodoShow::NAMED,
        [crate::t!("Today"), crate::t!("Today and overdue"), crate::t!("Next 7 days")]
    ),
    choice!(
        "set.todo.order",
        Todo,
        "Task order",
        todo.order,
        TaskOrder::NAMED,
        by(TaskOrder::label)
    )
    .sub(Text::new("On the page and in the planner"))
    .words(Text::new("sort priority tag")),
    custom!(
        "set.todo.list",
        Todo,
        "List for new tasks",
        CustomRow::DefaultList,
        "todo.default_list"
    ),
    choice!(
        "set.todo.lead",
        Todo,
        "Alert ahead",
        todo.lead,
        TodoLead::NAMED,
        [
            crate::t!("At the time"),
            crate::t!("5 min before"),
            crate::t!("10 min before"),
            crate::t!("15 min before"),
            crate::t!("30 min before"),
            crate::t!("Custom"),
        ]
    )
    .needs(|s| s.todo.alerts, TURN_ON_TASK_ALERTS),
    stepper!(
        "set.todo.lead_min",
        Todo,
        "Minutes ahead",
        todo.lead_min,
        (1, LEAD_MAX_MIN, 5),
        minutes
    )
    .needs(|s| s.todo.alerts && s.todo.lead == TodoLead::Custom, CHOOSE_CUSTOM),
    // Estante y Portapapeles (7.11, 7.12, D181).
    choice!(
        "set.shelf.click",
        Shelf,
        "Clicking a card",
        shelf_click,
        ShelfClick::NAMED,
        [crate::t!("Opens it"), crate::t!("Shows it in its folder")]
    )
    .words(Text::new("open folder explorer reveal")),
    custom!("set.shelf.clear", Shelf, "Remove everything from the Shelf", CustomRow::ClearShelf)
        .sub(Text::new("The files stay where they are")),
    custom!("set.clip.clear", Clipboard, "Clear the history", CustomRow::ClearClipboard).sub(Text::new("Pinned items stay")),
    // Los límites (6.13, D187): los tres más usados, en su sección; el resto,
    // en Todos los ajustes.
    limit!("set.shelf.max", Shelf, "Maximum items", shelf, Shelf).sub(Text::new("More files to check each time")),
    limit!("set.clip.max", Clipboard, "History size", clips, Clips).sub(Text::new("Takes memory: up to 8 MB of text in all")),
    limit!("set.clip.pins", Clipboard, "Maximum pinned items", pinned, Pinned).sub(Text::new("Takes memory: up to 4 MB of text")),
    limit!("set.clip.chars", Clipboard, "Characters per copied text", clip_chars, ClipChars)
        .sub(Text::new("Takes memory"))
        .layer(Layer::AllSettings),
    limit!("set.todo.lists", Todo, "Maximum lists", lists, Lists)
        .sub(Text::new("A longer list menu"))
        .layer(Layer::AllSettings),
    limit!("set.todo.max", Todo, "Maximum open tasks", tasks, Tasks)
        .sub(Text::new("Slower to save"))
        .layer(Layer::AllSettings),
    limit!("set.todo.title", Todo, "Characters in a task's title", title, Title)
        .sub(Text::new("Cut where it doesn't fit"))
        .layer(Layer::AllSettings),
    limit!("set.todo.note", Todo, "Characters in a task's note", note, Note)
        .sub(Text::new("Slower to save"))
        .layer(Layer::AllSettings),
    limit!("set.pomo.name.max", Pomodoro, "Characters in a phase's name", phase_name, PhaseName)
        .sub(Text::new("Cut where it doesn't fit"))
        .layer(Layer::AllSettings),
    // "Mostrar la página en el notch" de cada sección de página: el mismo
    // valor que su interruptor de Páginas (única excepción a "un ajuste, un
    // sitio"; la de Dispositivos va con las suyas).
    show_page!("set.music.page", Music, music),
    show_page!("set.pomo.page", Pomodoro, pomodoro),
    show_page!("set.water.page", Water, water),
    show_page!("set.todo.page", Todo, todo),
    show_page!("set.shelf.page", Shelf, shelf),
    show_page!("set.clip.page", Clipboard, clipboard),
    show_page!("set.desk.page", Desktops, desktops),
    // Escritorios (D360). "Sale en" no se pinta con una sola pantalla.
    switch!("set.desk.titles", Desktops, "Window titles", desktops.titles).sub(Text::new("Turned off, only the icons show")),
    choice!(
        "set.desk.on",
        Desktops,
        "Show on",
        desktops.show,
        DESKTOPS_ON,
        [
            crate::t!("Wherever there's a notch"),
            crate::t!("The main one"),
            crate::t!("The ones I choose"),
        ]
    ),
    special!("set.desk.chosen", Desktops, "The ones I choose", "desktops.chosen"),
    show_page!("set.res.page", Resources, resources),
    Entry::new(
        "set.res.view",
        &["resources.view"],
        Section::Resources,
        Text::new("How the page looks"),
        Control::Choice {
            labels: || View::ALL.iter().map(|v| v.label()).collect(),
            get: |s| s.resources.view() as usize,
            set: |s, i| s.resources.view = View::ALL[i].name().to_string(),
        },
    ),
    special!("set.res.show", Resources, "What the page shows", "resources.show")
        .words(Text::new("cpu ram gpu usage performance monitor speed")),
    // Solo si hay más de uno, o para quitar uno que ya no está (`offered`).
    custom!(
        "set.res.gpu",
        Resources,
        "Graphics card",
        CustomRow::Part(PartKind::Gpu),
        "resources.gpu"
    ),
    custom!("set.res.disk", Resources, "Disk", CustomRow::Part(PartKind::Disk), "resources.disk"),
    custom!(
        "set.res.net",
        Resources,
        "Network adapter",
        CustomRow::Part(PartKind::Net),
        "resources.net"
    ),
    choice!(
        "set.res.every",
        Resources,
        "How often it measures",
        resources.every_s,
        EVERY_S,
        by(|n| kept(whole_seconds(n)))
    ),
    // Solo con una vista que tenga gráfica (`offered`).
    switch!("set.res.keep", Resources, "Keep measuring while closed", resources.keep_measuring).sub_with(|s| {
        crate::tf!(
            "Fills the chart: one reading every {n}, all the time",
            n = whole_seconds(s.resources.closed_every_s)
        )
    }),
    choice!(
        "set.res.bits",
        Resources,
        "Network speed",
        resources.net_bits,
        [false, true],
        || ResourcePrefs::default().net_labels().map(kept).to_vec()
    ),
    switch!("set.res.warn", Resources, "Warn when it's very high", resources.warn)
        .sub(Text::new("The figure turns orange, with a triangle")),
    stepper!(
        "set.res.warn.load",
        Resources,
        "Processor",
        resources.warn_load,
        WARN_STEPS,
        percent
    )
    .needs(|s| s.resources.warn, TURN_ON_WARNING)
    .titled(|_| {
        // El mismo para los tres: uno por recurso serían demasiadas filas.
        [Resource::Cpu, Resource::Gpu, Resource::Disk].map(Resource::label).join(", ")
    }),
    stepper!(
        "set.res.warn.memory",
        Resources,
        "Memory",
        resources.warn_memory,
        WARN_STEPS,
        percent
    )
    .needs(|s| s.resources.warn, TURN_ON_WARNING),
    stepper!(
        "set.res.warn.space",
        Resources,
        "Disk space",
        resources.warn_space,
        WARN_STEPS,
        percent
    )
    .needs(|s| s.resources.warn, TURN_ON_WARNING),
    choice!(
        "set.res.closed_every",
        Resources,
        "How often it measures when closed",
        resources.closed_every_s,
        CLOSED_EVERY_S,
        by(|n| kept(whole_seconds(n)))
    ),
    // Filas de enlace: llevan a la fila de su sitio.
    link!("set.link.res_size", Resources, "File sizes", "set.fmt.size"),
    Entry::link("set.link.res_left", Section::Resources, SLOT_LABELS[0], "set.closed.left"),
    Entry::link("set.link.res_center", Section::Resources, SLOT_LABELS[1], "set.closed.center"),
    Entry::link("set.link.res_right", Section::Resources, SLOT_LABELS[2], "set.closed.right"),
    link!("set.link.res_saver", Resources, "Battery saver", "set.saver.resources"),
    link!("set.link.capture", Appearance, "Hide in screenshots", "set.capture"),
    link!("set.link.cover", Music, "Song cover with music", "set.closed.cover"),
    link!(
        "set.link.video_thumb",
        Music,
        "Video thumbnail on the closed notch",
        "set.closed.video"
    ),
    link!("set.link.workdays", Todo, "Workdays", "set.workdays"),
    link!("set.link.pomo_sound", Pomodoro, "Sound", "set.al.s.pomodoro"),
    link!("set.link.pomo_color", Pomodoro, "Focus color", "set.skin.focus"),
    link!(
        "set.link.pomo_closed",
        Pomodoro,
        "Countdown on the closed notch",
        "set.closed.pomodoro"
    ),
    link!("set.link.pomo_dnd", Pomodoro, "Do not disturb while focusing", "set.al.focus"),
    link!("set.link.lyrics", Privacy, "Lyrics from the internet (LRCLIB)", "set.lyrics"),
    link!("set.link.clip_keep", Privacy, "Clipboard history", "set.clip.keep"),
    link!("set.link.privacy_capture", Privacy, "Hide in screenshots", "set.capture"),
    // Acerca de: filas sin ajuste.
    custom!("set.about.version", About, "Version", CustomRow::Version),
    // Las novedades (D200).
    custom!("set.about.news", About, "What's new", CustomRow::News).words(Text::new("news changes updates version changelog release")),
    switch!("set.news_on_update", About, "Show what's new after updating", news_on_update)
        .sub(Text::new("A window, once per version. It never takes the keyboard")),
    custom!("set.about.data", Privacy, "Data folder", CustomRow::DataFolder),
    custom!("set.about.log", Privacy, "Logs folder", CustomRow::LogsFolder),
    custom!("set.about.licenses", About, "Licenses", CustomRow::Licenses),
    // Privacidad y datos: la copia y "Restablecer toda la configuración"
    // (7.17). No son ajustes: los hace la app.
    custom!("set.export", Privacy, "Export settings", CustomRow::Export)
        .sub(Text::new("A file with all your settings"))
        .words(Text::new("backup copy save file")),
    custom!("set.import", Privacy, "Import settings", CustomRow::Import)
        .sub(Text::new("Applies the settings from an exported file"))
        .words(Text::new("backup copy load open file")),
    custom!("set.reset_all", Privacy, "Reset all settings", CustomRow::ResetAll)
        .sub(Text::new("Doesn't touch your tasks, water, Shelf or clipboard"))
        .words(Text::new("defaults factory")),
    // Avanzado > Consumo (6.7, D181): la lista la pinta la app; el ahorro,
    // cuatro interruptores.
    special!("set.running", Advanced, "What's running").words(Text::new("services usage consumption battery cpu")),
    switch!("set.saver.glass", Advanced, "Turn off the glass", battery_saver.glass),
    switch!("set.saver.equalizer", Advanced, "Turn off the equalizer", battery_saver.equalizer),
    switch!("set.saver.mascot", Advanced, "Turn off the mascot", battery_saver.mascot),
    switch!(
        "set.saver.devices",
        Advanced,
        "Stop reading device batteries",
        battery_saver.devices
    ),
    switch!(
        "set.saver.resources",
        Advanced,
        "Hide system resources on the closed notch",
        battery_saver.resources
    ),
    // Avanzado > Todos los ajustes (6.8): la lista la pinta la app.
    special!("set.all", Advanced, "All settings").words(Text::new("advanced list settings.json")),
];

/// Cada campo de los dos cristales (D133), para "Todos los ajustes": su fila
/// del Esmerilado y la del Líquido. En Apariencia los pinta su bloque especial.
const GLASS_ROWS: &[[Entry; 2]] = &[
    glass!(
        "mode",
        mode,
        Text::new("Frosted · Mode"),
        Text::new("Liquid · Mode"),
        choice(MODES, [crate::t!("Automatic"), crate::t!("Dark"), crate::t!("Light")])
    ),
    glass!("blur", blur, Text::new("Frosted · Blur"), Text::new("Liquid · Blur"), slider(BLUR)),
    glass!(
        "see_through",
        see_through,
        Text::new("Frosted · Transparency"),
        Text::new("Liquid · Transparency"),
        slider(SEE_THROUGH)
    ),
    glass!(
        "lens",
        lens,
        Text::new("Frosted · Edge lens"),
        Text::new("Liquid · Edge lens"),
        slider(LENS)
    ),
    glass!(
        "rim",
        rim,
        Text::new("Frosted · Edge highlight"),
        Text::new("Liquid · Edge highlight"),
        slider(RIM)
    ),
    glass!(
        "dispersion",
        dispersion,
        Text::new("Frosted · Edge rainbow"),
        Text::new("Liquid · Edge rainbow"),
        slider(DISPERSION)
    ),
    glass!(
        "saturation",
        saturation,
        Text::new("Frosted · Color"),
        Text::new("Liquid · Color"),
        slider(SATURATION)
    ),
    glass!(
        "shadow",
        shadow,
        Text::new("Frosted · Shadow"),
        Text::new("Liquid · Shadow"),
        slider(SHADOW)
    ),
    glass!(
        "fluency",
        fluency,
        Text::new("Frosted · Smoothness"),
        Text::new("Liquid · Smoothness"),
        choice(
            FLUENCIES,
            [crate::t!("Saver"), crate::t!("Normal"), crate::t!("High"), crate::t!("Maximum")]
        )
    ),
    glass!(
        "quality",
        blur_quality,
        Text::new("Frosted · Blur quality"),
        Text::new("Liquid · Blur quality"),
        choice(
            QUALITIES,
            [crate::t!("Fast", ctx = "blur quality"), crate::t!("Balanced"), crate::t!("Best")]
        )
    ),
    glass!(
        "freeze",
        freeze_in_rest,
        Text::new("Frosted · Freeze when idle"),
        Text::new("Liquid · Freeze when idle"),
        switch()
    ),
];

/// "Volumen, Brillo": las dos filas que comparten formato.
fn joined(names: &[&str]) -> String {
    names.join(", ")
}

/// Cómo se escribe cada cosa (D540): una fila por cosa, en la
/// sección de lo que cambia.
const SHOWN_ROWS: &[Entry] = &[
    shown!("set.as.hud_level", Notices, "Volume", hud_level, HudLevel).titled(|_| joined(&[crate::t!("Volume"), crate::t!("Brightness")])),
    shown!("set.as.hud_mute", Notices, "Mute", hud_mute, HudMute, if |s| s.huds.volume, "Volume"),
    shown!("set.as.hud_caps", Notices, "Caps Lock", hud_caps, HudCaps, if |s| s.huds.caps_lock),
    shown!("set.as.hud_language", Notices, "Keyboard language", hud_language, HudLanguage, if |s| s.huds.language),
    shown!("set.as.charger", Notices, "Charger", charger_notice, ChargerNotice, if |s| s.notices.charger),
    shown!("set.as.headphones", Notices, "Headphones", headphones_notice, HeadphonesNotice, if |s| s.notices.headphones),
    shown!("set.as.network", Notices, "Internet", network_notice, NetworkNotice, if |s| s.notices.network),
    shown!("set.as.pc_battery", Notices, "Computer battery", pc_battery_notice, PcBatteryNotice, if |s| s.alerts.pc_battery),
    shown!("set.as.song", Notices, "New song", song_notice, SongNotice, if |s| s.alerts.song),
    shown!("set.as.counter", Notices, "Water and counters", counter_notice, CounterNotice),
    shown!("set.as.task", Notices, "\"It's time\"", task_notice, TaskNotice),
    shown!("set.as.device", Notices, "Device low battery", device_notice, DeviceNotice),
    shown!("set.as.song_line", Music, "Song", song_line, SongLine),
    shown!("set.as.video_line", Music, "Video", video_line, VideoLine),
    shown!("set.as.song_time", Music, "Duration", song_time, SongTime),
    shown!("set.as.task_due", Todo, "Date", task_due, TaskDue),
    shown!("set.as.last_seen", Devices, "Time", last_seen, LastSeen),
    shown!("set.as.clip_age", Clipboard, "Time", clip_age, ClipAge),
    shown!("set.as.header_date", Pages, "Date", header_date, HeaderDate),
    shown!("set.as.header_battery", Pages, "Computer battery", header_battery, HeaderBattery),
    shown!("set.as.header_devices", Pages, "Devices", header_devices, HeaderDevices).needs_with(
        |s| s.devices.enabled && s.devices.in_bar,
        |_| crate::tf!("Turn on: {name}", name = crate::t!("Show in the bar")),
    ),
    shown!("set.as.skip", Music, "Jump in a video", skip, Skip),
    shown!("set.as.page_volume", Music, "Volume", page_volume, PageVolume),
    shown!("set.as.pomodoro_label", Pomodoro, "Phase", pomodoro_label, PomodoroLabel),
    shown!("set.as.pomodoro_count", Pomodoro, "Time left", pomodoro_count, PomodoroCount),
    shown!("set.as.timer_count", Pomodoro, "Countdown", timer_count, TimerCount)
        .titled(|_| joined(&[crate::t!("Countdown"), crate::t!("Stopwatch")])),
    shown!("set.as.water_amount", Water, "Amount", water_amount, WaterAmount).needs_with(
        // En onzas y en tazas no hay más que una forma.
        |_| crate::locale::current().measure == crate::locale::Measure::Metric,
        |_| format!("{}: {}", crate::t!("Units"), crate::t!("Metric (ml, L)")),
    ),
    shown!("set.as.goal_line", Water, "Daily goal", goal_line, GoalLine),
    shown!("set.as.shelf_count", Shelf, "How many there are", shelf_count, ShelfCount),
    shown!("set.as.shelf_name", Shelf, "Name", shelf_name, ShelfName),
    shown!("set.as.shelf_line", Shelf, "Below each file", shelf_line, ShelfLine),
    shown!("set.as.todo_count", Todo, "Tasks left today", todo_count, TodoCount),
    shown!("set.as.task_priority", Todo, "Priority", task_priority, TaskPriority),
    shown!("set.as.task_tags", Todo, "Tags", task_tags, TaskTags),
    shown!("set.as.day_title", Todo, "Day", day_title, DayTitle),
    shown!("set.as.month_title", Todo, "Month", month_title, MonthTitle),
    shown!("set.as.editor_date", Todo, "Day of a new task", editor_date, EditorDate),
    shown!("set.as.task_lead", Todo, "Alert ahead", task_lead, TaskLead),
    shown!("set.as.device_battery", Devices, "Battery", device_battery, DeviceBattery),
    shown!("set.as.clip_count", Clipboard, "How many there are", clip_count, ClipCount),
    shown!("set.as.desktop_count", Desktops, "How many there are", desktop_count, DesktopCount),
    shown!("set.as.desktop_name", Desktops, "Name", desktop_name, DesktopName),
    shown!("set.as.resource_name", Resources, "Name", resource_name, ResourceName),
    shown!("set.as.memory_row", Resources, "Memory", memory_row, MemoryRow),
    shown!("set.as.space_row", Resources, "Disk space", space_row, SpaceRow),
    shown!("set.as.network_row", Resources, "Network", network_row, NetworkRow),
    shown!("set.as.resource_detail", Resources, "Details", resource_detail, ResourceDetail),
];
const SHOWN_HEADER: Block = Block::Header(Text::new("What it shows"));

/// Las de `ROWS`, las de `SHOWN_ROWS` y, detrás, las del Esmerilado y las del
/// Líquido.
const fn all_rows() -> [Entry; ROWS.len() + SHOWN_ROWS.len() + 2 * GLASS_ROWS.len()] {
    const OWN: usize = ROWS.len() + SHOWN_ROWS.len();
    let mut all = [ROWS[0]; OWN + 2 * GLASS_ROWS.len()];
    let mut i = 1;
    while i < all.len() {
        all[i] = if i < ROWS.len() {
            ROWS[i]
        } else if i < OWN {
            SHOWN_ROWS[i - ROWS.len()]
        } else {
            let g = i - OWN;
            GLASS_ROWS[g % GLASS_ROWS.len()][g / GLASS_ROWS.len()]
                .words(Text::new("glass"))
                .layer(Layer::AllSettings)
        };
        i += 1;
    }
    all
}

static ENTRIES: &[Entry] = &all_rows();

static GENERAL: &[Block] = &[Block::Card(&["set.autostart"]), Block::Card(&["set.welcome"])];

static LANGUAGE: &[Block] = &[
    Block::Special(Special::FormatSample, &[]),
    Block::Card(&["set.language"]),
    Block::Header(Text::new("Region")),
    Block::Card(&["set.fmt.region", "set.fmt.presets"]),
    Block::Header(Text::new("Time")),
    Block::Card(&[
        "set.time_format",
        "set.fmt.time",
        "set.fmt.zero",
        "set.fmt.am_pm",
        "set.link.seconds",
    ]),
    Block::Header(Text::new("Date")),
    Block::Card(&[
        "set.date_format",
        "set.fmt.date",
        "set.fmt.order",
        "set.fmt.separator",
        "set.fmt.month",
        "set.fmt.year",
    ]),
    Block::Header(Text::new("Calendar")),
    Block::Card(&["set.fmt.calendar", "set.fmt.second"]),
    Block::Header(Text::new("Week")),
    Block::Card(&["set.first_day", "set.workdays", "set.workdays.days", "set.fmt.week"]),
    Block::Header(Text::new("Numbers")),
    Block::Card(&[
        "set.fmt.decimal",
        "set.fmt.thousands",
        "set.fmt.grouping",
        "set.fmt.digits",
        "set.fmt.percent",
    ]),
    Block::Header(Text::new("Measures")),
    Block::Card(&["set.units", "set.fmt.size", "set.fmt.duration"]),
];

static NOTCH: &[Block] = &[
    Block::Header(Text::new("Open and close")),
    Block::Card(&["set.hover", "set.hover.ms", "set.close", "set.close.ms"]),
    Block::Card(&["set.open_page"]),
    Block::Header(Text::new("Gestures")),
    Block::Card(&["set.right_click", "set.middle_click", "set.double_click", "set.wheel"]),
    // Cuándo desaparece el notch: lo decide el usuario, con cualquier
    // estilo (D118).
    Block::Header(Text::new("Hide the notch")),
    Block::Card(&["set.fullscreen", "set.capture"]),
    Block::Special(Special::GlassNote, &[]),
];

static CLOSED_NOTCH: &[Block] = &[
    Block::Special(Special::ClosedPreview, &["set.closed.formats"]),
    // Lo de cuando no pasa nada; lo que cambia solo va debajo (D611).
    Block::Header(Text::new("Normally")),
    Block::Card(&[
        "set.closed.left",
        "set.closed.left.format",
        "set.closed.center",
        "set.closed.center.format",
        "set.closed.right",
        "set.closed.right.format",
        "set.closed.width",
    ]),
    Block::Header(Text::new("Default behavior")),
    Block::Note(
        Text::new("By default, while a song plays its cover takes the battery's place. When paused it stays for a while, which you choose below. With a video, its thumbnail shows on the left, also when paused. Then the usual piece comes back. If two want the same place, what you chose for the video or the music wins, then the Pomodoro's, and the cover comes last. You can change it all below."),
        None,
    ),
    Block::Card(&["set.closed.pomodoro", "set.closed.pomodoro.format", "set.closed.pomodoro.slot"]),
    Block::Note(Text::new("Also with the countdown and the stopwatch."), None),
    Block::Card(&[
        "set.closed.cover",
        "set.closed.cover.pause",
        "set.closed.cover.pause_battery",
        "set.closed.music",
        "set.closed.music.format",
        "set.closed.music.slot",
    ]),
    // Una nota y no la explicación de la fila: esa taparía "Oculto sin
    // cargador" (`piece_note`).
    Block::Note(
        Text::new("“With music” is separate from the cover: it adds another piece."),
        Some(|s| s.closed.cover),
    ),
    Block::Card(&["set.closed.video", "set.closed.video.format", "set.closed.video.slot"]),
    Block::Note(
        Text::new("Plugging in the charger doesn't change any piece: a notice shows, and a bolt on the battery. By default, system resources are hidden on battery power; change it in Advanced."),
        None,
    ),
    Block::Header(Text::new("Shape")),
    Block::Card(&["set.minimal", "set.lift"]),
    Block::Header(Text::new("Mascot")),
    Block::Card(&["set.mascot", "set.mascot.after", "set.mascot.character"]),
    Block::Note(
        Text::new("It doesn't appear while music is playing, in full screen or in minimal mode."),
        None,
    ),
];

static DISPLAY: &[Block] = &[
    Block::Special(Special::Monitors, &["set.monitor"]),
    Block::Note(
        Text::new("Click a display to put the notch on it."),
        Some(|s| !s.displays.several()),
    ),
    Block::Note(
        Text::new("Click a display to add or remove its notch. At least one always stays."),
        Some(|s| s.displays.several()),
    ),
    Block::Card(&["set.monitor.main"]),
    Block::Special(Special::SeveralDisplays, &["set.monitor.several", "set.monitor.alerts"]),
    Block::Card(&["set.scale"]),
];

static APPEARANCE: &[Block] = &[
    Block::Header(Text::new("Style")),
    Block::Special(
        Special::Styles,
        &[
            "set.style",
            "set.style.rusty",
            "set.rusty.material",
            "set.rusty.accent",
            "set.rusty.font",
            "set.rusty.text_size",
        ],
    ),
    Block::Special(Special::Capture, &["set.link.capture"]),
    Block::Header(Text::new("Edit the skin")),
    Block::Card(&[
        "set.skin.name",
        "set.skin.ground",
        "set.skin.ground_alpha",
        "set.skin.ink",
        "set.skin.dim",
        "set.skin.border",
        "set.skin.border_alpha",
        "set.skin.border_w",
    ]),
    Block::Header(Text::new("Accents")),
    Block::Card(&["set.skin.accent", "set.skin.focus", "set.skin.rest", "set.skin.water"]),
    Block::Header(Text::new("Shape")),
    Block::Card(&["set.skin.corners", "set.skin.shoulders"]),
    Block::Special(Special::MySkins, &["set.skin.mine"]),
    Block::Special(Special::Glass, &["set.glass"]),
    // Con los controles del cristal a la vista, y solo entonces.
    Block::Note(
        Text::new("Automatic mode: the glass turns light or dark depending on what's behind it."),
        Some(|s| s.style.is_glass() && !s.follows_rusty_material()),
    ),
];

static PAGES: &[Block] = &[
    Block::Special(
        Special::PageList,
        &[
            "set.page.music",
            "set.page.pomodoro",
            "set.page.water",
            "set.page.shelf",
            "set.page.todo",
            "set.page.devices",
            "set.page.clipboard",
            "set.page.desktops",
            "set.page.resources",
            "set.page.order",
        ],
    ),
    Block::Header(Text::new("Above the pages")),
    Block::Card(&["set.as.header_date", "set.as.header_battery", "set.as.header_devices"]),
    Block::Note(
        Text::new("The arrows change the order of the pages and › opens their options. At least one page always stays on."),
        None,
    ),
];

static MUSIC: &[Block] = &[
    Block::Card(&["set.music.page"]),
    Block::Card(&["set.link.cover", "set.link.video_thumb"]),
    Block::Card(&["set.music.scroll"]),
    Block::Card(&["set.music.open", "set.music.tab"]),
    SHOWN_HEADER,
    Block::Card(&[
        "set.as.song_line",
        "set.as.video_line",
        "set.as.song_time",
        "set.as.skip",
        "set.as.page_volume",
    ]),
    Block::Card(&["set.lyrics"]),
    Block::Header(Text::new("Equalizer")),
    Block::Special(Special::EqualizerPreview, &[]),
    Block::Card(&["set.eq.style","set.eq.reactive","set.eq.artwork","set.eq.gradient","set.eq.color"]),
    Block::Card(&["set.eq.bars","set.eq.thickness","set.eq.gap","set.eq.height"]),
    Block::Card(&["set.eq.speed","set.eq.fps","set.eq.battery_fps"]),
    Block::Header(Text::new("Players")),
    Block::Special(Special::PlayerList, &["set.music.players"]),
    Block::Note(
        Text::new("Automatic: if several play, you see the one that looks like music, with title, artist and length. If more than one does, it stays with the same one unless Windows moves to another."),
        None,
    ),
    Block::Note(
        Text::new("Preferred is the one you see whenever it plays. Never keeps an app out of the notch, such as a browser."),
        None,
    ),
    Block::Note(
        Text::new("The only thing Notchi sends over the internet: the song's title, artist, album and length, to LRCLIB."),
        None,
    ),
];

static POMODORO: &[Block] = &[
    Block::Card(&["set.pomo.page"]),
    Block::Card(&["set.pomo.preset", "set.pomo.save", "set.pomo.delete"]),
    Block::Card(&["set.pomo.rounds", "set.pomo.by_phase"]),
    Block::Special(Special::Phases, &["set.pomo.phases"]),
    Block::Card(&["set.pomo.name.focus", "set.pomo.name.short", "set.pomo.name.long"]),
    Block::Card(&["set.pomo.focus", "set.pomo.short", "set.pomo.long", "set.pomo.every"]),
    Block::Card(&["set.pomo.auto", "set.pomo.autofocus", "set.pomo.launch"]),
    Block::Card(&["set.pomo.open"]),
    SHOWN_HEADER,
    Block::Card(&["set.as.pomodoro_label", "set.as.pomodoro_count", "set.as.timer_count"]),
    Block::Header(Text::new("Related")),
    Block::Card(&[
        "set.link.pomo_color",
        "set.link.pomo_closed",
        "set.link.pomo_sound",
        "set.link.pomo_dnd",
    ]),
];

static WATER: &[Block] = &[
    Block::Card(&["set.water.page"]),
    Block::Card(&["set.water.goal", "set.water.sip", "set.water.sip2", "set.water.sip3"]),
    Block::Card(&[
        "set.water.reminders",
        "set.water.from",
        "set.water.to",
        "set.water.every",
        "set.water.days",
        "set.water.text",
    ]),
    SHOWN_HEADER,
    Block::Card(&["set.as.water_amount", "set.as.goal_line"]),
    Block::Header(Text::new("Your counters")),
    Block::Special(Special::Counters, &["set.counters.list"]),
];

static TODO: &[Block] = &[
    Block::Card(&["set.todo.page"]),
    Block::Card(&["set.todo.show", "set.todo.order", "set.todo.list"]),
    Block::Card(&["set.todo.alerts", "set.todo.lead", "set.todo.lead_min", "set.todo.snooze"]),
    SHOWN_HEADER,
    Block::Card(&[
        "set.as.todo_count",
        "set.as.task_due",
        "set.as.task_priority",
        "set.as.task_tags",
        "set.as.task_lead",
    ]),
    Block::Card(&["set.as.day_title", "set.as.month_title", "set.as.editor_date"]),
    Block::Card(&["set.link.workdays"]),
];

static SHELF: &[Block] = &[
    Block::Card(&["set.shelf.page"]),
    Block::Card(&["set.shelf.click"]),
    Block::Card(&["set.shelf.max"]),
    SHOWN_HEADER,
    Block::Card(&["set.as.shelf_count", "set.as.shelf_name", "set.as.shelf_line"]),
    Block::Card(&["set.shelf.clear"]),
];

static CLIPBOARD: &[Block] = &[
    Block::Card(&["set.clip.page"]),
    Block::Card(&["set.clip.keep", "set.clip.clear"]),
    Block::Card(&["set.clip.max", "set.clip.pins"]),
    SHOWN_HEADER,
    Block::Card(&["set.as.clip_count", "set.as.clip_age"]),
    Block::Note(
        Text::new("Anything password managers mark as private never enters the history, and nothing leaves your PC."),
        None,
    ),
];

static DEVICES: &[Block] = &[
    Block::Card(&["set.dev.page"]),
    Block::Card(&["set.dev.enabled", "set.dev.bar"]),
    Block::Card(&["set.dev.alert", "set.dev.threshold"]),
    SHOWN_HEADER,
    Block::Card(&["set.as.device_battery", "set.as.last_seen"]),
    Block::Header(Text::new("Detected")),
    Block::Special(Special::DeviceList, &["set.dev.show"]),
];

static DESKTOPS: &[Block] = &[
    Block::Card(&["set.desk.page"]),
    Block::Card(&["set.desk.titles"]),
    SHOWN_HEADER,
    Block::Card(&["set.as.desktop_count", "set.as.desktop_name"]),
    Block::Card(&["set.desk.on"]),
    Block::Special(Special::DesktopsOn, &["set.desk.chosen"]),
];

static RESOURCES: &[Block] = &[
    Block::Card(&["set.res.page", "set.res.view"]),
    Block::Special(Special::ResourceSample, &[]),
    Block::Header(Text::new("What the page shows")),
    Block::Special(Special::ResourceList, &["set.res.show"]),
    Block::Card(&["set.as.resource_name", "set.as.memory_row", "set.as.space_row", "set.as.network_row", "set.as.resource_detail"]),
    Block::Card(&["set.res.gpu", "set.res.disk", "set.res.net"]),
    Block::Card(&["set.res.every", "set.res.keep"]),
    Block::Note(
        Text::new("Keep measuring uses little power, but it doesn't stop while the PC is plugged in. On battery, the battery saver stops it. If the chart shows the graphics, it also takes some 7 MB of memory."),
        Some(|s| s.resources.draws_history()),
    ),
    Block::Card(&["set.res.bits", "set.link.res_size"]),
    Block::Card(&["set.res.warn", "set.res.warn.load", "set.res.warn.memory", "set.res.warn.space"]),
    Block::Note(
        Text::new("The processor may not match Task Manager, which also counts its speed. Shutting down with fast startup doesn't reset the uptime. Temperatures don't show: Windows only gives them to an administrator."),
        None,
    ),
    Block::Header(Text::new("Closed notch")),
    Block::Card(&["set.link.res_left", "set.link.res_center", "set.link.res_right"]),
    Block::Card(&["set.res.closed_every", "set.link.res_saver"]),
];

static NOTICES: &[Block] = &[
    Block::Header(Text::new("Do not disturb")),
    Block::Card(&["set.al.paused"]),
    Block::Card(&["set.al.quiet", "set.al.from", "set.al.to"]),
    Block::Card(&["set.al.windows", "set.al.focus"]),
    Block::Note(
        Text::new("While it's quiet, nothing shows or sounds: reminders wait and come out afterwards. HUDs still show, since they answer what you do, unless the notch is open or hidden in full screen."),
        None,
    ),
    Block::Header(Text::new("Sound and length")),
    Block::Card(&["set.al.sound", "set.al.test"]),
    Block::Card(&["set.al.length", "set.al.pct"]),
    Block::Note(
        Text::new("Each notification can have its own length in Advanced > All settings."),
        None,
    ),
    Block::Header(Text::new("Notifications")),
    Block::Card(&["set.n.charger", "set.n.headphones", "set.n.network", "set.n.pc_battery", "set.n.song"]),
    SHOWN_HEADER,
    Block::Card(&["set.as.charger", "set.as.headphones", "set.as.network", "set.as.pc_battery", "set.as.song"]),
    Block::Header(Text::new("HUD")),
    Block::Card(&["set.h.volume", "set.h.brightness", "set.h.caps", "set.h.language"]),
    Block::Note(
        Text::new("With Caps Lock and Keyboard language off, Notchi stops watching the keyboard."),
        None,
    ),
    Block::Card(&["set.as.hud_level", "set.as.hud_mute", "set.as.hud_caps", "set.as.hud_language"]),
    Block::Header(Text::new("Reminders")),
    Block::Card(&["set.al.s.pomodoro", "set.al.s.water", "set.al.s.task", "set.al.s.low_battery"]),
    Block::Note(
        Text::new("Whether they show is set in their own section; here, their sound."),
        None,
    ),
    Block::Card(&["set.as.counter", "set.as.task", "set.as.device"]),
];

static PRIVACY: &[Block] = &[
    Block::Header(Text::new("Internet")),
    Block::Card(&["set.link.lyrics"]),
    Block::Note(
        Text::new("Notchi only connects to the internet to look up lyrics, on LRCLIB."),
        None,
    ),
    Block::Header(Text::new("What is kept")),
    Block::Card(&["set.link.clip_keep", "set.link.privacy_capture"]),
    Block::Header(Text::new("Folders")),
    Block::Card(&["set.about.data", "set.about.log"]),
    Block::Header(Text::new("Backup")),
    Block::Card(&["set.export", "set.import"]),
    Block::Header(Text::new("Reset")),
    Block::Card(&["set.reset_all"]),
];

static ACCESSIBILITY: &[Block] = &[
    Block::Header(Text::new("Motion")),
    Block::Card(&["set.reduce_motion"]),
    Block::Note(
        Text::new("Like Windows follows Animation effects in the Windows settings. Fades stay."),
        None,
    ),
];

static RULES: &[Block] = &[
    Block::Card(&["set.rules"]),
    Block::Header(Text::new("Your rules")),
    Block::Special(Special::Rules, &["set.rules.list"]),
    Block::Note(
        Text::new("Rules run only while Notchi is open. A rule never opens Settings or takes the keyboard, and never plays a sound in Do not disturb."),
        None,
    ),
    Block::Header(Text::new("Profiles")),
    Block::Special(Special::Profiles, &["set.profiles"]),
    Block::Note(
        Text::new("A profile only changes the look and what runs. Your language, pages, water, Pomodoro and tasks stay as they are."),
        None,
    ),
    Block::Header(Text::new("Commands from outside")),
    Block::Special(Special::Commands, &["set.commands"]),
];

static ADVANCED: &[Block] = &[
    Block::Header(Text::new("Usage")),
    Block::Special(Special::Running, &["set.running"]),
    Block::Header(Text::new("Battery saver")),
    Block::Card(&[
        "set.saver.glass",
        "set.saver.equalizer",
        "set.saver.mascot",
        "set.saver.devices",
        "set.saver.resources",
    ]),
    Block::Note(
        Text::new("Unplugged, what you mark turns off; it comes back when you plug in. Your settings don't change."),
        None,
    ),
    Block::Header(Text::new("All settings")),
    Block::Special(Special::AllSettings, &["set.all"]),
];

static ABOUT: &[Block] = &[
    Block::Card(&["set.about.version", "set.about.news", "set.news_on_update"]),
    Block::Card(&["set.about.licenses"]),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::PAGE_KEYS;
    use serde_json::Value as Json;

    /// Las claves de `settings.json` de unos ajustes, hasta las hojas, con
    /// puntos para las anidadas.
    fn leaves(v: &Json, prefix: &str, out: &mut Vec<String>) {
        match v {
            Json::Object(m) if !m.is_empty() => {
                for (k, x) in m {
                    let key = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
                    leaves(x, &key, out);
                }
            }
            _ => out.push(prefix.to_string()),
        }
    }

    fn json(s: &Settings) -> Json {
        serde_json::to_value(s).expect("los ajustes se escriben")
    }

    /// El valor de `key` (con puntos) dentro de `v`.
    fn at<'a>(v: &'a Json, key: &str) -> Option<&'a Json> {
        key.split('.').try_fold(v, |v, k| v.get(k))
    }

    fn covers(entry_key: &str, leaf: &str) -> bool {
        leaf == entry_key || leaf.starts_with(&format!("{entry_key}."))
    }

    #[test]
    fn the_list_of_phases_takes_over_the_usual_cycle() {
        let rows = [
            "set.pomo.name.focus",
            "set.pomo.name.short",
            "set.pomo.name.long",
            "set.pomo.focus",
            "set.pomo.short",
            "set.pomo.long",
            "set.pomo.every",
            "set.pomo.auto",
            "set.pomo.autofocus",
        ];
        let off = |s: &Settings, id: &str| entry(id).unwrap().needs.as_ref().is_some_and(|n| !(n.on)(s));
        let mut s = Settings::default();
        assert!(rows.iter().all(|id| !off(&s, id)));
        let Control::Switch { set, .. } = entry("set.pomo.by_phase").unwrap().control else {
            panic!("un interruptor");
        };
        set(&mut s, true);
        assert_eq!(s.pomodoro.phases.len(), 8, "sale del ciclo de siempre");
        assert!(rows.iter().all(|id| off(&s, id)));
        for id in ["set.pomo.launch", "set.pomo.open", "set.pomo.rounds"] {
            assert!(!off(&s, id), "{id} vale para los dos");
        }
    }

    #[test]
    fn every_field_of_settings_has_an_entry() {
        let mut keys = Vec::new();
        leaves(&json(&Settings::default()), "", &mut keys);
        assert!(keys.len() > 60, "se leyeron {} claves", keys.len());
        let missing: Vec<&String> = keys
            .iter()
            .filter(|k| !ENTRIES.iter().any(|e| e.keys.iter().any(|ek| covers(ek, k))))
            .collect();
        assert!(missing.is_empty(), "claves de settings.json sin entrada: {missing:?}");
    }

    #[test]
    fn every_entry_key_exists_in_settings() {
        let v = json(&Settings::default());
        for e in ENTRIES {
            for k in e.keys {
                assert!(at(&v, k).is_some(), "{}: la clave {k} no está en settings.json", e.id);
            }
        }
    }

    #[test]
    fn ids_are_unique_and_named_like_the_widgets() {
        for (i, a) in ENTRIES.iter().enumerate() {
            assert!(a.id.starts_with("set."), "{}", a.id);
            assert!(ENTRIES[i + 1..].iter().all(|b| b.id != a.id), "{} repetido", a.id);
        }
    }

    /// Las entradas que pinta cada bloque de una sección.
    fn placed(section: Section) -> Vec<&'static str> {
        blocks(section)
            .iter()
            .flat_map(|b| match b {
                Block::Card(ids) | Block::Special(_, ids) => ids.to_vec(),
                Block::Header(_) | Block::Note(..) => Vec::new(),
            })
            .collect()
    }

    #[test]
    fn every_shown_entry_is_placed_once_in_its_own_section() {
        for e in ENTRIES {
            let n: usize = Section::ALL
                .iter()
                .map(|s| placed(*s).iter().filter(|id| **id == e.id).count())
                .sum();
            match e.layer {
                Layer::Shown => {
                    assert_eq!(n, 1, "{} se pinta {n} veces", e.id);
                    assert!(placed(e.section).contains(&e.id), "{} no está en {:?}", e.id, e.section);
                }
                _ => assert_eq!(n, 0, "{} no tiene fila y se pinta", e.id),
            }
        }
    }

    #[test]
    fn blocks_name_entries_that_exist_and_cards_only_rows() {
        for s in Section::ALL {
            for b in blocks(s) {
                match b {
                    Block::Card(ids) => {
                        assert!(!ids.is_empty());
                        for id in *ids {
                            let e = entry(id).unwrap_or_else(|| panic!("{id} no existe"));
                            assert!(!matches!(e.control, Control::Special), "{id} no tiene fila propia");
                        }
                    }
                    Block::Special(_, ids) => {
                        for id in *ids {
                            assert!(entry(id).is_some(), "{id} no existe");
                        }
                    }
                    Block::Header(_) | Block::Note(..) => {}
                }
            }
        }
    }

    #[test]
    fn sections_keep_their_order_titles_and_groups() {
        let _es = crate::i18n::scoped(crate::i18n::Lang::ES);
        let t: Vec<&str> = Section::ALL.iter().map(|s| s.title()).collect();
        assert_eq!(
            t,
            [
                "General",
                "Idioma y región",
                "Notch",
                "Notch cerrado",
                "Pantalla",
                "Apariencia",
                "Páginas",
                "Música y vídeo",
                "Pomodoro",
                "Agua y contadores",
                "Tareas",
                "Estante",
                "Portapapeles",
                "Dispositivos",
                "Escritorios",
                "Recursos del sistema",
                "Avisos y sonidos",
                "Accesibilidad",
                "Reglas y perfiles",
                "Privacidad y datos",
                "Avanzado",
                "Acerca de"
            ]
        );
        let g: Vec<&str> = Group::ALL.iter().map(|g| g.title()).collect();
        assert_eq!(g, ["Notchi", "Páginas", "Sistema"]);
        let count = |g: Group| Section::ALL.iter().filter(|s| s.group() == g).count();
        assert_eq!([count(Group::Notchi), count(Group::Pages), count(Group::System)], [6, 10, 6]);
        // Los grupos van seguidos, en su orden.
        assert!(Section::ALL.windows(2).all(|w| w[0].group() <= w[1].group()));
    }

    #[test]
    fn only_sections_with_rows_are_shown() {
        let v = Section::visible();
        assert_eq!(v.len(), 22, "{v:?}");
        // Avanzado sale desde la fase 3, con Todos los ajustes; Accesibilidad,
        // desde la 8; Reglas y perfiles, desde la 9, con los perfiles.
        assert!(v.contains(&Section::Advanced) && v.contains(&Section::Accessibility));
        assert_eq!(
            placed(Section::Rules),
            ["set.rules", "set.rules.list", "set.profiles", "set.commands"]
        );
        for s in &v {
            assert!(!placed(*s).is_empty(), "{s:?} sale sin filas");
        }
        let in_order: Vec<Section> = Section::ALL.iter().copied().filter(|s| v.contains(s)).collect();
        assert_eq!(v, in_order);
    }

    #[test]
    fn one_setting_one_place() {
        // Cada clave se cambia en una sola sección; la única excepción es
        // "Mostrar la página en el notch", en Páginas y en la de su página.
        let shown: Vec<&Entry> = ENTRIES.iter().filter(|e| e.layer == Layer::Shown).collect();
        let mut keys: Vec<&str> = shown.iter().flat_map(|e| e.keys.iter().copied()).collect();
        keys.sort_unstable();
        keys.dedup();
        for k in keys {
            let mut secs: Vec<Section> = shown.iter().filter(|e| e.keys.contains(&k)).map(|e| e.section).collect();
            secs.dedup();
            match k.strip_prefix("pages.").filter(|p| PAGE_KEYS.contains(p)) {
                Some(page) => {
                    let allowed = [Section::Pages, page_section(page)];
                    assert!(secs.iter().all(|s| allowed.contains(s)), "{k} está en {secs:?}");
                }
                None => assert_eq!(secs.len(), 1, "{k} está en {secs:?}"),
            }
        }
    }

    #[test]
    fn page_sections_start_with_their_page_switch() {
        let _es = crate::i18n::scoped(crate::i18n::Lang::ES);
        for page in PAGE_KEYS {
            let sec = page_section(page);
            assert_eq!(sec.group(), Group::Pages, "{page}");
            let first = blocks(sec).iter().find_map(|b| match b {
                Block::Card(ids) => Some(ids[0]),
                _ => None,
            });
            let e = entry(first.unwrap_or_else(|| panic!("{page} sin tarjetas"))).unwrap();
            let key = format!("pages.{page}");
            assert_eq!(e.keys, [key.as_str()], "{page}: {}", e.id);
            assert_eq!(e.title.text(&Settings::default()), "Mostrar la página en el notch");
            assert!(matches!(blocks(sec)[0], Block::Card(_)), "{page}: la fila va arriba del todo");
        }
    }

    #[test]
    fn links_point_to_shown_rows_in_other_sections() {
        let links: Vec<(&Entry, &str)> = ENTRIES
            .iter()
            .filter_map(|e| match e.control {
                Control::Link(to) => Some((e, to)),
                _ => None,
            })
            .collect();
        assert!(links.len() >= 5);
        for (e, to) in links {
            assert!(e.keys.is_empty(), "{} no es un ajuste", e.id);
            let t = entry(to).unwrap_or_else(|| panic!("{} lleva a {to}, que no existe", e.id));
            assert_eq!(t.layer, Layer::Shown, "{to}");
            assert_ne!(t.section, e.section, "{} lleva a su propia sección", e.id);
            assert!(t.value(&Settings::default()).is_some(), "{to} no tiene valor que enseñar");
            let in_card = blocks(t.section).iter().any(|b| matches!(b, Block::Card(ids) if ids.contains(&to)));
            assert!(in_card, "{to} no es una fila de tarjeta");
        }
    }

    #[test]
    fn the_last_page_never_goes_off() {
        let switches = |page: &str| -> Vec<&'static Entry> {
            let key = format!("pages.{page}");
            ENTRIES
                .iter()
                .filter(|e| e.keys == [key.as_str()] && matches!(e.control, Control::Switch { .. }))
                .collect()
        };
        for page in PAGE_KEYS {
            assert_eq!(switches(page).len(), 2, "{page}: en Páginas y en su sección");
            // Se enciende esta y se apagan las demás con sus propias filas.
            let mut s = Settings::default();
            if let Control::Switch { set, .. } = switches(page)[0].control {
                set(&mut s, true);
            }
            for other in PAGE_KEYS.iter().filter(|p| **p != page) {
                for e in switches(other) {
                    let Control::Switch { set, .. } = e.control else { unreachable!() };
                    set(&mut s, false);
                }
            }
            for e in switches(page) {
                let Control::Switch { get, set } = e.control else { unreachable!() };
                set(&mut s, true);
                assert_eq!(s.pages.enabled_count(), 1, "{page}");
                set(&mut s, false);
                assert!(get(&s), "{}: apagó la última página", e.id);
                // Con un contador hay otra que abrir (D194).
                let mut with = s.clone();
                with.counters.push(crate::counter::Counter::default());
                set(&mut with, false);
                assert!(!get(&with), "{}: con un contador", e.id);
            }
        }
    }

    #[test]
    fn dependencies_hold_by_default_and_explain_themselves() {
        let _es = crate::i18n::scoped(crate::i18n::Lang::ES);
        let mut ids: Vec<&str> = ENTRIES.iter().filter(|e| e.needs.is_some()).map(|e| e.id).collect();
        ids.sort_unstable();
        assert_eq!(
            ids,
            [
                "set.al.from",
                "set.al.pct",
                "set.al.s.low_battery",
                "set.al.s.task",
                "set.al.s.water",
                "set.al.to",
                "set.as.charger",
                "set.as.header_devices",
                "set.as.headphones",
                "set.as.hud_caps",
                "set.as.hud_language",
                "set.as.hud_mute",
                "set.as.network",
                "set.as.pc_battery",
                "set.as.song",
                "set.as.water_amount",
                "set.close.ms",
                "set.closed.cover",
                "set.closed.cover.pause",
                "set.closed.cover.pause_battery",
                "set.closed.music.slot",
                "set.closed.pomodoro.slot",
                "set.closed.video",
                "set.closed.video.format",
                "set.closed.video.slot",
                "set.dev.alert",
                "set.dev.bar",
                "set.dev.threshold",
                "set.eq.gradient",
                "set.fmt.date",
                "set.fmt.month",
                "set.fmt.order",
                "set.fmt.separator",
                "set.fmt.time",
                "set.fmt.year",
                "set.fmt.zero",
                "set.hover.ms",
                "set.mascot.after",
                "set.mascot.character",
                "set.music.tab",
                "set.pomo.auto",
                "set.pomo.autofocus",
                "set.pomo.every",
                "set.pomo.focus",
                "set.pomo.long",
                "set.pomo.name.focus",
                "set.pomo.name.long",
                "set.pomo.name.short",
                "set.pomo.short",
                "set.res.warn.load",
                "set.res.warn.memory",
                "set.res.warn.space",
                "set.skin.accent",
                "set.skin.border",
                "set.skin.border_alpha",
                "set.skin.border_w",
                "set.skin.corners",
                "set.skin.dim",
                "set.skin.focus",
                "set.skin.ground",
                "set.skin.ground_alpha",
                "set.skin.ink",
                "set.skin.name",
                "set.skin.rest",
                "set.skin.shoulders",
                "set.skin.water",
                "set.todo.lead",
                "set.todo.lead_min",
                "set.todo.snooze",
                "set.water.days",
                "set.water.every",
                "set.water.from",
                "set.water.text",
                "set.water.to",
                "set.workdays.days"
            ]
        );
        let why = |id: &str, s: &Settings| entry(id).unwrap().needs.unwrap().why.text(s);
        let on = |id: &str, s: &Settings| entry(id).unwrap().enabled(s);
        let mut s = Settings::default();
        assert!(!on("set.eq.gradient", &s));
        assert!(!why("set.eq.gradient", &s).is_empty());
        s.visualizer.artwork = true;
        assert!(on("set.eq.gradient", &s));
        s.mascot = true;
        assert!(on("set.mascot.after", &s));
        // Sus tiempos, como las demás duraciones: con el formato elegido.
        let after = |f: crate::locale::Formats| {
            let _f = crate::locale::scoped(f);
            let Control::Choice { labels, .. } = entry("set.mascot.after").unwrap().control else {
                panic!("una lista")
            };
            labels()
        };
        let es = crate::locale::Formats::es_es();
        assert_eq!(after(es.clone()), ["30 s", "1 min", "1,5 min", "3 min"]);
        let letters = crate::locale::Formats {
            durations: crate::locale::Durations::Letter,
            ..es
        };
        assert_eq!(after(letters), ["30 s", "1m", "1,5 min", "3m"]);
        s.mascot = false;
        assert!(!on("set.mascot.after", &s));
        assert_eq!(why("set.mascot.after", &s), "Active la Mascota para elegirlo");
        // La miniatura: antes la fila desaparecía (D161); ahora se atenúa.
        let mut s = Settings::default();
        s.pages.music = false;
        s.closed.right = Piece::Nothing;
        assert!(!on("set.closed.video", &s));
        assert_eq!(
            why("set.closed.video", &s),
            "Active la página Música y vídeo o el ecualizador para usarla"
        );
        s.closed.right = Piece::Equalizer;
        assert!(on("set.closed.video", &s));
        // La carátula, además, necesita su sitio (D461).
        assert!(on("set.closed.cover", &s));
        s.closed.left = Piece::Date;
        assert!(!on("set.closed.cover", &s));
        assert_eq!(why("set.closed.cover", &s), COVER_PLACE.get());
        // Lo que se queda en pausa es una parte de ella (D612): dice lo mismo
        // o, si solo está apagada, que se encienda.
        let waits = ["set.closed.cover.pause", "set.closed.cover.pause_battery"];
        assert!(waits.iter().all(|id| !on(id, &s) && why(id, &s) == COVER_PLACE.get()));
        s.closed.left = Piece::Battery;
        assert!(waits.iter().all(|id| on(id, &s) && entry(id).unwrap().part));
        s.closed.cover = false;
        for id in waits {
            assert!(!on(id, &s));
            assert_eq!(why(id, &s), "Encender: Carátula de la canción con música");
        }
        s.closed.cover = true;
        // "Dónde va" sin pieza no se elige.
        s.closed.while_music.piece = Piece::Nothing;
        assert!(!on("set.closed.music.slot", &s));
        s.closed.while_music.piece = Piece::Song;
        assert!(on("set.closed.music.slot", &s));
        let mut s = Settings::default();
        s.water.reminders = false;
        for id in ["set.water.from", "set.water.to", "set.water.every"] {
            assert!(!on(id, &s), "{id}");
        }
        s.water.reminders = true;
        assert!(on("set.water.every", &s));
        let mut s = Settings::default();
        s.todo.alerts = false;
        assert!(!on("set.todo.snooze", &s) && !on("set.todo.lead", &s));
        // Los minutos de antelación, con "Personalizado" y los avisos (D181).
        let mut s = Settings::default();
        assert!(!on("set.todo.lead_min", &s));
        assert_eq!(why("set.todo.lead_min", &s), "Elija Personalizado para ajustarlo");
        s.todo.lead = crate::settings::TodoLead::Custom;
        assert!(on("set.todo.lead_min", &s));
        s.todo.alerts = false;
        assert!(!on("set.todo.lead_min", &s));
        // El carácter de la mascota, con la mascota.
        let mut s = Settings::default();
        assert!(on("set.mascot.character", &s));
        s.mascot = false;
        assert!(!on("set.mascot.character", &s));
        // El editor de la skin (D180): con la de Rusty Files, nada; con
        // cristal, sin fondo ni borde.
        let mut s = Settings::default();
        assert!(["set.skin.ground", "set.skin.ink", "set.skin.border_w", "set.skin.corners"]
            .iter()
            .all(|id| on(id, &s)));
        s.choose_style(Style::Liquid);
        for id in [
            "set.skin.ground",
            "set.skin.ground_alpha",
            "set.skin.border",
            "set.skin.border_alpha",
            "set.skin.border_w",
        ] {
            assert!(!on(id, &s), "{id}");
        }
        assert_eq!(why("set.skin.ground", &s), "Con cristal, lo pinta el cristal");
        assert!(on("set.skin.ink", &s) && on("set.skin.accent", &s) && on("set.skin.corners", &s));
        s.follow_rusty_skin = true;
        assert!(on("set.skin.ink", &s), "suelto no se sigue a nadie");
        let _addon = crate::addon::scoped(true);
        assert!(!on("set.skin.ink", &s) && !on("set.skin.name", &s));
        assert_eq!(why("set.skin.ground", &s), "Elija un estilo que no sea Rusty Files para editarlo");
        // Con el material propio se edita todo, menos el acento mientras sea
        // el de Rusty Files (D481).
        s.rusty.material = false;
        assert!(on("set.skin.ink", &s) && on("set.skin.name", &s) && on("set.skin.focus", &s));
        assert!(!on("set.skin.accent", &s));
        assert_eq!(why("set.skin.accent", &s), "Deje de seguir el acento de Rusty Files para editarlo");
        s.rusty.accent = false;
        assert!(on("set.skin.accent", &s));
        // Los avisos (D179): el horario con su interruptor, la duración a
        // medida con "Personalizada" y el sonido de un recordatorio apagado.
        let mut s = Settings::default();
        assert!(!on("set.al.from", &s) && !on("set.al.to", &s) && !on("set.al.pct", &s));
        assert_eq!(why("set.al.from", &s), "Active el horario silencioso para elegirlo");
        s.alerts.quiet = true;
        s.alerts.length = crate::notify::Length::Custom;
        assert!(on("set.al.from", &s) && on("set.al.pct", &s));
        assert!(on("set.al.s.water", &s) && on("set.al.s.task", &s) && !on("set.al.s.low_battery", &s));
        s.water.reminders = false;
        assert!(!on("set.al.s.water", &s));
        // Los retardos a medida, solo con "Personalizado" (D177).
        let mut s = Settings::default();
        assert!(!on("set.hover.ms", &s) && !on("set.close.ms", &s));
        s.hover = HoverOpen::Custom;
        s.open_close.close = HoverClose::Custom;
        assert!(on("set.hover.ms", &s) && on("set.close.ms", &s));
        assert_eq!(why("set.hover.ms", &s), why("set.close.ms", &s));
        let mut s = Settings::default();
        s.devices.enabled = false;
        s.devices.low_alert = true;
        for id in ["set.dev.bar", "set.dev.alert", "set.dev.threshold"] {
            assert!(!on(id, &s), "{id}");
        }
        let reading = why("set.dev.threshold", &s);
        s.devices.enabled = true;
        assert!(on("set.dev.threshold", &s));
        s.devices.low_alert = false;
        assert!(!on("set.dev.threshold", &s));
        assert_ne!(why("set.dev.threshold", &s), reading, "dice qué falta");
        // Cada motivo se escribe en los dos idiomas y la fila tiene control.
        for e in ENTRIES.iter().filter(|e| e.needs.is_some()) {
            let n = e.needs.unwrap();
            assert!(!n.why.text(&Settings::default()).is_empty(), "{}", e.id);
            {
                let _en = crate::i18n::scoped(crate::i18n::Lang::EN);
                assert!(!n.why.text(&Settings::default()).is_empty(), "{}", e.id);
            }
            // El formato no tiene valor sin una pieza que lo admita.
            let formats = matches!(e.control, Control::Format { .. });
            assert!(formats || e.value(&Settings::default()).is_some(), "{} sin control", e.id);
        }
    }

    #[test]
    fn a_slot_offers_the_users_counters() {
        use crate::counter::Counter;
        let mut s = Settings::default();
        s.counters = [(7, "Café"), (9, "")]
            .map(|(id, name)| Counter {
                id,
                name: name.into(),
                ..Default::default()
            })
            .into();
        let left = entry("set.closed.left").unwrap();
        let labels = piece_labels(&s, false);
        assert_eq!((labels[0], &labels[Piece::ALL.len()..]), ("Nada", &["Café", "Contador"][..]));
        assert_eq!(piece_labels(&s, true)[0], NO_CHANGE.get());
        let labels: Vec<String> = labels.iter().map(|l| l.to_string()).collect();
        for (i, label) in labels.iter().enumerate() {
            s.closed.left = Piece::from_index(i, &s.counters);
            assert_eq!(s.closed.left.index(&s.counters), i);
            assert_eq!(
                (left.value(&s), value_text(left, &s).as_str()),
                (Some(Value::Index(i)), label.as_str())
            );
        }
        assert_eq!(s.closed.left, Piece::Counter(9));
        // Borrado: la ranura dice Nada antes incluso de sanear.
        s.counters.pop();
        assert_eq!(value_text(left, &s), "Nada");
    }

    #[test]
    fn the_format_of_a_piece_is_the_same_wherever_it_goes() {
        use crate::closed_formats::Format;
        let _es = crate::i18n::scoped(crate::i18n::Lang::ES);
        let mut s = Settings::default();
        let (left, music) = (entry("set.closed.left.format").unwrap(), entry("set.closed.music.format").unwrap());
        assert_eq!((left.value(&s), value_text(left, &s)), (Some(Value::Index(0)), "Anillo".into()));
        assert_eq!((music.value(&s), value_text(music, &s)), (None, String::new()), "Nada no tiene");
        s.closed.while_music.piece = Piece::Battery;
        s.closed.formats.set(Piece::Battery, Format::Number);
        assert_eq!((value_text(left, &s), value_text(music, &s)), ("72".into(), "72".into()));
        let all = entry("set.closed.formats").unwrap();
        assert_eq!(crate::settings_edit::shown_value(all, &s), "Batería del equipo: 72");
        assert!(crate::settings_edit::changed(all, &s));
        let rows = crate::settings_edit::all_rows();
        assert_eq!(rows.iter().filter(|e| e.keys == ["closed.formats"]).count(), 1);
    }

    #[test]
    fn the_days_of_the_water_are_written_as_the_week() {
        let e = entry("set.water.days").unwrap();
        let mut s = Settings::default();
        assert_eq!(value_text(e, &s), "Cada día");
        s.water.days = 0b1000011;
        assert_eq!(value_text(e, &s), "lun, sáb, dom");
    }

    /// Cambia el valor de la entrada por otro posible; `false` si no tiene
    /// otro (o no tiene control con valor).
    fn nudge(e: &Entry, s: &mut Settings) -> bool {
        match e.control {
            Control::Switch { get, set } => set(s, !get(s)),
            Control::Choice { labels, get, set } => {
                let n = labels().len();
                set(s, (get(s) + 1) % n);
            }
            Control::Piece { field, .. } => *field(s) = Piece::Tasks,
            Control::Format { field } => {
                let p = *field(s);
                let all = closed_formats::offered(p, s);
                let Some(f) = all.get(1) else { return false };
                s.closed.formats.set(p, *f);
            }
            Control::Stepper { range, get, set, .. } => {
                let (lo, hi, _) = range(s);
                set(s, if get(s) == hi { lo } else { hi });
            }
            Control::Slider { range, get, set } => set(s, if get(s) == range.1 { range.0 } else { range.1 }),
            Control::Text { field, .. } => field(s).push('x'),
            Control::Color { field, .. } => *field(s) = "#123456".to_string(),
            Control::Custom(_) | Control::Special | Control::Link(_) => return false,
        }
        true
    }

    #[test]
    fn each_control_changes_the_keys_it_names() {
        // Lo que lee y escribe cada fila es su clave de settings.json, y nada
        // más: así "Restablecer" y "Todos los ajustes" saldrán de la tabla.
        let base = Settings::default();
        let before = json(&base);
        for e in ENTRIES.iter().filter(|e| !e.keys.is_empty()) {
            let mut s = base.clone();
            if !nudge(e, &mut s) {
                continue;
            }
            let after = json(&s);
            let mut changed = Vec::new();
            let mut all = Vec::new();
            leaves(&before, "", &mut all);
            for k in &all {
                if at(&before, k) != at(&after, k) {
                    changed.push(k.clone());
                }
            }
            assert!(!changed.is_empty(), "{} no cambia nada", e.id);
            for k in &changed {
                assert!(e.keys.iter().any(|ek| covers(ek, k)), "{} cambia {k}, que no es suya", e.id);
            }
            assert_ne!(e.value(&s), e.default_value(), "{}", e.id);
        }
    }

    #[test]
    fn the_preset_fills_the_pomodoro_and_custom_does_nothing() {
        // La lista la pinta la app con los propios (D181), con las funciones
        // de `pomodoro`.
        use crate::pomodoro::{choose_preset, preset_index, preset_labels};
        assert!(matches!(
            entry("set.pomo.preset").unwrap().control,
            Control::Custom(CustomRow::PomoPreset)
        ));
        let mut s = Settings::default();
        assert_eq!(preset_index(&s), 0, "lo de serie es el Clásico");
        choose_preset(&mut s, 1);
        assert_eq!(s.pomodoro.focus_min, 50);
        assert_eq!(preset_index(&s), 1);
        let custom = preset_labels(&s).len() - 1;
        let before = s.clone();
        choose_preset(&mut s, custom);
        assert_eq!(s, before, "elegir Personalizado no cambia nada");
    }

    #[test]
    fn default_values_come_from_the_defaults() {
        let d = Settings::default();
        let get = |id: &str| entry(id).and_then(Entry::default_value);
        assert_eq!(get("set.autostart"), Some(Value::Bool(d.autostart)));
        assert_eq!(get("set.hover"), Some(Value::Index(1)));
        assert_eq!(get("set.water.goal"), Some(Value::Int(1500)));
        assert_eq!(get("set.scale"), Some(Value::Float(1.0)));
        assert_eq!(get("set.pomo.name.focus"), Some(Value::Text(String::new())));
        assert_eq!(get("set.language"), None, "la pinta la app");
    }

    #[test]
    fn the_glass_note_follows_the_capture_setting() {
        // La misma en Notch y en Apariencia; `glass`, el estilo que se pinta.
        assert!(blocks(Section::Notch)
            .iter()
            .any(|b| matches!(b, Block::Special(Special::GlassNote, _))));
        let note = |s: &Settings| glass_needs_hiding(s, s.style.is_glass());
        let mut s = Settings {
            style: crate::settings::Style::Liquid,
            hide_in_capture: false,
            ..Settings::default()
        };
        assert!(!note(&s), "este Windows deja tener las dos cosas (D420)");
        let _no = crate::capture::scoped(true);
        assert!(note(&s), "aquí no: lo explica (D386)");
        s.hide_in_capture = true;
        assert!(!note(&s));
        s.hide_in_capture = false;
        s.style = crate::settings::Style::Smoke;
        assert!(!note(&s), "sin cristal no hay nada que explicar");
    }

    #[test]
    fn dynamic_titles_and_labels_read_the_settings() {
        let _es = crate::i18n::scoped(crate::i18n::Lang::ES);
        let mut s = Settings::default();
        s.pomodoro.focus_name = "Trabajo".into();
        let focus = entry("set.pomo.focus").unwrap();
        assert_eq!(focus.title.text(&s), "Trabajo");
        let Control::Stepper { label, .. } = focus.control else { panic!() };
        assert_eq!(label(&s), "25 min");
        let every = entry("set.pomo.every").unwrap();
        let Control::Stepper { label, .. } = every.control else { panic!() };
        s.pomodoro.long_every = 0;
        assert_eq!(label(&s), "Nunca");
        s.pomodoro.long_every = 3;
        assert_eq!(label(&s), "Cada 3");
        let scale = entry("set.scale").unwrap();
        assert_eq!(scale.subtitle.unwrap().text(&s), "100 %");
    }

    #[test]
    fn every_limit_has_its_counter_and_says_what_it_costs() {
        let all = json(&Settings::default());
        let keys: Vec<String> = all["limits"].as_object().unwrap().keys().map(|k| format!("limits.{k}")).collect();
        assert_eq!(keys.len(), 9);
        let mut shown = 0;
        for k in &keys {
            let e = ENTRIES
                .iter()
                .find(|e| e.keys == [k.as_str()])
                .unwrap_or_else(|| panic!("falta {k}"));
            let cost = e.subtitle.unwrap().text(&Settings::default());
            assert!(!cost.is_empty(), "{k} no dice lo que cuesta");
            let Control::Stepper { range, get, .. } = e.control else {
                panic!("{k}")
            };
            let s = Settings::default();
            assert!((range(&s).0..=range(&s).1).contains(&get(&s)), "{k}");
            let all_row = crate::settings_edit::all_row_subtitle(e, &s);
            assert!(all_row.contains(k.as_str()) && all_row.ends_with(&cost), "{all_row}");
            shown += usize::from(e.layer == Layer::Shown);
        }
        assert_eq!(shown, 3, "Estante, historial y fijadas, en su sección");
    }

    #[test]
    fn the_phase_name_field_follows_its_limit() {
        let mut s = Settings::default();
        s.limits.set(Limit::PhaseName, 40);
        let Control::Text { max, .. } = entry("set.pomo.name.focus").unwrap().control else {
            panic!()
        };
        assert_eq!((max(&Settings::default()), max(&s)), (24, 40));
    }

    #[test]
    fn water_hours_never_cross() {
        let mut s = Settings::default();
        s.water.from_hour = 9;
        s.water.to_hour = 10;
        let range = |id: &str, s: &Settings| match entry(id).unwrap().control {
            Control::Stepper { range, .. } => range(s),
            _ => panic!(),
        };
        assert_eq!(range("set.water.from", &s), (0, 9, 1));
        assert_eq!(range("set.water.to", &s), (10, 24, 1));
    }

    #[test]
    fn section_keys_round_trip() {
        for s in Section::ALL {
            assert_eq!(Section::from_key(s.key()), Some(s));
            assert!(s.key().chars().all(|c| c.is_ascii_lowercase()), "{}", s.key());
        }
        assert_eq!(Section::from_key(" Water "), Some(Section::Water));
        assert_eq!(Section::from_key("WATER"), Some(Section::Water));
        assert_eq!(Section::from_key(""), None);
        assert_eq!(Section::from_key("agua"), None);
        // Las de página llevan el nombre de su página.
        for page in PAGE_KEYS {
            assert_eq!(page_section(page).key(), page);
        }
    }

    #[test]
    fn glass_fields_have_their_own_entries() {
        let mut s = Settings::default();
        let before = json(&s);
        for glass in ["frost", "liquid"] {
            for field in [
                "mode",
                "blur",
                "see_through",
                "lens",
                "rim",
                "dispersion",
                "saturation",
                "shadow",
                "fluency",
                "quality",
                "freeze",
            ] {
                let id = format!("set.{glass}.{field}");
                let e = entry(&id).unwrap_or_else(|| panic!("falta {id}"));
                assert_eq!(e.layer, Layer::AllSettings, "{id}");
                assert_eq!(e.section, Section::Appearance, "{id}");
                assert_eq!(e.keys.len(), 1, "{id}");
                // Su control cambia su campo y nada más.
                let mut t = s.clone();
                nudge(e, &mut t);
                let after = json(&t);
                let mut all = Vec::new();
                leaves(&before, "", &mut all);
                let changed: Vec<String> = all.into_iter().filter(|k| at(&before, k) != at(&after, k)).collect();
                assert_eq!(changed, [e.keys[0].to_string()], "{id}");
            }
        }
        s.liquid_glass.blur = GlassPrefs::defaults(Style::Liquid).blur;
        assert_eq!(entry("set.liquid.blur").unwrap().subtitle.unwrap().text(&s), percent(100));
    }

    #[test]
    fn advanced_is_shown_with_all_settings() {
        // Consumo (D181) y Todos los ajustes, al final.
        let b = blocks(Section::Advanced);
        assert!(matches!(b[1], Block::Special(Special::Running, ["set.running"])));
        assert!(matches!(b[b.len() - 1], Block::Special(Special::AllSettings, ["set.all"])));
        assert_eq!(placed(Section::Advanced).len(), 7, "{:?}", placed(Section::Advanced));
        // Copia y Restablecer, en Privacidad y datos.
        for id in ["set.export", "set.import", "set.reset_all"] {
            assert_eq!(entry(id).unwrap().section, Section::Privacy);
            assert!(placed(Section::Privacy).contains(&id), "{id}");
        }
        assert_eq!(entry("set.liquid.blur").unwrap().home(), Section::Advanced);
        assert_eq!(entry("set.mascot").unwrap().home(), Section::ClosedNotch);
    }

    #[test]
    fn a_pattern_row_says_what_happens_to_it() {
        let _es = crate::i18n::scoped(crate::i18n::Lang::ES);
        let row = entry("set.fmt.time").unwrap();
        let says = |s: &Settings| row.subtitle.unwrap().text(s);
        let mut s = Settings::default();
        assert!(!row.enabled(&s), "atenuada sin Personalizado");
        assert!(says(&s).starts_with("H 24 h"));
        s.time_format = TimeFormat::Custom;
        assert!(row.enabled(&s) && !entry("set.fmt.zero").unwrap().enabled(&s));
        for (text, why) in [
            ("", "Vacío"),
            ("a las HH", "No sirve"),
            ("H.mm", "H 24 h"),
            ("HH:mm HH:mm HH:mm HH:mm HH:mm HH:mm HH:mm HH:mm", "Demasiado largo"),
        ] {
            s.formats.time_pattern = text.into();
            assert!(says(&s).starts_with(why), "{text}: {}", says(&s));
        }
    }

    #[test]
    fn workdays_can_be_any_days() {
        let row = entry("set.workdays").unwrap();
        let Control::Choice { labels, get, set } = row.control else {
            panic!("una lista")
        };
        assert_eq!(labels().len(), OWN_WORKDAYS + 1);
        let mut s = Settings::default();
        set(&mut s, OWN_WORKDAYS);
        assert_eq!(get(&s), OWN_WORKDAYS);
        assert_eq!(
            s.workdays,
            crate::locale::current().workdays | WORKDAYS_OWN,
            "empieza con los de ahora"
        );
        assert!(entry("set.workdays.days").unwrap().enabled(&s));
        // Los que se marcan uno a uno siguen en "Personalizado" aunque
        // coincidan con los de la lista, y sin ninguno valen los de Windows.
        s.workdays = WORKDAY_PRESETS[1] | WORKDAYS_OWN;
        assert_eq!(get(&s), OWN_WORKDAYS);
        s.workdays = WORKDAYS_OWN;
        assert_eq!((get(&s), s.format_overrides().workdays), (OWN_WORKDAYS, None));
        set(&mut s, 2);
        assert_eq!((get(&s), s.workdays), (2, WORKDAY_PRESETS[1]));
        // Una máscara de un archivo de antes que no está en la lista.
        s.workdays = 0b10;
        assert_eq!(get(&s), OWN_WORKDAYS);
    }
}
