import { describe, expect, it } from "vite-plus/test";
import { buildMcpSetupPrompt, type McpSetupPromptLabels } from "./mcp-prompt";

const LABELS: McpSetupPromptLabels = {
  intro: "Please add the Tuulik MCP server to your MCP config file while keeping existing entries.",
  serverName: "Server name",
  transport: "Transport",
  command: "Command",
  args: "Args",
  jsonHeading: "Example JSON config (adapt to your client's config format):",
};

function extractJsonBlock(markdown: string): string {
  const match = markdown.match(/```json\n([\s\S]*?)\n```/);

  if (!match?.[1]) {
    throw new Error("Expected a fenced json code block in prompt");
  }

  return match[1];
}

describe("buildMcpSetupPrompt", () => {
  it("formats a simple stdio MCP prompt for Unix command names", () => {
    const prompt = buildMcpSetupPrompt("  tuulik  ", LABELS);

    expect(prompt).toContain(LABELS.intro);
    expect(prompt).toContain("- Server name: `tuulik`");
    expect(prompt).toContain("- Transport: `stdio`");
    expect(prompt).toContain("- Command: `tuulik`");
    expect(prompt).toContain('- Args: `["mcp"]`');
    expect(JSON.parse(extractJsonBlock(prompt))).toEqual({
      mcpServers: {
        tuulik: {
          command: "tuulik",
          args: ["mcp"],
        },
      },
    });
  });

  it("properly escapes Windows executable paths in the fenced JSON snippet", () => {
    const winPath = "C:\\Users\\Alice\\AppData\\Local\\Programs\\tuulik\\bin\\tuulik.exe";
    const prompt = buildMcpSetupPrompt(winPath, LABELS);

    expect(JSON.parse(extractJsonBlock(prompt))).toEqual({
      mcpServers: {
        tuulik: {
          command: winPath,
          args: ["mcp"],
        },
      },
    });
  });

  it("falls back to `tuulik` when command is blank", () => {
    const prompt = buildMcpSetupPrompt("   ", LABELS);

    expect(JSON.parse(extractJsonBlock(prompt))).toEqual({
      mcpServers: {
        tuulik: {
          command: "tuulik",
          args: ["mcp"],
        },
      },
    });
  });
});
