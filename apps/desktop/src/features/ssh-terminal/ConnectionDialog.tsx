import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { SshTerminalConnection, SshTerminalConnectionInput } from "@pi-desktop/shared";
import { useBlockingOverlay } from "../../lib/blocking-overlay";
import { Button, Field, Input, OverlayBackdrop, PasswordInput, Select, portalOverlay } from "../../components/ui";

export function ConnectionDialog({ connection, save, onClose }: {
  connection?: SshTerminalConnection;
  save: (input: SshTerminalConnectionInput) => Promise<void>;
  onClose: () => void;
}) {
  useBlockingOverlay();
  const { t } = useTranslation("sshTerminal");
  const [input, setInput] = useState<SshTerminalConnectionInput>(() => ({
    name: connection?.name ?? "", host: connection?.host ?? "", port: connection?.port ?? 22,
    user: connection?.user ?? "", auth: connection?.auth ?? "agent", login: connection?.login ?? "shell",
    ...(connection?.id ? { id: connection.id } : {}), identityFile: connection?.identityFile,
    initialDirectory: connection?.initialDirectory,
  }));
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const dialog = useRef<HTMLDivElement>(null);
  const focus = useRef<HTMLInputElement>(null);
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    const previous = document.activeElement as HTMLElement | null;
    focus.current?.focus();
    return () => { mounted.current = false; requestAnimationFrame(() => previous?.isConnected && previous.focus()); };
  }, []);
  const change = <K extends keyof SshTerminalConnectionInput>(key: K, value: SshTerminalConnectionInput[K]) => setInput((old) => ({ ...old, [key]: value }));
  const submit = async () => {
    if (busy) return;
    setBusy(true); setError("");
    try {
      await save({ ...input, name: input.name.trim(), host: input.host.trim(), user: input.user.trim(),
        identityFile: input.auth === "key" ? input.identityFile?.trim() : undefined,
        initialDirectory: input.login === "shell" ? input.initialDirectory?.trim() || undefined : undefined,
        ...(input.auth === "password" && password ? { password } : {}) });
      setPassword(""); if (mounted.current) onClose();
    } catch (e) { if (mounted.current) setError(e instanceof Error ? e.message : t("error")); }
    finally { if (mounted.current) setBusy(false); }
  };
  return portalOverlay(<OverlayBackdrop className="overlay" role="presentation" onClick={(e) => { if (!busy && e.target === e.currentTarget) onClose(); }}>
    <div ref={dialog} className="dialog ssh-connection-dialog" role="dialog" aria-modal="true" aria-labelledby="ssh-connection-title"
      onKeyDown={(e) => {
        e.stopPropagation();
        if (e.key === "Escape" && !busy) { e.preventDefault(); onClose(); }
        if (e.key !== "Tab") return;
        const controls = dialog.current?.querySelectorAll<HTMLElement>('input:not([disabled]),select:not([disabled]),button:not([disabled])');
        if (!controls?.length) return;
        const first = controls[0], last = controls[controls.length - 1];
        if (e.shiftKey && document.activeElement === first) { e.preventDefault(); last.focus(); }
        else if (!e.shiftKey && document.activeElement === last) { e.preventDefault(); first.focus(); }
      }}>
      <h2 id="ssh-connection-title">{t(connection ? "edit" : "add")}</h2>
      <form className="ssh-connection-fields" onSubmit={(e) => { e.preventDefault(); void submit(); }}>
        <Field label={t("name")}><Input ref={focus} required maxLength={120} value={input.name} disabled={busy} onChange={(e) => change("name", e.target.value)} /></Field>
        <Field label={t("host")}><Input required maxLength={255} value={input.host} disabled={busy} onChange={(e) => change("host", e.target.value)} /></Field>
        <div className="ssh-connection-pair">
          <Field label={t("port")}><Input required type="number" min={1} max={65535} value={input.port} disabled={busy} onChange={(e) => change("port", Number(e.target.value))} /></Field>
          <Field label={t("user")}><Input value={input.user} maxLength={128} disabled={busy} onChange={(e) => change("user", e.target.value)} /></Field>
        </div>
        <Field label={t("auth")}><Select value={input.auth} disabled={busy} onChange={(e) => change("auth", e.target.value as SshTerminalConnectionInput["auth"])}>
          <option value="agent">{t("agent")}</option><option value="key">{t("key")}</option><option value="password">{t("password")}</option>
        </Select></Field>
        {input.auth === "key" && <Field label={t("identity")}><Input required value={input.identityFile ?? ""} disabled={busy} onChange={(e) => change("identityFile", e.target.value)} /></Field>}
        {input.auth === "password" && <Field label={t("password")} hint={t("passwordHint")}><PasswordInput value={password} autoComplete="new-password" disabled={busy} showLabel={t("show")} hideLabel={t("hide")} onChange={(e) => setPassword(e.target.value)} /></Field>}
        <Field label={t("login")}><Select value={input.login} disabled={busy} onChange={(e) => change("login", e.target.value as SshTerminalConnectionInput["login"])}>
          <option value="shell">{t("shell")}</option><option value="interactive">{t("interactive")}</option>
        </Select></Field>
        {input.login === "shell" && <Field label={t("directory")}><Input value={input.initialDirectory ?? ""} disabled={busy} onChange={(e) => change("initialDirectory", e.target.value)} /></Field>}
        {error && <p className="ssh-terminal-error" role="alert">{error}</p>}
        <div className="project-create-dialog-actions"><Button type="button" variant="ghost" disabled={busy} onClick={onClose}>{t("cancel")}</Button>
          <Button type="submit" variant="primary" disabled={busy}>{t("save")}</Button></div>
      </form>
    </div>
  </OverlayBackdrop>);
}
