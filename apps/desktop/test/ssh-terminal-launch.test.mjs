import assert from "node:assert/strict";
import test from "node:test";
import { register } from "node:module";
import { readFile } from "node:fs/promises";
import { IPC } from "@pi-desktop/shared";
register(new URL("./helpers/ts-import-hooks.mjs", import.meta.url));
const { terminalSessionLaunch } = await import("../electron/main/runtime/ssh-terminal-launch.ts");
const { registerSshTerminalIpc } = await import("../electron/main/ipc/ssh-terminal-ipc.ts");

test("terminal launch has local model orchestration but no local machine capabilities", () => {
  const provider = { id: "fixture", name: "Fixture", modelId: "fixture", apiKey: "", authKind: "none" };
  const launch = terminalSessionLaunch({ sessionId: "session", sshTerminal: { version: 1, connectionId: "saved" }, provider,
    thinkingLevel: "off", infiniteProviderRetry: false, fastMode: false });
  assert.equal(launch.providerId, "fixture");
  assert.equal(launch.projectPath, undefined);
  assert.equal(launch.sidecarParams.mode, "agent");
  assert.equal(launch.sidecarParams.backgroundJobContinuationEnabled, false);
  assert.equal(launch.sidecarParams.pluginModelContextEnabled, false);
  assert.deepEqual(launch.sidecarParams.pluginTools, []);
  assert.deepEqual(launch.sidecarParams.pluginSkills, []);
  assert.deepEqual(launch.sidecarParams.trustedExtensions, []);
  assert.deepEqual(launch.sidecarParams.subagents, []);
  assert.equal(launch.sidecarParams.computerUseEnabled, false);
  assert.equal(launch.sidecarParams.codemodeEnabled, false);
});

test("terminal IPC is user-main-window-only and forwards through Host", async () => {
  const handlers = new Map(), calls = [];
  registerSshTerminalIpc({ registrar: { handle() { throw new Error("generic handler must not grant terminal access"); },
    handleWithEvent(channel, fn) { handlers.set(channel, fn); }, assertMainWindowSender(event) { if (event.id !== "main") throw new Error("PERMISSION_DENIED"); } },
    getHost: () => ({ call: async (method, params) => { calls.push({ method, params }); return { ok: true }; } }) });
  assert.equal(handlers.size, 12);
  for (const handler of handlers.values()) await assert.rejects(handler({ id: "plugin" }, {}), /PERMISSION_DENIED/);
  assert.equal(calls.length, 0);
  await handlers.get(IPC.invoke.sshTerminalInput)({ id: "main" }, { sessionId: "session", generation: "generation", context: {}, data: "fixture" });
  assert.equal(calls[0].method, "sshTerminal.input");
});

test("Main resolves terminal launch before local workspace, MCP and extensions", async () => {
  const source = await readFile(new URL("../electron/main/runtime/session-launch.ts", import.meta.url), "utf8");
  const entry = source.indexOf("async function resolveAgentRuntimeLaunch");
  const terminal = source.indexOf("return terminalSessionLaunch", entry);
  assert.ok(terminal > entry);
  for (const marker of ["await isolatedWorkspaceRoot", "await loadInstructionChain", "await refreshUserMcp", "await activeUserSkills", "await catalogFor"]) {
    assert.ok(source.indexOf(marker, entry) > terminal, marker);
  }
});
