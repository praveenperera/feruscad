use feruscad_exchange::ParametricTarget;

/// Whether a writer keeps what the others report as a loss for this reason
pub fn keeps(writer: ParametricTarget, reason: &str) -> bool {
    match writer {
        #[cfg(feature = "fusion")]
        ParametricTarget::Fusion => ["counterbore", "countersink"].contains(&reason),
        _ => false,
    }
}
