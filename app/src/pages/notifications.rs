//! Notifications page: latest Windows toasts from other apps, newest first.

use crate::commands::Command;
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::state::AppState;
use crate::ui::{wid_n, CursorKind, Ui};
use notchi_core::cliphist::age_label;
use notchi_core::geom::{palette, Color, Rect};
use notchi_core::i18n::Text;
use notchi_core::notifications::NotifAccess;

const EMPTY: Text = Text::new("Sin notificaciones", "No notifications");
const DENIED: Text = Text::new(
    "Permite el acceso en Ajustes de Windows > Privacidad > Acceso a notificaciones",
    "Allow access in Windows Settings > Privacy > Notifications access",
);
const LIST: Rect = Rect::new(40.0, 40.0, 340.0, 84.0);
const ROW_H: f32 = 28.0;
const VISIBLE: usize = 3;
pub const ACCENT: Color = Color::hex(0xFF9F0A);

#[derive(Debug, Default)]
pub struct NotifUi {
    pub scroll: usize,
}

pub fn draw(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let list = Rect::new(body.x + LIST.x, body.y + LIST.y, LIST.w, LIST.h);
    if st.notif_access == NotifAccess::Denied {
        ui.c.icon(Icon::Bell, Rect::new(list.center().x - 9.0, list.y + 8.0, 18.0, 18.0), palette::TEXT_FAINT);
        ui.c.text(
            &DENIED,
            Rect::new(list.x, list.y + 32.0, list.w, 32.0),
            &TextStyle::new(11.5).color(palette::TEXT_DIM).center(),
        );
        return;
    }
    let n = st.notifications.len();
    if n == 0 {
        ui.c.icon(Icon::Bell, Rect::new(list.center().x - 9.0, list.center().y - 18.0, 18.0, 18.0), palette::TEXT_FAINT);
        ui.c.text(
            &EMPTY,
            Rect::new(list.x, list.center().y + 4.0, list.w, 16.0),
            &TextStyle::new(11.5).color(palette::TEXT_DIM).center(),
        );
        return;
    }
    if n > VISIBLE {
        let w = ui.wheel_in(list);
        if w != 0.0 {
            let max = n - VISIBLE;
            st.ui.notifications.scroll = if w > 0.0 {
                st.ui.notifications.scroll.saturating_sub(1)
            } else {
                (st.ui.notifications.scroll + 1).min(max)
            };
        }
    }
    let first = st.ui.notifications.scroll.min(n.saturating_sub(VISIBLE));
    let wall = st.wall as i64;
    for (row, item) in st.notifications.iter().skip(first).take(VISIBLE).enumerate() {
        let r = Rect::new(list.x, list.y + row as f32 * ROW_H, list.w, ROW_H);
        let resp = ui.interact(wid_n("notif.row", item.id as u64), r, CursorKind::Hand);
        if resp.hovered {
            ui.c.fill_rrect(r, 7.0, Color::white(0.06));
        }
        if resp.clicked {
            st.cmds.push(Command::OpenNotificationSource(item.aumid.clone(), item.app.clone()));
        }
        ui.c.icon(Icon::Bell, Rect::new(r.x, r.y + 3.0, 13.0, 13.0), ACCENT);
        let head = if item.app.is_empty() {
            item.title.clone()
        } else if item.title.is_empty() {
            item.app.clone()
        } else {
            format!("{} · {}", item.app, item.title)
        };
        ui.c.text(
            &head,
            Rect::new(r.x + 20.0, r.y, r.w - 62.0, 15.0),
            &TextStyle::new(11.5).weight(Weight::Semibold).color(palette::TEXT),
        );
        ui.c.text(
            &age_label(wall, item.at),
            Rect::new(r.right() - 42.0, r.y, 42.0, 15.0),
            &TextStyle::new(9.5).color(palette::TEXT_FAINT).right(),
        );
        if !item.body.is_empty() {
            ui.c.text(
                &item.body,
                Rect::new(r.x + 20.0, r.y + 14.0, r.w - 20.0, 14.0),
                &TextStyle::new(10.5).color(palette::TEXT_DIM),
            );
        }
    }
}
