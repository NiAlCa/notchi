//! Reads other apps' toast notifications via WinRT
//! `UserNotificationListener` on a worker thread.
//!
//! Polling is deliberately slow (5 s): `GetNotificationsAsync` can make
//! Windows rewrite `wpndatabase.db`, so tight polling wastes disk writes.
//! Needs the user's notification-access permission (Windows Settings >
//! Privacy & security > Notifications access); we request it once.
//!
//! Each source app's icon is resolved once and cached: first the WinRT
//! logo (`AppInfo.DisplayInfo.GetLogo`), then the Shell icon for
//! `shell:AppsFolder\<AUMID>` (desktop apps), else the page draws a bell.
//! Dismiss / clear-all arrive on a channel and call
//! `RemoveNotification` / `ClearNotifications` on the listener.

use crate::events::{AppEvent, EventSink};
use crate::gfx::{Image, ImageData};
use crate::services::imaging::{decode_art, fit_within, source_size, to_pbgra, wic_factory, ComInit};
use notchi_core::notifications::{fresh, remember_dismissed, without_dismissed, NotifAccess, NotifItem};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::Duration;
use windows::core::{Interface, HSTRING};
use windows::Foundation::Size;
use windows::Storage::Streams::{DataReader, RandomAccessStreamReference, InputStreamOptions};
use windows::UI::Notifications::Management::{UserNotificationListener, UserNotificationListenerAccessStatus};
use windows::UI::Notifications::NotificationKinds;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{DeleteObject, HBITMAP, HPALETTE};
use windows::Win32::Graphics::Imaging::{IWICBitmapSource, WICBitmapUsePremultipliedAlpha};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY};

pub struct NotificationsService {
    stop: Arc<AtomicBool>,
    cmds: Sender<Option<u32>>,
    join: Option<std::thread::JoinHandle<()>>,
}

impl NotificationsService {
    pub fn start(sink: EventSink) -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let join = std::thread::Builder::new()
            .name("notchi-notifications".into())
            .spawn(move || run(sink, flag, rx))
            .map_err(|e| e.to_string())?;
        Ok(Self { stop, cmds: tx, join: Some(join) })
    }

    /// Remove one notification (`Some(id)`) or all of them (`None`).
    pub fn dismiss(&self, id: Option<u32>) {
        let _ = self.cmds.send(id);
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

fn send(sink: &EventSink, access: NotifAccess, items: Vec<NotifItem>, new: Vec<NotifItem>, icons: Vec<(String, Image)>) {
    sink.send(AppEvent::Notifications { access, items, new, icons });
}

fn run(sink: EventSink, stop: Arc<AtomicBool>, cmds: Receiver<Option<u32>>) {
    crate::services::background_thread();
    let listener = match UserNotificationListener::Current() {
        Ok(l) => l,
        Err(e) => {
            crate::pwarn!("notifications: listener unavailable ({e})");
            send(&sink, NotifAccess::Denied, Vec::new(), Vec::new(), Vec::new());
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
        send(&sink, NotifAccess::Denied, Vec::new(), Vec::new(), Vec::new());
        return;
    }
    let mut before: Vec<NotifItem> = Vec::new();
    // Dismissed/cleared this session: filtered out of every poll, since
    // Windows may keep returning them after Remove/Clear (they used to
    // bounce back a second after Clear all).
    let mut dismissed: Vec<(u32, i64)> = Vec::new();
    // App icon cache: key -> icon (None = tried, no icon; page shows bell).
    let mut icons: HashMap<String, Option<Image>> = HashMap::new();
    let mut first = true;
    while !stop.load(Ordering::Relaxed) {
        match read_all(&listener, &mut icons) {
            Ok((items, new_icons)) => {
                let mut items = without_dismissed(items, &dismissed);
                items.sort_by_key(|n| std::cmp::Reverse(n.at));
                items.truncate(30);
                let new = if first { Vec::new() } else { fresh(&before, &items) };
                if first || items != before || !new_icons.is_empty() {
                    send(&sink, NotifAccess::Allowed, items.clone(), new, new_icons);
                }
                before = items;
                first = false;
            }
            Err(e) => crate::pwarn!("notifications: read failed ({e})"),
        }
        // Wait ~5 s, waking at once for a dismiss / clear-all command.
        for _ in 0..50 {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            match cmds.recv_timeout(Duration::from_millis(100)) {
                Ok(id) => {
                    dismiss(&listener, id);
                    // Remember exactly what was dismissed/cleared so the
                    // next poll cannot bring it back.
                    let gone: Vec<NotifItem> = before
                        .iter()
                        .filter(|n| id.is_none_or(|d| n.id == d))
                        .cloned()
                        .collect();
                    remember_dismissed(&mut dismissed, &gone);
                    // Reflect it now instead of at the next poll.
                    before.retain(|n| id.is_some_and(|d| n.id != d));
                    send(&sink, NotifAccess::Allowed, before.clone(), Vec::new(), Vec::new());
                    break;
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
            }
        }
    }
}

fn dismiss(listener: &UserNotificationListener, id: Option<u32>) {
    let r = match id {
        Some(id) => listener.RemoveNotification(id),
        None => listener.ClearNotifications(),
    };
    if let Err(e) = r {
        crate::pwarn!("notifications: dismiss failed ({e})");
    }
}

fn read_all(
    listener: &UserNotificationListener,
    icons: &mut HashMap<String, Option<Image>>,
) -> windows::core::Result<(Vec<NotifItem>, Vec<(String, Image)>)> {
    let list = listener.GetNotificationsAsync(NotificationKinds::Toast)?.get()?;
    let mut out = Vec::new();
    let mut new_icons = Vec::new();
    for n in list {
        let id = n.Id().unwrap_or(0);
        let info = n.AppInfo().ok();
        let aumid = info
            .as_ref()
            .and_then(|a| a.AppUserModelId().ok())
            .map(|s| s.to_string())
            .unwrap_or_default();
        let app = info
            .as_ref()
            .and_then(|a| a.DisplayInfo().ok())
            .and_then(|d| d.DisplayName().ok())
            .map(|s| s.to_string())
            .unwrap_or_default();
        // Resolve this app's icon once.
        let key = if aumid.is_empty() { app.clone() } else { aumid.clone() };
        if !key.is_empty() && !icons.contains_key(&key) {
            let icon = info
                .as_ref()
                .and_then(|a| a.DisplayInfo().ok())
                .and_then(|d| d.GetLogo(Size { Width: 64.0, Height: 64.0 }).ok())
                .and_then(|r| read_stream(&r).ok())
                .and_then(|bytes| decode_art(&bytes, 64).ok())
                .or_else(|| shell_icon(&aumid));
            if let Some(img) = &icon {
                new_icons.push((key.clone(), img.clone()));
            }
            icons.insert(key, icon);
        }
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
    Ok((out, new_icons))
}

/// Read a WinRT stream reference (the app logo) to bytes.
fn read_stream(r: &RandomAccessStreamReference) -> windows::core::Result<Vec<u8>> {
    let stream = r.OpenReadAsync()?.get()?;
    let size = stream.Size().unwrap_or(0);
    let reader = DataReader::CreateDataReader(&stream)?;
    let mut out = Vec::new();
    if size > 0 && size <= 1_000_000 {
        let got = reader.LoadAsync(size as u32)?.get()?;
        out.resize(got as usize, 0);
        reader.ReadBytes(&mut out)?;
    } else {
        reader.SetInputStreamOptions(InputStreamOptions::Partial)?;
        loop {
            let got = reader.LoadAsync(64 * 1024)?.get()?;
            if got == 0 || out.len() > 1_000_000 {
                break;
            }
            let at = out.len();
            out.resize(at + got as usize, 0);
            reader.ReadBytes(&mut out[at..])?;
        }
    }
    let _ = stream.Close();
    Ok(out)
}

/// Shell icon for `shell:AppsFolder\<AUMID>` — how desktop apps
/// (WhatsApp Desktop, Chrome, …) get their real icon.
fn shell_icon(aumid: &str) -> Option<Image> {
    if aumid.is_empty()
        || !aumid.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '!'))
    {
        return None;
    }
    // Shell image extraction wants an STA.
    let _com = ComInit::new(COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    unsafe {
        let path = format!(r"shell:AppsFolder\{aumid}");
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(&path), None).ok()?;
        let hbmp: HBITMAP = item
            .GetImage(SIZE { cx: 64, cy: 64 }, SIIGBF_BIGGERSIZEOK | SIIGBF_ICONONLY)
            .ok()?;
        let factory = wic_factory().ok()?;
        let bitmap = factory
            .CreateBitmapFromHBITMAP(hbmp, HPALETTE::default(), WICBitmapUsePremultipliedAlpha)
            .ok();
        let _ = DeleteObject(hbmp);
        let source: IWICBitmapSource = bitmap?.cast().ok()?;
        let (w, h) = source_size(&source).ok()?;
        let target = fit_within(w, h, 64);
        let mut pixels = to_pbgra(&factory, &source, (w, h), target).ok()?;
        // Some icons come back with alpha all zero ("no alpha"): opaque.
        if pixels.iter().skip(3).step_by(4).all(|&a| a == 0) {
            for a in pixels.iter_mut().skip(3).step_by(4) {
                *a = 255;
            }
        }
        Some(ImageData::new(target.0, target.1, pixels))
    }
}
