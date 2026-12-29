//! Volumen maestro (Core Audio): avisos de cambio y ajuste desde el notch.
//!
//! Un hilo MTA propio posee el `IMMDeviceEnumerator` y el
//! `IAudioEndpointVolume` del dispositivo de salida por defecto (rol consola).
//! Los cambios de volumen llegan en un hilo del motor de audio por
//! [`VolumeCallback::OnNotify`], que solo toma un cerrojo breve, descarta
//! duplicados y dispositivos viejos, y envía `AppEvent::Volume`.
//! Los cambios de dispositivo por defecto llegan por [`DeviceClient`], que
//! solo despierta al hilo; el hilo se vuelve a enlazar al dispositivo nuevo
//! (Core Audio prohíbe (des)registrar desde sus propias devoluciones) e
//! informa de su estado. `set_volume` viaja por el mismo canal; lo que se
//! junta en la cola mientras el dispositivo atiende una orden se aplica de una
//! vez (`core::volume_ask`, D196).
//!
//! Coste en reposo: el hilo duerme en un `recv` bloqueante; nada sondea.

use crate::events::{AppEvent, EventSink};
use crate::sys::{lock, take_text, ComInit, Worker};
use notchi_core::volume_ask::VolumeAsk;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;

// Positive peak values never use the sign bit. Keep at most one request in flight.
const PENDING: u32 = 1 << 31;
const UNAVAILABLE: u32 = f32::INFINITY.to_bits();
use windows::core::{implement, Result, PCWSTR};
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl};
use windows::Win32::Media::Audio::{
    eConsole, eMultimedia, eRender, EDataFlow, ERole, IMMDevice, IMMDeviceEnumerator, IMMNotificationClient, IMMNotificationClient_Impl,
    MMDeviceEnumerator, AUDCLNT_E_DEVICE_INVALIDATED, AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;

/// Cuánto espera `Drop` a que el hilo se desregistre antes de soltarlo.
const STOP_TIMEOUT: Duration = Duration::from_millis(800);

/// Vigilante del volumen maestro. Al soltarlo se desregistra todo.
pub struct AudioService(Worker<Msg>, Arc<AtomicU32>);

impl AudioService {
    pub fn start(sink: EventSink) -> Result<Self> {
        let peak = Arc::new(AtomicU32::new(UNAVAILABLE));
        let out = peak.clone();
        let run = move |client_tx, rx| worker(sink, rx, client_tx, out);
        Worker::start("notchi-audio", "audio", Msg::Shutdown, STOP_TIMEOUT, run).map(|w| Self(w, peak))
    }

    pub fn sample(&self) -> Option<f32> {
        let old = self.1.fetch_or(PENDING, Ordering::Relaxed);
        if old & PENDING == 0 {
            self.0.send(Msg::Peak);
        }
        let v = f32::from_bits(old & !PENDING);
        v.is_finite().then_some(v)
    }

    /// Pone el volumen maestro (0..=1); nunca bloquea.
    pub fn set_volume(&self, level: f32) {
        self.0.send(Msg::Set(level));
    }

    /// Silencia o quita el silencio del volumen maestro; nunca bloquea.
    pub fn set_mute(&self, muted: bool) {
        self.0.send(Msg::Mute(muted));
    }
}

enum Msg {
    /// El dispositivo de salida por defecto (rol consola o multimedia) cambió.
    DefaultChanged,
    Peak,
    /// Poner el volumen maestro a este nivel (0..=1).
    Set(f32),
    /// Silenciar (true) o quitar el silencio.
    Mute(bool),
    Shutdown,
}

/// Lo que había en la cola al despertar el hilo, junto (D196).
#[derive(Debug, Default, PartialEq)]
struct Batch {
    ask: VolumeAsk,
    device_changed: bool,
    shutdown: bool,
    peak: bool,
}

impl Batch {
    fn collect(first: Msg, mut more: impl FnMut() -> Option<Msg>) -> Self {
        let mut b = Self::default();
        b.add(first);
        while let Some(msg) = more() {
            b.add(msg);
        }
        b
    }

    fn add(&mut self, msg: Msg) {
        match msg {
            Msg::Set(level) => self.ask.set(level),
            Msg::Mute(muted) => self.ask.mute(muted),
            Msg::DefaultChanged => self.device_changed = true,
            Msg::Peak => self.peak = true,
            Msg::Shutdown => self.shutdown = true,
        }
    }
}

// ---------------------------------------------------------------------------
// Publicación: deduplicación y filtro de dispositivos viejos, compartida con
// las devoluciones COM.

struct GateState {
    /// Sube en cada re-enlace; las devoluciones de dispositivos viejos se ignoran.
    generation: u32,
    /// Último informe (nivel en pasos de 1/10000, silenciado).
    last: Option<(u32, bool)>,
    /// Aún no llegó ningún informe de esta generación: el siguiente es el
    /// del dispositivo recién enlazado, no un cambio del usuario (D92).
    fresh: bool,
}

impl GateState {
    /// Qué informar por `level`/`muted` de la generación `generation`: nada
    /// si viene de un dispositivo viejo o repite el último informe.
    #[cfg(test)]
    fn accept(&mut self, generation: u32, level: f32, muted: bool) -> Option<(f32, bool)> {
        self.accept_user(generation, level, muted).map(|(l, m, _)| (l, m))
    }

    /// Como [`GateState::accept`], y si el informe es un cambio del usuario
    /// (todos menos el primero de cada generación).
    fn accept_user(&mut self, generation: u32, level: f32, muted: bool) -> Option<(f32, bool, bool)> {
        let level = if level.is_finite() { level.clamp(0.0, 1.0) } else { 0.0 };
        let key = ((level * 10_000.0).round() as u32, muted);
        if self.generation != generation {
            return None;
        }
        let user = !std::mem::take(&mut self.fresh);
        if self.last == Some(key) {
            return None;
        }
        self.last = Some(key);
        Some((level, muted, user))
    }
}

struct Gate {
    sink: EventSink,
    state: Mutex<GateState>,
}

impl Gate {
    fn lock(&self) -> MutexGuard<'_, GateState> {
        // Un cerrojo envenenado solo significa que otro hilo falló a medias;
        // los dos campos planos siguen teniendo sentido.
        lock(&self.state)
    }

    fn generation(&self) -> u32 {
        self.lock().generation
    }

    /// Empieza una generación nueva (antes de enlazar otro dispositivo).
    fn next_generation(&self) -> u32 {
        let mut s = self.lock();
        s.generation = s.generation.wrapping_add(1);
        s.fresh = true;
        s.generation
    }

    /// Informa de `level`/`muted` salvo que venga de un dispositivo viejo o
    /// repita el último informe. Barato: un cerrojo, sin reservar memoria en
    /// el camino del duplicado. Enviar con el cerrojo tomado mantiene los
    /// informes ordenados respecto a los re-enlaces.
    fn publish(&self, generation: u32, level: f32, muted: bool) {
        let mut s = self.lock();
        if let Some((level, muted, user)) = s.accept_user(generation, level, muted) {
            self.sink.send(AppEvent::Volume { level, muted, user });
        }
    }
}

// ---------------------------------------------------------------------------
// Devoluciones COM.

#[implement(IAudioEndpointVolumeCallback)]
struct VolumeCallback {
    gate: Arc<Gate>,
    generation: u32,
}

impl IAudioEndpointVolumeCallback_Impl for VolumeCallback_Impl {
    fn OnNotify(&self, pnotify: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        // SAFETY: Core Audio pasa null o una estructura válida mientras dura
        // esta llamada; solo se leen dos campos.
        if let Some(data) = unsafe { pnotify.as_ref() } {
            self.gate.publish(self.generation, data.fMasterVolume, data.bMuted.as_bool());
        }
        Ok(())
    }
}

#[implement(IMMNotificationClient)]
struct DeviceClient {
    tx: Sender<Msg>,
}

impl IMMNotificationClient_Impl for DeviceClient_Impl {
    fn OnDeviceStateChanged(&self, _id: &PCWSTR, _state: DEVICE_STATE) -> Result<()> {
        Ok(())
    }

    fn OnDeviceAdded(&self, _id: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn OnDeviceRemoved(&self, _id: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _id: &PCWSTR) -> Result<()> {
        // Nunca tocar Core Audio desde aquí: solo despertar al hilo.
        if flow == eRender && (role == eConsole || role == eMultimedia) {
            let _ = self.tx.send(Msg::DefaultChanged);
        }
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _id: &PCWSTR, _key: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Hilo de servicio.

/// El dispositivo que se escucha. El objeto de devolución vive (y queda
/// registrado) exactamente lo que dura este enlace.
struct Binding {
    id: String,
    device: IMMDevice,
    meter: std::cell::OnceCell<Option<IAudioMeterInformation>>,
    volume: IAudioEndpointVolume,
    callback: IAudioEndpointVolumeCallback,
}

impl Binding {
    /// Aplica lo pedido; el OnNotify que provoca pasa por el [`Gate`].
    fn apply(&self, ask: VolumeAsk) {
        if let Some(level) = ask.level {
            if let Err(e) = unsafe { self.volume.SetMasterVolumeLevelScalar(level, std::ptr::null()) } {
                crate::pwarn!("audio: setting the volume failed ({e})");
            }
        }
        if let Some(muted) = ask.muted {
            if let Err(e) = unsafe { self.volume.SetMute(muted, std::ptr::null()) } {
                crate::pwarn!("audio: setting mute failed ({e})");
            }
        }
    }

    fn unbind(self) {
        match unsafe { self.volume.UnregisterControlChangeNotify(&self.callback) } {
            // Un dispositivo desconectado ya no está, ni su registro.
            Err(e) if e.code() == AUDCLNT_E_DEVICE_INVALIDATED => {}
            Err(e) => crate::pwarn!("audio: UnregisterControlChangeNotify failed ({e})"),
            Ok(()) => {}
        }
    }
}

fn worker(sink: EventSink, rx: Receiver<Msg>, client_tx: Sender<Msg>, peak: Arc<AtomicU32>) {
    // Declarado primero para que se suelte el último, tras todo objeto COM.
    let com = ComInit::mta();
    if com.0.is_err() {
        crate::pwarn!("audio: CoInitializeEx failed ({:?})", com.0);
        return;
    }

    let enumerator: IMMDeviceEnumerator = match unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) } {
        Ok(e) => e,
        Err(e) => {
            crate::pwarn!("audio: MMDeviceEnumerator unavailable ({e}); volume disabled");
            return;
        }
    };

    let client: IMMNotificationClient = DeviceClient { tx: client_tx }.into();
    let client_registered = match unsafe { enumerator.RegisterEndpointNotificationCallback(&client) } {
        Ok(()) => true,
        Err(e) => {
            crate::pwarn!("audio: default-device notifications unavailable ({e})");
            false
        }
    };

    let gate = Arc::new(Gate {
        sink,
        state: Mutex::new(GateState {
            generation: 0,
            last: None,
            fresh: true,
        }),
    });
    // El primer informe hace de estado inicial, que la app muestra sin aviso.
    let mut binding = rebind(&enumerator, &gate, None);

    while let Ok(msg) = rx.recv() {
        let batch = Batch::collect(msg, || rx.try_recv().ok());
        if batch.shutdown {
            break;
        }
        if batch.device_changed {
            // Un cambio dispara una vez por rol; se atiende la ráfaga una vez.
            let before = gate.generation();
            binding = rebind(&enumerator, &gate, binding);
            if gate.generation() != before {
                peak.store(UNAVAILABLE, Ordering::Relaxed);
                // Lo pedido era para el dispositivo de antes: en el nuevo
                // podría sonar mucho más fuerte.
                continue;
            }
        }
        if let Some(b) = &binding {
            b.apply(batch.ask);
        }
        if batch.peak {
            // Both COM interfaces stay on the audio worker and expire on rebind.
            let level = binding.as_ref().and_then(|b| {
                let meter = b.meter.get_or_init(|| unsafe { b.device.Activate(CLSCTX_ALL, None).ok() });
                unsafe { meter.as_ref()?.GetPeakValue().ok() }
            });
            peak.store(level.map_or(UNAVAILABLE, f32::to_bits), Ordering::Relaxed);
        }
    }

    if let Some(b) = binding {
        b.unbind();
    }
    if client_registered {
        if let Err(e) = unsafe { enumerator.UnregisterEndpointNotificationCallback(&client) } {
            crate::pwarn!("audio: UnregisterEndpointNotificationCallback failed ({e})");
        }
    }
    // `client`, `enumerator` y luego `com` se sueltan aquí, en ese orden.
}

/// Enlaza con el dispositivo por defecto actual (salvo que sea el ya
/// enlazado) e informa de su estado.
fn rebind(enumerator: &IMMDeviceEnumerator, gate: &Arc<Gate>, current: Option<Binding>) -> Option<Binding> {
    let device = match unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) } {
        Ok(d) => d,
        Err(e) => {
            // Sin ningún dispositivo de salida (todos desconectados o desactivados).
            crate::pinfo!("audio: no default output device ({e})");
            gate.next_generation();
            if let Some(b) = current {
                b.unbind();
            }
            return None;
        }
    };
    let id = device_id(&device);
    if let Some(b) = &current {
        // El mismo dispositivo (repetición por rol de un cambio) y aún vivo.
        // Desconectar y reconectar rápido conserva el id pero invalida el
        // objeto viejo, que entonces falla esta lectura y se re-enlaza abajo.
        if !id.is_empty() && b.id == id && unsafe { b.volume.GetMasterVolumeLevelScalar() }.is_ok() {
            return current;
        }
    }

    // Una generación nueva acalla las devoluciones tardías del dispositivo viejo.
    let generation = gate.next_generation();
    if let Some(b) = current {
        b.unbind();
    }
    match bind(&device, id, gate, generation) {
        Ok(b) => {
            match unsafe { (b.volume.GetMasterVolumeLevelScalar(), b.volume.GetMute()) } {
                (Ok(level), Ok(muted)) => gate.publish(generation, level, muted.as_bool()),
                (Err(e), _) | (_, Err(e)) => crate::pwarn!("audio: reading the volume failed ({e})"),
            }
            Some(b)
        }
        Err(e) => {
            crate::pwarn!("audio: binding the default output device failed ({e})");
            None
        }
    }
}

fn bind(device: &IMMDevice, id: String, gate: &Arc<Gate>, generation: u32) -> Result<Binding> {
    let volume: IAudioEndpointVolume = unsafe { device.Activate(CLSCTX_ALL, None)? };
    let callback: IAudioEndpointVolumeCallback = VolumeCallback {
        gate: Arc::clone(gate),
        generation,
    }
    .into();
    unsafe { volume.RegisterControlChangeNotify(&callback)? };
    Ok(Binding {
        id,
        volume,
        callback,
        device: device.clone(),
        meter: Default::default(),
    })
}

/// El id del dispositivo ("" si no se puede leer).
fn device_id(device: &IMMDevice) -> String {
    // SAFETY: GetId devuelve una cadena terminada en NUL reservada con
    // CoTaskMemAlloc que es nuestra y se libera exactamente una vez.
    let id = unsafe { device.GetId().ok().and_then(|p| take_text(p)) };
    id.unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_queue_of_volume_steps_is_one_order() {
        // Un arrastre manda una orden por refresco; un dispositivo que tarda
        // más que eso las acumulaba, y el silencio esperaba detrás (D196).
        let mut queue = (1..40).map(|i| Msg::Set(i as f32 / 100.0)).chain([Msg::Mute(true)]);
        let b = Batch::collect(Msg::Set(0.0), || queue.next());
        assert_eq!((b.ask.level, b.ask.muted), (Some(0.39), Some(true)));
        assert!(!b.device_changed && !b.shutdown);
        // Un cambio de dispositivo o el cierre no se pierden por el camino.
        let mut queue = [Msg::DefaultChanged, Msg::Set(0.2), Msg::Shutdown].into_iter();
        let b = Batch::collect(Msg::DefaultChanged, || queue.next());
        assert!(b.device_changed && b.shutdown);
    }

    #[test]
    fn gate_drops_repeats_and_stale_generations() {
        let mut g = GateState {
            generation: 1,
            last: None,
            fresh: false,
        };
        assert_eq!(g.accept(1, 0.5, false), Some((0.5, false)));
        // El mismo informe seguido no se repite.
        assert_eq!(g.accept(1, 0.5, false), None);
        // Un cambio de silencio sí.
        assert_eq!(g.accept(1, 0.5, true), Some((0.5, true)));
        // Una generación vieja se ignora aunque traiga otro valor.
        assert_eq!(g.accept(0, 0.9, false), None);
        // Valores raros se acotan.
        assert_eq!(g.accept(1, 1.7, false), Some((1.0, false)));
        assert_eq!(g.accept(1, f32::NAN, false), Some((0.0, false)));
    }

    #[test]
    fn the_first_report_of_a_device_is_not_the_users() {
        let mut g = GateState {
            generation: 1,
            last: None,
            fresh: true,
        };
        // Lo primero tras enlazar un dispositivo (arranque o cambio del de
        // por defecto) no lo hizo el usuario: no saca el HUD (D92).
        assert!(!g.accept_user(1, 0.5, false).unwrap().2);
        assert!(g.accept_user(1, 0.6, false).unwrap().2);
        // Un primer informe repetido se descarta y aun así gasta la marca.
        g.fresh = true;
        assert_eq!(g.accept_user(1, 0.6, false), None);
        assert!(g.accept_user(1, 0.7, false).unwrap().2);
    }
}
