import { useState } from "react";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { AppProviders } from "@/components/providers";
import {
  consumeOnboardingTourReplay,
  getOnboardingTourStatus,
  notifyOnboardingTourAssistantOpenChange,
  requestOnboardingTourReplay,
} from "@/lib/onboarding-tour";
import { setAppLanguage } from "@/lib/i18n";
import { createTestQueryClient } from "@/test/render";
import { OnboardingTourController, type OnboardingTourRoute } from "./onboarding-tour-controller";

interface TourHarnessProps {
  initialRoute?: OnboardingTourRoute;
  hasActiveMessage?: boolean;
  aiCardDelayMs?: number;
  autoStartEnabled?: boolean;
  onNavigate?: (route: "workbench" | "settings-ai") => void;
  onSaveAiClick?: () => void;
  onDownloadModelClick?: () => void;
}

function TourHarness({
  initialRoute = "workbench",
  hasActiveMessage = false,
  aiCardDelayMs = 0,
  autoStartEnabled = true,
  onNavigate,
  onSaveAiClick,
  onDownloadModelClick,
}: TourHarnessProps) {
  const [route, setRoute] = useState<OnboardingTourRoute>(initialRoute);
  const [aiReady, setAiReady] = useState(initialRoute === "settings-ai" && aiCardDelayMs === 0);

  const navigateToRoute = (nextRoute: "workbench" | "settings-ai") => {
    onNavigate?.(nextRoute);
    setRoute(nextRoute);

    if (nextRoute === "settings-ai") {
      if (aiCardDelayMs > 0) {
        setAiReady(false);
        window.setTimeout(() => setAiReady(true), aiCardDelayMs);
      } else {
        setAiReady(true);
      }
    }
  };

  return (
    <AppProviders queryClient={createTestQueryClient()} defaultThemePreference="light">
      <div data-testid="harness-route">{route}</div>
      <button type="button" data-testid="harness-go-other" onClick={() => setRoute("other")}>
        去其他页
      </button>
      {route === "workbench" && (
        <div>
          <button type="button" data-tour="sidebar-command-palette">
            命令面板
          </button>
          <div data-tour="sidebar-mailboxes">邮箱目录</div>
          <div data-tour="sidebar-categories">分类</div>
          <div data-tour="sidebar-batch-triage">AI 一键分类</div>
          {hasActiveMessage ? (
            <div data-tour="reading-translate">翻译控件</div>
          ) : (
            <section data-tour="reading-pane-empty">空阅读区</section>
          )}
          <div data-tour="assistant-dock-trigger">
            <button type="button" data-testid="assistant-dock-trigger">
              AI 小助手
            </button>
          </div>
          <button type="button" data-tour="statusbar-ai-routing">
            AI 状态
          </button>
        </div>
      )}
      {route === "settings-ai" && (
        <div>
          {aiReady ? (
            <>
              <section data-tour="ai-decision-slot">决策模型卡片</section>
              <section data-tour="ai-generative-slot">
                大模型卡片
                <button type="button" onClick={onDownloadModelClick}>
                  下载模型
                </button>
              </section>
              <div data-tour="ai-save-bar">
                <button type="button" onClick={onSaveAiClick}>
                  保存 AI 配置
                </button>
              </div>
            </>
          ) : (
            <div data-testid="ai-loading">loading</div>
          )}
        </div>
      )}
      {route === "other" && <div data-testid="other-page">其他设置页</div>}
      <OnboardingTourController
        autoStartEnabled={autoStartEnabled}
        currentRoute={route}
        navigateToRoute={navigateToRoute}
      />
    </AppProviders>
  );
}

function getPopover(): HTMLElement | null {
  return document.querySelector(".driver-popover.tuulik-tour-popover");
}

function getNextButton(): HTMLButtonElement {
  const btn = getPopover()?.querySelector(".driver-popover-next-btn");

  if (!(btn instanceof HTMLButtonElement)) {
    throw new Error("Expected tour next button to exist");
  }

  return btn;
}

function getPrevButton(): HTMLButtonElement {
  const btn = getPopover()?.querySelector(".driver-popover-prev-btn");

  if (!(btn instanceof HTMLButtonElement)) {
    throw new Error("Expected tour previous button to exist");
  }

  return btn;
}

function getSkipButton(): HTMLButtonElement {
  const btn = getPopover()?.querySelector('[data-tuulik-tour-skip="true"]');

  if (!(btn instanceof HTMLButtonElement)) {
    throw new Error("Expected tour skip button to exist");
  }

  return btn;
}

describe("OnboardingTourController v2 (interactive)", () => {
  beforeEach(() => {
    window.localStorage.clear();
    consumeOnboardingTourReplay();
    setAppLanguage("zh-CN");
    document.body.innerHTML = "";
  });

  afterEach(() => {
    consumeOnboardingTourReplay();
    window.localStorage.clear();
    vi.restoreAllMocks();
  });

  it("ignores legacy v1 completion and runs the full 9-step cross-page tour with async AI cards", async () => {
    window.localStorage.setItem("tuulik.onboardingTour.v1", "completed");
    const onNavigate = vi.fn();

    render(<TourHarness hasActiveMessage={false} aiCardDelayMs={30} onNavigate={onNavigate} />);

    await waitFor(() => {
      expect(getPopover()?.textContent).toContain("欢迎使用 Tuulik");
      expect(getPopover()?.textContent).toContain("1 / 9");
    });

    fireEvent.click(getNextButton());
    await waitFor(() => {
      expect(getPopover()?.textContent).toContain("连接你的邮箱账号");
      expect(getPopover()?.querySelector(".tuulik-tour-try-hint")?.textContent).toContain(
        "添加账号",
      );
      expect(getNextButton().textContent).toBe("前往 AI 引擎");
    });

    fireEvent.click(getNextButton());
    await waitFor(() => {
      expect(onNavigate).toHaveBeenCalledWith("settings-ai");
      expect(screen.getByTestId("harness-route")).toHaveTextContent("settings-ai");
      expect(getPopover()?.textContent).toContain("AI 模型 ①：决策模型");
      expect(getPopover()?.textContent).toContain("可选加速器 · 非必选");
      expect(getPopover()?.textContent).toContain("3 / 9");
    });

    fireEvent.click(getNextButton());
    await waitFor(() => {
      expect(getPopover()?.textContent).toContain("AI 模型 ②：思考模型（大模型）");
      expect(getPopover()?.textContent).toContain("核心必选");
      expect(getPopover()?.querySelector(".tuulik-tour-compare")?.textContent).toContain(
        "思考模型（大模型）",
      );
      expect(getPopover()?.querySelector(".tuulik-tour-compare")?.textContent).toContain(
        "决策模型（Laya / Jev）",
      );
      expect(getPopover()?.querySelector(".tuulik-tour-try-hint")?.textContent).toContain(
        "保存 AI 配置",
      );
      expect(getNextButton().textContent).toBe("返回工作台");
    });

    fireEvent.click(getNextButton());
    await waitFor(() => {
      expect(onNavigate).toHaveBeenCalledWith("workbench");
      expect(screen.getByTestId("harness-route")).toHaveTextContent("workbench");
      expect(getPopover()?.textContent).toContain("添加与修改 AI 分类");
      expect(getPopover()?.textContent).toContain("5 / 9");
    });

    fireEvent.click(getNextButton());
    await waitFor(() => {
      expect(getPopover()?.textContent).toContain("AI 一键分类");
      expect(getPopover()?.textContent).toContain("6 / 9");
    });

    fireEvent.click(getNextButton());
    await waitFor(() => {
      expect(getPopover()?.textContent).toContain("邮件与会话翻译");
      expect(getPopover()?.querySelector(".tuulik-tour-preview")?.textContent).toContain(
        "位置示意 · 阅读区右上角",
      );
      expect(getPopover()?.querySelector(".tuulik-tour-try-hint")).toBeNull();
      expect(getPopover()?.textContent).toContain("7 / 9");
    });

    fireEvent.click(getNextButton());
    await waitFor(() => {
      expect(getPopover()?.textContent).toContain("AI 小助手");
      expect(getPopover()?.textContent).toContain("8 / 9");
    });

    fireEvent.click(getNextButton());
    await waitFor(() => {
      expect(getPopover()?.textContent).toContain("全局命令面板 ⌘K");
      expect(getPopover()?.textContent).toContain("9 / 9");
    });

    fireEvent.click(getNextButton());
    await waitFor(() => {
      expect(getPopover()).toBeNull();
      expect(getOnboardingTourStatus()).toBe("completed");
      expect(window.localStorage.getItem("tuulik.onboardingTour.v2")).toBe("completed");
    });
  });

  it("supports cross-page previous navigation and active-message translation try hint", async () => {
    render(<TourHarness hasActiveMessage={true} />);

    await waitFor(() => expect(getPopover()?.textContent).toContain("1 / 9"));

    fireEvent.click(getNextButton());
    await waitFor(() => expect(getPopover()?.textContent).toContain("2 / 9"));

    fireEvent.click(getNextButton());
    await waitFor(() => expect(getPopover()?.textContent).toContain("3 / 9"));

    fireEvent.click(getPrevButton());
    await waitFor(() => {
      expect(screen.getByTestId("harness-route")).toHaveTextContent("workbench");
      expect(getPopover()?.textContent).toContain("连接你的邮箱账号");
      expect(getPopover()?.textContent).toContain("2 / 9");
    });

    fireEvent.click(getNextButton());
    await waitFor(() => expect(getPopover()?.textContent).toContain("3 / 9"));
    fireEvent.click(getNextButton());
    await waitFor(() => expect(getPopover()?.textContent).toContain("4 / 9"));
    fireEvent.click(getNextButton());
    await waitFor(() => expect(getPopover()?.textContent).toContain("5 / 9"));

    fireEvent.click(getPrevButton());
    await waitFor(() => {
      expect(screen.getByTestId("harness-route")).toHaveTextContent("settings-ai");
      expect(getPopover()?.textContent).toContain("AI 模型 ②：思考模型（大模型）");
      expect(getPopover()?.textContent).toContain("4 / 9");
    });

    fireEvent.click(getNextButton());
    await waitFor(() => expect(getPopover()?.textContent).toContain("5 / 9"));
    fireEvent.click(getNextButton());
    await waitFor(() => expect(getPopover()?.textContent).toContain("6 / 9"));
    fireEvent.click(getNextButton());
    await waitFor(() => {
      expect(getPopover()?.textContent).toContain("邮件与会话翻译");
      expect(getPopover()?.querySelector(".tuulik-tour-preview")).toBeNull();
      expect(getPopover()?.querySelector(".tuulik-tour-try-hint")?.textContent).toContain("翻译");
    });
  });

  it("allows live interaction with AI slot controls, save bar, and inline select portals without pausing", async () => {
    const onDownloadModelClick = vi.fn();
    const onSaveAiClick = vi.fn();

    render(
      <TourHarness onDownloadModelClick={onDownloadModelClick} onSaveAiClick={onSaveAiClick} />,
    );

    await waitFor(() => expect(getPopover()?.textContent).toContain("1 / 9"));
    fireEvent.click(getNextButton());
    await waitFor(() => expect(getPopover()?.textContent).toContain("2 / 9"));
    fireEvent.click(getNextButton());
    await waitFor(() => expect(getPopover()?.textContent).toContain("3 / 9"));
    fireEvent.click(getNextButton());
    await waitFor(() => {
      expect(getPopover()?.textContent).toContain("4 / 9");
    });

    // Save bar is allowed via allowedElements and stays interactive.
    const saveBar = document.querySelector('[data-tour="ai-save-bar"]');
    expect(saveBar).toHaveClass("driver-allowed-element");

    fireEvent.click(screen.getByRole("button", { name: "下载模型" }));
    fireEvent.click(screen.getByRole("button", { name: "保存 AI 配置" }));
    expect(onDownloadModelClick).toHaveBeenCalledTimes(1);
    expect(onSaveAiClick).toHaveBeenCalledTimes(1);

    // Inline Select/Listbox portal must NOT trigger blocking-dialog pause.
    const selectPos = document.createElement("div");
    selectPos.setAttribute("data-slot", "select-positioner");
    const listbox = document.createElement("div");
    listbox.setAttribute("role", "listbox");
    selectPos.appendChild(listbox);
    document.body.appendChild(selectPos);

    await waitFor(() => {
      expect(getPopover()?.textContent).toContain("4 / 9");
      expect(selectPos).toHaveClass("driver-allowed-element");
    });

    selectPos.remove();
  });

  it("pauses on blocking dialog open and auto-resumes at the exact same step when closed", async () => {
    render(<TourHarness />);

    await waitFor(() => expect(getPopover()?.textContent).toContain("1 / 9"));
    fireEvent.click(getNextButton());
    await waitFor(() => expect(getPopover()?.textContent).toContain("2 / 9"));

    const dialog = document.createElement("div");
    dialog.setAttribute("role", "dialog");
    dialog.setAttribute("data-slot", "dialog-content");
    document.body.appendChild(dialog);

    await waitFor(() => {
      expect(getPopover()).toBeNull();
      expect(getOnboardingTourStatus()).toBe("unseen");
      expect(screen.queryByTestId("onboarding-tour-resume-pill")).not.toBeInTheDocument();
    });

    dialog.remove();

    await waitFor(() => {
      expect(getPopover()?.textContent).toContain("连接你的邮箱账号");
      expect(getPopover()?.textContent).toContain("2 / 9");
    });
  });

  it("pauses for AI Assistant live trial with Resume Pill supporting continue, auto-resume, and exit", async () => {
    render(<TourHarness />);

    // Advance to step 8/9 (AI assistant)
    await waitFor(() => expect(getPopover()?.textContent).toContain("1 / 9"));

    for (let i = 1; i < 8; i += 1) {
      fireEvent.click(getNextButton());
      await waitFor(() => expect(getPopover()?.textContent).toContain(`${i + 1} / 9`));
    }

    // Open AI assistant -> spotlight pauses, Resume Pill appears
    act(() => {
      notifyOnboardingTourAssistantOpenChange(true);
    });

    await waitFor(() => {
      expect(getPopover()).toBeNull();
      expect(screen.getByTestId("onboarding-tour-resume-pill")).toHaveTextContent(
        "正在体验 AI 小助手（8 / 9）",
      );
    });

    // Minimizing assistant auto-resumes step 8/9
    act(() => {
      notifyOnboardingTourAssistantOpenChange(false);
    });

    await waitFor(() => {
      expect(getPopover()?.textContent).toContain("AI 小助手");
      expect(getPopover()?.textContent).toContain("8 / 9");
      expect(screen.queryByTestId("onboarding-tour-resume-pill")).not.toBeInTheDocument();
    });

    // Opening again and clicking Continue advances to step 9/9 (and ignores synthetic close)
    act(() => {
      notifyOnboardingTourAssistantOpenChange(true);
    });

    await waitFor(() => {
      expect(screen.getByTestId("onboarding-tour-resume-pill")).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "继续下一步" }));
    act(() => {
      notifyOnboardingTourAssistantOpenChange(false);
    });

    await waitFor(() => {
      expect(getPopover()?.textContent).toContain("全局命令面板 ⌘K");
      expect(getPopover()?.textContent).toContain("9 / 9");
    });
  });

  it("pauses on manual route navigation and resumes target step when clicking Resume or exits as skipped", async () => {
    const onNavigate = vi.fn();
    render(<TourHarness onNavigate={onNavigate} />);

    await waitFor(() => expect(getPopover()?.textContent).toContain("1 / 9"));
    fireEvent.click(getNextButton());
    await waitFor(() => expect(getPopover()?.textContent).toContain("2 / 9"));
    fireEvent.click(getNextButton());
    await waitFor(() => {
      expect(screen.getByTestId("harness-route")).toHaveTextContent("settings-ai");
      expect(getPopover()?.textContent).toContain("3 / 9");
    });

    // User manually navigates away to another page
    fireEvent.click(screen.getByTestId("harness-go-other"));
    await waitFor(() => {
      expect(getPopover()).toBeNull();
      expect(screen.getByTestId("onboarding-tour-resume-pill")).toHaveTextContent(
        "新手引导已暂停（3 / 9）",
      );
    });

    // Resume navigates back to settings-ai and re-opens step 3/9
    onNavigate.mockClear();
    fireEvent.click(screen.getByRole("button", { name: "返回继续" }));

    await waitFor(() => {
      expect(onNavigate).toHaveBeenCalledWith("settings-ai");
      expect(screen.getByTestId("harness-route")).toHaveTextContent("settings-ai");
      expect(getPopover()?.textContent).toContain("AI 模型 ①：决策模型");
      expect(getPopover()?.textContent).toContain("3 / 9");
    });

    // Pause again and click Exit -> marks skipped
    fireEvent.click(screen.getByTestId("harness-go-other"));
    await waitFor(() => {
      expect(screen.getByTestId("onboarding-tour-resume-pill")).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "退出" }));
    await waitFor(() => {
      expect(screen.queryByTestId("onboarding-tour-resume-pill")).not.toBeInTheDocument();
      expect(getOnboardingTourStatus()).toBe("skipped");
    });
  });

  it("stays on AI settings when skipped there and waits for closing dialog on replay", async () => {
    const onNavigate = vi.fn();
    render(<TourHarness onNavigate={onNavigate} />);

    await waitFor(() => expect(getPopover()?.textContent).toContain("1 / 9"));
    fireEvent.click(getNextButton());
    await waitFor(() => expect(getPopover()?.textContent).toContain("2 / 9"));
    fireEvent.click(getNextButton());
    await waitFor(() => {
      expect(screen.getByTestId("harness-route")).toHaveTextContent("settings-ai");
      expect(getPopover()?.textContent).toContain("3 / 9");
    });

    onNavigate.mockClear();
    fireEvent.click(getSkipButton());

    await waitFor(() => {
      expect(getPopover()).toBeNull();
      expect(getOnboardingTourStatus()).toBe("skipped");
      expect(screen.getByTestId("harness-route")).toHaveTextContent("settings-ai");
      expect(onNavigate).not.toHaveBeenCalled();
    });

    // Simulate CommandPalette replay race: dialog still open when replay fires
    const dialog = document.createElement("div");
    dialog.setAttribute("role", "dialog");
    dialog.setAttribute("data-slot", "dialog-content");
    document.body.appendChild(dialog);

    act(() => {
      requestOnboardingTourReplay();
    });

    expect(getPopover()).toBeNull();

    act(() => {
      dialog.remove();
    });

    await waitFor(() => {
      expect(screen.getByTestId("harness-route")).toHaveTextContent("workbench");
      expect(getPopover()?.textContent).toContain("欢迎使用 Tuulik");
      expect(getPopover()?.textContent).toContain("1 / 9");
    });
  });
});
