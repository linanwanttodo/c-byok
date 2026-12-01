//! Buffers, replays, broadcasts, and atomically closes downstream output.

use bytes::Bytes;
use tokio::sync::mpsc;

pub struct OutputHub {
    limit: usize,
    state: parking_lot::Mutex<OutputState>,
}

impl Default for OutputHub {
    fn default() -> Self {
        Self {
            limit: MAX_HISTORY_BYTES,
            state: parking_lot::Mutex::default(),
        }
    }
}

const MAX_HISTORY_BYTES: usize = 64 << 20;

#[derive(Default)]
struct OutputState {
    history: Vec<Bytes>,
    history_bytes: usize,
    subscribers: Vec<mpsc::UnboundedSender<Bytes>>,
    closed: bool,
}

impl OutputHub {
    pub fn emit(&self, frame: Bytes) -> bool {
        let mut state = self.state.lock();
        if state.closed {
            return false;
        }
        if state.history_bytes + frame.len() > self.limit {
            tracing::warn!(
                limit = self.limit,
                "transport output buffer limit reached; ending the run"
            );
            return false;
        }
        state.history_bytes += frame.len();
        state.history.push(frame.clone());
        state
            .subscribers
            .retain(|subscriber| subscriber.send(frame.clone()).is_ok());
        true
    }

    pub fn subscribe(&self) -> mpsc::UnboundedReceiver<Bytes> {
        let (sender, receiver) = mpsc::unbounded_channel();
        let mut state = self.state.lock();
        for frame in &state.history {
            let _ = sender.send(frame.clone());
        }
        if !state.closed {
            state.subscribers.push(sender);
        }
        receiver
    }

    pub fn close(&self) -> bool {
        let mut state = self.state.lock();
        if state.closed {
            return false;
        }
        state.closed = true;
        state.subscribers.clear();
        drop(state);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hub(limit: usize) -> OutputHub {
        OutputHub {
            limit,
            state: parking_lot::Mutex::default(),
        }
    }

    #[test]
    fn history_limit_ends_the_transport() {
        let hub = hub(8);
        assert!(hub.emit(Bytes::from_static(b"1234")));
        assert!(hub.emit(Bytes::from_static(b"5678")));
        assert!(!hub.emit(Bytes::from_static(b"9")));
        assert!(hub.close());
        assert!(!hub.emit(Bytes::from_static(b"0")));
    }

    #[test]
    fn subscribers_replay_history_before_live_frames() {
        let hub = hub(64);
        assert!(hub.emit(Bytes::from_static(b"a")));
        let mut subscriber = hub.subscribe();
        assert_eq!(subscriber.try_recv().unwrap(), Bytes::from_static(b"a"));
        assert!(hub.emit(Bytes::from_static(b"b")));
        assert_eq!(subscriber.try_recv().unwrap(), Bytes::from_static(b"b"));
    }
}
