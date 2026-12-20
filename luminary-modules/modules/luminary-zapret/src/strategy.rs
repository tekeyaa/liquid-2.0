//! Experimental, transport-independent TLS record reframing.
//!
//! Only the first complete, unencrypted ClientHello record is eligible.
//! The TLS handshake payload is preserved byte for byte. This does not
//! implement a proxy, manipulate TCP packet boundaries or guarantee DPI bypass.

const TLS_HEADER: usize = 5;
const HANDSHAKE_HEADER: usize = 4;
pub const MAX_INITIAL_RECORD: usize = TLS_HEADER + 16_384;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SkipReason {
    UnsupportedRecord,
    UnsupportedHandshake,
    InvalidLength,
    InvalidSplit,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Outcome {
    /// Total number of prefix bytes needed, bounded by MAX_INITIAL_RECORD.
    NeedMore(usize),
    /// Forward the original stream without modifying it.
    Unchanged(SkipReason),
    /// Send these bytes in lieu of the first `consumed` original bytes.
    /// Any input bytes after consumed must be forwarded unchanged.
    Fragmented { bytes: Vec<u8>, consumed: usize },
}

/// Reframe one complete plaintext ClientHello into two TLS handshake records.
/// `first_fragment_len` is measured in handshake payload bytes, not wire bytes.
/// Run at most once per connection, before any TLS handshake bytes are forwarded.
pub fn fragment_initial_client_hello(input: &[u8], first_fragment_len: usize) -> Outcome {
    if input.len() < TLS_HEADER {
        return Outcome::NeedMore(TLS_HEADER);
    }
    // TLS handshake content type and plausible legacy record version.
    if input[0] != 22 || input[1] != 3 || !(1..=3).contains(&input[2]) {
        return Outcome::Unchanged(SkipReason::UnsupportedRecord);
    }
    let payload_len = usize::from(u16::from_be_bytes([input[3], input[4]]));
    if !(HANDSHAKE_HEADER..=16_384).contains(&payload_len) {
        return Outcome::Unchanged(SkipReason::InvalidLength);
    }
    let consumed = TLS_HEADER + payload_len;
    if input.len() < consumed {
        return Outcome::NeedMore(consumed);
    }
    let payload = &input[TLS_HEADER..consumed];
    let message_len =
        (usize::from(payload[1]) << 16) | (usize::from(payload[2]) << 8) | usize::from(payload[3]);
    // Reject partial or coalesced handshake messages. No attempt to parse or
    // rewrite the extensions, nor to touch any other TLS records.
    if payload[0] != 1 || message_len != payload.len() - HANDSHAKE_HEADER || message_len < 41 {
        return Outcome::Unchanged(SkipReason::UnsupportedHandshake);
    }
    // Keep the handshake header intact; both fragments must be nonempty.
    if !(HANDSHAKE_HEADER..payload.len()).contains(&first_fragment_len) {
        return Outcome::Unchanged(SkipReason::InvalidSplit);
    }
    let (a, b) = payload.split_at(first_fragment_len);
    let mut bytes = Vec::with_capacity(consumed + TLS_HEADER);
    append_record(&mut bytes, [input[1], input[2]], a);
    append_record(&mut bytes, [input[1], input[2]], b);
    Outcome::Fragmented { bytes, consumed }
}

fn append_record(out: &mut Vec<u8>, version: [u8; 2], payload: &[u8]) {
    // All callers have already enforced the 16 KiB TLS plaintext limit.
    out.push(22);
    out.extend_from_slice(&version);
    out.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    out.extend_from_slice(payload);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client_hello() -> Vec<u8> {
        // Structurally representative ClientHello, not cryptographic material.
        let mut body = vec![3, 3];
        body.extend_from_slice(&[0x42; 32]);
        body.extend_from_slice(&[0, 0, 2, 0x13, 1, 1, 0, 0, 0]);
        let len = body.len();
        let mut payload = vec![1, 0, (len >> 8) as u8, len as u8];
        payload.extend_from_slice(&body);
        let mut record = Vec::new();
        append_record(&mut record, [3, 1], &payload);
        record
    }

    fn deframe(records: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut pos = 0;
        while pos < records.len() {
            assert_eq!(records[pos], 22);
            let len = usize::from(u16::from_be_bytes([records[pos + 3], records[pos + 4]]));
            out.extend_from_slice(&records[pos + TLS_HEADER..pos + TLS_HEADER + len]);
            pos += TLS_HEADER + len;
        }
        out
    }

    #[test]
    fn all_valid_split_offsets_preserve_transcript() {
        let original = client_hello();
        for split in HANDSHAKE_HEADER..original.len() - TLS_HEADER {
            match fragment_initial_client_hello(&original, split) {
                Outcome::Fragmented { bytes, consumed } => {
                    assert_eq!(consumed, original.len());
                    assert_eq!(bytes.len(), original.len() + TLS_HEADER);
                    assert_eq!(deframe(&bytes), original[TLS_HEADER..]);
                    assert_eq!(&bytes[1..3], &original[1..3]);
                    assert_eq!(&bytes[6 + split..8 + split], &original[1..3]);
                }
                other => panic!("unexpected outcome: {other:?}"),
            }
        }
    }

    #[test]
    fn every_incomplete_prefix_has_a_bounded_read_requirement() {
        let hello = client_hello();
        for i in 0..hello.len() {
            let expected = if i < TLS_HEADER {
                TLS_HEADER
            } else {
                hello.len()
            };
            assert_eq!(
                fragment_initial_client_hello(&hello[..i], HANDSHAKE_HEADER),
                Outcome::NeedMore(expected),
            );
            assert!(expected <= MAX_INITIAL_RECORD);
        }
    }

    #[test]
    fn trailing_bytes_are_not_consumed() {
        let mut hello = client_hello();
        let record_len = hello.len();
        let tail = [23, 3, 3, 0, 3, 11, 12, 13];
        hello.extend_from_slice(&tail);
        match fragment_initial_client_hello(&hello, 8) {
            Outcome::Fragmented { consumed, .. } => {
                assert_eq!(consumed, record_len);
                assert_eq!(&hello[consumed..], &tail);
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
    }

    #[test]
    fn rejects_other_records_and_malformed_lengths() {
        let mut hello = client_hello();
        hello[0] = 23;
        assert_eq!(
            fragment_initial_client_hello(&hello, 8),
            Outcome::Unchanged(SkipReason::UnsupportedRecord)
        );
        hello[0] = 22;
        hello[3] = 0xff;
        assert_eq!(
            fragment_initial_client_hello(&hello, 8),
            Outcome::Unchanged(SkipReason::InvalidLength)
        );
        let mut hello = client_hello();
        hello[8] = 0;
        assert_eq!(
            fragment_initial_client_hello(&hello, 8),
            Outcome::Unchanged(SkipReason::UnsupportedHandshake)
        );
    }

    #[test]
    fn refuses_invalid_split() {
        let hello = client_hello();
        for split in [0, 3, hello.len() - TLS_HEADER, usize::MAX] {
            assert_eq!(
                fragment_initial_client_hello(&hello, split),
                Outcome::Unchanged(SkipReason::InvalidSplit)
            );
        }
    }

    #[test]
    fn arbitrary_short_inputs_do_not_panic() {
        for len in 0..100 {
            for value in [0, 1, 3, 22, 23, 255] {
                let input = vec![value; len];
                let _ = fragment_initial_client_hello(&input, 8);
            }
        }
    }
}
