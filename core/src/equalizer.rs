//! El ecualizador del notch cerrado: alturas de las barras en función del
//! tiempo, deterministas y sin estado (como la animación CSS de la landing
//! de referencia: tres senos desfasados por barra).

/// Periodo base de la animación, en segundos.
pub const PERIOD_S: f64 = 0.9;
/// Frames por segundo del ecualizador con el notch cerrado (el reloj de
/// frames redondea al divisor del refresco que quede por encima).
pub const FPS: f64 = 15.0;
/// Altura (0..=1) de las barras en pausa.
pub const REST_LEVEL: f32 = 0.3;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Visualizer {
    pub style: u8,
    pub bars: f32,
    pub thickness: f32,
    pub gap: f32,
    pub height: f32,
    pub speed: f32,
    pub fps: u8,
    pub battery_fps: u8,
    pub artwork: bool,
    pub gradient: bool,
    pub color: String,
    pub reactive: bool,
}

impl Default for Visualizer {
    fn default() -> Self {
        Self {
            style: 0,
            bars: 5.,
            thickness: 2.2,
            gap: 2.,
            height: 14.,
            speed: 1.,
            fps: 30,
            battery_fps: FPS as u8,
            artwork: false,
            gradient: false,
            color: String::new(),
            reactive: false,
        }
    }
}

impl Visualizer {
    pub fn sanitize(&mut self) {
        if self.style > 3 {
            self.style = 0;
        }
        if ![15, 30, 60].contains(&self.fps) {
            self.fps = Self::default().fps;
        }
        if ![15, 30, 60].contains(&self.battery_fps) {
            self.battery_fps = FPS as u8;
        }
        self.bars = self.bars.round().clamp(3., 12.);
        self.thickness = self.thickness.clamp(1., 4.);
        self.gap = self.gap.clamp(0.5, 3.);
        self.height = self.height.clamp(6., 18.);
        self.speed = self.speed.clamp(0.5, 2.);
        if self.color.len() > 7 {
            self.color.clear();
        }
    }

    pub fn rate(&self, battery: bool) -> f64 {
        if battery {
            self.battery_fps as f64
        } else {
            self.fps as f64
        }
    }

    pub fn layout(&self, width: f32) -> (usize, f32, f32) {
        let n = (self.bars as usize).clamp(3, 12);
        let total = self.thickness * n as f32 + self.gap * (n - 1) as f32;
        let scale = (width / total).min(1.);
        (n, self.thickness * scale, self.gap * scale)
    }

    pub fn level(&self, t: f64, playing: bool, i: usize, n: usize, peak: Option<f32>) -> f32 {
        if !playing {
            return REST_LEVEL;
        }
        let w = std::f64::consts::TAU / PERIOD_S * t * self.speed as f64;
        let index = if self.style == 2 { i.min(n - 1 - i) } else { i };
        let phase = index as f64 * 1.7;
        let s = if self.style == 1 {
            (w - index as f64 * 0.8).sin()
        } else {
            (w + phase).sin() * 0.5 + (1.9 * w + 2.0 * phase).sin() * 0.3 + (0.7 * w + 0.5 * phase).sin() * 0.2
        };
        let h = (0.575 + 0.425 * s as f32).clamp(0.15, 1.);
        match peak.filter(|_| self.reactive) {
            Some(v) => 0.1 + (h - 0.1) * v.clamp(0., 1.).sqrt(),
            None => h,
        }
    }
}

#[cfg(test)]
fn heights(t: f64, playing: bool, n: usize) -> Vec<f32> {
    let v = Visualizer::default();
    (0..n).map(|i| v.level(t, playing, i, n, None)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_stay_in_range_and_move_while_playing() {
        let a = heights(0.0, true, 5);
        let b = heights(0.3, true, 5);
        assert_eq!(a.len(), 5);
        assert!(a.iter().chain(&b).all(|h| (0.0..=1.0).contains(h)));
        assert!(a != b);
        // Las barras no van todas a la vez.
        assert!(a.iter().any(|h| (h - a[0]).abs() > 0.05));
        // Nunca desaparecen del todo.
        assert!(a.iter().chain(&b).all(|h| *h >= 0.1));
    }

    #[test]
    fn bars_rest_low_and_still_when_paused() {
        assert_eq!(heights(0.0, false, 5), heights(5.0, false, 5));
        assert!(heights(0.0, false, 5).iter().all(|h| *h <= REST_LEVEL));
    }

    #[test]
    fn custom_bars_fit_and_limit_battery_work() {
        let mut v = Visualizer {
            bars: 99.,
            fps: 60,
            thickness: 8.,
            gap: 5.,
            ..Default::default()
        };
        v.sanitize();
        assert_eq!(v.rate(true), FPS);
        assert_eq!(v.rate(false), 60.);
        for width in [19., 30., 42.] {
            let (n, w, g) = v.layout(width);
            assert_eq!(n, 12);
            assert!((w * 12. + g * 11. - width).abs() < 0.001);
        }
    }

    #[test]
    fn mirrored_peaks_follow_output_and_fall_back_if_unavailable() {
        let v = Visualizer {
            reactive: true,
            style: 2,
            ..Default::default()
        };
        for i in 0..5 {
            let level = |peak| v.level(1.5, true, i, 5, peak);
            assert_eq!(level(None), v.level(1.5, true, 4 - i, 5, None));
            assert!((level(None) - level(Some(1.))).abs() < 0.00001);
            assert!(level(Some(0.)) < level(Some(0.5)));
            assert_eq!(v.level(1.5, false, i, 5, Some(1.)), REST_LEVEL);
        }
    }

    #[test]
    fn battery_rate_is_independent_and_backwards_compatible() {
        let mut v: Visualizer = serde_json::from_str(r#"{"fps":60}"#).unwrap();
        assert_eq!((v.rate(false), v.rate(true)), (60., 15.));
        v.battery_fps = 30;
        v.sanitize();
        assert_eq!((v.rate(false), v.rate(true)), (60., 30.));
        v.battery_fps = 8;
        v.sanitize();
        assert_eq!((v.rate(false), v.rate(true)), (60., 15.));
    }

    #[test]
    fn power_defaults_and_old_profiles() {
        let mut v = Visualizer::default();
        assert_eq!((v.rate(false), v.rate(true)), (30., 15.));
        v.fps = 8;
        v.sanitize();
        assert_eq!(v.rate(false), 30.);
        assert_eq!(crate::frametime::ambient_divisor(120., v.rate(false)), 4);
        assert_eq!(crate::frametime::ambient_divisor(120., v.rate(true)), 8);
        for hz in [59.0, 60.0, 75.0, 120.0, 144.0, 165.0, 240.0] {
            let fps = hz / crate::frametime::ambient_divisor(hz, FPS) as f64;
            assert!((14.7..20.0).contains(&fps), "{hz} Hz -> {fps:.2} fps");
        }
    }
}
