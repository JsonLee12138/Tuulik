import { QueryClient } from "@tanstack/react-query";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { AppProviders } from "@/components/providers";
import {
  BrowserMockTransport,
  DEFAULT_MOCK_ACCOUNTS,
  DEFAULT_MOCK_CATEGORIES,
} from "@/services/transport";
import { CommandPalette } from "./command-palette";

function createTestQueryClient() {
  return new QueryClient({
    defaultOptions: {
      queries: { retry: false, gcTime: 0 },
    },
  });
}

describe("CommandPalette (Phase 2 FTS5 Real-Time Search)", () => {
  it("debounces bilingual Chinese & English FTS5 queries and jumps to selected message", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    const searchSpy = vi.spyOn(transport, "searchMessages");
    const onOpenChange = vi.fn();
    const onSelectSearchHit = vi.fn();

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
      >
        <CommandPalette
          open
          onOpenChange={onOpenChange}
          accounts={DEFAULT_MOCK_ACCOUNTS}
          categories={DEFAULT_MOCK_CATEGORIES}
          batchMode={false}
          onSelectFolderScope={vi.fn()}
          onSelectCategory={vi.fn()}
          onSelectSearchHit={onSelectSearchHit}
          onOpenAddAccount={vi.fn()}
          onTriggerSync={vi.fn()}
          onOpenAiRouting={vi.fn()}
          onOpenSettings={vi.fn()}
          onToggleBatchMode={vi.fn()}
        />
      </AppProviders>,
    );

    const input = screen.getByPlaceholderText(
      "输入关键词全文检索邮件，或输入命令、账号、分类...",
    );

    // Chinese query
    await user.type(input, "验证码");
    await waitFor(() => {
      expect(searchSpy).toHaveBeenCalledWith(
        expect.objectContaining({ query: "验证码", limit: 12 }),
      );
    });
    expect(
      await screen.findByText(/登录校验验证码 849216/),
    ).toBeInTheDocument();

    // English query
    await user.clear(input);
    await user.type(input, "Cloudflare");
    await waitFor(() => {
      expect(searchSpy).toHaveBeenCalledWith(
        expect.objectContaining({ query: "Cloudflare", limit: 12 }),
      );
    });
    const hitItem = await screen.findByText(/Monthly invoice #CF-2026-1203/);
    await user.click(hitItem);

    expect(onSelectSearchHit).toHaveBeenCalledWith(
      expect.objectContaining({
        id: "msg-finance-cloudflare-04",
        fromName: "Cloudflare Billing",
      }),
    );
    expect(onOpenChange).toHaveBeenCalledWith(false);
  });

  it("renders empty and error states gracefully when FTS5 search fails or returns 0 hits", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport();
    vi.spyOn(transport, "searchMessages")
      .mockRejectedValueOnce(new Error("FTS5 index locked"))
      .mockResolvedValueOnce([]);

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={transport}
        defaultThemePreference="light"
      >
        <CommandPalette
          open
          onOpenChange={vi.fn()}
          accounts={DEFAULT_MOCK_ACCOUNTS}
          categories={DEFAULT_MOCK_CATEGORIES}
          batchMode={false}
          onSelectFolderScope={vi.fn()}
          onSelectCategory={vi.fn()}
          onSelectSearchHit={vi.fn()}
          onOpenAddAccount={vi.fn()}
          onTriggerSync={vi.fn()}
          onOpenAiRouting={vi.fn()}
          onOpenSettings={vi.fn()}
          onToggleBatchMode={vi.fn()}
        />
      </AppProviders>,
    );

    const input = screen.getByPlaceholderText(
      "输入关键词全文检索邮件，或输入命令、账号、分类...",
    );
    await user.type(input, "broken-query");
    expect(
      await screen.findByText("请求过于频繁或邮箱服务繁忙，请稍后再试"),
    ).toBeInTheDocument();
    expect(document.body.textContent).not.toContain("FTS5");

    await user.click(screen.getByRole("button", { name: "重试" }));
    expect(
      await screen.findByText("未找到包含「broken-query」的邮件"),
    ).toBeInTheDocument();
  });

  it("uses All Mail terminology and dispatches atomic onSelectFolderScope callbacks", async () => {
    const user = userEvent.setup();
    const onSelectFolderScope = vi.fn();

    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={new BrowserMockTransport()}
        defaultThemePreference="light"
      >
        <CommandPalette
          open
          onOpenChange={vi.fn()}
          accounts={DEFAULT_MOCK_ACCOUNTS}
          categories={DEFAULT_MOCK_CATEGORIES}
          batchMode={false}
          onSelectFolderScope={onSelectFolderScope}
          onSelectCategory={vi.fn()}
          onSelectSearchHit={vi.fn()}
          onOpenAddAccount={vi.fn()}
          onTriggerSync={vi.fn()}
          onOpenAiRouting={vi.fn()}
          onOpenSettings={vi.fn()}
          onToggleBatchMode={vi.fn()}
        />
      </AppProviders>,
    );

    expect(screen.queryByText(/合并收件箱/)).not.toBeInTheDocument();
    expect(screen.queryByText(/Unified Inbox/i)).not.toBeInTheDocument();

    await user.click(screen.getByText("切换到全部邮件"));
    expect(onSelectFolderScope).toHaveBeenCalledWith("inbox", null);
  });

  it("renders animated icons on CommandInput and non-refresh items while keeping sync icon static", () => {
    render(
      <AppProviders
        queryClient={createTestQueryClient()}
        transport={new BrowserMockTransport()}
        defaultThemePreference="light"
      >
        <CommandPalette
          open
          onOpenChange={vi.fn()}
          accounts={DEFAULT_MOCK_ACCOUNTS}
          categories={DEFAULT_MOCK_CATEGORIES}
          batchMode={false}
          onSelectFolderScope={vi.fn()}
          onSelectCategory={vi.fn()}
          onSelectSearchHit={vi.fn()}
          onOpenAddAccount={vi.fn()}
          onTriggerSync={vi.fn()}
          onOpenAiRouting={vi.fn()}
          onOpenSettings={vi.fn()}
          onToggleBatchMode={vi.fn()}
        />
      </AppProviders>,
    );

    const inputWrapper = document.querySelector('[data-slot="command-input-wrapper"]');
    expect(inputWrapper).not.toBeNull();
    expect(
      inputWrapper?.querySelector('[data-slot="animated-icon"][data-animated-hover="true"]'),
    ).not.toBeNull();

    const unifiedItem = screen.getByText("切换到全部邮件").closest('[data-slot="command-item"]');
    expect(unifiedItem).not.toBeNull();
    expect(
      unifiedItem?.querySelector('[data-slot="animated-icon"][data-animated-hover="true"]'),
    ).not.toBeNull();

    const addAccountItem = screen.getByText("添加邮箱账号").closest('[data-slot="command-item"]');
    expect(
      addAccountItem?.querySelector('[data-slot="animated-icon"][data-animated-hover="true"]'),
    ).not.toBeNull();

    const firstAccount = DEFAULT_MOCK_ACCOUNTS[0];
    expect(firstAccount).toBeDefined();
    const accountItem = document.querySelector(
      `[data-slot="command-item"][data-value="account-${firstAccount?.id}"]`,
    );
    expect(
      accountItem?.querySelector('[data-slot="animated-icon"][data-animated-hover="true"]'),
    ).not.toBeNull();

    const firstCategory = DEFAULT_MOCK_CATEGORIES[0];
    expect(firstCategory).toBeDefined();
    const categoryItem = document.querySelector(
      `[data-slot="command-item"][data-value="category-${firstCategory?.id}"]`,
    );
    expect(
      categoryItem?.querySelector('[data-slot="animated-icon"][data-animated-hover="true"]'),
    ).not.toBeNull();

    const themeItem = document.querySelector(
      '[data-slot="command-item"][data-value="toggle-theme"]',
    );
    expect(
      themeItem?.querySelector('[data-slot="animated-icon"][data-animated-hover="true"]'),
    ).not.toBeNull();

    const batchItem = document.querySelector(
      '[data-slot="command-item"][data-value="toggle-batch"]',
    );
    expect(
      batchItem?.querySelector('[data-slot="animated-icon"][data-animated-hover="true"]'),
    ).not.toBeNull();

    const syncItem = screen.getByText("立即同步所有邮箱账号").closest('[data-slot="command-item"]');
    expect(syncItem).not.toBeNull();
    expect(syncItem?.getAttribute("data-value")).toBe("sync-now");
    expect(syncItem?.querySelector("svg")).not.toBeNull();
    expect(syncItem?.querySelector('[data-slot="animated-icon"]')).toBeNull();
  });
});
