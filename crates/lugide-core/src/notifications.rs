//! Stacked native notifications with configurable durations and dismissal.

use crate::{Editor, MessageLevel, NotificationClass};
use lugide_config::{NotificationsUiConfig, UiConfig};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

const MAX_NOTIFICATION_ENTRIES: usize = 64;

#[derive(Clone, Debug)]
pub struct Notification {
    pub seq: u64,
    pub class: NotificationClass,
    pub level: MessageLevel,
    pub text: String,
    pub created: Instant,
    pub duration: Option<Duration>,
    pub repeat: u32,
}

impl Notification {
    pub fn is_expired(&self, now: Instant) -> bool {
        self.duration
            .is_some_and(|duration| now.saturating_duration_since(self.created) >= duration)
    }

    pub fn remaining(&self, now: Instant) -> Option<Duration> {
        self.duration
            .map(|duration| duration.saturating_sub(now.saturating_duration_since(self.created)))
    }
}

#[derive(Clone, Debug, Default)]
pub struct NotificationCenter {
    entries: VecDeque<Notification>,
    next_seq: u64,
}

impl NotificationCenter {
    pub fn new() -> Self {
        Self {
            entries: VecDeque::new(),
            next_seq: 1,
        }
    }

    pub fn entries(&self) -> impl Iterator<Item = &Notification> {
        self.entries.iter()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    fn duration_for(level: MessageLevel, config: &NotificationsUiConfig) -> Option<Duration> {
        let millis = match level {
            MessageLevel::Error => {
                if config.persist_errors {
                    0
                } else {
                    config.error_duration_ms
                }
            }
            _ => config.duration_ms,
        };
        (millis > 0).then(|| Duration::from_millis(millis))
    }

    pub fn push(
        &mut self,
        level: MessageLevel,
        text: impl Into<String>,
        config: &NotificationsUiConfig,
        now: Instant,
    ) {
        self.push_class(NotificationClass::UserFacing, level, text, config, now);
    }

    pub fn push_class(
        &mut self,
        class: NotificationClass,
        level: MessageLevel,
        text: impl Into<String>,
        config: &NotificationsUiConfig,
        now: Instant,
    ) {
        if !config.enabled || class != NotificationClass::UserFacing {
            return;
        }
        let text = text.into();
        if let Some(last) = self.entries.back_mut() {
            if last.level == level && last.text == text {
                last.repeat = last.repeat.saturating_add(1);
                last.created = now;
                last.duration = Self::duration_for(level, config);
                return;
            }
        }
        if self.entries.len() >= MAX_NOTIFICATION_ENTRIES {
            self.entries.pop_front();
        }
        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        self.entries.push_back(Notification {
            seq,
            class,
            level,
            text,
            created: now,
            duration: Self::duration_for(level, config),
            repeat: 1,
        });
    }

    /// Remove expired notifications; returns true when anything changed.
    pub fn expire(&mut self, now: Instant) -> bool {
        let before = self.entries.len();
        self.entries.retain(|entry| !entry.is_expired(now));
        self.entries.len() != before
    }

    /// Time until the next notification expires, if any.
    pub fn next_expiry(&self, now: Instant) -> Option<Duration> {
        self.entries
            .iter()
            .filter_map(|entry| entry.remaining(now))
            .min()
    }
}

impl Editor {
    pub fn set_ui_config(&mut self, config: UiConfig) {
        self.ui_config = config;
    }

    pub fn ui_config(&self) -> &UiConfig {
        &self.ui_config
    }

    pub fn notifications(&self) -> impl Iterator<Item = &Notification> {
        self.notifications.entries()
    }

    pub fn has_notifications(&self) -> bool {
        !self.notifications.is_empty()
    }

    /// Remove expired notifications; returns true when the visible stack changed.
    pub fn expire_notifications(&mut self, now: Instant) -> bool {
        self.notifications.expire(now)
    }

    pub fn next_notification_expiry(&self, now: Instant) -> Option<Duration> {
        self.notifications.next_expiry(now)
    }

    pub fn dismiss_notifications(&mut self) {
        self.notifications.clear();
    }

    pub fn normal_input_clean(&self) -> bool {
        self.mode == crate::Mode::Normal
            && self.input.pending == crate::editor::Pending::None
            && self.input.operator.is_none()
            && self.input.count.is_none()
            && self.input.register.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notifications_coalesce_expire_and_persist_errors() {
        let config = NotificationsUiConfig::default();
        let start = Instant::now();
        let mut center = NotificationCenter::new();
        center.push(MessageLevel::Info, "hello", &config, start);
        center.push(MessageLevel::Info, "hello", &config, start);
        assert_eq!(center.len(), 1);
        assert_eq!(center.entries().next().unwrap().repeat, 2);
        center.push(MessageLevel::Error, "boom", &config, start);
        assert_eq!(center.len(), 2);
        assert!(!center.expire(start + Duration::from_millis(3900)));
        // Info expires after duration_ms; persisted error remains.
        assert!(center.expire(start + Duration::from_millis(4000)));
        let remaining: Vec<&str> = center.entries().map(|n| n.text.as_str()).collect();
        assert_eq!(remaining, vec!["boom"]);
        center.clear();
        assert!(center.is_empty());
    }
}
