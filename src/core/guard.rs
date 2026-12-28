use crate::core::types::CaptureModeStatus;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FeedbackGuardError {
    SelfRoutingLoopbackForbidden { endpoint_id: String },
}

impl fmt::Display for FeedbackGuardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SelfRoutingLoopbackForbidden { endpoint_id } => write!(
                f,
                "self-routing loopback forbidden for captured endpoint '{endpoint_id}'"
            ),
        }
    }
}

impl std::error::Error for FeedbackGuardError {}

/// Deterministic 64-bit FNV-1a hash of an endpoint ID (ASCII case-insensitive).
#[inline]
pub fn endpoint_id_hash(id: &str) -> u64 {
    const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0100_0000_01b3;

    let mut hash = FNV_OFFSET_BASIS;
    for &b in id.as_bytes() {
        hash ^= u64::from(b.to_ascii_lowercase());
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

/// Validates whether activating `endpoint_id` as a render sink is safe under `capture_mode`.
pub fn validate_sink_activation(
    capture_mode: CaptureModeStatus,
    endpoint_id: &str,
    captured_endpoint_id: Option<&str>,
) -> Result<(), FeedbackGuardError> {
    match capture_mode {
        CaptureModeStatus::ProcessLoopbackActive { .. } => Ok(()),
        CaptureModeStatus::EndpointLoopbackFallback {
            captured_endpoint_hash,
        } => {
            let string_match = captured_endpoint_id
                .map(|cap| cap.eq_ignore_ascii_case(endpoint_id))
                .unwrap_or(false);
            let hash_match = endpoint_id_hash(endpoint_id) == captured_endpoint_hash;

            if string_match || hash_match {
                Err(FeedbackGuardError::SelfRoutingLoopbackForbidden {
                    endpoint_id: endpoint_id.to_string(),
                })
            } else {
                Ok(())
            }
        }
        CaptureModeStatus::Error { .. } => {
            if let Some(cap) = captured_endpoint_id {
                if cap.eq_ignore_ascii_case(endpoint_id) {
                    return Err(FeedbackGuardError::SelfRoutingLoopbackForbidden {
                        endpoint_id: endpoint_id.to_string(),
                    });
                }
            }
            Ok(())
        }
    }
}
