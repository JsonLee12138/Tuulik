import { QueryClient } from "@tanstack/react-query";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { AppProviders } from "@/components/providers";
import { SidebarProvider } from "@/components/ui/sidebar";
import {
  BrowserMockTransport,
  DEFAULT_MOCK_CATEGORIES,
  createDefaultMockMessages,
  type TriageMarkResult,
} from "@/services/transport";
import { MarkTriagePopover } from "./mark-triage-popover";
import { MessageListPane } from "./message-list-pane";
import { ReadingPane } from "./reading-pane";

function createTestQueryClient() {
  return new QueryClient({
    defaultOptions: {
      queries: {
        retry: false,
        gcTime: 0,
      },
    },
  });
}

const CATEGORIES_BY_ID = new Map(
  DEFAULT_MOCK_CATEGORIES.map((category) => [category.id, category]),
);

describe("MarkTriagePopover & Entry Points (Phase 3A)", () => {
  it("supports independent category + urgency selection, 4 scopes, semantic userNote, and resets state across message switches", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const markSpy = vi.spyOn(transport, "markMessageTriage");
    const messages = createDefaultMockMessages();
    const cloudflareMsg = messages.find((m) => m.id === "msg-finance-cloudflare-04")!;
    const workMsg = messages.find((m) => m.id === "msg-work-contract-03")!;
    const queryClient = createTestQueryClient();

    const { rerender } = render(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <MarkTriagePopover
          message={cloudflareMsg}
          categories={DEFAULT_MOCK_CATEGORIES}
          trigger={<button type="button">调整分类 / 提醒方式</button>}
        />
      </AppProviders>,
    );

    await user.click(screen.getByRole("button", { name: "调整分类 / 提醒方式" }));

    // Verify all 4 urgency choices and 4 scope choices exist
    const urgencyGroup = await screen.findByRole("radiogroup", {
      name: "选择通知实时性",
    });
    expect(within(urgencyGroup).getByRole("radio", { name: /Instant/ })).toBeInTheDocument();
    expect(within(urgencyGroup).getByRole("radio", { name: /Digest/ })).toBeInTheDocument();
    expect(within(urgencyGroup).getByRole("radio", { name: /Silent/ })).toBeInTheDocument();
    expect(
      within(urgencyGroup).getByRole("radio", { name: /跟随分类默认/ }),
    ).toBeInTheDocument();

    const scopeGroup = screen.getByRole("radiogroup", { name: "选择生效范围" });
    expect(within(scopeGroup).getByRole("radio", { name: /仅本封/ })).toBeInTheDocument();
    expect(
      within(scopeGroup).getByRole("radio", { name: /按发件人固定 L0 规则/ }),
    ).toBeInTheDocument();
    expect(
      within(scopeGroup).getByRole("radio", { name: /按域名固定 L0 规则/ }),
    ).toBeInTheDocument();
    expect(
      within(scopeGroup).getByRole("radio", { name: /教给 AI 记住此类语义/ }),
    ).toBeInTheDocument();

    // Select different category ("核心工作往来") + null urgency ("跟随分类默认") + semanticMemory + userNote
    const categoryGroup = screen.getByRole("radiogroup", { name: "选择目标分类" });
    await user.click(within(categoryGroup).getByRole("radio", { name: /核心工作往来/ }));
    await user.click(within(urgencyGroup).getByRole("radio", { name: /跟随分类默认/ }));
    expect(screen.queryByLabelText("语义纠错备注（可选）")).not.toBeInTheDocument();

    await user.click(
      within(scopeGroup).getByRole("radio", { name: /教给 AI 记住此类语义/ }),
    );
    const noteBox = screen.getByLabelText("语义纠错备注（可选）");
    await user.type(noteBox, "重要基础设施账单归入核心工作");

    await user.click(screen.getByRole("button", { name: "确认调整" }));

    await waitFor(() => {
      expect(markSpy).toHaveBeenCalledWith({
        messageId: "msg-finance-cloudflare-04",
        categoryId: "work",
        urgency: null,
        scope: "semanticMemory",
        userNote: "重要基础设施账单归入核心工作",
      });
    });

    // Switch to another message -> reopening must reset category & scope cleanly
    rerender(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <MarkTriagePopover
          message={workMsg}
          categories={DEFAULT_MOCK_CATEGORIES}
          trigger={<button type="button">调整分类 / 提醒方式</button>}
        />
      </AppProviders>,
    );

    await user.click(screen.getByRole("button", { name: "调整分类 / 提醒方式" }));
    const nextScopeGroup = await screen.findByRole("radiogroup", {
      name: "选择生效范围",
    });
    expect(
      within(nextScopeGroup).getByRole("radio", { name: /仅本封/ }),
    ).toHaveAttribute("aria-checked", "true");
    expect(screen.queryByLabelText("语义纠错备注（可选）")).not.toBeInTheDocument();
  });

  it("shows multiPurposeSenderWarning on platform sender, guides switch to semanticMemory, and supports Undo Toast", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const markSpy = vi.spyOn(transport, "markMessageTriage");
    const deleteRuleSpy = vi.spyOn(transport, "deleteRule");
    const queryClient = createTestQueryClient();

    render(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <ReadingPane
          messageId="msg-collab-github-02"
          categoriesById={CATEGORIES_BY_ID}
          onToggleRead={vi.fn()}
        />
      </AppProviders>,
    );

    // Trigger popover from ReadingPane top bar
    const triggerBtn = await screen.findByRole("button", {
      name: "调整分类 / 提醒方式",
    });
    await user.click(triggerBtn);

    const categoryGroup = await screen.findByRole("radiogroup", {
      name: "选择目标分类",
    });
    const urgencyGroup = screen.getByRole("radiogroup", {
      name: "选择通知实时性",
    });
    const scopeGroup = screen.getByRole("radiogroup", {
      name: "选择生效范围",
    });

    // Move notifications@github.com to "核心工作往来" + Instant + senderRule -> triggers multi-purpose warning
    await user.click(within(categoryGroup).getByRole("radio", { name: /核心工作往来/ }));
    await user.click(within(urgencyGroup).getByRole("radio", { name: /Instant/ }));
    await user.click(
      within(scopeGroup).getByRole("radio", { name: /按发件人固定 L0 规则/ }),
    );
    await user.click(screen.getByRole("button", { name: "确认调整" }));

    // Prominent multi-purpose sender warning appears inside popover
    const warningAlert = await screen.findByRole("alert");
    expect(within(warningAlert).getByText("多用途发件人保护提醒")).toBeInTheDocument();
    expect(
      within(warningAlert).getByText(/notifications@github\.com/),
    ).toBeInTheDocument();

    // Clicking "改用「教给 AI 记住此类语义」" deletes the risky rule and switches scope to semanticMemory
    await user.click(
      screen.getByRole("button", { name: "改用「教给 AI 记住此类语义」" }),
    );
    await waitFor(() => {
      expect(deleteRuleSpy).toHaveBeenCalledWith({ ruleId: "rule-user-1" });
    });
    expect(
      within(screen.getByRole("radiogroup", { name: "选择生效范围" })).getByRole(
        "radio",
        { name: /教给 AI 记住此类语义/ },
      ),
    ).toHaveAttribute("aria-checked", "true");

    // Close popover, then test Undo flow on a single-purpose sender
    await user.click(screen.getByRole("button", { name: "关闭分类标记浮层" }));

    // Reopen and submit a non-warning domainRule on a non-multi-purpose sender via direct test
    await user.click(triggerBtn);
    const nextCatGroup = await screen.findByRole("radiogroup", {
      name: "选择目标分类",
    });
    await user.click(within(nextCatGroup).getByRole("radio", { name: /账单与云资源/ }));
    await user.click(
      within(screen.getByRole("radiogroup", { name: "选择生效范围" })).getByRole(
        "radio",
        { name: /按发件人固定 L0 规则/ },
      ),
    );
    await user.click(screen.getByRole("button", { name: "确认调整" }));

    // Click Undo in the Toast -> deletes created rule AND restores previous category & urgency
    const undoButtons = await screen.findAllByRole("button", { name: "撤销" });
    await user.click(undoButtons[undoButtons.length - 1]!);

    await waitFor(() => {
      expect(deleteRuleSpy).toHaveBeenCalledWith({ ruleId: "rule-user-2" });
      expect(markSpy).toHaveBeenLastCalledWith({
        messageId: "msg-collab-github-02",
        categoryId: "work",
        urgency: "instant",
        scope: "singleMessage",
        userNote: null,
      });
    });
    expect(await screen.findByText("已撤销分类与提醒调整")).toBeInTheDocument();
  });

  it("opens MarkTriagePopover from MessageListPane row quick action without triggering row selection", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const onSelectMessage = vi.fn();
    const listResult = await transport.listMessages({ limit: 3, offset: 0 });

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
      >
        <SidebarProvider>
          <MessageListPane
            messages={listResult.items}
            totalCount={listResult.total}
            hasMore={false}
            isFetchingNextPage={false}
            selectedMessageId={listResult.items[0]?.id ?? null}
            activeAccount={null}
            activeCategory={null}
            unreadOnly={false}
            categoriesById={CATEGORIES_BY_ID}
            searchQuery=""
            batchMode={false}
            selectedIds={new Set()}
            isLoading={false}
            isSyncing={false}
            error={null}
            onSearchChange={vi.fn()}
            onToggleUnreadOnly={vi.fn()}
            onSelectMessage={onSelectMessage}
            onToggleMessageRead={vi.fn()}
            onLoadMore={vi.fn()}
            onSync={vi.fn()}
            onToggleBatchMode={vi.fn()}
            onToggleMessageSelection={vi.fn()}
            onToggleSelectAllVisible={vi.fn()}
            onClearFilters={vi.fn()}
            onRetry={vi.fn()}
            onOpenApprovals={vi.fn()}
            onOpenAddAccount={vi.fn()}
          />
        </SidebarProvider>
      </AppProviders>,
    );

    const secondMsg = listResult.items[1]!;
    const rowTriageBtn = screen.getByRole("button", {
      name: `调整分类 / 提醒方式：${secondMsg.subject}`,
    });

    await user.click(rowTriageBtn);

    // Popover opens without triggering onSelectMessage
    expect(await screen.findByText("调整分类与提醒方式")).toBeInTheDocument();
    expect(onSelectMessage).not.toHaveBeenCalled();
  });

  it("Required #3a & #3b: Undo deletes createdMemoryId and rolls back to pre-session baseline after multi-purpose warning switch", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const markSpy = vi.spyOn(transport, "markMessageTriage");
    const deleteRuleSpy = vi.spyOn(transport, "deleteRule");
    const queryClient = createTestQueryClient();

    render(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <ReadingPane
          messageId="msg-collab-github-02"
          categoriesById={CATEGORIES_BY_ID}
          onToggleRead={vi.fn()}
        />
      </AppProviders>,
    );

    // Original baseline of msg-collab-github-02 is categoryId="collab", urgency="digest"
    const triggerBtn = await screen.findByRole("button", {
      name: "调整分类 / 提醒方式",
    });
    await user.click(triggerBtn);

    // Step 1: Submit senderRule (work + instant) -> triggers warning and mutates cache
    await user.click(
      within(
        await screen.findByRole("radiogroup", { name: "选择目标分类" }),
      ).getByRole("radio", { name: /核心工作往来/ }),
    );
    await user.click(
      within(screen.getByRole("radiogroup", { name: "选择通知实时性" })).getByRole(
        "radio",
        { name: /Instant/ },
      ),
    );
    await user.click(
      within(screen.getByRole("radiogroup", { name: "选择生效范围" })).getByRole(
        "radio",
        { name: /按发件人固定 L0 规则/ },
      ),
    );
    await user.click(screen.getByRole("button", { name: "确认调整" }));

    expect(await screen.findByText("多用途发件人保护提醒")).toBeInTheDocument();

    // Step 2: Switch to semanticMemory within the same popover session & submit again
    await user.click(
      screen.getByRole("button", { name: "改用「教给 AI 记住此类语义」" }),
    );
    await waitFor(() => {
      expect(deleteRuleSpy).toHaveBeenCalledWith({ ruleId: "rule-user-1" });
    });

    await user.type(
      screen.getByLabelText("语义纠错备注（可选）"),
      "PR 审核通知保持核心工作",
    );
    await user.click(screen.getByRole("button", { name: "确认调整" }));

    // Step 3: Click Undo in the Toast -> must delete createdMemoryId AND restore ORIGINAL pre-session baseline (collab + digest)
    const undoBtn = await screen.findByRole("button", { name: "撤销" });
    await user.click(undoBtn);

    await waitFor(() => {
      expect(deleteRuleSpy).toHaveBeenCalledWith({ ruleId: "mem-user-1" });
      expect(markSpy).toHaveBeenLastCalledWith({
        messageId: "msg-collab-github-02",
        categoryId: "collab",
        urgency: "digest",
        scope: "singleMessage",
        userNote: null,
      });
    });
    expect(
      await screen.findByText("已删除刚创建的 AI 语义纠错记忆并恢复原邮件状态。"),
    ).toBeInTheDocument();
  });

  it("Required #3c: ignores stale async triage response after switching to another message", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const messages = createDefaultMockMessages();
    const msgA = messages.find((m) => m.id === "msg-collab-github-02")!;
    const msgB = messages.find((m) => m.id === "msg-work-contract-03")!;
    const queryClient = createTestQueryClient();

    let resolvePending!: (result: TriageMarkResult) => void;
    vi.spyOn(transport, "markMessageTriage").mockImplementationOnce(
      () =>
        new Promise<TriageMarkResult>((resolve) => {
          resolvePending = resolve;
        }),
    );

    const { rerender } = render(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <MarkTriagePopover
          message={msgA}
          categories={DEFAULT_MOCK_CATEGORIES}
          trigger={<button type="button">调整分类 / 提醒方式</button>}
        />
      </AppProviders>,
    );

    await user.click(screen.getByRole("button", { name: "调整分类 / 提醒方式" }));
    await user.click(
      within(
        await screen.findByRole("radiogroup", { name: "选择生效范围" }),
      ).getByRole("radio", { name: /按发件人固定 L0 规则/ }),
    );
    await user.click(screen.getByRole("button", { name: "确认调整" }));

    // Switch to message B before message A's request resolves, and open B's popover
    rerender(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <MarkTriagePopover
          message={msgB}
          categories={DEFAULT_MOCK_CATEGORIES}
          trigger={<button type="button">调整分类 / 提醒方式</button>}
        />
      </AppProviders>,
    );
    await user.click(screen.getByRole("button", { name: "调整分类 / 提醒方式" }));
    expect(await screen.findByText(/zhiyuan\.lin@tuulik\.dev/)).toBeInTheDocument();

    // Now resolve message A with a multiPurposeSenderWarning -> must NOT pollute message B's popover
    await act(async () => {
      resolvePending({
        messageId: msgA.id,
        categoryId: "work",
        urgency: "instant",
        scope: "senderRule",
        createdRuleId: "rule-stale-1",
        createdMemoryId: null,
        multiPurposeSenderWarning: "STALE_WARNING_FROM_MSG_A",
      });
      await Promise.resolve();
    });

    expect(screen.queryByText("STALE_WARNING_FROM_MSG_A")).not.toBeInTheDocument();
  });

  it("Required #4: supports WAI-ARIA APG arrow-key navigation and roving tabIndex across all 3 radiogroups", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const cloudflareMsg = createDefaultMockMessages().find(
      (m) => m.id === "msg-finance-cloudflare-04",
    )!;

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
      >
        <MarkTriagePopover
          message={cloudflareMsg}
          categories={DEFAULT_MOCK_CATEGORIES}
          trigger={<button type="button">调整分类 / 提醒方式</button>}
        />
      </AppProviders>,
    );

    await user.click(screen.getByRole("button", { name: "调整分类 / 提醒方式" }));

    // 1. Category radiogroup: roving tabIndex (only finance is 0), ArrowRight advances & moves focus
    const categoryGroup = await screen.findByRole("radiogroup", {
      name: "选择目标分类",
    });
    const categoryRadios = within(categoryGroup).getAllByRole("radio");
    expect(
      categoryRadios.filter((el) => el.getAttribute("tabindex") === "0"),
    ).toHaveLength(1);
    const financeIdx = DEFAULT_MOCK_CATEGORIES.findIndex((c) => c.id === "finance");
    expect(categoryRadios[financeIdx]).toHaveAttribute("tabindex", "0");

    act(() => {
      categoryRadios[financeIdx]!.focus();
    });
    fireEvent.keyDown(categoryRadios[financeIdx]!, { key: "ArrowRight" });
    const nextCatIdx = (financeIdx + 1) % DEFAULT_MOCK_CATEGORIES.length;
    expect(categoryRadios[nextCatIdx]).toHaveAttribute("aria-checked", "true");
    expect(categoryRadios[nextCatIdx]).toHaveAttribute("tabindex", "0");
    expect(categoryRadios[financeIdx]).toHaveAttribute("tabindex", "-1");
    expect(document.activeElement).toBe(categoryRadios[nextCatIdx]);

    // 2. Urgency radiogroup: ArrowLeft wraps around & moves focus
    const urgencyGroup = screen.getByRole("radiogroup", {
      name: "选择通知实时性",
    });
    const urgencyRadios = within(urgencyGroup).getAllByRole("radio");
    expect(
      urgencyRadios.filter((el) => el.getAttribute("tabindex") === "0"),
    ).toHaveLength(1);
    const digestRadio = urgencyRadios[1]!;
    act(() => {
      digestRadio.focus();
    });
    fireEvent.keyDown(digestRadio, { key: "ArrowLeft" });
    expect(urgencyRadios[0]).toHaveAttribute("aria-checked", "true");
    expect(urgencyRadios[0]).toHaveAttribute("tabindex", "0");
    expect(document.activeElement).toBe(urgencyRadios[0]);

    // 3. Scope radiogroup: ArrowUp from first wraps to last ("semanticMemory") & reveals userNote textarea
    const scopeGroup = screen.getByRole("radiogroup", { name: "选择生效范围" });
    const scopeRadios = within(scopeGroup).getAllByRole("radio");
    expect(scopeRadios[0]).toHaveAttribute("tabindex", "0");
    act(() => {
      scopeRadios[0]!.focus();
    });
    fireEvent.keyDown(scopeRadios[0]!, { key: "ArrowUp" });
    const lastScopeRadio = scopeRadios[scopeRadios.length - 1]!;
    expect(lastScopeRadio).toHaveAttribute("aria-checked", "true");
    expect(lastScopeRadio).toHaveAttribute("tabindex", "0");
    expect(document.activeElement).toBe(lastScopeRadio);
    expect(screen.getByLabelText("语义纠错备注（可选）")).toBeInTheDocument();
  });

  it("switches triage popover labels to English when locale is en", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const msg = createDefaultMockMessages()[0]!;

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
        defaultLanguage="en"
      >
        <MarkTriagePopover
          message={msg}
          categories={DEFAULT_MOCK_CATEGORIES}
          trigger={<button type="button">Category & Alert</button>}
        />
      </AppProviders>,
    );

    await user.click(screen.getByRole("button", { name: "Category & Alert" }));
    expect(await screen.findByText("Adjust Category & Alert")).toBeInTheDocument();
    expect(screen.getByRole("radiogroup", { name: "Select target category" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Apply" })).toBeInTheDocument();
    // Built-in categories localize to English even when raw CategorySummary.name is Chinese
    expect(screen.getByRole("radio", { name: /Work & Priority/ })).toBeInTheDocument();
    expect(screen.queryByRole("radio", { name: /核心工作往来/ })).not.toBeInTheDocument();
  });

  it("shows tooltip on hover, closes tooltip when popover opens on click, and localizes category names with custom fallback", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const workMsg = createDefaultMockMessages().find(
      (m) => m.id === "msg-work-contract-03",
    )!;
    const englishRawCategories = [
      {
        ...DEFAULT_MOCK_CATEGORIES.find((c) => c.id === "work")!,
        name: "Work & Priority",
      },
      {
        id: "custom-vip",
        name: "VIP 客户",
        colorToken: "amber",
        defaultUrgency: "instant" as const,
        unreadCount: 0,
        totalCount: 1,
      },
    ];

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
        defaultLanguage="zh-CN"
      >
        <MarkTriagePopover
          message={workMsg}
          categories={englishRawCategories}
          tooltip="调整分类与提醒方式"
          trigger={
            <button type="button" aria-label="调整分类 / 提醒方式">
              T
            </button>
          }
        />
      </AppProviders>,
    );

    const triggerBtn = screen.getByRole("button", { name: "调整分类 / 提醒方式" });

    // Hover displays tooltip
    await user.hover(triggerBtn);
    await waitFor(() => {
      const tooltipEl = document.querySelector('[data-slot="tooltip-content"]');
      expect(tooltipEl).not.toBeNull();
      expect(tooltipEl).toHaveTextContent("调整分类与提醒方式");
    });

    // Click opens popover and forces tooltip closed (no residual floating tooltip)
    await user.click(triggerBtn);
    expect(
      await screen.findByRole("radiogroup", { name: "选择目标分类" }),
    ).toBeInTheDocument();
    await waitFor(() => {
      expect(document.querySelector('[data-slot="tooltip-content"]')).toBeNull();
    });

    // Built-in English raw name is localized to Chinese, while custom category keeps fallback name
    const categoryGroup = screen.getByRole("radiogroup", { name: "选择目标分类" });
    expect(
      within(categoryGroup).getByRole("radio", { name: /核心工作往来/ }),
    ).toBeInTheDocument();
    expect(
      within(categoryGroup).queryByRole("radio", { name: /Work & Priority/ }),
    ).not.toBeInTheDocument();
    expect(
      within(categoryGroup).getByRole("radio", { name: /VIP 客户/ }),
    ).toBeInTheDocument();

    // Submit and verify Toast title also uses localized category name
    await user.click(screen.getByRole("button", { name: "确认调整" }));
    expect(await screen.findByText("已调整为「核心工作往来」")).toBeInTheDocument();

    // Wait for popover to close, then hover trigger again cleanly without conflict
    await waitFor(() => {
      expect(
        screen.queryByRole("radiogroup", { name: "选择目标分类" }),
      ).not.toBeInTheDocument();
    });
    await user.hover(triggerBtn);
    await waitFor(() => {
      const tooltipEl = document.querySelector('[data-slot="tooltip-content"]');
      expect(tooltipEl).not.toBeNull();
      expect(tooltipEl).toHaveTextContent("调整分类与提醒方式");
    });
  });
});
