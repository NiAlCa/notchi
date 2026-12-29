//! Servicios: todo lo que habla con Windows fuera del hilo de UI o por
//! mensajes. Cada uno informa a la app solo a través de `EventSink`.

pub mod audio;
pub mod backdrop;
pub mod bluetooth;
pub mod brightness;
pub mod clipboard;
pub mod desktops;
pub mod fullscreen;
pub mod gamepad;
pub mod hid_battery;
pub mod http;
pub mod imaging;
pub mod keys;
pub mod look_watch;
pub mod lyrics;
pub mod media;
pub mod network;
pub mod power;
pub mod resources;
pub mod shelf_worker;
pub mod shell_hook;
pub mod sound;

use crate::commands::MediaCmd;
use crate::events::EventSink;
use crate::state::MediaSession;
use notchi_core::settings::ServiceNeeds;

/// Los servicios con hilo propio. Cada uno es opcional: si no arranca se
/// registra en el log y la app sigue sin esa función. Los que dependen de
/// los ajustes arrancan y se paran con `reconcile` (D105): lo apagado no
/// gasta.
#[derive(Default)]
pub struct Services {
    media: Option<media::MediaService>,
    /// Una prueba enseña una sesión simulada (D90): el servicio de verdad se
    /// queda parado, para que ni la tape ni reciba sus órdenes.
    simulated_media: bool,
    audio: Option<audio::AudioService>,
    lyrics: Option<lyrics::LyricsService>,
    /// Se guarda para que, al soltarlo, quite el gancho de teclado y pare su hilo.
    keys: Option<keys::KeysService>,
    /// Se guarda para que, al soltarlo, pare sus vigilantes y su hilo.
    bluetooth: Option<bluetooth::BluetoothService>,
    /// Se guarda para que, al soltarlo, quite su manejador de WinRT.
    network: Option<network::NetworkService>,
    /// La batería de los dispositivos HID (su hilo y su registro de llegadas).
    hid_battery: Option<hid_battery::HidBatteryService>,
    /// El vigilante del aspecto de Rusty Files; al soltarlo, deja de mirar.
    look: Option<look_watch::LookWatch>,
    /// Lo último que se dijo al Bluetooth de la batería de dispositivos.
    bt_devices: Option<bool>,
    /// El hilo de brillo ya arrancó (no se puede parar: D97; se silencia).
    brightness_started: bool,
}

/// El hilo actual hace trabajo de fondo sin prisa (letras, miniaturas, la
/// clave Run, soltar un servicio): Windows puede darle núcleos eficientes y
/// menos frecuencia (EcoQoS, O45). Nunca en el hilo de UI, el reloj de
/// frames, la copia del cristal ni los que anuncian un HUD.
pub fn background_thread() {
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadInformation, ThreadPowerThrottling, THREAD_POWER_THROTTLING_CURRENT_VERSION,
        THREAD_POWER_THROTTLING_EXECUTION_SPEED, THREAD_POWER_THROTTLING_STATE,
    };
    let state = THREAD_POWER_THROTTLING_STATE {
        Version: THREAD_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: THREAD_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: THREAD_POWER_THROTTLING_EXECUTION_SPEED,
    };
    // Antes de Windows 10 1709 no existe: se queda como está.
    let _ = unsafe {
        SetThreadInformation(
            GetCurrentThread(),
            ThreadPowerThrottling,
            &state as *const _ as *const std::ffi::c_void,
            std::mem::size_of::<THREAD_POWER_THROTTLING_STATE>() as u32,
        )
    };
}

/// Arranca un servicio, o lo anota en el log si no puede.
fn try_start<T, E: std::fmt::Display>(name: &str, what: &str, r: Result<T, E>) -> Option<T> {
    match r {
        Ok(s) => Some(s),
        Err(e) => {
            crate::pwarn!("{name}: service not started ({e}); {what}");
            None
        }
    }
}

impl Services {
    pub fn start(sink: &EventSink, needs: &ServiceNeeds) -> Self {
        let mut s = Self {
            // Sin hilo hasta la primera petición.
            lyrics: Some(lyrics::LyricsService::new(sink.clone())),
            ..Self::default()
        };
        s.reconcile(needs, sink);
        s
    }

    /// Pone en marcha lo que pidan los ajustes y para lo que sobre.
    pub fn reconcile(&mut self, needs: &ServiceNeeds, sink: &EventSink) {
        fn toggle<T: Send + 'static>(slot: &mut Option<T>, want: bool, name: &str, start: impl FnOnce() -> Option<T>) {
            match (want, slot.is_some()) {
                (true, false) => {
                    *slot = start();
                    if slot.is_some() {
                        crate::pinfo!("services: {name} started");
                    }
                }
                (false, true) => {
                    // O27: soltarlo espera a su hilo (Bluetooth hasta 1 s,
                    // volumen 0,8 s, A18); se hace en un hilo corto para que
                    // la ventana de ajustes no se quede congelada.
                    if let Some(old) = slot.take() {
                        let spawned = std::thread::Builder::new().name("notchi-stop".into()).spawn(move || {
                            background_thread();
                            drop(old)
                        });
                        if let Err(e) = spawned {
                            crate::pwarn!("services: no thread to stop {name} on ({e})");
                        }
                    }
                    crate::pinfo!("services: {name} stopped");
                }
                _ => {}
            }
        }
        toggle(&mut self.media, needs.media && !self.simulated_media, "media", || {
            try_start("media", "now playing disabled", media::MediaService::start(sink.clone()))
        });
        toggle(&mut self.audio, needs.audio, "audio", || {
            try_start("audio", "volume disabled", audio::AudioService::start(sink.clone()))
        });
        toggle(&mut self.network, needs.network, "network", || {
            try_start("network", "no internet notices", network::NetworkService::start(sink.clone()))
        });
        toggle(&mut self.bluetooth, needs.bluetooth, "bluetooth", || {
            try_start(
                "bluetooth",
                "no headphone notices",
                bluetooth::BluetoothService::start(sink.clone()),
            )
        });
        match &self.bluetooth {
            // Solo al cambiar (o con un servicio Bluetooth recién arrancado).
            Some(b) if self.bt_devices != Some(needs.devices) => {
                b.set_devices(needs.devices);
                self.bt_devices = Some(needs.devices);
            }
            Some(_) => {}
            None => self.bt_devices = None,
        }
        toggle(&mut self.hid_battery, needs.devices, "hid-battery", || {
            try_start(
                "hid-battery",
                "no device batteries",
                hid_battery::HidBatteryService::start(sink.clone()),
            )
        });
        toggle(&mut self.keys, needs.keys, "keys", || {
            try_start("keys", "no Caps Lock or language HUD", keys::KeysService::start(sink.clone()))
        });
        toggle(&mut self.look, needs.look, "look", || {
            let folder = crate::rusty::folder()?;
            try_start(
                "look",
                "Rusty Files' look is read when the notch opens",
                look_watch::LookWatch::start(&folder, sink.clone()),
            )
        });
        if let Some(l) = &self.lyrics {
            l.set_online(needs.lyrics);
        }
        brightness::set_enabled(needs.brightness);
        if needs.brightness && !self.brightness_started {
            self.brightness_started = true;
            // Sin pantalla interna, WMI no tiene brillo que dar (O26).
            if brightness::has_internal_display() == Some(false) {
                crate::pinfo!("brightness: no built-in screen; no brightness HUD");
            } else if let Err(e) = brightness::start(sink.clone()) {
                crate::pwarn!("brightness: service not started ({e}); no brightness HUD");
            }
        }
    }

    /// Pedir una ronda de lecturas de batería de los dispositivos.
    pub fn refresh_devices(&self) {
        if let Some(h) = &self.hid_battery {
            h.refresh();
        }
        if let Some(b) = &self.bluetooth {
            b.refresh_devices();
        }
    }

    /// Vuelve a esperar un cambio en el aspecto de Rusty Files, antes de leerlo.
    pub fn rearm_look(&mut self) {
        if let Some(Err(e)) = self.look.as_mut().map(look_watch::LookWatch::rearm) {
            crate::pwarn!("look: no longer watching ({e})");
            self.look = None;
        }
    }

    /// Para el servicio de medios hasta que se cierre la app: lo que suena lo
    /// dicen los eventos de prueba.
    pub fn simulate_media(&mut self) {
        self.simulated_media = true;
        self.media = None;
    }

    /// Una orden al reproductor activo.
    pub fn media_cmd(&self, cmd: MediaCmd) {
        if let Some(m) = &self.media {
            m.send(cmd);
        }
    }

    /// Cambió lo elegido para algún reproductor (`media::set_players`).
    pub fn players_changed(&self) {
        if let Some(m) = &self.media {
            m.look_again();
        }
    }

    /// Buscar la letra de la sesión (la petición más nueva gana).
    /// Devuelve false si no hay quien la busque.
    pub fn request_lyrics(&self, session: &MediaSession) -> bool {
        self.lyrics.as_ref().is_some_and(|l| l.request(session))
    }

    pub fn output_peak(&self) -> Option<f32> {
        self.audio.as_ref()?.sample()
    }

    /// Poner el volumen maestro (0..=1).
    pub fn set_volume(&self, level: f32) {
        if let Some(a) = &self.audio {
            a.set_volume(level);
        }
    }

    /// Silenciar o quitar el silencio del volumen maestro.
    pub fn set_mute(&self, muted: bool) {
        if let Some(a) = &self.audio {
            a.set_mute(muted);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::{AppEvent, SendHwnd};

    #[test]
    fn the_look_is_watched_only_while_it_is_needed() {
        let dir = std::env::temp_dir().join(format!("notchi-services-look-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let sink = EventSink::new(tx, SendHwnd(0));
        let mut s = Services::default();
        let on = ServiceNeeds {
            look: true,
            ..ServiceNeeds::default()
        };
        // Suelto no hay carpeta que vigilar, lo pida quien lo pida.
        s.reconcile(&on, &sink);
        assert!(s.look.is_none());
        crate::rusty::pin(Some(dir.join("look.json")));
        s.reconcile(&ServiceNeeds::default(), &sink);
        assert!(s.look.is_none() && rx.try_recv().is_err(), "sin seguirlo, nada");
        s.reconcile(&on, &sink);
        assert!(s.look.is_some());
        assert!(matches!(rx.try_recv(), Ok(AppEvent::RustyLook)));
        s.rearm_look();
        assert!(s.look.is_some());
        s.reconcile(&ServiceNeeds::default(), &sink);
        assert!(s.look.is_none());
        // Sin nada que vigilar, armarlo no hace nada.
        s.rearm_look();
        crate::rusty::pin(None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
