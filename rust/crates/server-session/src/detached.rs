use futures::channel::oneshot;
use jskit::rt::{self, LocalFuture, boxed};

pub(crate) fn detached<T: 'static>(work: impl Future<Output = T> + 'static) -> LocalFuture<T> {
    let (sender, receiver) = oneshot::channel();
    rt::spawn(async move {
        let _ = sender.send(work.await);
    });
    boxed(async move { receiver.await.expect("spawned work runs to its end") })
}
