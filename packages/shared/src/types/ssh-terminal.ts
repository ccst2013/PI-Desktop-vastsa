/** Desktop-owned SSH terminals. These are not paired pi-host sessions. */
export type SshTerminalConnection = {
  version: 1;
  id: string;
  name: string;
  host: string;
  port: number;
  user: string;
  auth: "agent" | "key" | "password";
  identityFile?: string;
  login: "shell" | "interactive";
  initialDirectory?: string;
  hasSecret: boolean;
};

export type SshTerminalConnectionInput = Omit<SshTerminalConnection, "version" | "id" | "hasSecret"> & {
  id?: string;
  /** Write-only initial credential; never returned in a connection summary. */
  password?: string;
};

export type TerminalShellFrame = {
  id: string;
  parentId: string;
  host: string;
  user: string;
  shell: "bash" | "zsh";
  cwd: string;
};

export type TerminalContextStamp = {
  generation: string;
  targetEpoch: number;
  revision: number;
  inputEpoch: number;
  frameId: string;
};

export type SshTerminalPhase =
  | "disconnected" | "authenticating" | "menu" | "unintegrated"
  | "connecting" | "initializing" | "ready" | "user" | "approval" | "agent" | "unknown";

export type SshTerminalBinding = { version: 1; connectionId: string };

export type SshTerminalSnapshot = {
  sessionId: string;
  connectionId: string;
  connectionName: string;
  entry: string;
  phase: SshTerminalPhase;
  frames: TerminalShellFrame[];
  context: TerminalContextStamp;
  inputOwner: "user" | "agent" | "none";
  outputSequence: number;
  generationSequence: number;
  stateSequence: number;
  /** Machine-readable degradation; contains no authentication output. */
  error?: string;
};

/** Base64 PTY bytes, not independently decoded text chunks. */
export type SshTerminalOutput = { sessionId: string; generation: string; sequence: number; data: string };
/**
 * `screen` is the authoritative rebuildable state (parsed, with SGR colors) for
 * a (re)attaching view. `replay` is a bounded history tail kept only as a
 * fallback when no screen state exists yet; it may start mid-line or mid-frame
 * and must never be rendered on top of an existing screen.
 */
export type SshTerminalAttach = {
  snapshot: SshTerminalSnapshot;
  screen: string;
  rows: number;
  cols: number;
  replay: string;
};

export type TerminalShellResult = {
  output: string;
  exitCode?: number;
  status: "completed" | "interrupted" | "unknown";
  truncated: boolean;
  context: TerminalContextStamp;
  environment: TerminalShellFrame[];
};
