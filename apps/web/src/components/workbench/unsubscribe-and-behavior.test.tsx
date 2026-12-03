import { QueryClient } from "@tanstack/react-query";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { AppProviders } from "@/components/providers";
import {
  BrowserMockTransport,
  DEFAULT_MOCK_CATEGORIES,
} from "@/services/transport";
import { ReadingPane } from "./reading-pane";

const CATEGORIES_BY_ID = new Map(
  DEFAULT_MOCK_CATEGORIES.map((category) => [category.id, category]),
);

function createTestQueryClient() {
  return new QueryClient({
    defaultOptions: {
      queries: { retry: false, gcTime: 0 },
    },
  });
}

describe("Phase 3B/4A RFC 8058 Unsubscribe & Silent Behavior Telemetry", () => {
  it("silently reports opened behavior once per message across re-renders and swallows telemetry failures", async () => {
    const transport = new BrowserMockTransport();
    const behaviorSpy = vi
      .spyOn(transport, "recordMessageBehavior")
      .mockRejectedValueOnce(new Error("telemetry write blocked"))
      .mockResolvedValue({ recorded: true });

    const queryClient = createTestQueryClient();
    const onToggleRead = vi.fn();

    const { rerender } = render(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <ReadingPane
          messageId="msg-otp-aliyun-01"
          categoriesById={CATEGORIES_BY_ID}
          onToggleRead={onToggleRead}
        />
      </AppProviders>,
    );

    await screen.findByRole("heading", {
      level: 2,
      name: /登录校验验证码 849216/,
    });

    await waitFor(() => {
      expect(behaviorSpy).toHaveBeenCalledTimes(1);
    });
    expect(behaviorSpy).toHaveBeenCalledWith({
      messageId: "msg-otp-aliyun-01",
      action: "opened",
    });

    // Silent error: no alert/toast rendered and reader stays functional
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();

    // Re-rendering with same messageId must NOT re-report
    rerender(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <ReadingPane
          messageId="msg-otp-aliyun-01"
          categoriesById={CATEGORIES_BY_ID}
          onToggleRead={onToggleRead}
        />
      </AppProviders>,
    );
    expect(behaviorSpy).toHaveBeenCalledTimes(1);

    // Switching to another message reports once for the new message
    rerender(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <ReadingPane
          messageId="msg-newsletter-rust-05"
          categoriesById={CATEGORIES_BY_ID}
          onToggleRead={onToggleRead}
        />
      </AppProviders>,
    );

    await waitFor(() => {
      expect(behaviorSpy).toHaveBeenCalledTimes(2);
    });
    expect(behaviorSpy).toHaveBeenLastCalledWith({
      messageId: "msg-newsletter-rust-05",
      action: "opened",
    });
  });

  it("handles all 4 unsubscribe outcomes and strictly blocks non-mailto URIs", async () => {
    const user = userEvent.setup();
    const transport = new BrowserMockTransport({
      unsubscribeResults: {
        "msg-work-contract-03": {
          status: "mailtoRequired",
          method: "mailto",
          target: "javascript:alert(1)",
          message: "恶意或非法协议降级测试",
        },
        "msg-collab-github-02": {
          status: "failed",
          method: "none",
          target: null,
          message: "远端退订端点返回 503",
        },
      },
    });
    const queryClient = createTestQueryClient();

    const { rerender } = render(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <ReadingPane
          messageId="msg-newsletter-rust-05"
          categoriesById={CATEGORIES_BY_ID}
          onToggleRead={vi.fn()}
        />
      </AppProviders>,
    );

    await screen.findByRole("heading", {
      level: 2,
      name: /This Week in Rust #681/,
    });
    await user.click(screen.getByRole("button", { name: "退订发件人" }));
    expect(
      await screen.findByText("已通过 RFC 8058 一键退订"),
    ).toBeInTheDocument();

    // 2. Valid mailtoRequired -> safe mailto: link
    rerender(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <ReadingPane
          messageId="msg-newsletter-tanstack-11"
          categoriesById={CATEGORIES_BY_ID}
          onToggleRead={vi.fn()}
        />
      </AppProviders>,
    );
    await screen.findByRole("heading", {
      level: 2,
      name: /TanStack Query v5/,
    });
    await user.click(screen.getByRole("button", { name: "退订发件人" }));
    const mailtoLink = await screen.findByRole("link", {
      name: "打开邮件客户端退订",
    });
    expect(mailtoLink.getAttribute("href")).toMatch(/^mailto:unsubscribe@tanstack\.com/);

    // 3. Unsafe protocol in mailtoRequired -> blocked, NO anchor rendered
    rerender(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <ReadingPane
          messageId="msg-work-contract-03"
          categoriesById={CATEGORIES_BY_ID}
          onToggleRead={vi.fn()}
        />
      </AppProviders>,
    );
    await screen.findByRole("heading", {
      level: 2,
      name: /Phase 2 前后端契约锁定/,
    });
    await user.click(screen.getByRole("button", { name: "退订发件人" }));
    expect(
      await screen.findByText(/已拦截不安全的退订协议/),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("link", { name: "打开邮件客户端退订" }),
    ).not.toBeInTheDocument();

    // 4. Unsupported outcome
    rerender(
      <AppProviders
        queryClient={queryClient}
        transport={transport}
        defaultThemePreference="light"
      >
        <ReadingPane
          messageId="msg-otp-aliyun-01"
          categoriesById={CATEGORIES_BY_ID}
          onToggleRead={vi.fn()}
        />
      </AppProviders>,
    );
    await screen.findByRole("heading", {
      level: 2,
      name: /登录校验验证码 849216/,
    });
    await user.click(screen.getByRole("button", { name: "退订发件人" }));
    expect(await screen.findByText("不支持自动退订")).toBeInTheDocument();

    // 5. Failed outcome + retry
    rerender(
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
    await screen.findByRole("heading", {
      level: 2,
      name: /PR #48: Implement IMAP sync engine/,
    });
    await user.click(screen.getByRole("button", { name: "退订发件人" }));
    expect(await screen.findByText("退订未能完成")).toBeInTheDocument();
    expect(screen.getByText("远端退订端点返回 503")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "重试退订" })).toBeInTheDocument();
  });
});
