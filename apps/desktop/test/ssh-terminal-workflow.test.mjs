import assert from "node:assert/strict";
import test from "node:test";
import { ConnectionWorkflow } from "../src/features/ssh-terminal/workflow.ts";
import { TerminalOutputFeed } from "../src/features/ssh-terminal/output-feed.ts";
import { newerSnapshot, sameInputEnvironment, userInputAllowed } from "../src/features/ssh-terminal/state.ts";
import { sshTerminalMessages } from "../src/features/ssh-terminal/messages.ts";
import { isKnownWorkPanelTab } from "../src/lib/work-panel-tabs.ts";

const connection = { version: 1, id: "saved", name: "Fixture", host: "fixture", port: 22, user: "", auth: "agent", login: "interactive", hasSecret: false };
const summary = { id: "terminal-chat", title: "Fixture", sshTerminal: { version: 1, connectionId: "saved" } };
const snapshot = (overrides = {}) => ({ sessionId: "terminal-chat", context: { generation: "a", targetEpoch: 1, revision: 1, inputEpoch: 0, frameId: "a" }, generationSequence: 1, stateSequence: 1, outputSequence: 0, phase: "ready", inputOwner: "user", ...overrides });
function setup() {
  const calls = [];
  const port = { list: async () => ({ connections: [] }), save: async () => { calls.push("save"); return { connection }; },
    remove: async () => { calls.push("remove"); }, session: async () => { calls.push("session"); return { session: summary }; }, open: async (id) => { calls.push(`open:${id}`); } };
  const workflow = new ConnectionWorkflow(port, () => {}, async (session, current) => { if (current()) calls.push(`select:${session.id}`); }, (session) => { calls.push(`reveal:${session.id}`); });
  return { port, calls, workflow };
}

test("saving and single selection never connect or rebind an ordinary chat", async () => {
  const { workflow, calls } = setup();
  await workflow.save(connection);
  workflow.select("saved");
  assert.deepEqual(calls, ["save"]);
  await workflow.open("saved");
  assert.deepEqual(calls, ["save", "session", "select:terminal-chat", "reveal:terminal-chat", "open:terminal-chat"]);
});

test("late session creation after another selection or view disposal never opens SSH", async () => {
  for (const cancel of ["selection", "dispose"]) {
    const { workflow, port, calls } = setup();
    let resolve;
    port.session = async () => new Promise((done) => { resolve = done; });
    const opening = workflow.open("saved");
    if (cancel === "selection") workflow.select("other"); else workflow.dispose();
    resolve({ session: summary }); await opening;
    assert.deepEqual(calls, []);
  }
});

test("replay and notifications preserve split UTF-8 and reject old connections", () => {
  let bytes = []; let resets = 0;
  const output = new TerminalOutputFeed("terminal-chat", (chunk) => { bytes.push(...chunk); }, () => { bytes = []; resets++; });
  const event = (sequence, data, generation = "a") => ({ sessionId: "terminal-chat", generation, sequence, data: Buffer.from(data).toString("base64") });
  const utf8 = Buffer.from("中文");
  output.event(event(2, utf8.subarray(2)));
  output.attach({ snapshot: snapshot({ outputSequence: 1 }), replay: utf8.subarray(0, 2).toString("base64") });
  assert.equal(Buffer.from(bytes).toString(), "中文");
  output.event(event(2, "duplicate"));
  output.event({ ...event(3, "wrong session"), sessionId: "other" });
  output.attach({ snapshot: snapshot({ context: { ...snapshot().context, generation: "b" }, generationSequence: 2 }), replay: Buffer.from("B").toString("base64") });
  output.event(event(3, "old-A"));
  output.attach({ snapshot: snapshot(), replay: Buffer.from("old replay").toString("base64") });
  assert.equal(Buffer.from(bytes).toString(), "B");
  assert.equal(resets, 2);
});

test("output gaps request bounded replay and old snapshots cannot replace current state", () => {
  let gaps = 0; const output = new TerminalOutputFeed("terminal-chat", () => {}, () => {}, () => { gaps++; });
  output.attach({ snapshot: snapshot(), replay: "" });
  output.event({ sessionId: "terminal-chat", generation: "a", sequence: 3, data: "eA==" });
  assert.equal(gaps, 1);
  const current = snapshot({ stateSequence: 4 });
  assert.equal(newerSnapshot(current, snapshot({ stateSequence: 3 })), false);
  assert.equal(newerSnapshot(current, snapshot({ context: { ...current.context, generation: "old" }, generationSequence: 0 })), false);
  assert.equal(newerSnapshot(current, snapshot({ context: { ...current.context, generation: "b" }, generationSequence: 2 })), true);
});

test("input cannot cross environment changes or Agent/initialization ownership", () => {
  const current = snapshot();
  assert.equal(sameInputEnvironment(current, current.context), true);
  for (const phase of ["agent", "initializing", "disconnected"]) assert.equal(userInputAllowed(snapshot({ phase })), false);
  assert.equal(sameInputEnvironment(snapshot({ context: { ...current.context, targetEpoch: 2 } }), current.context), false);
  assert.equal(sameInputEnvironment(snapshot({ context: { ...current.context, frameId: "b" } }), current.context), false);
});

test("all shipped locales cover every terminal key and state", () => {
  const shape = (value, prefix = "") => Object.entries(value).flatMap(([key, child]) => typeof child === "string" ? [`${prefix}${key}`] : shape(child, `${prefix}${key}.`)).sort();
  for (const locale of ["en", "zh-CN", "zh-TW", "de", "es", "fr", "ko", "pt-BR", "tr"]) {
    const messages = sshTerminalMessages(locale);
    assert.deepEqual(shape(messages), shape(sshTerminalMessages("en")), locale);
    assert.ok(messages.enableHint.length > 10);
  }
});

test("terminal tabs retain only the session-bound resource", () => {
  assert.equal(isKnownWorkPanelTab({ id: "ssh-terminal:terminal-chat", kind: "ssh-terminal", resource: "terminal-chat" }), true);
});
