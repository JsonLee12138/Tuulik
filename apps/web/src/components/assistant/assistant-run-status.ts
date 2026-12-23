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

function lookupAssistantToolLabel(name: string): string | null {
  switch (name) {
    case "list_accounts":
      return "查看邮箱账号";
    case "list_categories":
      return "查看邮件分类";
    case "search_messages":
      return "检索邮件";
    case "get_message":
      return "读取邮件内容";
    case "get_digest_summary":
      return "查看邮件摘要";
    case "list_rules":
      return "查看分类规则";
    case "get_analysis_stats":
      return "查看统计数据";
    case "plan_cleanup":
      return "规划清理方案";
    case "list_pending_approvals":
      return "查看待审批列表";
    case "create_category":
      return "创建邮件分类";
    case "classify_messages":
      return "调整邮件分类";
    case "mark_rule":
      return "设置分类规则";
    case "archive_messages":
      return "归档邮件";
    case "trash_messages":
      return "移入回收站";
    case "update_category":
      return "更新邮件分类";
    case "delete_category":
      return "删除邮件分类";
    case "expunge_messages":
      return "彻底删除邮件";
    case "bulk_cross_category_delete":
      return "批量清理邮件";
    case "high_risk_unsubscribe":
      return "处理退订请求";
    case "send_email":
      return "准备发送邮件";
    default:
      return null;
  }
}

export function formatAssistantToolLabel(name: string, title?: string | null): string {
  const cleanTitle = title?.trim() ?? "";
  const cleanName = name.trim();

  if (cleanTitle.length > 0 && cleanTitle !== cleanName) {
    return cleanTitle;
  }

  return lookupAssistantToolLabel(cleanName) ?? (cleanTitle || cleanName);
}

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
        detailText: formatAssistantToolLabel(runningTool.name, runningTool.title),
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
