import { optionalProviderHeaders, type AgentRuntimeOptions } from "@pi-desktop/agent-runtime";
import type { CommandShellOption, SshTerminalBinding } from "@pi-desktop/shared";
import type { RuntimeProvider } from "./provider-catalog";
import type { RuntimeState } from "./context";

type Provider = AgentRuntimeOptions["provider"] & { supportsVision?: boolean };
export const SSH_TERMINAL_COMMAND_SHELL: CommandShellOption = {
  id: "bash", dialect: "posix", label: "Shared SSH Shell", available: true, isDefault: false,
};

/** Resolved model transport is shared; machine capabilities are not. */
export function launchProvider(provider: RuntimeProvider, resolved: Omit<Provider, "id" | "name">): Provider {
  return {
    id: provider.id, name: provider.name, vendorKey: provider.vendorKey,
    authKind: provider.authKind, extensionAgentKey: provider.extensionAgentKey,
    ...optionalProviderHeaders(provider.headers), ...resolved,
  };
}

/** Called before local instructions, MCP, plugins, subagents or worktrees are loaded. */
export function terminalSessionLaunch(args: {
  sessionId: string; sshTerminal: SshTerminalBinding; provider: Provider;
  turnId?: string; thinkingLevel: AgentRuntimeOptions["thinkingLevel"];
  infiniteProviderRetry: boolean; fastMode: boolean;
}, environment?: { sessionProjects: Map<string, string | null>; sidecar: RuntimeState["sidecar"]; vendorAccount: boolean }) {
  environment?.sessionProjects.set(args.sessionId, null);
  environment?.sidecar?.setVendorAuthBindings(args.sessionId, environment.vendorAccount ? [{ providerId: args.provider.id }] : []);
  return {
    providerId: args.provider.id, modelId: args.provider.modelId,
    projectPath: undefined, workspaceRoot: undefined,
    sidecarParams: {
      ...args, mode: "agent" as const, pluginModelContextEnabled: false,
      backgroundJobContinuationEnabled: false, commandShell: SSH_TERMINAL_COMMAND_SHELL,
      computerUseEnabled: false, codemodeEnabled: false,
      pluginTools: [], pluginSkills: [], trustedExtensions: [],
      subagents: [], subagentProviders: {}, subagentModelKeys: [],
    },
  };
}
