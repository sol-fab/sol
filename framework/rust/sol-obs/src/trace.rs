use rand::RngCore;

const TRACEPARENT: &str = "traceparent";

/// A W3C trace context: the 128-bit trace id, the 64-bit parent span id and
/// the trace flags byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TraceContext {
    pub trace_id: [u8; 16],
    pub span_id: [u8; 8],
    pub trace_flags: u8,
}

impl TraceContext {
    /// Parse a W3C `traceparent` value. Anything malformed is `None`; no
    /// partial identity is ever accepted.
    pub fn parse(value: &str) -> Option<Self> {
        let value = value.trim();
        let parts: Vec<&str> = value.split('-').collect();
        if parts.len() < 4 {
            return None;
        }
        let version = parts[0];
        if version.len() != 2 || version.eq_ignore_ascii_case("ff") {
            return None;
        }
        if parts[1].len() != 32 || parts[2].len() != 16 || parts[3].len() != 2 {
            return None;
        }
        let trace_id = hex16(parts[1])?;
        if trace_id == [0u8; 16] {
            return None;
        }
        let span_id = hex8(parts[2])?;
        if span_id == [0u8; 8] {
            return None;
        }
        let trace_flags = u8::from_str_radix(parts[3], 16).ok()?;
        Some(Self {
            trace_id,
            span_id,
            trace_flags,
        })
    }

    pub fn header_value(&self) -> String {
        format!(
            "00-{}-{}-{:02x}",
            hex(&self.trace_id),
            hex(&self.span_id),
            self.trace_flags
        )
    }

    /// Start a new trace with random identifiers.
    pub fn new_trace() -> Self {
        let mut trace_id = [0u8; 16];
        let mut span_id = [0u8; 8];
        let mut rng = rand::thread_rng();
        rng.fill_bytes(&mut trace_id);
        rng.fill_bytes(&mut span_id);
        if trace_id == [0u8; 16] {
            trace_id[15] = 1;
        }
        if span_id == [0u8; 8] {
            span_id[7] = 1;
        }
        Self {
            trace_id,
            span_id,
            trace_flags: 1,
        }
    }

    /// A child span of this context (same trace, new span id).
    pub fn child(&self) -> Self {
        let mut span_id = [0u8; 8];
        rand::thread_rng().fill_bytes(&mut span_id);
        if span_id == [0u8; 8] {
            span_id[7] = 1;
        }
        Self {
            trace_id: self.trace_id,
            span_id,
            trace_flags: self.trace_flags,
        }
    }

    pub fn trace_id_hex(&self) -> String {
        hex(&self.trace_id)
    }

    pub fn span_id_hex(&self) -> String {
        hex(&self.span_id)
    }
}

/// Extract the first `traceparent` from a set of headers.
pub fn extract<'a>(headers: impl IntoIterator<Item = (&'a str, &'a str)>) -> Option<TraceContext> {
    headers
        .into_iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(TRACEPARENT))
        .and_then(|(_, value)| TraceContext::parse(value))
}

/// The public header helper: read a `traceparent` from string header pairs.
pub fn extract_traceparent(headers: &[(String, String)]) -> Option<TraceContext> {
    extract(
        headers
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str())),
    )
}

/// The public header helper: set `traceparent` in string header pairs.
pub fn inject_traceparent(headers: &mut Vec<(String, String)>, context: &TraceContext) {
    inject(headers, context);
}

/// Replace the `traceparent` header in place, preserving any other headers.
pub fn inject(headers: &mut Vec<(String, String)>, context: &TraceContext) {
    headers.retain(|(name, _)| !name.eq_ignore_ascii_case(TRACEPARENT));
    headers.push((TRACEPARENT.to_string(), context.header_value()));
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn hex16(value: &str) -> Option<[u8; 16]> {
    let bytes = hex_decode(value)?;
    bytes.try_into().ok()
}

fn hex8(value: &str) -> Option<[u8; 8]> {
    let bytes = hex_decode(value)?;
    bytes.try_into().ok()
}

fn hex_decode(value: &str) -> Option<Vec<u8>> {
    if value.len() & 1 != 0 {
        return None;
    }
    (0..value.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&value[index..index + 2], 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_round_trips_a_traceparent() {
        let value = "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01";
        let context = TraceContext::parse(value).expect("valid traceparent");
        assert_eq!(context.header_value(), value);
    }

    #[test]
    fn rejects_zero_identifiers_and_bad_versions() {
        assert!(
            TraceContext::parse("00-00000000000000000000000000000000-00f067aa0ba902b7-01")
                .is_none()
        );
        assert!(
            TraceContext::parse("ff-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01")
                .is_none()
        );
        assert!(TraceContext::parse("garbage").is_none());
    }

    #[test]
    fn extracts_case_insensitively_and_replaces_on_inject() {
        let mut headers = vec![("TraceParent".to_string(), "bad".to_string())];
        let context = TraceContext::new_trace();
        inject(&mut headers, &context);
        assert_eq!(headers.len(), 1);
        assert_eq!(
            extract(headers.iter().map(|(k, v)| (k.as_str(), v.as_str()))),
            Some(context)
        );
    }
}
