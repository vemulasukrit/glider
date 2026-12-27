//! The app's end of the pipe.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use glider_core::{CallResult, Deck, Stop, Tool};
use serde_json::Value;
use tokio::io::AsyncRead;
use tokio::net::windows::named_pipe::NamedPipeServer;
use tokio::sync::mpsc;
use tokio::task::{Id, JoinError, JoinSet};
use tokio::time::{sleep, timeout};

use super::door::{self, User};
use super::{FromGuest, FromHost, VERSION, failed};
use crate::agents::Asker;
use crate::guard::Guarded;
use crate::lines::{self, Line, Lines};
use crate::pictures::Sent;

/// More things at once than any honest guest asks for.
const MOST_CALLS: usize = 32;
/// How often to try again while another Glider holds the pipe.
const TRY_AGAIN: Duration = Duration::from_millis(500);
const BREATHER: Duration = Duration::from_millis(5);
/// Tools whose guest has left get this long to tidy up, for example to let go of a key.
const LAST_MOMENT: Duration = Duration::from_secs(2);

pub async fn host_at(pipe: &str, me: &User, deck: Arc<dyn Deck>, asker: Arc<dyn Asker>) {
    // Everything a guest calls goes through the question. There is no other way to the deck.
    let deck: Arc<dyn Deck> = Arc::new(Guarded::new(deck, asker));
    let mut guests = JoinSet::new();
    let mut seat = take_a_seat(pipe, true, me).await;
    loop {
        let came = seat.connect().await;
        // The next seat is opened before this one is given away. So there is always
        // a free one, and nobody else can take the name in between.
        let next = take_a_seat(pipe, false, me).await;
        let guest = std::mem::replace(&mut seat, next);
        match came {
            Ok(()) => drop(guests.spawn(attend(guest, deck.clone()))),
            // Usually a guest that left at once. The pause keeps a broken pipe from
            // turning into a busy loop.
            Err(_) => sleep(BREATHER).await,
        }
        while guests.try_join_next().is_some() {}
    }
}

async fn take_a_seat(pipe: &str, first: bool, me: &User) -> NamedPipeServer {
    loop {
        match door::seat(pipe, first, me) {
            Ok(seat) => return seat,
            Err(_) => sleep(TRY_AGAIN).await,
        }
    }
}

/// Serves one guest until it leaves.
async fn attend(pipe: NamedPipeServer, deck: Arc<dyn Deck>) {
    let (from, to) = tokio::io::split(pipe);
    let (out, queue) = mpsc::unbounded_channel();
    let mut desk = Desk::new(deck, out);
    desk.greet();
    // Reading and writing never wait for each other. Otherwise two sides that both
    // have a lot to say could block each other for ever.
    tokio::select! {
        _ = lines::write_all(to, queue) => {}
        _ = desk.listen(from) => {}
    }
    desk.close().await;
}

struct Desk {
    deck: Arc<dyn Deck>,
    out: mpsc::UnboundedSender<Vec<u8>>,
    /// The tools the guest knows about.
    told: Vec<Tool>,
    calls: JoinSet<CallResult>,
    /// Which running task answers which call.
    ids: HashMap<Id, u64>,
    stops: HashMap<u64, Stop>,
}

impl Desk {
    fn new(deck: Arc<dyn Deck>, out: mpsc::UnboundedSender<Vec<u8>>) -> Desk {
        Desk { deck, out, told: Vec::new(), calls: JoinSet::new(), ids: HashMap::new(), stops: HashMap::new() }
    }

    /// False if the message is too long for the other side to read.
    fn say(&self, message: &FromHost) -> bool {
        let line = lines::line(message).unwrap_or_default();
        let fits = !line.is_empty() && line.len() <= lines::LONGEST;
        if fits {
            // It fails only when the guest has left, and then `listen` ends as well.
            let _ = self.out.send(line);
        }
        fits
    }

    fn greet(&mut self) {
        self.told = self.deck.tools();
        self.say(&FromHost::Hello { glider: VERSION, tools: self.told.clone() });
    }

    async fn listen(&mut self, from: impl AsyncRead + Unpin) {
        let mut lines = Lines::new(from);
        loop {
            tokio::select! {
                line = lines.next() => match line {
                    Ok(Some(Line::Json(said))) => self.hear(said),
                    // Nothing in a broken line says which call it was, so nobody can be answered.
                    Ok(Some(_)) => {}
                    Ok(None) | Err(_) => return,
                },
                Some(done) = self.calls.join_next_with_id() => self.finish(done),
            }
        }
    }

    fn hear(&mut self, said: Value) {
        // A newer guest may know words we don't. They are skipped.
        match serde_json::from_value(said) {
            Ok(FromGuest::Call { id, name, input }) => self.start(id, name, input),
            Ok(FromGuest::Stop(id)) => {
                if let Some(stop) = self.stops.get(&id) {
                    stop.cancel();
                }
            }
            Ok(FromGuest::News {}) => self.tell_news(),
            Err(_) => {}
        }
    }

    fn start(&mut self, id: u64, name: String, input: Value) {
        if self.calls.len() >= MOST_CALLS || self.stops.contains_key(&id) {
            return self.answer(id, failed("Too many things at once. Wait for some of them to finish."));
        }
        let (deck, stop) = (self.deck.clone(), Stop::new());
        self.stops.insert(id, stop.clone());
        let task = self.calls.spawn(async move { deck.call(&name, input, &stop).await });
        self.ids.insert(task.id(), id);
    }

    fn finish(&mut self, done: Result<(Id, CallResult), JoinError>) {
        let (task, result) = match done {
            Ok((task, result)) => (task, result),
            // A bug in one tool must not leave the guest waiting for ever.
            Err(e) => (e.id(), failed("Something went wrong inside Glider while it did this.")),
        };
        if let Some(id) = self.ids.remove(&task) {
            self.stops.remove(&id);
            self.answer(id, result);
            self.tell_news();
        }
    }

    fn answer(&self, id: u64, result: CallResult) {
        let CallResult { text, picture, failed, .. } = result;
        let picture = picture.as_ref().map(Sent::pack);
        if !self.say(&FromHost::Done { id, text, failed, picture }) {
            let text = "It was done, but the result was too big to pass on.".into();
            self.say(&FromHost::Done { id, text, failed: true, picture: None });
        }
    }

    /// Sends the list of tools again if it is not the one the guest has.
    fn tell_news(&mut self) {
        let now = self.deck.tools();
        if now != self.told {
            self.told = now;
            self.say(&FromHost::Tools(self.told.clone()));
        }
    }

    /// The guest is gone and nobody wants the results any more.
    async fn close(mut self) {
        self.stops.values().for_each(Stop::cancel);
        let _ = timeout(LAST_MOMENT, async { while self.calls.join_next().await.is_some() {} }).await;
    }
}

impl Drop for Desk {
    /// Also when the whole app is closing and `close` never gets to run.
    fn drop(&mut self) {
        self.stops.values().for_each(Stop::cancel);
    }
}
