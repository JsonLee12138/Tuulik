import { useEffect } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { createFileRoute } from "@tanstack/react-router";
import { ApprovalReviewView } from "@/components/workbench/approval-confirm-dialog";
import { subscribeApprovalReviewRequested } from "@/hooks/use-daemon-events";
import { pendingApprovalsQueryOptions, tuulikQueryKeys } from "@/services/queries/workbench";
import { useTuulikTransport } from "@/services/transport/context";

export const Route = createFileRoute("/approval-review")({
  component: ApprovalReviewPage,
});

function ApprovalReviewPage() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();

  const approvalsQuery = useQuery({
    ...pendingApprovalsQueryOptions(transport),
  });

  useEffect(() => {
    void transport.consumePendingApprovalReview?.().catch(() => {});

    return subscribeApprovalReviewRequested(() => {
      void queryClient.invalidateQueries({
        queryKey: tuulikQueryKeys.pendingApprovals(),
      });
    });
  }, [queryClient, transport]);

  const handleClose = () => {
    if (transport.closeApprovalWindow) {
      void transport.closeApprovalWindow();
    } else {
      globalThis.window?.close();
    }
  };

  return (
    <ApprovalReviewView
      mode="window"
      onClose={handleClose}
      proposals={approvalsQuery.data}
      isLoading={approvalsQuery.isLoading}
      error={approvalsQuery.error instanceof Error ? approvalsQuery.error : null}
      onRefetch={() => {
        void approvalsQuery.refetch();
      }}
    />
  );
}
