import type { AssistantMessage } from "@/services/transport";

export interface AssistantRunStatusSnapshot {
  phase: "idle" | "running" | "completed" | "error";
  runId: string | null;
  threadTitle: string | null;
  statusLabel: string;
  detailText: string | null;
  stepCount: number;
}

export const IDLE_ASSISTANT_RUN_STATUS: AssistantRunStatusSnapshot = {
  phase: "idle",
  runId: null,
  threadTitle: null,
  statusLabel: "",
  detailText: null,
  stepCount: 0,
};

export function deriveAssistantRunStatus({
  activeRunId,
  threadTitle,
  messages,
}: {
  activeRunId: string | null;
  threadTitle: string | null;
  messages: readonly AssistantMessage[];
}): AssistantRunStatusSnapshot {
  let lastAssistant: AssistantMessage | null = null;

  for (let idx = messages.length - 1; idx >= 0; idx -= 1) {
    const candidate = messages[idx];

    if (candidate?.role === "assistant") {
      lastAssistant = candidate;
      break;
    }
  }

  const blocks = lastAssistant?.blocks ?? [];

  const stepCount = blocks.filter(
    (block) => block.type === "thinking" || block.type === "toolCall",
  ).length;

  const cleanTitle = threadTitle?.trim() || null;

  if (activeRunId !== null) {
    const runningTool = [...blocks]
      .reverse()
      .find((block) => block.type === "toolCall" && block.status === "running");

    if (runningTool?.type === "toolCall") {
      return {
        phase: "running",
        runId: activeRunId,
        threadTitle: cleanTitle,
        statusLabel: "正在调用工具…",
        detailText: runningTool.title || runningTool.name,
        stepCount,
      };
    }

    const runningThinking = [...blocks]
      .reverse()
      .find((block) => block.type === "thinking" && block.running);

    if (runningThinking) {
      return {
        phase: "running",
        runId: activeRunId,
        threadTitle: cleanTitle,
        statusLabel: "正在思考…",
        detailText: cleanTitle,
        stepCount,
      };
    }

    const hasText = blocks.some((block) => block.type === "text" && block.text.trim().length > 0);

    if (hasText) {
      return {
        phase: "running",
        runId: activeRunId,
        threadTitle: cleanTitle,
        statusLabel: "正在生成回复…",
        detailText: cleanTitle,
        stepCount,
      };
    }

    return {
      phase: "running",
      runId: activeRunId,
      threadTitle: cleanTitle,
      statusLabel: "正在连接 AI 引擎…",
      detailText: cleanTitle,
      stepCount,
    };
  }

  if (lastAssistant?.status === "error") {
    return {
      phase: "error",
      runId: null,
      threadTitle: cleanTitle,
      statusLabel: "运行出错",
      detailText: lastAssistant.errorMessage ?? cleanTitle,
      stepCount,
    };
  }

  if (lastAssistant?.status === "completed") {
    return {
      phase: "completed",
      runId: null,
      threadTitle: cleanTitle,
      statusLabel: "回复已完成",
      detailText: cleanTitle,
      stepCount,
    };
  }

  return IDLE_ASSISTANT_RUN_STATUS;
}
