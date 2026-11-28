# ADR: Desktop-owned shared SSH terminals

- Status: Accepted for the approved shared-terminal implementation
- Date: 2026-11-27
- Related: [ADR 0108](0108-remove-built-in-interactive-terminal.md),
  [shared SSH terminal contract](../spec/03-runtime/shared-ssh-terminal.md),
  [tools and permissions](../spec/03-runtime/03-tools-and-permissions.md)
- Supersedes in part: ADR 0108's prohibition on an integrated terminal surface.
  Its local Bash and external-terminal decisions remain unchanged.

## Context

Independent SSH exec cannot observe the user's current interactive Shell state
or follow a user-entered nested SSH/container/Shell. A second channel also risks
sending a command to the saved entry after the visible terminal has moved to a
different target. Interactive bastions are asset-selection programs, not Shells;
recognizing a prompt or an asset address cannot authorize execution.

The approved feature needs one visible PTY shared by user and Agent. Model calls,
transcripts, credentials, permissions and execution authority must remain local.
It must not reuse pi-host, RACP, tunnels, installation, pairing, or remote tool
relays, and it must not introduce a local interactive-shell fallback.

## Decision

1. Rust host-core owns system OpenSSH on one PTY, its generation, Shell frames,
   target/input epochs, admission, bounded output and process lifecycle. Electron
   Main forwards IPC and resolves the local model launch; Renderer is a view.
2. A local chat carries an additive `sshTerminal` binding. It does not become a
   `SessionSource = remote` or paired pi-host session. Saved connection data and
   bindings use a versioned Host KV namespace; initial credentials use encrypted
   secret references. No table or persistence migration is required.
3. `TerminalShell` is a separate, serial, high-risk tool. It executes one encoded
   input in the current integrated Shell, preserving cd, exports and functions.
   Runtime captures the environment before generation; Host checks it before and
   after approval. User input or a target change invalidates old approval.
4. User and Agent share the PTY through Host-owned input authority. Agent input
   cannot mix with user input. Explicit interrupt/takeover reports a request, not
   proof that a remote process tree stopped. Unknown outcomes are not replayed.
5. Session-only Bash/Zsh hooks and narrow nested-entry adapters provide bounded,
   sequenced events. They are untrusted correlation evidence, not authentication
   or permission. Conflicts, missing hooks and unexpected frames suspend Agent
   execution while preserving the manual terminal. User startup files are not
   modified; restricted temporary integration files are cleaned on normal exit.
6. Interactive login invokes raw SSH without a remote command. The user performs
   authentication and selection in the original bastion. Screen recognition is
   deny-only. This implementation has no verified GateShell-version automatic
   handoff adapter; the user confirms an idle target Bash/Zsh and the Host then
   requires the integration handshake. Returning to the menu revokes the target.
7. Terminal-bound Runtime catalogs omit local file/Bash/browser/computer/MCP/
   plugin/delegated/background execution. Host rejects alternative execution
   paths too. Ordinary chats and existing pi-host contracts remain unchanged.
8. OpenSSH keeps known_hosts verification, configured identity and ProxyJump.
   Local escape-shell commands, LocalCommand and implicit forwards are disabled.
   A saved initial password is one-use and target-specific; MFA and nested
   authentication remain manual. Terminal bytes and control sequences are
   untrusted; OSC clipboard requests are removed before Renderer delivery.

## Alternatives

- **Independent exec or paired pi-host:** loses the current Shell's state or
  changes deployment/install/remote authority; rejected for this feature.
- **Dual PTY/exec channels:** easier result framing but cannot prove the visible
  and execution environments are the same; rejected.
- **Prompt-pattern activation:** unsafe in menus/TUI/authentication and cannot
  establish current identity; rejected.
- **Global shell startup edits:** affect unrelated sessions and user configuration;
  rejected in favor of temporary integration with fail-closed conflicts.

## Consequences and validation boundaries

The desktop gains xterm/fit rendering and Host portable-pty/VT parsing. It owns
an additional, bounded SSH lifecycle but never grants plugins a generic PTY API.
Combined PTY output is not independent stdout/stderr; late background output
cannot be fully attributed. Identity inside a bastion is Shell-reported, separate
from the locally verified entry fingerprint.

Local Bash/Zsh PTY tests and SSH/Docker/bastion boundary fixtures validate state,
admission and UI paths. They do not validate a real SSH server, container runtime,
GateShell version, platform permissions or audit integration. Those require an
explicitly authorized test environment and separate evidence before claiming
real-platform automatic following. No production endpoint is a default test.
