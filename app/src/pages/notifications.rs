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
// Content ends well above the page dots (centre y=126, hover zone from
// y=114): the list plus the Clear-all pill below it must not touch them.
const LIST: Rect = Rect::new(40.0, 30.0, 340.0, 63.0);
/// Two roomy cards per screen (scroll for the rest) instead of three
/// compressed rows: 2 cards + the gap between them fill the list.
const ROW_H: f32 = 28.0;
const ROW_GAP: f32 = 7.0;
const VISIBLE: usize = 2;
const APP_ICON: f32 = 20.0;
const BTN: f32 = 20.0;
/// Gap between the time label and the trash button.
const TIME_GAP: f32 = 8.0;
const TIME_W: f32 = 42.0;
/// Clear-all pill: height and its margin under the list. Its bottom lands
/// at y=114, exactly where the dots hover zone starts — no overlap.
const CLEAR_H: f32 = 16.0;
const CLEAR_MARGIN: f32 = 5.0;

/// Fit an image of `iw`×`ih` inside `box_r` preserving aspect (contain,
/// centred), so app icons are never squished or cropped.
fn icon_fit(iw: u32, ih: u32, box_r: Rect) -> Rect {
    if iw == 0 || ih == 0 {
        return box_r;
    }
    let s = (box_r.w / iw as f32).min(box_r.h / ih as f32);
    let (w, h) = (iw as f32 * s, ih as f32 * s);
    Rect::new(box_r.center().x - w / 2.0, box_r.center().y - h / 2.0, w, h)
}

/// Where the Clear-all pill of width `w` sits under `list`.
fn clear_rect(list: Rect, w: f32) -> Rect {
    Rect::new(list.center().x - w / 2.0, list.bottom() + CLEAR_MARGIN, w, CLEAR_H)
}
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
        let r = Rect::new(list.x, list.y + row as f32 * (ROW_H + ROW_GAP), list.w, ROW_H);
        let resp = ui.interact(wid_n("notif.row", item.id as u64), r, CursorKind::Hand);
        let trash_r = Rect::new(r.right() - BTN, r.center().y - BTN / 2.0, BTN, BTN);
        ui.c.fill_rrect(r, 9.0, Color::white(if resp.hovered || ui.hovered(trash_r) { 0.09 } else { 0.045 }));
        // Source app icon; bell only when Windows gave us none.
        let icon_box = Rect::new(r.x + 2.0, r.center().y - APP_ICON / 2.0, APP_ICON, APP_ICON);
        let key = if item.aumid.is_empty() { &item.app } else { &item.aumid };
        match st.notif_icons.get(key) {
            Some(img) => ui.c.image(img, icon_fit(img.width, img.height, icon_box), 4.0),
            None => ui.c.icon(Icon::Bell, Rect::new(r.x + 5.0, r.center().y - 7.0, 14.0, 14.0), ACCENT),
        }
        let head = if item.app.is_empty() {
            item.title.clone()
        } else if item.title.is_empty() {
            item.app.clone()
        } else {
            format!("{} · {}", item.app, item.title)
        };
        let text_x = r.x + APP_ICON + 10.0;
        ui.c.text(
            &head,
            Rect::new(text_x, r.y + 3.0, trash_r.x - TIME_GAP - TIME_W - 6.0 - text_x, 12.0),
            &TextStyle::new(11.5).weight(Weight::Semibold).color(palette::TEXT),
        );
        ui.c.text(
            &age_label(wall, item.at),
            Rect::new(trash_r.x - TIME_GAP - TIME_W, r.y + 4.0, TIME_W, 11.0),
            &TextStyle::new(9.5).color(palette::TEXT_FAINT).right(),
        );
        if !item.body.is_empty() {
            ui.c.text(
                &item.body,
                Rect::new(text_x, r.y + 16.0, trash_r.x - TIME_GAP - text_x, 11.0),
                &TextStyle::new(10.5).color(palette::TEXT_DIM),
            );
        }
        if ui
            .icon_button(wid_n("notif.trash", item.id as u64), trash_r, Icon::Trash, palette::TEXT_DIM, 13.0)
            .clicked
        {
            cmds.push(Command::DismissNotification(item.id));
        } else if resp.clicked && !ui.hovered(trash_r) {
            cmds.push(Command::OpenNotificationSource(item.aumid.clone(), item.app.clone()));
        }
    }
    // Clear all, centred under the list with a margin, clear of the dots.
    let w = ui.pill_width(&CLEAR, false, true);
    let clear_r = clear_rect(list, w);
    if ui.pill(wid("notif.clear"), clear_r, &CLEAR, None, PillStyle::Utility).clicked {
        st.ui.notifications.scroll = 0;
        cmds.push(Command::ClearNotifications);
    }
    st.cmds.extend(cmds);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_all_stays_above_the_page_dots() {
        // Body-relative: dots centre y=126, hover zone starts at y=114.
        let r = clear_rect(LIST, 80.0);
        assert!(r.bottom() <= 114.0, "clear pill bottom {} overlaps dots", r.bottom());
        assert!(126.0 - r.bottom() >= 12.0, "too close to the dots");
    }

    #[test]
    fn rows_fit_inside_the_list() {
        // Two cards plus the gap between them exactly fill the list.
        assert_eq!(ROW_H * VISIBLE as f32 + ROW_GAP * (VISIBLE - 1) as f32, LIST.h);
        assert!(APP_ICON <= ROW_H && BTN <= ROW_H);
    }

    #[test]
    fn icon_fit_preserves_aspect() {
        let b = Rect::new(0.0, 0.0, 20.0, 20.0);
        let wide = icon_fit(64, 32, b);
        assert_eq!((wide.w, wide.h), (20.0, 10.0));
        let tall = icon_fit(32, 64, b);
        assert_eq!((tall.w, tall.h), (10.0, 20.0));
        let square = icon_fit(64, 64, b);
        assert_eq!((square.w, square.h), (20.0, 20.0));
    }
}
