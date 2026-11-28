import type { SshTerminalSnapshot, TerminalContextStamp } from "@pi-desktop/shared";

/** Host sequence numbers order replies and notifications, not wall-clock guesses. */
export function newerSnapshot(current: SshTerminalSnapshot | null, next: SshTerminalSnapshot): boolean {
  if (!current || current.sessionId !== next.sessionId) return true;
  if (current.context.generation !== next.context.generation) return next.generationSequence > current.generationSequence;
  return next.stateSequence >= current.stateSequence;
}

export function userInputAllowed(snapshot: SshTerminalSnapshot | null): snapshot is SshTerminalSnapshot {
  return !!snapshot && snapshot.inputOwner === "user" && !["agent", "initializing", "disconnected"].includes(snapshot.phase);
}

export function sameInputEnvironment(current: SshTerminalSnapshot | null, stamp: TerminalContextStamp): boolean {
  return userInputAllowed(current) && current.context.generation === stamp.generation
    && current.context.targetEpoch === stamp.targetEpoch && current.context.frameId === stamp.frameId;
}
