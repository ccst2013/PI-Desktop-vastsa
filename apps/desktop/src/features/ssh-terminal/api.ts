import { IPC, type SessionSummary, type SshTerminalAttach, type SshTerminalConnection, type SshTerminalConnectionInput, type SshTerminalSnapshot, type SshTerminalOutput, type TerminalContextStamp } from "@pi-desktop/shared";

async function call<T>(channel: string, params: unknown = {}): Promise<T> {
  const bridge = window.piDesktop;
  if (!bridge) throw new Error("Desktop bridge unavailable");
  const result = await bridge.invoke<T>(channel, params);
  if (!result.ok) throw Object.assign(new Error(result.error.message), { code: result.error.code });
  return result.data;
}

export const sshTerminalApi = {
  list: () => call<{ connections: SshTerminalConnection[] }>(IPC.invoke.sshTerminalList),
  save: (input: SshTerminalConnectionInput) => call<{ connection: SshTerminalConnection }>(IPC.invoke.sshTerminalSave, input),
  remove: (id: string) => call<{ ok: boolean }>(IPC.invoke.sshTerminalRemove, { id }),
  session: (connectionId: string, providerId?: string, modelId?: string) => call<{ session: SessionSummary }>(IPC.invoke.sshTerminalSession, { connectionId, providerId, modelId }),
  open: (sessionId: string) => call<{ snapshot: SshTerminalSnapshot }>(IPC.invoke.sshTerminalOpen, { sessionId }),
  attach: (sessionId: string, size?: { rows: number; cols: number }) => call<SshTerminalAttach>(IPC.invoke.sshTerminalAttach, { sessionId, ...size }),
  snapshot: (sessionId: string) => call<{ snapshot: SshTerminalSnapshot }>(IPC.invoke.sshTerminalSnapshot, { sessionId }),
  input: (sessionId: string, data: string, context: TerminalContextStamp) => call(IPC.invoke.sshTerminalInput, { sessionId, data, generation: context.generation, context }),
  resize: (sessionId: string, rows: number, cols: number, generation: string) => call(IPC.invoke.sshTerminalResize, { sessionId, rows, cols, generation }),
  initialize: (sessionId: string, context: TerminalContextStamp) => call(IPC.invoke.sshTerminalInitialize, { sessionId, context }),
  interrupt: (sessionId: string, generation: string) => call(IPC.invoke.sshTerminalInterrupt, { sessionId, generation }),
  close: (sessionId: string, generation: string) => call(IPC.invoke.sshTerminalClose, { sessionId, generation }),
  onChanged: (listener: (snapshot: SshTerminalSnapshot) => void) => window.piDesktop?.on(IPC.event.sshTerminalChanged, (p) => listener(p as SshTerminalSnapshot)) ?? (() => {}),
  onOutput: (listener: (output: SshTerminalOutput) => void) => window.piDesktop?.on(IPC.event.sshTerminalOutput, (p) => listener(p as SshTerminalOutput)) ?? (() => {}),
};
