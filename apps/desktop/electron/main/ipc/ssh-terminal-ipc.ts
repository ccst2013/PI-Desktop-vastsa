import { IPC } from "@pi-desktop/shared";
import type { HostProcess } from "../host-process";
import type { IpcRegistrar } from "./types";

/** User-facing control only. Shell execution is admitted independently by Rust. */
export function registerSshTerminalIpc({ registrar, getHost }: {
  registrar: IpcRegistrar;
  getHost: () => HostProcess | null;
}): void {
  const channels = {
    list: IPC.invoke.sshTerminalList, save: IPC.invoke.sshTerminalSave,
    remove: IPC.invoke.sshTerminalRemove, session: IPC.invoke.sshTerminalSession,
    open: IPC.invoke.sshTerminalOpen, attach: IPC.invoke.sshTerminalAttach,
    input: IPC.invoke.sshTerminalInput, resize: IPC.invoke.sshTerminalResize,
    initialize: IPC.invoke.sshTerminalInitialize, interrupt: IPC.invoke.sshTerminalInterrupt,
    close: IPC.invoke.sshTerminalClose, snapshot: IPC.invoke.sshTerminalSnapshot,
  };
  for (const [method, channel] of Object.entries(channels)) {
    registrar.handleWithEvent(channel, async (event, params: unknown = {}) => {
      registrar.assertMainWindowSender(event);
      const host = getHost();
      if (!host) throw new Error("Host unavailable");
      return host.call(`sshTerminal.${method}`, params);
    });
  }
}
