import type { SessionSummary, SshTerminalConnection, SshTerminalConnectionInput } from "@pi-desktop/shared";

export type ConnectionState = { connections: SshTerminalConnection[]; selected?: string; opening?: string };
export type ConnectionPort = {
  list(): Promise<{ connections: SshTerminalConnection[] }>;
  save(input: SshTerminalConnectionInput): Promise<{ connection: SshTerminalConnection }>;
  remove(id: string): Promise<unknown>;
  session(connectionId: string, providerId?: string, modelId?: string): Promise<{ session: SessionSummary }>;
  open(sessionId: string): Promise<unknown>;
};

/** Connection selection is deliberately separate from opening or changing a chat. */
export class ConnectionWorkflow {
  private revision = 0;
  private disposed = false;
  private listRevision = 0;
  state: ConnectionState = { connections: [] };
  private readonly port: ConnectionPort;
  private readonly publish: (state: ConnectionState) => void;
  private readonly selectSession: (session: SessionSummary, current: () => boolean) => Promise<void>;
  private readonly reveal: (session: SessionSummary) => void;
  constructor(port: ConnectionPort, publish: (state: ConnectionState) => void,
    selectSession: (session: SessionSummary, current: () => boolean) => Promise<void>, reveal: (session: SessionSummary) => void) {
    this.port = port; this.publish = publish; this.selectSession = selectSession; this.reveal = reveal;
  }
  private update(next: Partial<ConnectionState>) {
    if (this.disposed) return;
    this.state = { ...this.state, ...next }; this.publish(this.state);
  }
  select(id: string) { this.revision++; this.update({ selected: id }); }
  async load() {
    const request = ++this.listRevision;
    const { connections } = await this.port.list();
    if (request === this.listRevision) this.update({ connections });
  }
  async save(input: SshTerminalConnectionInput) {
    this.listRevision++;
    const { connection } = await this.port.save(input);
    this.update({ connections: [...this.state.connections.filter((c) => c.id !== connection.id), connection], selected: connection.id });
  }
  async remove(id: string) {
    this.listRevision++;
    await this.port.remove(id);
    this.update({ connections: this.state.connections.filter((c) => c.id !== id), selected: this.state.selected === id ? undefined : this.state.selected });
  }
  async open(id: string, providerId?: string, modelId?: string) {
    if (this.state.opening || this.disposed) return;
    const request = ++this.revision;
    this.update({ selected: id, opening: id });
    try {
      const { session } = await this.port.session(id, providerId, modelId);
      if (this.disposed || request !== this.revision) return;
      await this.selectSession(session, () => !this.disposed && request === this.revision);
      if (this.disposed || request !== this.revision) return;
      this.reveal(session);
      // Only this explicit user operation opens a transport. View restore never does.
      await this.port.open(session.id);
    } finally { this.update({ opening: undefined }); }
  }
  dispose() { this.disposed = true; this.revision++; }
}
