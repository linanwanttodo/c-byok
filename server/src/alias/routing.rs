//! Classifies provider failures for alias failover decisions.

use crate::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureKind {
    RateLimit,
    Authorization,
    Transient,
    Request,
}

/// `None` means the error carries no upstream signal (protocol, cancelled,
/// configuration); those never trigger failover.
pub fn classify(error: &Error) -> Option<FailureKind> {
    match error {
        Error::Http(source)
            if source.is_connect()
                || source.is_timeout()
                || source.is_body()
                || source.is_request() =>
        {
            Some(FailureKind::Transient)
        }
        Error::Provider(message) => Some(classify_message(message)),
        _ => None,
    }
}

/// Built-in providers embed the upstream status in the provider error text:
/// `"{label} {status}: {body}"`. The status may render as `400` or
/// `400 Bad Request`, so scan for the first three-digit token.
fn classify_message(message: &str) -> FailureKind {
    let status = message
        .split(':')
        .next()
        .unwrap_or_default()
        .split_whitespace()
        .find(|token| {
            token.len() == 3 && token.bytes().all(|byte| byte.is_ascii_digit())
        })
        .unwrap_or_default();
    match status {
        "429" => FailureKind::RateLimit,
        "401" | "403" => FailureKind::Authorization,
        status if status.len() == 3 && status.bytes().all(|byte| byte.is_ascii_digit()) => {
            match status.as_bytes()[0] {
                b'5' => FailureKind::Transient,
                _ => FailureKind::Request,
            }
        }
        _ => FailureKind::Transient,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_statuses_map_to_failover_kinds() {
        assert_eq!(
            classify(&Error::Provider("OpenAI Chat 429: limited".into())),
            Some(FailureKind::RateLimit)
        );
        assert_eq!(
            classify(&Error::Provider("Anthropic 401: bad key".into())),
            Some(FailureKind::Authorization)
        );
        assert_eq!(
            classify(&Error::Provider("OpenAI Chat 503: down".into())),
            Some(FailureKind::Transient)
        );
        assert_eq!(
            classify(&Error::Provider("OpenAI Chat 400: bad request".into())),
            Some(FailureKind::Request)
        );
        assert_eq!(
            classify(&Error::Provider(
                "provider stream idle timeout: no events".into()
            )),
            Some(FailureKind::Transient)
        );
        assert_eq!(classify(&Error::Protocol("bad".into())), None);
        assert_eq!(classify(&Error::Cancelled), None);
    }
}
