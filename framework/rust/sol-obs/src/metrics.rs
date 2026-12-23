/// Metric names and label helpers shared by every Sol primitive.
///
/// The names, labels and `status` values are the contract; they are the same
/// in OCaml, TypeScript and Rust.
pub const SOL_SVC_REQUESTS_TOTAL: &str = "sol_svc_requests_total";
pub const SOL_SVC_REQUEST_DURATION_SECONDS: &str = "sol_svc_request_duration_seconds";
pub const SOL_WORKER_MESSAGES_TOTAL: &str = "sol_worker_messages_total";
pub const SOL_WORKER_MESSAGE_DURATION_SECONDS: &str = "sol_worker_message_duration_seconds";
pub const SOL_WORKER_DECODE_ERRORS_TOTAL: &str = "sol_worker_decode_errors_total";
pub const SOL_WORKER_MESSAGE_STATUS_OK: &str = "ok";
pub const SOL_WORKER_MESSAGE_STATUS_FAIL: &str = "fail";
pub const SOL_WORKER_MESSAGE_STATUS_ACK_FAILED: &str = "ack_failed";
pub const SOL_WORKER_MESSAGE_STATUSES: [&str; 3] = [
    SOL_WORKER_MESSAGE_STATUS_OK,
    SOL_WORKER_MESSAGE_STATUS_FAIL,
    SOL_WORKER_MESSAGE_STATUS_ACK_FAILED,
];

pub const SOL_SVC_HTTP_METHODS: [&str; 6] = ["GET", "POST", "PUT", "PATCH", "DELETE", "OTHER"];
pub const SOL_SVC_STATUS_CLASSES: [&str; 4] = ["2xx", "3xx", "4xx", "5xx"];
pub const UNMATCHED_ROUTE: &str = "unmatched";

/// Normalise an HTTP method to the Sol method label vocabulary.
pub fn http_method_label(method: &str) -> &'static str {
    match method.to_ascii_uppercase().as_str() {
        "GET" => "GET",
        "POST" => "POST",
        "PUT" => "PUT",
        "PATCH" => "PATCH",
        "DELETE" => "DELETE",
        _ => "OTHER",
    }
}

/// `status_class` is the HTTP status's hundreds family: `2xx`, `4xx`, ...
pub fn status_class(status: u16) -> String {
    format!("{}xx", status / 100)
}

/// Normalise a router pattern into the language-neutral route label used as a
/// metric label. Axum writes a parameter as `{id}`; Sol writes it as `:id`, the
/// same label OCaml and TypeScript emit.
pub fn route_label(pattern: &str) -> String {
    if !pattern.contains('{') {
        return pattern.to_string();
    }
    let mut out = String::with_capacity(pattern.len());
    let mut in_parameter = false;
    for character in pattern.chars() {
        match character {
            '{' => {
                out.push(':');
                in_parameter = true;
            }
            '}' => in_parameter = false,
            '*' if in_parameter => {}
            _ => out.push(character),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_class_is_the_hundreds_family() {
        assert_eq!(status_class(200), "2xx");
        assert_eq!(status_class(404), "4xx");
        assert_eq!(status_class(503), "5xx");
    }

    #[test]
    fn route_label_matches_the_other_languages() {
        assert_eq!(route_label("/charges"), "/charges");
        assert_eq!(route_label("/charges/{id}"), "/charges/:id");
        assert_eq!(route_label("/files/{*path}"), "/files/:path");
    }

    #[test]
    fn method_label_uses_the_canonical_values() {
        assert_eq!(http_method_label("GET"), "GET");
        assert_eq!(http_method_label("get"), "GET");
        assert_eq!(http_method_label("BREW"), "OTHER");
        assert_eq!(
            SOL_SVC_HTTP_METHODS,
            ["GET", "POST", "PUT", "PATCH", "DELETE", "OTHER"]
        );
    }

    #[test]
    fn worker_status_vocabulary_is_canonical() {
        assert_eq!(SOL_WORKER_MESSAGE_STATUSES, ["ok", "fail", "ack_failed"]);
    }
}
