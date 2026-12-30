//! Los notches, uno por pantalla elegida: a cuál se atiende, cuáles hay y
//! cuándo se crean y se quitan (D341). En qué pantallas tocan lo decide
//! `notchi_core::displays`.
//!
//! La lista se recorre solo cuando pasa algo, nunca por reloj, y con un solo
//! notch está vacía: `App::n` es el único.

use super::*;
use notchi_core::displays::{diff, may_take_over, relink, resolve, AlertsOn, By as Reach, Connected, DisplayRef, Holds, Show};

/// Lo que se espera a que las pantallas se asienten antes de crear o quitar un
/// notch: al enchufar una, Windows avisa varias veces y cambia de idea.
const SETTLE_MS: u32 = 300;

/// El puesto (`Notch::order`) del que sobra y se va a quitar: el último.
const SPARE: usize = usize::MAX;

/// A qué notches les toca un frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Seen {
    All,
    /// Los que no esconde nada.
    InSight,
    /// Lo que solo se ve abierto: el que lo esté; si no, los que enseñen un
    /// aviso o un HUD; y si tampoco, el de la principal.
    Open,
    /// Los que enseñan un recurso del PC, en su página o en una pieza.
    Figures,
    Nobody,
}

/// Lo que falta para que haya un notch en cada pantalla que toca.
#[derive(Default)]
struct Plan {
    now: window::Displays,
    /// Las pantallas con notch, por índice en `now`; vacío si no hay ninguna
    /// conectada.
    want: Vec<usize>,
    /// De esas, los puestos en `want` de las que aún no lo tienen.
    create: Vec<usize>,
    destroy: Vec<HWND>,
}

/// La pantalla del primer notch y los ids de todas las que hay al arrancar. Los
/// demás se crean cuando este ya se ve.
pub(super) fn first_display(s: &Settings) -> ((MonitorInfo, Connected), Vec<String>) {
    let mut all = window::displays();
    let ids = all.on.iter().map(|d| d.id.clone()).collect();
    let first = match resolve(s.displays.show, &s.displays.chosen, &all.on) {
        Some(r) => {
            if r.fallback {
                log_fallback();
            }
            let i = first_of(&r.on, &all.on);
            (all.info[i], all.on.swap_remove(i))
        }
        None => window::some_display(),
    };
    (first, ids)
}

/// De unas pantallas, la que recibe lo que solo sale en una: la principal o, si
/// no está entre ellas, la primera.
fn first_of(some: &[usize], on: &[Connected]) -> usize {
    some.iter().copied().find(|&i| on[i].primary).unwrap_or(some[0])
}

/// Qué pantalla conectada es una elegida, si lo está.
fn connected(chosen: &DisplayRef, on: &[Connected]) -> Option<usize> {
    let r = resolve(Show::Chosen, std::slice::from_ref(chosen), on)?;
    (!r.fallback).then(|| r.on[0])
}

// La elección se conserva: vuelve sola al reconectarla (D103).
fn log_fallback() {
    pinfo!("monitor: the chosen one is not connected; using the primary one");
}

impl App {
    /// Todos, empezando por el que se atiende.
    pub(super) fn notches(&self) -> impl Iterator<Item = &Notch> {
        std::iter::once(&*self.n).chain(self.others.iter().map(|o| &**o))
    }

    /// Pasa a atender al de la ventana `hwnd`; `false` si no hay ninguno con
    /// ella, y sigue el que estaba. Todo lo que llega a la ventana de un notch
    /// empieza por aquí: el compilador no avisa si se atiende al que no es.
    #[inline(never)]
    pub(super) fn serve(&mut self, hwnd: HWND) -> bool {
        serve_in(&mut self.n, &mut self.others, |n| n.hwnd == hwnd)
    }

    /// Hace `f` con el de `hwnd` y vuelve al que se atendía.
    #[inline(never)]
    pub(super) fn serving(&mut self, hwnd: HWND, f: &mut dyn FnMut(&mut App)) {
        let here = self.n.hwnd;
        if self.serve(hwnd) {
            f(self);
            self.serve(here);
        }
    }

    /// Hace `f` con cada uno y vuelve al que se atendía. `f` no crea ni quita
    /// ninguno.
    #[inline(never)]
    pub(super) fn for_each_notch(&mut self, f: &mut dyn FnMut(&mut App)) {
        let here = self.n.hwnd;
        f(self);
        for i in 0..self.others.len() {
            let there = self.others[i].hwnd;
            self.serve(there);
            f(self);
            self.serve(here);
        }
    }

    /// El de lo que no es de ninguno en concreto: el de la principal o, si no
    /// tiene, el primero; nunca uno que se va a quitar.
    #[inline(never)]
    fn front_notch(&self) -> &Notch {
        let best = self.notches().min_by_key(|n| (n.order == SPARE, !n.primary, n.order));
        best.unwrap_or(&self.n)
    }

    pub(super) fn front(&self) -> HWND {
        self.front_notch().hwnd
    }

    /// El abierto, que es uno como mucho.
    #[inline(never)]
    pub(super) fn open_notch(&self) -> Option<&Notch> {
        self.notches().find(|n| n.expanded)
    }

    pub(super) fn any_open(&self) -> bool {
        self.open_notch().is_some()
    }

    /// Ninguno se ve.
    #[inline(never)]
    pub(super) fn all_hidden(&self) -> bool {
        self.notches().all(Notch::hidden)
    }

    /// Algo a pantalla completa esconde alguno.
    pub(super) fn any_covered(&self) -> bool {
        self.notches().any(|n| n.fullscreen)
    }

    /// Un frame para los que enseñan algo que cambió.
    pub(super) fn request_seen(&self, seen: Seen) {
        let shows = |n: &&Notch| match seen {
            Seen::All => true,
            Seen::InSight => !n.hidden(),
            Seen::Open => n.expanded || n.alert,
            Seen::Figures => !n.hidden() && (n.expanded || n.view.closed_seen.iter().any(|p| p.resource().is_some())),
            Seen::Nobody => false,
        };
        let mut asked = false;
        for n in self.notches().filter(shows) {
            n.clock.request();
            asked = true;
        }
        if !asked && seen == Seen::Open {
            self.front_notch().clock.request();
        }
    }

    #[inline(never)]
    pub(super) fn request_frames(&self) {
        self.request_seen(Seen::All);
    }

    // ------------------------------------------------------------ uno abierto

    /// Si con `by` se puede abrir este: rozarlo con el puntero no cierra otro
    /// donde se escribe; pulsarlo, sí (spec, 4.2).
    pub(super) fn may_open(&self, by: Reach) -> bool {
        let Some(open) = self.others.iter().find(|o| o.expanded) else {
            return true;
        };
        let holds = if open.planner_open {
            Holds::Planner
        } else if open.text_focus {
            Holds::Text
        } else {
            Holds::Nothing
        };
        may_take_over(by, holds)
    }

    /// Cierra el que esté abierto en otra pantalla: a la vez hay uno. Lo que se
    /// escribía queda en `AppState`, que es de todos, y el teclado vuelve a
    /// quien lo tenía antes de él: así, este no se lo debe al otro.
    pub(super) fn close_others(&mut self) {
        if let Some(open) = self.others.iter().find(|o| o.expanded).map(|o| o.hwnd) {
            self.serving(open, &mut |app| app.collapse());
        }
    }

    /// Cierra el abierto, esté donde esté. `false` si no lo había.
    pub(super) fn close_open(&mut self) -> bool {
        let open = self.open_notch().map(|n| n.hwnd);
        if let Some(open) = open {
            self.serving(open, &mut |app| app.collapse());
        }
        open.is_some()
    }

    /// En el orden de las elegidas. Son dos o tres: colocar cada uno ocupa menos
    /// en el exe que ordenarlos.
    #[inline(never)]
    pub(super) fn in_order(&self) -> Vec<&Notch> {
        let mut all: Vec<&Notch> = Vec::new();
        for n in self.notches() {
            let at = all.iter().position(|o| o.order > n.order).unwrap_or(all.len());
            all.insert(at, n);
        }
        all
    }

    /// El que abre la bandeja, y donde sale una ventana que no pidió ningún
    /// notch: el de la pantalla del cursor si se ve, el de la principal o el
    /// primero.
    pub(super) fn target(&self) -> HWND {
        if self.others.is_empty() {
            return self.n.hwnd;
        }
        self.first_of_picked(AlertsOn::Cursor)
    }

    /// A cuál va una orden de fuera (una regla, `--do`): al abierto, si lo hay;
    /// si no, como la bandeja.
    #[inline(never)]
    pub(super) fn ordered(&self) -> HWND {
        self.open_notch().map_or_else(|| self.target(), |n| n.hwnd)
    }

    // ------------------------------------------------------------ las pantallas

    pub(super) fn displays(&self) -> window::Displays {
        let mut all = window::displays();
        #[cfg(test)]
        tests::plug_the_second(&mut all);
        if let Some(only) = &self.sim_displays {
            for i in (0..all.on.len()).rev() {
                if !only.contains(&all.on[i].id) && !only.contains(&all.on[i].name) {
                    all.on.remove(i);
                    all.info.remove(i);
                }
            }
        }
        all
    }

    /// Repasa en qué pantallas hay notch: al cambiar ellas o los ajustes. Los
    /// que siguen se ponen al día ya, y el último se muda, como con uno solo;
    /// crear y quitar esperan a que Windows termine.
    pub(super) fn refresh_displays(&mut self) {
        let plan = self.place_notches();
        if !plan.create.is_empty() || !plan.destroy.is_empty() {
            self.arm(TIMER_DISPLAYS, SETTLE_MS);
        }
        self.place_desktops();
    }

    /// Pasó `SETTLE_MS` sin más cambios: crea y quita lo que falte.
    pub(super) fn settle_displays(&mut self) {
        // Quitar la ventana de la que sale una tarjeta cortaría el arrastre:
        // al soltarla se vuelve a repasar.
        if dragdrop::is_dragging_out() {
            return;
        }
        let plan = self.place_notches();
        // Se atiende a uno que se queda.
        self.serve(self.front());
        for hwnd in plan.destroy {
            self.remove_notch(hwnd);
        }
        for &order in &plan.create {
            let i = plan.want[order];
            self.add_notch(plan.now.info[i], &plan.now.on[i], order);
        }
        self.watch_displays();
        self.place_desktops();
        if !plan.create.is_empty() {
            self.in_sight_again();
        }
    }

    fn place_notches(&mut self) -> Plan {
        let now = self.displays();
        let on = &now.on;
        self.relink_chosen(on);
        let d = &self.st.settings.displays;
        let fixed = d.alerts_on.as_ref().and_then(|f| connected(f, on));
        // Un momento sin ninguna pantalla: todo se queda como está.
        let Some(r) = resolve(d.show, &d.chosen, on) else {
            return Plan::default();
        };
        if r.fallback {
            log_fallback();
        }
        self.alerts_display = fixed.map(|i| on[i].id.clone());
        let want = r.on;
        let place = |id: &str| want.iter().position(|&i| on[i].id == id);
        if !self.notches().any(|n| place(&n.view.on.id).is_some()) {
            // El último no se quita: se muda.
            let to = first_of(&want, on);
            self.serving(self.front(), &mut |app| app.n.view.on = on[to].to_ref());
        }
        self.for_each_notch(&mut |app| {
            let id = &app.n.view.on.id;
            match place(id) {
                Some(order) => app.put_on(now.info[want[order]], &on[want[order]], order),
                None => {
                    app.n.order = SPARE;
                    if !on.iter().any(|d| d.id == *id) {
                        app.go_away();
                    }
                }
            }
        });
        self.watch_displays();
        let have: Vec<&str> = self.notches().map(|n| n.view.on.id.as_str()).collect();
        let ids: Vec<&str> = want.iter().map(|&i| on[i].id.as_str()).collect();
        let changes = diff(&have, &ids);
        let create = (0..want.len()).filter(|&o| changes.create.contains(&ids[o])).collect();
        let extra = self.notches().filter(|n| changes.destroy.contains(&n.view.on.id.as_str()));
        let destroy = extra.map(|n| n.hwnd).collect();
        Plan {
            now,
            want,
            create,
            destroy,
        }
    }

    /// Apunta el id nuevo de una elegida, o de la de los avisos, que cambió de
    /// puerto o que solo tenía nombre (D205).
    #[inline(never)]
    fn relink_chosen(&mut self, on: &[Connected]) {
        let s = &mut self.st.settings;
        let mut news = false;
        for list in [&mut s.displays.chosen, &mut s.desktops.chosen] {
            if let Some(chosen) = relink(list, on, &self.seen_displays) {
                (*list, news) = (chosen, true);
            }
        }
        if let Some(f) = &mut s.displays.alerts_on {
            let new = relink(std::slice::from_ref(f), on, &self.seen_displays);
            if let Some(new) = new.and_then(|n| n.into_iter().next()) {
                (*f, news) = (new, true);
            }
        }
        if news {
            pinfo!("monitor: a chosen display has a new id");
            self.save_settings();
            self.refresh_settings_window();
        }
        for d in on {
            if !self.seen_displays.contains(&d.id) {
                self.seen_displays.push(d.id.clone());
            }
        }
    }

    /// Pone este notch en `d`, o lo pone al día si ya estaba.
    #[inline(never)]
    fn put_on(&mut self, m: MonitorInfo, on: &Connected, order: usize) {
        self.n.view.on = on.to_ref();
        self.n.primary = on.primary;
        self.n.order = order;
        if std::mem::take(&mut self.n.away) {
            // Windows pudo mover sus ventanas mientras no estaba: se recolocan
            // aunque la pantalla vuelva igual.
            self.n.surface = Surface::default();
            self.n.gfx.forget_place();
        }
        if m != self.n.monitor {
            pinfo!("monitor: {:?} dpi {}", m.rect, m.dpi);
            self.n.monitor = m;
            self.set_dpi(m.dpi);
        }
        // La frecuencia también puede haber cambiado (60 <-> 144 Hz).
        self.n.clock.set_monitor(m.handle);
        self.request_frame();
    }

    /// Su pantalla ya no está y queda otro notch: se esconde ya, porque Windows
    /// manda sus ventanas a otra, y se quita si no vuelve enseguida.
    fn go_away(&mut self) {
        if !std::mem::replace(&mut self.n.away, true) {
            pinfo!("notch: its display is gone");
            self.hide_notch();
        }
    }

    fn add_notch(&mut self, m: MonitorInfo, on: &Connected, order: usize) {
        let made = window::create_island_window().and_then(|w| {
            let n = Notch::new(w, &self.gpu, (m, on), &self.st, self.painted.scale);
            n.inspect_err(|_| unsafe {
                let _ = DestroyWindow(w);
            })
        });
        let mut n = match made {
            Ok(n) => n,
            Err(e) => return pwarn!("notch: not created ({e})"),
        };
        pinfo!("notch: created at {:?} dpi {}", m.rect, m.dpi);
        n.order = order;
        let hwnd = n.hwnd;
        self.others.push(n);
        self.serving(hwnd, &mut |app| {
            app.dress_notch();
            app.fit_art();
            app.accept_drops();
            app.request_frame();
        });
    }

    /// Quita uno que no es el que se atiende. Su ventana se destruye al soltar
    /// la app: `DestroyWindow` manda mensajes, y uno puede ser para ella.
    pub(super) fn remove_notch(&mut self, hwnd: HWND) {
        self.serving(hwnd, &mut |app| {
            app.n.away = true;
            app.hide_notch();
            dragdrop::revoke(hwnd);
            app.n.clock.set_active(false);
            let news = app.gpu.rests(hwnd);
            app.gpu_goodbye(news);
        });
        if let Some(i) = self.others.iter().position(|o| o.hwnd == hwnd) {
            let gone = self.others.swap_remove(i);
            self.pending_deferred.push(Deferred::Gone(gone));
            self.fit_art();
            pinfo!("notch: removed");
        }
    }

    /// Lo que un notch recién creado toma de los ajustes y del aspecto.
    pub(super) fn dress_notch(&mut self) {
        self.n.island.set_calm(self.calm());
        self.layout_surface();
        self.n.gfx.set_accents(self.painted.skin.accents);
        if self.st.settings.hide_in_capture {
            self.n.gfx.leave_out(By::User, true);
        }
        self.n.hover.set_open_delay(self.st.settings.open_delay_s());
        self.n.hover.set_close_delay(self.st.settings.close_delay_s());
    }

    pub(super) fn accept_drops(&self) {
        if let Err(e) = dragdrop::register(self.n.hwnd) {
            pwarn!("drop target failed ({e}); the Shelf only takes items from the page");
        }
    }

    /// Las carátulas se decodifican una vez para todos: a la escala mayor.
    pub(super) fn fit_art(&self) {
        services::media::set_art_scale(self.notches().map(|n| n.gfx.scale()).fold(0.0, f32::max));
    }

    /// Cierra y esconde este notch, que ya cuenta como escondido, sin animarlo.
    pub(super) fn hide_notch(&mut self) {
        // Escondido, el cristal no gasta: sin copia de la pantalla (D113). El
        // último ya tiene detrás lo que lo tapa: no vale para la vuelta.
        self.n.glass_seen = false;
        self.put_glass_away();
        self.hand_over_alert();
        if self.n.planner_open {
            self.close_planner(false);
        }
        if self.n.text_focus {
            self.blur_text();
        }
        self.let_go();
        if self.n.expanded {
            self.collapse();
        }
        // Un hover en marcha no abrirá nada escondido, y al volver el puntero
        // empieza de cero.
        self.n.hover.force_close();
        self.sync_hover_timer();
        self.n.hovering = false;
        self.n.input.mouse.set(None);
        // Sin animar escondido: al volver ya está cerrado.
        let g = self.geom_for(&Mode::Closed);
        self.n.island.snap(g);
        self.n.mode = Mode::Closed;
        if !self.fullscreen_hud_here() {
            self.hide_window();
        }
        self.schedule_closed_tick();
        self.watch_desktops();
        self.watch_resources();
    }

    pub(super) fn hide_window(&mut self) {
        self.n.hud_progress = 0.0;
        self.n.hud_wait_since = None;
        if std::mem::take(&mut self.n.hud_sampled) {
            self.n.gfx.forget_frozen_glass();
        }
        unsafe {
            let _ = ShowWindow(self.n.hwnd, SW_HIDE);
        }
        self.n.gfx.set_shown(false);
        self.n.shown = false;
    }
}

/// Lo que hace [`App::serve`]: cambia los dos de sitio, sin mover lo que hay en
/// las cajas.
fn serve_in<T>(n: &mut Box<T>, others: &mut [Box<T>], is: impl Fn(&T) -> bool) -> bool {
    if is(n) {
        return true;
    }
    let found = others.iter_mut().find(|o| is(o));
    let there = found.is_some();
    if let Some(o) = found {
        std::mem::swap(n, o);
    }
    there
}

#[cfg(test)]
#[path = "notches_tests.rs"]
pub(super) mod tests;
