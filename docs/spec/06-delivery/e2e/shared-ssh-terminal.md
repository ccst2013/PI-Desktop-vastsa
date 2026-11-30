# Shared SSH terminal scenarios

Contract: [shared SSH terminal](../../03-runtime/shared-ssh-terminal.md).

## Local automated evidence

| Scenario | Acceptance | Automation |
|---|---|---|
| E2E-SSH-connection-selection-does-not-connect | Save and single selection do not open SSH or rebind an ordinary chat; explicit open creates/restores a bound local chat | `apps/desktop/test/ssh-terminal-workflow.test.mjs`, `ssh-terminal-user-path.test.mjs` |
| E2E-SSH-current-shell-state-is-shared | User cd/export/functions and Agent commands observe the same Bash/Zsh PTY frame; long encoded commands remain one input | Host `ssh_terminal` local PTY tests |
| E2E-SSH-nested-target-and-return | User enters supported nested Shell, SSH and container; execution follows only current frame, state is not assumed inherited, exit returns layer-by-layer | Local Shell PTY and SSH/Docker executable boundary fixtures |
| E2E-SSH-bastion-confirmation-and-reselection | Menu has no Agent execution or automatic probes; explicit confirmed target A handshake, root exit/menu invalidation, target B fresh handshake | Local bastion PTY fixture + isolated Electron UI |
| E2E-SSH-stale-context-and-input-rejected | User input and target/generation changes revoke old command/approval; direct Host local tool/alternate runner bypass fails | Host admission tests + Runtime captured-context tests + Renderer state tests |
| E2E-SSH-unknown-results-never-replay | Exit/disconnect/uncertain result stops automatic execution; reconnect has fresh generation and view restore does not reconnect | Host admission/core tests + isolated Electron UI |
| E2E-SSH-output-and-input-isolation | Split UTF-8 preserves bytes; replay/events deduplicate by generation/sequence; input cannot mix with Agent lease or initialization | Renderer output tests + Host PTY tests + Electron UI |
| E2E-SSH-credentials-and-hook-conflicts | Owner-only one-use initial password does not answer another target/MFA; startup profiles persist; hooks/entry conflicts suspend without overwriting user definitions | Host credential/profile/conflict tests |
| E2E-SSH-derived-chat-retains-binding | Fork remains isolated, cannot fall back locally, does not inherit PTY authority; deletion closes only this feature's SSH | Host lifecycle tests |
| E2E-SSH-capability-probe-does-not-fail-turn | A bound session's file-batch probe answers `supported:false`, batch registration stays refused, and a refusal is a local non-retriable condition rather than a provider error | Host `ssh_terminal` admission tests + Runtime negotiation tests |
| E2E-SSH-attach-rebuilds-screen | Reattach after dropped output shows a coherent screen sized by the view, not a mid-line history tail; history stays a fallback only | Host attach contract test + live reattach |
| E2E-SSH-provider-tool-call-ids | A provider id such as `toolu_...` or `call_...` reaches the Shell and returns output; only empty/oversized/whitespace ids are refused | `ssh_terminal::shell` unit tests + live session run |

The Electron UI fixture uses its own profile, rejects all HTTP/WebSocket traffic,
and mocks IPC. The Host Shell fixtures use local temporary HOME directories and
locally created processes. Neither starts a production connection, a user Desktop,
a system sshd, a Docker daemon, or a paid provider. Fixture passes are **not** real
SSH/GateShell/Docker compatibility evidence.

## Real-platform qualification (separate, authorized test environment)

Before claiming real automatic following, record exact endpoint, server/Shell
version, container runtime, bastion version and entry trust policy. Required paths:

1. A user changes directory, exports variables and defines a function; Agent
   reads state in A. User performs supported SSH to B, container entry and nested
   Bash/Zsh, then exits each layer; commands hit only the current environment.
2. Raw interactive bastion login preserves original authentication/search/
   pagination/selection/audit. During menu/connecting/authentication no script is
   sent. A target requires explicit confirmation unless the exact version has a
   separately verified reliable handoff adapter. A/B reselection revokes old
   approval and never reaches the entry, previous target or local machine.
3. Menu redraw/search/encoding, selected-but-not-logged-in, failed login,
   unsupported Shell/TUI/tmux, hook loss, invalid events, disconnect and input
   races fail closed. Unknown commands are not replayed.
4. Entry host-key unknown/change, password/MFA, ProxyJump and target trust keep
   OpenSSH/platform permissions and audit intact. No remote dependency or
   startup-file modification is introduced.

Without such an endpoint/version authorization, record these as **NOT RUN** with
local PTY/fixture alternatives and remaining risk. Screenshots, prompts and mock
menus do not establish platform support.

## Candidate gate

After committing and refreshing the private task branch against `origin/main`,
run protocol smoke (`pnpm test:e2e`), boot (`pnpm test:e2e:boot`), relevant existing
remote regression and this feature's isolated UI/local PTY fixtures. Record:

```text
Task candidate:
Base main:
E2E suites:
Result:
Environment:
Real SSH/GateShell/Docker qualification: NOT RUN unless separately authorized
```

Use the provisioned host toolchain/dependencies; isolate mutable profiles,
ports/logs/artifacts and never install a second runtime solely for E2E.
