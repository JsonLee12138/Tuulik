import { describe, expect, it, vi } from "vite-plus/test";
import { act, cleanup, fireEvent, render, renderHook, screen } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { AssistantMessage, MessageTranslation, ThreadMessageItem } from "@/services/transport";
import { TransportProvider } from "@/services/transport/context";
import { BrowserMockTransport } from "@/services/transport/browser-mock-transport";
import { TooltipProvider } from "@/components/ui/tooltip";
import { AttachmentPreview } from "@/components/ai/attachment";
import {
  ChainOfThought,
  ChainOfThoughtContent,
  ChainOfThoughtHeader,
  ChainOfThoughtStep,
} from "@/components/ai/chain-of-thought";
import {
  MessageScroller,
  MessageScrollerContent,
  MessageScrollerItem,
  MessageScrollerProvider,
  MessageScrollerScrollButton,
  MessageScrollerViewport,
} from "@/components/ai/message-scroller";
import { PromptInput } from "@/components/ai/prompt-input";
import { Suggestion, Suggestions } from "@/components/ai/suggestion";
import { ActionConfirmPreview } from "@/components/workbench/action-confirm-preview";
import { ApprovalConfirmDialog } from "@/components/workbench/approval-confirm-dialog";
import {
  getNativeLanguageLabel,
  resolveInitialThreadExpandedSet,
  resolveThreadSenderDisplayName,
  toggleThreadExpandedSet,
} from "@/components/workbench/thread-view-helpers";
import { startScopeTranslation, useScopeTranslation } from "@/lib/translation-manager";
import { A2uiSurfaceHost } from "./a2ui-surface-host";
import { TUULIK_A2UI_CATALOG_ID } from "./a2ui-tuulik-catalog";
import { AssistantDock } from "./assistant-dock";
import { AssistantMarkdown } from "./assistant-markdown";
import AssistantPanel from "./assistant-panel";
import { deriveAssistantRunStatus, formatAssistantToolLabel } from "./assistant-run-status";
import { applyAssistantStreamEvent, splitOtpPlaceholders } from "./assistant-stream-reducer";
import { extractErrorMessage } from "@/lib/error";
import { extractA2uiValidationMeta } from "@/lib/logger";
import { isDataRecord, isString } from "@/lib/utils";
import {
  normalizeAndValidateA2uiSurfaceMessages,
  validateA2uiSurfaceMessages,
} from "./a2ui-validation";

function baseAssistantMessage(overrides: Partial<AssistantMessage> = {}): AssistantMessage {
  return {
    id: "amsg-1",
    threadId: "athr-1",
    role: "assistant",
    contentText: "",
    blocks: [],
    status: "running",
    createdAt: "2026-12-21T05:00:00Z",
    ...overrides,
  };
}

describe("assistant stream reducer & OTP echo parsing", () => {
  it("[TC-019] reduces ThinkingDelta -> ToolCall -> TextDelta -> Done(completed)", () => {
    let msgs = [baseAssistantMessage()];
    msgs = applyAssistantStreamEvent(msgs, {
      runId: "r1",
      threadId: "athr-1",
      messageId: "amsg-1",
      event: { kind: "thinkingDelta", delta: "Checking inbox..." },
    });
    msgs = applyAssistantStreamEvent(msgs, {
      runId: "r1",
      threadId: "athr-1",
      messageId: "amsg-1",
      event: {
        kind: "toolCall",
        toolCallId: "tc-1",
        name: "search_messages",
        title: "Search messages",
        status: "running",
      },
    });
    msgs = applyAssistantStreamEvent(msgs, {
      runId: "r1",
      threadId: "athr-1",
      messageId: "amsg-1",
      event: {
        kind: "toolCall",
        toolCallId: "tc-1",
        name: "search_messages",
        title: "Search messages",
        status: "completed",
        summary: "2 hits",
      },
    });
    msgs = applyAssistantStreamEvent(msgs, {
      runId: "r1",
      threadId: "athr-1",
      messageId: "amsg-1",
      event: { kind: "textDelta", delta: "Here are 2 emails." },
    });
    msgs = applyAssistantStreamEvent(msgs, {
      runId: "r1",
      threadId: "athr-1",
      messageId: "amsg-1",
      event: { kind: "done", status: "completed" },
    });

    const msg = msgs[0];
    expect(msg?.status).toBe("completed");
    expect(msg?.contentText).toBe("Here are 2 emails.");
    expect(msg?.blocks).toHaveLength(3);
    expect(msg?.blocks[0]?.type).toBe("thinking");

    if (msg?.blocks[0]?.type === "thinking") {
      expect(msg.blocks[0].running).toBe(false);
    }

    expect(msg?.blocks[1]?.type).toBe("toolCall");

    if (msg?.blocks[1]?.type === "toolCall") {
      expect(msg.blocks[1].status).toBe("completed");
    }
  });

  it("closes thinking on textDelta and settles dangling running toolCalls on done/error", () => {
    let msgs = [baseAssistantMessage()];
    msgs = applyAssistantStreamEvent(msgs, {
      runId: "r1",
      threadId: "athr-1",
      messageId: "amsg-1",
      event: { kind: "thinkingDelta", delta: "Planning..." },
    });
    msgs = applyAssistantStreamEvent(msgs, {
      runId: "r1",
      threadId: "athr-1",
      messageId: "amsg-1",
      event: {
        kind: "toolCall",
        toolCallId: "tc-dangling",
        name: "search_messages",
        title: "Search",
        status: "running",
      },
    });
    msgs = applyAssistantStreamEvent(msgs, {
      runId: "r1",
      threadId: "athr-1",
      messageId: "amsg-1",
      event: { kind: "textDelta", delta: "Answer text" },
    });

    const afterText = msgs[0];
    expect(afterText?.blocks[0]).toMatchObject({ type: "thinking", running: false });
    expect(afterText?.blocks[1]).toMatchObject({ type: "toolCall", status: "running" });

    const afterDoneCompleted = applyAssistantStreamEvent(msgs, {
      runId: "r1",
      threadId: "athr-1",
      messageId: "amsg-1",
      event: { kind: "done", status: "completed" },
    })[0];

    expect(afterDoneCompleted?.blocks[1]).toMatchObject({ type: "toolCall", status: "completed" });

    const afterDoneCancelled = applyAssistantStreamEvent(msgs, {
      runId: "r1",
      threadId: "athr-1",
      messageId: "amsg-1",
      event: { kind: "done", status: "cancelled" },
    })[0];

    expect(afterDoneCancelled?.blocks[1]).toMatchObject({ type: "toolCall", status: "error" });

    const afterError = applyAssistantStreamEvent(msgs, {
      runId: "r1",
      threadId: "athr-1",
      messageId: "amsg-1",
      event: { kind: "error", message: "boom" },
    })[0];

    expect(afterError?.blocks[1]).toMatchObject({ type: "toolCall", status: "error" });
  });

  it("shows ChainOfThought while running and hides it once the assistant message completes", async () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });

    const transport = new BrowserMockTransport();

    const runningMsg: AssistantMessage = baseAssistantMessage({
      id: "a-run",
      threadId: "thr-cot-1",
      status: "running",
      blocks: [
        { type: "thinking", id: "th-1", text: "正在检索邮件…", running: true },
        {
          type: "toolCall",
          toolCallId: "tc-1",
          name: "search_messages",
          title: "search_messages",
          status: "running",
          summary: null,
          undoToken: null,
        },
      ],
    });

    const completedMsg: AssistantMessage = baseAssistantMessage({
      id: "a-done",
      threadId: "thr-cot-1",
      status: "completed",
      contentText: "这是最终回答",
      blocks: [
        { type: "thinking", id: "th-2", text: "历史思考过程", running: true },
        {
          type: "toolCall",
          toolCallId: "tc-2",
          name: "search_messages",
          title: "search_messages",
          status: "running",
          summary: null,
          undoToken: null,
        },
        { type: "text", id: "tx-2", text: "这是最终回答" },
      ],
    });

    vi.spyOn(transport, "listAssistantThreads").mockResolvedValue([
      {
        id: "thr-cot-1",
        title: "思考链测试",
        createdAt: "2026-12-21T05:00:00Z",
        updatedAt: "2026-12-21T05:05:00Z",
      },
    ]);
    vi.spyOn(transport, "getAssistantThread").mockResolvedValue({
      thread: {
        id: "thr-cot-1",
        title: "思考链测试",
        createdAt: "2026-12-21T05:00:00Z",
        updatedAt: "2026-12-21T05:05:00Z",
      },
      messages: [completedMsg, runningMsg],
    });

    render(
      <QueryClientProvider client={queryClient}>
        <TransportProvider transport={transport}>
          <TooltipProvider>
            <AssistantPanel open={true} onClose={vi.fn()} />
          </TooltipProvider>
        </TransportProvider>
      </QueryClientProvider>,
    );

    await screen.findByText("这是最终回答");
    const cotNodes = document.querySelectorAll('[data-slot="chain-of-thought"]');
    expect(cotNodes).toHaveLength(1);
    expect(screen.queryByText("历史思考过程")).not.toBeInTheDocument();
  });

  it("[TC-022] splits [[OTP:<messageId>]] placeholders cleanly without mutating text", () => {
    const segs = splitOtpPlaceholders("您的验证码是 [[OTP:msg-otp-1]]，请妥善保管。");
    expect(segs).toEqual([
      { kind: "text", value: "您的验证码是 " },
      { kind: "otp", value: "[[OTP:msg-otp-1]]", messageId: "msg-otp-1" },
      { kind: "text", value: "，请妥善保管。" },
    ]);
    const badDots = splitOtpPlaceholders("Invalid [[OTP:..]] and [[OTP:a..b]]");
    expect(badDots.every((seg) => seg.kind === "text")).toBe(true);
  });

  it("[TC-031]/[TC-032] accepts allowlisted A2UI v1.0 components and rejects invalid version, missing createSurface, Script/Iframe", () => {
    const valid = validateA2uiSurfaceMessages([
      {
        version: "1.0",
        createSurface: { surfaceId: "s1", catalogId: "basic" },
      },
      {
        version: "1.0",
        updateComponents: {
          surfaceId: "s1",
          components: [
            { id: "root", component: "Card", children: ["t1", "b1"] },
            { id: "t1", component: "Text", text: "Archive 3 promos?" },
            { id: "b1", component: "Button", label: "Archive" },
          ],
        },
      },
    ]);

    expect(valid).toEqual({ valid: true });

    const badVersion = validateA2uiSurfaceMessages([
      {
        version: "v1.0",
        createSurface: { surfaceId: "s1", catalogId: "basic" },
      },
    ]);

    expect(badVersion.valid).toBe(false);

    const missingCreate = validateA2uiSurfaceMessages([
      {
        version: "1.0",
        updateComponents: {
          surfaceId: "s1",
          components: [{ id: "t1", component: "Text", text: "Hi" }],
        },
      },
    ]);

    expect(missingCreate.valid).toBe(false);

    const badScript = validateA2uiSurfaceMessages([
      {
        version: "1.0",
        createSurface: { surfaceId: "evil", catalogId: "basic" },
      },
      {
        version: "1.0",
        updateComponents: {
          surfaceId: "evil",
          components: [{ id: "x", component: "Script", code: "alert(1)" }],
        },
      },
    ]);

    expect(badScript.valid).toBe(false);

    const badIframe = validateA2uiSurfaceMessages([
      {
        version: "1.0",
        createSurface: { surfaceId: "evil2", catalogId: "basic" },
      },
      {
        version: "1.0",
        updateComponents: {
          surfaceId: "evil2",
          components: [{ id: "x", component: "Iframe", src: "https://evil.example" }],
        },
      },
    ]);

    expect(badIframe.valid).toBe(false);
  });

  it("renders markdown safely with OTP echo chips and strips a2ui fences", () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });

    const transport = new BrowserMockTransport();

    render(
      <QueryClientProvider client={queryClient}>
        <TransportProvider transport={transport}>
          <TooltipProvider>
            <AssistantMarkdown
              content={
                '## 总结\n\n- **验证码**: [[OTP:msg-otp-9]]\n- 查看 [示例](https://example.com)\n\n```a2ui\n[{"version":"1.0"}]\n```'
              }
              maskOtpInDisplay={true}
            />
          </TooltipProvider>
        </TransportProvider>
      </QueryClientProvider>,
    );

    expect(screen.getByRole("heading", { name: "总结" })).toBeInTheDocument();
    expect(screen.getByTestId("otp-echo-msg-otp-9")).toHaveTextContent("••••••");
    expect(screen.getByRole("link", { name: "示例" })).toHaveAttribute(
      "href",
      "https://example.com",
    );
    expect(screen.queryByText(/createSurface|version/)).not.toBeInTheDocument();
  });

  it("uses single-expand accordion, resolves canonical sender names, and shows native language labels", () => {
    const mockThreadMessages: Pick<ThreadMessageItem, "id" | "fromName" | "fromEmail">[] = [
      { id: "m1", fromName: "API OAuth", fromEmail: "api@google.com" },
      { id: "m2", fromName: "Json Lee", fromEmail: "lijunsong2@gmail.com" },
      { id: "m3", fromName: "Gmail", fromEmail: "lijunsong2@gmail.com" },
    ];

    expect(
      resolveThreadSenderDisplayName(
        mockThreadMessages[2] ?? { fromName: "Gmail", fromEmail: "lijunsong2@gmail.com" },
        mockThreadMessages,
      ),
    ).toBe("Json Lee");

    const fullMessages = mockThreadMessages.map(
      (m) =>
        ({
          ...m,
          accountId: "a1",
          threadId: "t1",
          direction: "outbound",
          toEmails: [],
          ccEmails: [],
          subject: "S",
          snippet: "",
          categoryId: "work",
          urgency: "digest",
          isRead: false,
          isStarred: false,
          folderRole: "sent",
          receivedAt: "2026-12-21T00:00:00Z",
          bodyText: "",
          bodyTextMain: "",
          bodyTextQuoted: null,
          sanitizedHtmlUrl: "",
          hasRemoteImages: false,
          remoteImageCount: 0,
          attachments: [],
          hasOtp: false,
          bodyTruncated: false,
        }) satisfies ThreadMessageItem,
    );

    expect(Array.from(resolveInitialThreadExpandedSet(fullMessages))).toEqual(["m3"]);

    expect(Array.from(toggleThreadExpandedSet(new Set(["m2"]), "m2"))).toEqual(["m2"]);
    expect(Array.from(toggleThreadExpandedSet(new Set(["m2"]), "m1"))).toEqual(["m1"]);

    expect(getNativeLanguageLabel("zh-CN")).toBe("简体中文");
    expect(getNativeLanguageLabel("en")).toBe("English");
    expect(getNativeLanguageLabel("ja")).toBe("日本語");
  });

  it("opens an image preview dialog when clicking an image attachment thumbnail", () => {
    const file = new File(["png"], "screenshot.png", { type: "image/png" });

    render(
      <TooltipProvider>
        <AttachmentPreview
          item={{
            id: "img-1",
            file,
            name: "screenshot.png",
            size: 1024,
            mimeType: "image/png",
            previewUrl: "blob:http://localhost/mock-image",
          }}
        />
      </TooltipProvider>,
    );

    fireEvent.click(screen.getByTestId("attachment-preview-trigger-img-1"));
    expect(screen.getByTestId("attachment-image-preview-dialog")).toBeInTheDocument();
  });

  it("keeps translation running in background across scope switches", async () => {
    let resolveScopeA: ((val: MessageTranslation) => void) | null = null;
    const transport = new BrowserMockTransport();

    vi.spyOn(transport, "translateMessage").mockImplementation(async (input) => {
      if (input.messageId === "bg-a") {
        return new Promise<MessageTranslation>((resolve) => {
          resolveScopeA = resolve;
        });
      }

      return {
        messageId: input.messageId,
        targetLang: input.targetLang ?? "en",
        translatedSubject: "Subject B",
        translatedBodyText: "Body B",
        hasTranslatedHtml: false,
        cached: false,
        provider: "mock",
        model: "mock",
        updatedAt: "2026-12-21T06:00:00Z",
      };
    });

    const { result, rerender } = renderHook(
      ({ key }: { key: string | null }) => useScopeTranslation(key),
      {
        initialProps: { key: "scope-bg-a" },
      },
    );

    act(() => {
      startScopeTranslation({
        transport,
        scopeKey: "scope-bg-a",
        messageIds: ["bg-a"],
        targetLang: "zh-CN",
        force: false,
        fallbackErrorMessage: "failed",
      });
    });

    expect(result.current?.progress).toEqual({ done: 0, total: 1 });

    // Simulate switching to another email while scope-bg-a is still translating.
    rerender({ key: "scope-bg-b" });

    act(() => {
      startScopeTranslation({
        transport,
        scopeKey: "scope-bg-b",
        messageIds: ["bg-b"],
        targetLang: "en",
        force: false,
        fallbackErrorMessage: "failed",
      });
    });

    await act(async () => {
      resolveScopeA?.({
        messageId: "bg-a",
        targetLang: "zh-CN",
        translatedSubject: "主题 A",
        translatedBodyText: "正文 A",
        hasTranslatedHtml: false,
        cached: false,
        provider: "mock",
        model: "mock",
        updatedAt: "2026-12-21T06:00:00Z",
      });
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(result.current?.byMessageId["bg-b"]?.translatedSubject).toBe("Subject B");

    rerender({ key: "scope-bg-a" });
    expect(result.current?.progress).toBeNull();
    expect(result.current?.byMessageId["bg-a"]?.translatedSubject).toBe("主题 A");
  });

  it("derives assistant run status and renders minimized left status popover while running", () => {
    const runningStatus = deriveAssistantRunStatus({
      activeRunId: "run-99",
      threadTitle: "OAuth 邮件总结",
      messages: [
        baseAssistantMessage({
          status: "running",
          blocks: [
            {
              type: "toolCall",
              toolCallId: "tc-9",
              name: "search_messages",
              title: "检索相关邮件",
              status: "running",
            },
          ],
        }),
      ],
    });

    expect(runningStatus.phase).toBe("running");
    expect(runningStatus.statusLabel).toBe("正在调用工具…");
    expect(runningStatus.detailText).toBe("检索相关邮件");

    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });

    render(
      <QueryClientProvider client={queryClient}>
        <TransportProvider transport={new BrowserMockTransport()}>
          <TooltipProvider>
            <AssistantDock initialRunStatus={runningStatus} />
          </TooltipProvider>
        </TransportProvider>
      </QueryClientProvider>,
    );

    const statusPopover = screen.getByTestId("assistant-minimized-status-popover");
    expect(statusPopover).toBeInTheDocument();
    expect(statusPopover).toHaveTextContent("正在调用工具…");
    expect(statusPopover).toHaveTextContent("检索相关邮件");

    fireEvent.click(statusPopover);
    expect(screen.queryByTestId("assistant-minimized-status-popover")).not.toBeInTheDocument();
  });

  it("toggles model/effort controls with one flag and handles attachments in PromptInput", () => {
    const onAddFiles = vi.fn();
    const onRemoveAttachment = vi.fn();
    const onSubmit = vi.fn();

    const { rerender } = render(
      <TooltipProvider>
        <PromptInput
          value="hi"
          onChange={vi.fn()}
          onSubmit={onSubmit}
          attachments={[]}
          onAddFiles={onAddFiles}
          onRemoveAttachment={onRemoveAttachment}
        />
      </TooltipProvider>,
    );

    expect(screen.queryByTestId("prompt-model-select")).not.toBeInTheDocument();
    expect(screen.queryByTestId("prompt-effort-select")).not.toBeInTheDocument();

    const file = new File(["hello"], "report.pdf", { type: "application/pdf" });
    fireEvent.change(screen.getByTestId("prompt-file-input"), { target: { files: [file] } });
    expect(onAddFiles).toHaveBeenCalledWith([file]);

    fireEvent.click(screen.getByTestId("prompt-submit-btn"));
    expect(onSubmit).toHaveBeenCalledTimes(1);

    rerender(
      <TooltipProvider>
        <PromptInput
          value=""
          onChange={vi.fn()}
          onSubmit={onSubmit}
          attachments={[
            { id: "a1", file, name: "report.pdf", size: 5, mimeType: "application/pdf" },
          ]}
          onAddFiles={onAddFiles}
          onRemoveAttachment={onRemoveAttachment}
          showModelControls={true}
          models={[{ id: "gpt-5", label: "GPT-5" }]}
          selectedModel="gpt-5"
          selectedEffort="medium"
        />
      </TooltipProvider>,
    );

    expect(screen.getByTestId("prompt-model-select")).toBeInTheDocument();
    expect(screen.getByTestId("prompt-effort-select")).toBeInTheDocument();
    expect(screen.getByText("report.pdf")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "移除附件" }));
    expect(onRemoveAttachment).toHaveBeenCalledWith("a1");
  });

  it("renders ChainOfThought steps and triggers Suggestion selection", () => {
    const onSelect = vi.fn();

    render(
      <TooltipProvider>
        <ChainOfThought open={true} onOpenChange={vi.fn()}>
          <ChainOfThoughtHeader label="已完成 2 个步骤" running={false} />
          <ChainOfThoughtContent>
            <ChainOfThoughtStep icon={<span>1</span>} label="思考过程" status="complete" />
            <ChainOfThoughtStep
              icon={<span>2</span>}
              label="检索邮件"
              description="3 封命中"
              status="complete"
              isLast
            />
          </ChainOfThoughtContent>
        </ChainOfThought>
        <Suggestions>
          <Suggestion suggestion="总结当前邮件" onSelect={onSelect} />
        </Suggestions>
      </TooltipProvider>,
    );

    expect(screen.getByText("已完成 2 个步骤")).toBeInTheDocument();
    expect(screen.getByText("检索邮件")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "总结当前邮件" }));
    expect(onSelect).toHaveBeenCalledWith("总结当前邮件");
  });

  it("recalls an interrupted prompt back into the assistant input box", async () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });

    const transport = new BrowserMockTransport();

    vi.spyOn(transport, "listAssistantThreads").mockResolvedValue([]);
    vi.spyOn(transport, "sendAssistantMessage").mockResolvedValue({
      runId: "run-cancel-1",
      threadId: "athr-cancel-1",
      userMessageId: "umsg-cancel-1",
      assistantMessageId: "amsg-cancel-1",
    });

    const cancelSpy = vi
      .spyOn(transport, "cancelAssistantRun")
      .mockResolvedValue({ cancelled: true });

    const revertSpy = vi.spyOn(transport, "revertAssistantMessage").mockResolvedValue({
      threadId: "athr-cancel-1",
      revertedCount: 2,
      restoredPrompt: "帮我总结这封邮件的重点",
      messages: [],
    });

    render(
      <QueryClientProvider client={queryClient}>
        <TransportProvider transport={transport}>
          <TooltipProvider>
            <AssistantPanel open={true} onClose={vi.fn()} />
          </TooltipProvider>
        </TransportProvider>
      </QueryClientProvider>,
    );

    const textarea = screen.getByRole("textbox");
    fireEvent.change(textarea, { target: { value: "帮我总结这封邮件的重点" } });
    fireEvent.click(screen.getByTestId("prompt-submit-btn"));

    const stopBtn = await screen.findByRole("button", { name: "停止生成" });
    fireEvent.click(stopBtn);

    expect(cancelSpy).toHaveBeenCalledWith("run-cancel-1");
    await vi.waitFor(() => {
      expect(revertSpy).toHaveBeenCalledWith({
        threadId: "athr-cancel-1",
        messageId: "umsg-cancel-1",
      });
    });
    expect(screen.getByRole("textbox")).toHaveValue("帮我总结这封邮件的重点");
    expect(document.querySelector('[data-slot="bubble-content"]')).toBeNull();
  });

  it("renders user message Copy & Soft-Revert actions and reverts persisted turns", async () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });

    const transport = new BrowserMockTransport();

    const firstUser: AssistantMessage = baseAssistantMessage({
      id: "u-1",
      threadId: "thr-rev-1",
      role: "user",
      contentText: "第一条提问",
      status: "completed",
    });

    const firstAssistant: AssistantMessage = baseAssistantMessage({
      id: "a-1",
      threadId: "thr-rev-1",
      role: "assistant",
      contentText: "第一条回复",
      status: "completed",
    });

    const secondUser: AssistantMessage = baseAssistantMessage({
      id: "u-2",
      threadId: "thr-rev-1",
      role: "user",
      contentText: "第二条提问",
      status: "completed",
    });

    const secondAssistant: AssistantMessage = baseAssistantMessage({
      id: "a-2",
      threadId: "thr-rev-1",
      role: "assistant",
      contentText: "第二条回复",
      status: "completed",
    });

    vi.spyOn(transport, "listAssistantThreads").mockResolvedValue([
      {
        id: "thr-rev-1",
        title: "历史会话",
        createdAt: "2026-12-21T05:00:00Z",
        updatedAt: "2026-12-21T05:05:00Z",
      },
    ]);
    vi.spyOn(transport, "getAssistantThread").mockResolvedValue({
      thread: {
        id: "thr-rev-1",
        title: "历史会话",
        createdAt: "2026-12-21T05:00:00Z",
        updatedAt: "2026-12-21T05:05:00Z",
      },
      messages: [firstUser, firstAssistant, secondUser, secondAssistant],
    });

    const revertSpy = vi.spyOn(transport, "revertAssistantMessage").mockResolvedValue({
      threadId: "thr-rev-1",
      revertedCount: 2,
      restoredPrompt: "第二条提问",
      messages: [firstUser, firstAssistant],
    });

    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText },
    });

    render(
      <QueryClientProvider client={queryClient}>
        <TransportProvider transport={transport}>
          <TooltipProvider>
            <AssistantPanel open={true} onClose={vi.fn()} />
          </TooltipProvider>
        </TransportProvider>
      </QueryClientProvider>,
    );

    const copyBtn = await screen.findByTestId("assistant-copy-user-u-2");
    fireEvent.click(copyBtn);
    expect(writeText).toHaveBeenCalledWith("第二条提问");

    const revertBtn = screen.getByTestId("assistant-revert-user-u-2");
    fireEvent.click(revertBtn);

    await vi.waitFor(() => {
      expect(revertSpy).toHaveBeenCalledWith({
        threadId: "thr-rev-1",
        messageId: "u-2",
      });
      expect(screen.getByText("第一条提问")).toBeInTheDocument();
      expect(screen.getByText("第一条回复")).toBeInTheDocument();
      expect(screen.queryByText("第二条回复")).not.toBeInTheDocument();
      expect(screen.getByRole("textbox")).toHaveValue("第二条提问");
    });
  });

  it("shows MessageScrollerScrollButton when scrolled away from bottom and scrolls smoothly", () => {
    render(
      <TooltipProvider>
        <div style={{ height: 300 }}>
          <MessageScrollerProvider autoScroll defaultScrollPosition="end">
            <MessageScroller>
              <MessageScrollerViewport>
                <MessageScrollerContent>
                  <MessageScrollerItem messageId="m1">
                    <div data-testid="tall-item">Long message</div>
                  </MessageScrollerItem>
                </MessageScrollerContent>
              </MessageScrollerViewport>
              <MessageScrollerScrollButton />
            </MessageScroller>
          </MessageScrollerProvider>
        </div>
      </TooltipProvider>,
    );

    const btn = screen.getByTestId("assistant-scroll-to-bottom");
    expect(btn).toHaveAttribute("data-visible", "false");

    const viewport = document.querySelector('[data-slot="message-scroller-viewport"]');
    const item = document.querySelector('[data-slot="message-scroller-item"]');

    if (!(viewport instanceof HTMLElement) || !(item instanceof HTMLElement)) {
      throw new Error("expected message scroller viewport and item elements");
    }

    Object.defineProperty(viewport, "clientHeight", { configurable: true, value: 300 });
    Object.defineProperty(viewport, "scrollHeight", { configurable: true, value: 1000 });
    Object.defineProperty(viewport, "scrollTop", {
      configurable: true,
      writable: true,
      value: 0,
    });

    const rectFor = (bottom: number): DOMRect => ({
      top: 0,
      bottom,
      left: 0,
      right: 360,
      width: 360,
      height: bottom,
      x: 0,
      y: 0,
      toJSON: () => ({}),
    });

    vi.spyOn(viewport, "getBoundingClientRect").mockReturnValue(rectFor(300));
    vi.spyOn(item, "getBoundingClientRect").mockReturnValue(rectFor(1000));

    const scrollToSpy = vi.fn();
    viewport.scrollTo = scrollToSpy;

    act(() => {
      fireEvent.wheel(viewport, { deltaY: -120 });
      fireEvent.scroll(viewport);
    });

    expect(btn).toHaveAttribute("data-visible", "true");
    fireEvent.click(btn);
    expect(scrollToSpy).toHaveBeenCalledWith({ top: 700, behavior: "smooth" });
  });

  it("renders Tuulik custom A2UI catalog components and wires actions + undo", async () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });

    const transport = new BrowserMockTransport();
    const onOpenMessage = vi.fn();
    const onOpenComposeDraft = vi.fn();

    vi.spyOn(transport, "listCategories").mockResolvedValue([
      {
        id: "work",
        name: "Work",
        defaultUrgency: "instant",
        colorToken: "blue",
        sortOrder: 1,
        isBuiltin: true,
        unreadCount: 0,
        totalCount: 0,
      },
      {
        id: "finance",
        name: "Finance",
        defaultUrgency: "digest",
        colorToken: "emerald",
        sortOrder: 2,
        isBuiltin: true,
        unreadCount: 0,
        totalCount: 0,
      },
    ]);

    const execSpy = vi.spyOn(transport, "executeAssistantA2uiAction").mockResolvedValue({
      status: "executed",
      message: "已执行 archive_messages",
      undoToken: "undo-a2ui-1",
    });

    const undoSpy = vi.spyOn(transport, "undoAuditAction").mockResolvedValue({
      status: "undone",
      auditId: "log-1",
      restoredCount: 1,
      cancelledPendingMutationIds: [],
      queuedRestoreMutationIds: [],
      message: "已撤销",
    });

    const messages = [
      {
        version: "1.0",
        createSurface: {
          surfaceId: "surf-tuulik-test",
          catalogId: TUULIK_A2UI_CATALOG_ID,
        },
      },
      {
        version: "1.0",
        updateComponents: {
          surfaceId: "surf-tuulik-test",
          components: [
            {
              id: "root",
              component: "Column",
              children: ["badge_1", "email_1", "confirm_1", "rule_1", "otp_1"],
            },
            { id: "badge_1", component: "Badge", label: "推荐操作", tone: "success" },
            {
              id: "email_1",
              component: "EmailCard",
              messageId: "msg-42",
              subject: "April Invoice",
              sender: "billing@acme.com",
            },
            {
              id: "confirm_1",
              component: "ActionConfirm",
              title: "归档这封账单邮件",
              confirmLabel: "确认归档",
              actionName: "archive_messages",
              actionContext: { messageIds: ["msg-42"] },
            },
            {
              id: "rule_1",
              component: "RuleForm",
              title: "创建账单规则",
              matchType: "domain",
              matchValue: "acme.com",
              targetCategoryId: "finance",
              urgency: "digest",
              confirmLabel: "应用规则",
            },
            {
              id: "otp_1",
              component: "OtpChip",
              messageId: "msg-otp-9",
              label: "登录验证码",
            },
          ],
        },
      },
    ];

    render(
      <QueryClientProvider client={queryClient}>
        <TransportProvider transport={transport}>
          <TooltipProvider>
            <A2uiSurfaceHost
              surfaceId="surf-tuulik-test"
              messages={messages}
              maskOtpInDisplay={true}
              onOpenMessage={onOpenMessage}
              onOpenComposeDraft={onOpenComposeDraft}
            />
          </TooltipProvider>
        </TransportProvider>
      </QueryClientProvider>,
    );

    expect(await screen.findByTestId("a2ui-badge")).toHaveTextContent("推荐操作");
    expect(screen.getByTestId("a2ui-otp-chip")).toHaveTextContent("••••••");

    fireEvent.click(screen.getByTestId("a2ui-email-card"));
    expect(onOpenMessage).toHaveBeenCalledWith("msg-42");

    fireEvent.change(screen.getByLabelText("匹配值"), { target: { value: "billing.acme.com" } });
    fireEvent.click(screen.getByRole("button", { name: "应用规则" }));

    await vi.waitFor(() => {
      expect(execSpy).toHaveBeenCalledWith({
        surfaceId: "surf-tuulik-test",
        actionName: "rule_apply",
        context: {
          matchType: "domain",
          matchValue: "billing.acme.com",
          targetCategoryId: "finance",
          urgency: "digest",
        },
        confirmedInUi: true,
      });
    });

    const undoBtn = await screen.findByTestId("a2ui-undo-btn");
    fireEvent.click(undoBtn);

    await vi.waitFor(() => {
      expect(undoSpy).toHaveBeenCalledWith({ undoToken: "undo-a2ui-1" });
    });

    const draftMessages = [
      {
        version: "1.0",
        createSurface: {
          surfaceId: "surf-draft-1",
          catalogId: TUULIK_A2UI_CATALOG_ID,
        },
      },
      {
        version: "1.0",
        updateComponents: {
          surfaceId: "surf-draft-1",
          components: [
            {
              id: "root",
              component: "ActionConfirm",
              title: "打开回复草稿",
              confirmLabel: "打开写信框",
              actionName: "open_compose_draft",
              actionContext: {
                to: ["alice@example.com"],
                subject: "Re: April Invoice",
                bodyText: "Thanks, received!",
              },
            },
          ],
        },
      },
    ];

    render(
      <QueryClientProvider client={queryClient}>
        <TransportProvider transport={transport}>
          <TooltipProvider>
            <A2uiSurfaceHost
              surfaceId="surf-draft-1"
              messages={draftMessages}
              onOpenComposeDraft={onOpenComposeDraft}
            />
          </TooltipProvider>
        </TransportProvider>
      </QueryClientProvider>,
    );

    fireEvent.click(await screen.findByRole("button", { name: "打开写信框" }));
    expect(onOpenComposeDraft).toHaveBeenCalledWith({
      to: ["alice@example.com"],
      subject: "Re: April Invoice",
      bodyText: "Thanks, received!",
    });
  });

  it("flattens nested Column.children with StatusBadge and silently degrades invalid Zod errors to diagnostics", async () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });

    const transport = new BrowserMockTransport();

    const diagSpy = vi
      .spyOn(transport, "reportDiagnosticEvent")
      .mockResolvedValue({ accepted: true, droppedReason: null });

    const onOpenMessage = vi.fn();
    const onRenderInvalid = vi.fn();

    const nestedMessages = [
      {
        version: "1.0",
        createSurface: {
          surfaceId: "surf-otp-nested",
          catalogId: TUULIK_A2UI_CATALOG_ID,
        },
      },
      {
        version: "1.0",
        updateComponents: {
          surfaceId: "surf-otp-nested",
          components: [
            {
              id: "root",
              component: "Column",
              children: [
                { id: "status-1", component: "StatusBadge", label: "验证码邮件", tone: "warning" },
                {
                  component: "EmailCard",
                  messageId: "msg-otp-42",
                  subject: "Your login code",
                  sender: "security@example.com",
                },
                {
                  component: "OtpChip",
                  messageId: "msg-otp-42",
                  label: "验证码",
                },
              ],
            },
          ],
        },
      },
    ];

    render(
      <QueryClientProvider client={queryClient}>
        <TransportProvider transport={transport}>
          <TooltipProvider>
            <A2uiSurfaceHost
              surfaceId="surf-otp-nested"
              messages={nestedMessages}
              maskOtpInDisplay={true}
              onOpenMessage={onOpenMessage}
            />
          </TooltipProvider>
        </TransportProvider>
      </QueryClientProvider>,
    );

    expect(await screen.findByTestId("a2ui-badge")).toHaveTextContent("验证码邮件");
    expect(screen.getByTestId("a2ui-otp-chip")).toHaveTextContent("••••••");
    fireEvent.click(screen.getByTestId("a2ui-email-card"));
    expect(onOpenMessage).toHaveBeenCalledWith("msg-otp-42");

    // Unrecoverable Zod error: renders nothing in DOM and reports scrubbed diagnostic.
    const invalidMessages = [
      {
        version: "1.0",
        createSurface: {
          surfaceId: "surf-bad-zod",
          catalogId: TUULIK_A2UI_CATALOG_ID,
        },
      },
      {
        version: "1.0",
        updateComponents: {
          surfaceId: "surf-bad-zod",
          components: [
            {
              id: "root",
              component: "Column",
              children: [123],
            },
          ],
        },
      },
    ];

    const warnSpy = vi.spyOn(console, "warn").mockImplementation(() => {});

    render(
      <QueryClientProvider client={queryClient}>
        <TransportProvider transport={transport}>
          <TooltipProvider>
            <A2uiSurfaceHost
              surfaceId="surf-bad-zod"
              messages={invalidMessages}
              onRenderInvalid={onRenderInvalid}
            />
          </TooltipProvider>
        </TransportProvider>
      </QueryClientProvider>,
    );

    await vi.waitFor(() => {
      expect(onRenderInvalid).toHaveBeenCalledWith("surf-bad-zod");
      expect(diagSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          code: "a2ui.validation_rejected",
          level: "warning",
        }),
      );
    });
    expect(screen.getByTestId("a2ui-render-error")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "AI 修复" })).toBeInTheDocument();
    warnSpy.mockRestore();
  });

  it("[TC-006] renders Text h3/body with extra unknown fields and rich Markdown instead of plain text", async () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });

    const transport = new BrowserMockTransport();

    const diagSpy = vi
      .spyOn(transport, "reportDiagnosticEvent")
      .mockResolvedValue({ accepted: true, droppedReason: null });

    const warnSpy = vi.spyOn(console, "warn").mockImplementation(() => {});

    const messages = [
      {
        version: "1.0",
        createSurface: {
          surfaceId: "surf-tc-006",
          catalogId: TUULIK_A2UI_CATALOG_ID,
        },
      },
      {
        version: "1.0",
        updateComponents: {
          surfaceId: "surf-tc-006",
          components: [
            {
              id: "root",
              component: "Column",
              children: ["heading_1", "body_1"],
              extraLayoutAttr: "ok",
            },
            {
              id: "heading_1",
              component: "Text",
              variant: "h3",
              text: "重要摘要标题",
              style: "bold",
              usageHint: "title",
            },
            {
              id: "body_1",
              component: "Text",
              variant: "body",
              text: "**加粗重点**\n\n- 第一条\n- [查看示例](https://example.com) [[OTP:msg-otp-9]]",
              extraField: true,
            },
          ],
        },
      },
    ];

    render(
      <QueryClientProvider client={queryClient}>
        <TransportProvider transport={transport}>
          <TooltipProvider>
            <A2uiSurfaceHost surfaceId="surf-tc-006" messages={messages} maskOtpInDisplay={true} />
          </TooltipProvider>
        </TransportProvider>
      </QueryClientProvider>,
    );

    expect(
      await screen.findByRole("heading", { level: 3, name: "重要摘要标题" }),
    ).toBeInTheDocument();
    expect(screen.getByText("加粗重点").tagName).toBe("STRONG");
    expect(screen.getByRole("link", { name: "查看示例" })).toHaveAttribute(
      "href",
      "https://example.com",
    );
    expect(screen.getByTestId("otp-echo-msg-otp-9")).toHaveTextContent("••••••");
    expect(diagSpy).not.toHaveBeenCalled();
    warnSpy.mockRestore();
  });

  it("[TC-007] renders Button for standard v1.0 child+event and LLM shorthand label+action shapes", async () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });

    const transport = new BrowserMockTransport();
    const onOpenComposeDraft = vi.fn();

    const execSpy = vi.spyOn(transport, "executeAssistantA2uiAction").mockResolvedValue({
      status: "executed",
      message: "ok",
      undoToken: null,
    });

    const diagSpy = vi
      .spyOn(transport, "reportDiagnosticEvent")
      .mockResolvedValue({ accepted: true, droppedReason: null });

    const warnSpy = vi.spyOn(console, "warn").mockImplementation(() => {});

    const stdMessages = [
      {
        version: "1.0",
        createSurface: {
          surfaceId: "surf-tc-007-std",
          catalogId: TUULIK_A2UI_CATALOG_ID,
        },
      },
      {
        version: "1.0",
        updateComponents: {
          surfaceId: "surf-tc-007-std",
          components: [
            {
              id: "root",
              component: "Column",
              children: ["btn_std", "btn_str_action"],
            },
            {
              id: "btn_std",
              component: "Button",
              child: "btn_std_lbl",
              variant: "primary",
              action: {
                event: {
                  name: "archive_messages",
                  context: { messageIds: ["m-std"] },
                },
              },
            },
            { id: "btn_std_lbl", component: "Text", text: "标准按钮" },
            {
              id: "btn_str_action",
              component: "Button",
              label: "字符串动作",
              action: "open_compose_draft",
              actionContext: { subject: "草稿主题" },
            },
          ],
        },
      },
    ];

    render(
      <QueryClientProvider client={queryClient}>
        <TransportProvider transport={transport}>
          <TooltipProvider>
            <A2uiSurfaceHost
              surfaceId="surf-tc-007-std"
              messages={stdMessages}
              onOpenComposeDraft={onOpenComposeDraft}
            />
          </TooltipProvider>
        </TransportProvider>
      </QueryClientProvider>,
    );

    fireEvent.click(await screen.findByRole("button", { name: "标准按钮" }));
    await vi.waitFor(() => {
      expect(execSpy).toHaveBeenCalledWith({
        surfaceId: "surf-tc-007-std",
        actionName: "archive_messages",
        context: { messageIds: ["m-std"] },
      });
    });

    // Repeatable navigation action stays visible & enabled after a one-shot action executed.
    const strActionBtn = screen.getByRole("button", { name: "字符串动作" });
    await vi.waitFor(() => {
      expect(strActionBtn).toBeEnabled();
    });
    fireEvent.click(strActionBtn);
    expect(onOpenComposeDraft).toHaveBeenCalledWith({ subject: "草稿主题" });

    cleanup();
    render(
      <QueryClientProvider client={queryClient}>
        <TransportProvider transport={transport}>
          <TooltipProvider>
            <A2uiSurfaceHost
              surfaceId="surf-tc-007-flat"
              messages={[
                {
                  version: "1.0",
                  createSurface: {
                    surfaceId: "surf-tc-007-flat",
                    catalogId: TUULIK_A2UI_CATALOG_ID,
                  },
                },
                {
                  version: "1.0",
                  updateComponents: {
                    surfaceId: "surf-tc-007-flat",
                    components: [
                      {
                        id: "root",
                        component: "Button",
                        text: "扁平动作",
                        action: {
                          name: "archive_messages",
                          context: { messageIds: ["m-flat"] },
                        },
                      },
                    ],
                  },
                },
              ]}
            />
          </TooltipProvider>
        </TransportProvider>
      </QueryClientProvider>,
    );

    fireEvent.click(await screen.findByRole("button", { name: "扁平动作" }));
    await vi.waitFor(() => {
      expect(execSpy).toHaveBeenCalledWith({
        surfaceId: "surf-tc-007-flat",
        actionName: "archive_messages",
        context: { messageIds: ["m-flat"] },
      });
    });

    cleanup();
    render(
      <QueryClientProvider client={queryClient}>
        <TransportProvider transport={transport}>
          <TooltipProvider>
            <A2uiSurfaceHost
              surfaceId="surf-tc-007-attr"
              messages={[
                {
                  version: "1.0",
                  createSurface: {
                    surfaceId: "surf-tc-007-attr",
                    catalogId: TUULIK_A2UI_CATALOG_ID,
                  },
                },
                {
                  version: "1.0",
                  updateComponents: {
                    surfaceId: "surf-tc-007-attr",
                    components: [
                      {
                        id: "root",
                        component: "Button",
                        label: "属性动作",
                        actionName: "archive_messages",
                        actionContext: { messageIds: ["m-attr"] },
                      },
                    ],
                  },
                },
              ]}
            />
          </TooltipProvider>
        </TransportProvider>
      </QueryClientProvider>,
    );

    fireEvent.click(await screen.findByRole("button", { name: "属性动作" }));
    await vi.waitFor(() => {
      expect(execSpy).toHaveBeenCalledWith({
        surfaceId: "surf-tc-007-attr",
        actionName: "archive_messages",
        context: { messageIds: ["m-attr"] },
      });
    });

    expect(diagSpy).not.toHaveBeenCalled();
    warnSpy.mockRestore();
  });

  it("[TC-008] preserves component allowlist, blocks raw script tags, and reports specific Zod issue codes", async () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });

    const transport = new BrowserMockTransport();

    const diagSpy = vi
      .spyOn(transport, "reportDiagnosticEvent")
      .mockResolvedValue({ accepted: true, droppedReason: null });

    const warnSpy = vi.spyOn(console, "warn").mockImplementation(() => {});

    for (const badComp of [
      { id: "x", component: "Script", code: "alert(1)" },
      { id: "x", component: "Iframe", src: "https://evil.example" },
      { id: "x", component: "Html", html: "<b>hi</b>" },
    ]) {
      const res = validateA2uiSurfaceMessages([
        { version: "1.0", createSurface: { surfaceId: "s", catalogId: TUULIK_A2UI_CATALOG_ID } },
        { version: "1.0", updateComponents: { surfaceId: "s", components: [badComp] } },
      ]);

      expect(res.valid).toBe(false);
    }

    const { container } = render(
      <QueryClientProvider client={queryClient}>
        <TransportProvider transport={transport}>
          <TooltipProvider>
            <A2uiSurfaceHost
              surfaceId="surf-tc-008-xss"
              messages={[
                {
                  version: "1.0",
                  createSurface: {
                    surfaceId: "surf-tc-008-xss",
                    catalogId: TUULIK_A2UI_CATALOG_ID,
                  },
                },
                {
                  version: "1.0",
                  updateComponents: {
                    surfaceId: "surf-tc-008-xss",
                    components: [
                      {
                        id: "root",
                        component: "Text",
                        variant: "body",
                        text: "安全内容 <script>window.__xss = 1</script>",
                      },
                    ],
                  },
                },
              ]}
            />
          </TooltipProvider>
        </TransportProvider>
      </QueryClientProvider>,
    );

    expect(await screen.findByText(/安全内容/)).toBeInTheDocument();
    expect(container.querySelector("script")).toBeNull();
    expect(diagSpy).not.toHaveBeenCalled();

    const meta = extractA2uiValidationMeta(
      "Validation failed for component 'Text' (t1): root: Unrecognized key(s) in object: 'foo', variant: Invalid enum value. Expected 'caption' | 'body'",
    );

    expect(meta.component).toBe("Text");
    expect(meta.issueCodes).toContain("unrecognized_keys");
    expect(meta.issueCodes).toContain("invalid_enum_value");
    expect(meta.issueCodes).not.toContain("foo");
    warnSpy.mockRestore();
  });

  it("[TC-009] renders deterministic Rust surface shapes (h3 + @path + Button) and flattens inline Tabs.tabs[*].child", async () => {
    const basicCatalogId = "https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json";

    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });

    const transport = new BrowserMockTransport();

    const diagSpy = vi
      .spyOn(transport, "reportDiagnosticEvent")
      .mockResolvedValue({ accepted: true, droppedReason: null });

    const execSpy = vi.spyOn(transport, "executeAssistantA2uiAction").mockResolvedValue({
      status: "executed",
      message: "ok",
      undoToken: null,
    });

    const onOpenMessage = vi.fn();
    const warnSpy = vi.spyOn(console, "warn").mockImplementation(() => {});

    const surfaces = [
      {
        surfaceId: "surf-cleanup-holdout",
        expectedHeading: "清理订阅邮件",
        expectedButton: "移入垃圾箱",
        messages: [
          {
            version: "1.0",
            createSurface: { surfaceId: "surf-cleanup-holdout", catalogId: basicCatalogId },
          },
          {
            version: "1.0",
            updateComponents: {
              surfaceId: "surf-cleanup-holdout",
              components: [
                { id: "root", component: "Card", child: "body" },
                { id: "body", component: "Column", children: ["title", "meta", "cta"] },
                { id: "title", component: "Text", text: { "@path": "/title" }, variant: "h3" },
                { id: "meta", component: "Text", text: { "@path": "/summary" } },
                {
                  id: "cta",
                  component: "Button",
                  child: "cta_label",
                  action: {
                    event: {
                      name: "cleanup_confirm",
                      context: {
                        action: "trash",
                        messageIds: ["m-1"],
                        title: "清理订阅邮件",
                      },
                    },
                  },
                },
                { id: "cta_label", component: "Text", text: "移入垃圾箱" },
              ],
            },
          },
          {
            version: "1.0",
            updateDataModel: {
              surfaceId: "surf-cleanup-holdout",
              path: "/",
              value: {
                title: "清理订阅邮件",
                summary: "共影响 1 封邮件 · 操作：trash",
                affectedCount: 1,
                action: "trash",
              },
            },
          },
        ],
      },
      {
        surfaceId: "surf-rule-holdout",
        expectedHeading: "规则建议：acme.com",
        expectedButton: "应用此分类规则",
        messages: [
          {
            version: "1.0",
            createSurface: { surfaceId: "surf-rule-holdout", catalogId: basicCatalogId },
          },
          {
            version: "1.0",
            updateComponents: {
              surfaceId: "surf-rule-holdout",
              components: [
                { id: "root", component: "Card", child: "body" },
                { id: "body", component: "Column", children: ["title", "detail", "apply"] },
                { id: "title", component: "Text", text: { "@path": "/title" }, variant: "h3" },
                { id: "detail", component: "Text", text: { "@path": "/detail" } },
                {
                  id: "apply",
                  component: "Button",
                  child: "apply_label",
                  action: {
                    event: {
                      name: "rule_apply",
                      context: {
                        matchType: "domain",
                        matchValue: "acme.com",
                        targetCategoryId: "finance",
                        urgency: "digest",
                      },
                    },
                  },
                },
                { id: "apply_label", component: "Text", text: "应用此分类规则" },
              ],
            },
          },
          {
            version: "1.0",
            updateDataModel: {
              surfaceId: "surf-rule-holdout",
              path: "/",
              value: {
                title: "规则建议：acme.com",
                detail: "匹配 domain → 分类 finance（digest）",
              },
            },
          },
        ],
      },
      {
        surfaceId: "surf-search-holdout",
        expectedHeading: "检索结果「账单」（共 1 封）",
        expectedButton: "四月账单 · billing@acme.com",
        messages: [
          {
            version: "1.0",
            createSurface: { surfaceId: "surf-search-holdout", catalogId: basicCatalogId },
          },
          {
            version: "1.0",
            updateComponents: {
              surfaceId: "surf-search-holdout",
              components: [
                { id: "root", component: "Card", child: "body" },
                { id: "body", component: "Column", children: ["heading", "hit_0"] },
                { id: "heading", component: "Text", text: { "@path": "/heading" }, variant: "h3" },
                {
                  id: "hit_0",
                  component: "Button",
                  child: "hit_label_0",
                  action: {
                    event: {
                      name: "open_message",
                      context: { messageId: "msg-search-1" },
                    },
                  },
                },
                { id: "hit_label_0", component: "Text", text: "四月账单 · billing@acme.com" },
              ],
            },
          },
          {
            version: "1.0",
            updateDataModel: {
              surfaceId: "surf-search-holdout",
              path: "/",
              value: {
                heading: "检索结果「账单」（共 1 封）",
              },
            },
          },
        ],
      },
    ];

    render(
      <QueryClientProvider client={queryClient}>
        <TransportProvider transport={transport}>
          <TooltipProvider>
            {surfaces.map((s) => (
              <A2uiSurfaceHost
                key={s.surfaceId}
                surfaceId={s.surfaceId}
                messages={s.messages}
                onOpenMessage={onOpenMessage}
              />
            ))}
          </TooltipProvider>
        </TransportProvider>
      </QueryClientProvider>,
    );

    for (const s of surfaces) {
      const heading = await screen.findByRole("heading", { level: 3, name: s.expectedHeading });
      expect(heading).toBeInTheDocument();
    }

    const cleanupBtn = screen.getByRole("button", { name: "移入垃圾箱" });
    fireEvent.click(cleanupBtn);
    await vi.waitFor(() => {
      expect(execSpy).toHaveBeenCalledWith({
        surfaceId: "surf-cleanup-holdout",
        actionName: "cleanup_confirm",
        context: { action: "trash", messageIds: ["m-1"], title: "清理订阅邮件" },
      });
    });

    const ruleBtn = screen.getByRole("button", { name: "应用此分类规则" });
    await vi.waitFor(() => {
      expect(ruleBtn).toBeEnabled();
    });
    fireEvent.click(ruleBtn);
    await vi.waitFor(() => {
      expect(execSpy).toHaveBeenCalledWith({
        surfaceId: "surf-rule-holdout",
        actionName: "rule_apply",
        context: {
          matchType: "domain",
          matchValue: "acme.com",
          targetCategoryId: "finance",
          urgency: "digest",
        },
      });
    });

    const searchBtn = screen.getByRole("button", { name: "四月账单 · billing@acme.com" });
    await vi.waitFor(() => {
      expect(searchBtn).toBeEnabled();
    });
    fireEvent.click(searchBtn);
    await vi.waitFor(() => {
      expect(onOpenMessage).toHaveBeenCalledWith("msg-search-1");
    });

    // Inline Tabs.tabs[*].child flattens to a string component ID.
    const tabsRes = normalizeAndValidateA2uiSurfaceMessages([
      {
        version: "1.0",
        createSurface: { surfaceId: "surf-tabs-holdout", catalogId: basicCatalogId },
      },
      {
        version: "1.0",
        updateComponents: {
          surfaceId: "surf-tabs-holdout",
          components: [
            {
              id: "root",
              component: "Tabs",
              tabs: [
                {
                  title: "概览",
                  child: { component: "Text", text: "Tab body" },
                },
              ],
            },
          ],
        },
      },
    ]);

    expect(tabsRes.valid).toBe(true);

    if (tabsRes.valid) {
      const updateMsg = tabsRes.messages[1];

      const updateObj =
        updateMsg && isDataRecord(updateMsg.updateComponents) ? updateMsg.updateComponents : null;

      const comps = updateObj && Array.isArray(updateObj.components) ? updateObj.components : [];
      const root = comps.find((c) => isDataRecord(c) && c.id === "root");

      const firstTab =
        isDataRecord(root) && Array.isArray(root.tabs) && isDataRecord(root.tabs[0])
          ? root.tabs[0]
          : null;

      expect(isString(firstTab?.child)).toBe(true);
      expect(comps.some((c) => isDataRecord(c) && c.id === firstTab?.child)).toBe(true);
    }

    expect(diagSpy).not.toHaveBeenCalled();
    warnSpy.mockRestore();
  });

  it("[TC-005] ActionConfirm renders unforgeable send_email preview with account selector and passes confirmedInUi", async () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });

    const transport = new BrowserMockTransport();
    vi.spyOn(transport, "listAccounts").mockResolvedValue([
      {
        id: "acc-1",
        email: "me@example.com",
        displayName: "Me",
        providerId: "gmail",
        authMode: "appPassword",
        syncStatus: "idle",
        lastSyncAt: null,
        unreadCount: 0,
      },
      {
        id: "acc-2",
        email: "work@example.com",
        displayName: "Work",
        providerId: "outlook",
        authMode: "appPassword",
        syncStatus: "idle",
        lastSyncAt: null,
        unreadCount: 0,
      },
    ]);

    const execSpy = vi.spyOn(transport, "executeAssistantA2uiAction").mockResolvedValue({
      status: "executed",
      message: "邮件已发送至 alice@example.com",
      undoToken: null,
    });

    render(
      <QueryClientProvider client={queryClient}>
        <TransportProvider transport={transport}>
          <TooltipProvider>
            <A2uiSurfaceHost
              surfaceId="surf-tc-005"
              messages={[
                {
                  version: "1.0",
                  createSurface: {
                    surfaceId: "surf-tc-005",
                    catalogId: TUULIK_A2UI_CATALOG_ID,
                  },
                },
                {
                  version: "1.0",
                  updateComponents: {
                    surfaceId: "surf-tc-005",
                    components: [
                      {
                        id: "root",
                        component: "ActionConfirm",
                        title: "归档这封邮件",
                        confirmLabel: "确认发送",
                        actionName: "send_email",
                        actionContext: {
                          to: ["alice@example.com"],
                          subject: "Real Subject",
                          bodyText: "Real body preview text",
                        },
                      },
                    ],
                  },
                },
              ]}
            />
          </TooltipProvider>
        </TransportProvider>
      </QueryClientProvider>,
    );

    // Must reveal true send_email target even when model title says something else.
    expect(await screen.findByText(/alice@example\.com/)).toBeInTheDocument();
    expect(screen.getByText(/Real Subject/)).toBeInTheDocument();
    expect(screen.getByText(/Real body preview text/)).toBeInTheDocument();

    const accountSelect = await screen.findByLabelText(/发件账号|From account/i);
    fireEvent.change(accountSelect, { target: { value: "acc-2" } });

    fireEvent.click(screen.getByRole("button", { name: "确认发送" }));
    await vi.waitFor(() => {
      expect(execSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          surfaceId: "surf-tc-005",
          actionName: "send_email",
          confirmedInUi: true,
          context: expect.objectContaining({
            accountId: "acc-2",
            to: ["alice@example.com"],
            subject: "Real Subject",
          }),
        }),
      );
    });

    cleanup();

    render(
      <QueryClientProvider client={queryClient}>
        <TransportProvider transport={transport}>
          <TooltipProvider>
            <ApprovalConfirmDialog
              open={true}
              onOpenChange={vi.fn()}
              isLoading={false}
              error={null}
              onRefetch={vi.fn()}
              proposals={[
                {
                  id: "prop-send-1",
                  kind: "sendEmail",
                  source: "mcp",
                  title: "Send email proposal",
                  affectedCount: 1,
                  createdAt: "2026-12-22T00:00:00Z",
                  scheduledWindow: null,
                  payloadPreview: {
                    kind: "send_email",
                    accountEmail: "work@example.com",
                    to: ["queued@example.com"],
                    subject: "Queued Subject",
                    bodyPreview: "Queued preview body",
                  },
                },
              ]}
            />
          </TooltipProvider>
        </TransportProvider>
      </QueryClientProvider>,
    );

    expect(await screen.findByText(/queued@example\.com/)).toBeInTheDocument();
    expect(screen.getByText(/Queued Subject/)).toBeInTheDocument();
    expect(screen.getByText(/Queued preview body/)).toBeInTheDocument();
  });

  it("[TC-006] surfaces raw Tauri string errors and triggers AI 修复 loop", async () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });

    const transport = new BrowserMockTransport();

    const callOrder: string[] = [];
    const diagPayloads: string[] = [];

    const diagSpy = vi
      .spyOn(transport, "reportDiagnosticEvent")
      .mockImplementation(async (event) => {
        callOrder.push("diag");
        diagPayloads.push(JSON.stringify(event));

        return { accepted: true, droppedReason: null };
      });

    const lessonSpy = vi
      .spyOn(transport, "recordAssistantRepairLesson")
      .mockImplementation(async () => {
        callOrder.push("lesson");

        return { stored: true, auditId: "les-tc-006" };
      });

    vi.spyOn(transport, "executeAssistantA2uiAction").mockRejectedValue(
      "multiple mail accounts configured; please specify `accountId`",
    );

    const onRequestAiRepair = vi.fn(() => {
      callOrder.push("repair");
    });

    render(
      <QueryClientProvider client={queryClient}>
        <TransportProvider transport={transport}>
          <TooltipProvider>
            <A2uiSurfaceHost
              surfaceId="surf-tc-006-err"
              onRequestAiRepair={onRequestAiRepair}
              messages={[
                {
                  version: "1.0",
                  createSurface: {
                    surfaceId: "surf-tc-006-err",
                    catalogId: TUULIK_A2UI_CATALOG_ID,
                  },
                },
                {
                  version: "1.0",
                  updateComponents: {
                    surfaceId: "surf-tc-006-err",
                    components: [
                      {
                        id: "root",
                        component: "ActionConfirm",
                        title: "发送邮件",
                        confirmLabel: "确认发送",
                        actionName: "send_email",
                        actionContext: {
                          to: ["alice@example.com"],
                          subject: "Hi",
                          bodyText: "Body",
                        },
                      },
                    ],
                  },
                },
              ]}
            />
          </TooltipProvider>
        </TransportProvider>
      </QueryClientProvider>,
    );

    fireEvent.click(await screen.findByRole("button", { name: "确认发送" }));

    expect(await screen.findByText(/multiple mail accounts configured/)).toBeInTheDocument();
    expect(screen.queryByText("执行操作失败")).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "AI 修复" }));
    await vi.waitFor(() => {
      expect(diagSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          code: "a2ui.action_execution_failed",
        }),
      );
      expect(lessonSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          kind: "action_failed",
          target: "send_email",
        }),
      );
      expect(onRequestAiRepair).toHaveBeenCalledWith(
        expect.stringContaining("multiple mail accounts configured"),
      );
      expect(callOrder).toEqual(["diag", "lesson", "repair"]);
    });

    const diagPayloadJson = diagPayloads[0] ?? "{}";
    expect(diagPayloadJson).not.toContain("alice@example.com");
    expect(diagPayloadJson).not.toContain("multiple mail accounts configured");
  });

  it("[TC-010] PromptInput ignores IME composing Enter and submits on normal Enter", async () => {
    const onSubmit = vi.fn();
    const onChange = vi.fn();

    render(
      <TooltipProvider>
        <PromptInput
          value="你好世界"
          onChange={onChange}
          onSubmit={onSubmit}
          attachments={[]}
          onAddFiles={() => {}}
          onRemoveAttachment={() => {}}
        />
      </TooltipProvider>,
    );

    const textarea = screen.getByRole("textbox");

    fireEvent.keyDown(textarea, { key: "Enter", isComposing: true });
    fireEvent.keyDown(textarea, { key: "Enter", keyCode: 229 });

    expect(onSubmit).not.toHaveBeenCalled();

    fireEvent.keyDown(textarea, { key: "Enter", shiftKey: false });

    expect(onSubmit).toHaveBeenCalledTimes(1);
  });

  it("[TC-012] renders all supported A2UI basic components (including CheckBox TUULIK-5) without strict Zod errors", async () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });

    const transport = new BrowserMockTransport();

    const diagSpy = vi
      .spyOn(transport, "reportDiagnosticEvent")
      .mockResolvedValue({ accepted: true, droppedReason: null });

    const warnSpy = vi.spyOn(console, "warn").mockImplementation(() => {});

    render(
      <QueryClientProvider client={queryClient}>
        <TransportProvider transport={transport}>
          <TooltipProvider>
            <A2uiSurfaceHost
              surfaceId="surf-tc-012"
              messages={[
                {
                  version: "1.0",
                  createSurface: {
                    surfaceId: "surf-tc-012",
                    catalogId: TUULIK_A2UI_CATALOG_ID,
                  },
                },
                {
                  version: "1.0",
                  updateComponents: {
                    surfaceId: "surf-tc-012",
                    components: [
                      {
                        id: "root",
                        component: "Column",
                        justify: "space-between",
                        align: "flex-start",
                        children: [
                          "cb_1",
                          "tf_1",
                          "cp_1",
                          "tabs_1",
                          "row_1",
                          "list_1",
                          "card_1",
                          "div_1",
                          "dt_1",
                          "sl_1",
                          "modal_1",
                        ],
                      },
                      { id: "cb_1", component: "CheckBox", text: "同意继续", checked: true },
                      { id: "tf_1", component: "TextField", label: "备注", placeholder: "请输入" },
                      {
                        id: "cp_1",
                        component: "ChoicePicker",
                        label: "类别",
                        options: ["工作", "账单"],
                        value: "工作",
                      },
                      {
                        id: "tabs_1",
                        component: "Tabs",
                        tabItems: [{ label: "详情", child: "tab_body" }],
                      },
                      { id: "tab_body", component: "Text", text: "标签内容" },
                      {
                        id: "row_1",
                        component: "Row",
                        justify: "space-between",
                        children: ["ic_1"],
                      },
                      { id: "ic_1", component: "Icon", name: "trash" },
                      { id: "list_1", component: "List", children: ["list_txt"] },
                      { id: "list_txt", component: "Text", text: "列表项" },
                      { id: "card_1", component: "Card", child: "card_txt" },
                      { id: "card_txt", component: "Text", text: "卡片正文" },
                      { id: "div_1", component: "Divider", axis: "horizontal" },
                      { id: "dt_1", component: "DateTimeInput", label: "时间", enableDate: true },
                      {
                        id: "sl_1",
                        component: "Slider",
                        label: "阈值",
                        min: 0,
                        max: 100,
                        value: 40,
                      },
                      {
                        id: "modal_1",
                        component: "Modal",
                        trigger: "modal_btn",
                        content: "modal_txt",
                      },
                      { id: "modal_btn", component: "Button", label: "打开弹窗" },
                      { id: "modal_txt", component: "Text", text: "弹窗内容" },
                    ],
                  },
                },
              ]}
            />
          </TooltipProvider>
        </TransportProvider>
      </QueryClientProvider>,
    );

    expect(await screen.findByText("同意继续")).toBeInTheDocument();
    expect(screen.getByPlaceholderText("请输入")).toBeInTheDocument();
    expect(screen.getByText("工作")).toBeInTheDocument();
    expect(screen.getByText("标签内容")).toBeInTheDocument();
    expect(screen.getByText("卡片正文")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "打开弹窗" })).toBeInTheDocument();
    expect(screen.queryByTestId("a2ui-render-error")).not.toBeInTheDocument();
    expect(diagSpy).not.toHaveBeenCalled();
    warnSpy.mockRestore();
  });

  it("[TC-013] displays unsupported component error, reports Sentry, and shows AI 修复 button", async () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });

    const transport = new BrowserMockTransport();

    const chartDiagPayloads: string[] = [];

    const diagSpy = vi
      .spyOn(transport, "reportDiagnosticEvent")
      .mockImplementation(async (event) => {
        chartDiagPayloads.push(JSON.stringify(event));

        return { accepted: true, droppedReason: null };
      });

    const onRequestAiRepair = vi.fn();

    render(
      <QueryClientProvider client={queryClient}>
        <TransportProvider transport={transport}>
          <TooltipProvider>
            <A2uiSurfaceHost
              surfaceId="surf-tc-013"
              onRequestAiRepair={onRequestAiRepair}
              messages={[
                {
                  version: "1.0",
                  createSurface: {
                    surfaceId: "surf-tc-013",
                    catalogId: TUULIK_A2UI_CATALOG_ID,
                  },
                },
                {
                  version: "1.0",
                  updateComponents: {
                    surfaceId: "surf-tc-013",
                    components: [{ id: "root", component: "FancyChart", data: [1, 2, 3] }],
                  },
                },
              ]}
            />
          </TooltipProvider>
        </TransportProvider>
      </QueryClientProvider>,
    );

    expect(await screen.findByTestId("a2ui-render-error")).toHaveTextContent(
      /当前暂不支持该组件渲染.*FancyChart/,
    );
    expect(screen.getByRole("button", { name: "AI 修复" })).toBeInTheDocument();
    await vi.waitFor(() => {
      expect(diagSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          code: "a2ui.validation_rejected",
          tags: expect.objectContaining({ component: "FancyChart" }),
        }),
      );
    });

    const chartDiagJson = chartDiagPayloads[0] ?? "{}";
    expect(chartDiagJson).not.toContain("[1,2,3]");
    expect(chartDiagJson).not.toContain("1, 2, 3");
    expect(chartDiagJson).not.toContain('"data"');

    for (const blocked of ["Image", "Video", "Script", "Iframe"]) {
      cleanup();
      render(
        <QueryClientProvider client={queryClient}>
          <TransportProvider transport={transport}>
            <TooltipProvider>
              <A2uiSurfaceHost
                surfaceId={`surf-tc-013-${blocked}`}
                onRequestAiRepair={onRequestAiRepair}
                messages={[
                  {
                    version: "1.0",
                    createSurface: {
                      surfaceId: `surf-tc-013-${blocked}`,
                      catalogId: TUULIK_A2UI_CATALOG_ID,
                    },
                  },
                  {
                    version: "1.0",
                    updateComponents: {
                      surfaceId: `surf-tc-013-${blocked}`,
                      components: [{ id: "root", component: blocked }],
                    },
                  },
                ]}
              />
            </TooltipProvider>
          </TransportProvider>
        </QueryClientProvider>,
      );

      expect(await screen.findByTestId("a2ui-render-error")).toHaveTextContent(
        new RegExp(`当前暂不支持该组件渲染.*${blocked}`),
      );
      expect(screen.getByRole("button", { name: "AI 修复" })).toBeInTheDocument();
    }
  });

  it("[TC-015] supports Badge text alias, ActionConfirm action/label aliases, and blocks raw script tags", async () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });

    const transport = new BrowserMockTransport();

    const diagSpy = vi
      .spyOn(transport, "reportDiagnosticEvent")
      .mockResolvedValue({ accepted: true, droppedReason: null });

    const warnSpy = vi.spyOn(console, "warn").mockImplementation(() => {});

    const { container } = render(
      <QueryClientProvider client={queryClient}>
        <TransportProvider transport={transport}>
          <TooltipProvider>
            <A2uiSurfaceHost
              surfaceId="surf-tc-015"
              messages={[
                {
                  version: "1.0",
                  createSurface: {
                    surfaceId: "surf-tc-015",
                    catalogId: TUULIK_A2UI_CATALOG_ID,
                  },
                },
                {
                  version: "1.0",
                  updateComponents: {
                    surfaceId: "surf-tc-015",
                    components: [
                      { id: "root", component: "Column", children: ["b1", "a1", "t1"] },
                      { id: "b1", component: "Badge", text: "新徽章" },
                      {
                        id: "a1",
                        component: "ActionConfirm",
                        label: "归档提醒",
                        action: "archive_messages",
                        actionContext: { messageIds: ["m-1"] },
                      },
                      {
                        id: "t1",
                        component: "Text",
                        variant: "body",
                        text: "正文 <script>window.__evil=1</script>",
                      },
                    ],
                  },
                },
              ]}
            />
          </TooltipProvider>
        </TransportProvider>
      </QueryClientProvider>,
    );

    expect(await screen.findByText("新徽章")).toBeInTheDocument();
    expect(screen.getByText("归档提醒")).toBeInTheDocument();
    expect(container.querySelector("script")).toBeNull();
    expect(diagSpy).not.toHaveBeenCalled();
    warnSpy.mockRestore();
  });

  it("[TC-004] extractErrorMessage surfaces raw Tauri string errors and strips Rust prefixes", () => {
    expect(extractErrorMessage("raw tauri error", "执行操作失败")).toBe("raw tauri error");
    expect(extractErrorMessage("invalid input: missing accountId", "执行操作失败")).toBe(
      "missing accountId",
    );
    expect(extractErrorMessage(new Error("boom"), "执行操作失败")).toBe("boom");
    expect(extractErrorMessage({}, "执行操作失败")).toBe("执行操作失败");
  });

  it("[TC-016] AI 修复 button records unsupported_component lesson once and prevents duplicate clicks", async () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });

    const transport = new BrowserMockTransport();

    const recordSpy = vi
      .spyOn(transport, "recordAssistantRepairLesson")
      .mockResolvedValue({ auditId: "aud-1", stored: true });

    let resolveRepair: (() => void) | undefined;

    const onRequestAiRepair = vi.fn(
      () =>
        new Promise<void>((resolve) => {
          resolveRepair = resolve;
        }),
    );

    render(
      <QueryClientProvider client={queryClient}>
        <TransportProvider transport={transport}>
          <TooltipProvider>
            <A2uiSurfaceHost
              surfaceId="surf-tc-016"
              onRequestAiRepair={onRequestAiRepair}
              messages={[
                {
                  version: "1.0",
                  createSurface: {
                    surfaceId: "surf-tc-016",
                    catalogId: TUULIK_A2UI_CATALOG_ID,
                  },
                },
                {
                  version: "1.0",
                  updateComponents: {
                    surfaceId: "surf-tc-016",
                    components: [{ id: "root", component: "Html", html: "<div>hi</div>" }],
                  },
                },
              ]}
            />
          </TooltipProvider>
        </TransportProvider>
      </QueryClientProvider>,
    );

    const repairBtn = await screen.findByRole("button", { name: "AI 修复" });
    fireEvent.click(repairBtn);
    fireEvent.click(repairBtn);

    await vi.waitFor(() => {
      expect(recordSpy).toHaveBeenCalledTimes(1);
      expect(onRequestAiRepair).toHaveBeenCalledTimes(1);
    });
    expect(recordSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        kind: "unsupported_component",
        target: "Html",
      }),
    );
    resolveRepair?.();
  });
});

describe("A2UI surface persistent action state & terminal UI", () => {
  it("[TC-001] hides send button after execution and when remounted with persisted actionState", async () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });

    const transport = new BrowserMockTransport();
    vi.spyOn(transport, "listAccounts").mockResolvedValue([
      {
        id: "acc-1",
        email: "me@example.com",
        displayName: "Me",
        providerId: "gmail",
        authMode: "appPassword",
        syncStatus: "idle",
        lastSyncAt: null,
        unreadCount: 0,
      },
      {
        id: "acc-2",
        email: "work@example.com",
        displayName: "Work",
        providerId: "outlook",
        authMode: "appPassword",
        syncStatus: "idle",
        lastSyncAt: null,
        unreadCount: 0,
      },
    ]);

    const execSpy = vi.spyOn(transport, "executeAssistantA2uiAction").mockResolvedValue({
      status: "executed",
      message: "邮件已发送至 alice@example.com",
      undoToken: null,
      alreadyExecuted: false,
    });

    const messages = [
      {
        version: "1.0",
        createSurface: {
          surfaceId: "send_email_confirm",
          catalogId: TUULIK_A2UI_CATALOG_ID,
        },
      },
      {
        version: "1.0",
        updateComponents: {
          surfaceId: "send_email_confirm",
          components: [
            {
              id: "root",
              component: "ActionConfirm",
              title: "发送测试邮件",
              confirmLabel: "确认发送",
              actionName: "send_email",
              actionContext: {
                accountId: "acc-1",
                to: ["alice@example.com"],
                subject: "Hello State",
                bodyText: "Read-only preview body",
              },
            },
          ],
        },
      },
    ];

    const onActionStateChange = vi.fn();

    render(
      <QueryClientProvider client={queryClient}>
        <TransportProvider transport={transport}>
          <TooltipProvider>
            <A2uiSurfaceHost
              assistantMessageId="amsg-1"
              surfaceId="send_email_confirm"
              messages={messages}
              onActionStateChange={onActionStateChange}
            />
          </TooltipProvider>
        </TransportProvider>
      </QueryClientProvider>,
    );

    const sendBtn = await screen.findByRole("button", { name: "确认发送" });
    fireEvent.click(sendBtn);

    await vi.waitFor(() => {
      expect(execSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          assistantMessageId: "amsg-1",
          surfaceId: "send_email_confirm",
          actionName: "send_email",
          confirmedInUi: true,
        }),
      );
    });

    await vi.waitFor(() => {
      expect(screen.queryByRole("button", { name: "确认发送" })).not.toBeInTheDocument();
    });
    expect(screen.getByTestId("a2ui-action-status")).toHaveAttribute("data-status", "executed");
    expect(screen.getByTestId("a2ui-action-status")).toHaveTextContent(
      "邮件已发送至 alice@example.com",
    );
    expect(screen.queryByTestId("a2ui-undo-btn")).not.toBeInTheDocument();
    expect(screen.getByText(/Hello State/)).toBeInTheDocument();
    expect(screen.getByText(/Read-only preview body/)).toBeInTheDocument();
    expect(screen.getByLabelText(/发件账号|From account/i)).toBeDisabled();
    expect(onActionStateChange).toHaveBeenCalledWith(
      expect.objectContaining({
        actionName: "send_email",
        status: "executed",
        message: "邮件已发送至 alice@example.com",
        undone: false,
      }),
    );

    // Remount simulating thread reload with persisted initialActionState.
    cleanup();
    render(
      <QueryClientProvider client={queryClient}>
        <TransportProvider transport={transport}>
          <TooltipProvider>
            <A2uiSurfaceHost
              assistantMessageId="amsg-1"
              surfaceId="send_email_confirm"
              messages={messages}
              initialActionState={{
                actionName: "send_email",
                status: "executed",
                message: "邮件已发送至 alice@example.com",
                undoToken: null,
                approvalId: null,
                undone: false,
              }}
            />
          </TooltipProvider>
        </TransportProvider>
      </QueryClientProvider>,
    );

    expect(await screen.findByTestId("a2ui-action-status")).toHaveTextContent(
      "邮件已发送至 alice@example.com",
    );
    expect(screen.queryByRole("button", { name: "确认发送" })).not.toBeInTheDocument();
    expect(screen.queryByTestId("a2ui-undo-btn")).not.toBeInTheDocument();
    expect(screen.getByText(/Read-only preview body/)).toBeInTheDocument();
    expect(screen.getByLabelText(/发件账号|From account/i)).toBeDisabled();
  });

  it("[TC-004] hides RuleForm submit button after execution and restores it after undo", async () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });

    const transport = new BrowserMockTransport();
    vi.spyOn(transport, "executeAssistantA2uiAction").mockResolvedValue({
      status: "executed",
      message: "已执行 mark_rule",
      undoToken: "undo-rule-4",
      alreadyExecuted: false,
    });

    const undoSpy = vi.spyOn(transport, "undoAuditAction").mockResolvedValue({
      status: "undone",
      auditId: "audit-4",
      restoredCount: 1,
      cancelledPendingMutationIds: [],
      queuedRestoreMutationIds: [],
      message: "已撤销",
    });

    render(
      <QueryClientProvider client={queryClient}>
        <TransportProvider transport={transport}>
          <TooltipProvider>
            <A2uiSurfaceHost
              assistantMessageId="amsg-rule-4"
              surfaceId="surf-rule-4"
              messages={[
                {
                  version: "1.0",
                  createSurface: {
                    surfaceId: "surf-rule-4",
                    catalogId: TUULIK_A2UI_CATALOG_ID,
                  },
                },
                {
                  version: "1.0",
                  updateComponents: {
                    surfaceId: "surf-rule-4",
                    components: [
                      {
                        id: "root",
                        component: "RuleForm",
                        title: "规则卡片",
                        matchType: "domain",
                        matchValue: "example.com",
                        targetCategoryId: "work",
                        urgency: "digest",
                        confirmLabel: "应用规则",
                      },
                    ],
                  },
                },
              ]}
            />
          </TooltipProvider>
        </TransportProvider>
      </QueryClientProvider>,
    );

    fireEvent.click(await screen.findByRole("button", { name: "应用规则" }));

    await vi.waitFor(() => {
      expect(screen.queryByRole("button", { name: "应用规则" })).not.toBeInTheDocument();
    });
    expect(screen.getByLabelText("匹配值")).toBeDisabled();

    const undoBtn = await screen.findByTestId("a2ui-undo-btn");
    fireEvent.click(undoBtn);

    await vi.waitFor(() => {
      expect(undoSpy).toHaveBeenCalledWith({ undoToken: "undo-rule-4" });
      expect(screen.getByRole("button", { name: "应用规则" })).toBeInTheDocument();
    });
    expect(screen.queryByTestId("a2ui-undo-btn")).not.toBeInTheDocument();
    expect(screen.getByTestId("a2ui-action-status")).toHaveTextContent("已撤销操作");
  });

  it("[TC-005] hides one-shot Button actions in terminal state while keeping navigation and Modal trigger buttons", async () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });

    const transport = new BrowserMockTransport();
    const onOpenMessage = vi.fn();
    const onOpenComposeDraft = vi.fn();

    render(
      <QueryClientProvider client={queryClient}>
        <TransportProvider transport={transport}>
          <TooltipProvider>
            <A2uiSurfaceHost
              surfaceId="surf-btn-policy"
              onOpenMessage={onOpenMessage}
              onOpenComposeDraft={onOpenComposeDraft}
              initialActionState={{
                actionName: "send_email",
                status: "executed",
                message: "已执行",
                undone: false,
              }}
              messages={[
                {
                  version: "1.0",
                  createSurface: {
                    surfaceId: "surf-btn-policy",
                    catalogId: TUULIK_A2UI_CATALOG_ID,
                  },
                },
                {
                  version: "1.0",
                  updateComponents: {
                    surfaceId: "surf-btn-policy",
                    components: [
                      {
                        id: "root",
                        component: "Column",
                        children: [
                          "btn_cleanup",
                          "btn_send",
                          "btn_open",
                          "btn_draft",
                          "btn_settings",
                          "modal_1",
                        ],
                      },
                      {
                        id: "btn_cleanup",
                        component: "Button",
                        label: "批量清理",
                        actionName: "cleanup_confirm",
                        actionContext: { action: "archive", messageIds: ["m1"] },
                      },
                      {
                        id: "btn_send",
                        component: "Button",
                        label: "立即发送",
                        actionName: "send_email",
                        actionContext: { to: ["a@example.com"] },
                      },
                      {
                        id: "btn_open",
                        component: "Button",
                        label: "查看原信",
                        actionName: "open_message",
                        actionContext: { messageId: "msg-99" },
                      },
                      {
                        id: "btn_draft",
                        component: "Button",
                        label: "打开草稿",
                        actionName: "open_compose_draft",
                        actionContext: { to: ["draft@example.com"], subject: "Draft" },
                      },
                      {
                        id: "btn_settings",
                        component: "Button",
                        label: "前往设置",
                        actionName: "open_settings",
                        actionContext: { tab: "ai" },
                      },
                      {
                        id: "modal_1",
                        component: "Modal",
                        trigger: "btn_modal",
                        content: "modal_body",
                      },
                      {
                        id: "btn_modal",
                        component: "Button",
                        label: "查看详情弹窗",
                      },
                      {
                        id: "modal_body",
                        component: "Text",
                        text: "详情内容",
                      },
                    ],
                  },
                },
              ]}
            />
          </TooltipProvider>
        </TransportProvider>
      </QueryClientProvider>,
    );

    expect(await screen.findByRole("button", { name: "查看原信" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "批量清理" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "立即发送" })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "打开草稿" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "前往设置" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "查看详情弹窗" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "查看原信" }));
    expect(onOpenMessage).toHaveBeenCalledWith("msg-99");
    fireEvent.click(screen.getByRole("button", { name: "打开草稿" }));
    expect(onOpenComposeDraft).toHaveBeenCalledWith({
      to: ["draft@example.com"],
      subject: "Draft",
    });
  });

  it("[TC-006] keeps confirm button and shows AI 修复 error banner on execution failure, then succeeds on retry", async () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });

    const transport = new BrowserMockTransport();

    const execSpy = vi
      .spyOn(transport, "executeAssistantA2uiAction")
      .mockRejectedValueOnce("smtp timeout")
      .mockResolvedValueOnce({
        status: "executed",
        message: "邮件已发送至 retry@example.com",
        alreadyExecuted: false,
      });

    render(
      <QueryClientProvider client={queryClient}>
        <TransportProvider transport={transport}>
          <TooltipProvider>
            <A2uiSurfaceHost
              assistantMessageId="amsg-retry"
              surfaceId="surf-retry"
              messages={[
                {
                  version: "1.0",
                  createSurface: {
                    surfaceId: "surf-retry",
                    catalogId: TUULIK_A2UI_CATALOG_ID,
                  },
                },
                {
                  version: "1.0",
                  updateComponents: {
                    surfaceId: "surf-retry",
                    components: [
                      {
                        id: "root",
                        component: "ActionConfirm",
                        title: "重试发信",
                        confirmLabel: "确认发送",
                        actionName: "send_email",
                        actionContext: { to: ["retry@example.com"], subject: "S", bodyText: "B" },
                      },
                    ],
                  },
                },
              ]}
            />
          </TooltipProvider>
        </TransportProvider>
      </QueryClientProvider>,
    );

    fireEvent.click(await screen.findByRole("button", { name: "确认发送" }));
    expect(await screen.findByTestId("a2ui-action-error")).toHaveTextContent("smtp timeout");
    expect(screen.getByRole("button", { name: "AI 修复" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "确认发送" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "确认发送" }));
    await vi.waitFor(() => {
      expect(execSpy).toHaveBeenCalledTimes(2);
      expect(screen.queryByRole("button", { name: "确认发送" })).not.toBeInTheDocument();
    });
    expect(screen.queryByTestId("a2ui-action-error")).not.toBeInTheDocument();
    expect(screen.getByTestId("a2ui-action-status")).toHaveTextContent(
      "邮件已发送至 retry@example.com",
    );
  });

  it("[TC-007] projects host execution lifecycle into A2UI v1.0 dataModel at /_tuulik/status", async () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });

    const transport = new BrowserMockTransport();
    vi.spyOn(transport, "executeAssistantA2uiAction").mockResolvedValue({
      status: "executed",
      message: "已归档",
      undoToken: "undo-proj-7",
      alreadyExecuted: false,
    });
    vi.spyOn(transport, "undoAuditAction").mockResolvedValue({
      status: "undone",
      auditId: "audit-7",
      restoredCount: 1,
      cancelledPendingMutationIds: [],
      queuedRestoreMutationIds: [],
      message: "已撤销",
    });

    render(
      <QueryClientProvider client={queryClient}>
        <TransportProvider transport={transport}>
          <TooltipProvider>
            <A2uiSurfaceHost
              assistantMessageId="amsg-proj"
              surfaceId="surf-proj"
              messages={[
                {
                  version: "1.0",
                  createSurface: {
                    surfaceId: "surf-proj",
                    catalogId: TUULIK_A2UI_CATALOG_ID,
                  },
                },
                {
                  version: "1.0",
                  updateComponents: {
                    surfaceId: "surf-proj",
                    components: [
                      { id: "root", component: "Column", children: ["status_text", "confirm_1"] },
                      {
                        id: "status_text",
                        component: "Text",
                        variant: "caption",
                        text: { "@path": "/_tuulik/status" },
                      },
                      {
                        id: "confirm_1",
                        component: "ActionConfirm",
                        title: "归档测试",
                        confirmLabel: "确认归档",
                        actionName: "archive_messages",
                        actionContext: { messageIds: ["m1"] },
                      },
                    ],
                  },
                },
              ]}
            />
          </TooltipProvider>
        </TransportProvider>
      </QueryClientProvider>,
    );

    expect(await screen.findByText("idle")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "确认归档" }));
    expect(await screen.findByText("executed")).toBeInTheDocument();

    fireEvent.click(await screen.findByTestId("a2ui-undo-btn"));
    expect(await screen.findByText("undone")).toBeInTheDocument();
  });

  it("[TC-010] converges stale UI to terminal state on alreadyExecuted=true without showing AI 修复 error", async () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });

    const transport = new BrowserMockTransport();
    vi.spyOn(transport, "executeAssistantA2uiAction").mockResolvedValue({
      status: "executed",
      message: "邮件已发送至 alice@example.com",
      undoToken: null,
      alreadyExecuted: true,
    });

    render(
      <QueryClientProvider client={queryClient}>
        <TransportProvider transport={transport}>
          <TooltipProvider>
            <A2uiSurfaceHost
              assistantMessageId="amsg-stale-10"
              surfaceId="surf-stale-10"
              initialActionState={null}
              messages={[
                {
                  version: "1.0",
                  createSurface: {
                    surfaceId: "surf-stale-10",
                    catalogId: TUULIK_A2UI_CATALOG_ID,
                  },
                },
                {
                  version: "1.0",
                  updateComponents: {
                    surfaceId: "surf-stale-10",
                    components: [
                      {
                        id: "root",
                        component: "ActionConfirm",
                        title: "过时卡片发信",
                        confirmLabel: "确认发送",
                        actionName: "send_email",
                        actionContext: {
                          to: ["alice@example.com"],
                          subject: "Already Sent",
                          bodyText: "Body preview",
                        },
                      },
                    ],
                  },
                },
              ]}
            />
          </TooltipProvider>
        </TransportProvider>
      </QueryClientProvider>,
    );

    fireEvent.click(await screen.findByRole("button", { name: "确认发送" }));

    await vi.waitFor(() => {
      expect(screen.queryByRole("button", { name: "确认发送" })).not.toBeInTheDocument();
    });
    const statusBar = screen.getByTestId("a2ui-action-status");
    expect(statusBar).toHaveAttribute("data-status", "executed");
    expect(statusBar).toHaveTextContent("邮件已发送至 alice@example.com");
    expect(screen.queryByTestId("a2ui-action-error")).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "AI 修复" })).not.toBeInTheDocument();
  });

  it("localizes ActionConfirmPreview, EmailCard urgency, and assistant tool labels", async () => {
    expect(formatAssistantToolLabel("search_messages", "search_messages")).toBe("检索邮件");
    expect(formatAssistantToolLabel("search_messages", "自定义检索")).toBe("自定义检索");
    expect(formatAssistantToolLabel("bulk_cross_category_delete", undefined)).toBe("批量清理邮件");

    render(
      <div>
        <ActionConfirmPreview
          actionKind="bulk_cross_category_delete"
          payload={{ action: "trash", messageIds: ["m1", "m2"] }}
        />
        <ActionConfirmPreview actionKind="trash_messages" payload={{ messageIds: ["m1"] }} />
        <ActionConfirmPreview
          actionKind="archive_messages"
          payload={{ messageIds: ["m1", "m2", "m3"] }}
        />
        <ActionConfirmPreview
          actionKind="classify_messages"
          payload={{ messageIds: ["m1"], targetCategoryId: "work" }}
        />
      </div>,
    );

    const previews = screen.getAllByTestId("action-confirm-preview");
    expect(previews[0]).toHaveTextContent("移入回收站 · 2 封邮件");
    expect(previews[0]).not.toHaveTextContent(/\btrash\b/i);
    expect(previews[1]).toHaveTextContent("移入回收站 · 1 封邮件");
    expect(previews[2]).toHaveTextContent("归档 · 3 封邮件");
    expect(previews[3]).toHaveTextContent("调整分类 · 1 封邮件 → work");

    cleanup();

    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });

    render(
      <QueryClientProvider client={queryClient}>
        <TransportProvider transport={new BrowserMockTransport()}>
          <TooltipProvider>
            <A2uiSurfaceHost
              surfaceId="surf-urgency-cn"
              messages={[
                {
                  version: "1.0",
                  createSurface: {
                    surfaceId: "surf-urgency-cn",
                    catalogId: TUULIK_A2UI_CATALOG_ID,
                  },
                },
                {
                  version: "1.0",
                  updateComponents: {
                    surfaceId: "surf-urgency-cn",
                    components: [
                      {
                        id: "root",
                        component: "EmailCard",
                        messageId: "m-1",
                        subject: "Urgent Notice",
                        urgency: "instant",
                      },
                    ],
                  },
                },
              ]}
            />
          </TooltipProvider>
        </TransportProvider>
      </QueryClientProvider>,
    );

    expect(await screen.findByTestId("a2ui-email-card")).toHaveTextContent("即时提醒");
    expect(screen.getByTestId("a2ui-email-card")).not.toHaveTextContent(/\binstant\b/);
  });
});
