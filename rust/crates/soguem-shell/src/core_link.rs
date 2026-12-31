use std::rc::Rc;
use std::thread;

use jskit::{Error, Result, rt};
use shared_protocol::DaemonEndpoint;
use tokio::sync::{mpsc, oneshot};

use crate::server_connection::{ServerConnection, ServerConnectionOptions, ServerDownInfo, ServerLaunch};

enum Request {
    Connect,
    Endpoint(oneshot::Sender<Result<DaemonEndpoint>>),
    Shutdown { relaunch: bool, done: Box<dyn FnOnce() + Send> },
}

pub struct CoreLink {
    requests: mpsc::UnboundedSender<Request>,
}

impl CoreLink {
    pub fn start(launch: ServerLaunch, on_up: impl Fn(DaemonEndpoint) + Send + 'static, on_down: impl Fn(ServerDownInfo) + Send + 'static) -> Self {
        let (requests, queue) = mpsc::unbounded_channel();
        thread::spawn(move || {
            let options = ServerConnectionOptions { launch, on_up: Rc::new(on_up), on_down: Rc::new(on_down) };
            rt::run(answer(ServerConnection::new(options), queue));
        });
        CoreLink { requests }
    }

    pub fn connect(&self) {
        let _ = self.requests.send(Request::Connect);
    }

    pub async fn endpoint(&self) -> Result<DaemonEndpoint> {
        let (reply, answer) = oneshot::channel();
        self.requests.send(Request::Endpoint(reply)).map_err(|_| stopped())?;
        answer.await.map_err(|_| stopped())?
    }

    pub fn shutdown(&self, relaunch: bool, done: impl FnOnce() + Send + 'static) {
        if let Err(mpsc::error::SendError(Request::Shutdown { done, .. })) = self.requests.send(Request::Shutdown { relaunch, done: Box::new(done) }) {
            done();
        }
    }
}

fn stopped() -> Error {
    Error::msg("서버 연결이 끝났습니다")
}

async fn answer(connection: Rc<ServerConnection>, mut queue: mpsc::UnboundedReceiver<Request>) {
    while let Some(request) = queue.recv().await {
        let connection = connection.clone();
        match request {
            Request::Connect => {
                rt::spawn(async move {
                    let _ = connection.ensure().await;
                });
            }
            Request::Endpoint(reply) => {
                rt::spawn(async move {
                    let _ = reply.send(connection.ensure().await);
                });
            }
            Request::Shutdown { relaunch, done } => {
                rt::spawn(async move {
                    let _ = rt::caught(connection.shutdown(relaunch)).await;
                    done();
                });
            }
        }
    }
}
