//! UI에 보여줄 메모리 로그 링 버퍼. 앱에서 `tracing` layer로 붙인다.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::SystemTime;

use parking_lot::Mutex;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone)]
pub struct LogLine {
    pub at: SystemTime,
    pub level: Level,
    pub target: String,
    pub message: String,
    /// 계속 늘어나는 번호. UI가 새 줄만 골라 가는 데 쓴다.
    pub seq: u64,
}

#[derive(Clone)]
pub struct LogBuffer {
    inner: Arc<Mutex<Ring>>,
}

struct Ring {
    lines: VecDeque<LogLine>,
    cap: usize,
    seq: u64,
}

impl LogBuffer {
    pub fn new(cap: usize) -> Self {
        Self { inner: Arc::new(Mutex::new(Ring { lines: VecDeque::with_capacity(cap), cap, seq: 0 })) }
    }

    pub fn push(&self, level: Level, target: &str, message: String) {
        let mut r = self.inner.lock();
        r.seq += 1;
        let seq = r.seq;
        if r.lines.len() == r.cap {
            r.lines.pop_front();
        }
        r.lines.push_back(LogLine { at: SystemTime::now(), level, target: target.to_string(), message, seq });
    }

    /// `after_seq`보다 새 줄
    pub fn since(&self, after_seq: u64) -> Vec<LogLine> {
        self.inner.lock().lines.iter().filter(|l| l.seq > after_seq).cloned().collect()
    }

    pub fn snapshot(&self) -> Vec<LogLine> {
        self.inner.lock().lines.iter().cloned().collect()
    }

    pub fn clear(&self) {
        self.inner.lock().lines.clear();
    }

    pub fn last_seq(&self) -> u64 {
        self.inner.lock().seq
    }
}
