//! The instruction tags of a flow that a Vector text verifier checks. The verifier program and the
//! offchain readers of its instructions share these values.

/// The first byte of a verifier's flow step data.
pub const BEGIN_FLOW_STEP: u8 = 0x88;

/// The first byte of the invocation of a flow's first step.
pub const FLOW_INVOCATION: u8 = 0xff;
