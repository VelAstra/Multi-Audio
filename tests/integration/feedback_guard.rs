use multi_audio::core::guard::{endpoint_id_hash, validate_sink_activation, FeedbackGuardError};
use multi_audio::core::types::CaptureModeStatus;

#[test]
fn feedback_guard_blocks_captured_endpoint_in_legacy_fallback_only() {
    let captured_id = "{0.0.0.00000000}.{AAAA-BBBB-CCCC}";
    let other_id = "{0.0.0.00000000}.{1111-2222-3333}";

    let fallback_mode = CaptureModeStatus::EndpointLoopbackFallback {
        captured_endpoint_hash: endpoint_id_hash(captured_id),
    };

    // Exact match and case-insensitive match both rejected
    assert_eq!(
        validate_sink_activation(fallback_mode, captured_id, Some(captured_id)),
        Err(FeedbackGuardError::SelfRoutingLoopbackForbidden {
            endpoint_id: captured_id.to_string()
        })
    );
    let upper = captured_id.to_uppercase();
    assert_eq!(
        validate_sink_activation(fallback_mode, &upper, None),
        Err(FeedbackGuardError::SelfRoutingLoopbackForbidden { endpoint_id: upper })
    );

    // Different endpoint permitted
    assert_eq!(
        validate_sink_activation(fallback_mode, other_id, Some(captured_id)),
        Ok(())
    );

    // Process loopback (Win10 20348+) permits ALL endpoints including default speakers
    let process_mode = CaptureModeStatus::ProcessLoopbackActive { excluded_pid: 4242 };
    assert_eq!(
        validate_sink_activation(process_mode, captured_id, Some(captured_id)),
        Ok(())
    );
    assert_eq!(
        validate_sink_activation(process_mode, other_id, Some(captured_id)),
        Ok(())
    );
}
