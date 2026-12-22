import { describe, expect, it } from "vite-plus/test";
import type { MessageSummary } from "@/services/transport";
import { foldMessageList } from "./message-folding";

function makeMsg(overrides: Partial<MessageSummary> & { id: string }): MessageSummary {
  return {
    accountId: "acc-1",
    threadId: `thr-${overrides.id}`,
    fromName: "Auth Service",
    fromEmail: "noreply@auth.example",
    subject: "Your verification code",
    snippet: "Code 123456",
    categoryId: "verification",
    urgency: "instant",
    folderRole: "inbox",
    isRead: false,
    isStarred: false,
    hasAttachments: false,
    receivedAt: "2026-12-21T04:00:00Z",
    threadCount: 1,
    threadUnreadCount: 1,
    threadHasStarred: false,
    threadHasAttachments: false,
    threadParticipants: ["Auth Service"],
    subjectFingerprint: "your verification code",
    hasOtp: true,
    mergeEligible: true,
    ...overrides,
  };
}

describe("foldMessageList", () => {
  it("[TC-008] folds 3 consecutive OTP messages from the same sender within 30 minutes", () => {
    const messages = [
      makeMsg({ id: "m3", receivedAt: "2026-12-21T04:10:00Z", fromEmail: "NoReply@Auth.Example" }),
      makeMsg({ id: "m2", receivedAt: "2026-12-21T04:05:00Z" }),
      makeMsg({ id: "m1", receivedAt: "2026-12-21T04:00:00Z" }),
    ];

    const result = foldMessageList(messages, { viewMode: "grouped", isSearchActive: false });
    expect(result).toHaveLength(1);
    const group = result[0];
    expect(group?.kind).toBe("burst");

    if (group?.kind === "burst") {
      expect(group.count).toBe(3);
      expect(group.primary.id).toBe("m3");
      expect(group.items.map((m) => m.id)).toEqual(["m3", "m2", "m1"]);
    }
  });

  it("[TC-009] enforces exact 1800s window boundary (1800s merges, 1801s splits)", () => {
    const exactBoundary = [
      makeMsg({ id: "a2", receivedAt: "2026-12-21T04:30:00Z" }),
      makeMsg({ id: "a1", receivedAt: "2026-12-21T04:00:00Z" }),
    ];

    const merged = foldMessageList(exactBoundary, { viewMode: "grouped", isSearchActive: false });
    expect(merged).toHaveLength(1);
    expect(merged[0]?.kind).toBe("burst");

    const overBoundary = [
      makeMsg({ id: "b2", receivedAt: "2026-12-21T04:30:01Z" }),
      makeMsg({ id: "b1", receivedAt: "2026-12-21T04:00:00Z" }),
    ];

    const split = foldMessageList(overBoundary, { viewMode: "grouped", isSearchActive: false });
    expect(split).toHaveLength(2);
    expect(split.every((item) => item.kind === "single")).toBe(true);
  });

  it("[TC-010] folds merge-eligible notifications, preserves starred items, and bypasses on search or flat mode", () => {
    const messages = [
      makeMsg({
        id: "ci-2",
        categoryId: "work",
        hasOtp: false,
        mergeEligible: true,
        fromEmail: "ci@github.com",
        subject: "Build failed #42",
        subjectFingerprint: "build failed #",
        receivedAt: "2026-12-21T05:10:00Z",
      }),
      makeMsg({
        id: "ci-1",
        categoryId: "work",
        hasOtp: false,
        mergeEligible: true,
        fromEmail: "ci@github.com",
        subject: "Build failed #41",
        subjectFingerprint: "build failed #",
        receivedAt: "2026-12-21T05:00:00Z",
      }),
      makeMsg({
        id: "otp-star",
        isStarred: true,
        receivedAt: "2026-12-21T04:05:00Z",
      }),
      makeMsg({
        id: "otp-plain",
        isStarred: false,
        receivedAt: "2026-12-21T04:00:00Z",
      }),
    ];

    const grouped = foldMessageList(messages, { viewMode: "grouped", isSearchActive: false });
    expect(grouped).toHaveLength(3);
    expect(grouped[0]?.kind).toBe("burst");
    expect(grouped[1]?.kind).toBe("single");
    expect(grouped[2]?.kind).toBe("single");

    const searching = foldMessageList(messages, { viewMode: "grouped", isSearchActive: true });
    expect(searching).toHaveLength(4);
    expect(searching.every((item) => item.kind === "single")).toBe(true);

    const flat = foldMessageList(messages, { viewMode: "flat", isSearchActive: false });
    expect(flat).toHaveLength(4);
    expect(flat.every((item) => item.kind === "single")).toBe(true);
  });
});
