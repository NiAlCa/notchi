//! Ajustes del usuario (sección 5.9 del diseño general y 5.5 del de ajustes):
//! un archivo JSON con valores por defecto para todo lo que falte, una
//! lectura tolerante (un valor imposible vuelve al de serie sin apartar el
//! archivo, D103) y un saneado que acota lo que esté fuera de rango, para que
//! un archivo editado a mano nunca rompa la app.

use crate::actions::{Actions, OpenPage};
use crate::closed_layout::{ClosedSettings, Piece};
use crate::counter::{clamp_hours, clean, Counter, Due, Entry};
use crate::datetime::LocalDateTime;
use crate::desktops::DesktopPrefs;
use crate::displays::{self, DisplayRef, Displays};
use crate::format_prefs::FormatPrefs;
use crate::glass_prefs::GlassPrefs;
use crate::limits::{Limit, Limits};
use crate::notify::Alerts;
use crate::players::PlayerRule;
use crate::pomodoro::{CyclePhase, PHASES_MAX, PHASE_MIN_MAX, ROUNDS_MAX};
use crate::resource_prefs::ResourcePrefs;
use crate::rusty_look::Parts;
use crate::shown_as::ShownAs;
use crate::skin::Skin;
use crate::todo::TaskOrder;
use crate::todo::{lenient, lenient_list};
use serde::{Deserialize, Serialize};

pub const SETTINGS_VERSION: u32 = 33;

/// Los ajustes de un cristal, campo a campo: lo que no se lee toma el de
/// serie del Esmerilado (`LIQUID = false`) o del Líquido (D133).
fn or_glass<'de, D: serde::Deserializer<'de>, const LIQUID: bool>(d: D) -> Result<GlassPrefs, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    let style = if LIQUID { Style::Liquid } else { Style::Frost };
    Ok(GlassPrefs::from_value(&v, style))
}

/// `$f` lee un grupo a mano desde su valor, con el `from_value` de su tipo: un
/// campo que no se puede leer toma el de serie de ese campo (no el del tipo) y
/// no hace falta otra copia de serde (D177).
macro_rules! by_hand {
    ($($f:ident: $t:ty),+ $(,)?) => {$(
        fn $f<'de, D: serde::Deserializer<'de>>(d: D) -> Result<$t, D::Error> {
            Ok(<$t>::from_value(&serde_json::Value::deserialize(d)?))
        }
    )+};
}

by_hand! {
    or_closed: ClosedSettings,
    or_actions: Actions,
    or_alerts: Alerts,
    or_skin: Skin,
    or_limits: Limits,
    or_formats: FormatPrefs,
    or_open_close: OpenClose,
    or_displays: Displays,
    or_desktops: DesktopPrefs,
    or_resources: ResourcePrefs,
    or_shown_as: ShownAs,
}

/// El `monitor` de hasta la v22 (D340).
fn or_monitor<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<DisplayRef>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(displays::v22_monitor(&v))
}

/// El `right_click` de la v9: solo importa si era `"NextMonitor"` (D135).
fn or_next_monitor<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v == "NextMonitor")
}

/// Los enums sencillos de los ajustes (`names!`) se leen por su nombre desde el
/// valor, no con una copia de serde por cada uno (D177, regla 30): lo que no se
/// conoce toma el de serie, como con `lenient`.
macro_rules! by_name {
    ($($t:ident),+ $(,)?) => {$(
        impl $t {
            pub const NAMED: &[$t] = &$t::ALL;
        }

        impl<'de> Deserialize<'de> for $t {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<$t, D::Error> {
                let v = serde_json::Value::deserialize(d)?;
                Ok($t::read(Some(&v)).unwrap_or_default())
            }
        }
    )+};
}

by_name!(
    HoverOpen,
    Style,
    TimeFormat,
    DateFormat,
    FirstWeekday,
    Units,
    TodoShow,
    TaskOrder,
    TodoLead,
    ShelfClick,
    MascotCharacter,
    ReduceMotion,
);

pub(crate) fn or_bool<'de, D: serde::Deserializer<'de>, const V: bool>(d: D) -> Result<bool, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_bool().unwrap_or(V))
}

fn or_u32<'de, D: serde::Deserializer<'de>, const V: u32>(d: D) -> Result<u32, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_u64().map(|n| n.min(u32::MAX as u64) as u32).unwrap_or(V))
}

fn or_string<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_str().unwrap_or_default().to_string())
}

/// Un nombre de fase sin saltos de línea ni caracteres de control, como
/// mucho los del máximo de seguridad de [`Limit::PhaseName`]; el límite
/// elegido lo aplica el campo, así bajarlo no corta los nombres que ya hay
/// (D187). Los espacios se quedan: se limpia en
/// cada tecla y si no, no se podría escribir "Descansa la vista"; los de los
/// lados se quitan al enseñarlo (`pomodoro::phase_name`).
fn clean_name(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(Limit::PhaseName.ceiling()).collect()
}

fn or_u8<'de, D: serde::Deserializer<'de>, const V: u8>(d: D) -> Result<u8, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_u64().map(|n| n.min(u8::MAX as u64) as u8).unwrap_or(V))
}

/// El idioma guardado: cualquier texto se conserva (una etiqueta de una
/// versión más nueva no se pierde al guardar); lo que no es texto, el inglés.
fn or_tag<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_str().map_or_else(|| "en".to_string(), str::to_string))
}

/// El idioma de un archivo de hasta la v6 como etiqueta: `"Es"` → `"es-ES"`,
/// `"En"` → `"en"`; lo demás no se toca.
fn legacy_language(old: &str) -> String {
    match old {
        "Es" => "es-ES".to_string(),
        "En" => "en".to_string(),
        other => other.to_string(),
    }
}

fn or_scale<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_f64().map(|n| n as f32).unwrap_or(1.0))
}

/// Un Pomodoro dentro de sus rangos, con los nombres limpios (el de ahora
/// y los preajustes propios).
fn clamp_pomodoro(p: &mut PomodoroSettings) {
    p.focus_min = p.focus_min.clamp(1, 120);
    p.short_min = p.short_min.clamp(1, 60);
    p.long_min = p.long_min.clamp(1, 60);
    p.long_every = p.long_every.min(8);
    for n in [&mut p.focus_name, &mut p.short_name, &mut p.long_name] {
        *n = clean_name(n);
    }
    p.phases.truncate(PHASES_MAX);
    for x in &mut p.phases {
        x.min = x.min.clamp(1, PHASE_MIN_MAX);
        x.name = clean_name(&x.name);
        // A medio escribir se queda; se pinta el de su tipo hasta que valga.
        if x.color.len() > 7 || !x.color.bytes().all(|b| b == b'#' || b.is_ascii_hexdigit()) {
            x.color.clear();
        }
    }
    p.by_phase &= !p.phases.is_empty();
    p.rounds = p.rounds.min(ROUNDS_MAX);
}

names! {
    /// Cuándo se abre el notch al pasar el puntero (spec de ajustes, 5.4).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum HoverOpen {
        Fast,
        #[default]
        Normal,
        Slow,
        /// Solo con un clic.
        ClickOnly,
        /// Lo que diga `hover_ms` (v10, D177).
        Custom,
    }
}

names! {
    /// Cuándo se cierra el notch al salir el puntero (v10, D177).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum HoverClose {
        Fast,
        /// 0,35 s, lo de siempre.
        #[default]
        Normal,
        Slow,
        /// Salir no lo cierra: un clic en el notch sin botón, la bandeja o un
        /// gesto.
        Never,
        /// Lo que diga `close_ms`.
        Custom,
    }
}

/// Lo más largo que se puede esperar a abrir o cerrar con "Personalizado".
pub const DELAY_MAX_MS: u32 = 2_000;

/// Cómo se abre y se cierra el notch, además de `hover` (v10, D177): los
/// retardos a medida, el cierre y la página al abrir. Se lee a mano, sin otra
/// copia de serde (regla 30).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct OpenClose {
    /// El retardo de abrir con `hover: Custom`, en ms.
    pub open_ms: u32,
    pub close: HoverClose,
    /// El retardo de cerrar con `close: Custom`, en ms.
    pub close_ms: u32,
    pub page: OpenPage,
}

impl Default for OpenClose {
    fn default() -> Self {
        OpenClose {
            open_ms: 120,
            close: HoverClose::Normal,
            close_ms: 350,
            page: OpenPage::Last,
        }
    }
}

impl OpenClose {
    /// Lectura tolerante (D103): lo que falta o no se conoce toma el de serie;
    /// los retardos se acotan a `DELAY_MAX_MS`.
    #[inline(never)]
    pub fn from_value(v: &serde_json::Value) -> OpenClose {
        let d = OpenClose::default();
        let ms = |k: &str, def: u32| v.get(k).and_then(|n| n.as_u64()).map_or(def, |n| n.min(DELAY_MAX_MS as u64) as u32);
        OpenClose {
            open_ms: ms("open_ms", d.open_ms),
            close: HoverClose::read(v.get("close")).unwrap_or(d.close),
            close_ms: ms("close_ms", d.close_ms),
            page: v.get("page").map_or(d.page, OpenPage::from_value),
        }
    }
}

names! {
    /// El estilo del notch (spec de ajustes, 7; los pinta el plan C).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum Style {
        #[default]
        Classic,
        Smoke,
        Frost,
        Liquid,
        Light,
    }
}

impl Style {
    /// El Esmerilado y el Líquido: los que copian lo de detrás (D113).
    pub fn is_glass(self) -> bool {
        matches!(self, Style::Frost | Style::Liquid)
    }
}

/// Las claves de las páginas, en su orden de serie (el de `PageKind::ALL` en
/// la app; un test lo vigila).
pub const PAGE_KEYS: [&str; 9] = [
    "music",
    "pomodoro",
    "water",
    "shelf",
    "todo",
    "devices",
    "clipboard",
    "desktops",
    "resources",
];

/// El orden en que el usuario quiere las páginas (D128): una permutación de
/// los índices de [`PAGE_KEYS`]. Se guarda como la lista de claves; una clave
/// que no se conoce se ignora y una página que falta va al final, en su
/// orden de serie (una página nueva aparece sola).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageOrder(pub [u8; PAGE_KEYS.len()]);

impl Default for PageOrder {
    fn default() -> Self {
        let mut a = [0u8; PAGE_KEYS.len()];
        for (i, v) in a.iter_mut().enumerate() {
            *v = i as u8;
        }
        PageOrder(a)
    }
}

impl PageOrder {
    pub fn from_keys<S: AsRef<str>>(keys: &[S]) -> PageOrder {
        let mut seen = Vec::with_capacity(PAGE_KEYS.len());
        for k in keys {
            if let Some(i) = PAGE_KEYS.iter().position(|p| *p == k.as_ref()) {
                if !seen.contains(&(i as u8)) {
                    seen.push(i as u8);
                }
            }
        }
        for i in 0..PAGE_KEYS.len() as u8 {
            if !seen.contains(&i) {
                seen.push(i);
            }
        }
        let mut a = [0u8; PAGE_KEYS.len()];
        a.copy_from_slice(&seen);
        PageOrder(a)
    }

    pub fn keys(&self) -> Vec<&'static str> {
        self.0.iter().map(|i| PAGE_KEYS[*i as usize]).collect()
    }

    /// Sube (`-1`) o baja (`+1`) la página que está en el puesto `slot`.
    pub fn shift(&mut self, slot: usize, by: isize) {
        let to = slot as isize + by;
        if slot < self.0.len() && (0..self.0.len() as isize).contains(&to) {
            self.0.swap(slot, to as usize);
        }
    }
}

impl Serialize for PageOrder {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.keys().serialize(s)
    }
}

impl<'de> Deserialize<'de> for PageOrder {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = serde_json::Value::deserialize(d)?;
        let keys: Vec<&str> = v
            .as_array()
            .map(|a| a.iter().filter_map(|x| x.as_str()).collect())
            .unwrap_or_default();
        Ok(PageOrder::from_keys(&keys))
    }
}

names! {
    /// Cómo se escribe la fecha del notch cerrado (D128).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum DateFormat {
        /// martes, 3 de noviembre.
        #[default]
        Full,
        /// mar 3 nov.
        Short,
        /// 3 de noviembre.
        DayMonth,
        /// 03/11/2026, la fecha corta de Windows.
        Numeric,
        /// Un patrón escrito a mano, para todas las fechas (`formats`, D195).
        Custom,
    }
}

names! {
    /// Cómo se escribe la hora (D128).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum TimeFormat {
        /// La de Windows (12 o 24 h, según la región).
        #[default]
        System,
        /// 22:45.
        H24,
        /// 10:45 p. m.
        H12,
        /// Un patrón escrito a mano (`formats`, D195).
        Custom,
    }
}

names! {
    /// El primer día de la semana del calendario (D173).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum FirstWeekday {
        /// El de Windows (Configuración regional).
        #[default]
        System,
        Monday,
        Sunday,
        Saturday,
        // Los demás, desde la v20 (D195).
        Tuesday,
        Wednesday,
        Thursday,
        Friday,
    }
}

names! {
    /// Las unidades del agua (D173).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum Units {
        /// Las de Windows (`LOCALE_IMEASURE`).
        #[default]
        System,
        /// ml y L.
        Metric,
        /// Onzas líquidas de EE. UU.
        Us,
        /// Onzas líquidas imperiales (v20, D195).
        Imperial,
        /// Tazas (v20, D195).
        Cups,
    }
}

/// Los días laborables que se pueden elegir en su lista, como máscara (bit
/// 0 = domingo): lunes a viernes, domingo a jueves, lunes a sábado y sábado
/// a jueves. 0 es "Sistema" (los de la región de Windows).
pub const WORKDAY_PRESETS: [u8; 4] = [0b011_1110, 0b001_1111, 0b111_1110, 0b101_1111];
/// El bit de `workdays` que dice "Personalizado": los días de debajo se eligen
/// uno a uno aunque coincidan con los de la lista (v20, D195).
pub const WORKDAYS_OWN: u8 = 0x80;

/// Las páginas encendidas y su orden.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PageToggles {
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub music: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub pomodoro: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub water: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub shelf: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub todo: bool,
    /// La página Dispositivos (v6): apagada de serie.
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub devices: bool,
    /// El historial del portapapeles (D142): encendida de serie.
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub clipboard: bool,
    /// Los escritorios virtuales (v25, D360): apagada de serie.
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub desktops: bool,
    /// Cómo va el PC (v26, D410): apagada de serie.
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub resources: bool,
    /// El orden de las páginas (D128).
    pub order: PageOrder,
}

impl Default for PageToggles {
    fn default() -> Self {
        Self {
            music: true,
            pomodoro: true,
            water: true,
            shelf: true,
            todo: true,
            devices: false,
            clipboard: true,
            desktops: false,
            resources: false,
            order: PageOrder::default(),
        }
    }
}

impl PageToggles {
    /// Cuántas páginas están encendidas: la última no se apaga desde
    /// ninguna fila de Configuración.
    pub fn enabled_count(&self) -> usize {
        self.flags().iter().filter(|v| **v).count()
    }

    /// Cuáles están encendidas, en el orden de [`PAGE_KEYS`].
    pub fn flags(&self) -> [bool; PAGE_KEYS.len()] {
        [
            self.music,
            self.pomodoro,
            self.water,
            self.shelf,
            self.todo,
            self.devices,
            self.clipboard,
            self.desktops,
            self.resources,
        ]
    }
}

/// El umbral del aviso de batería baja, en %.
pub const LOW_THRESHOLD_RANGE: (u8, u8) = (5, 50);
/// Los dispositivos ocultos que se leen de `settings.json`, como mucho.
pub const HIDDEN_MAX: usize = 200;

/// La batería de los dispositivos (spec de dispositivos, 6.3 y 7.1).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeviceSettings {
    /// Arranca los servicios que preguntan a los dispositivos.
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub enabled: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub in_bar: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub low_alert: bool,
    #[serde(deserialize_with = "or_u8::<_, 15>")]
    pub low_threshold: u8,
    /// Los `DeviceId` que el usuario ocultó.
    #[serde(deserialize_with = "lenient")]
    pub hidden: Vec<String>,
}

impl Default for DeviceSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            in_bar: true,
            low_alert: true,
            low_threshold: 15,
            hidden: Vec::new(),
        }
    }
}

/// Los avisos del sistema encendidos.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NoticeToggles {
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub charger: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub headphones: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub network: bool,
}

impl Default for NoticeToggles {
    fn default() -> Self {
        Self {
            charger: true,
            headphones: true,
            network: true,
        }
    }
}

/// Los HUDs encendidos.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HudToggles {
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub volume: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub brightness: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub caps_lock: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub language: bool,
}

impl Default for HudToggles {
    fn default() -> Self {
        Self {
            volume: true,
            brightness: true,
            caps_lock: true,
            language: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PomodoroSettings {
    #[serde(deserialize_with = "or_u32::<_, 25>")]
    pub focus_min: u32,
    #[serde(deserialize_with = "or_u32::<_, 5>")]
    pub short_min: u32,
    #[serde(deserialize_with = "or_u32::<_, 15>")]
    pub long_min: u32,
    /// Los descansos empiezan solos.
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub auto_breaks: bool,
    /// El notch se abre 3 s al terminar una fase (D47).
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub open_on_end: bool,
    /// Hasta la v10, si sonaba el fin de fase: se lee una vez para pasarlo a
    /// `alerts` y ya no se escribe (D179).
    #[serde(deserialize_with = "or_bool::<_, true>", skip_serializing)]
    pub sound: bool,
    /// Un descanso largo tras tantas concentraciones; 0 = nunca.
    #[serde(deserialize_with = "or_u32::<_, 4>")]
    pub long_every: u32,
    /// La concentración empieza sola al acabar el descanso.
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub auto_focus: bool,
    /// La concentración empieza al arrancar Notchi (que arranca con Windows).
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub start_on_launch: bool,
    /// Los nombres de las fases; vacío = el de siempre
    /// (`notchi_core::pomodoro::phase_name`).
    #[serde(deserialize_with = "or_string")]
    pub focus_name: String,
    #[serde(deserialize_with = "or_string")]
    pub short_name: String,
    #[serde(deserialize_with = "or_string")]
    pub long_name: String,
    /// El ciclo es la lista `phases` y no los campos de arriba (v18, D189).
    /// Apagado, la lista se conserva.
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub by_phase: bool,
    #[serde(deserialize_with = "lenient_list")]
    pub phases: Vec<CyclePhase>,
    /// Las veces que se repite el ciclo; 0 = sin fin.
    #[serde(deserialize_with = "or_u32::<_, 0>")]
    pub rounds: u32,
}

impl Default for PomodoroSettings {
    fn default() -> Self {
        Self {
            focus_min: 25,
            short_min: 5,
            long_min: 15,
            auto_breaks: true,
            open_on_end: true,
            sound: true,
            long_every: 4,
            auto_focus: false,
            start_on_launch: false,
            focus_name: String::new(),
            short_name: String::new(),
            long_name: String::new(),
            by_phase: false,
            phases: Vec::new(),
            rounds: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WaterSettings {
    #[serde(deserialize_with = "or_u32::<_, 1500>")]
    pub goal_ml: u32,
    #[serde(deserialize_with = "or_u32::<_, 250>")]
    pub sip_ml: u32,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub reminders: bool,
    #[serde(deserialize_with = "or_u32::<_, 60>")]
    pub every_min: u32,
    #[serde(deserialize_with = "or_u8::<_, 9>")]
    pub from_hour: u8,
    #[serde(deserialize_with = "or_u8::<_, 18>")]
    pub to_hour: u8,
    /// Hasta dos tamaños de trago más, cada uno con su botón en la página
    /// (v13, D181); 0 = sin botón.
    #[serde(deserialize_with = "or_u32::<_, 0>")]
    pub sip2_ml: u32,
    #[serde(deserialize_with = "or_u32::<_, 0>")]
    pub sip3_ml: u32,
    /// Los días de los recordatorios, como máscara (bit 0 = domingo); 0 =
    /// todos (v19, D194).
    #[serde(deserialize_with = "or_u8::<_, 0>")]
    pub days: u8,
    /// El texto del recordatorio; vacío, el de siempre (v19, D194).
    #[serde(deserialize_with = "or_string")]
    pub text: String,
}

impl WaterSettings {
    /// Los tamaños de trago con botón: el de siempre y los otros que haya.
    pub fn sips(&self) -> Vec<u32> {
        [self.sip_ml, self.sip2_ml, self.sip3_ml].into_iter().filter(|n| *n > 0).collect()
    }
}

/// Un tamaño de trago de más: 0 (sin botón) o entre 50 ml y 1 L.
fn extra_sip(ml: u32) -> u32 {
    if ml == 0 {
        0
    } else {
        ml.clamp(50, 1_000)
    }
}

impl Default for WaterSettings {
    fn default() -> Self {
        Self {
            goal_ml: 1500,
            sip_ml: 250,
            reminders: true,
            every_min: 60,
            from_hour: 9,
            to_hour: 18,
            sip2_ml: 0,
            sip3_ml: 0,
            days: 0,
            text: String::new(),
        }
    }
}

names! {
    /// Lo que enseña la página Tareas (v13, D181).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum TodoShow {
        /// Lo de hoy, sin las atrasadas.
        Today,
        /// Las atrasadas y lo de hoy (lo de siempre).
        #[default]
        TodayOverdue,
        /// Las atrasadas, lo de hoy y las abiertas de los seis días siguientes.
        Week,
    }
}

names! {
    /// Cuánto antes de su hora avisa una tarea (v13, D181).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum TodoLead {
        /// A la hora (lo de siempre).
        #[default]
        AtTime,
        Min5,
        Min10,
        Min15,
        Min30,
        /// Lo que diga `lead_min`.
        Custom,
    }
}

/// Lo más que puede avisar antes una tarea: un día.
pub const LEAD_MAX_MIN: u32 = 1_440;

/// Los avisos "Time's up" y la página Tareas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TodoSettings {
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub alerts: bool,
    #[serde(deserialize_with = "or_u32::<_, 10>")]
    pub snooze_min: u32,
    pub show: TodoShow,
    /// En qué orden salen, en la página y en el planificador (v17, D188).
    pub order: TaskOrder,
    /// La lista de las tareas nuevas, por su id en `data.json`; 0 o una que
    /// ya no existe, la primera.
    #[serde(deserialize_with = "or_u32::<_, 0>")]
    pub default_list: u32,
    pub lead: TodoLead,
    /// Los minutos de "Personalizado": 1 ..= `LEAD_MAX_MIN`.
    #[serde(deserialize_with = "or_u32::<_, 20>")]
    pub lead_min: u32,
}

impl Default for TodoSettings {
    fn default() -> Self {
        Self {
            alerts: true,
            snooze_min: 10,
            show: TodoShow::TodayOverdue,
            order: TaskOrder::Time,
            default_list: 0,
            lead: TodoLead::AtTime,
            lead_min: 20,
        }
    }
}

impl TodoSettings {
    /// Cuántos minutos antes de su hora avisa una tarea.
    pub fn lead_minutes(&self) -> u32 {
        match self.lead {
            TodoLead::AtTime => 0,
            TodoLead::Min5 => 5,
            TodoLead::Min10 => 10,
            TodoLead::Min15 => 15,
            TodoLead::Min30 => 30,
            TodoLead::Custom => self.lead_min,
        }
    }
}

names! {
    /// Qué hace un clic en una tarjeta del Estante (v13, D181).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum ShelfClick {
        /// La abre con su programa (lo de siempre).
        #[default]
        Open,
        /// Abre su carpeta con ella elegida.
        Reveal,
    }
}

names! {
    /// El ritmo de la mascota hasta que se duerme (v13, D181).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum MascotCharacter {
        Calm,
        /// La de siempre.
        #[default]
        Normal,
        Restless,
    }
}

impl MascotCharacter {
    /// (segundos mínimos entre parpadeos, margen en ms, uno de cada cuántos
    /// mira a un lado).
    pub fn rhythm(self) -> (f64, u32, u32) {
        match self {
            MascotCharacter::Calm => (7.0, 3_000, 6),
            MascotCharacter::Normal => (4.0, 2_000, 3),
            MascotCharacter::Restless => (2.0, 1_500, 2),
        }
    }
}

names! {
    /// Reducir el movimiento (v13, D181).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum ReduceMotion {
        /// Como "Efectos de animación" de Windows.
        System,
        On,
        /// Lo de siempre (y de serie hasta la fase 9).
        #[default]
        Off,
    }
}

impl ReduceMotion {
    /// Si el movimiento va reducido, con las animaciones de Windows
    /// encendidas o no.
    pub fn calm(self, windows_animations: bool) -> bool {
        match self {
            ReduceMotion::System => !windows_animations,
            ReduceMotion::On => true,
            ReduceMotion::Off => false,
        }
    }
}

/// Lo que se apaga con el portátil desenchufado (v13, D181). De serie, solo
/// los recursos del PC en el notch cerrado (v26).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BatterySaver {
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub glass: bool,
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub equalizer: bool,
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub mascot: bool,
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub devices: bool,
    /// Las piezas de recursos y "Seguir midiendo" (D477); la página se abre a
    /// mano y no cuenta.
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub resources: bool,
}

impl Default for BatterySaver {
    fn default() -> Self {
        Self {
            resources: true,
            ..Self::NOTHING
        }
    }
}

impl BatterySaver {
    const NOTHING: BatterySaver = BatterySaver {
        glass: false,
        equalizer: false,
        mascot: false,
        devices: false,
        resources: false,
    };
}

/// Si el PC va con batería: la tiene y el cargador no está enchufado.
pub fn on_battery(has_battery: bool, ac_online: bool) -> bool {
    has_battery && !ac_online
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
// Una clave que falta en un archivo que ya existe toma lo de siempre, no lo
// de serie de una instalación nueva (D182).
#[serde(default = "Settings::legacy")]
pub struct Settings {
    pub settings_version: u32,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub autostart: bool,
    /// El usuario ya contestó si Notchi arranca con Windows (D510): como
    /// complemento de Rusty Files se le pregunta una vez en el notch.
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub autostart_asked: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub mascot: bool,
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub minimal: bool,
    /// Escala del notch sobre la de Windows: 0.8 ..= 1.6.
    #[serde(deserialize_with = "or_scale")]
    pub scale: f32,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub hide_fullscreen: bool,
    /// El notch fuera de capturas, grabaciones y pantallas compartidas, con
    /// cualquier estilo (v3, D117). Apagado de serie; solo lo enciende el
    /// usuario (D221).
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub hide_in_capture: bool,
    /// Como complemento, el notch y las ventanas siguen el aspecto de Rusty
    /// Files (D157, D380): puesto en una instalación nueva hecha desde Rusty
    /// Files, apagado en las demás (D388). Los ajustes propios del estilo y del
    /// cristal se guardan sin usarse.
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub follow_rusty_skin: bool,
    /// Lo que se sigue de Rusty Files y se puede apagar por separado (v24,
    /// D382).
    #[serde(deserialize_with = "lenient")]
    pub rusty: Parts,
    /// En qué pantallas sale el notch y en cuáles los avisos (v23, D340).
    #[serde(deserialize_with = "or_displays")]
    pub displays: Displays,
    /// Hasta la v22, la única pantalla del notch si no era la principal: se
    /// lee una vez para pasarla a `displays` y ya no se escribe.
    #[serde(rename = "monitor", deserialize_with = "or_monitor", skip_serializing)]
    pub v22_monitor: Option<DisplayRef>,
    /// La página Escritorios: dónde sale y si dice los títulos (v25, D360).
    #[serde(deserialize_with = "or_desktops")]
    pub desktops: DesktopPrefs,
    /// La página "Recursos del sistema": qué enseña y cada cuánto lo mide
    /// (v26, D410).
    #[serde(deserialize_with = "or_resources")]
    pub resources: ResourcePrefs,
    #[serde(deserialize_with = "lenient")]
    pub pomodoro: PomodoroSettings,
    #[serde(deserialize_with = "lenient")]
    pub water: WaterSettings,
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub lyrics_mode: bool,
    /// Un título de canción que no cabe se desplaza una vez (v22, D248).
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub scroll_titles: bool,
    #[serde(default, deserialize_with = "lenient")]
    pub visualizer: crate::equalizer::Visualizer,
    /// Pulsar lo que suena trae delante la ventana de su app (v28, D526).
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub song_opens_app: bool,
    /// Al ir a lo que suena, cambiar a la pestaña del navegador (v28, D527);
    /// cuenta con [`Settings::goes_to_tab`].
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub song_opens_tab: bool,
    /// Los reproductores con algo elegido: el preferido y los que no cuentan
    /// (v29, D531).
    #[serde(deserialize_with = "lenient_list")]
    pub players: Vec<PlayerRule>,
    /// El idioma elegido, como etiqueta BCP 47 (`"es-ES"`, v7; D172). Hasta
    /// la v6 era `"En"` o `"Es"` (`sanitized` lo pasa a etiqueta). Una
    /// etiqueta que esta versión no tiene se guarda tal cual y cuenta como
    /// "Sistema" (`i18n::chosen`).
    #[serde(deserialize_with = "or_tag")]
    pub language: String,
    /// El usuario eligió el idioma; si no, se toma el de Windows (plan B).
    /// Un `language` de la versión 1 lo escribió el valor de serie (D103).
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub language_chosen: bool,
    #[serde(deserialize_with = "lenient")]
    pub pages: PageToggles,
    #[serde(deserialize_with = "lenient")]
    pub notices: NoticeToggles,
    #[serde(deserialize_with = "lenient")]
    pub huds: HudToggles,
    /// Los avisos a medida: sonido, duración y No molestar (v11, D179).
    #[serde(deserialize_with = "or_alerts")]
    pub alerts: Alerts,
    pub hover: HoverOpen,
    /// Los retardos a medida, el cierre y la página al abrir (v10, D177).
    #[serde(deserialize_with = "or_open_close")]
    pub open_close: OpenClose,
    /// El notch cerrado se eleva un poco bajo el puntero (A4).
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub lift_on_hover: bool,
    /// La acción de cada gesto (v10, D177).
    #[serde(deserialize_with = "or_actions")]
    pub actions: Actions,
    /// Hasta la v9, si el clic derecho era `"NextMonitor"` (D135): se lee una
    /// vez para pasarlo a `actions` y ya no se escribe.
    #[serde(rename = "right_click", deserialize_with = "or_next_monitor", skip_serializing)]
    pub v9_next_monitor: bool,
    /// Segundos sin entrada hasta la mascota (`MASCOT_AFTER_OPTIONS`).
    #[serde(deserialize_with = "or_u32::<_, 90>")]
    pub mascot_after_s: u32,
    /// Pedir letras a LRCLIB (la única conexión de la app).
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub lyrics_online: bool,
    /// El notch cerrado a medida (v9, D175): las tres ranuras, el ancho y
    /// "Comportamiento predeterminado".
    #[serde(deserialize_with = "or_closed")]
    pub closed: ClosedSettings,
    /// Hasta la v8, el ecualizador, la miniatura del vídeo (D161) y la fecha
    /// completa (D126) del notch cerrado: se leen una vez para migrarlos a
    /// `closed` y ya no se escriben.
    #[serde(rename = "equalizer", deserialize_with = "or_bool::<_, true>", skip_serializing)]
    pub v8_equalizer: bool,
    #[serde(rename = "video_thumb", deserialize_with = "or_bool::<_, true>", skip_serializing)]
    pub v8_video_thumb: bool,
    #[serde(rename = "clock_date", deserialize_with = "or_bool::<_, false>", skip_serializing)]
    pub v8_clock_date: bool,
    /// Cómo se escribe la hora (D128).
    pub time_format: TimeFormat,
    /// Cómo se escribe la fecha del notch cerrado (D128).
    pub date_format: DateFormat,
    /// El primer día de la semana (v8, D173).
    pub first_weekday: FirstWeekday,
    /// Los días laborables, como máscara (bit 0 = domingo); 0 = los de la
    /// región de Windows (v8, D173). Deciden las tareas "Días laborables". El
    /// bit 7 es [`WORKDAYS_OWN`].
    #[serde(deserialize_with = "or_u8::<_, 0>")]
    pub workdays: u8,
    /// Las unidades del agua (v8, D173); `data.json` sigue en ml.
    pub units: Units,
    /// Los demás formatos: la región, los patrones, el calendario, los números
    /// y las medidas (v20, D195).
    #[serde(deserialize_with = "or_formats")]
    pub formats: FormatPrefs,
    #[serde(deserialize_with = "lenient")]
    pub todo: TodoSettings,
    pub style: Style,
    /// Los ajustes de cada cristal (v5, D133): cada uno los suyos.
    #[serde(deserialize_with = "or_glass::<_, false>")]
    pub frost_glass: GlassPrefs,
    #[serde(deserialize_with = "or_glass::<_, true>")]
    pub liquid_glass: GlassPrefs,
    /// Lo que el usuario cambió sobre el estilo: fondo, tinta, borde,
    /// acentos y forma (v12, D180). De serie no cambia nada.
    #[serde(deserialize_with = "or_skin")]
    pub skin: Skin,
    /// La batería de los dispositivos inalámbricos (v6).
    #[serde(deserialize_with = "lenient")]
    pub devices: DeviceSettings,
    /// Guardar el historial del portapapeles en `clipboard.json` (D142);
    /// de serie solo vive en memoria.
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub keep_clipboard: bool,
    /// Los preajustes propios del Pomodoro, como mucho
    /// `pomodoro::PRESETS_MAX` (v13, D181).
    #[serde(deserialize_with = "lenient_list")]
    pub pomodoro_presets: Vec<PomodoroSettings>,
    /// Los contadores del usuario; el Agua va en `water` (v19, D194).
    #[serde(deserialize_with = "lenient_list")]
    pub counters: Vec<Counter>,
    pub shelf_click: ShelfClick,
    pub mascot_character: MascotCharacter,
    pub reduce_motion: ReduceMotion,
    #[serde(deserialize_with = "lenient")]
    pub battery_saver: BatterySaver,
    /// La bienvenida ya se abrió alguna vez (v14, D182). Sin la clave, no:
    /// el archivo es de antes de que la hubiera, y le sale tras las
    /// novedades, no al arrancar (D320).
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub welcome_done: bool,
    /// El último aspecto de serie que se le ofreció (`welcome::LOOK_VERSION`;
    /// v14, D182).
    #[serde(deserialize_with = "or_u32::<_, 0>")]
    pub look_offered: u32,
    /// La última versión cuyas novedades se dieron por vistas, "0.3.0"; vacía
    /// si no hay dato, y entonces cuenta como anterior a todas (v21, D200).
    #[serde(deserialize_with = "or_string")]
    pub news_seen: String,
    /// "Mostrar las novedades al actualizar" (v21, D200).
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub news_on_update: bool,
    /// El interruptor general de las reglas (v15, D186). Las reglas van en su
    /// archivo (`rules`).
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub rules: bool,
    /// Las reglas que abren algo y el usuario dio por buenas viendo lo que
    /// abren: su texto entero (`rules::Rule::text`; v15, D186).
    #[serde(deserialize_with = "lenient")]
    pub rules_ok: Vec<String>,
    /// Cuánto cabe en el Estante, el portapapeles y Tareas (v16, D187).
    #[serde(deserialize_with = "or_limits")]
    pub limits: Limits,
    /// Cómo se escribe cada cosa del HUD, los avisos y las páginas (v31,
    /// D540). De serie, todo como siempre.
    #[serde(deserialize_with = "or_shown_as")]
    pub shown_as: ShownAs,
}

impl Default for Settings {
    /// Los valores de serie: una instalación nueva y "Restablecer" (D182).
    /// Lo que el propietario elija se cambia aquí, encima de `legacy()`, y
    /// solo aquí (los `Default` de los tipos de dentro son los de siempre);
    /// con ello sube `welcome::LOOK_VERSION`. Como complemento se sigue el
    /// aspecto de Rusty Files (D381, D388); eso no lo sube: quien ya tenía
    /// Notchi se entera por las novedades.
    fn default() -> Self {
        Self {
            follow_rusty_skin: crate::addon::running(),
            ..Self::legacy()
        }
    }
}

impl Settings {
    /// Lo que valía cada ajuste antes de elegir los de serie: con esto se
    /// rellena lo que falta en un `settings.json` que ya existe, así nadie ve
    /// cambiar su notch al actualizar (D182). No se toca.
    pub fn legacy() -> Self {
        Self {
            settings_version: SETTINGS_VERSION,
            autostart: true,
            mascot: true,
            minimal: false,
            scale: 1.0,
            hide_fullscreen: true,
            hide_in_capture: false,
            follow_rusty_skin: false,
            rusty: Parts::default(),
            displays: Displays::default(),
            v22_monitor: None,
            desktops: DesktopPrefs::default(),
            resources: ResourcePrefs::default(),
            pomodoro: PomodoroSettings::default(),
            water: WaterSettings::default(),
            lyrics_mode: false,
            scroll_titles: false,
            visualizer: Default::default(),
            song_opens_app: true,
            song_opens_tab: true,
            players: Vec::new(),
            language: "en".to_string(),
            language_chosen: false,
            autostart_asked: false,
            pages: PageToggles::default(),
            notices: NoticeToggles::default(),
            huds: HudToggles::default(),
            alerts: Alerts::default(),
            hover: HoverOpen::Normal,
            open_close: OpenClose::default(),
            lift_on_hover: true,
            actions: Actions::default(),
            v9_next_monitor: false,
            mascot_after_s: 90,
            lyrics_online: true,
            closed: ClosedSettings::default(),
            v8_equalizer: true,
            v8_video_thumb: true,
            v8_clock_date: false,
            time_format: TimeFormat::System,
            date_format: DateFormat::Full,
            first_weekday: FirstWeekday::System,
            workdays: 0,
            units: Units::System,
            formats: FormatPrefs::default(),
            todo: TodoSettings::default(),
            style: Style::Classic,
            frost_glass: GlassPrefs::defaults(Style::Frost),
            liquid_glass: GlassPrefs::defaults(Style::Liquid),
            skin: Skin::default(),
            devices: DeviceSettings::default(),
            keep_clipboard: false,
            pomodoro_presets: Vec::new(),
            counters: Vec::new(),
            shelf_click: ShelfClick::Open,
            mascot_character: MascotCharacter::Normal,
            reduce_motion: ReduceMotion::Off,
            battery_saver: BatterySaver::default(),
            welcome_done: false,
            look_offered: 0,
            news_seen: String::new(),
            news_on_update: true,
            rules: true,
            rules_ok: Vec::new(),
            limits: Limits::default(),
            shown_as: ShownAs::default(),
        }
    }
}

pub const SCALE_MIN: f32 = 0.8;
pub const SCALE_MAX: f32 = 1.6;
/// Los tiempos hasta la mascota que se pueden elegir (spec de ajustes, 5.3).
pub const MASCOT_AFTER_OPTIONS: [u32; 4] = [30, 60, 90, 180];

/// Qué servicios tienen que estar en marcha con estos ajustes (spec de
/// ajustes, 5.4; D104): lo apagado no gasta.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ServiceNeeds {
    /// Las sesiones multimedia: la página Música o una pieza del notch
    /// cerrado que mira lo que suena (D175).
    pub media: bool,
    /// El volumen maestro (Core Audio): el HUD de volumen o la página Música
    /// (su control de volumen) (O29).
    pub audio: bool,
    /// Pedir letras a LRCLIB.
    pub lyrics: bool,
    /// Los vigilantes Bluetooth del aviso de auriculares.
    pub bluetooth: bool,
    /// El aviso de Internet.
    pub network: bool,
    /// El hilo WMI del HUD de brillo.
    pub brightness: bool,
    /// El gancho de teclado de Bloq Mayús e idioma.
    pub keys: bool,
    /// Los servicios de batería de dispositivos (HID, mandos).
    pub devices: bool,
    /// El oyente del portapapeles (`AddClipboardFormatListener`, D142).
    pub clipboard: bool,
    /// El vigilante del aspecto de Rusty Files (`look.json`, D383): solo como
    /// complemento y siguiéndolo.
    pub look: bool,
}

impl ServiceNeeds {
    /// Lo que piden los dos.
    pub fn or(self, o: ServiceNeeds) -> ServiceNeeds {
        ServiceNeeds {
            media: self.media || o.media,
            audio: self.audio || o.audio,
            lyrics: self.lyrics || o.lyrics,
            bluetooth: self.bluetooth || o.bluetooth,
            network: self.network || o.network,
            brightness: self.brightness || o.brightness,
            keys: self.keys || o.keys,
            devices: self.devices || o.devices,
            clipboard: self.clipboard || o.clipboard,
            look: self.look || o.look,
        }
    }
}

pub fn needs(s: &Settings) -> ServiceNeeds {
    ServiceNeeds {
        media: s.pages.music || s.closed.watches_media() || s.actions.watches_media() || s.alerts.song,
        audio: s.visualizer.reactive || s.huds.volume || s.pages.music || s.actions.uses_volume(),
        lyrics: s.pages.music && s.lyrics_online,
        bluetooth: s.notices.headphones || s.devices.enabled,
        network: s.notices.network,
        brightness: s.huds.brightness,
        keys: s.huds.caps_lock || s.huds.language,
        devices: s.devices.enabled,
        clipboard: s.pages.clipboard,
        look: s.follows_rusty(),
    }
}

impl Settings {
    /// Si se eligió seguir a Rusty Files y Notchi es su complemento. Suelto,
    /// la opción no hace nada (D157, D388).
    pub fn chose_rusty(&self) -> bool {
        self.follow_rusty_skin && crate::addon::running()
    }

    /// Si se sigue algo de Rusty Files: elegido y con alguna parte encendida
    /// de las que se ven (D482).
    pub fn follows_rusty(&self) -> bool {
        self.chose_rusty() && self.rusty.any(crate::addon::look_known())
    }

    /// Tras un cambio del usuario que deja de seguirlo (`followed`, si antes se
    /// seguía): apaga también las partes que no se ven, o su letra y su tamaño
    /// entrarían sin pedirlos al actualizar Rusty Files (D482).
    pub fn drop_hidden_parts(&mut self, followed: bool) {
        if followed && self.chose_rusty() && !self.follows_rusty() {
            (self.rusty.font, self.rusty.text_size) = (false, false);
        }
    }

    /// Si el fondo del notch es el de Rusty Files. Si no, mandan el estilo, el
    /// cristal y la skin del usuario (D481).
    pub fn follows_rusty_material(&self) -> bool {
        self.chose_rusty() && self.rusty.material
    }

    /// Si el énfasis es el de Rusty Files.
    pub fn follows_rusty_accent(&self) -> bool {
        self.chose_rusty() && self.rusty.accent
    }

    /// Vuelve al fondo de Rusty Files: su baldosa.
    pub fn choose_rusty(&mut self) {
        self.follow_rusty_skin = true;
        self.rusty.material = true;
    }

    /// Elige un estilo de Notchi. De Rusty Files se deja de seguir solo el
    /// material: el énfasis, la letra y el tamaño siguen como estaban.
    pub fn choose_own_style(&mut self, style: Style) {
        let followed = self.follows_rusty();
        if self.follow_rusty_skin {
            self.rusty.material = false;
        }
        self.drop_hidden_parts(followed);
        self.choose_style(style);
    }

    /// Elige el estilo del notch, y nada más: si sale en las capturas lo
    /// decide el usuario, con cualquiera (D221).
    pub fn choose_style(&mut self, style: Style) {
        self.style = style;
    }

    /// Los ajustes del cristal de `style`, si es de cristal.
    pub fn glass_prefs(&self, style: Style) -> Option<&GlassPrefs> {
        match style {
            Style::Frost => Some(&self.frost_glass),
            Style::Liquid => Some(&self.liquid_glass),
            Style::Classic | Style::Smoke | Style::Light => None,
        }
    }

    pub fn glass_prefs_mut(&mut self, style: Style) -> Option<&mut GlassPrefs> {
        match style {
            Style::Frost => Some(&mut self.frost_glass),
            Style::Liquid => Some(&mut self.liquid_glass),
            Style::Classic | Style::Smoke | Style::Light => None,
        }
    }

    /// Lo que espera el puntero dentro antes de abrir, o `None` si no lo abre.
    pub fn open_delay_s(&self) -> Option<f64> {
        match self.hover {
            HoverOpen::Fast => Some(0.06),
            HoverOpen::Normal => Some(0.12),
            HoverOpen::Slow => Some(0.30),
            HoverOpen::ClickOnly => None,
            HoverOpen::Custom => Some(self.open_close.open_ms as f64 / 1000.0),
        }
    }

    /// Lo que espera fuera antes de cerrar, o `None` si salir no lo cierra.
    pub fn close_delay_s(&self) -> Option<f64> {
        match self.open_close.close {
            HoverClose::Fast => Some(0.15),
            HoverClose::Normal => Some(0.35),
            HoverClose::Slow => Some(0.8),
            HoverClose::Never => None,
            HoverClose::Custom => Some(self.open_close.close_ms as f64 / 1000.0),
        }
    }

    /// Lo que el usuario fijó de los formatos, para `Formats::with_overrides`
    /// (D173): "Sistema" no pisa nada.
    pub fn format_overrides(&self) -> crate::locale::Overrides {
        crate::format_prefs::overrides(self)
    }

    /// El archivo lo escribió una versión más nueva de la app: se puede leer
    /// (serde ignora lo que no conoce) pero no debe sobrescribirse.
    pub fn from_a_newer_version(&self) -> bool {
        self.settings_version > SETTINGS_VERSION
    }

    /// Lo que el ahorro con batería apaga ahora: lo marcado si el PC va con
    /// batería; si no, nada (D181).
    pub fn saver_now(&self, on_battery: bool) -> BatterySaver {
        if on_battery {
            self.battery_saver
        } else {
            BatterySaver::NOTHING
        }
    }

    /// Si pasar a batería, o dejarla, cambia algo con estos ajustes.
    pub fn saver_matters(&self) -> bool {
        let s = &self.battery_saver;
        let measures = self.closed.measures() || self.pages.resources && self.resources.keep_measuring;
        s.glass || s.equalizer || s.mascot || s.devices || s.resources && measures
    }

    /// El notch cerrado con el ahorro con batería: sin el ecualizador ni los
    /// recursos del PC, si toca apagarlos.
    pub fn closed_live(&self, on_battery: bool) -> ClosedSettings {
        let off = self.saver_now(on_battery);
        let mut c = self.closed;
        if off.equalizer {
            c = c.without_equalizer();
        }
        if off.resources {
            c = c.without_resources();
        }
        c
    }

    /// La página de recursos, para saber qué se mide: con el ahorro con batería
    /// no se sigue midiendo con ella cerrada (D477).
    pub fn resources_page(&self, on_battery: bool) -> crate::resources::Page<'_> {
        let mut page = self.resources.page(self.pages.resources);
        page.keep_measuring &= !self.saver_now(on_battery).resources;
        page
    }

    /// Los ajustes con los que corre la app ahora: los guardados menos lo
    /// que apaga el ahorro con batería. Nunca se guardan (D181).
    pub fn live(&self, on_battery: bool) -> Settings {
        let off = self.saver_now(on_battery);
        let mut s = self.clone();
        s.closed = self.closed_live(on_battery);
        s.mascot &= !off.mascot;
        s.devices.enabled &= !off.devices;
        s.resources.keep_measuring &= !off.resources;
        s
    }

    /// El color `c` de la app como se ve con la skin de ahora: las muestras de
    /// Configuración.
    #[inline(never)]
    pub fn shown_color(&self, c: crate::geom::Color) -> crate::geom::Color {
        self.skin.params(self.style, None).accents.apply(c)
    }

    /// Si al ir a lo que suena se cambia a su pestaña: es una parte de "Ir a
    /// su aplicación al pulsar la canción" y se apaga con él (D532).
    pub fn goes_to_tab(&self) -> bool {
        self.song_opens_app && self.song_opens_tab
    }

    /// Los contadores que se ven y avisan: el Agua si no se apagó su página
    /// (D105) y los del usuario, en su orden.
    #[inline(never)]
    pub fn counter_ids(&self) -> Vec<u32> {
        let water = self.pages.water.then_some(crate::counter::WATER);
        water.into_iter().chain(self.counters.iter().map(|c| c.id)).collect()
    }

    /// Si hay alguna página que abrir: una de las de siempre o la de un
    /// contador.
    #[inline(never)]
    pub fn some_page(&self) -> bool {
        self.pages.enabled_count() > 0 || !self.counters.is_empty()
    }

    /// Los que van en la página de los contadores: los que no tienen una suya.
    #[inline(never)]
    pub fn shared_counters(&self) -> Vec<u32> {
        let own = |id: &u32| self.counters.iter().any(|c| c.id == *id && c.own_page);
        self.counter_ids().into_iter().filter(|id| !own(id)).collect()
    }

    /// El contador `id`, si existe; el Agua, siempre.
    #[inline(never)]
    pub fn counter(&self, id: u32) -> Option<Counter> {
        if id == crate::counter::WATER {
            return Some(Counter::water(&self.water));
        }
        self.counters.iter().find(|c| c.id == id).cloned()
    }

    /// Si el contador `id` se ve y tiene los recordatorios encendidos: el Agua
    /// sin su página, no (D105).
    pub fn reminding(&self, id: u32) -> bool {
        if id == crate::counter::WATER {
            return self.pages.water && self.water.reminders;
        }
        self.counters.iter().any(|c| c.id == id && c.remind.on)
    }

    /// Si toca recordar el contador `id`, según `due` (`reminder_due` al
    /// vencer, `reminder_still_wanted` al cerrarse el notch).
    #[inline(never)]
    pub fn reminder(&self, id: u32, now: &LocalDateTime, entries: &[Entry], last: Option<LocalDateTime>, due: Due) -> bool {
        self.reminding(id) && self.counter(id).is_some_and(|c| due(now, entries, last, &c))
    }

    /// Si algún contador de los que se ven recuerda.
    pub fn reminds(&self) -> bool {
        self.reminding(crate::counter::WATER) || self.counters.iter().any(|c| c.remind.on)
    }

    /// Cómo se escriben los recursos: las filas de su página y las piezas del
    /// notch cerrado.
    pub fn resource_units(&self) -> crate::resources::Units {
        use crate::shown_as::Thing::*;
        let how = |t| self.shown_as.get(t) as u8;
        crate::resources::Units {
            rows: crate::resources::RowLook {
                memory: how(MemoryRow),
                space: how(SpaceRow),
                network: how(NetworkRow),
                bare: how(ResourceDetail) == 1,
                short: how(ResourceName) == 1,
            },
            pieces: self.closed.formats.resources(),
            ..self.resources.units()
        }
    }

    /// Acota lo que esté fuera de rango y fija la versión del esquema
    /// (spec de ajustes, 5.4; D103).
    pub fn sanitized(mut self) -> Self {
        self.visualizer.sanitize();
        // Hasta la v3 el cristal sacaba el notch de las capturas por su
        // cuenta; desde la v4 lo decide el interruptor (D118).
        if self.settings_version < 4 && self.style.is_glass() {
            self.hide_in_capture = true;
        }
        // Hasta la v6 el idioma era "En" o "Es"; desde la v7, una etiqueta.
        if self.settings_version < 7 {
            self.language = legacy_language(&self.language);
        }
        // La v8 añade el primer día, los laborables y las unidades: sin nada que
        // migrar, salen con "Sistema". La v9 pasa los tres interruptores del
        // notch cerrado a sus ranuras (D175).
        if self.settings_version < 9 {
            self.closed = ClosedSettings::migrated(self.v8_clock_date, self.v8_equalizer, self.v8_video_thumb);
        }
        // La v10 pasa el clic derecho a `actions`; lo demás sale como hoy (D177).
        if self.settings_version < 10 {
            self.actions = Actions::migrated(self.v9_next_monitor);
        }
        // La v11 da a cada aviso su sonido y su duración: los de antes, con el
        // fin de fase según `pomodoro.sound` (D179).
        if self.settings_version < 11 {
            self.alerts = Alerts::migrated(self.pomodoro.sound);
        }
        self.alerts = std::mem::take(&mut self.alerts).sanitized();
        // La v15 añade las reglas (D186): sin nada que migrar.
        self.rules_ok.retain(|t| t.len() <= crate::rules::FILE_MAX);
        self.rules_ok.truncate(crate::rules::RULES_MAX);
        // La v16 añade los límites (D187): sin nada que migrar, los de
        // siempre, y nunca por encima de su máximo de seguridad.
        // La v17 quita el tope a las listas y las tareas (D188).
        if self.settings_version < 17 {
            self.limits = self.limits.migrated();
        }
        self.limits = self.limits.sanitized();
        // La v12 añade la skin propia (D180): sin nada que migrar, la de
        // serie, que no cambia nada.
        self.skin = std::mem::take(&mut self.skin).sanitized();
        let oc = &mut self.open_close;
        oc.open_ms = oc.open_ms.min(DELAY_MAX_MS);
        oc.close_ms = oc.close_ms.min(DELAY_MAX_MS);
        // La v20 añade los formatos (D195): sin nada que migrar, como Windows.
        // El bit de "Personalizado" de los laborables no decía nada antes.
        if self.settings_version < 20 {
            self.workdays &= !WORKDAYS_OWN;
        }
        self.formats = std::mem::take(&mut self.formats).sanitized();
        // La v21 añade las novedades (D200): sin nada que migrar, quien viene
        // de antes no tiene versión vista. La v22 añade el título que se
        // desplaza (D248), apagado.
        // La v23 pasa la pantalla del notch a `displays` (D340).
        let old = self.v22_monitor.take();
        if let Some(on) = old.filter(|_| self.settings_version < 23) {
            self.displays.only(on);
        }
        // La v24 añade las partes de Rusty Files (D382), encendidas; la v25, la
        // página Escritorios (D360), y la v26, "Recursos del sistema" (D410),
        // apagadas y las últimas: sin nada que migrar. La v27 enseña también la
        // carátula de una canción en el notch cerrado (D461).
        if self.settings_version < 27 {
            self.closed = self.closed.with_cover();
        }
        // La v28 añade ir a lo que suena al pulsarlo (D526, D527), encendido:
        // sin nada que migrar. La v29, lo elegido para cada reproductor (D531):
        // nada, todos en automático.
        crate::players::sanitize(&mut self.players);
        // La v31, `shown_as` (D540), y la v32, `closed.formats` (D535): sin
        // ellos, todo como siempre. La v33 añade cuánto se queda la carátula en
        // pausa (D612): sin nada que migrar.
        self.settings_version = SETTINGS_VERSION;
        self.frost_glass = self.frost_glass.clamped(Style::Frost);
        self.liquid_glass = self.liquid_glass.clamped(Style::Liquid);
        self.scale = if self.scale.is_finite() {
            self.scale.clamp(SCALE_MIN, SCALE_MAX)
        } else {
            1.0
        };
        clamp_pomodoro(&mut self.pomodoro);
        // La v13 añade los preajustes propios (D181): acotados como el de ahora.
        self.pomodoro_presets.truncate(crate::pomodoro::PRESETS_MAX);
        for p in &mut self.pomodoro_presets {
            clamp_pomodoro(p);
        }
        let d = &mut self.devices;
        d.low_threshold = d.low_threshold.clamp(LOW_THRESHOLD_RANGE.0, LOW_THRESHOLD_RANGE.1);
        d.hidden.truncate(HIDDEN_MAX);
        let mut seen = std::collections::HashSet::new();
        d.hidden.retain(|id| !id.is_empty() && seen.insert(id.clone()));
        let w = &mut self.water;
        w.every_min = w.every_min.clamp(15, 240);
        w.goal_ml = w.goal_ml.clamp(250, 5_000);
        w.sip_ml = w.sip_ml.clamp(50, 1_000);
        w.sip2_ml = extra_sip(w.sip2_ml);
        w.sip3_ml = extra_sip(w.sip3_ml);
        clamp_hours(&mut w.from_hour, &mut w.to_hour);
        w.days &= 0x7F;
        clean(&mut w.text, crate::counter::TEXT_MAX);
        // La v19 añade los contadores propios y, al agua, los días y el texto
        // (D194): sin nada que migrar, el agua recuerda como siempre.
        crate::counter::sanitize(&mut self.counters);
        let ids = &self.counters;
        let there = |p: Piece| !matches!(p, Piece::Counter(id) if ids.iter().all(|c| c.id != id));
        self.closed = self.closed.only(there);
        self.closed.formats = self.closed.formats.only(there);
        self.todo.snooze_min = self.todo.snooze_min.clamp(1, 60);
        self.todo.lead_min = self.todo.lead_min.clamp(1, LEAD_MAX_MIN);
        self.mascot_after_s = *MASCOT_AFTER_OPTIONS
            .iter()
            .min_by_key(|o| o.abs_diff(self.mascot_after_s))
            .unwrap_or(&90);
        if !self.some_page() {
            self.pages.music = true;
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::actions::{Action, OpenPage, Wheel};

    #[test]
    fn a_v18_file_keeps_its_water_and_gets_no_counters() {
        let water = r#"{"goal_ml":2250,"sip_ml":330,"reminders":true,"every_min":45,"from_hour":8,"to_hour":22,"sip2_ml":500,"sip3_ml":0}"#;
        let text = format!(r#"{{"settings_version":18,"water":{water},"closed":{{"left":"water"}}}}"#);
        let s = serde_json::from_str::<Settings>(&text).unwrap().sanitized();
        assert_eq!(s.settings_version, SETTINGS_VERSION);
        assert!(s.counters.is_empty() && s.closed.left == crate::closed_layout::Piece::Water);
        let mut now = crate::settings_edit::json(&s)["water"].clone();
        let o = now.as_object_mut().unwrap();
        assert_eq!((o.remove("days"), o.remove("text")), (Some(0.into()), Some("".into())));
        assert_eq!(
            now,
            serde_json::from_str::<serde_json::Value>(water).unwrap(),
            "lo del usuario, igual"
        );
    }

    #[test]
    fn counters_are_read_one_by_one() {
        let text = r##"{"settings_version":19,"water":{"days":300,"text":7},"counters":[
            {"id":7,"name":"Café","icon":"cup","goal":3},5,{"id":7,"name":"Paseos"},{"name":"Pastilla"}],
            "closed":{"left":"counter=7","center":"counter=99","right":"counter=x","while_music":{"piece":"counter=98"}}}"##;
        let s = serde_json::from_str::<Settings>(text).unwrap().sanitized();
        let names: Vec<_> = s.counters.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Café", "Paseos", "Pastilla"]);
        assert_eq!((s.water.days, s.water.text.as_str()), (255 & 0x7F, ""));
        // Una ranura con un contador que no existe queda en Nada.
        use crate::closed_layout::Piece;
        assert_eq!(
            (s.closed.left, s.closed.center, s.closed.right, s.closed.while_music.piece),
            (Piece::Counter(7), Piece::Nothing, Piece::Nothing, Piece::Nothing)
        );
        let again = serde_json::from_str::<Settings>(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(again.sanitized(), s);
        for bad in [r#""no""#, "{}", "null", "[[]]"] {
            let text = format!(r#"{{"settings_version":19,"scale":1.2,"counters":{bad}}}"#);
            let s = serde_json::from_str::<Settings>(&text).unwrap().sanitized();
            assert!(s.counters.is_empty() && s.scale == 1.2, "{bad}");
        }
    }

    #[test]
    fn the_counters_shown_are_water_and_the_users() {
        let mut s = Settings::default();
        assert_eq!(s.counter_ids(), [0]);
        assert_eq!(s.shared_counters(), [0]);
        s.counters = [7, 9].map(|id| crate::counter::Counter { id, ..Default::default() }).into();
        s.counters[1].own_page = true;
        assert_eq!((s.counter_ids(), s.shared_counters()), (vec![0, 7, 9], vec![0, 7]));
        assert_eq!(
            (s.counter(0).unwrap().goal, s.counter(9).unwrap().id, s.counter(5)),
            (1500, 9, None)
        );
        // Sin su página, el Agua se esconde y calla; los demás siguen.
        s.pages.water = false;
        assert_eq!((s.counter_ids(), s.shared_counters()), (vec![7, 9], vec![7]));
        assert!(s.counter(0).is_some(), "un vaso de una regla se apunta igual");
        assert!(!s.reminds());
        s.counters[0].remind.on = true;
        assert!(s.reminds());
        assert_eq!([0, 7, 9, 5].map(|id| s.reminding(id)), [false, true, false, false]);
        // Con una página de contadores no hace falta otra.
        s.pages.music = false;
        s.pages.pomodoro = false;
        s.pages.shelf = false;
        s.pages.todo = false;
        s.pages.clipboard = false;
        assert!(!s.clone().sanitized().pages.music);
        s.counters.clear();
        assert!(s.sanitized().pages.music);
    }

    #[test]
    fn a_v14_file_gets_rules_on_and_nothing_approved() {
        let s = serde_json::from_str::<Settings>(r#"{"settings_version":14,"scale":1.2}"#)
            .unwrap()
            .sanitized();
        assert!(s.rules && s.rules_ok.is_empty() && s.settings_version == SETTINGS_VERSION);
        assert_eq!(s.scale, 1.2);
        let s = serde_json::from_str::<Settings>(r#"{"settings_version":15,"rules":"x","rules_ok":{"a":1}}"#)
            .unwrap()
            .sanitized();
        assert!(s.rules && s.rules_ok.is_empty(), "lo que no se entiende no da por buena ninguna");
        let many = Settings {
            rules_ok: vec!["x".into(); 500],
            ..Settings::default()
        };
        assert_eq!(many.sanitized().rules_ok.len(), crate::rules::RULES_MAX);
    }

    #[test]
    fn a_v15_file_keeps_the_limits_that_were_in_the_code() {
        let s = serde_json::from_str::<Settings>(r#"{"settings_version":15,"scale":1.2}"#)
            .unwrap()
            .sanitized();
        assert_eq!((s.limits, s.settings_version), (Limits::default(), SETTINGS_VERSION));
        assert_eq!(s.scale, 1.2);
    }

    #[test]
    fn a_v16_file_loses_the_caps_it_did_not_choose() {
        let read = |version: u32, lists: u32, tasks: u32| {
            let json = format!(r#"{{"settings_version":{version},"limits":{{"lists":{lists},"tasks":{tasks},"title":100}}}}"#);
            let s = serde_json::from_str::<Settings>(&json).unwrap().sanitized();
            assert_eq!((s.settings_version, s.limits.get(Limit::Title)), (SETTINGS_VERSION, 100));
            (s.limits.get(Limit::Lists), s.limits.get(Limit::Tasks))
        };
        assert_eq!(read(16, 8, 200), (200, 10_000));
        assert_eq!(read(16, 5, 500), (5, 500), "los que se eligieron se quedan");
        assert_eq!(read(17, 8, 200), (8, 200), "y elegirlos ahora también vale");
        // El orden: lo de siempre, y lo que no se entiende, también.
        let order = |v: &str| {
            let json = format!(r#"{{"settings_version":17,"todo":{{"order":{v}}}}}"#);
            serde_json::from_str::<Settings>(&json).unwrap().todo.order
        };
        assert_eq!(order("\"Priority\""), TaskOrder::Priority);
        assert_eq!(order("\"Tag\""), TaskOrder::Tag);
        assert_eq!(order("3"), TaskOrder::Time);
        assert_eq!(Settings::default().todo.order, TaskOrder::Time);
    }

    #[test]
    fn a_v17_file_keeps_its_pomodoro() {
        let json = r#"{"settings_version":17,"pomodoro":{"focus_min":40,"short_min":7,"long_min":20,"auto_breaks":false,"open_on_end":false,"long_every":3,"auto_focus":true,"start_on_launch":true,"focus_name":"Tesis","short_name":"Pausa","long_name":""},"pomodoro_presets":[{"focus_min":52,"short_min":17,"focus_name":"Bloque"}]}"#;
        let s = serde_json::from_str::<Settings>(json).unwrap().sanitized();
        assert_eq!(s.settings_version, SETTINGS_VERSION);
        let want = PomodoroSettings {
            focus_min: 40,
            short_min: 7,
            long_min: 20,
            auto_breaks: false,
            open_on_end: false,
            long_every: 3,
            auto_focus: true,
            start_on_launch: true,
            focus_name: "Tesis".into(),
            short_name: "Pausa".into(),
            ..Default::default()
        };
        assert_eq!(s.pomodoro, want);
        assert!(!s.pomodoro.by_phase && s.pomodoro.phases.is_empty() && s.pomodoro.rounds == 0);
        assert_eq!(s.pomodoro_presets.len(), 1);
        assert_eq!((s.pomodoro_presets[0].focus_min, s.pomodoro_presets[0].short_min), (52, 17));
    }

    #[test]
    fn a_list_of_phases_edited_by_hand_is_cleaned() {
        let read = |pomodoro: &str| {
            let json = format!(r#"{{"settings_version":18,"theme":3,"pomodoro":{pomodoro}}}"#);
            serde_json::from_str::<Settings>(&json).unwrap().sanitized().pomodoro
        };
        let p = read(
            r##"{"by_phase":true,"rounds":999,"phases":[{"min":0,"color":"rojo"},"focus",7,{"kind":"long_break","min":99999,"color":"#AABBCC","name":"a\nb"}]}"##,
        );
        assert_eq!((p.by_phase, p.rounds, p.phases.len()), (true, 20, 2));
        assert_eq!((p.phases[0].min, p.phases[0].color.as_str()), (1, ""));
        assert_eq!(
            (p.phases[1].min, p.phases[1].color.as_str(), p.phases[1].name.as_str()),
            (180, "#AABBCC", "ab")
        );
        // Sin ninguna que valga, el ciclo de siempre.
        for bad in [
            r#"{"by_phase":true}"#,
            r#"{"by_phase":true,"phases":5}"#,
            r#"{"by_phase":true,"phases":["x"]}"#,
        ] {
            assert_eq!(read(bad), PomodoroSettings::default(), "{bad}");
        }
        let many = format!(r#"{{"by_phase":true,"phases":[{}]}}"#, vec!["{}"; 500].join(","));
        assert_eq!(read(&many).phases.len(), PHASES_MAX);
        // Ida y vuelta, también en un preajuste propio.
        let s = Settings {
            pomodoro_presets: vec![p.clone()],
            pomodoro: p,
            ..Default::default()
        };
        let back: Settings = serde_json::from_slice(&crate::settings_edit::to_pretty(&s).unwrap()).unwrap();
        assert_eq!(back.sanitized(), s);
    }

    #[test]
    fn a_settings_file_with_huge_values_stays_small() {
        // Todo lo que un archivo editado a mano puede hacer crecer.
        let huge = u64::MAX;
        let name = "n".repeat(100_000);
        let hidden: Vec<String> = (0..20_000).map(|i| format!("\"dev{i}\"")).collect();
        let json = format!(
            r#"{{"settings_version":17,
            "limits":{{"shelf":{huge},"clips":{huge},"pinned":{huge},"clip_chars":{huge},"lists":{huge},
            "tasks":{huge},"title":{huge},"note":{huge},"phase_name":{huge}}},
            "pomodoro":{{"focus_name":"{name}"}},
            "devices":{{"hidden":[{}]}}}}"#,
            hidden.join(",")
        );
        let s = serde_json::from_str::<Settings>(&json).unwrap().sanitized();
        assert_eq!(s.limits.get(Limit::Shelf), 1_000);
        assert_eq!(s.limits.get(Limit::Clips), 500);
        assert_eq!(s.limits.get(Limit::Pinned), 100);
        assert_eq!(s.limits.get(Limit::ClipChars), 100_000);
        assert_eq!(s.limits.get(Limit::Tasks), 10_000);
        assert_eq!(s.pomodoro.focus_name.chars().count(), 60);
        assert_eq!(s.devices.hidden.len(), HIDDEN_MAX);
        let out = serde_json::to_string(&s).unwrap();
        assert!(out.len() < 64 * 1024, "{} bytes al guardarlo", out.len());
    }

    #[test]
    fn a_lower_phase_name_limit_does_not_cut_a_name() {
        let mut s = Settings::default();
        s.pomodoro.focus_name = "Escribir la tesis por la mañana".into();
        s.limits.set(Limit::PhaseName, 8);
        assert_eq!(s.clone().sanitized().pomodoro.focus_name, s.pomodoro.focus_name);
    }

    #[test]
    fn defaults_match_spec() {
        let s = Settings::default();
        assert_eq!(
            (
                s.water.goal_ml,
                s.water.sip_ml,
                s.water.every_min,
                s.water.from_hour,
                s.water.to_hour
            ),
            (1500, 250, 60, 9, 18)
        );
        assert_eq!((s.pomodoro.focus_min, s.pomodoro.short_min, s.pomodoro.long_min), (25, 5, 15));
        assert!(s.autostart && s.mascot && s.hide_fullscreen && !s.minimal);
        assert!(!s.hide_in_capture, "el notch sale en las capturas salvo que se pida");
        assert_eq!(s.scale, 1.0);
        assert_eq!(s.displays, Displays::default());
        assert_eq!(s.language, "en");
        assert!(!s.lyrics_mode);
    }

    #[test]
    fn the_page_order_survives_unknown_repeated_and_missing_keys() {
        let o = PageOrder::from_keys(&["todo", "nope", "music", "todo"]);
        let want = [
            "todo",
            "music",
            "pomodoro",
            "water",
            "shelf",
            "devices",
            "clipboard",
            "desktops",
            "resources",
        ];
        assert_eq!(o.keys(), want);
        let mut s = Settings::default();
        s.pages.order = o;
        let json = serde_json::to_string(&s).unwrap();
        assert!(
            json.contains(r#""order":["todo","music","pomodoro","water","shelf","devices","clipboard","desktops","resources"]"#),
            "{json}"
        );
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.pages.order, o);
        // Un archivo de antes, sin orden, tiene el de serie.
        let old: Settings = serde_json::from_str(r#"{"pages": {"music": true}}"#).unwrap();
        assert_eq!(old.pages.order, PageOrder::default());
        let junk: Settings = serde_json::from_str(r#"{"pages": {"order": 7}, "time_format": "Nope"}"#).unwrap();
        assert_eq!(junk.pages.order, PageOrder::default());
        assert_eq!(junk.time_format, TimeFormat::System);
    }

    #[test]
    fn a_page_moves_up_or_down_one_place_and_never_out() {
        let mut o = PageOrder::default();
        o.shift(1, -1);
        assert_eq!(o.keys()[..2], ["pomodoro", "music"]);
        o.shift(0, -1);
        o.shift(PAGE_KEYS.len() - 1, 1);
        o.shift(PAGE_KEYS.len(), 1);
        let want = [
            "pomodoro",
            "music",
            "water",
            "shelf",
            "todo",
            "devices",
            "clipboard",
            "desktops",
            "resources",
        ];
        assert_eq!(o.keys(), want);
    }

    #[test]
    fn phase_names_keep_their_spaces_but_not_control_chars_nor_length() {
        let mut s = Settings::default();
        s.pomodoro.focus_name = "Descansa la ".into();
        s.pomodoro.short_name = "a
b	c"
        .into();
        s.pomodoro.long_name = "x".repeat(400);
        s.pomodoro.long_every = 99;
        let s = s.sanitized();
        assert_eq!(s.pomodoro.focus_name, "Descansa la ", "se está escribiendo");
        assert_eq!(s.pomodoro.short_name, "abc");
        assert_eq!(s.pomodoro.long_name.chars().count(), Limit::PhaseName.ceiling());
        assert_eq!(s.pomodoro.long_every, 8);
    }

    #[test]
    fn sanitize_clamps_every_number() {
        let mut s = Settings::default();
        s.scale = 3.0;
        s.water.from_hour = 20;
        s.water.to_hour = 8;
        s.water.every_min = 5;
        s.water.goal_ml = 10;
        s.water.sip_ml = 5000;
        s.pomodoro.focus_min = 500;
        s.pomodoro.short_min = 99;
        s.todo.snooze_min = 0;
        s.mascot_after_s = 100;
        s.settings_version = 99;
        let s = s.sanitized();
        assert_eq!(s.scale, 1.6);
        assert_eq!((s.water.from_hour, s.water.to_hour), (8, 20), "se intercambian");
        assert_eq!(s.water.every_min, 15);
        assert_eq!((s.water.goal_ml, s.water.sip_ml), (250, 1000));
        assert_eq!((s.pomodoro.focus_min, s.pomodoro.short_min), (120, 60));
        assert_eq!(s.todo.snooze_min, 1);
        assert_eq!(s.mascot_after_s, 90);
        assert_eq!(s.settings_version, SETTINGS_VERSION);
        let mut z = Settings::default();
        z.pomodoro.focus_min = 0;
        assert_eq!(z.sanitized().pomodoro.focus_min, 1);
    }

    #[test]
    fn v1_reads_into_v2_without_losing_anything() {
        let json = r#"{"settings_version":1,"minimal":true,"language":"En",
            "pomodoro":{"focus_min":30,"short_min":5,"long_min":15},
            "water":{"goal_ml":2000,"sip_ml":250,"reminders":true,"every_min":60,"from_hour":9,"to_hour":18}}"#;
        let s: Settings = serde_json::from_str(json).unwrap();
        let s = s.sanitized();
        assert_eq!((s.pomodoro.focus_min, s.water.goal_ml), (30, 2000));
        assert!(s.minimal);
        assert_eq!(s.pages, PageToggles::default());
        assert!(s.pages.music && s.pages.pomodoro && s.pages.water && s.pages.shelf && s.pages.todo);
        assert!(s.pomodoro.auto_breaks && s.pomodoro.open_on_end && s.pomodoro.sound);
        // Los ajustes del Pomodoro de antes de D126 leen lo de siempre.
        assert_eq!(s.pomodoro.long_every, 4);
        assert!(!s.pomodoro.auto_focus && !s.pomodoro.start_on_launch);
        assert!(s.pomodoro.focus_name.is_empty());
        assert!(!s.language_chosen);
        assert_eq!(s.settings_version, SETTINGS_VERSION);
    }

    #[test]
    fn the_language_becomes_a_tag_in_version_7() {
        // Un archivo de la v6 con el español elegido sigue en español.
        let es: Settings = serde_json::from_str(r#"{"settings_version":6,"language":"Es","language_chosen":true}"#).unwrap();
        let es = es.sanitized();
        assert_eq!((es.language.as_str(), es.language_chosen), ("es-ES", true));
        assert_eq!(crate::i18n::chosen(es.language_chosen, &es.language), Some(crate::i18n::Lang::ES));
        let en: Settings = serde_json::from_str(r#"{"settings_version":6,"language":"En"}"#).unwrap();
        assert_eq!(en.sanitized().language, "en");
        // Ya en la v7, "Es" no se reinterpreta (no lo escribe nadie).
        let v7: Settings = serde_json::from_str(r#"{"settings_version":7,"language":"Es"}"#).unwrap();
        assert_eq!(v7.sanitized().language, "Es");
        // Una etiqueta que esta versión no tiene: "Sistema", y se guarda tal cual.
        let new: Settings = serde_json::from_str(r#"{"settings_version":7,"language":"xx-YY","language_chosen":true}"#).unwrap();
        let new = new.sanitized();
        assert_eq!(crate::i18n::chosen(new.language_chosen, &new.language), None);
        let back: Settings = serde_json::from_str(&serde_json::to_string(&new).unwrap()).unwrap();
        assert_eq!(back.language, "xx-YY");
        // Lo que no es texto, el inglés de serie.
        let odd: Settings = serde_json::from_str(r#"{"settings_version":7,"language":3}"#).unwrap();
        assert_eq!(odd.language, "en");
    }

    #[test]
    fn version_8_adds_the_week_and_the_units_as_system() {
        let v7: Settings = serde_json::from_str(r#"{"settings_version":7,"language":"es-ES","time_format":"H12"}"#).unwrap();
        let s = v7.sanitized();
        assert_eq!(s.settings_version, SETTINGS_VERSION);
        assert_eq!((s.first_weekday, s.workdays, s.units), (FirstWeekday::System, 0, Units::System));
        let o = s.format_overrides();
        assert_eq!((o.h24, o.first_day, o.workdays, o.measure), (Some(false), None, None, None));
        // Valores raros: lo desconocido es "Sistema" y la máscara se acota.
        let odd: Settings =
            serde_json::from_str(r#"{"settings_version":8,"first_weekday":"Nope","workdays":255,"units":"Pints"}"#).unwrap();
        let odd = odd.sanitized();
        assert_eq!(
            (odd.first_weekday, odd.workdays, odd.units),
            (FirstWeekday::System, 0x7F, Units::System)
        );
        let mut fixed = Settings {
            first_weekday: FirstWeekday::Saturday,
            workdays: WORKDAY_PRESETS[1],
            units: Units::Us,
            ..Settings::default()
        };
        let o = fixed.format_overrides();
        assert_eq!(o.first_day, Some(6));
        assert_eq!(o.workdays, Some(0b001_1111));
        assert_eq!(o.measure, Some(crate::locale::Measure::Us));
        fixed.workdays = 0x80;
        assert_eq!(fixed.format_overrides().workdays, None, "sin días de la semana, los de Windows");
    }

    #[test]
    fn version_9_turns_the_closed_switches_into_slots() {
        use crate::closed_layout::{ClosedSettings, Piece};
        let v8: Settings =
            serde_json::from_str(r#"{"settings_version":8,"clock_date":true,"equalizer":false,"video_thumb":false}"#).unwrap();
        let s = v8.sanitized();
        assert_eq!(s.settings_version, SETTINGS_VERSION);
        assert_eq!(s.closed, ClosedSettings::migrated(true, false, false));
        let bare: Settings = serde_json::from_str(r#"{"settings_version":8}"#).unwrap();
        assert_eq!(
            bare.sanitized().closed,
            ClosedSettings::migrated(false, true, true),
            "lo de serie de la v8, con la carátula de la v27"
        );
        // La v9 no escribe las claves viejas y, si un archivo las trae, no
        // pisan las ranuras.
        let json = serde_json::to_value(&s).unwrap();
        for k in ["clock_date", "equalizer", "video_thumb"] {
            assert!(json.get(k).is_none(), "{k} ya no se escribe");
        }
        assert_eq!(json["closed"]["center"], "date_time");
        let v9: Settings = serde_json::from_str(r#"{"settings_version":9,"clock_date":true,"closed":{"center":"song"}}"#).unwrap();
        assert_eq!(v9.sanitized().closed.center, Piece::Song);
        let broken: Settings = serde_json::from_str(r#"{"settings_version":9,"closed":"x"}"#).unwrap();
        assert_eq!(broken.sanitized().closed, ClosedSettings::default());
    }

    #[test]
    fn v2_reads_with_the_notch_in_captures_unless_glass() {
        let s: Settings = serde_json::from_str(r#"{"settings_version":2,"minimal":true,"style":"Smoke"}"#).unwrap();
        let s = s.sanitized();
        assert!(s.minimal && !s.hide_in_capture);
        assert_eq!(s.style, Style::Smoke);
        assert_eq!(s.settings_version, SETTINGS_VERSION);
        let glass: Settings = serde_json::from_str(r#"{"settings_version":2,"style":"Liquid"}"#).unwrap();
        assert!(glass.sanitized().hide_in_capture, "el cristal ya lo dejaba fuera (D118)");
        let on: Settings = serde_json::from_str(r#"{"settings_version":3,"hide_in_capture":true}"#).unwrap();
        assert!(on.hide_in_capture);
        let bad: Settings = serde_json::from_str(r#"{"settings_version":3,"hide_in_capture":"x"}"#).unwrap();
        assert!(!bad.hide_in_capture);
    }

    #[test]
    fn v3_with_glass_keeps_the_notch_out_of_captures() {
        // En la beta.3 el cristal sacaba el notch de las capturas por su
        // cuenta: al pasar a la v4 el interruptor lo dice (D118).
        let glass: Settings = serde_json::from_str(r#"{"settings_version":3,"style":"Liquid","hide_in_capture":false}"#).unwrap();
        let glass = glass.sanitized();
        assert!(glass.hide_in_capture);
        assert_eq!(glass.settings_version, SETTINGS_VERSION);
        let plain: Settings = serde_json::from_str(r#"{"settings_version":3,"style":"Smoke"}"#).unwrap();
        assert!(!plain.sanitized().hide_in_capture);
        // Ya en la v4 manda lo guardado, aunque sea con el cristal.
        let v4: Settings = serde_json::from_str(r#"{"settings_version":4,"style":"Frost","hide_in_capture":false}"#).unwrap();
        assert!(!v4.sanitized().hide_in_capture);
    }

    #[test]
    fn v4_settings_get_glass_defaults() {
        use crate::glass_prefs::GlassPrefs;
        let s: Settings = serde_json::from_str(r#"{"settings_version":4,"style":"Liquid"}"#).unwrap();
        let s = s.sanitized();
        assert_eq!(s.settings_version, SETTINGS_VERSION);
        assert_eq!(s.liquid_glass, GlassPrefs::defaults(Style::Liquid));
        assert_eq!(s.frost_glass, GlassPrefs::defaults(Style::Frost));
        assert_eq!(Settings::default().liquid_glass, GlassPrefs::defaults(Style::Liquid));
        assert_eq!(Settings::default().frost_glass, GlassPrefs::defaults(Style::Frost));
    }

    #[test]
    fn glass_prefs_survive_garbage() {
        use crate::glass_prefs::{GlassPrefs, BLUR};
        let s: Settings =
            serde_json::from_str(r#"{"scale":1.2,"liquid_glass":{"blur":"mucho","rim":1.5,"mode":"Nope"},"frost_glass":{"blur":99}}"#)
                .unwrap();
        let s = s.sanitized();
        let d = GlassPrefs::defaults(Style::Liquid);
        assert_eq!(s.liquid_glass.rim, 1.5);
        assert_eq!(s.liquid_glass.blur, d.blur);
        assert_eq!(s.liquid_glass.mode, d.mode);
        assert_eq!(s.frost_glass.blur, BLUR.max);
        assert_eq!(s.scale, 1.2, "el resto del archivo no se pierde");
        // Ni un objeto: los de serie, sin romper la carga.
        let s: Settings = serde_json::from_str(r#"{"liquid_glass":"x","scale":1.1}"#).unwrap();
        assert_eq!(s.liquid_glass, d);
        assert_eq!(s.scale, 1.1);
    }

    #[test]
    fn each_glass_keeps_its_prefs() {
        let mut s = Settings::default();
        s.choose_style(Style::Liquid);
        s.glass_prefs_mut(Style::Liquid).unwrap().blur = 2.0;
        let frost = s.frost_glass;
        s.choose_style(Style::Frost);
        assert_eq!(s.frost_glass, frost);
        assert_eq!(s.glass_prefs(Style::Liquid).unwrap().blur, 2.0);
        assert!(s.glass_prefs(Style::Classic).is_none());
        assert!(s.glass_prefs_mut(Style::Smoke).is_none());
        let json = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.liquid_glass.blur, 2.0, "se guarda y se vuelve a leer");
    }

    #[test]
    fn no_style_decides_if_the_notch_shows_in_captures() {
        // D221: de serie sale, y ocultarlo solo lo decide el usuario; ni
        // elegir un cristal lo enciende ni dejarlo lo apaga.
        const ALL: [Style; 5] = [Style::Classic, Style::Smoke, Style::Frost, Style::Liquid, Style::Light];
        assert!(!Settings::default().hide_in_capture);
        for hidden in [false, true] {
            let mut s = Settings {
                hide_in_capture: hidden,
                ..Settings::default()
            };
            for style in ALL.into_iter().chain(ALL.into_iter().rev()) {
                s.choose_style(style);
                assert_eq!((s.style, s.hide_in_capture), (style, hidden));
            }
        }
    }

    #[test]
    fn who_had_the_notch_hidden_in_captures_keeps_it() {
        // D223: no se distingue si lo encendió el usuario o el cristal
        // (D118), así que lo guardado se respeta; sin la clave, sale.
        for style in ["Classic", "Smoke", "Frost", "Liquid", "Light"] {
            for v in [4, 14, SETTINGS_VERSION] {
                let read = |hide: &str| {
                    let json = format!(r#"{{"settings_version":{v},"style":"{style}"{hide}}}"#);
                    serde_json::from_str::<Settings>(&json).unwrap().sanitized().hide_in_capture
                };
                assert!(read(r#","hide_in_capture":true"#), "v{v} {style}");
                assert!(!read(r#","hide_in_capture":false"#), "v{v} {style}");
                assert!(!read(""), "v{v} {style}, sin la clave");
            }
        }
    }

    #[test]
    fn a_counter_is_enough_of_a_page() {
        // Música como única página de siempre y un contador propio: se puede
        // apagar (una regla que lo hace), y `sanitized` no la vuelve a encender.
        let mut s = Settings::default();
        s.pages = crate::settings_edit::from_json(&serde_json::json!({"pages": {
            "music": true, "pomodoro": false, "water": false, "shelf": false, "todo": false,
            "clipboard": false,
        }}))
        .unwrap()
        .pages;
        assert_eq!(s.pages.enabled_count(), 1);
        s.pages.music = false;
        assert!(!s.some_page());
        assert!(s.clone().sanitized().pages.music);
        s.counters.push(Counter {
            id: 7,
            ..Default::default()
        });
        assert!(s.some_page());
        assert!(!s.clone().sanitized().pages.music);
        s.counters.clear();
        s.pages.water = true;
        assert!(s.some_page());
    }

    #[test]
    fn at_least_one_page_stays_on() {
        let mut s = Settings::default();
        s.pages = PageToggles {
            music: false,
            pomodoro: false,
            water: false,
            shelf: false,
            todo: false,
            devices: false,
            clipboard: false,
            desktops: false,
            resources: false,
            order: PageOrder::default(),
        };
        assert!(s.sanitized().pages.music);
    }

    #[test]
    fn enabled_count_counts_the_pages_that_are_on() {
        let mut p = PageToggles::default();
        assert_eq!(p.enabled_count(), 6, "todas menos Dispositivos, Escritorios y Recursos");
        (p.devices, p.desktops, p.resources) = (true, true, true);
        assert_eq!(p.enabled_count(), 9);
        p.music = false;
        p.clipboard = false;
        assert_eq!(p.enabled_count(), 7);
    }

    #[test]
    fn the_look_is_watched_only_as_an_addon_that_follows() {
        for (addon, follow) in [(false, false), (false, true), (true, false), (true, true)] {
            let _as = crate::addon::scoped(addon);
            let s = Settings {
                follow_rusty_skin: follow,
                ..Settings::default()
            };
            assert_eq!(needs(&s).look, addon && follow, "complemento {addon}, seguir {follow}");
        }
        // Las reglas pueden encender servicios, este no.
        assert!(!ServiceNeeds::default().or(ServiceNeeds::default()).look);
    }

    #[test]
    fn needs_follow_the_toggles() {
        let all = ServiceNeeds {
            media: true,
            audio: true,
            lyrics: true,
            bluetooth: true,
            network: true,
            brightness: true,
            keys: true,
            devices: false,
            clipboard: true,
            look: false,
        };
        assert_eq!(needs(&Settings::default()), all);
        let mut s = Settings::default();
        s.pages.music = false;
        assert!(needs(&s).media && !needs(&s).lyrics, "sin Música con el ecualizador");
        s.closed.right = crate::closed_layout::Piece::Nothing;
        assert!(!needs(&s).media, "la miniatura sola no arranca los medios");
        assert_eq!(s.closed.while_video.piece, crate::closed_layout::Piece::VideoThumb);
        let mut k = Settings::default();
        k.huds.caps_lock = false;
        k.huds.language = false;
        assert!(!needs(&k).keys);
        k.huds.language = true;
        assert!(needs(&k).keys);
        let mut o = Settings::default();
        o.lyrics_online = false;
        o.notices.headphones = false;
        o.notices.network = false;
        o.huds.brightness = false;
        let n = needs(&o);
        assert!(!n.lyrics && !n.bluetooth && !n.network && !n.brightness && n.media);
        let mut v = Settings::default();
        v.huds.volume = false;
        assert!(needs(&v).audio, "la página Música tiene su volumen");
        v.pages.music = false;
        assert!(!needs(&v).audio, "sin HUD ni Música, sin servicio de volumen");
    }

    #[test]
    fn hover_delays() {
        let mut s = Settings::default();
        assert_eq!(s.hover, HoverOpen::Normal);
        assert_eq!((s.open_delay_s(), s.close_delay_s()), (Some(0.12), Some(0.35)));
        for (h, d) in [
            (HoverOpen::Fast, Some(0.06)),
            (HoverOpen::Slow, Some(0.30)),
            (HoverOpen::ClickOnly, None),
        ] {
            s.hover = h;
            assert_eq!(s.open_delay_s(), d);
        }
        for (c, d) in [
            (HoverClose::Fast, Some(0.15)),
            (HoverClose::Slow, Some(0.8)),
            (HoverClose::Never, None),
        ] {
            s.open_close.close = c;
            assert_eq!(s.close_delay_s(), d);
        }
        // Personalizado: de 0 a 2 s, acotado.
        s.hover = HoverOpen::Custom;
        s.open_close.close = HoverClose::Custom;
        s.open_close.open_ms = 9_999;
        s.open_close.close_ms = 0;
        let s = s.sanitized();
        assert_eq!((s.open_close.open_ms, s.open_close.close_ms), (2_000, 0));
        assert_eq!((s.open_delay_s(), s.close_delay_s()), (Some(2.0), Some(0.0)));
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
        let read = |j: &str| serde_json::from_str::<Settings>(j).unwrap().open_close;
        let junk = read(r#"{"open_close":{"close":"Sometimes","close_ms":"x","page":"apps","open_ms":5000}}"#);
        assert_eq!(
            junk,
            OpenClose {
                open_ms: 2_000,
                ..OpenClose::default()
            }
        );
        assert_eq!(read(r#"{"open_close":7}"#), OpenClose::default());
    }

    /// Un archivo de la v22 con este `monitor`, ya al día.
    fn from_v22(monitor: &str) -> Settings {
        let text = format!(r#"{{"settings_version":22,"scale":1.2,"monitor":{monitor}}}"#);
        let s = serde_json::from_str::<Settings>(&text).unwrap().sanitized();
        assert_eq!((s.scale, s.settings_version), (1.2, SETTINGS_VERSION));
        s
    }

    #[test]
    fn the_main_display_stays_main() {
        assert_eq!(from_v22(r#""Primary""#).displays, Displays::default());
        assert_eq!(from_v22("7").displays, Displays::default(), "lo ilegible, la principal");
        let without = serde_json::from_str::<Settings>(r#"{"settings_version":22}"#).unwrap().sanitized();
        assert_eq!(without.displays, Displays::default());
    }

    #[test]
    fn a_chosen_display_becomes_the_list() {
        let s = from_v22(r#"{"Device":{"id":"A","name":"\\\\.\\DISPLAY2"}}"#);
        let mut want = Displays::default();
        want.only(DisplayRef {
            id: "A".into(),
            name: r"\\.\DISPLAY2".into(),
        });
        assert_eq!(s.displays, want);
        assert_eq!(want.show, displays::Show::Chosen);
    }

    #[test]
    fn a_v1_name_becomes_the_list_without_id() {
        let d = from_v22(r#"{"Named":"\\\\.\\DISPLAY2"}"#).displays;
        assert_eq!((d.show, d.chosen.len()), (displays::Show::Chosen, 1));
        assert_eq!((d.chosen[0].id.as_str(), d.chosen[0].name.as_str()), ("", r"\\.\DISPLAY2"));
    }

    #[test]
    fn monitor_is_not_written_any_more() {
        let s = from_v22(r#"{"Device":{"id":"A","name":"a"}}"#);
        let out = serde_json::to_value(&s).unwrap();
        assert!(out.get("monitor").is_none());
        assert_eq!(out["displays"]["show"], "chosen");
        let back = serde_json::from_value::<Settings>(out).unwrap();
        assert_eq!(back.sanitized(), s, "guardar y leer no migra otra vez");
        // Una v23 no mira la clave vieja.
        let text = r#"{"settings_version":23,"monitor":{"Named":"x"},"displays":{"show":"all"}}"#;
        let s = serde_json::from_str::<Settings>(text).unwrap().sanitized();
        assert_eq!((s.displays.show, s.displays.chosen.len()), (displays::Show::All, 0));
        assert_eq!(s.v22_monitor, None);
    }

    #[test]
    fn a_settings_file_from_0_2_0_shows_the_same_notch() {
        // Como lo escribía la 0.2.0 publicada (`9273fae`, la versión 6).
        let file = |monitor: &str| {
            format!(
                r#"{{"settings_version":6,"autostart":true,"autostart_asked":true,"mascot":true,"minimal":false,"scale":1.1,
                "hide_fullscreen":true,"hide_in_capture":false,"follow_rusty_skin":false,"monitor":{monitor},
                "pomodoro":{{"focus_min":25,"short_min":5,"long_min":15,"sound":true}},"lyrics_mode":false,"language":"Es",
                "language_chosen":true,"hover":"Normal","lift_on_hover":true,"right_click":"NextMonitor","mascot_after_s":90,
                "equalizer":true,"video_thumb":true,"clock_date":false,"style":"Smoke","keep_clipboard":false}}"#
            )
        };
        let read = |monitor: &str| serde_json::from_str::<Settings>(&file(monitor)).unwrap().sanitized();
        let one = read(r#""Primary""#);
        assert_eq!(one.displays, Displays::default(), "un notch, en la principal");
        assert_eq!((one.scale, one.style, one.language.as_str()), (1.1, Style::Smoke, "es-ES"));
        assert_eq!(one.actions.right_click, Action::NextDisplay);
        let two = read(r#"{"Device":{"id":"\\\\?\\DISPLAY#MSI40B4#4&bbb","name":"\\\\.\\DISPLAY2"}}"#);
        assert_eq!(two.displays.chosen.len(), 1, "uno, en la que eligió");
        assert_eq!(two.displays.chosen[0].id, r"\\?\DISPLAY#MSI40B4#4&bbb");
        let mut same = two.clone();
        same.displays = Displays::default();
        assert_eq!(same, one, "lo demás no depende de la pantalla");
    }

    #[test]
    fn simple_enums_read_back_by_their_serde_name() {
        fn back<T: Serialize + Copy + PartialEq + std::fmt::Debug>(all: &[T], field: &str, get: fn(&Settings) -> T) {
            for x in all {
                let json = format!(r#"{{"{field}":{}}}"#, serde_json::to_string(x).unwrap());
                assert_eq!(get(&serde_json::from_str(&json).unwrap()), *x, "{json}");
            }
            let junk = format!(r#"{{"{field}":"Sideways"}}"#);
            assert_eq!(get(&serde_json::from_str(&junk).unwrap()), get(&Settings::default()));
        }
        back(HoverOpen::NAMED, "hover", |s| s.hover);
        back(Style::NAMED, "style", |s| s.style);
        back(TimeFormat::NAMED, "time_format", |s| s.time_format);
        back(DateFormat::NAMED, "date_format", |s| s.date_format);
        back(FirstWeekday::NAMED, "first_weekday", |s| s.first_weekday);
        back(Units::NAMED, "units", |s| s.units);
    }

    #[test]
    fn v9_right_click_moves_into_actions() {
        assert_eq!(Settings::default().actions.right_click, Action::Minimal);
        for (old, want) in [
            ("NextMonitor", Action::NextDisplay),
            ("Minimal", Action::Minimal),
            ("Sideways", Action::Minimal),
        ] {
            let json = format!(r#"{{"settings_version":9,"right_click":"{old}","hover":"Slow"}}"#);
            let s = serde_json::from_str::<Settings>(&json).unwrap().sanitized();
            assert_eq!(s.actions.right_click, want, "{old}");
            assert_eq!(s.actions.middle_click, Action::Nothing);
            assert_eq!((s.hover, s.open_close), (HoverOpen::Slow, OpenClose::default()));
            let out = serde_json::to_value(&s).unwrap();
            assert!(out.get("right_click").is_none(), "la clave vieja ya no se escribe");
            assert_eq!(out["settings_version"], SETTINGS_VERSION);
        }
        // Una v10 lee sus gestos y no mira la clave vieja.
        let s = serde_json::from_str::<Settings>(
            r#"{"settings_version":10,"right_click":"NextMonitor","actions":{"right_click":"page=water","wheel":"volume"},"open_close":{"page":"smart","close":"Never"}}"#,
        )
        .unwrap()
        .sanitized();
        assert_eq!(s.actions.right_click, Action::Page(2));
        assert_eq!(s.actions.wheel, Wheel::Volume);
        assert_eq!(s.open_close.page, OpenPage::Smart);
        assert_eq!(s.close_delay_s(), None);
    }

    #[test]
    fn the_right_click_minimises_by_default_and_an_update_keeps_the_chosen_one() {
        // Decisión del propietario (D185): Minimalista de serie, igual en una
        // instalación nueva y en la de siempre; quien eligió otra cosa la
        // conserva.
        assert_eq!(Settings::default().actions.right_click, Action::Minimal);
        assert_eq!(Settings::legacy().actions.right_click, Action::Minimal);
        for (name, want) in [("nothing", Action::Nothing), ("display.next", Action::NextDisplay)] {
            let json = format!(r#"{{"settings_version":13,"actions":{{"right_click":"{name}"}}}}"#);
            let s = serde_json::from_str::<Settings>(&json).unwrap().sanitized();
            assert_eq!(s.actions.right_click, want);
        }
    }

    #[test]
    fn v10_notices_sound_and_last_as_before() {
        use crate::notify::{Alerts, Kind, Sound};
        for sound in [true, false] {
            let json = format!(r#"{{"settings_version":10,"pomodoro":{{"sound":{sound},"focus_min":30}}}}"#);
            let s = serde_json::from_str::<Settings>(&json).unwrap().sanitized();
            assert_eq!(s.alerts, Alerts::migrated(sound), "pomodoro.sound = {sound}");
            assert!(!s.alerts.follow_windows, "quien actualiza no sigue a Windows sin pedirlo");
            assert_eq!(s.alerts.sound(Kind::PomodoroEnd).is_some(), sound);
            assert_eq!(s.alerts.sound(Kind::Water), Some(Sound::Reminder));
            assert_eq!(s.alerts.sound(Kind::Charger), None);
            assert_eq!(s.pomodoro.focus_min, 30);
            let out = serde_json::to_value(&s).unwrap();
            assert!(out["pomodoro"].get("sound").is_none(), "pomodoro.sound ya no se escribe");
            assert_eq!(out["alerts"]["each"]["pomodoro"]["sound"], if sound { "general" } else { "off" });
            assert_eq!(out["settings_version"], SETTINGS_VERSION);
        }
        // Una v11 lee sus avisos tal cual, y uno roto no rompe nada.
        let s = serde_json::from_str::<Settings>(
            r#"{"settings_version":11,"pomodoro":{"sound":false},"alerts":{"paused":true,"each":{"pomodoro":{"sound":"mail"}}}}"#,
        )
        .unwrap()
        .sanitized();
        assert!(s.alerts.paused && s.alerts.follow_windows);
        assert_eq!(s.alerts.sound(Kind::PomodoroEnd), Some(Sound::Mail));
        let s = serde_json::from_str::<Settings>(r#"{"settings_version":11,"alerts":7}"#)
            .unwrap()
            .sanitized();
        assert_eq!(s.alerts, Alerts::default());
        assert!(Settings::default().alerts.follow_windows, "una instalación nueva sigue a Windows");
    }

    #[test]
    fn v11_opens_with_the_stock_skin_and_v12_keeps_its_own() {
        use crate::skin::{Skin, SkinParams};
        // Quien actualiza ve el notch de antes: la skin de serie no cambia nada.
        let s = serde_json::from_str::<Settings>(r#"{"settings_version":11,"style":"Light","scale":1.2}"#)
            .unwrap()
            .sanitized();
        assert_eq!(s.skin, Skin::default());
        assert_eq!(s.skin.params(s.style, None), SkinParams::of(Style::Light));
        assert_eq!(s.settings_version, SETTINGS_VERSION);
        let out = serde_json::to_value(&s).unwrap();
        assert_eq!(out["skin"]["corners"], 1.0);
        assert!(out["skin"]["ground_alpha"].is_null(), "como el estilo");
        // Una v12 lee la suya, acotada; una rota no rompe nada.
        let s = serde_json::from_str::<Settings>(
            r##"{"settings_version":12,"style":"Smoke","skin":{"name":"Mía","ink":"#FFF4E0","shoulders":99}}"##,
        )
        .unwrap()
        .sanitized();
        assert_eq!(s.skin.name, "Mía");
        assert_eq!(s.skin.ink, "#FFF4E0");
        assert_eq!(s.skin.shoulders, crate::skin::SHOULDERS_RANGE.1);
        let s = serde_json::from_str::<Settings>(r#"{"settings_version":12,"skin":"rojo"}"#)
            .unwrap()
            .sanitized();
        assert_eq!(s.skin, Skin::default());
    }

    #[test]
    fn the_song_notice_asks_for_media() {
        let mut s = Settings::default();
        s.pages.music = false;
        s.closed.right = crate::closed_layout::Piece::Nothing;
        assert!(!needs(&s).media);
        s.alerts.song = true;
        assert!(needs(&s).media);
    }

    #[test]
    fn gestures_ask_for_their_services() {
        let mut s = Settings::default();
        s.pages.music = false;
        s.huds.volume = false;
        s.closed.right = crate::closed_layout::Piece::Nothing;
        assert!(!needs(&s).media && !needs(&s).audio);
        s.actions.middle_click = Action::PlayPause;
        assert!(needs(&s).media);
        s.actions.wheel = Wheel::Volume;
        assert!(needs(&s).audio);
    }

    #[test]
    fn an_impossible_value_falls_back_to_default() {
        let s: Settings = serde_json::from_str(
            r#"{"settings_version":2,"hover":"Sideways","style":7,"pomodoro":{"focus_min":"x"},"huds":{"volume":false}}"#,
        )
        .unwrap();
        assert_eq!(s.hover, HoverOpen::Normal);
        assert_eq!(s.style, Style::Classic);
        assert_eq!(s.pomodoro.focus_min, 25);
        assert!(!s.huds.volume && s.huds.brightness);
    }

    #[test]
    fn missing_fields_take_defaults() {
        let s: Settings = serde_json::from_str(r#"{"settings_version":1,"minimal":true}"#).unwrap();
        assert!(s.minimal);
        assert_eq!(s.water.goal_ml, 1500);
        assert_eq!(s.displays, Displays::default());
        assert!(!s.follow_rusty_skin, "un archivo de antes no sigue la skin de Rusty Files");
        let s: Settings = serde_json::from_str(r#"{"follow_rusty_skin":true}"#).unwrap();
        assert!(s.follow_rusty_skin);
        let s: Settings = serde_json::from_str(r#"{"follow_rusty_skin":"sí"}"#).unwrap();
        assert!(!s.follow_rusty_skin, "un valor ilegible toma el de serie");
    }

    #[test]
    fn v5_file_keeps_devices_off() {
        let s: Settings = serde_json::from_str(r#"{"settings_version":5,"notices":{"headphones":false}}"#).unwrap();
        let s = s.sanitized();
        assert!(!s.devices.enabled);
        assert!(s.devices.in_bar && s.devices.low_alert);
        assert_eq!(s.devices.low_threshold, 15);
        assert!(!s.pages.devices);
        let n = needs(&s);
        assert!(!n.devices);
        assert_eq!(n.bluetooth, s.notices.headphones);
        assert_eq!(s.settings_version, SETTINGS_VERSION);
    }

    #[test]
    fn v5_order_gets_devices_last() {
        let s: Settings =
            serde_json::from_str(r#"{"settings_version":5,"pages":{"order":["todo","music","pomodoro","water","shelf","apps"]}}"#).unwrap();
        assert_eq!(s.pages.order.keys().first(), Some(&"todo"));
        assert_eq!(s.pages.order.keys()[5..], ["devices", "clipboard", "desktops", "resources"]);
    }

    #[test]
    fn a_file_from_the_apps_drawer_era_loads_without_it() {
        // D146: el cajón de aplicaciones se quitó. Su página, su interruptor
        // y su lista se ignoran al leer y no vuelven a escribirse.
        let s: Settings = serde_json::from_str(
            r#"{"settings_version":6,"pages":{"apps":true,"shelf":false,"order":["apps","todo","music"]},
                "apps":{"items":[{"path":"C:\\x\\A.lnk","name":"A"}]}}"#,
        )
        .unwrap();
        let s = s.sanitized();
        assert!(!s.pages.shelf, "lo demás de la página se conserva");
        assert_eq!(s.pages.order.keys()[..2], ["todo", "music"]);
        let json = serde_json::to_string(&s).unwrap();
        assert!(!json.contains("apps"), "{json}");
    }

    #[test]
    fn a_file_without_the_clipboard_gets_it_on_and_unsaved() {
        // D142: la página nueva aparece encendida y al final; el historial
        // no se guarda en disco hasta que se pida.
        let s: Settings = serde_json::from_str(r#"{"settings_version":6,"pages":{"music":true}}"#).unwrap();
        let s = s.sanitized();
        assert!(s.pages.clipboard);
        assert!(!s.keep_clipboard);
        assert!(needs(&s).clipboard);
        let mut off = s.clone();
        off.pages.clipboard = false;
        assert!(!needs(&off).clipboard, "apagada, nadie escucha el portapapeles");
        let s: Settings = serde_json::from_str(r#"{"pages":{"clipboard":"x"},"keep_clipboard":3}"#).unwrap();
        assert!(s.pages.clipboard && !s.keep_clipboard, "lo imposible toma el de serie");
    }

    #[test]
    fn threshold_is_clamped() {
        let mut s = Settings::default();
        s.devices.low_threshold = 2;
        assert_eq!(s.clone().sanitized().devices.low_threshold, 5);
        s.devices.low_threshold = 90;
        assert_eq!(s.sanitized().devices.low_threshold, 50);
    }

    #[test]
    fn hidden_ids_are_cleaned() {
        let mut s = Settings::default();
        s.devices.hidden = vec!["ctr:a".into(), "".into(), "ctr:a".into(), "ctr:b".into()];
        assert_eq!(s.sanitized().devices.hidden, vec!["ctr:a".to_string(), "ctr:b".to_string()]);
    }

    #[test]
    fn devices_need_bluetooth() {
        let mut s = Settings::default();
        s.notices.headphones = false;
        s.devices.enabled = true;
        let n = needs(&s);
        assert!(n.devices && n.bluetooth);
    }

    #[test]
    fn round_trip_v6() {
        let mut s = Settings::default();
        s.devices.enabled = true;
        s.devices.hidden = vec!["hid:046D:C52B".into()];
        s.pages.devices = true;
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn round_trips_through_json() {
        let mut s = Settings::default();
        s.displays.only(DisplayRef {
            id: "A".into(),
            name: r"\\.\DISPLAY2".into(),
        });
        s.language = "es-ES".to_string();
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn a_file_from_a_newer_version_is_recognised() {
        let s: Settings = serde_json::from_str(r#"{"settings_version":99,"future_field":true}"#).unwrap();
        assert!(s.from_a_newer_version());
        assert!(!Settings::default().from_a_newer_version());
        // Sanear no borra la evidencia antes de que la app decida no escribir.
        assert!(!s.clone().sanitized().from_a_newer_version());
    }

    #[test]
    fn the_defaults_are_still_the_ones_everyone_had() {
        // Los de serie nuevos los elige el propietario; hasta entonces,
        // iguales (D182). Cuando los elija, este test pasa a listar lo que
        // cambia.
        assert_eq!(Settings::default(), Settings::legacy());
    }

    #[test]
    fn a_new_install_from_rusty_files_follows_it_and_an_update_does_not() {
        let _addon = crate::addon::scoped(true);
        let want = Settings {
            follow_rusty_skin: true,
            ..Settings::legacy()
        };
        assert_eq!(Settings::default(), want, "solo cambia eso (D388)");
        assert!(Settings::default().follows_rusty());
        // Quien ya usaba Notchi se queda como estaba, lo hubiera elegido o no.
        let old = |text: &str| serde_json::from_str::<Settings>(text).unwrap().sanitized();
        assert!(!old(r#"{"settings_version":6}"#).follow_rusty_skin);
        assert!(!old(r#"{"settings_version":23,"follow_rusty_skin":false}"#).follow_rusty_skin);
        assert!(old(r#"{"settings_version":23,"follow_rusty_skin":true}"#).follow_rusty_skin);
    }

    #[test]
    fn a_style_of_notchi_only_turns_off_the_material() {
        let _addon = crate::addon::scoped(true);
        let mut s = Settings::default();
        assert!(s.follows_rusty() && s.follows_rusty_material());
        s.choose_own_style(Style::Frost);
        assert_eq!(s.style, Style::Frost);
        assert!(s.follows_rusty() && !s.follows_rusty_material());
        assert!(s.follow_rusty_skin && s.rusty.accent && s.rusty.font && s.rusty.text_size);
        // Se vuelve con la baldosa de Rusty Files, y el estilo propio espera.
        s.choose_rusty();
        assert!(s.follows_rusty_material() && s.style == Style::Frost);
        // Con todo apagado no se sigue, y las filas siguen ahí para volver.
        s.rusty = Parts {
            material: false,
            accent: false,
            font: false,
            text_size: false,
        };
        assert!(s.chose_rusty() && !s.follows_rusty() && !needs(&s).look);
        // Quien no sigue a Rusty Files no pierde nada por elegir un estilo.
        let mut own = Settings::legacy();
        own.choose_own_style(Style::Smoke);
        assert_eq!(own.rusty, Parts::default());
    }

    #[test]
    fn with_an_older_rusty_files_only_the_parts_it_shows_count() {
        // Sin `look.json` solo salen el material y el acento: apagarlos es
        // dejar de seguirlo, y lo que no se ve no entra solo después (D482).
        let _addon = crate::addon::scoped(true);
        crate::addon::set_look_known(false);
        let mut s = Settings::default();
        let was = s.follows_rusty();
        (s.rusty.material, s.rusty.accent) = (false, false);
        assert!(was && !s.follows_rusty() && !needs(&s).look);
        let kept = s.clone();
        s.drop_hidden_parts(was);
        assert!(!s.rusty.any(true));
        crate::addon::set_look_known(true);
        assert!(!s.follows_rusty(), "Rusty Files se actualiza y no entra nada");
        // Si no los apagó aquí, lo guardado no se toca: puede ser de otro día,
        // con un Rusty Files que sí los enseñaba.
        crate::addon::set_look_known(false);
        let mut other = kept.clone();
        other.drop_hidden_parts(false);
        assert_eq!(other, kept);
        // Un estilo de Notchi, si era lo último que quedaba, también.
        let mut s = Settings::default();
        s.rusty.accent = false;
        s.choose_own_style(Style::Smoke);
        assert!(!s.rusty.any(true));
        // Con el acento encendido se sigue, y las partes que no salen esperan.
        let mut s = Settings::default();
        s.choose_own_style(Style::Smoke);
        assert!(s.follows_rusty() && s.rusty.font && s.rusty.text_size);
        // Con `look.json` se ven las cuatro: cada una es cosa del usuario.
        crate::addon::set_look_known(true);
        let mut s = Settings::default();
        s.rusty.accent = false;
        s.choose_own_style(Style::Smoke);
        assert!(s.follows_rusty() && s.rusty.font && s.rusty.text_size);
        crate::addon::set_look_known(false);
    }

    #[test]
    fn a_file_from_before_the_material_keeps_what_it_showed() {
        // v24 a v27 sin la clave: el fondo ya venía de Rusty Files (D481).
        let _addon = crate::addon::scoped(true);
        let read = |t: &str| serde_json::from_str::<Settings>(t).unwrap().sanitized();
        let on = read(r#"{"settings_version":24,"follow_rusty_skin":true,"style":"Smoke","rusty":{"accent":false}}"#);
        assert!(on.follows_rusty_material() && !on.rusty.accent);
        // Quien eligió un estilo suyo no sigue a nadie, y así se queda.
        let own = read(r#"{"settings_version":24,"follow_rusty_skin":false,"style":"Liquid"}"#);
        assert!(!own.follows_rusty() && own.style == Style::Liquid);
    }

    #[test]
    fn v24_brings_the_parts_of_rusty_files_all_on() {
        let old = serde_json::from_str::<Settings>(r#"{"settings_version":23,"follow_rusty_skin":true}"#).unwrap();
        assert_eq!(old.sanitized().rusty, Parts::default());
        let some = r#"{"rusty":{"accent":false,"font":"no","text_size":false,"other":1}}"#;
        let some = serde_json::from_str::<Settings>(some).unwrap().sanitized();
        let want = Parts {
            material: true,
            accent: false,
            font: true,
            text_size: false,
        };
        assert_eq!(some.rusty, want, "lo que no se entiende, encendido");
        assert_eq!(serde_json::from_str::<Settings>(r#"{"rusty":7}"#).unwrap().rusty, Parts::default());
        let out = serde_json::to_value(&some).unwrap();
        assert_eq!(
            out["rusty"],
            serde_json::json!({"material": true, "accent": false, "font": true, "text_size": false})
        );
        assert_eq!(serde_json::from_value::<Settings>(out).unwrap(), some);
    }

    #[test]
    fn a_missing_key_takes_the_old_value_and_v13_opens_the_same() {
        // Un archivo que ya existe nunca toma los de serie nuevos: lo que le
        // falta se rellena con lo de siempre.
        let s: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(s, Settings::legacy());
        let s = serde_json::from_str::<Settings>(r#"{"settings_version":13,"scale":1.2,"style":"Smoke"}"#)
            .unwrap()
            .sanitized();
        let want = Settings {
            scale: 1.2,
            style: Style::Smoke,
            ..Settings::legacy()
        };
        assert_eq!(s, want);
        // Venía de antes: la bienvenida sigue sin hacer (D320) y el aspecto
        // nuevo, por ofrecer.
        assert!(!s.welcome_done);
        assert_eq!(s.look_offered, 0);
        let s: Settings = serde_json::from_str(r#"{"settings_version":14,"welcome_done":"x","look_offered":-3}"#).unwrap();
        assert!(!s.welcome_done, "uno que no se entiende vale como el que falta");
        assert_eq!(s.look_offered, 0);
        let s: Settings = serde_json::from_str(r#"{"settings_version":14,"welcome_done":true,"look_offered":2}"#).unwrap();
        assert!(s.welcome_done);
        assert_eq!(s.look_offered, 2);
    }

    #[test]
    fn who_updates_has_no_version_seen_and_wants_the_news() {
        // La v21 (D200): lo que falta o no se entiende es "aún no vio
        // ninguna", con la opción encendida; lo demás no cambia.
        let v20 = r#"{"settings_version":20,"scale":1.2}"#;
        let s = serde_json::from_str::<Settings>(v20).unwrap().sanitized();
        let want = Settings {
            scale: 1.2,
            ..Settings::legacy()
        };
        assert_eq!(s, want);
        assert_eq!(
            (s.settings_version, s.news_seen.as_str(), s.news_on_update),
            (SETTINGS_VERSION, "", true)
        );
        let odd = r#"{"settings_version":21,"news_seen":3,"news_on_update":"x"}"#;
        let s: Settings = serde_json::from_str(odd).unwrap();
        assert_eq!((s.news_seen.as_str(), s.news_on_update), ("", true));
        let kept = r#"{"settings_version":21,"news_seen":"0.3.0","news_on_update":false}"#;
        let s = serde_json::from_str::<Settings>(kept).unwrap().sanitized();
        assert_eq!((s.news_seen.as_str(), s.news_on_update), ("0.3.0", false));
    }

    #[test]
    fn v12_opens_with_everything_as_before() {
        // Las opciones de la v13 (fase 8) salen como era todo hasta ahora.
        let s = serde_json::from_str::<Settings>(r#"{"settings_version":12,"water":{"sip_ml":300},"todo":{"snooze_min":5}}"#)
            .unwrap()
            .sanitized();
        assert_eq!(s.settings_version, SETTINGS_VERSION);
        assert!(s.pomodoro_presets.is_empty());
        assert_eq!(s.water.sips(), vec![300], "un solo botón, el de siempre");
        assert_eq!(s.todo.show, TodoShow::TodayOverdue);
        assert_eq!(s.todo.default_list, 0);
        assert_eq!(s.todo.lead_minutes(), 0, "a la hora");
        assert_eq!(s.shelf_click, ShelfClick::Open);
        assert_eq!(s.mascot_character, MascotCharacter::Normal);
        assert_eq!(s.reduce_motion, ReduceMotion::Off);
        assert_eq!(s.battery_saver, BatterySaver::default());
        assert!(!s.saver_matters(), "sin piezas de recursos, nada que apagar");
        let out = serde_json::to_value(&s).unwrap();
        assert_eq!(out["todo"]["show"], "TodayOverdue");
        assert_eq!(out["battery_saver"]["glass"], false);
        assert_eq!(out["reduce_motion"], "Off");
    }

    #[test]
    fn v13_reads_its_own_and_survives_junk() {
        let s = serde_json::from_str::<Settings>(
            r#"{"settings_version":13,"todo":{"show":"Week","default_list":3,"lead":"Custom","lead_min":45},
                "shelf_click":"Reveal","mascot_character":"Restless","reduce_motion":"System",
                "battery_saver":{"glass":true,"mascot":true},"water":{"sip2_ml":500,"sip3_ml":20}}"#,
        )
        .unwrap()
        .sanitized();
        assert_eq!(s.todo.show, TodoShow::Week);
        assert_eq!(s.todo.default_list, 3);
        assert_eq!(s.todo.lead_minutes(), 45);
        assert_eq!(s.shelf_click, ShelfClick::Reveal);
        assert_eq!(s.mascot_character, MascotCharacter::Restless);
        assert_eq!(s.reduce_motion, ReduceMotion::System);
        assert!(s.battery_saver.glass && s.battery_saver.mascot);
        assert!(!s.battery_saver.equalizer && !s.battery_saver.devices);
        assert_eq!(s.water.sips(), vec![250, 500, 50], "un trago de menos de 50 ml sube a 50");
        let s = serde_json::from_str::<Settings>(
            r#"{"settings_version":13,"todo":{"show":7,"lead":"Ya"},"shelf_click":"x","battery_saver":"todo","pomodoro_presets":{"a":1}}"#,
        )
        .unwrap()
        .sanitized();
        assert_eq!(s.todo.show, TodoShow::TodayOverdue);
        assert_eq!(s.todo.lead, TodoLead::AtTime);
        assert_eq!(s.shelf_click, ShelfClick::Open);
        assert_eq!(s.battery_saver, BatterySaver::default());
        assert!(s.pomodoro_presets.is_empty());
    }

    #[test]
    fn sip_sizes_are_clamped_and_zero_means_no_button() {
        let mut s = Settings::default();
        s.water.sip2_ml = 5_000;
        s.water.sip3_ml = 0;
        let s = s.sanitized();
        assert_eq!(s.water.sips(), vec![250, 1_000]);
    }

    #[test]
    fn the_lead_comes_from_its_choice() {
        let mut t = TodoSettings::default();
        for (lead, min) in [
            (TodoLead::AtTime, 0),
            (TodoLead::Min5, 5),
            (TodoLead::Min10, 10),
            (TodoLead::Min15, 15),
            (TodoLead::Min30, 30),
        ] {
            t.lead = lead;
            assert_eq!(t.lead_minutes(), min);
        }
        t.lead = TodoLead::Custom;
        t.lead_min = 90;
        assert_eq!(t.lead_minutes(), 90);
        let mut s = Settings::default();
        s.todo.lead_min = 99_999;
        assert_eq!(s.sanitized().todo.lead_min, LEAD_MAX_MIN);
        let mut s = Settings::default();
        s.todo.lead_min = 0;
        assert_eq!(s.sanitized().todo.lead_min, 1);
    }

    #[test]
    fn own_presets_are_capped_and_cleaned() {
        let mut s = Settings::default();
        let mut p = PomodoroSettings {
            focus_min: 999,
            ..PomodoroSettings::default()
        };
        p.focus_name = "a\nb".into();
        s.pomodoro_presets = vec![p; crate::pomodoro::PRESETS_MAX + 3];
        let s = s.sanitized();
        assert_eq!(s.pomodoro_presets.len(), crate::pomodoro::PRESETS_MAX);
        assert_eq!(s.pomodoro_presets[0].focus_min, 120);
        assert_eq!(s.pomodoro_presets[0].focus_name, "ab");
    }

    #[test]
    fn reduce_motion_follows_windows_only_when_asked() {
        assert!(!ReduceMotion::Off.calm(false));
        assert!(ReduceMotion::On.calm(true));
        assert!(ReduceMotion::System.calm(false), "Windows sin animaciones");
        assert!(!ReduceMotion::System.calm(true));
    }

    #[test]
    fn the_battery_saver_only_acts_unplugged_and_on_what_is_marked() {
        assert!(on_battery(true, false));
        assert!(!on_battery(true, true));
        assert!(!on_battery(false, false), "un sobremesa no va con batería");
        let mut s = Settings::default();
        s.devices.enabled = true;
        s.mascot = true;
        s.closed.right = crate::closed_layout::Piece::Equalizer;
        s.closed.while_music.piece = crate::closed_layout::Piece::Equalizer;
        // Nada marcado: igual con y sin batería.
        assert_eq!(s.live(true), s);
        s.battery_saver = BatterySaver {
            glass: true,
            equalizer: true,
            mascot: true,
            devices: true,
            resources: true,
        };
        assert_eq!(s.live(false), s, "enchufado no cambia nada");
        let live = s.live(true);
        assert!(!live.mascot && !live.devices.enabled);
        assert_eq!(live.closed.right, crate::closed_layout::Piece::Nothing);
        assert_eq!(live.closed.while_music.piece, crate::closed_layout::Piece::Nothing);
        assert!(!needs(&live).devices);
        assert!(s.saver_now(true).glass && !s.saver_now(false).glass);
        // Solo lo marcado.
        s.battery_saver = BatterySaver {
            mascot: true,
            ..BatterySaver::default()
        };
        let live = s.live(true);
        assert!(!live.mascot && live.devices.enabled);
        assert_eq!(live.closed.right, crate::closed_layout::Piece::Equalizer);
        assert_eq!(s.closed_live(true), s.closed);
    }

    #[test]
    fn on_battery_the_resources_leave_the_closed_notch_unless_told_not_to() {
        use crate::closed_layout::Piece;
        use crate::resources::Kind;
        let mut s = Settings::default();
        assert!(s.battery_saver.resources && !s.saver_matters());
        s.closed.right = Piece::Resource(Kind::Cpu);
        s.closed.while_music.piece = Piece::Resource(Kind::Network);
        assert!(s.saver_matters() && s.closed_live(false) == s.closed);
        assert!(!s.closed_live(true).measures());
        assert_eq!(s.closed_live(true).center, s.closed.center);
        s.battery_saver.resources = false;
        assert!(!s.saver_matters() && s.closed_live(true) == s.closed);
        // Un archivo sin la clave, o con otra cosa en ella, la toma puesta.
        for (text, on) in [("{}", true), (r#"{"resources":"x"}"#, true), (r#"{"resources":false}"#, false)] {
            let b: BatterySaver = serde_json::from_str(text).unwrap();
            assert_eq!(b.resources, on, "{text}");
        }
    }

    #[test]
    fn on_battery_the_saver_also_stops_keep_measuring() {
        let mut s = Settings::default();
        s.resources.keep_measuring = true;
        assert!(!s.saver_matters(), "con la página apagada no mide nadie");
        s.pages.resources = true;
        assert!(s.saver_matters());
        let keeps = |s: &Settings, on_battery| {
            (
                s.resources_page(on_battery).keep_measuring,
                s.live(on_battery).resources.keep_measuring,
            )
        };
        assert_eq!((keeps(&s, false), keeps(&s, true)), ((true, true), (false, false)));
        assert!(s.resources_page(true).on, "la página se abre a mano: sigue");
        s.battery_saver.resources = false;
        assert!(
            !s.saver_matters() && keeps(&s, true) == (true, true),
            "si el usuario lo quiere así, sigue"
        );
        // Con ella apagada, el ahorro no enciende nada.
        (s.battery_saver.resources, s.resources.keep_measuring) = (true, false);
        assert!(!s.saver_matters() && keeps(&s, false) == (false, false));
    }

    #[test]
    fn a_v24_file_gets_the_desktops_page_off_and_last() {
        let text = r#"{"settings_version":24,"rusty":{"font":false},"pages":{"music":false,"order":["water","music"]},
            "displays":{"show":"chosen","chosen":[{"id":"x","name":"DELL"}]}}"#;
        let s = serde_json::from_str::<Settings>(text).unwrap().sanitized();
        assert_eq!(s.settings_version, SETTINGS_VERSION);
        assert!(!s.pages.desktops && !s.pages.music, "lo demás se queda como estaba");
        assert_eq!(s.pages.order.keys()[..2], ["water", "music"]);
        assert_eq!(s.pages.order.keys()[7..], ["desktops", "resources"]);
        assert_eq!((s.displays.chosen.len(), &s.desktops), (1, &DesktopPrefs::default()));
        assert!(s.rusty.accent && !s.rusty.font, "lo de la v24 no se toca");
        // Y la suya va y vuelve, cosas raras incluidas (D103).
        let text = r#"{"settings_version":25,"scale":1.2,"pages":{"desktops":true},"desktops":{"titles":false,"show":"main"}}"#;
        let s = serde_json::from_str::<Settings>(text).unwrap().sanitized();
        assert!(s.pages.desktops && !s.desktops.titles && s.desktops.show == crate::displays::Show::Main);
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.sanitized(), s);
        let odd = r#"{"scale":1.2,"pages":{"desktops":"x"},"desktops":[1]}"#;
        let s: Settings = serde_json::from_str(odd).unwrap();
        assert_eq!((s.scale, s.pages.desktops, &s.desktops), (1.2, false, &DesktopPrefs::default()));
    }

    #[test]
    fn a_v25_file_gains_the_resources_and_keeps_the_rest() {
        // Escrito por la v25, con Escritorios y las partes de Rusty Files
        // cambiados a mano.
        let v25 = include_str!("../tests/settings/v25.json");
        let was: serde_json::Value = serde_json::from_str(v25).unwrap();
        let s = serde_json::from_str::<Settings>(v25).unwrap().sanitized();
        assert!(!s.pages.resources && s.resources == ResourcePrefs::default());
        assert!(s.pages.desktops && !s.desktops.titles && s.desktops.chosen.len() == 1 && !s.rusty.font);
        // Sin lo que añade la v26 y el material de Rusty Files, que entró
        // después sin subir de versión (D481), el archivo es el mismo.
        let mut now: serde_json::Value = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(now["rusty"].as_object_mut().unwrap().remove("material"), Some(true.into()));
        let order = now["pages"]["order"].as_array_mut().unwrap();
        assert_eq!(order.pop().unwrap(), "resources", "la última");
        assert_eq!(now["pages"].as_object_mut().unwrap().remove("resources"), Some(false.into()));
        assert!(now.as_object_mut().unwrap().remove("resources").is_some());
        let saver = now["battery_saver"].as_object_mut().unwrap();
        assert_eq!(saver.remove("resources"), Some(true.into()));
        assert_eq!(
            (&was["settings_version"], &now["settings_version"]),
            (&25.into(), &SETTINGS_VERSION.into())
        );
        now["settings_version"] = 25.into();
        let visualizer = now.as_object_mut().unwrap().remove("visualizer").unwrap();
        assert_eq!(
            serde_json::from_value::<crate::equalizer::Visualizer>(visualizer).unwrap(),
            Default::default()
        );
        // Ni lo de la v27: la carátula de una canción (D461).
        assert_eq!(now["closed"].as_object_mut().unwrap().remove("cover"), Some(true.into()));
        // Ni lo de la v33: cuánto se queda en pausa (D612).
        for (key, wait) in [("cover_pause", "10"), ("cover_pause_battery", "3")] {
            assert_eq!(now["closed"].as_object_mut().unwrap().remove(key), Some(wait.into()));
        }
        // Ni lo de la v28: ir a lo que suena (D526, D527).
        for key in ["song_opens_app", "song_opens_tab"] {
            assert_eq!(now.as_object_mut().unwrap().remove(key), Some(true.into()));
        }
        // Ni lo de la v29: los reproductores (D531).
        assert_eq!(now.as_object_mut().unwrap().remove("players"), Some(serde_json::json!([])));
        // Ni lo de la v32: cómo se escribe cada pieza.
        assert_eq!(
            now["closed"].as_object_mut().unwrap().remove("formats"),
            Some(serde_json::json!({}))
        );
        // Ni lo de la v31: cómo se escribe cada cosa.
        assert!(now.as_object_mut().unwrap().remove("shown_as").is_some());
        assert_eq!(now, was);
    }

    #[test]
    fn a_v28_file_has_every_player_in_automatic() {
        use crate::players::{use_of, Use};
        let read = |t: &str| serde_json::from_str::<Settings>(t).unwrap().sanitized();
        let s = read(r#"{"settings_version":28,"scale":1.2,"song_opens_tab":false}"#);
        assert_eq!((s.settings_version, s.scale, s.song_opens_tab), (SETTINGS_VERSION, 1.2, false));
        assert!(s.players.is_empty());
        // Uno que no se entiende se pierde solo, y no el archivo (D103).
        let s = read(
            r#"{"settings_version":29,"scale":1.2,"players":[{"app":"MSEdge","name":"Edge","use":"never"},
                {"app":"x","use":"loud"},7,{"app":"Spotify.exe","use":"preferred"}]}"#,
        );
        assert_eq!((s.players.len(), s.scale), (2, 1.2));
        assert_eq!(use_of(&s.players, "MSEdge"), Use::Never);
        assert_eq!(use_of(&s.players, "Spotify.exe"), Use::Preferred);
        assert_eq!(read(&serde_json::to_string(&s).unwrap()), s);
        assert!(read(r#"{"settings_version":29,"players":"x"}"#).players.is_empty());
    }

    #[test]
    fn an_older_file_shows_everything_as_it_did() {
        use crate::shown_as::{ShownAs, Thing};
        let read = |t: &str| serde_json::from_str::<Settings>(t).unwrap().sanitized();
        for v in [6, 28, 30] {
            let s = read(&format!(r#"{{"settings_version":{v},"scale":1.2}}"#));
            assert_eq!((s.settings_version, s.scale), (SETTINGS_VERSION, 1.2));
            assert_eq!(s.shown_as, ShownAs::default(), "v{v}");
        }
        let s = read(r#"{"settings_version":31,"shown_as":{"hud_level":"percent","hud_caps":7}}"#);
        assert_eq!((s.shown_as.get(Thing::HudLevel), s.shown_as.get(Thing::HudCaps)), (3, 0));
        assert_eq!(read(&serde_json::to_string(&s).unwrap()), s);
    }

    #[test]
    fn the_cover_of_a_song_comes_once_and_can_be_turned_off() {
        let read = |t: &str| serde_json::from_str::<Settings>(t).unwrap().sanitized();
        let v26 = |left: &str, music: &str, video: &str| {
            let rule = |p: &str| format!(r#"{{"piece":"{p}","slot":"left"}}"#);
            let (music, video) = (rule(music), rule(video));
            read(&format!(
                r#"{{"settings_version":26,"closed":{{"left":"{left}","while_music":{music},"while_video":{video}}}}}"#
            ))
        };
        let s = v26("battery", "nothing", "video_thumb");
        assert_eq!((s.settings_version, s.closed.cover), (SETTINGS_VERSION, true));
        // Quien la quita ya en la v27 no la recupera al abrir otra vez.
        let mut off = s;
        off.closed.cover = false;
        assert!(!read(&serde_json::to_string(&off).unwrap()).closed.cover);
        // Quien ya había tocado ese sitio se queda como estaba.
        assert!(!v26("battery", "nothing", "nothing").closed.cover, "sin miniatura del vídeo");
        assert!(!v26("battery", "song", "video_thumb").closed.cover, "algo con música");
        assert!(!v26("date", "nothing", "video_thumb").closed.cover, "otra pieza ahí");
    }

    #[test]
    fn an_older_file_keeps_the_paused_cover_for_the_usual_time() {
        use crate::closed_layout::CoverPause::{AtOnce, Never, Ten, Three};
        let read = |t: &str| serde_json::from_str::<Settings>(t).unwrap().sanitized();
        let waits = |s: &Settings| (s.closed.cover_pause, s.closed.cover_pause_battery);
        // Quien la había apagado la sigue teniendo apagada.
        let s = read(r#"{"settings_version":32,"closed":{"cover":false}}"#);
        assert_eq!(
            (s.settings_version, s.closed.cover, waits(&s)),
            (SETTINGS_VERSION, false, (Ten, Three))
        );
        // Lo que no se conoce vale el de serie, cada uno el suyo (D103).
        let s = read(r#"{"settings_version":33,"closed":{"cover_pause":"soon","cover_pause_battery":7}}"#);
        assert_eq!(waits(&s), (Ten, Three));
        let mut s = read(r#"{"settings_version":33,"closed":{"cover_pause":"never","cover_pause_battery":"at_once"}}"#);
        assert_eq!(waits(&s), (Never, AtOnce));
        assert_eq!(read(&serde_json::to_string(&s).unwrap()), s);
        crate::settings_edit::reset_section(&mut s, crate::settings_schema::Section::ClosedNotch);
        assert_eq!(waits(&s), (Ten, Three));
    }

    #[test]
    fn a_v28_file_keeps_its_pieces_as_they_were_and_can_write_them_otherwise() {
        use crate::closed_formats::{Format, Formats};
        use crate::resources::Kind;
        let read = |t: &str| serde_json::from_str::<Settings>(t).unwrap().sanitized();
        let s = read(r#"{"settings_version":28,"closed":{"left":"cpu","right":"counter=7"},"counters":[{"id":7}]}"#);
        assert_eq!((s.settings_version, s.closed.formats), (SETTINGS_VERSION, Formats::default()));
        assert_eq!(s.closed.left, Piece::Resource(Kind::Cpu));
        let mut s = s;
        s.closed.formats.set(Piece::Resource(Kind::Cpu), Format::Number);
        s.closed.formats.set(Piece::Counter(7), Format::OfTotal);
        assert_eq!(s.resource_units().pieces[Kind::Cpu as usize], Format::Number);
        assert_eq!(s.resources.units().pieces, [Format::Full; 8], "la página no cambia");
        let back = read(&serde_json::to_string(&s).unwrap());
        assert_eq!(back, s);
        // El de un contador borrado se va con él.
        let mut s = back;
        s.counters.clear();
        let s = s.sanitized();
        assert_eq!(s.closed.formats.get(Piece::Counter(7)), Format::Full);
        assert_eq!(s.closed.formats.get(Piece::Resource(Kind::Cpu)), Format::Number);
    }

    #[test]
    fn a_v27_file_goes_to_what_plays_and_can_stop_it() {
        let read = |t: &str| serde_json::from_str::<Settings>(t).unwrap().sanitized();
        let s = read(r#"{"settings_version":27,"scale":1.2,"closed":{"cover":false}}"#);
        assert_eq!((s.settings_version, s.scale), (SETTINGS_VERSION, 1.2));
        assert!(
            s.song_opens_app && s.song_opens_tab && !s.closed.cover,
            "lo demás se queda como estaba"
        );
        let mut off = s;
        (off.song_opens_app, off.song_opens_tab) = (false, false);
        let off = read(&serde_json::to_string(&off).unwrap());
        assert!(!off.song_opens_app && !off.song_opens_tab);
        // Quien viene de la 0.2.0 las tiene encendidas, como una instalación
        // nueva; apagar la primera apaga la segunda, que recuerda lo suyo.
        for mut s in [read(r#"{"settings_version":6}"#), Settings::default()] {
            assert!(s.song_opens_app && s.goes_to_tab());
            s.song_opens_app = false;
            assert!(!s.goes_to_tab() && s.song_opens_tab);
        }
        // Lo que no se puede leer vuelve al de serie (D103).
        assert!(read(r#"{"settings_version":28,"song_opens_app":"no"}"#).song_opens_app);
    }

    #[test]
    fn a_v23_file_gets_the_resources_page_off_and_last() {
        let text = r#"{"settings_version":23,"pages":{"music":false,"order":["water","music"]}}"#;
        let s = serde_json::from_str::<Settings>(text).unwrap().sanitized();
        assert_eq!(s.settings_version, SETTINGS_VERSION);
        assert!(!s.pages.resources && !s.pages.music, "lo demás se queda como estaba");
        assert_eq!(s.pages.order.keys()[..2], ["water", "music"]);
        assert_eq!(s.pages.order.keys().last(), Some(&"resources"));
        assert_eq!(s.resources, ResourcePrefs::default());
        // Y la suya va y vuelve, cosas raras incluidas (D103).
        let text = r#"{"settings_version":26,"scale":1.2,"pages":{"resources":true},
            "resources":{"show":["disk","cpu"],"every_s":5,"gpu":"a"}}"#;
        let s = serde_json::from_str::<Settings>(text).unwrap().sanitized();
        assert!(s.pages.resources && s.resources.every_s == 5 && s.resources.gpu == "a");
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.sanitized(), s);
        let odd = r#"{"scale":1.2,"pages":{"resources":"x"},"resources":[1]}"#;
        let s: Settings = serde_json::from_str(odd).unwrap();
        assert_eq!((s.scale, s.pages.resources, &s.resources), (1.2, false, &ResourcePrefs::default()));
    }

    #[test]
    fn a_v21_file_keeps_its_formats_and_its_titles_still() {
        let text = r#"{"settings_version":21,"time_format":"H12","date_format":"Numeric","formats":{"am_pm":"Lower"}}"#;
        let s = serde_json::from_str::<Settings>(text).unwrap().sanitized();
        assert_eq!((s.settings_version, s.scroll_titles), (SETTINGS_VERSION, false));
        assert_eq!((s.time_format, s.date_format), (TimeFormat::H12, DateFormat::Numeric));
        assert_eq!(s.format_overrides().am_pm, Some(["am", "pm"]));
        for (value, on) in [("true", true), ("7", false), ("\"sí\"", false)] {
            let text = format!(r#"{{"settings_version":22,"scroll_titles":{value}}}"#);
            let s = serde_json::from_str::<Settings>(&text).unwrap().sanitized();
            assert_eq!(s.scroll_titles, on, "{value}");
        }
    }

    #[test]
    fn a_v19_file_keeps_its_formats() {
        let text =
            r#"{"settings_version":19,"time_format":"H12","date_format":"Short","first_weekday":"Sunday","workdays":31,"units":"Us"}"#;
        let s = serde_json::from_str::<Settings>(text).unwrap().sanitized();
        assert_eq!((s.settings_version, &s.formats), (SETTINGS_VERSION, &FormatPrefs::default()));
        assert_eq!((s.time_format, s.date_format), (TimeFormat::H12, DateFormat::Short));
        assert_eq!((s.first_weekday, s.workdays, s.units), (FirstWeekday::Sunday, 31, Units::Us));
        // Y uno de la v20 con cosas raras sale entero.
        let text = r#"{"settings_version":20,"time_format":"Custom","units":"Cups","first_weekday":"Friday","workdays":133,
            "formats":{"time_pattern":"H.mm","digits":"Thai","calendar":"Nope","region":"ja-JP"}}"#;
        let s = serde_json::from_str::<Settings>(text).unwrap().sanitized();
        let o = s.format_overrides();
        assert_eq!((o.region.as_str(), o.time_pattern.as_deref()), ("ja-JP", Some("H.mm")));
        assert_eq!((o.first_day, o.workdays, o.calendar), (Some(5), Some(0b101), None));
        assert_eq!(s.workdays & WORKDAYS_OWN, WORKDAYS_OWN);
        let back = serde_json::from_str::<Settings>(&serde_json::to_string(&s).unwrap())
            .unwrap()
            .sanitized();
        assert_eq!(back, s);
    }
}
