use crate::Error;

const HEADER_LEN: usize = 5;
const MAGIC: u8 = 0;

/// Frame a JSON payload in the Confluent wire format: magic byte `0x00`, a
/// 4-byte big-endian schema id, then the JSON bytes.
pub fn encode_wire(schema_id: u32, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER_LEN + payload.len());
    out.push(MAGIC);
    out.extend_from_slice(&schema_id.to_be_bytes());
    out.extend_from_slice(payload);
    out
}

/// Decode the Confluent frame, returning the schema id and the JSON bytes.
pub fn decode_wire(bytes: &[u8]) -> Result<(u32, Vec<u8>), Error> {
    if bytes.len() < HEADER_LEN {
        return Err(Error::Wire("message too short".to_string()));
    }
    if bytes[0] != MAGIC {
        return Err(Error::Wire("invalid magic byte".to_string()));
    }
    let schema_id = u32::from_be_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]);
    Ok((schema_id, bytes[HEADER_LEN..].to_vec()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_the_confluent_frame() {
        let encoded = encode_wire(42, br#"{"id":"abc"}"#);
        assert_eq!(&encoded[..5], &[0, 0, 0, 0, 42]);
        let (schema_id, payload) = decode_wire(&encoded).unwrap();
        assert_eq!(schema_id, 42);
        assert_eq!(payload, br#"{"id":"abc"}"#);
    }

    #[test]
    fn rejects_a_bad_magic_byte_or_short_frame() {
        assert!(decode_wire(&[1, 0, 0, 0, 1]).is_err());
        assert!(decode_wire(&[0, 0, 0]).is_err());
    }
}
