import { useCallback, useMemo, useState, type CSSProperties } from "react";
import { useQueryClient } from "@tanstack/react-query";
import {
  ResizableHandle,
  ResizablePanel,
  ResizablePanelGroup,
} from "@/components/ui/resizable";
import { SidebarInset, SidebarProvider } from "@/components/ui/sidebar";
import { useIsMobile } from "@/hooks/use-mobile";
import {
  tuulikQueryKeys,
  useAccounts,
  useAiRoutingStatus,
  useCategories,
  useDaemonStatus,
  usePendingApprovals,
} from "@/services/queries/workbench";
import { useTuulikTransport } from "@/services/transport/context";
import { AiRoutingSheet } from "./ai-routing-sheet";
import { ApprovalsSheet } from "./approvals-sheet";
import { CommandPalette } from "./command-palette";
import { MessageListPane } from "./message-list-pane";
import { PHASE_1B_PREVIEW_MESSAGES } from "./preview-messages";
import { ReadingPane } from "./reading-pane";
import { SettingsSheet } from "./settings-sheet";
import { SidebarNav } from "./sidebar-nav";
import { StatusBar } from "./status-bar";

export function TuulikWorkbench() {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();
  const isMobile = useIsMobile();
  const isTauriPendingPhase2 = transport.mode === "tauri";

  const daemonQuery = useDaemonStatus();
  const accountsQuery = useAccounts();
  const categoriesQuery = useCategories();
  const approvalsQuery = usePendingApprovals();
  const aiRoutingQuery = useAiRoutingStatus();

  const [selectedAccountId, setSelectedAccountId] = useState<string | null>(null);
  const [selectedCategoryId, setSelectedCategoryId] = useState<string | null>(null);
  const [searchQuery, setSearchQuery] = useState("");
  const [batchMode, setBatchMode] = useState(false);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(() => new Set());
  const [selectedMessageId, setSelectedMessageId] = useState<string | null>(() =>
    isTauriPendingPhase2 ? null : (PHASE_1B_PREVIEW_MESSAGES[0]?.id ?? null),
  );
  const [mobilePane, setMobilePane] = useState<"list" | "reader">("list");

  const [commandOpen, setCommandOpen] = useState(false);
  const [approvalsOpen, setApprovalsOpen] = useState(false);
  const [aiRoutingOpen, setAiRoutingOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);

  const accounts = useMemo(() => accountsQuery.data ?? [], [accountsQuery.data]);
  const categories = useMemo(() => categoriesQuery.data ?? [], [categoriesQuery.data]);

  const categoriesById = useMemo(
    () => new Map(categories.map((item) => [item.id, item])),
    [categories],
  );

  const activeAccount = useMemo(
    () => accounts.find((item) => item.id === selectedAccountId) ?? null,
    [accounts, selectedAccountId],
  );

  const activeCategory = useMemo(
    () => categories.find((item) => item.id === selectedCategoryId) ?? null,
    [categories, selectedCategoryId],
  );

  const sourceMessages = useMemo(
    () => (isTauriPendingPhase2 ? [] : PHASE_1B_PREVIEW_MESSAGES),
    [isTauriPendingPhase2],
  );

  const visibleMessages = useMemo(() => {
    const normalizedQuery = searchQuery.trim().toLowerCase();
    return sourceMessages.filter((msg) => {
      if (selectedAccountId && msg.accountId !== selectedAccountId) {
        return false;
      }
      if (selectedCategoryId && msg.categoryId !== selectedCategoryId) {
        return false;
      }
      if (normalizedQuery) {
        const haystack =
          `${msg.fromName} ${msg.fromEmail} ${msg.subject} ${msg.snippet}`.toLowerCase();
        if (!haystack.includes(normalizedQuery)) {
          return false;
        }
      }
      return true;
    });
  }, [searchQuery, selectedAccountId, selectedCategoryId, sourceMessages]);

  // Enforce "what you see is what you act on": hidden messages are never retained in batch selection.
  const visibleSelectedIds = useMemo(() => {
    if (selectedIds.size === 0) {
      return selectedIds;
    }
    const visibleIdSet = new Set(visibleMessages.map((msg) => msg.id));
    const pruned = new Set<string>();
    for (const id of selectedIds) {
      if (visibleIdSet.has(id)) {
        pruned.add(id);
      }
    }
    return pruned;
  }, [selectedIds, visibleMessages]);

  const activeMessage = useMemo(() => {
    if (visibleMessages.length === 0) {
      return null;
    }
    return (
      visibleMessages.find((msg) => msg.id === selectedMessageId) ??
      visibleMessages[0] ??
      null
    );
  }, [selectedMessageId, visibleMessages]);

  const clearSelection = useCallback(() => {
    setSelectedIds((prev) => (prev.size === 0 ? prev : new Set()));
  }, []);

  const handleSelectUnifiedInbox = useCallback(() => {
    setSelectedAccountId(null);
    setSelectedCategoryId(null);
    clearSelection();
    setMobilePane("list");
  }, [clearSelection]);

  const handleSelectAccount = useCallback(
    (accountId: string) => {
      setSelectedAccountId(accountId);
      setSelectedCategoryId(null);
      clearSelection();
      setMobilePane("list");
    },
    [clearSelection],
  );

  const handleSelectCategory = useCallback(
    (categoryId: string) => {
      setSelectedCategoryId(categoryId);
      clearSelection();
      setMobilePane("list");
    },
    [clearSelection],
  );

  const handleSearchChange = useCallback(
    (nextQuery: string) => {
      setSearchQuery(nextQuery);
      const normalized = nextQuery.trim().toLowerCase();
      setSelectedIds((prev) => {
        if (prev.size === 0) {
          return prev;
        }
        const matchingIds = new Set(
          sourceMessages
            .filter((msg) => {
              if (selectedAccountId && msg.accountId !== selectedAccountId) {
                return false;
              }
              if (selectedCategoryId && msg.categoryId !== selectedCategoryId) {
                return false;
              }
              if (normalized) {
                const haystack =
                  `${msg.fromName} ${msg.fromEmail} ${msg.subject} ${msg.snippet}`.toLowerCase();
                return haystack.includes(normalized);
              }
              return true;
            })
            .map((msg) => msg.id),
        );
        const pruned = new Set<string>();
        for (const id of prev) {
          if (matchingIds.has(id)) {
            pruned.add(id);
          }
        }
        return pruned.size === prev.size ? prev : pruned;
      });
    },
    [selectedAccountId, selectedCategoryId, sourceMessages],
  );

  const handleClearFilters = useCallback(() => {
    setSelectedAccountId(null);
    setSelectedCategoryId(null);
    setSearchQuery("");
    clearSelection();
  }, [clearSelection]);

  const handleToggleBatchMode = useCallback(() => {
    setBatchMode((prev) => {
      if (prev) {
        setSelectedIds(new Set());
      }
      return !prev;
    });
  }, []);

  const handleToggleMessageSelection = useCallback(
    (messageId: string, checked: boolean) => {
      setSelectedIds((prev) => {
        const next = new Set(prev);
        if (checked) {
          next.add(messageId);
        } else {
          next.delete(messageId);
        }
        return next;
      });
    },
    [],
  );

  const handleToggleSelectAllVisible = useCallback(
    (checked: boolean) => {
      if (checked) {
        setSelectedIds(new Set(visibleMessages.map((msg) => msg.id)));
      } else {
        setSelectedIds(new Set());
      }
    },
    [visibleMessages],
  );

  const handleSelectMessage = useCallback(
    (messageId: string) => {
      setSelectedMessageId(messageId);
      if (isMobile) {
        setMobilePane("reader");
      }
    },
    [isMobile],
  );

  const handleRetryAll = useCallback(() => {
    void queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.all });
  }, [queryClient]);

  const listLoading = accountsQuery.isLoading || categoriesQuery.isLoading;
  const listError =
    (accountsQuery.error as Error | null) ??
    (categoriesQuery.error as Error | null) ??
    null;

  const messageListPane = (
    <MessageListPane
      messages={visibleMessages}
      selectedMessageId={activeMessage?.id ?? null}
      activeAccount={activeAccount}
      activeCategory={activeCategory}
      categoriesById={categoriesById}
      searchQuery={searchQuery}
      batchMode={batchMode}
      selectedIds={visibleSelectedIds}
      isLoading={listLoading}
      error={listError}
      isTauriPendingPhase2={isTauriPendingPhase2}
      onSearchChange={handleSearchChange}
      onSelectMessage={handleSelectMessage}
      onToggleBatchMode={handleToggleBatchMode}
      onToggleMessageSelection={handleToggleMessageSelection}
      onToggleSelectAllVisible={handleToggleSelectAllVisible}
      onClearFilters={handleClearFilters}
      onRetry={handleRetryAll}
      onOpenApprovals={() => setApprovalsOpen(true)}
    />
  );

  return (
    <div className="flex h-svh w-full flex-col overflow-hidden bg-background text-foreground">
      <SidebarProvider
        className="min-h-0 flex-1 overflow-hidden"
        style={{ "--sidebar-width": "16.5rem" } as CSSProperties}
      >
        <SidebarNav
          accounts={accountsQuery.data}
          accountsLoading={accountsQuery.isLoading}
          accountsError={accountsQuery.error as Error | null}
          categories={categoriesQuery.data}
          categoriesLoading={categoriesQuery.isLoading}
          categoriesError={categoriesQuery.error as Error | null}
          daemonStatus={daemonQuery.data}
          aiRoutingStatus={aiRoutingQuery.data}
          selectedAccountId={selectedAccountId}
          selectedCategoryId={selectedCategoryId}
          onSelectUnifiedInbox={handleSelectUnifiedInbox}
          onSelectAccount={handleSelectAccount}
          onSelectCategory={handleSelectCategory}
          onOpenCommandPalette={() => setCommandOpen(true)}
          onOpenApprovals={() => setApprovalsOpen(true)}
          onOpenAiRouting={() => setAiRoutingOpen(true)}
          onOpenSettings={() => setSettingsOpen(true)}
          onRetryLoad={handleRetryAll}
        />

        <SidebarInset className="min-h-0 min-w-0 flex-1 overflow-hidden">
          {isMobile ? (
            <div className="h-full min-h-0 w-full overflow-hidden">
              {mobilePane === "reader" && activeMessage ? (
                <ReadingPane
                  message={activeMessage}
                  showBackButton
                  onBackToList={() => setMobilePane("list")}
                />
              ) : (
                messageListPane
              )}
            </div>
          ) : (
            <ResizablePanelGroup
              orientation="horizontal"
              className="h-full min-h-0 w-full"
            >
              <ResizablePanel defaultSize="38%" minSize="26%" maxSize="55%">
                {messageListPane}
              </ResizablePanel>

              <ResizableHandle withHandle />

              <ResizablePanel defaultSize="62%" minSize="38%">
                <ReadingPane message={activeMessage} />
              </ResizablePanel>
            </ResizablePanelGroup>
          )}
        </SidebarInset>
      </SidebarProvider>

      <StatusBar
        transportMode={transport.mode}
        daemonStatus={daemonQuery.data}
        daemonLoading={daemonQuery.isLoading}
        daemonError={daemonQuery.error as Error | null}
        aiRoutingStatus={aiRoutingQuery.data}
        aiLoading={aiRoutingQuery.isLoading}
        aiError={aiRoutingQuery.error as Error | null}
        onOpenApprovals={() => setApprovalsOpen(true)}
        onOpenAiRouting={() => setAiRoutingOpen(true)}
      />

      <ApprovalsSheet
        open={approvalsOpen}
        onOpenChange={setApprovalsOpen}
        proposals={approvalsQuery.data}
        isLoading={approvalsQuery.isLoading}
        error={approvalsQuery.error as Error | null}
        onRetry={() => {
          void approvalsQuery.refetch();
        }}
      />

      <AiRoutingSheet
        open={aiRoutingOpen}
        onOpenChange={setAiRoutingOpen}
        aiRoutingStatus={aiRoutingQuery.data}
        daemonStatus={daemonQuery.data}
        isLoading={aiRoutingQuery.isLoading}
        error={aiRoutingQuery.error as Error | null}
        onRetry={() => {
          void aiRoutingQuery.refetch();
        }}
      />

      <SettingsSheet
        open={settingsOpen}
        onOpenChange={setSettingsOpen}
      />

      <CommandPalette
        open={commandOpen}
        onOpenChange={setCommandOpen}
        accounts={accounts}
        categories={categories}
        pendingApprovalCount={daemonQuery.data?.pendingApprovalCount ?? 0}
        batchMode={batchMode}
        onSelectUnifiedInbox={handleSelectUnifiedInbox}
        onSelectAccount={handleSelectAccount}
        onSelectCategory={handleSelectCategory}
        onOpenApprovals={() => setApprovalsOpen(true)}
        onOpenAiRouting={() => setAiRoutingOpen(true)}
        onOpenSettings={() => setSettingsOpen(true)}
        onToggleBatchMode={handleToggleBatchMode}
      />
    </div>
  );
}
