//! Defines commands accepted by a Conversation runtime.

use tokio::sync::oneshot;

use crate::{cursor::protocol::proto::agent::v1 as pb, Error, Result};

#[derive(Debug)]
pub enum RunFinish {
    TurnCompleted,
    Transport(TransportFinish),
}

#[derive(Debug)]
pub enum TransportFinish {
    Success,
    Failed(Error),
    Cancelled,
}

#[derive(Debug)]
pub enum TransportCommand {
    Append {
        seqno: i64,
        message: Box<pb::AgentClientMessage>,
    },
    InjectUserMessage {
        text: String,
        message_id: String,
        reply: oneshot::Sender<Result<()>>,
    },
    RunFinished {
        generation: u64,
        finish: RunFinish,
    },
    Disconnect,
}
