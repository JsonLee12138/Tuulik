import { useCallback, useState } from "react";
import { LockKeyholeIcon } from "lucide-react";
import { Separator } from "@/components/ui/separator";
import { useCredentials } from "@/services/queries/credentials";
import type { CredentialSummary } from "@/services/transport";
import { CredentialForm } from "./credential-form";
import { CredentialList } from "./credential-list";
import { DeleteCredentialDialog } from "./delete-credential-dialog";

interface EditSessionState {
  credential: CredentialSummary | null;
  seq: number;
}

export interface CredentialsPanelProps {
  /**
   * Semantic heading level for panel sections (`2` on standalone `/settings/credentials`
   * beneath `<h1>`, `3` inside `SettingsSheet` beneath `<h2>`).
   */
  headingLevel?: 2 | 3;
}

export function CredentialsPanel({ headingLevel = 2 }: CredentialsPanelProps) {
  const credentialsQuery = useCredentials();
  const [editSession, setEditSession] = useState<EditSessionState>({
    credential: null,
    seq: 0,
  });
  const [deleteTarget, setDeleteTarget] = useState<CredentialSummary | null>(null);

  const { refetch } = credentialsQuery;
  const handleRefresh = useCallback(() => {
    void refetch();
  }, [refetch]);

  const handleStartEdit = useCallback((credential: CredentialSummary) => {
    setEditSession((prev) => ({ credential, seq: prev.seq + 1 }));
  }, []);

  const handleCancelEdit = useCallback(() => {
    setEditSession((prev) => ({ credential: null, seq: prev.seq + 1 }));
  }, []);

  const handleFormSaved = useCallback(() => {
    setEditSession((prev) =>
      prev.credential !== null ? { credential: null, seq: prev.seq + 1 } : prev,
    );
  }, []);

  const handleDeleted = useCallback((deletedId: string) => {
    setEditSession((prev) =>
      prev.credential?.id === deletedId
        ? { credential: null, seq: prev.seq + 1 }
        : prev,
    );
  }, []);

  const handleCloseDelete = useCallback(() => {
    setDeleteTarget(null);
  }, []);

  return (
    <div className="space-y-5">
      {/* Zero-trust frontend security posture notice */}
      <div className="flex items-start gap-2.5 rounded-lg border border-border bg-muted/40 px-3.5 py-2.5 text-xs text-muted-foreground">
        <LockKeyholeIcon
          className="mt-0.5 size-4 shrink-0 text-foreground/80"
          aria-hidden="true"
        />
        <p className="min-w-0 leading-relaxed">
          所有密钥均通过单根密钥库（AES-256-GCM）在 Rust 守护进程侧本地加密落盘。前端仅提交写请求并展示脱敏元数据，不在浏览器存储、缓存或日志中保留任何明文。
        </p>
      </div>

      <CredentialList
        credentials={credentialsQuery.data ?? []}
        isLoading={credentialsQuery.isLoading}
        isFetching={credentialsQuery.isFetching}
        error={credentialsQuery.error}
        editingCredentialId={editSession.credential?.id ?? null}
        headingLevel={headingLevel}
        onRefresh={handleRefresh}
        onEdit={handleStartEdit}
        onDelete={setDeleteTarget}
      />

      <Separator />

      <CredentialForm
        key={editSession.seq}
        initialCredential={editSession.credential}
        autoFocusSecret={editSession.credential !== null}
        headingLevel={headingLevel}
        onCancelEdit={handleCancelEdit}
        onSaved={handleFormSaved}
      />

      <DeleteCredentialDialog
        target={deleteTarget}
        onClose={handleCloseDelete}
        onDeleted={handleDeleted}
      />
    </div>
  );
}
