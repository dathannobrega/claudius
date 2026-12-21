use serde::{de::DeserializeOwned, Serialize};

/// Largest control message. Snapshots do not travel here.
pub const MAX_FRAME: usize = 256 * 1024;
/// Largest snapshot, compressed.
pub const MAX_BULK_FRAME: usize = 8 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum CodecError {
    #[error("malformed message")]
    Malformed,
    #[error("message has {0} bytes left over")]
    TrailingBytes(usize),
    #[error("message exceeds a limit")]
    LimitExceeded,
    #[error("frame of {0} bytes is too large")]
    FrameTooLarge(usize),
}

/// Limits that the types cannot express.
#[derive(Default)]
pub struct Limits {
    exceeded: bool,
}

impl Limits {
    pub fn at_most(&mut self, length: usize, max: usize) {
        self.exceeded |= length > max;
    }
}

pub trait Validate {
    fn validate(&self, limits: &mut Limits);
}

pub fn encode<T: Serialize>(message: &T) -> Vec<u8> {
    postcard::to_stdvec(message).expect("messages are plain data")
}

pub fn decode<T: DeserializeOwned + Validate>(bytes: &[u8]) -> Result<T, CodecError> {
    let (message, rest) = postcard::take_from_bytes::<T>(bytes).map_err(|_| CodecError::Malformed)?;
    if !rest.is_empty() {
        return Err(CodecError::TrailingBytes(rest.len()));
    }
    let mut limits = Limits::default();
    message.validate(&mut limits);
    if limits.exceeded {
        return Err(CodecError::LimitExceeded);
    }
    Ok(message)
}

/// Adds the length prefix.
pub fn frame(payload: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(4 + payload.len());
    bytes.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    bytes.extend_from_slice(payload);
    bytes
}

/// Splits a byte stream back into frames.
pub struct FrameDecoder {
    buffer: Vec<u8>,
    start: usize,
    max: usize,
}

impl FrameDecoder {
    pub fn new(max: usize) -> Self {
        FrameDecoder { buffer: Vec::new(), start: 0, max }
    }

    pub fn push(&mut self, bytes: &[u8]) {
        if self.start > 0 {
            self.buffer.drain(..self.start);
            self.start = 0;
        }
        self.buffer.extend_from_slice(bytes);
    }

    /// Next complete frame. An error is final: the stream lost its framing.
    pub fn next_frame(&mut self) -> Result<Option<Vec<u8>>, CodecError> {
        let pending = &self.buffer[self.start..];
        let Some(prefix) = pending.first_chunk::<4>() else { return Ok(None) };
        let length = u32::from_le_bytes(*prefix) as usize;
        if length > self.max {
            return Err(CodecError::FrameTooLarge(length));
        }
        let Some(payload) = pending[4..].get(..length) else { return Ok(None) };
        let payload = payload.to_vec();
        self.start += 4 + length;
        Ok(Some(payload))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ClientMessage, SimInput, MAX_ARGS};

    #[test]
    fn frames_survive_any_split() {
        let mut stream = frame(b"one");
        stream.extend(frame(b""));
        stream.extend(frame(&[7; 300]));
        for step in 1..stream.len() {
            let mut decoder = FrameDecoder::new(MAX_FRAME);
            let mut frames = Vec::new();
            for part in stream.chunks(step) {
                decoder.push(part);
                while let Some(payload) = decoder.next_frame().unwrap() {
                    frames.push(payload);
                }
            }
            assert_eq!(frames, [b"one".to_vec(), Vec::new(), vec![7; 300]]);
        }
    }

    #[test]
    fn oversized_frame_is_refused_before_buffering_it() {
        let mut decoder = FrameDecoder::new(10);
        decoder.push(&11u32.to_le_bytes());
        assert_eq!(decoder.next_frame(), Err(CodecError::FrameTooLarge(11)));
    }

    #[test]
    fn limits_are_enforced() {
        let message = |n| ClientMessage::Command { seq: 1, input: SimInput::new(1, 1, vec![0; n]) };
        assert!(decode::<ClientMessage>(&encode(&message(MAX_ARGS))).is_ok());
        assert_eq!(decode::<ClientMessage>(&encode(&message(MAX_ARGS + 1))), Err(CodecError::LimitExceeded));
    }

    #[test]
    fn garbage_never_panics() {
        let mut state = 1u32;
        for length in 0..2000usize {
            let bytes: Vec<u8> = (0..length % 97)
                .map(|_| {
                    state = state.wrapping_mul(1_103_515_245).wrapping_add(12345);
                    (state >> 16) as u8
                })
                .collect();
            let _ = decode::<ClientMessage>(&bytes);
            let _ = decode::<crate::ServerMessage>(&bytes);
        }
    }
}
