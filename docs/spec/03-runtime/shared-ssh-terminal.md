# Shared SSH terminal contract

Related: [ADR](../../adr/shared-ssh-terminal.md), [tools](03-tools-and-permissions.md),
[IPC](01-ipc-protocol.md), [E2E](../06-delivery/e2e/shared-ssh-terminal.md).

## 1. Ownership and persistence

Rust host-core owns one system OpenSSH PTY per open terminal chat. There is no
local interactive login Shell underneath SSH. Exit/disconnect ends this terminal;
missing bindings, startup failures and lost integration never execute locally.
Model requests, chat history, permission decisions and credentials remain local.
No pi-host, RACP, remote installation, relay, pairing, or tunnel participates.

`SessionSummary.sshTerminal = { version: 1, connectionId }` is additive local
session metadata. It does not change `SessionSource = remote`. Connections and
bindings use Host KV namespace `ssh-terminals-v1`; the encrypted initial credential
is referenced as `secret:ssh-terminal:<id>`. No schema/table migration is needed.
A fork retains the binding but not PTY state or execution authority. Removing a
connection does not turn existing bound chats into local chats. Reconnection
creates a new generation; historical frames, commands and approval are not replayed.

## 2. Connection and visible user flow

The sidebar **Terminals** section adds, edits and removes SSH configurations.
Fields: name, host/config alias, port, optional user, authentication (existing
agent/keys, explicit identity file, initial password), direct Shell versus
interactive bastion, and optional absolute initial directory for direct Shell.
Save only saves configuration. Single-click only selects the configuration.
Double-click or Connect creates/restores a separate terminal-bound local chat,
reveals its `ssh-terminal:<sessionId>` work-panel tab and explicitly opens SSH.
An ordinary chat is never silently rebound. Hiding/detaching the view is not a
disconnect; reopening the view attaches bounded output without connecting again.

Chat and terminal show the saved entry separately from the Shell-reported frame
chain, user, Shell, directory, integration phase and input owner. Self-reported
remote identity is not a verified fingerprint. GateShell child-target trust is
separate from local known_hosts verification of the saved entry.

## 3. Shared Shell and supported entries

Bash/Zsh session-only hooks report ready, busy, command start/done, enter/return,
leave and integration failure. Structured OSC records carry a session correlation
value, bounded frame/parent IDs and strictly increasing per-frame sequence. They
are untrusted evidence, not cryptographic authentication or permission.

An Agent command uses one encoded `__aie_run` input and eval inside the current
Shell. It does not create an independent SSH exec or `bash -lc` execution Shell.
State such as cd, exports and functions survives later commands in that frame.
Environment inheritance across SSH or containers is never assumed.

Narrow adapters cover:

- `ssh <target>` with documented separate `-p/-l/-i/-J/-F` arguments and
  `-t/-tt/-v/-vv/-vvv` flags, no remote command or arbitrary options.
- `docker exec -it/-ti` with optional separate user/workdir options, container,
  and Bash or Zsh, with no additional command arguments.
- Bash/Zsh with no arguments or `-i`, and structured layer-by-layer return.

Other entry forms remain manual/opaque. Unsupported Shells, existing entry
aliases/functions, DEBUG/exit hook conflicts, missing utilities, lost integration,
REPL, TUI, authentication, existing tmux and unexpected frames suspend execution.
Returning through a supported adapter restores only the known parent frame.
User startup files are not edited. Startup configuration is sourced through
restricted session-only rc files; normal launcher exit removes them. Abrupt
remote loss may leave non-secret temporary integration files; zero remote
landing is not promised.

## 4. Interactive bastion admission

Interactive login passes no remote initialization command and creates no forward.
The user completes the original authentication, search, pagination and asset
selection. Neither model nor Host selects assets, supplies target passwords/MFA,
opens a direct connection to menu IPs, or bypasses platform audit/authorization.

No real GateShell version is verified for automatic handoff in this implementation.
VT screen recognition of known menu headers is deny-only. Unknown or ambiguous
screens do not authorize execution. A `$`/`#` prompt or highlighted asset is not
admission. The user explicitly confirms an idle target Bash/Zsh with empty input;
a short current-Shell bootstrap handshake precedes temporary integration. Returning
to menu or leaving the root target clears frame authority and pending approval.
A new target needs a fresh initialization/context. Menus/password prompts never
receive automatic probe scripts. Real-platform compatibility requires separate
authorized endpoint/version evidence; screenshots and fixtures are insufficient.

## 5. Host state and input authority

The Host owns connection generation, monotonic generation/state sequence, target
epoch, frame ID/revision, input epoch, command ID, input reservation and output.
Phases are disconnected, authenticating, menu, connecting, unintegrated,
initializing, ready, user, approval, agent and unknown. Only idle integrated ready
admits `TerminalShell`; Renderer cannot grant admission.

A command captures generation/target/frame/revision/input epoch before model
generation. Host checks that stamp before reserving approval and immediately
before input. User input, target changes, return/menu, disconnect and permission
changes revoke old approval. No command from A is queued onto B or the entry.
User partial input prevents ready admission; delayed ready events cannot clear
unsubmitted input. Agent commands are strictly serial. User input is rejected
while Agent owns input or initialization is reading its payload. Queued UI input
is bounded and discarded across environment changes, never held for a future
password prompt. Input/resize/interrupt/close validate generation; input also
validates target epoch/frame. Explicit takeover sends Ctrl+C, not automatic
clearing, Enter, exit or preemption.

## 6. TerminalShell and capability isolation

`TerminalShell` accepts only bounded `command` text (24,000 bytes, no terminal
control characters) and optional integer `timeout` (1..21600 seconds). Host
resolves the terminal from the local chat binding, not model-selected IDs.
Approval shows the saved entry and current frames. Tool/session grants do not
silently authorize another target; ask/accept-edits request a current approval,
while explicit auto remains governed by the Host's permission mode.

The tool-call id accepted here is the provider's opaque identifier, not a
Host-chosen name: Anthropic sends `toolu_...`, OpenAI-style gateways send
`call_...`, and others use `:`, `.` or `/`. It is only shell-quoted and echoed
back, so the requirement is "non-empty, at most 128 printable characters, no
whitespace" rather than an alphanumeric-only alphabet. An over-strict alphabet
rejects every real call before the Shell is reached and reads to the user as a
broken terminal.

Terminal-bound Runtime offers only TerminalShell and local conversation controls
(asktool/new_context). It does not launch local MCP, extensions or subagents, or
load local execution-workspace instructions. Local Bash, file tools, browser,
computer, plugin/MCP execution and background/delegated execution are absent.
Host independently refuses local tools and alternate workspace/file-batch/
computer/background/plugin execution paths. Existing ordinary-chat Bash and
pi-host behavior remain unchanged.

Isolation answers, it never breaks a turn. Capability probes
(`tools.fileBatchCapabilities`) report `supported:false` and cleanup for an
already-registered batch stays reachable; only execution entry points are
refused. A terminal session therefore skips local file-batch negotiation instead
of failing before the provider request is sent. A refusal that does surface is
reported as a local, non-retriable capability condition, not a provider fault.

The Agent sidecar reaches Host methods through a strict proxy allowlist, so the
terminal surface is separate from the renderer's own IPC. `sshTerminal.snapshot`
is allowed there because the runtime reads phase/frames/stamp before model
generation; `input`, `open`, `interrupt` and `close` are not, so the Agent can
observe the terminal but never drive the PTY directly. A missing read entry is a
proxy defect, not a disconnected terminal: the snapshot is the single source of
truth for "may I execute here".

## 7. Output, cancellation and resources

PTY output is a combined stream. Renderer output/replay is base64 bytes with
session/generation/sequence guards; split UTF-8 is not decoded per chunk. Replay
is bounded to 256 KiB and command capture to 96 KiB. Output gaps trigger bounded
reattach, not command replay. Structured command boundaries correlate results;
late background output can overlap and is not promised independent attribution.
OSC clipboard requests are removed. URLs and other terminal controls remain
untrusted and do not grant browser/clipboard permissions.

Attach rebuilds; it does not replay. A bounded history tail can begin mid-line,
mid-escape or mid-frame of a full-screen program, so rendering it as current
content is what produced scrambled rows and stale `top` frames. `attach` returns
the parsed screen (with SGR colors) plus the rows/cols the view fitted before
asking; the Host adopts those dimensions so screen and viewport agree. History
is a fallback only for a screen that never parsed, and must never be written on
top of an existing screen.

Done plus the expected prompt yields a completed result/exit code. Shell exit,
exec, environment changes, timeout, disconnect or uncertain cancellation yields
unknown when completion cannot be established. Ctrl+C or closing SSH does not
prove a remote process tree stopped. Unknown commands are not automatically
replayed. UI view cleanup disposes only renderer resources; explicit close and
Host shutdown clean the locally owned SSH/PTTY resources, never unconditional
remote kill. Host writer/output buffers are bounded; no new runtime environment
is installed for tests.

## 8. Credentials and OpenSSH policy

Use configured OpenSSH identities, ssh-agent, ProxyJump and known_hosts. Unknown
entry fingerprints require the user's confirmation; changed fingerprints fail.
Never set StrictHostKeyChecking=no or redirect known_hosts to an empty file.
Local escape-shell, LocalCommand and implicit forwards are disabled.

A saved initial password is encrypted by Host and never returned to Renderer,
model, argv or logs. Local askpass files are owner-only, one-use, target-specific
and cleaned after consumption/SSH exit. A missing explicit user, unrecognized
alias/prompt, unsupported platform or non-password challenge remains manual.
Nested passwords, MFA, platform-managed credentials and elevation are not
obtained or automated. Raw user keystrokes/authentication input and asset lists
are not persisted or included in model context. Command output may itself contain
remote secrets; users/Agent must not request or print them.

## 9. IPC and Host API

Desktop allowlist adds `sshTerminal/{list,save,remove,session,open,attach,input,
resize,initialize,interrupt,close,snapshot}` and events `sshTerminal/{changed,output}`.
Main only forwards to Host `sshTerminal.*`. Shared types live in
`packages/shared/src/types/ssh-terminal.ts`; snapshots include monotonic sequence
fields and context stamps. Host tool RPC remains `tools.execute` with
`toolName=TerminalShell`, `mode=agent` and Host-captured `terminalContext`.
No incompatible existing IPC/RPC or pi-host contract is changed.

Domain errors include TERMINAL_CONTEXT_CHANGED, TERMINAL_NOT_READY,
TERMINAL_UNBOUND, TERMINAL_INPUT_OWNED, TERMINAL_INPUT_BACKPRESSURE,
TERMINAL_RESULT_UNKNOWN, TERMINAL_INTEGRATION_LOST, TERMINAL_PROTOCOL_INVALID,
TERMINAL_DISCONNECTED, TERMINAL_LIMIT, TERMINAL_STORAGE_FAILED and credential/PTY
startup failures. Errors preserve manual input where safe, never fallback.
