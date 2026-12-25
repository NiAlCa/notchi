//! El aviso de batería baja (spec 6.4): una vez por bajada, rearmado al
//! cargar por encima del umbral más `REARM_MARGIN`.

use super::{Device, DeviceId};
use std::collections::BTreeSet;

/// Puntos por encima del umbral que hay que subir para volver a avisar.
pub const REARM_MARGIN: u8 = 5;

#[derive(Default)]
pub struct LowBatteryWatch {
    warned: BTreeSet<DeviceId>,
}

impl LowBatteryWatch {
    /// true = sacar el aviso ahora. `quiet`: la calma tras suspensión.
    pub fn observe(&mut self, d: &Device, threshold: u8, quiet: bool) -> bool {
        let Some(b) = d.battery else {
            return false;
        };
        if b.percent >= threshold.saturating_add(REARM_MARGIN) {
            self.warned.remove(&d.id);
            return false;
        }
        let low = b.percent <= threshold && b.charging != Some(true) && !d.asleep;
        if !low || quiet || self.warned.contains(&d.id) {
            return false;
        }
        self.warned.insert(d.id.clone());
        true
    }
}

/// El aviso de batería baja del propio PC: una vez por bajada, rearmado al
/// cargar por encima del umbral más [`REARM_MARGIN`]. Sin batería (un
/// sobremesa) no avisa nunca.
#[derive(Default)]
pub struct PcBatteryWatch {
    warned: bool,
}

impl PcBatteryWatch {
    /// true = sacar el aviso ahora. `quiet`: la calma tras suspensión.
    pub fn observe(&mut self, percent: Option<u8>, charging: bool, threshold: u8, quiet: bool) -> bool {
        let Some(p) = percent else {
            return false;
        };
        if p >= threshold.saturating_add(REARM_MARGIN) {
            self.warned = false;
            return false;
        }
        let low = p <= threshold && !charging;
        if !low || quiet || self.warned {
            return false;
        }
        self.warned = true;
        true
    }
}

#[cfg(test)]
mod pc_tests {
    use super::*;

    #[test]
    fn first_low_reading_alerts() {
        let mut w = PcBatteryWatch::default();
        assert!(w.observe(Some(10), false, 15, false));
    }

    #[test]
    fn oscillation_alerts_once() {
        let mut w = PcBatteryWatch::default();
        let seq = [
            (15, false, true),
            (16, false, false),
            (15, false, false),
            (20, false, false),
            (15, false, true),
        ];
        for (pct, charging, want) in seq {
            let pct = Some(pct);
            assert_eq!(w.observe(pct, charging, 15, false), want, "{pct:?}");
        }
    }

    #[test]
    fn charging_never_alerts() {
        let mut w = PcBatteryWatch::default();
        assert!(!w.observe(Some(10), true, 15, false));
        assert!(w.observe(Some(10), false, 15, false));
    }

    #[test]
    fn quiet_defers() {
        let mut w = PcBatteryWatch::default();
        assert!(!w.observe(Some(10), false, 15, true));
        assert!(w.observe(Some(10), false, 15, false));
    }

    #[test]
    fn no_battery_never_alerts() {
        let mut w = PcBatteryWatch::default();
        assert!(!w.observe(None, false, 15, false));
    }

    #[test]
    fn a_full_charge_rearms_it() {
        let mut w = PcBatteryWatch::default();
        assert!(w.observe(Some(10), false, 15, false));
        assert!(!w.observe(Some(10), false, 15, false));
        assert!(!w.observe(Some(19), false, 15, false), "bajo el margen sigue avisado");
        assert!(!w.observe(Some(20), false, 15, false), "en el margen se rearma sin avisar");
        assert!(w.observe(Some(15), false, 15, false), "rearmado, avisa otra vez");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::{Battery, DeviceKind, Source};

    fn dev(pct: u8, charging: Option<bool>, asleep: bool) -> Device {
        Device {
            id: DeviceId("ctr:g".into()),
            name: "Ratón".into(),
            kind: DeviceKind::Mouse,
            battery: Some(Battery { percent: pct, charging }),
            asleep,
            seen_s: 0.0,
            source: Source::Vendor,
        }
    }

    #[test]
    fn first_low_reading_alerts() {
        let mut w = LowBatteryWatch::default();
        assert!(w.observe(&dev(10, None, false), 15, false));
    }

    #[test]
    fn oscillation_alerts_once() {
        let mut w = LowBatteryWatch::default();
        let seq = [(15, true), (16, false), (15, false), (20, false), (15, true)];
        for (pct, want) in seq {
            assert_eq!(w.observe(&dev(pct, None, false), 15, false), want, "{pct}");
        }
    }

    #[test]
    fn charging_never_alerts() {
        let mut w = LowBatteryWatch::default();
        assert!(!w.observe(&dev(10, Some(true), false), 15, false));
        assert!(w.observe(&dev(10, Some(false), false), 15, false));
    }

    #[test]
    fn asleep_reading_never_alerts() {
        let mut w = LowBatteryWatch::default();
        assert!(!w.observe(&dev(10, None, true), 15, false));
        assert!(w.observe(&dev(10, None, false), 15, false));
    }

    #[test]
    fn quiet_defers() {
        let mut w = LowBatteryWatch::default();
        assert!(!w.observe(&dev(10, None, false), 15, true));
        assert!(w.observe(&dev(10, None, false), 15, false));
    }

    #[test]
    fn unknown_battery_never_alerts() {
        let mut w = LowBatteryWatch::default();
        let mut d = dev(10, None, false);
        d.battery = None;
        assert!(!w.observe(&d, 15, false));
    }
}
