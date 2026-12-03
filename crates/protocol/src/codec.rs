use std::io::{Read, Write};

use serde::{de::DeserializeOwned, Serialize};
use thiserror::Error;

pub const MAX_FRAME_LEN: usize = 4 * 1024 * 1024;
const HEADER_LEN: usize = 4;

#[derive(Debug, Error)]
pub enum ProtocolError {
    #[error("network I/O failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("message codec failed: {0}")]
    Codec(#[from] postcard::Error),
    #[error("frame has {0} bytes; the limit is {MAX_FRAME_LEN}")]
    FrameTooLarge(usize),
    #[error("frames cannot be empty")]
    EmptyFrame,
    #[error("message has {0} trailing bytes")]
    TrailingData(usize),
}

pub fn encode<T: Serialize>(message: &T) -> Result<Vec<u8>, ProtocolError> {
    let payload = postcard::to_allocvec(message)?;
    if payload.is_empty() {
        return Err(ProtocolError::EmptyFrame);
    }
    if payload.len() > MAX_FRAME_LEN {
        return Err(ProtocolError::FrameTooLarge(payload.len()));
    }
    let mut frame = Vec::with_capacity(HEADER_LEN + payload.len());
    frame.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    frame.extend_from_slice(&payload);
    Ok(frame)
}

pub fn decode<T: DeserializeOwned>(payload: &[u8]) -> Result<T, ProtocolError> {
    if payload.is_empty() {
        return Err(ProtocolError::EmptyFrame);
    }
    if payload.len() > MAX_FRAME_LEN {
        return Err(ProtocolError::FrameTooLarge(payload.len()));
    }
    let (message, remaining) = postcard::take_from_bytes(payload)?;
    if !remaining.is_empty() {
        return Err(ProtocolError::TrailingData(remaining.len()));
    }
    Ok(message)
}

pub fn write_frame<T: Serialize, W: Write>(
    writer: &mut W,
    message: &T,
) -> Result<(), ProtocolError> {
    writer.write_all(&encode(message)?)?;
    writer.flush()?;
    Ok(())
}

pub fn read_frame<T: DeserializeOwned, R: Read>(reader: &mut R) -> Result<T, ProtocolError> {
    let mut header = [0_u8; HEADER_LEN];
    reader.read_exact(&mut header)?;
    let len = usize::try_from(u32::from_le_bytes(header)).expect("u32 always fits in usize");
    validate_len(len)?;
    let mut payload = vec![0; len];
    reader.read_exact(&mut payload)?;
    decode(&payload)
}

fn validate_len(len: usize) -> Result<(), ProtocolError> {
    if len == 0 {
        Err(ProtocolError::EmptyFrame)
    } else if len > MAX_FRAME_LEN {
        Err(ProtocolError::FrameTooLarge(len))
    } else {
        Ok(())
    }
}

#[cfg(feature = "async")]
pub async fn write_frame_async<T: Serialize, W: tokio::io::AsyncWrite + Unpin>(
    writer: &mut W,
    message: &T,
) -> Result<(), ProtocolError> {
    use tokio::io::AsyncWriteExt;

    writer.write_all(&encode(message)?).await?;
    writer.flush().await?;
    Ok(())
}

#[cfg(feature = "async")]
pub async fn read_payload_async<R: tokio::io::AsyncRead + Unpin>(
    reader: &mut R,
) -> Result<Vec<u8>, ProtocolError> {
    use tokio::io::AsyncReadExt;

    let len = reader.read_u32_le().await? as usize;
    validate_len(len)?;
    let mut payload = vec![0; len];
    reader.read_exact(&mut payload).await?;
    Ok(payload)
}

#[cfg(feature = "async")]
pub async fn read_frame_async<T: DeserializeOwned, R: tokio::io::AsyncRead + Unpin>(
    reader: &mut R,
) -> Result<T, ProtocolError> {
    decode(&read_payload_async(reader).await?)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use miners_core::Action;

    use super::*;
    use crate::ClientMessage;

    #[test]
    fn action_is_compact_and_roundtrips() {
        let message = ClientMessage::Action {
            request_id: 129,
            action: Action::Reveal { index: 500 },
        };
        let frame = encode(&message).unwrap();
        let decoded: ClientMessage = read_frame(&mut Cursor::new(frame.clone())).unwrap();
        assert_eq!(decoded, message);
        assert_eq!(&frame[..4], &((frame.len() - 4) as u32).to_le_bytes());
        assert!(
            frame.len() < 16,
            "small actions must have small frames: {frame:?}"
        );
    }

    #[test]
    fn rejects_zero_and_oversized_lengths_before_allocating() {
        let zero: Result<ClientMessage, _> = read_frame(&mut Cursor::new(0_u32.to_le_bytes()));
        assert!(matches!(zero, Err(ProtocolError::EmptyFrame)));

        let huge = ((MAX_FRAME_LEN + 1) as u32).to_le_bytes();
        let error: Result<ClientMessage, _> = read_frame(&mut Cursor::new(huge));
        assert!(matches!(error, Err(ProtocolError::FrameTooLarge(_))));
    }

    #[test]
    fn rejects_trailing_payload_bytes() {
        let message = ClientMessage::Ping { nonce: 42 };
        let payload = postcard::to_allocvec(&message).unwrap();
        let mut malformed = payload.clone();
        malformed.push(0);
        assert!(matches!(
            decode::<ClientMessage>(&malformed),
            Err(ProtocolError::TrailingData(1))
        ));
        assert_eq!(decode::<ClientMessage>(&payload).unwrap(), message);
    }

    #[cfg(feature = "async")]
    #[tokio::test]
    async fn async_codec_roundtrip() {
        let message = ClientMessage::Ping { nonce: u64::MAX };
        let mut bytes = Vec::new();
        write_frame_async(&mut bytes, &message).await.unwrap();
        let decoded: ClientMessage = read_frame_async(&mut bytes.as_slice()).await.unwrap();
        assert_eq!(decoded, message);
    }
}
