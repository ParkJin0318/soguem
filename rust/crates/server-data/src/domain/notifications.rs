use jskit::rt::{self, LocalFuture};

pub trait NotificationSink {
    fn notice(&self, message: &str) -> LocalFuture<()>;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SilentNotificationSink;

impl NotificationSink for SilentNotificationSink {
    fn notice(&self, _message: &str) -> LocalFuture<()> {
        rt::ready(())
    }
}
