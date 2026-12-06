export interface NotificationSink {
  notice(message: string): Promise<void> | void;
}

export class SilentNotificationSink implements NotificationSink {
  notice(_message: string): Promise<void> | void {}
}
