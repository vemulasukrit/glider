//! What every conversation over the internet has in common: a turn ends the moment the
//! user presses stop, and a request that failed for a silly reason is sent again.

use std::future::Future;

use glider_core::{ChatError, Input, News, Reply, Stop};

use crate::inbox::Inbox;
use crate::listener::Listener;
use crate::meter::Meter;
use crate::trouble::Trouble;

/// A conversation that can send its next request.
pub trait Online: Send {
    type Answer: Send;

    fn inbox(&mut self) -> &mut Inbox;
    fn meter(&mut self) -> &mut Meter;

    /// Runs until the model wants something from us or has nothing more to say.
    fn answer(
        &mut self,
        listener: &mut Listener<'_>,
        reply: &mut Reply,
    ) -> impl Future<Output = Result<(), ChatError>> + Send;

    /// Sends the request once and reports the answer while it arrives.
    fn ask(&mut self, listener: &mut Listener<'_>) -> impl Future<Output = Result<Self::Answer, Trouble>> + Send;

    /// Changes the request if the service complained about a part that is not essential.
    /// False if there is nothing to change.
    fn do_without(&mut self, trouble: &Trouble) -> bool;
}

/// One whole turn. Nothing the caller handed over is lost if it fails, is stopped, or if
/// this future is dropped halfway.
pub async fn turn<C: Online>(
    chat: &mut C,
    new: Vec<Input>,
    news: &mut (dyn FnMut(News) + Send),
    stop: &Stop,
) -> Result<Reply, ChatError> {
    // An answer that was dropped halfway has not been counted yet.
    chat.meter().give_up();
    let before = chat.meter().spent();
    chat.inbox().add(new);
    let mut listener = Listener::new(news);
    let mut reply = Reply::default();
    let done = tokio::select! {
        biased;
        () = stop.cancelled() => Err(ChatError::Stopped),
        done = chat.answer(&mut listener, &mut reply) => done,
    };
    chat.meter().give_up();
    done?;
    listener.finish(&mut reply);
    // Tries that failed on the way were paid for as well.
    reply.usage = chat.meter().since(before);
    Ok(reply)
}

/// Sends the request, and again if that could help and nothing was said yet.
pub async fn ask_patiently<C: Online>(chat: &mut C, listener: &mut Listener<'_>) -> Result<C::Answer, ChatError> {
    let mut tries = 0;
    loop {
        let before = listener.mark();
        let trouble = match chat.ask(listener).await {
            Ok(answer) => return Ok(answer),
            Err(trouble) => trouble,
        };
        chat.meter().give_up();
        if listener.mark() != before {
            return Err(trouble.error);
        }
        if chat.do_without(&trouble) {
            continue;
        }
        let Some(wait) = trouble.wait_before_retry(tries) else {
            if trouble.is_about_the_request() {
                chat.inbox().leave_out_pictures();
            }
            return Err(trouble.error);
        };
        tries += 1;
        tokio::time::sleep(wait).await;
    }
}
