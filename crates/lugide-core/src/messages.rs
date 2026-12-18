//! Bounded in-memory notification and message history.

use crate::{MessageLevel, NotificationClass};
use std::collections::VecDeque;
use std::time::{SystemTime, UNIX_EPOCH};

pub const DEFAULT_MESSAGE_CAPACITY: usize = 500;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageEntry {
    pub seq: u64,
    pub timestamp: SystemTime,
    pub class: NotificationClass,
    pub level: MessageLevel,
    pub text: String,
    /// Number of identical consecutive notifications coalesced into this entry.
    pub repeat: u32,
}

#[derive(Clone, Debug)]
pub struct MessageHistory {
    entries: VecDeque<MessageEntry>,
    capacity: usize,
    next_seq: u64,
}

impl Default for MessageHistory {
    fn default() -> Self {
        Self::new(DEFAULT_MESSAGE_CAPACITY)
    }
}

impl MessageHistory {
    pub fn new(capacity: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            capacity: capacity.max(1),
            next_seq: 1,
        }
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn entries(&self) -> impl Iterator<Item = &MessageEntry> {
        self.entries.iter()
    }

    pub fn latest(&self) -> Option<&MessageEntry> {
        self.entries.back()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Push a message. Identical consecutive messages coalesce into the latest
    /// entry; at capacity, the oldest non-error entry is evicted first. Error
    /// entries are never silently discarded while an older non-error exists.
    pub fn push(&mut self, level: MessageLevel, text: impl Into<String>) {
        self.push_class(NotificationClass::UserFacing, level, text);
    }

    pub fn push_class(
        &mut self,
        class: NotificationClass,
        level: MessageLevel,
        text: impl Into<String>,
    ) {
        let text = text.into();
        if let Some(last) = self.entries.back_mut() {
            if last.level == level && last.text == text {
                last.repeat = last.repeat.saturating_add(1);
                last.timestamp = SystemTime::now();
                return;
            }
        }
        if self.entries.len() >= self.capacity {
            let evict = self
                .entries
                .iter()
                .position(|entry| entry.level != MessageLevel::Error)
                .unwrap_or(0);
            self.entries.remove(evict);
        }
        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        self.entries.push_back(MessageEntry {
            seq,
            timestamp: SystemTime::now(),
            class,
            level,
            text,
            repeat: 1,
        });
    }

    /// Render `:messages` style content with timestamps and severity labels.
    pub fn format_for_display(&self) -> String {
        if !self
            .entries
            .iter()
            .any(|entry| entry.class == NotificationClass::UserFacing)
        {
            return "No messages".to_string();
        }
        let mut out = String::new();
        for entry in self
            .entries
            .iter()
            .filter(|entry| entry.class == NotificationClass::UserFacing)
        {
            let label = match entry.level {
                MessageLevel::Info => "INFO",
                MessageLevel::Success => "SUCCESS",
                MessageLevel::Warning => "WARN",
                MessageLevel::Error => "ERROR",
            };
            let time = format_time(entry.timestamp);
            let mut lines = entry.text.split('\n');
            let first = lines.next().unwrap_or("");
            out.push_str(&format!("{time} [{label}] {first}"));
            if entry.repeat > 1 {
                out.push_str(&format!(" (x{})", entry.repeat));
            }
            out.push('\n');
            for continuation in lines {
                out.push_str("             ");
                out.push_str(continuation);
                out.push('\n');
            }
        }
        out
    }
}

fn format_time(time: SystemTime) -> String {
    let secs = time
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let sec_of_day = secs % 86_400;
    let hours = sec_of_day / 3600;
    let minutes = (sec_of_day % 3600) / 60;
    let seconds = sec_of_day % 60;
    format!("{hours:02}:{minutes:02}:{seconds:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_history_evicts_oldest_non_error_first() {
        let mut history = MessageHistory::new(3);
        history.push(MessageLevel::Info, "one");
        history.push(MessageLevel::Error, "important");
        history.push(MessageLevel::Info, "two");
        history.push(MessageLevel::Info, "three");
        let texts: Vec<_> = history.entries().map(|e| e.text.as_str()).collect();
        assert_eq!(texts, vec!["important", "two", "three"]);
    }

    #[test]
    fn consecutive_duplicates_coalesce_without_spam() {
        let mut history = MessageHistory::new(8);
        for _ in 0..50 {
            history.push(MessageLevel::Warning, "same warning");
        }
        assert_eq!(history.len(), 1);
        assert_eq!(history.latest().unwrap().repeat, 50);
        history.push(MessageLevel::Info, "next");
        assert_eq!(history.len(), 2);
    }

    #[test]
    fn errors_and_multiline_messages_are_preserved_in_display() {
        let mut history = MessageHistory::new(3);
        history.push(MessageLevel::Error, "E1 boom");
        history.push(MessageLevel::Error, "E2 crash");
        history.push(
            MessageLevel::Success,
            "first line\nsecond line with full detail",
        );
        let rendered = history.format_for_display();
        assert!(rendered.contains("[ERROR] E1 boom"));
        assert!(rendered.contains("[ERROR] E2 crash"));
        assert!(rendered.contains("[SUCCESS] first line"));
        assert!(rendered.contains("second line with full detail"));
        history.clear();
        assert!(history.is_empty());
    }
}
