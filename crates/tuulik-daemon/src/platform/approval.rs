//! Desktop [`ApprovalPrompter`] adapter enforcing Fail-Closed headless safety.

use tuulik_core::{
    ApprovalDecisionDto, ApprovalPrompter, ApprovalProposalSummaryDto,
    CoreError,
};

use crate::platform::DesktopEnv;

/// Desktop approval window bridge (invokes Tauri Review Center in Phase 4A).
#[derive(Clone, Debug)]
pub struct DesktopApprovalPrompter {
    env: DesktopEnv,
}

impl DesktopApprovalPrompter {
    pub const fn new(env: DesktopEnv) -> Self {
        Self { env }
    }
}

impl ApprovalPrompter for DesktopApprovalPrompter {
    fn prompt_batch_review(
        &self,
        proposals: &[ApprovalProposalSummaryDto],
    ) -> Result<Vec<ApprovalDecisionDto>, CoreError> {
        if !self.env.has_gui_session() {
            return Err(CoreError::PermissionDenied(
                "cannot open approval review window without desktop GUI session"
                    .to_owned(),
            ));
        }
        Err(CoreError::Adapter(format!(
            "desktop batch review UI pending for {} proposals",
            proposals.len()
        )))
    }

    fn has_gui_session(&self) -> bool {
        self.env.has_gui_session()
    }
}
