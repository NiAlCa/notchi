//! Notifications page: latest Windows toasts from other apps, newest first.
//! Each row shows the source app's icon, opens the app on click, and has
//! a trash button to dismiss it; "Clear all" sits at the bottom.

use crate::commands::Command;
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::state::AppState;
use crate::ui::{wid, wid_n, CursorKind, PillStyle, Ui};
use notchi_core::cliphist::age_label;
use notchi_core::geom::{palette, Color, Rect};
use notchi_core::i18n::Text;
use notchi_core::notifications::NotifAccess;

const EMPTY: Text = Text::new("Sin notificaciones", "No notifications");
const DENIED: Text = Text::new(
    "Permite el acceso en Ajustes de Windows > Privacidad > Acceso a notificaciones",
    "Allow access in Windows Settings > Privacy > Notifications access",
);
const CLEAR: Text = Text::new("Borrar todo", "Clear all");
const LIST: Rect = Rect::new(40.0, 38.0, 340.0, 72.0);
const ROW_H: f32 = 24.0;
const VISIBLE: usize = 3;
const APP_ICON: f32 = 18.0;
const BTN: f32 = 18.0;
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
    let mut cmds = Vec::new();
    for (row, item) in st.notifications.iter().skip(first).take(VISIBLE).enumerate() {
        let r = Rect::new(list.x, list.y + row as f32 * ROW_H, list.w, ROW_H);
        let resp = ui.interact(wid_n("notif.row", item.id as u64), r, CursorKind::Hand);
        let trash_r = Rect::new(r.right() - BTN, r.center().y - BTN / 2.0, BTN, BTN);
        if resp.hovered || ui.hovered(trash_r) {
            ui.c.fill_rrect(r, 7.0, Color::white(0.06));
        }
        // Source app icon; bell only when Windows gave us none.
        let icon_r = Rect::new(r.x + 2.0, r.center().y - APP_ICON / 2.0, APP_ICON, APP_ICON);
        let key = if item.aumid.is_empty() { &item.app } else { &item.aumid };
        match st.notif_icons.get(key) {
            Some(img) => ui.c.image(img, icon_r, 4.0),
            None => ui.c.icon(Icon::Bell, Rect::new(r.x + 4.0, r.center().y - 7.0, 14.0, 14.0), ACCENT),
        }
        let head = if item.app.is_empty() {
            item.title.clone()
        } else if item.title.is_empty() {
            item.app.clone()
        } else {
            format!("{} · {}", item.app, item.title)
        };
        let text_x = r.x + APP_ICON + 8.0;
        ui.c.text(
            &head,
            Rect::new(text_x, r.y + 1.0, r.right() - BTN - 44.0 - text_x, 13.0),
            &TextStyle::new(11.5).weight(Weight::Semibold).color(palette::TEXT),
        );
        ui.c.text(
            &age_label(wall, item.at),
            Rect::new(r.right() - BTN - 42.0, r.y + 1.0, 42.0, 13.0),
            &TextStyle::new(9.5).color(palette::TEXT_FAINT).right(),
        );
        if !item.body.is_empty() {
            ui.c.text(
                &item.body,
                Rect::new(text_x, r.y + 13.0, r.right() - BTN - text_x, 12.0),
                &TextStyle::new(10.5).color(palette::TEXT_DIM),
            );
        }
        if ui
            .icon_button(wid_n("notif.trash", item.id as u64), trash_r, Icon::Trash, palette::TEXT_DIM, 12.0)
            .clicked
        {
            cmds.push(Command::DismissNotification(item.id));
        } else if resp.clicked && !ui.hovered(trash_r) {
            cmds.push(Command::OpenNotificationSource(item.aumid.clone(), item.app.clone()));
        }
    }
    // Clear all, centred at the very bottom of the page.
    let w = ui.pill_width(&CLEAR, false, true);
    let clear_r = Rect::new(list.center().x - w / 2.0, list.bottom() + 3.0, w, 18.0);
    if ui.pill(wid("notif.clear"), clear_r, &CLEAR, None, PillStyle::Utility).clicked {
        st.ui.notifications.scroll = 0;
        cmds.push(Command::ClearNotifications);
    }
    st.cmds.extend(cmds);
}
