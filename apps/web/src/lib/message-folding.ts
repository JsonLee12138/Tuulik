//! Pure deterministic email list folding helpers (30-minute same-source
//! burst folding for verification codes and merge-eligible automated alerts).

import type { MessageSummary } from "@/services/transport";

export type MessageListViewMode = "grouped" | "flat";

export interface FoldOptions {
  viewMode: MessageListViewMode;
  isSearchActive: boolean;
  windowSeconds?: number;
}

interface FoldedSingleItem {
  kind: "single";
  key: string;
  message: MessageSummary;
}

interface FoldedBurstGroup {
  kind: "burst";
  key: string;
  groupKind: "verification" | "notification";
  primary: MessageSummary;
  items: MessageSummary[];
  count: number;
  unreadCount: number;
}

export type FoldedMessageListItem = FoldedSingleItem | FoldedBurstGroup;

const DEFAULT_BURST_WINDOW_SECONDS = 1_800;

function parseUnixSeconds(iso: string): number {
  const ms = Date.parse(iso);

  return Number.isFinite(ms) ? Math.floor(ms / 1000) : 0;
}

function getBurstKind(msg: MessageSummary): "verification" | "notification" | null {
  if (msg.isStarred || msg.threadHasStarred) {
    return null;
  }

  if (msg.hasOtp || msg.categoryId === "verification") {
    return "verification";
  }

  if (msg.mergeEligible && (msg.subjectFingerprint ?? "").trim().length > 0) {
    return "notification";
  }

  return null;
}

function getBurstSignature(
  msg: MessageSummary,
  groupKind: "verification" | "notification",
): string {
  const account = msg.accountId.trim().toLowerCase();
  const sender = msg.fromEmail.trim().toLowerCase();

  if (groupKind === "verification") {
    return `v:${account}:${sender}`;
  }

  const fp = (msg.subjectFingerprint ?? "").trim().toLowerCase();

  return `n:${account}:${sender}:${msg.categoryId}:${fp}`;
}

export function foldMessageList(
  messages: readonly MessageSummary[],
  options: FoldOptions,
): FoldedMessageListItem[] {
  if (options.viewMode === "flat" || options.isSearchActive) {
    return messages.map((message) => ({
      kind: "single",
      key: message.id,
      message,
    }));
  }

  const windowSecs = options.windowSeconds ?? DEFAULT_BURST_WINDOW_SECONDS;
  const output: FoldedMessageListItem[] = [];

  for (const msg of messages) {
    const groupKind = getBurstKind(msg);

    if (groupKind === null) {
      output.push({ kind: "single", key: msg.id, message: msg });
      continue;
    }

    const sig = getBurstSignature(msg, groupKind);
    const ts = parseUnixSeconds(msg.receivedAt);
    const prev = output[output.length - 1];

    if (prev !== undefined) {
      const prevMsg = prev.kind === "single" ? prev.message : prev.primary;
      const prevKind = getBurstKind(prevMsg);

      if (prevKind === groupKind && getBurstSignature(prevMsg, prevKind) === sig) {
        const anchorMsg =
          prev.kind === "single"
            ? prev.message
            : (prev.items[prev.items.length - 1] ?? prev.primary);

        const delta = Math.abs(parseUnixSeconds(anchorMsg.receivedAt) - ts);

        if (delta <= windowSecs) {
          if (prev.kind === "single") {
            const unreadCount = (prev.message.isRead ? 0 : 1) + (msg.isRead ? 0 : 1);
            output[output.length - 1] = {
              kind: "burst",
              key: `burst:${prev.message.id}`,
              groupKind,
              primary: prev.message,
              items: [prev.message, msg],
              count: 2,
              unreadCount,
            };
          } else {
            prev.items.push(msg);
            prev.count += 1;

            if (!msg.isRead) {
              prev.unreadCount += 1;
            }
          }

          continue;
        }
      }
    }

    output.push({ kind: "single", key: msg.id, message: msg });
  }

  return output;
}
