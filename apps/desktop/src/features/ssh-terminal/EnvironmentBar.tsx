import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import type { SshTerminalSnapshot } from "@pi-desktop/shared";
import { useAppStore } from "../../stores/app-store";
import { Button } from "../../components/ui";
import { sshTerminalApi } from "./api";
import { newerSnapshot } from "./state";
import "./ssh-terminal.css";

export function EnvironmentSummary({ snapshot }: { snapshot: SshTerminalSnapshot | null }) {
  const { t } = useTranslation("sshTerminal");
  return <div className="ssh-environment-summary" role="status">
    <div><span className="ssh-terminal-hint">{t("entry")}:</span> {snapshot?.entry ?? "SSH"}</div>
    <div title={t("reported")}><span className="ssh-terminal-hint">{t("current")}:</span> {snapshot?.frames.length ? snapshot.frames.map((f) => `${f.user}@${f.host} · ${f.shell} · ${f.cwd}`).join(" → ") : t("manual")}</div>
    <span className={`ssh-phase${snapshot?.phase === "ready" ? " is-ready" : ""}`}>{t(`phase.${snapshot?.phase ?? "disconnected"}`)}</span>
    <span className="ssh-terminal-hint">{t("inputOwner")}: {t(`owner.${snapshot?.inputOwner ?? "none"}`)} · {t("reported")}</span>
  </div>;
}

export function SshChatEnvironment() {
  const id = useAppStore((s) => s.activeSessionId);
  const bound = useAppStore((s) => s.sessions.find((item) => item.id === s.activeSessionId)?.sshTerminal);
  const [snapshot, setSnapshot] = useState<SshTerminalSnapshot | null>(null);
  const { t } = useTranslation("sshTerminal");
  useEffect(() => {
    let live = true;
    setSnapshot(null);
    if (!id || !bound) return;
    const apply = (next: SshTerminalSnapshot) => {
      if (live && next.sessionId === id) setSnapshot((current) => newerSnapshot(current, next) ? next : current);
    };
    const off = sshTerminalApi.onChanged(apply);
    void sshTerminalApi.snapshot(id).then(({ snapshot }) => apply(snapshot)).catch(() => {});
    return () => { live = false; off(); };
  }, [id, bound?.connectionId]);
  if (!bound || !id) return null;
  return <div className="ssh-chat-environment"><EnvironmentSummary snapshot={snapshot} />
    <Button size="sm" variant="ghost" onClick={() => useAppStore.getState().openWorkPanelTabForSession(id, {
      id: `ssh-terminal:${id}`, kind: "ssh-terminal", resource: id,
    })}>{t("terminals")}</Button>
  </div>;
}
