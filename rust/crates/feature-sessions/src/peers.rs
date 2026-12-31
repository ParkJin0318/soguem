use std::rc::Rc;

use jskit::text::{trim, trim_end};
use server_host::ClientRegistry;
use server_session::{SessionEngine, peer_state, peer_transcript};
use shared_base::t;
use shared_session::{LiveSessionPhase, SessionSender};

use crate::{PeerSessions, WorkerReply};

pub trait PeerWorkers {
    fn relation(&self, session_id: &str, viewer_id: Option<&str>) -> String;
    fn messaged(&self, from_id: Option<&str>, to_id: &str);
}

struct EnginePeers {
    engine: Rc<SessionEngine>,
    clients: Rc<ClientRegistry>,
    workers: Option<Rc<dyn PeerWorkers>>,
}

pub fn peer_sessions(engine: Rc<SessionEngine>, clients: Rc<ClientRegistry>, workers: Option<Rc<dyn PeerWorkers>>) -> Rc<dyn PeerSessions> {
    Rc::new(EnginePeers { engine, clients, workers })
}

impl PeerSessions for EnginePeers {
    fn list(&self, self_id: Option<&str>, limit: usize) -> Vec<String> {
        self.engine
            .all_sessions()
            .into_iter()
            .filter(|session| Some(session.id.as_str()) != self_id && session.is_running())
            .take(limit)
            .map(|session| {
                let relation = self.workers.as_ref().map(|workers| workers.relation(&session.id, self_id)).unwrap_or_default();
                let row = [session.id.as_str(), &session.title(), session.agent().as_str(), &session.launch_target.directory, peer_state(&session), &relation]
                    .join("\t");
                trim_end(&row).to_owned()
            })
            .collect()
    }

    fn read(&self, session_id: &str, last: usize) -> Option<String> {
        Some(peer_transcript(&*self.engine.session(session_id)?, last))
    }

    fn send(&self, from_id: Option<&str>, to_id: &str, message: &str) -> WorkerReply {
        let Some(target) = self.engine.session(to_id).filter(|target| target.is_running()) else {
            return WorkerReply::refused(format!("No open session with id {to_id}. Call list_sessions."));
        };
        if Some(target.id.as_str()) == from_id {
            return WorkerReply::refused("That is this session.");
        }
        let sender = from_id.and_then(|id| self.engine.session(id));
        let from = SessionSender { id: from_id.unwrap_or("unknown").to_owned(), title: sender.map_or_else(|| t!("Another session"), |sender| sender.title()) };
        if self.clients.attended() == 0 {
            if trim(message).is_empty() {
                return WorkerReply::refused("The message was empty or the session has ended.");
            }
            let workers = self.workers.clone();
            let (from_id, to_id, message) = (from_id.map(str::to_owned), to_id.to_owned(), message.to_owned());
            self.clients.when_attended(move || {
                if target.receive_peer(&from, &message)
                    && let Some(workers) = workers
                {
                    workers.messaged(from_id.as_deref(), &to_id);
                }
            });
            return WorkerReply::done("Queued: the soguem app is closed; that session reads it when the app is opened again.");
        }
        let busy = target.phase() != LiveSessionPhase::Ready;
        if !target.receive_peer(&from, message) {
            return WorkerReply::refused("The message was empty or the session has ended.");
        }
        if let Some(workers) = &self.workers {
            workers.messaged(from_id, to_id);
        }
        WorkerReply::done(if busy { "Queued: that session is busy and reads it when its current work ends." } else { "Delivered." })
    }
}
