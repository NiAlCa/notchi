//! Windows toast notifications shown in the notch (read-only).

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotifItem {
    pub id: u32,
    pub app: String,
    /// AppUserModelId of the source app (for click-to-open).
    pub aumid: String,
    pub title: String,
    pub body: String,
    /// Unix seconds.
    pub at: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NotifAccess {
    #[default]
    Unknown,
    Allowed,
    Denied,
}

/// Remember dismissed/cleared notifications by (id, creation time), so a
/// later poll cannot resurrect them when Windows keeps returning them
/// (ClearNotifications/RemoveNotification do not always take effect).
/// Keyed with the timestamp because Windows may reuse an id later.
/// Capped so the list cannot grow without bound during a long session.
pub fn remember_dismissed(dismissed: &mut Vec<(u32, i64)>, items: &[NotifItem]) {
    for n in items {
        let key = (n.id, n.at);
        if !dismissed.contains(&key) {
            dismissed.push(key);
        }
    }
    const CAP: usize = 500;
    if dismissed.len() > CAP {
        dismissed.drain(..dismissed.len() - CAP);
    }
}

/// `items` minus anything the user dismissed/cleared this session.
pub fn without_dismissed(items: Vec<NotifItem>, dismissed: &[(u32, i64)]) -> Vec<NotifItem> {
    items.into_iter().filter(|n| !dismissed.contains(&(n.id, n.at))).collect()
}

/// New items in `now` that were not in `before` (by id).
pub fn fresh(before: &[NotifItem], now: &[NotifItem]) -> Vec<NotifItem> {
    now.iter().filter(|n| !before.iter().any(|b| b.id == n.id)).cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn n(id: u32) -> NotifItem { NotifItem { id, app: "A".into(), aumid: String::new(), title: "t".into(), body: String::new(), at: 0 } }
    #[test]
    fn dismissed_stay_gone_but_reused_ids_show() {
        let mut d = Vec::new();
        remember_dismissed(&mut d, &[n(1), n(2)]);
        // Next poll returns the same items again: still gone.
        assert!(without_dismissed(vec![n(1), n(2)], &d).is_empty());
        // A genuinely new notification reusing id 1 (new timestamp) shows.
        let mut reused = n(1);
        reused.at = 99;
        assert_eq!(without_dismissed(vec![reused.clone(), n(3)], &d), vec![reused, n(3)]);
    }
    #[test]
    fn fresh_only_new_ids() {
        assert_eq!(fresh(&[n(1)], &[n(1), n(2)]), vec![n(2)]);
        assert!(fresh(&[n(1)], &[n(1)]).is_empty());
    }
}
