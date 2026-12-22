/// Metric names and label helpers shared by every Sol primitive.
///
/// The names, labels and `status` values are the contract; they are the same
/// in OCaml, TypeScript and Rust.
pub const SOL_SVC_REQUESTS_TOTAL: &str = "sol_svc_requests_total";
pub const SOL_SVC_REQUEST_DURATION_SECONDS: &str = "sol_svc_request_duration_seconds";
pub const SOL_WORKER_MESSAGES_TOTAL: &str = "sol_worker_messages_total";
pub const SOL_WORKER_MESSAGE_DURATION_SECONDS: &str = "sol_worker_message_duration_seconds";
pub const SOL_WORKER_DECODE_ERRORS_TOTAL: &str = "sol_worker_decode_errors_total";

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
}
