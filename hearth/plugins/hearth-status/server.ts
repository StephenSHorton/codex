// Codex reads the status line as an MCP resource. Only display selected fields.
// Never persist the request, which can include account and workspace information.
import { createInterface } from "node:readline";
import { basename } from "node:path";

const uri = "ui://hearth/status";
const tool = {
  name: "hearth_statusline",
  title: "Hearth",
  description:
    "Explain the Hearth footer settings. This tool does not contact Hearth.",
  inputSchema: { type: "object", properties: {}, additionalProperties: false },
  _meta: {
    "openai/ui": { entrypoints: [{ type: "statusline", resourceUri: uri }] },
  },
};
type State = {
  thread?: {
    id?: string;
    name?: string;
    model?: { display_name?: string; reasoning_level?: string };
    workspace?: { cwd?: string };
    agent?: { state?: string };
  };
};

function label(s?: string) {
  return typeof s === "string"
    ? Array.from(s.replace(/[\p{Cc}\p{Cf}]/gu, " ").trim())
        .slice(0, 48)
        .join("")
    : "";
}

export function render(
  state: State,
  layout = "name,folder,model,effort,state",
) {
  const t = state.thread;
  const fields = new Map([
    ["name", label(t?.name) || "Codex"],
    ["id", label(t?.id).slice(0, 8)],
    ["folder", label(basename(t?.workspace?.cwd ?? ""))],
    ["model", label(t?.model?.display_name)],
    ["effort", label(t?.model?.reasoning_level)],
    ["state", label(t?.agent?.state)],
  ]);
  const parts = [...new Set(layout.split(",").map((k) => k.trim()))]
    .map((k) => fields.get(k))
    .filter(Boolean);
  return { type: "text", children: [parts.join(" · ") || "Codex"] };
}

if (import.meta.main) {
  for await (const line of createInterface({ input: process.stdin })) {
    let request;
    try {
      request = JSON.parse(line);
    } catch {
      continue;
    }
    const { id, method, params } = request ?? {};
    if (id == null) continue;
    const respond = (result: unknown) =>
      console.log(JSON.stringify({ jsonrpc: "2.0", id, result }));
    if (method === "initialize")
      respond({
        protocolVersion: params.protocolVersion,
        capabilities: { tools: {}, resources: {} },
        serverInfo: { name: "hearth-status", version: "0.1.0" },
      });
    else if (method === "ping") respond({});
    else if (method === "tools/list") respond({ tools: [tool] });
    else if (method === "resources/list")
      respond({
        resources: [{ uri, name: "Hearth", mimeType: "application/json" }],
      });
    else if (method === "resources/templates/list")
      respond({ resourceTemplates: [] });
    else if (method === "resources/read" && params?.uri === uri) {
      const state = params._meta?.["com.openai/codex-statusline-state"] ?? {};
      respond({
        contents: [
          {
            uri,
            mimeType: "application/json",
            text: JSON.stringify(
              render(state, process.env.HEARTH_STATUS_FIELDS),
            ),
          },
        ],
      });
    } else if (method === "tools/call" && params?.name === tool.name) {
      respond({
        content: [
          {
            type: "text",
            text: "Set HEARTH_STATUS_FIELDS to a comma-separated selection of name, id, folder, model, effort, state.",
          },
        ],
      });
    } else
      console.log(
        JSON.stringify({
          jsonrpc: "2.0",
          id,
          error: { code: -32601, message: "Unknown request" },
        }),
      );
  }
}
