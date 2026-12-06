export interface BlankPeer {
  forget(conversationID: string): Promise<boolean>;
}

export class AgyBlanks {
  static readonly shared = new AgyBlanks();

  private readonly owed = new Map<BlankPeer, Set<string>>();

  join(peer: BlankPeer): void {
    if (!this.owed.has(peer)) this.owed.set(peer, new Set());
  }

  leave(peer: BlankPeer): void {
    this.owed.delete(peer);
  }

  async discarded(conversationID: string, owner: BlankPeer): Promise<void> {
    await Promise.all([...this.owed].map(async ([peer, owed]) => {
      if (peer === owner) return;
      owed.add(conversationID);
      await this.pay(peer, conversationID);
    }));
  }

  async settle(peer: BlankPeer): Promise<void> {
    await Promise.all([...(this.owed.get(peer) ?? [])].map((conversationID) => this.pay(peer, conversationID)));
  }

  private async pay(peer: BlankPeer, conversationID: string): Promise<void> {
    let done = false;
    try {
      done = await peer.forget(conversationID);
    } catch {
    }
    if (done) this.owed.get(peer)?.delete(conversationID);
  }
}
