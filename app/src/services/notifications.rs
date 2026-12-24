//! Reads other apps' toast notifications via WinRT
//! `UserNotificationListener` on a worker thread.
//!
//! Polling is deliberately slow (5 s): `GetNotificationsAsync` can make
//! Windows rewrite `wpndatabase.db`, so tight polling wastes disk writes.
//! Needs the user's notification-access permission (Windows Settings >
//! Privacy & security > Notifications access); we request it once.

use crate::events::{AppEvent, EventSink};
use notchi_core::notifications::{fresh, NotifAccess, NotifItem};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use windows::UI::Notifications::Management::{UserNotificationListener, UserNotificationListenerAccessStatus};
use windows::UI::Notifications::NotificationKinds;

pub struct NotificationsService {
    stop: Arc<AtomicBool>,
    join: Option<std::thread::JoinHandle<()>>,
}

impl NotificationsService {
    pub fn start(sink: EventSink) -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let join = std::thread::Builder::new()
            .name("notchi-notifications".into())
            .spawn(move || run(sink, flag))
            .map_err(|e| e.to_string())?;
        Ok(Self { stop, join: Some(join) })
    }
}

impl Drop for NotificationsService {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

fn run(sink: EventSink, stop: Arc<AtomicBool>) {
    crate::services::background_thread();
    let listener = match UserNotificationListener::Current() {
        Ok(l) => l,
        Err(e) => {
            crate::pwarn!("notifications: listener unavailable ({e})");
            sink.send(AppEvent::Notifications { access: NotifAccess::Denied, items: Vec::new(), new: Vec::new() });
            return;
        }
    };
    // Ask once; Windows shows its permission prompt / honours the setting.
    let access = listener
        .RequestAccessAsync()
        .and_then(|op| op.get())
        .unwrap_or(UserNotificationListenerAccessStatus::Unspecified);
    if access != UserNotificationListenerAccessStatus::Allowed {
        crate::pinfo!("notifications: access not granted");
        sink.send(AppEvent::Notifications { access: NotifAccess::Denied, items: Vec::new(), new: Vec::new() });
        return;
    }
    let mut before: Vec<NotifItem> = Vec::new();
    let mut first = true;
    while !stop.load(Ordering::Relaxed) {
        match read_all(&listener) {
            Ok(mut items) => {
                items.sort_by_key(|n| std::cmp::Reverse(n.at));
                items.truncate(30);
                let new = if first { Vec::new() } else { fresh(&before, &items) };
                if first || items != before {
                    sink.send(AppEvent::Notifications { access: NotifAccess::Allowed, items: items.clone(), new });
                }
                before = items;
                first = false;
            }
            Err(e) => crate::pwarn!("notifications: read failed ({e})"),
        }
        // Sleep in slices so Drop stops promptly.
        for _ in 0..50 {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

fn read_all(listener: &UserNotificationListener) -> windows::core::Result<Vec<NotifItem>> {
    let list = listener.GetNotificationsAsync(NotificationKinds::Toast)?.get()?;
    let mut out = Vec::new();
    for n in list {
        let id = n.Id().unwrap_or(0);
        let aumid = n
            .AppInfo()
            .and_then(|a| a.AppUserModelId())
            .map(|s| s.to_string())
            .unwrap_or_default();
        let app = n
            .AppInfo()
            .and_then(|a| a.DisplayInfo())
            .and_then(|d| d.DisplayName())
            .map(|s| s.to_string())
            .unwrap_or_default();
        let mut texts = Vec::new();
        if let Ok(visual) = n.Notification().and_then(|t| t.Visual()) {
            if let Ok(bindings) = visual.Bindings() {
                if let Ok(binding) = bindings.GetAt(0) {
                    if let Ok(elements) = binding.GetTextElements() {
                        for el in elements {
                            if let Ok(t) = el.Text() {
                                let t = t.to_string();
                                if !t.trim().is_empty() {
                                    texts.push(t);
                                }
                            }
                        }
                    }
                }
            }
        }
        let title = texts.first().cloned().unwrap_or_default();
        let body = texts.iter().skip(1).cloned().collect::<Vec<_>>().join(" ");
        // DateTime is 100ns ticks since 1601-01-01.
        let at = n
            .CreationTime()
            .map(|d| d.UniversalTime / 10_000_000 - 11_644_473_600)
            .unwrap_or(0);
        out.push(NotifItem { id, app, aumid, title, body, at });
    }
    Ok(out)
}
