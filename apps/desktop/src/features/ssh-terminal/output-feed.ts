import type { SshTerminalAttach, SshTerminalOutput } from "@pi-desktop/shared";

/** Byte-preserving, bounded replay. Old generations never cross a reconnect. */
export class TerminalOutputFeed {
  private generation?: string;
  private generationSequence = -1;
  private sequence = 0;
  private pending: SshTerminalOutput[] = [];
  private pendingBytes = 0;
  private attached = false;
  private readonly sessionId: string;
  private readonly write: (bytes: Uint8Array) => void;
  private readonly reset: () => void;
  private readonly gap: () => void;
  constructor(sessionId: string, write: (bytes: Uint8Array) => void, reset: () => void, gap: () => void = () => {}) {
    this.sessionId = sessionId; this.write = write; this.reset = reset; this.gap = gap;
  }
  event(output: SshTerminalOutput) {
    if (output.sessionId !== this.sessionId || !Number.isSafeInteger(output.sequence) || output.sequence < 1) return;
    if (!this.attached) {
      if (this.pendingBytes + output.data.length > 512 * 1024) { this.pending = []; this.pendingBytes = 0; this.gap(); }
      this.pending.push(output); this.pendingBytes += output.data.length; return;
    }
    if (output.generation !== this.generation || output.sequence <= this.sequence) return;
    if (output.sequence !== this.sequence + 1) { this.attached = false; this.gap(); return; }
    this.sequence = output.sequence;
    this.write(decodeTerminalBytes(output.data));
  }
  attach(reply: SshTerminalAttach): boolean {
    const snapshot = reply.snapshot;
    if (snapshot.sessionId !== this.sessionId || snapshot.generationSequence < this.generationSequence) return false;
    if (this.attached && snapshot.context.generation === this.generation && snapshot.outputSequence < this.sequence) return false;
    this.reset();
    // A (re)attaching view rebuilds the screen instead of replaying history: a
    // bounded history tail can start mid-line or mid-frame, which is exactly what
    // rendered as scrambled output. `replay` stays a last-resort fallback.
    const screen = typeof reply.screen === "string" ? reply.screen : "";
    if (screen) this.write(encodeTerminalText(screen));
    else this.write(decodeTerminalBytes(reply.replay));
    this.generation = snapshot.context.generation;
    this.generationSequence = snapshot.generationSequence;
    this.sequence = snapshot.outputSequence;
    this.attached = true;
    const pending = this.pending; this.pending = []; this.pendingBytes = 0;
    for (const output of pending) this.event(output);
    return true;
  }
  prepare() { this.attached = false; }
}
export function decodeTerminalBytes(data: string): Uint8Array {
  if (data.length > 768 * 1024) throw new Error("Terminal output exceeds the bounded replay size");
  const raw = atob(data);
  return Uint8Array.from(raw, (c) => c.charCodeAt(0));
}

/** The screen snapshot is already text with SGR sequences; never base64. */
export function encodeTerminalText(text: string): Uint8Array {
  return new TextEncoder().encode(text);
}
