//! `tuulik-ai`: unified multi-AI engine combining System 1 [`DecisionSlot`],
//! System 2 [`GenerativeSlot`], [`AiRouter`], and the reserved v2
//! [`AgentBackend`] extension trait (ADR-003).
//!
//! Default builds are 100% platform-agnostic (zero subprocess dependencies) so
//! desktop and future Flutter mobile targets share the exact same crate.
//! Desktop local AI CLI execution is isolated behind `feature = "ai-cli"`.

#[cfg(feature = "ai-cli")]
pub mod cli_adapter;
pub mod decision;
pub mod error;
pub mod generative;
pub mod router;

#[cfg(feature = "ai-cli")]
pub use cli_adapter::{AiCliConfig, AiCliSlot, AiCliTool};
pub use decision::{
    DecisionBackendKind, DecisionInput, DecisionOutput, DecisionSlot,
    JevApiConfig, JevApiSlot, LayaSidecarConfig, LayaSidecarSlot,
    LightweightLlmDecisionSlot, SlotHealth,
};
pub use error::AiError;
pub use generative::{
    AgentBackend, AgentBackendKind, AgentTurnRequest, AgentTurnResponse,
    DirectApiConfig, DirectApiProtocol, DirectApiSlot, DiscoveredModel,
    GenerativeSlot, ModelLatencyResult, StructuredPromptRequest,
    StructuredPromptResponse,
};
pub use router::{
    AiRouter, DEFAULT_CONFIDENCE_THRESHOLD, RoutePath, RoutedTriageResult,
};

#[cfg(test)]
mod tests;
