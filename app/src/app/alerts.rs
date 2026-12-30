//! En qué notches salen el aviso y el HUD, y qué notches esconde lo que está a
//! pantalla completa (D350, D351). El aviso, su plazo y su sonido son uno; cada
//! notch sabe si lo enseña (`Notch::alert`). Dónde toca lo decide
//! `notchi_core::displays`.

use super::*;
use notchi_core::displays::{alert_targets, AlertsOn, Spot};

impl App {
    /// En qué notches a la vista sale lo que se enseña con `mode`; con uno solo,
    /// en él. Vacío si están todos escondidos.
    #[inline(never)]
    pub(super) fn pick(&self, mode: AlertsOn) -> Vec<HWND> {
        self.pick_for(mode, false)
    }

    fn pick_for(&self, mode: AlertsOn, fullscreen_hud: bool) -> Vec<HWND> {
        let all = self.in_order();
        let spot = |(display, n): (usize, &&Notch)| Spot {
            display,
            primary: n.primary,
            covered: n.away || (n.fullscreen && !fullscreen_hud),
        };
        let spots: Vec<Spot> = all.iter().enumerate().map(spot).collect();
        let here = window::cursor_monitor();
        let cursor = all.iter().position(|n| n.monitor.handle == here);
        // La fija sin notch no es ninguno de los de aquí: va al de la principal.
        let at = |id: &String| all.iter().position(|n| n.view.on.id == *id).unwrap_or(usize::MAX);
        let fixed = self.alerts_display.as_ref().map(at);
        alert_targets(mode, fixed, cursor, &spots)
            .into_iter()
            .map(|i| all[i].hwnd)
            .collect()
    }

    /// El que abre el final del Pomodoro: donde saldría un aviso y, con
    /// "Todas", donde está el cursor, porque abierto hay uno.
    pub(super) fn alert_target(&self) -> HWND {
        let mode = match self.st.settings.displays.alerts {
            AlertsOn::All => AlertsOn::Cursor,
            m => m,
        };
        self.first_of_picked(mode)
    }

    pub(super) fn first_of_picked(&self, mode: AlertsOn) -> HWND {
        self.pick(mode).first().copied().unwrap_or_else(|| self.front())
    }

    /// Elige dónde sale lo que se enseña desde ahora, y ahí se queda aunque el
    /// cursor se vaya. `false` si no hay dónde.
    pub(super) fn place_alert(&mut self) -> bool {
        let allow = self.hud.as_ref().is_some_and(|k| fullscreen_hud(k, &self.st.settings));
        let on = self.pick_for(self.st.settings.displays.alerts, allow);
        self.peek_held = false;
        self.for_each_notch(&mut |app| {
            let here = on.contains(&app.n.hwnd);
            if std::mem::replace(&mut app.n.alert, here) || here {
                if !here && app.n.hidden() {
                    app.hide_window();
                }
                app.request_frame();
            }
        });
        !on.is_empty()
    }

    /// Ya no se enseña nada.
    pub(super) fn alert_gone(&mut self) {
        self.peek_held = false;
        self.for_each_notch(&mut |app| {
            if std::mem::take(&mut app.n.alert) {
                if app.n.hidden() && app.n.hud_progress == 0.0 {
                    app.hide_window();
                }
                app.request_frame();
            }
        });
    }

    /// Este notch, que ya cuenta como escondido, deja lo que enseñaba: se vuelve
    /// a elegir dónde sale entre los que se ven, sin sonar otra vez; si no hay
    /// ninguno, vuelve a su cola.
    pub(super) fn hand_over_alert(&mut self) {
        if !std::mem::take(&mut self.n.alert) || self.place_alert() {
            return;
        }
        self.requeue_peek();
        self.dismiss_peek();
        self.dismiss_hud();
    }

    /// Si el puntero está sobre el aviso, en cualquiera de los que lo enseñan.
    pub(super) fn cursor_on_alert(&mut self) -> bool {
        let mut on = false;
        self.for_each_notch(&mut |app| on |= app.n.alert && app.cursor_on_target());
        on
    }

    // ------------------------------------------------------ pantalla completa

    /// Le dice al vigilante qué pantallas tienen notch y atiende ya lo que sepa
    /// de ellas: uno recién creado sobre un vídeo no llega a verse.
    pub(super) fn watch_displays(&mut self) {
        let on = self.notches().filter(|n| !n.away).map(|n| n.monitor.handle);
        services::fullscreen::watch(on.collect());
        self.see_covered(&services::fullscreen::covers);
    }

    /// Esconde o enseña cada notch según lo que tape su pantalla, y se lo cuenta
    /// a las reglas, que lo oyen también con "Ocultar" apagado. Oyen además lo
    /// que entró y salió antes de llegar aquí, que ya no se ve.
    pub(super) fn see_covered(&mut self, covers: &dyn Fn(isize) -> bool) {
        for covered in services::fullscreen::steps() {
            self.rule_fullscreen(covered);
        }
        let covered = self.hide_where(covers);
        self.rule_fullscreen(covered);
    }

    /// Cuántas pantallas con notch están tapadas, tras esconder o enseñar los
    /// suyos.
    #[inline(never)]
    pub(super) fn hide_where(&mut self, covers: &dyn Fn(isize) -> bool) -> usize {
        let (mut count, mut freed) = (0, false);
        self.for_each_notch(&mut |app| {
            if app.n.away {
                return;
            }
            let covered = covers(app.n.monitor.handle);
            count += usize::from(covered);
            let hide = covered && app.st.settings.hide_fullscreen;
            if hide != app.n.fullscreen {
                app.set_fullscreen(hide);
                freed |= !hide;
            }
        });
        // Con todos ya en su sitio: lo que esperaba elige bien dónde salir.
        if freed {
            self.in_sight_again();
        }
        count
    }

    /// Si puede ponerse encima de las demás ventanas: el tapado no sale sobre
    /// el vídeo, tampoco con "Ocultar" apagado.
    pub(super) fn may_raise(&self) -> bool {
        !self.n.hidden() && !services::fullscreen::covers(self.n.monitor.handle)
    }

    /// Hay un notch más a la vista: sale lo que esperaba a que lo hubiera.
    pub(super) fn in_sight_again(&mut self) {
        if self.all_hidden() {
            return;
        }
        if let Some(e) = self.pomodoro_pending.take() {
            self.pomodoro_alert(e);
        }
        self.show_next_alert();
        self.try_news();
        self.schedule_rest();
    }
}

#[cfg(test)]
#[path = "alerts_tests.rs"]
mod tests;
