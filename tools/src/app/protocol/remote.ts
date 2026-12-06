import type { RemotePairCode, RemoteServeReply, RemoteStatus } from "../../../../shared/protocol/remote.ts";

export interface RemoteConfirmArgs {
  confirm?: boolean;
}

export type AppRemoteStatus = Omit<RemoteStatus, "pairing"> & { pairing?: { expiresAt: string } };

export type AppRemoteServe = Omit<RemoteServeReply, "status"> & { status: AppRemoteStatus };

export type AppRemotePair = RemotePairCode & { url?: string };
