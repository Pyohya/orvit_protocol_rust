//! Input sources. Each runs on its own thread, converts vendor data into Unity-space
//! frames and pushes them to the engine.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use crossbeam_channel::{Sender, TrySendError};
use orvit_core::frame::{LinkState, SourceEvent};

pub mod chingmu;
pub mod face;
pub mod fingers;
pub mod natnet;
pub mod udp;
pub mod vicon;
pub mod vmc_in;

/// What a source thread gets to talk to the rest of the app.
#[derive(Clone)]
pub struct Ctx {
    pub name: &'static str,
    tx: Sender<SourceEvent>,
    stop: Arc<AtomicBool>,
}

impl Ctx {
    pub fn new(name: &'static str, tx: Sender<SourceEvent>) -> (Self, Arc<AtomicBool>) {
        let stop = Arc::new(AtomicBool::new(false));
        (Self { name, tx, stop: stop.clone() }, stop)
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
    pub fn spawn(name: &'static str, tx: Sender<SourceEvent>, f: impl FnOnce(Ctx) + Send + 'static) -> Self {
        let (ctx, stop) = Ctx::new(name, tx);
        let join = std::thread::Builder::new()
            .name(format!("orvit-src-{name}"))
            .spawn(move || {
                let c = ctx.clone();
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(ctx)));
                match result {
                    Ok(()) => c.status(LinkState::Stopped, ""),
                    Err(p) => {
                        let msg = p
                            .downcast_ref::<String>()
                            .cloned()
                            .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
                            .unwrap_or_else(|| "panic".into());
                        tracing::error!(source = name, "입력 소스가 비정상 종료했어요: {msg}");
                        c.status(LinkState::Error(format!("비정상 종료: {msg}")), "");
                    }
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
