//! Versioned, length-prefixed binary messages for Miners.
//!
//! Payloads use `postcard`, so enum tags and integers have a small wire representation and no
//! field names are transmitted. The framing helpers enforce a hard allocation limit.

mod codec;
mod messages;

pub use codec::{decode, encode, read_frame, write_frame, ProtocolError, MAX_FRAME_LEN};
#[cfg(feature = "async")]
pub use codec::{read_frame_async, read_payload_async, write_frame_async};
pub use messages::{ClientMessage, Connect, ServerMessage, PROTOCOL_VERSION};
