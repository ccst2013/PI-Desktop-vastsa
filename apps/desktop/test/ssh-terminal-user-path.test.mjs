import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createRequire } from "node:module";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { join } from "node:path";
import test from "node:test";
import { loadStyles } from "./helpers/styles.mjs";
import { repositoryRoot, resolveElectronBinary } from "../../../scripts/e2e/boot.mjs";

const root = repositoryRoot();
const { build } = createRequire(join(root, "packages/agent-runtime/package.json"))("esbuild");
const fixture = String.raw`
import React from "react";
import { createRoot } from "react-dom/client";
import { flushSync } from "react-dom";
import i18n from "i18next";
import { initReactI18next } from "react-i18next";
import { IPC } from "@pi-desktop/shared";
import { ConnectionSection } from "../../apps/desktop/src/features/ssh-terminal/ConnectionSection";
import { TerminalPanel } from "../../apps/desktop/src/features/ssh-terminal/TerminalPanel";
import { sshTerminalMessages } from "../../apps/desktop/src/features/ssh-terminal/messages";
import { useAppStore } from "../../apps/desktop/src/stores/app-store";
await i18n.use(initReactI18next).init({ lng: "en", resources: { en: { sshTerminal: sshTerminalMessages("en") } }, interpolation: { escapeValue: false } });
const calls = [], listeners = new Map();
let connections = [], sequence = 1;
let snapshot = { sessionId: "terminal-chat", connectionId: "saved", connectionName: "Fixture", entry: "bastion:22", phase: "menu", frames: [], context: { generation: "gen-a", targetEpoch: 1, revision: 1, inputEpoch: 0, frameId: "" }, inputOwner: "user", outputSequence: 0, generationSequence: 1, stateSequence: 1 };
const summary = { id: "terminal-chat", title: "Fixture", mode: "agent", permissionMode: "ask", sshTerminal: { version: 1, connectionId: "saved" } };
function emit(phase, frames = snapshot.frames) {
  snapshot = { ...snapshot, phase, frames, stateSequence: ++sequence, inputOwner: phase === "agent" ? "agent" : phase === "disconnected" ? "none" : "user" };
  if (frames.length) snapshot.context = { ...snapshot.context, frameId: frames.at(-1).id };
  for (const listener of listeners.get(IPC.event.sshTerminalChanged) ?? []) listener(snapshot);
}
window.piDesktop = { platform: "darwin", channels: IPC, on(channel, listener) {
  const list = listeners.get(channel) ?? new Set(); list.add(listener); listeners.set(channel, list); return () => list.delete(listener);
}, async invoke(channel, input) {
  calls.push({ channel, input });
  let data;
  switch (channel) {
    case IPC.invoke.sshTerminalList: data = { connections }; break;
    case IPC.invoke.sshTerminalSave: connections = [{ ...input, id: "saved", version: 1, hasSecret: false }]; data = { connection: connections[0] }; break;
    case IPC.invoke.sshTerminalSession: data = { session: summary }; break;
    case IPC.invoke.sshTerminalOpen: emit("menu"); data = { snapshot }; break;
    case IPC.invoke.sshTerminalAttach: data = { snapshot: structuredClone(snapshot), replay: btoa("manual bastion fixture\r\n") }; break;
    case IPC.invoke.sshTerminalResize: data = { ok: true }; break;
    case IPC.invoke.sshTerminalInput: snapshot = { ...snapshot, context: { ...snapshot.context, inputEpoch: snapshot.context.inputEpoch + 1 } }; data = { ok: true }; break;
    case IPC.invoke.sshTerminalInitialize: snapshot = { ...snapshot, context: { ...snapshot.context, targetEpoch: 2, revision: 2 } }; emit("ready", [{ id: "target-a", parentId: "", host: "target-A", user: "fixture-user", shell: "bash", cwd: "/tmp" }]); data = { ok: true }; break;
    case IPC.invoke.sshTerminalInterrupt: emit("unknown"); data = { ok: true }; break;
    case IPC.invoke.sshTerminalClose: emit("disconnected"); data = { ok: true }; break;
    default: throw new Error("Unexpected IPC " + channel);
  }
  return { ok: true, data };
} };
let selections = [], reveals = [];
useAppStore.setState({ sessions: [{ id: "local-chat", title: "Local" }], activeSessionId: "local-chat", refreshSessions: async () => useAppStore.setState({ sessions: [summary] }), selectSession: async (id) => { selections.push(id); useAppStore.setState({ activeSessionId: id }); }, openWorkPanelTabForSession: (id, tab) => { reveals.push({ id, tab }); } });
const view = createRoot(document.getElementById("root"));
const frame = () => new Promise(requestAnimationFrame);
async function settle() { await frame(); await frame(); }
function check(condition, message) { if (!condition) throw new Error(message + " state=" + document.querySelector('.ssh-phase')?.textContent + " calls=" + JSON.stringify(calls.map(x=>x.channel))); }
async function until(predicate, message) { for (let n=0;n<180;n++) { if (predicate()) return; await frame(); } check(false, message); }
const button = (label) => [...document.querySelectorAll("button")].find(node => node.textContent.trim() === label);
function input(node, value) { flushSync(() => { Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value").set.call(node,value); node.dispatchEvent(new Event("input",{bubbles:true})); }); }
function choose(node, value) { flushSync(() => { Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype,"value").set.call(node,value); node.dispatchEvent(new Event("change",{bubbles:true})); }); }
window.sshTerminalProbe = async () => {
  flushSync(() => view.render(React.createElement(ConnectionSection)));
  await until(() => document.querySelector('[aria-label="Add SSH connection"]'), "connection section missing");
  document.querySelector('[aria-label="Add SSH connection"]').click();
  await until(() => document.querySelector('[role="dialog"]'), "connection dialog missing");
  const dialog = document.querySelector('[role="dialog"]');
  const inputs = dialog.querySelectorAll("input");
  input(inputs[0], "Fixture"); input(inputs[1], "bastion");
  choose(dialog.querySelectorAll("select")[1], "interactive");
  check(!dialog.textContent.includes("Initial absolute directory"), "bastion offered initial directory");
  const controls = dialog.querySelectorAll('input,select,button');
  controls[controls.length-1].focus(); controls[controls.length-1].dispatchEvent(new KeyboardEvent("keydown",{key:"Tab",bubbles:true,cancelable:true}));
  check(document.activeElement === controls[0], "dialog focus escaped");
  dialog.querySelector("form").dispatchEvent(new Event("submit",{bubbles:true,cancelable:true}));
  await until(() => !document.querySelector('[role="dialog"]') && document.querySelector('.ssh-connection-link'), "configuration save failed");
  check(!calls.some(x=>x.channel===IPC.invoke.sshTerminalOpen), "saving connected SSH");
  const link = document.querySelector('.ssh-connection-link'); link.click(); await settle();
  check(selections.length===0 && !calls.some(x=>x.channel===IPC.invoke.sshTerminalSession), "single selection rebound local chat");
  link.dispatchEvent(new MouseEvent("dblclick",{bubbles:true}));
  await until(() => calls.some(x=>x.channel===IPC.invoke.sshTerminalOpen), "double click did not open terminal");
  check(selections.join()==="terminal-chat" && reveals[0].tab.kind==="ssh-terminal", "dedicated session binding missing");
  flushSync(() => view.render(React.createElement(TerminalPanel,{sessionId:"terminal-chat"})));
  await until(() => document.querySelector('.ssh-phase')?.textContent.includes("Select a machine"), "menu state missing");
  check(!button("I am in a target Shell — enable Agent"), "menu allowed initialization");
  check(!calls.some(x=>x.channel===IPC.invoke.sshTerminalInitialize), "menu received probe");
  emit("unintegrated");
  await until(() => button("I am in a target Shell — enable Agent"), "manual handoff missing");
  button("I am in a target Shell — enable Agent").click();
  await until(() => document.querySelector('.ssh-phase')?.textContent==="Shell ready", "Shell handshake not reflected");
  check(document.body.textContent.includes("fixture-user@target-A") && document.body.textContent.includes("bastion:22"), "entry and target were conflated");
  emit("agent"); await settle();
  const before = calls.filter(x=>x.channel===IPC.invoke.sshTerminalInput).length;
  document.querySelector('.xterm-helper-textarea').dispatchEvent(new KeyboardEvent("keydown",{key:"x",bubbles:true,cancelable:true})); await settle();
  check(calls.filter(x=>x.channel===IPC.invoke.sshTerminalInput).length===before, "user input mixed into Agent lease");
  check(button("Interrupt and take over"), "takeover control missing");
  button("Interrupt and take over").click();
  await until(() => calls.some(x=>x.channel===IPC.invoke.sshTerminalInterrupt), "takeover not requested");
  await until(() => button("Disconnect") && !button("Disconnect").disabled, "takeover action did not settle");
  button("Disconnect").click();
  await until(() => button("Connect"), "disconnect did not retain manual reconnect");
  const opens = calls.filter(x=>x.channel===IPC.invoke.sshTerminalOpen).length;
  flushSync(() => view.render(null));
  flushSync(() => view.render(React.createElement(TerminalPanel,{sessionId:"terminal-chat"}))); await settle();
  check(calls.filter(x=>x.channel===IPC.invoke.sshTerminalOpen).length===opens, "view restore auto-reconnected");
  check(document.querySelector('.ssh-terminal-panel').scrollWidth<=document.querySelector('.ssh-terminal-panel').clientWidth, "terminal panel overflows narrow width");
  flushSync(() => view.render(null));
  return { passed: true };
};
`;

test("shared SSH terminal connection and manual bastion user path in isolated Electron", { timeout: 60_000 }, async () => {
  const scratch = process.env.PI_SCRATCH_DIR;
  assert.ok(scratch, "PI_SCRATCH_DIR is required for isolated test artifacts");
  const temp = await mkdtemp(join(scratch, "ssh-ui-"));
  try {
    await build({ stdin: { contents: fixture, resolveDir: join(root, "scripts/e2e"), sourcefile: "ssh-terminal-probe.tsx", loader: "tsx" },
      loader: { ".css": "empty", ".png": "dataurl", ".gif": "dataurl" }, outfile: join(temp, "renderer.js"), bundle: true, platform: "browser", format: "esm", jsx: "automatic",
      define: { "process.env.NODE_ENV": '"production"', "import.meta.env.DEV": "false" },
      alias: { "@pi-desktop/shared": join(root,"packages/shared/src"), react: join(root,"apps/desktop/node_modules/react"), "react-dom": join(root,"apps/desktop/node_modules/react-dom"), i18next: join(root,"apps/desktop/node_modules/i18next"), "react-i18next": join(root,"apps/desktop/node_modules/react-i18next") },
      nodePaths: [join(root,"apps/desktop/node_modules")], });
    const css = (await loadStyles()).replace(/@theme(?: inline)?\s*\{/g, ":root {");
    await writeFile(join(temp,"renderer.css"), css + await readFile(join(root,"apps/desktop/src/features/ssh-terminal/ssh-terminal.css"),"utf8") + await readFile(join(root,"apps/desktop/node_modules/@xterm/xterm/css/xterm.css"),"utf8"));
    await writeFile(join(temp,"index.html"), '<!doctype html><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src \'self\'; style-src \'self\' \'unsafe-inline\'; img-src \'self\' data:"><link rel="stylesheet" href="renderer.css"><div id="root" style="height:740px"></div><script type="module" src="renderer.js"></script>');
    await writeFile(join(temp,"main.cjs"), `const {app,BrowserWindow,session}=require("electron");const path=require("node:path");app.setPath("userData",path.join(__dirname,"profile"));app.whenReady().then(async()=>{session.defaultSession.webRequest.onBeforeRequest({urls:["http://*/*","https://*/*","ws://*/*","wss://*/*"]},(_d,cb)=>cb({cancel:true}));const win=new BrowserWindow({show:false,width:400,height:800,webPreferences:{sandbox:true,contextIsolation:true,nodeIntegration:false,backgroundThrottling:false}});try{await win.loadFile(path.join(__dirname,"index.html"));console.log("SSH_PROBE "+JSON.stringify(await win.webContents.executeJavaScript("window.sshTerminalProbe()")));app.exit(0);}catch(e){console.error(e?.stack??e);app.exit(1);}});`);
    const env = { ...process.env }; delete env.ELECTRON_RUN_AS_NODE;
    const child = spawn(resolveElectronBinary(root).electronBinary, [join(temp,"main.cjs")], { env, stdio: ["ignore","pipe","pipe"] });
    let output = "";
    for (const stream of [child.stdout,child.stderr]) { stream.setEncoding("utf8"); stream.on("data",chunk=>{ output=(output+chunk).slice(-16_000); }); }
    const timer = setTimeout(()=>child.kill("SIGTERM"),45_000);
    let code;
    try { code=await new Promise((resolve,reject)=>{child.once("error",reject);child.once("close",resolve);}); } finally { clearTimeout(timer); }
    assert.equal(code,0,output);
    assert.ok(output.includes('SSH_PROBE {"passed":true}'),output);
  } finally { await rm(temp,{recursive:true,force:true}); }
});
