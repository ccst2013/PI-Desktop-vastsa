import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { SshTerminalConnection } from "@pi-desktop/shared";
import { Button, TooltipButton } from "../../components/ui";
import { IconPlus, IconTerminal } from "../../components/icons";
import { useAppStore } from "../../stores/app-store";
import { sshTerminalApi } from "./api";
import { ConnectionDialog } from "./ConnectionDialog";
import { ConnectionWorkflow, type ConnectionState } from "./workflow";
import "./ssh-terminal.css";

export function ConnectionSection() {
  const { t } = useTranslation("sshTerminal");
  const [state, setState] = useState<ConnectionState>({ connections: [] });
  const [editing, setEditing] = useState<SshTerminalConnection | null | undefined>(undefined);
  const [removing, setRemoving] = useState<string>();
  const [error, setError] = useState("");
  const workflow = useRef<ConnectionWorkflow | null>(null);
  useEffect(() => {
    let live = true;
    const service = new ConnectionWorkflow(sshTerminalApi, setState, async (session, current) => {
      const store = useAppStore.getState();
      await store.refreshSessions();
      if (current()) await store.selectSession(session.id);
    }, (session) => useAppStore.getState().openWorkPanelTabForSession(session.id, {
      id: `ssh-terminal:${session.id}`, kind: "ssh-terminal", resource: session.id, label: session.title,
    }));
    workflow.current = service;
    void service.load().catch((e: unknown) => { if (live) setError(e instanceof Error ? e.message : t("error")); });
    return () => { live = false; service.dispose(); workflow.current = null; };
  }, [t]);
  const open = (id: string) => {
    const store = useAppStore.getState();
    const current = store.sessions.find((s) => s.id === store.activeSessionId);
    setError("");
    void workflow.current?.open(id, current?.providerId, current?.modelId).catch((e: unknown) => setError(e instanceof Error ? e.message : t("error")));
  };
  return <section className="ssh-connection-section" aria-label={t("terminals")}>
    <div className="sidebar-list-toolbar"><span className="sidebar-list-label">{t("terminals")}</span>
      <TooltipButton type="button" tooltip={t("add")} ariaLabel={t("add")} onClick={() => setEditing(null)}><IconPlus size={14} /></TooltipButton>
    </div>
    {!state.connections.length && <p className="ssh-terminal-hint">{t("empty")}</p>}
    {state.connections.map((connection) => <div key={connection.id}
      className={`thread-item ssh-connection-row${state.selected === connection.id ? " active" : ""}`}>
      <button type="button" className="thread-item-main ssh-connection-link"
        aria-pressed={state.selected === connection.id} aria-label={`${t("select")}: ${connection.name}`} title={`${connection.host}:${connection.port}`}
        disabled={!!state.opening} onClick={() => workflow.current?.select(connection.id)} onDoubleClick={() => open(connection.id)}>
        <IconTerminal size={14} />
        <span className="thread-item-title">{connection.name}</span>
        <span className="thread-item-source">{connection.login === "interactive" ? t("interactive") : t("shell")}</span>
      </button>
      {state.selected === connection.id && <div className="ssh-connection-actions">
        <Button type="button" variant="ghost" size="sm" disabled={!!state.opening} onClick={() => open(connection.id)}>{t("connect")}</Button>
        <Button type="button" variant="ghost" size="sm" onClick={() => setEditing(connection)}>{t("edit")}</Button>
        <Button type="button" variant="ghost" size="sm" onClick={() => setRemoving(connection.id)}>{t("remove")}</Button>
      </div>}
    </div>)}
    {removing && <div className="ssh-terminal-hint" role="group" aria-label={t("remove")}>
      <p>{t("confirmRemove")}</p><Button size="sm" onClick={() => {
        setError(""); void workflow.current?.remove(removing).then(() => setRemoving(undefined)).catch((e: unknown) => setError(e instanceof Error ? e.message : t("error")));
      }}>{t("remove")}</Button><Button size="sm" variant="ghost" onClick={() => setRemoving(undefined)}>{t("cancel")}</Button>
    </div>}
    {error && <p className="ssh-terminal-error" role="alert">{error}</p>}
    {editing !== undefined && <ConnectionDialog connection={editing ?? undefined} onClose={() => setEditing(undefined)}
      save={async (input) => { await workflow.current?.save(input); }} />}
  </section>;
}
