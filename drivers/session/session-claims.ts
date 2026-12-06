import { t } from "../../shared/i18n.ts";

export type IsLiveElsewhere = (sessionID: string) => boolean;

export class LiveSessionStartError extends Error {
  constructor(readonly kind: "sessionInUse") {
    super(t("This session is open somewhere else. Close it there, then open it again."));
    this.name = "LiveSessionStartError";
  }
}

export class SessionClaims {
  private static sharedInstance: SessionClaims | undefined;

  static get shared(): SessionClaims {
    SessionClaims.sharedInstance ??= new SessionClaims(() => false);
    return SessionClaims.sharedInstance;
  }

  private owners = new Map<string, string>();

  constructor(private readonly isLiveElsewhere: IsLiveElsewhere) {}

  claim(sessionID: string, owner: string): void {
    const holder = this.owners.get(sessionID);
    if (holder !== undefined && holder !== owner) throw new LiveSessionStartError("sessionInUse");
    this.owners.set(sessionID, owner);
    let live: boolean;
    try {
      live = this.isLiveElsewhere(sessionID);
    } catch (error) {
      this.release(sessionID, owner);
      throw error;
    }
    if (live) {
      this.release(sessionID, owner);
      throw new LiveSessionStartError("sessionInUse");
    }
  }

  adopt(sessionID: string, owner: string): void {
    if (!this.owners.has(sessionID)) this.owners.set(sessionID, owner);
  }

  releaseAll(owner: string): void {
    for (const [sessionID, holder] of this.owners) {
      if (holder === owner) this.owners.delete(sessionID);
    }
  }

  holder(sessionID: string): string | undefined {
    return this.owners.get(sessionID);
  }

  private release(sessionID: string, owner: string): void {
    if (this.owners.get(sessionID) === owner) this.owners.delete(sessionID);
  }
}
