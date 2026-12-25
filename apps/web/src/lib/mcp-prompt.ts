export interface McpSetupPromptLabels {
  intro: string;
  serverName: string;
  transport: string;
  command: string;
  args: string;
  jsonHeading: string;
}

export function buildMcpSetupPrompt(command: string, labels: McpSetupPromptLabels): string {
  const normalizedCommand = command.trim() || "tuulik";

  const configJson = JSON.stringify(
    {
      mcpServers: {
        tuulik: {
          command: normalizedCommand,
          args: ["mcp"],
        },
      },
    },
    null,
    2,
  );

  return [
    labels.intro,
    "",
    `- ${labels.serverName}: \`tuulik\``,
    `- ${labels.transport}: \`stdio\``,
    `- ${labels.command}: \`${normalizedCommand}\``,
    `- ${labels.args}: \`["mcp"]\``,
    "",
    labels.jsonHeading,
    "```json",
    configJson,
    "```",
  ].join("\n");
}
