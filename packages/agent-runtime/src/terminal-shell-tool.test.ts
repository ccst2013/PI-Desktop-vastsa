import { describe, expect, it, vi } from "vitest";
import type { AgentMessage, AgentTool } from "@earendil-works/pi-agent-core";
import type { SshTerminalSnapshot, TerminalContextStamp } from "@pi-desktop/shared";
import { DesktopAgentRuntime } from "./runtime.js";
import { TerminalShellRuntime, terminalToolAllowed } from "./terminal-shell-tool.js";

const binding = { version: 1 as const, connectionId: "connection" };
const stamp: TerminalContextStamp = { generation: "generation-a", targetEpoch: 1, revision: 1, inputEpoch: 0, frameId: "a" };
const snapshot = (phase: SshTerminalSnapshot["phase"] = "ready"): SshTerminalSnapshot => ({
  sessionId: "terminal-chat", connectionId: "connection", connectionName: "Fixture", entry: "fixture:22", phase,
  frames: [{ id: "a", parentId: "", host: "fixture", user: "user", shell: "bash", cwd: "/" }],
  context: { ...stamp }, inputOwner: "user", outputSequence: 0, generationSequence: 1, stateSequence: 1,
});
function port() {
  let current = snapshot();
  let reply: unknown = { ok: true, content: { status: "completed", exitCode: 0, output: "fixture", context: stamp } };
  const calls: Array<{ method: string; params: unknown }> = [];
  const host = { call: async <T>(method: string, params?: unknown): Promise<T> => {
    calls.push({ method, params });
    if (method === "sshTerminal.snapshot") return { snapshot: current } as T;
    if (method === "tools.execute") return reply as T;
    if (method === "tools.abort") throw new Error("Fixture abort unavailable");
    throw new Error(`Unexpected method ${method}`);
  } };
  return { host, calls, change: (next: SshTerminalSnapshot) => { current = next; }, reply: (next: unknown) => { reply = next; } };
}

describe("shared terminal runtime", () => {
  it("captures the environment before generation, never refreshes a command onto a new target", async () => {
    const f = port();
    const uncertain = vi.fn();
    const runtime = new TerminalShellRuntime(f.host, "terminal-chat", () => "turn", uncertain, binding);
    const messages = await runtime.context([]);
    expect(JSON.stringify(messages)).toContain("generation-a");
    f.change({ ...snapshot(), context: { ...stamp, targetEpoch: 2, frameId: "b" } });
    await runtime.tool().execute("call", { command: "printf fixture" });
    expect(f.calls.map((call) => call.method)).toEqual(["sshTerminal.snapshot", "tools.execute"]);
    expect(f.calls[1].params).toMatchObject({ mode: "agent", terminalContext: stamp });
    expect(uncertain).not.toHaveBeenCalled();
  });

  it.each(["menu", "authenticating", "initializing", "user", "unknown", "disconnected"] as const)("does not execute in %s", async (phase) => {
    const f = port(); f.change(snapshot(phase));
    const runtime = new TerminalShellRuntime(f.host, "terminal-chat", () => undefined, vi.fn(), binding);
    await runtime.context([]);
    const result = await runtime.tool().execute("call", { command: "printf forbidden" });
    expect(result.isError).toBe(true);
    expect(f.calls.map((call) => call.method)).toEqual(["sshTerminal.snapshot"]);
  });

  it("marks unknown results as terminating instead of retrying", async () => {
    const f = port(); f.reply({ ok: false, errorCode: "TERMINAL_RESULT_UNKNOWN", content: { status: "unknown" } });
    const uncertain = vi.fn();
    const runtime = new TerminalShellRuntime(f.host, "terminal-chat", () => undefined, uncertain, binding);
    await runtime.context([]);
    const result = await runtime.tool().execute("call", { command: "exit" });
    expect(result.isError).toBe(true);
    expect(uncertain).toHaveBeenCalledWith("call");
    expect(f.calls.filter((call) => call.method === "tools.execute")).toHaveLength(1);
  });

  it("exposes only the serial terminal tool and local conversation controls", async () => {
    const f = port();
    const runtime = new DesktopAgentRuntime({ sessionId: "terminal-chat", mode: "agent", sshTerminal: binding,
      provider: { id: "fixture", name: "Fixture", modelId: "fixture", apiKey: "", authKind: "none", supportsReasoning: false, supportedThinkingLevels: ["off"] },
      thinkingLevel: "off", host: f.host, commandShell: { id: "bash", label: "Fixture", dialect: "posix", available: true, isDefault: false },
      pluginTools: [{ name: "plugin_forbidden", description: "fixture", parameters: { type: "object" } }],
      trustedExtensions: [], subagents: [], onEvent: () => {},
    });
    try {
      const internals = runtime as unknown as { buildToolDefinitions(): AgentTool[]; extensionContext(messages: AgentMessage[]): Promise<AgentMessage[]> };
      const tools = internals.buildToolDefinitions();
      expect(tools.map((tool) => tool.name).sort()).toEqual(["TerminalShell", "asktool", "new_context"].sort());
      expect(tools.find((tool) => tool.name === "TerminalShell")?.executionMode).toBe("sequential");
      for (const name of ["Bash", "Read", "Write", "Browser", "Task", "MCP", "plugin_forbidden"]) expect(terminalToolAllowed(name)).toBe(false);
      await internals.extensionContext([]);
      expect(f.calls.at(-1)?.method).toBe("sshTerminal.snapshot");
      const config = { mode: "agent" as const, provider: { id: "fixture", name: "Fixture", modelId: "fixture", apiKey: "", authKind: "none", supportsReasoning: false, supportedThinkingLevels: ["off" as const] }, thinkingLevel: "off" as const,
        commandShell: { id: "bash" as const, label: "Fixture", dialect: "posix" as const, available: true, isDefault: false }, sshTerminal: binding };
      expect(runtime.firstMismatch(config)).toBeNull();
      expect(runtime.firstMismatch({ ...config, sshTerminal: undefined })).toBe("sshTerminal");
      expect(runtime.firstMismatch({ ...config, sshTerminal: { ...binding, connectionId: "other" } })).toBe("sshTerminal");
    } finally { await runtime.dispose(); }
  });
});

it("preserves split UTF-8 tool output and rejects stale generation chunks", async () => {
  let listener: ((method: string, params: unknown) => void) | undefined;
  const bytes = Buffer.from("中文");
  const host = { onNotification: (fn: typeof listener) => { listener = fn; return () => { listener = undefined; }; },
    call: async <T>(method: string): Promise<T> => {
      if (method === "sshTerminal.snapshot") return { snapshot: snapshot() } as T;
      for (const [sequence, data] of [[1, bytes.subarray(0, 2)], [2, bytes.subarray(2)]] as const) {
        listener?.("terminalShell.output", { sessionId: "terminal-chat", toolCallId: "call", generation: stamp.generation, sequence, data: data.toString("base64") });
      }
      listener?.("terminalShell.output", { sessionId: "terminal-chat", toolCallId: "call", generation: "old", sequence: 3, data: Buffer.from("old").toString("base64") });
      return { ok: true, content: { context: stamp, output: "中文" } } as T;
    } };
  const runtime = new TerminalShellRuntime(host, "terminal-chat", () => undefined, vi.fn(), binding);
  await runtime.context([]);
  const update = vi.fn();
  await runtime.tool().execute("call", { command: "fixture" }, undefined, update);
  expect(update.mock.calls.at(-1)?.[0].details.output).toBe("中文");
});
