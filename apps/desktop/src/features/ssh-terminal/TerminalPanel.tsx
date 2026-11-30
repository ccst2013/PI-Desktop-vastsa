import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import type { SshTerminalSnapshot } from "@pi-desktop/shared";
import { Button } from "../../components/ui";
import { sshTerminalApi } from "./api";
import { EnvironmentSummary } from "./EnvironmentBar";
import { TerminalOutputFeed } from "./output-feed";
import { newerSnapshot, sameInputEnvironment, userInputAllowed } from "./state";
import "@xterm/xterm/css/xterm.css";
import "./ssh-terminal.css";

export function TerminalPanel({ sessionId }: { sessionId: string }) {
  const { t } = useTranslation("sshTerminal");
  const element = useRef<HTMLDivElement>(null);
  const [snapshot, setSnapshot] = useState<SshTerminalSnapshot | null>(null);
  const current = useRef<SshTerminalSnapshot | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const lifetime = useRef(0);
  const reload = useRef<() => Promise<void>>(async () => {});
  useEffect(() => {
    const own = ++lifetime.current;
    let live = true;
    let attachRevision = 0;
    let attaching = false;
    let inputFailed = false;
    let queuedBytes = 0;
    let inputQueue: Promise<unknown> = Promise.resolve();
    current.current = null;
    setSnapshot(null); setError(""); setBusy(false);
    const terminal = new Terminal({
      cursorBlink: true, scrollback: 5000, allowProposedApi: false, disableStdin: true,
      // A monospace terminal needs an explicit rhythm; inheriting document line
      // height is what made rows look uneven next to the frame.
      lineHeight: 1.2, letterSpacing: 0, fontSize: 13,
    });
    const fit = new FitAddon(); terminal.loadAddon(fit);
    if (element.current) terminal.open(element.current);
    const theme = () => {
      if (!element.current || !live) return;
      const style = getComputedStyle(element.current);
      const mono = getComputedStyle(document.documentElement).getPropertyValue("--font-mono").trim();
      terminal.options.fontFamily = mono || style.fontFamily;
      const size = parseFloat(style.fontSize);
      if (Number.isFinite(size) && size > 0) terminal.options.fontSize = size;
      // Only the base colors were mapped, so ANSI output (ls, git, top) fell back
      // to defaults whose contrast did not match the app's palette.
      terminal.options.theme = {
        background: style.backgroundColor, foreground: style.color, cursor: style.color,
        selectionBackground: style.getPropertyValue("--ds-bg-hover")?.trim() || undefined,
        black: "#1c1c1c", red: "#e05661", green: "#4fbf6f", yellow: "#d9a94f",
        blue: "#5a9bd4", magenta: "#b478d6", cyan: "#4fb3bf", white: "#d8d8d8",
        brightBlack: "#6b6b6b", brightRed: "#ff7b86", brightGreen: "#6fdd8b",
        brightYellow: "#f0c674", brightBlue: "#7fb8ea", brightMagenta: "#cf9bea",
        brightCyan: "#6fd3df", brightWhite: "#ffffff",
      };
    };
    theme();
    const themeObserver = new MutationObserver(theme);
    themeObserver.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme", "style", "class"] });
    const output = new TerminalOutputFeed(sessionId, (bytes) => { if (live) terminal.write(bytes); },
      () => { if (live) terminal.reset(); }, () => { if (live && !attaching) queueMicrotask(() => { if (live) void attach(); }); });
    const apply = (next: SshTerminalSnapshot) => {
      if (!live || next.sessionId !== sessionId || !newerSnapshot(current.current, next)) return false;
      current.current = next; setSnapshot(next);
      terminal.options.disableStdin = !userInputAllowed(next);
      return true;
    };
    const attach = async () => {
      const request = ++attachRevision;
      attaching = true;
      // Fit before asking for state: the exported screen is sized by the Host
      // PTY, and a mismatch between that size and this viewport is exactly what
      // wraps and shifts lines. The Host adopts these dimensions instead.
      if (element.current?.clientWidth) fit.fit();
      output.prepare();
      try {
        const reply = await sshTerminalApi.attach(sessionId, { rows: terminal.rows, cols: terminal.cols });
        if (!live || request !== attachRevision) return;
        if (current.current && reply.snapshot.generationSequence < current.current.generationSequence) return;
        output.attach(reply); apply(reply.snapshot); inputFailed = false;
      } catch (e) {
        if (live && request === attachRevision) setError(e instanceof Error ? e.message : t("error"));
      } finally { if (request === attachRevision) attaching = false; }
    };
    reload.current = attach;
    const offOutput = sshTerminalApi.onOutput((data) => {
      if (!live) return;
      try { output.event(data); } catch { setError(t("error")); }
    });
    const offChanged = sshTerminalApi.onChanged((next) => {
      const previous = current.current;
      if (!apply(next)) return;
      if ((!previous || previous.context.generation !== next.context.generation) && !attaching) void attach();
    });
    const data = terminal.onData((text) => {
      const state = current.current;
      if (!live || inputFailed || !userInputAllowed(state)) return;
      if (queuedBytes + text.length > 4096) { inputFailed = true; setError(t("inputDiscarded")); return; }
      const stamp = { ...state.context };
      queuedBytes += text.length;
      inputQueue = inputQueue.then(async () => {
        if (!live || inputFailed) return;
        if (!sameInputEnvironment(current.current, stamp) || current.current?.context.revision !== stamp.revision) {
          inputFailed = true; setError(t("inputDiscarded")); return;
        }
        await sshTerminalApi.input(sessionId, text, stamp);
      }).catch((e: unknown) => {
        inputFailed = true;
        if (live) setError(e instanceof Error ? e.message : t("error"));
      }).finally(() => { queuedBytes -= text.length; });
    });
    const size = terminal.onResize(({ rows, cols }) => {
      const state = current.current;
      if (!state || !live || state.phase === "disconnected") return;
      const generation = state.context.generation;
      void sshTerminalApi.resize(sessionId, rows, cols, generation).catch((e: unknown) => {
        if (live && current.current?.context.generation === generation) setError(e instanceof Error ? e.message : t("error"));
      });
    });
    const observer = new ResizeObserver(() => { if (live && element.current?.clientWidth) fit.fit(); });
    if (element.current) observer.observe(element.current);
    void attach();
    return () => {
      live = false; attachRevision++;
      if (lifetime.current === own) { lifetime.current++; reload.current = async () => {}; }
      offChanged(); offOutput(); data.dispose(); size.dispose(); observer.disconnect(); themeObserver.disconnect(); terminal.dispose();
      // View detach only: the Host keeps owning this PTY.
    };
  }, [sessionId, t]);
  const action = async (perform: () => Promise<unknown>) => {
    if (busy) return;
    const own = lifetime.current;
    setBusy(true); setError("");
    try { await perform(); if (own === lifetime.current) await reload.current(); }
    catch (e) { if (own === lifetime.current) setError(e instanceof Error ? e.message : t("error")); }
    finally { if (own === lifetime.current) setBusy(false); }
  };
  return <section className="ssh-terminal-panel" aria-label={t("terminals")}>
    <EnvironmentSummary snapshot={snapshot} />
    <div className="ssh-terminal-toolbar">
      {!snapshot || snapshot.phase === "disconnected" ? <Button size="sm" disabled={busy} onClick={() => void action(() => sshTerminalApi.open(sessionId))}>{t("connect")}</Button> : <>
        <Button size="sm" variant="ghost" disabled={busy} onClick={() => void action(() => sshTerminalApi.close(sessionId, snapshot.context.generation))}>{t("disconnect")}</Button>
        {["unintegrated", "unknown"].includes(snapshot.phase) && <Button size="sm" title={t("enableHint")} disabled={busy} onClick={() => void action(() => sshTerminalApi.initialize(sessionId, snapshot.context))}>{t("enable")}</Button>}
        {["agent", "unknown", "initializing"].includes(snapshot.phase) && <Button size="sm" title={t("takeoverHint")} disabled={busy} onClick={() => void action(() => sshTerminalApi.interrupt(sessionId, snapshot.context.generation))}>{t("takeover")}</Button>}
      </>}
      {error && snapshot && snapshot.phase !== "disconnected" && <Button size="sm" variant="ghost" disabled={busy} onClick={() => void action(() => reload.current())}>{t("refresh")}</Button>}
    </div>
    {snapshot?.phase !== "ready" && snapshot?.phase !== "agent" && <p className="ssh-terminal-hint">{t("enableHint")}</p>}
    {error && <p role="alert" className="ssh-terminal-error">{error}</p>}
    <div className="ssh-terminal-viewport" ref={element} />
  </section>;
}
