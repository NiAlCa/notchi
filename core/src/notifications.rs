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

/// New items in `now` that were not in `before` (by id).
pub fn fresh(before: &[NotifItem], now: &[NotifItem]) -> Vec<NotifItem> {
    now.iter().filter(|n| !before.iter().any(|b| b.id == n.id)).cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn n(id: u32) -> NotifItem { NotifItem { id, app: "A".into(), aumid: String::new(), title: "t".into(), body: String::new(), at: 0 } }
    #[test]
    fn fresh_only_new_ids() {
        assert_eq!(fresh(&[n(1)], &[n(1), n(2)]), vec![n(2)]);
        assert!(fresh(&[n(1)], &[n(1)]).is_empty());
    }
}
