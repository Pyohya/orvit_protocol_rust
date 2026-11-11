//! Input sources. Each runs on its own thread, converts vendor data into Unity-space
//! frames and pushes them to the engine.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crossbeam_channel::{Sender, TrySendError};
use orvit_core::frame::{LinkState, SourceEvent};

pub mod chingmu;
pub mod face;
pub mod fingers;
pub mod natnet;
pub mod udp;
pub mod vicon;
pub mod vmc_in;

/// How a source's run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    /// Asked to stop, or it can't work as configured (port taken, DLL missing). It stays
    /// down until the settings change or the user reconnects it.
    Done,
    /// Something broke under it (its socket failed). Start it again.
    Retry,
}

/// What a source thread gets to talk to the rest of the app.
#[derive(Clone)]
pub struct Ctx {
    pub name: &'static str,
    tx: Sender<SourceEvent>,
    stop: Arc<AtomicBool>,
    /// The last status reported was an error.
    failed: Arc<AtomicBool>,
}

impl Ctx {
    pub fn new(name: &'static str, tx: Sender<SourceEvent>) -> (Self, Arc<AtomicBool>) {
        let stop = Arc::new(AtomicBool::new(false));
        (Self { name, tx, stop: stop.clone(), failed: Arc::new(AtomicBool::new(false)) }, stop)
    }

    #[inline]
    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Sends a frame, or drops it when the engine is behind. A newer one is on its way.
    #[inline]
    pub fn emit(&self, ev: SourceEvent) -> bool {
        match self.tx.try_send(ev) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => false,
            Err(TrySendError::Disconnected(_)) => {
                self.stop.store(true, Ordering::Relaxed);
                false
            }
        }
    }

    /// Status changes are rare and must not be lost, so they block briefly if needed.
    pub fn status(&self, state: LinkState, detail: impl Into<String>) {
        self.failed.store(matches!(state, LinkState::Error(_)), Ordering::Relaxed);
        let _ = self.tx.send_timeout(
            SourceEvent::Status { source: self.name, state, detail: detail.into() },
            Duration::from_millis(200),
        );
    }

    /// Sleeps in small steps so `stop` is honoured quickly. Returns false when stopped.
    pub fn sleep(&self, d: Duration) -> bool {
        let step = Duration::from_millis(50);
        let mut left = d;
        while !left.is_zero() {
            if self.stopped() {
                return false;
            }
            let s = left.min(step);
            std::thread::sleep(s);
            left -= s;
        }
        !self.stopped()
    }
}

/// A running source. Dropping it stops the thread and waits for it.
pub struct SourceHandle {
    pub name: &'static str,
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl SourceHandle {
    /// Runs `f` on its own thread. A run that panics or returns [`Exit::Retry`] is started
    /// again after a pause (1 s, doubling up to 30 s while it keeps failing), so one bad
    /// packet or a lost socket doesn't leave an input dead for the rest of a broadcast.
    pub fn spawn(name: &'static str, tx: Sender<SourceEvent>, f: impl Fn(Ctx) -> Exit + Send + 'static) -> Self {
        let (ctx, stop) = Ctx::new(name, tx);
        let join = std::thread::Builder::new()
            .name(format!("orvit-src-{name}"))
            .spawn(move || {
                let mut pause = Duration::from_secs(1);
                loop {
                    let began = Instant::now();
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(ctx.clone())));
                    match result {
                        Ok(Exit::Done) => {
                            // Keep the reason on screen when the source gave up by itself.
                            if ctx.stopped() || !ctx.failed.load(Ordering::Relaxed) {
                                ctx.status(LinkState::Stopped, "");
                            }
                            return;
                        }
                        Ok(Exit::Retry) => {}
                        Err(p) => {
                            let msg = p
                                .downcast_ref::<String>()
                                .cloned()
                                .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
                                .unwrap_or_else(|| "panic".into());
                            tracing::error!(source = name, "입력 소스가 비정상 종료했어요: {msg}");
                            ctx.status(LinkState::Error(format!("비정상 종료: {msg}")), "");
                        }
                    }
                    if began.elapsed() > Duration::from_secs(60) {
                        pause = Duration::from_secs(1);
                    }
                    if !ctx.sleep(pause) {
                        ctx.status(LinkState::Stopped, "");
                        return;
                    }
                    pause = (pause * 2).min(Duration::from_secs(30));
                    tracing::info!(source = name, "입력 소스를 다시 시작해요");
                }
            })
            .expect("spawn source thread");
        Self { name, stop, join: Some(join) }
    }

    pub fn is_finished(&self) -> bool {
        self.join.as_ref().is_none_or(|j| j.is_finished())
    }

    pub fn stop(mut self) {
        self.stop_inner();
    }

    fn stop_inner(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

impl Drop for SourceHandle {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;
    use std::time::Instant;

    fn states(rx: &crossbeam_channel::Receiver<SourceEvent>) -> Vec<LinkState> {
        rx.try_iter()
            .filter_map(|e| match e {
                SourceEvent::Status { state, .. } => Some(state),
                _ => None,
            })
            .collect()
    }

    /// A source that reports why it gave up must stay in that state: the reason is all
    /// the operator has to go on.
    #[test]
    fn an_error_is_not_replaced_by_stopped() {
        let (tx, rx) = crossbeam_channel::unbounded();
        let h = SourceHandle::spawn("t", tx, |ctx| {
            ctx.status(LinkState::Error("port busy".into()), "");
            Exit::Done
        });
        let t0 = Instant::now();
        while !h.is_finished() && t0.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(states(&rx).last(), Some(&LinkState::Error("port busy".into())));
        // stopping it by hand afterwards still reads as stopped
        let (tx, rx) = crossbeam_channel::unbounded();
        let h = SourceHandle::spawn("t", tx, |ctx| {
            while ctx.sleep(Duration::from_millis(10)) {}
            Exit::Done
        });
        h.stop();
        assert_eq!(states(&rx).last(), Some(&LinkState::Stopped));
    }

    /// A source that panics (or loses its socket) comes back by itself.
    #[test]
    fn a_crashed_source_starts_again() {
        for crash in ["panic", "retry"] {
            let (tx, rx) = crossbeam_channel::unbounded();
            let runs = Arc::new(AtomicU32::new(0));
            let r = runs.clone();
            let h = SourceHandle::spawn("t", tx, move |ctx| {
                if r.fetch_add(1, Ordering::SeqCst) == 0 {
                    if crash == "panic" {
                        panic!("boom");
                    }
                    return Exit::Retry;
                }
                ctx.status(LinkState::Connected, "second run");
                while ctx.sleep(Duration::from_millis(10)) {}
                Exit::Done
            });
            let t0 = Instant::now();
            while runs.load(Ordering::SeqCst) < 2 && t0.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(20));
            }
            assert_eq!(runs.load(Ordering::SeqCst), 2, "{crash}: restarted once");
            std::thread::sleep(Duration::from_millis(50));
            assert!(!h.is_finished(), "{crash}: the second run is still going");
            assert!(states(&rx).contains(&LinkState::Connected), "{crash}");
            h.stop();
        }
    }
}
