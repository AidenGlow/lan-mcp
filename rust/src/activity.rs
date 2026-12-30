//! 本机单次协作的短记录。只接收程序内的固定操作名，不保留请求参数、原始错误或文件内容。
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

pub const CAPACITY: usize = 60;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome {
    Success,
    Blocked,
    Failed,
    Unknown,
}
impl Outcome {
    pub fn label(self) -> &'static str {
        match self {
            Self::Success => "成功",
            Self::Blocked => "已拦截",
            Self::Failed => "未完成",
            Self::Unknown => "结果未知",
        }
    }
    pub fn from_result<T, E>(value: &Result<T, E>) -> Self {
        if value.is_ok() {
            Self::Success
        } else {
            Self::Failed
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Entry {
    pub sequence: u64,
    pub at: [u16; 3],
    pub task: &'static str,
    pub outcome: Outcome,
}
impl Entry {
    pub fn time(self) -> String {
        let [h, m, s] = self.at;
        format!("{h:02}:{m:02}:{s:02}")
    }
}

#[derive(Default, Clone)]
pub struct Journal(Arc<Mutex<VecDeque<Entry>>>);
impl Journal {
    pub fn record(&self, task: &'static str, outcome: Outcome) {
        let mut items = self.0.lock().unwrap();
        let mut local = windows_sys::Win32::Foundation::SYSTEMTIME::default();
        // SAFETY: 传入可写的 SYSTEMTIME，仅使用本地时分秒。
        unsafe { GetLocalTime(&mut local) };
        let sequence = items.front().map_or(1, |v| v.sequence.saturating_add(1));
        if items.len() == CAPACITY {
            items.pop_back();
        }
        items.push_front(Entry {
            sequence,
            at: [local.wHour, local.wMinute, local.wSecond],
            task,
            outcome,
        });
    }
    pub fn latest(&self) -> Option<Entry> {
        self.0.lock().unwrap().front().copied()
    }
    pub fn entries(&self) -> Vec<Entry> {
        self.0.lock().unwrap().iter().copied().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_recent_first_and_isolated() {
        let log = Journal::default();
        let other = log.clone();
        assert!(log.latest().is_none());
        for _ in 0..CAPACITY + 11 {
            other.record("列出目录", Outcome::Success);
        }
        log.record("读取文件", Outcome::Blocked);
        let saved = log.entries();
        assert_eq!(saved.len(), CAPACITY);
        assert_eq!(saved[0].outcome, Outcome::Blocked);
        assert_eq!(saved[0].sequence, CAPACITY as u64 + 12);
        assert_eq!(saved[0].time().len(), 8);
        assert!(saved.windows(2).all(|w| w[0].sequence == w[1].sequence + 1));
        assert!(Journal::default().entries().is_empty());
    }
}
