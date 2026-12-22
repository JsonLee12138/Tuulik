import { describe, expect, it, vi } from "vite-plus/test";
import { act, fireEvent, render, renderHook, screen } from "@testing-library/react";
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
import { deriveAssistantRunStatus } from "./assistant-run-status";
import { applyAssistantStreamEvent, splitOtpPlaceholders } from "./assistant-stream-reducer";
import { validateA2uiSurfaceMessages } from "./a2ui-validation";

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

    const { container } = render(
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
    expect(container).toBeEmptyDOMElement();
    warnSpy.mockRestore();
  });
});
