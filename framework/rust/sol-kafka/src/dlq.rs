use md5::{Digest, Md5};

pub const HDR_DECODE_ERROR: &str = "X-Sol-Decode-Error";
pub const HDR_ORIGIN_GROUP: &str = "X-Sol-Origin-Group";

const MAX_GROUP_SEGMENT_LEN: usize = 64;
const GROUP_HASH_LEN: usize = 12;

pub fn sanitize_group_id(group_id: &str) -> String {
    let sanitized: String = group_id
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '-' {
                character
            } else {
                '-'
            }
        })
        .collect();
    if sanitized.is_empty() {
        "unscoped".to_string()
    } else {
        sanitized
    }
}

/// The canonical group segment: sanitized, bounded to 64 characters, and
/// always suffixed with a 12-hex MD5 of the *original* group id. Distinct
/// punctuation variants therefore never share a DLQ topic.
pub fn canonical_group_segment(group_id: &str) -> String {
    let readable = sanitize_group_id(group_id);
    let digest = Md5::digest(group_id.as_bytes());
    let hash: String = digest[..6]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let prefix_len = MAX_GROUP_SEGMENT_LEN - GROUP_HASH_LEN - 1;
    let prefix = if readable.len() <= prefix_len {
        readable
    } else {
        readable[..prefix_len].to_string()
    };
    debug_assert_eq!(hash.len(), GROUP_HASH_LEN);
    format!("{prefix}-{hash}")
}

pub fn dlq_topic_name(source: &str, group_id: &str) -> String {
    format!("{source}.{}.dlq", canonical_group_segment(group_id))
}

/// Build the header set a parked record carries: the original headers plus
/// the decode error and origin group. The original's reserved headers are
/// replaced, never duplicated.
pub fn decode_failure_headers(
    original: &[(String, String)],
    decode_error: &str,
    group_id: &str,
) -> Vec<(String, String)> {
    let mut headers = vec![
        (HDR_DECODE_ERROR.to_string(), decode_error.to_string()),
        (HDR_ORIGIN_GROUP.to_string(), group_id.to_string()),
    ];
    headers.extend(
        original
            .iter()
            .filter(|(name, _)| {
                !name.eq_ignore_ascii_case(HDR_DECODE_ERROR)
                    && !name.eq_ignore_ascii_case(HDR_ORIGIN_GROUP)
            })
            .cloned(),
    );
    headers
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_canonical_group_matches_the_other_languages() {
        assert_eq!(canonical_group_segment("payments"), "payments-84d5eaf713c9");
        assert_eq!(
            canonical_group_segment("sol-demo-ts-fulfillment-worker"),
            "sol-demo-ts-fulfillment-worker-a239c8cce37d"
        );
    }

    #[test]
    fn punctuation_variants_do_not_share_a_dlq() {
        assert_ne!(
            canonical_group_segment("pay.ments"),
            canonical_group_segment("pay_ments")
        );
        assert_ne!(
            dlq_topic_name("orders", "pay.ments"),
            dlq_topic_name("orders", "pay_ments")
        );
    }

    #[test]
    fn a_group_segment_is_bounded_and_falls_back_when_empty() {
        let long = canonical_group_segment(&"g".repeat(200));
        assert!(long.len() <= MAX_GROUP_SEGMENT_LEN);
        assert_eq!(
            canonical_group_segment(""),
            "unscoped".to_string() + "-d41d8cd98f00"
        );
    }

    #[test]
    fn decode_failure_headers_lead_with_sol_headers_and_replace_old_ones() {
        let original = vec![
            (HDR_DECODE_ERROR.to_string(), "old".to_string()),
            ("traceparent".to_string(), "00-child".to_string()),
            (HDR_ORIGIN_GROUP.to_string(), "old-group".to_string()),
        ];
        assert_eq!(
            decode_failure_headers(&original, "bad json", "orders-group"),
            vec![
                (HDR_DECODE_ERROR.to_string(), "bad json".to_string()),
                (HDR_ORIGIN_GROUP.to_string(), "orders-group".to_string()),
                ("traceparent".to_string(), "00-child".to_string()),
            ]
        );
    }
}
