//! Bound unfinished scene frames without blocking the host or queuing scene snapshots.
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
};

const MAX_PENDING_FRAMES: usize = 2;
static NEXT_FRAME: AtomicU64 = AtomicU64::new(1);

/// Identity shared by every rendering slice of one settled application frame.
/// Create a new identity after each tick, and reuse it across layers and continuations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RenderFrame(u64);
impl Default for RenderFrame {
    fn default() -> Self {
        Self(NEXT_FRAME.fetch_add(1, Ordering::Relaxed))
    }
}

#[derive(Default)]
struct State {
    pending: HashMap<RenderFrame, u64>,
    serial: u64,
    completed: u64,
    #[cfg(any(target_arch = "wasm32", test))]
    waiters: HashMap<u64, std::task::Waker>,
}

// A suspended Web host can cancel and re-register against a stalled fence.
// Retire its old waker even if the device never completes that submission.
#[cfg(any(target_arch = "wasm32", test))]
struct SubmissionWait {
    state: std::sync::Weak<Mutex<State>>,
    id: u64,
}

#[cfg(any(target_arch = "wasm32", test))]
impl Drop for SubmissionWait {
    fn drop(&mut self) {
        if let Some(state) = self.state.upgrade() {
            state.lock().unwrap().waiters.remove(&self.id);
        }
    }
}
#[derive(Default)]
pub(super) struct FramePacing {
    state: Arc<Mutex<State>>,
}
impl FramePacing {
    pub(super) fn submission_serial(&self) -> u64 {
        self.state.lock().unwrap().serial
    }

    pub(super) fn completed_through(&self, serial: u64) -> bool {
        self.state.lock().unwrap().completed >= serial
    }

    // Observe the existing queue acknowledgment. The weak reference keeps a
    // pending task from retaining its own waker via the pacing state.
    #[cfg(any(target_arch = "wasm32", test))]
    pub(super) fn wait_for(
        &self,
        serial: u64,
    ) -> impl std::future::Future<Output = bool> + 'static {
        use std::task::Poll;

        static NEXT_WAIT: AtomicU64 = AtomicU64::new(1);
        let wait = SubmissionWait {
            state: Arc::downgrade(&self.state),
            id: NEXT_WAIT.fetch_add(1, Ordering::Relaxed),
        };
        std::future::poll_fn(move |cx| {
            let Some(state) = wait.state.upgrade() else {
                return Poll::Ready(false);
            };
            let mut state = state.lock().unwrap();
            if state.completed >= serial {
                return Poll::Ready(true);
            }
            if !state.pending.values().any(|&pending| pending >= serial) {
                return Poll::Ready(false);
            }
            state.waiters.insert(wait.id, cx.waker().clone());
            Poll::Pending
        })
    }

    pub(super) fn ready(&self, frame: RenderFrame) -> bool {
        let state = self.state.lock().unwrap();
        state.pending.contains_key(&frame) || state.pending.len() < MAX_PENDING_FRAMES
    }
    pub(super) fn submitted(&self, frame: RenderFrame) -> Completion {
        let mut state = self.state.lock().unwrap();
        state.serial += 1;
        let serial = state.serial;
        state.pending.insert(frame, serial);
        Completion {
            state: Arc::clone(&self.state),
            frame,
            serial,
            acknowledged: false,
        }
    }
}

// A later cooperative slice extends the same frame's fence. An earlier callback
// must not release its allowance while the newer slice is still executing.
// Cancellation also releases the latest fence, without retaining the GPU device.
pub(super) struct Completion {
    state: Arc<Mutex<State>>,
    frame: RenderFrame,
    serial: u64,
    acknowledged: bool,
}
impl Completion {
    // Dropping a cancelled callback releases pacing capacity. Only an actual
    // queue acknowledgement makes an immutable image eligible for display.
    pub(super) fn complete(mut self) {
        self.acknowledged = true;
    }
}
impl Drop for Completion {
    fn drop(&mut self) {
        let mut state = self.state.lock().unwrap();
        if self.acknowledged {
            state.completed = state.completed.max(self.serial);
        }
        if state.pending.get(&self.frame) == Some(&self.serial) {
            state.pending.remove(&self.frame);
        }
        #[cfg(any(target_arch = "wasm32", test))]
        {
            // A cancellation can also settle a waiter. Never call the executor
            // under the lock it needs to check the original submission.
            let waiters = std::mem::take(&mut state.waiters);
            drop(state);
            for waiter in waiters.into_values() {
                waiter.wake();
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn publication_waits_for_its_own_submission() {
        let pacing = FramePacing::default();
        let frame = RenderFrame::default();
        let earlier = pacing.submitted(frame);
        let cancelled = pacing.submitted(frame);
        let latest = pacing.submitted(frame);
        let serial = pacing.submission_serial();
        earlier.complete();
        drop(cancelled);
        assert!(!pacing.completed_through(serial));
        latest.complete();
        assert!(pacing.completed_through(serial));
    }

    #[test]
    fn submission_wait_tracks_extensions_and_distinguishes_cancellation() {
        use std::future::Future;
        use std::task::{Context, Poll, Wake, Waker};

        struct Signal(AtomicU64);
        impl Wake for Signal {
            fn wake(self: Arc<Self>) {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        }

        let signal = Arc::new(Signal(AtomicU64::new(0)));
        let waker = Waker::from(signal.clone());
        let mut cx = Context::from_waker(&waker);
        let pacing = FramePacing::default();
        let frame = RenderFrame::default();
        let first = pacing.submitted(frame);
        let last = pacing.submitted(frame);
        let serial = pacing.submission_serial();
        for _ in 0..3 {
            let mut cancelled = std::pin::pin!(pacing.wait_for(serial));
            assert!(cancelled.as_mut().poll(&mut cx).is_pending());
            assert_eq!(pacing.state.lock().unwrap().waiters.len(), 1);
        }
        assert!(pacing.state.lock().unwrap().waiters.is_empty());
        let mut pending = std::pin::pin!(pacing.wait_for(serial));
        assert!(pending.as_mut().poll(&mut cx).is_pending());
        assert!(pending.as_mut().poll(&mut cx).is_pending());
        first.complete();
        assert_eq!(signal.0.load(Ordering::Relaxed), 1);
        assert!(pending.as_mut().poll(&mut cx).is_pending());
        last.complete();
        assert_eq!(signal.0.load(Ordering::Relaxed), 2);
        assert_eq!(pending.as_mut().poll(&mut cx), Poll::Ready(true));
        assert!(pollster::block_on(pacing.wait_for(serial)));

        let cancelled = pacing.submitted(frame);
        let mut pending = std::pin::pin!(pacing.wait_for(pacing.submission_serial()));
        assert!(pending.as_mut().poll(&mut cx).is_pending());
        drop(cancelled);
        assert_eq!(pending.as_mut().poll(&mut cx), Poll::Ready(false));
    }

    #[test]
    fn completion_reopens_capacity_without_queueing_more_frames() {
        let pacing = FramePacing::default();
        let a = RenderFrame::default();
        let b = RenderFrame::default();
        let latest = RenderFrame::default();
        let first = pacing.submitted(a);
        let second = pacing.submitted(b);
        for _ in 0..100 {
            assert!(!pacing.ready(latest));
        }
        assert!(
            pacing.ready(b),
            "all layers of an admitted frame can finish"
        );
        let continuation = pacing.submitted(b);
        drop(second);
        assert!(
            !pacing.ready(latest),
            "old completion cannot retire a newer slice"
        );
        drop(first);
        assert!(pacing.ready(latest));
        let newest = pacing.submitted(latest);
        assert!(!pacing.ready(RenderFrame::default()));
        drop(continuation);
        drop(newest);
        assert!(pacing.ready(RenderFrame::default()));
    }
}
