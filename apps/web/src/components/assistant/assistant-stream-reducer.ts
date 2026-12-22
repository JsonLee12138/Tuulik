//! Pure deterministic Orca trace state reducer for assistant streaming turns.

import type {
  AssistantBlock,
  AssistantMessage,
  AssistantStreamEventPayload,
} from "@/services/transport";

export function applyAssistantStreamEvent(
  messages: readonly AssistantMessage[],
  payload: AssistantStreamEventPayload,
): AssistantMessage[] {
  const idx = messages.findIndex((m) => m.id === payload.messageId);

  if (idx === -1) {
    return [...messages];
  }

  const current = messages[idx];

  if (!current) {
    return [...messages];
  }

  const nextBlocks: AssistantBlock[] = current.blocks.map((b) => ({ ...b }));
  let nextText = current.contentText;
  let nextStatus = current.status;
  let nextError = current.errorMessage ?? null;
  const ev = payload.event;

  switch (ev.kind) {
    case "stageChanged":
      break;
    case "thinkingDelta": {
      const last = nextBlocks[nextBlocks.length - 1];

      if (last && last.type === "thinking") {
        nextBlocks[nextBlocks.length - 1] = {
          ...last,
          text: `${last.text}${ev.delta}`,
          running: true,
        };
      } else {
        nextBlocks.push({
          type: "thinking",
          id: `th-${nextBlocks.length}`,
          text: ev.delta,
          running: true,
        });
      }

      break;
    }

    case "textDelta": {
      nextText = `${nextText}${ev.delta}`;

      for (let i = 0; i < nextBlocks.length; i += 1) {
        const b = nextBlocks[i];

        if (b && b.type === "thinking" && b.running) {
          nextBlocks[i] = { ...b, running: false };
        }
      }

      const last = nextBlocks[nextBlocks.length - 1];

      if (last && last.type === "text") {
        nextBlocks[nextBlocks.length - 1] = {
          ...last,
          text: `${last.text}${ev.delta}`,
        };
      } else {
        nextBlocks.push({
          type: "text",
          id: `tx-${nextBlocks.length}`,
          text: ev.delta,
        });
      }

      break;
    }

    case "toolCall": {
      const existingIdx = nextBlocks.findIndex(
        (b) => b.type === "toolCall" && b.toolCallId === ev.toolCallId,
      );

      const nextBlock: AssistantBlock = {
        type: "toolCall",
        toolCallId: ev.toolCallId,
        name: ev.name,
        title: ev.title,
        status: ev.status,
        summary: ev.summary ?? null,
        undoToken: ev.undoToken ?? null,
      };

      if (existingIdx >= 0) {
        nextBlocks[existingIdx] = nextBlock;
      } else {
        nextBlocks.push(nextBlock);
      }

      break;
    }

    case "surface": {
      nextBlocks.push({
        type: "a2uiSurface",
        surfaceId: ev.surfaceId,
        messages: ev.messages,
      });
      break;
    }

    case "done": {
      nextStatus = ev.status;
      const fallbackToolStatus = ev.status === "completed" ? "completed" : "error";

      for (let i = 0; i < nextBlocks.length; i += 1) {
        const b = nextBlocks[i];

        if (b && b.type === "thinking" && b.running) {
          nextBlocks[i] = { ...b, running: false };
        } else if (b && b.type === "toolCall" && b.status === "running") {
          nextBlocks[i] = { ...b, status: fallbackToolStatus };
        }
      }

      break;
    }

    case "error": {
      nextStatus = "error";
      nextError = ev.message;

      for (let i = 0; i < nextBlocks.length; i += 1) {
        const b = nextBlocks[i];

        if (b && b.type === "thinking" && b.running) {
          nextBlocks[i] = { ...b, running: false };
        } else if (b && b.type === "toolCall" && b.status === "running") {
          nextBlocks[i] = { ...b, status: "error" };
        }
      }

      break;
    }
  }

  const nextMessages = [...messages];
  nextMessages[idx] = {
    ...current,
    contentText: nextText,
    blocks: nextBlocks,
    status: nextStatus,
    errorMessage: nextError,
  };

  return nextMessages;
}

const OTP_TOKEN_PATTERN = /\[\[OTP:([A-Za-z0-9._:-]+)\]\]/g;

export interface ParsedOtpTextSegment {
  kind: "text" | "otp";
  value: string;
  messageId?: string;
}

export function splitOtpPlaceholders(text: string): ParsedOtpTextSegment[] {
  const segments: ParsedOtpTextSegment[] = [];
  let lastIndex = 0;
  OTP_TOKEN_PATTERN.lastIndex = 0;

  let match: RegExpExecArray | null = OTP_TOKEN_PATTERN.exec(text);

  while (match !== null) {
    if (match.index > lastIndex) {
      segments.push({ kind: "text", value: text.slice(lastIndex, match.index) });
    }

    const msgId = match[1];

    if (msgId && !msgId.includes("..")) {
      segments.push({ kind: "otp", value: match[0], messageId: msgId });
    } else {
      segments.push({ kind: "text", value: match[0] });
    }

    lastIndex = match.index + match[0].length;
    match = OTP_TOKEN_PATTERN.exec(text);
  }

  if (lastIndex < text.length) {
    segments.push({ kind: "text", value: text.slice(lastIndex) });
  }

  return segments;
}
