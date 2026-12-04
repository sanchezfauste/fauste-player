//! Real-time priority for a callback thread the audio system started
//! without it. cpal promotes the threads of its ALSA, PipeWire and WASAPI
//! hosts, but its PulseAudio host renders on the client's own thread at
//! normal priority, where a busy machine (a package upgrade on two cores)
//! holds it back long enough to be heard.
//!
//! Asking the system (rtkit, over D-Bus) is I/O, so it cannot happen on the
//! callback: the callback names its thread once, and a helper thread asks.

use std::sync::atomic::{AtomicU8, Ordering};
use std::thread::{self, Thread};
use std::time::Duration;

/// How long the helper sleeps between looks when nobody wakes it (a stream
/// dropped before its first callback).
const IDLE: Duration = Duration::from_secs(1);

/// The callback's half: hands its thread over once.
pub(crate) struct Promoter<T> {
    /// `None` only while dropping: the helper must see it abandoned when
    /// woken.
    slot: Option<rtrb::Producer<T>>,
    helper: Thread,
    offered: bool,
}

impl<T: Send + 'static> Promoter<T> {
    /// Starts the helper; `promote` runs on it with the first thread offered.
    /// The helper ends after that, or once the promoter is dropped.
    pub(crate) fn spawn(promote: impl FnOnce(T) + Send + 'static) -> std::io::Result<Self> {
        let (slot, mut offered) = rtrb::RingBuffer::new(1);
        let helper = thread::Builder::new()
            .name("fp-rt-promote".to_owned())
            .spawn(move || {
                loop {
                    if let Ok(info) = offered.pop() {
                        promote(info);
                        return;
                    }
                    if offered.is_abandoned() {
                        return;
                    }
                    thread::park_timeout(IDLE);
                }
            })?;
        Ok(Self {
            slot: Some(slot),
            helper: helper.thread().clone(),
            offered: false,
        })
    }

    /// Called on the callback thread at every callback; only the first call
    /// runs `info` (which names the calling thread) and wakes the helper.
    /// Real-time safe: a push into a preallocated slot and an unpark.
    pub(crate) fn offer(&mut self, info: impl FnOnce() -> Option<T>) {
        if self.offered {
            return;
        }
        self.offered = true;
        if let (Some(info), Some(slot)) = (info(), self.slot.as_mut()) {
            let _ = slot.push(info);
            self.helper.unpark();
        }
    }
}

/// The last promotion outcome, so it is logged once rather than at every
/// stream: a lost device is reopened every few seconds, and the system
/// refuses each time.
pub(crate) struct LastOutcome(AtomicU8);

impl LastOutcome {
    const NONE: u8 = 0;
    const DENIED: u8 = 1;
    const PROMOTED: u8 = 2;

    pub(crate) const fn new() -> Self {
        Self(AtomicU8::new(Self::NONE))
    }

    /// Records an outcome; true when it differs from the last one.
    pub(crate) fn changed(&self, promoted: bool) -> bool {
        let now = if promoted {
            Self::PROMOTED
        } else {
            Self::DENIED
        };
        self.0.swap(now, Ordering::AcqRel) != now
    }

    /// Logs a promotion outcome when it changed; true when it was
    /// refused, which the caller reports every time.
    pub(crate) fn record<E: std::fmt::Display>(&self, outcome: Result<(), E>) -> bool {
        match outcome {
            Ok(()) => {
                if self.changed(true) {
                    tracing::info!("the PulseAudio client thread runs in real time");
                }
                false
            }
            Err(error) => {
                if self.changed(false) {
                    tracing::warn!(%error, "the PulseAudio client thread stays at normal priority");
                }
                true
            }
        }
    }
}

impl<T> Drop for Promoter<T> {
    fn drop(&mut self) {
        // Abandoned first, so the helper woken here ends at once.
        drop(self.slot.take());
        self.helper.unpark();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn the_first_offer_is_promoted_on_the_helper_thread() {
        let (tx, rx) = mpsc::channel();
        let mut promoter = Promoter::spawn(move |info: u32| {
            let _ = tx.send((info, thread::current().name().map(str::to_owned)));
        })
        .unwrap();
        promoter.offer(|| Some(7));
        promoter.offer(|| panic!("named once"));
        let (info, name) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(info, 7);
        assert_eq!(name.as_deref(), Some("fp-rt-promote"));
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());
    }

    #[test]
    fn the_helper_ends_at_once_when_the_stream_goes_first() {
        let (tx, rx) = mpsc::channel::<()>();
        let promoter = Promoter::spawn(move |_: u32| drop(tx)).unwrap();
        // Let the helper park first.
        thread::sleep(Duration::from_millis(50));
        let start = std::time::Instant::now();
        drop(promoter);
        // `tx` lives in the helper's closure: dropped when the helper ends.
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_err());
        assert!(start.elapsed() < Duration::from_millis(500));
    }

    #[test]
    fn only_a_changed_outcome_is_reported() {
        let last = LastOutcome::new();
        assert!(last.changed(false), "the first refusal");
        assert!(!last.changed(false), "a stream reopened, refused again");
        assert!(!last.changed(false));
        assert!(last.changed(true), "promoted after all");
        assert!(!last.changed(true));
        assert!(last.changed(false));
    }

    #[test]
    fn every_refusal_is_reported_but_logged_once() {
        let last = LastOutcome::new();
        assert!(last.record(Err("denied")), "a refusal is reported");
        assert!(last.record(Err("denied")), "and again at the next stream");
        assert!(!last.record(Ok::<(), &str>(())), "a promotion is not");
    }

    #[test]
    fn a_thread_that_cannot_be_named_is_not_promoted() {
        let (tx, rx) = mpsc::channel::<u32>();
        let mut promoter = Promoter::spawn(move |info| {
            let _ = tx.send(info);
        })
        .unwrap();
        promoter.offer(|| None);
        promoter.offer(|| Some(1));
        drop(promoter);
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
    }
}
