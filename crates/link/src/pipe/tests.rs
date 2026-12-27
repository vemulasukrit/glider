use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use glider_core::Stop;
use serde_json::json;
use tokio::io::AsyncWriteExt;
use tokio::net::windows::named_pipe::NamedPipeClient;
use tokio::task::JoinHandle;
use tokio::time::sleep;

use super::guest::Guest;
use super::*;
use crate::lines::{Line, Lines};
use crate::toy::{Toy, quickest, tool};

/// Every test has a pipe of its own and never touches the real one.
fn address_for(test: &str) -> String {
    format!(r"\\.\pipe\glider-test-{}-{test}", std::process::id())
}

fn me() -> User {
    User::me().unwrap()
}

async fn hosted(test: &str) -> (Arc<Toy>, JoinHandle<()>) {
    let toy = Arc::new(Toy::default());
    let (deck, pipe) = (toy.clone(), address_for(test));
    let host = tokio::spawn(async move { host::host_at(&pipe, &me(), deck, Arc::new(Nobody)).await });
    // Until the first seat is open.
    drop(raw(test).await);
    (toy, host)
}

/// The bare pipe, to say things no guest would say.
async fn raw(test: &str) -> NamedPipeClient {
    loop {
        match door::knock(&address_for(test), &me()) {
            Ok(open) => return open,
            Err(_) => sleep(Duration::from_millis(1)).await,
        }
    }
}

async fn join_at(test: &str) -> Option<Guest> {
    Guest::join(address_for(test), me()).await
}

/// Comes in, even if the PC is so busy that 300 ms are too short.
async fn joined(test: &str) -> Guest {
    for _ in 0..50 {
        if let Some(guest) = join_at(test).await {
            return guest;
        }
    }
    panic!("nobody opened");
}

async fn until(what: impl Fn() -> bool) {
    let began = Instant::now();
    while !what() {
        assert!(began.elapsed() < Duration::from_secs(20), "it never happened");
        sleep(Duration::from_millis(2)).await;
    }
}

#[tokio::test]
async fn nobody_there_is_known_at_once() {
    let took = quickest(async || {
        let began = Instant::now();
        assert!(join_at("nobody").await.is_none());
        began.elapsed()
    });
    assert!(took.await < Duration::from_millis(50));
}

#[tokio::test]
async fn several_guests_and_calls_at_once() {
    let (toy, _host) = hosted("several").await;
    let (a, b) = (joined("several").await, joined("several").await);
    assert_eq!(a.tools(), toy.tools());
    async fn say(guest: &Guest, n: u64) -> String {
        // Later calls are answered first.
        guest.call("echo", json!({"text": format!("call {n}"), "delay": 40 - n * 10}), &Stop::new()).await.text
    }
    let (r0, r1, r2, r3) = tokio::join!(say(&a, 0), say(&b, 1), say(&a, 2), say(&b, 3));
    assert_eq!([r0, r1, r2, r3], ["call 0", "call 1", "call 2", "call 3"]);
}

#[tokio::test]
async fn pictures_and_failures_arrive_whole() {
    let (_toy, _host) = hosted("whole").await;
    let guest = joined("whole").await;
    let got = guest.call("picture", json!({"bytes": 700_000}), &Stop::new()).await;
    let p = got.picture.unwrap();
    assert_eq!((p.w, p.h, p.bytes.len(), got.failed), (1176, 784, 700_000, false));
    assert_eq!(p.bytes, crate::pictures::samples::png(1176, 784, 700_000).bytes);
    let got = guest.call("refuse", json!({}), &Stop::new()).await;
    assert_eq!((got.text.as_str(), got.failed), ("The button is gone.", true));
}

#[tokio::test]
async fn stopping_is_quick_on_both_sides() {
    let (toy, _host) = hosted("stop").await;
    let guest = joined("stop").await;
    let mut calls = 0;
    let took = quickest(async || {
        calls += 1;
        let stop = Stop::new();
        let (got, pressed) = tokio::join!(guest.call("wait_for_ever", json!({}), &stop), async {
            until(|| toy.started.load(Ordering::SeqCst) == calls).await;
            stop.cancel();
            Instant::now()
        });
        let took = pressed.elapsed();
        assert!(got.failed);
        until(|| toy.stopped.load(Ordering::SeqCst) == calls).await;
        took
    });
    assert!(took.await < Duration::from_millis(50));
    // The connection is still good.
    assert_eq!(guest.call("echo", json!({"text":"hi"}), &Stop::new()).await.text, "hi");
}

#[tokio::test]
async fn a_guest_that_leaves_takes_its_calls_along() {
    let (toy, _host) = hosted("leave").await;
    let guest = joined("leave").await;
    let call = tokio::spawn(async move { guest.call("wait_for_ever", json!({}), &Stop::new()).await });
    until(|| toy.started.load(Ordering::SeqCst) == 1).await;
    call.abort();
    until(|| toy.stopped.load(Ordering::SeqCst) == 1).await;
}

#[tokio::test]
async fn the_app_may_close_and_come_back() {
    let (toy, host) = hosted("back").await;
    let guest = Arc::new(joined("back").await);
    let same = guest.clone();
    let call = tokio::spawn(async move { same.call("wait_for_ever", json!({}), &Stop::new()).await });
    until(|| toy.started.load(Ordering::SeqCst) == 1).await;
    host.abort();
    let got = call.await.unwrap();
    assert!(got.failed && got.text.contains("closed while it did this"), "{}", got.text);
    until(|| toy.stopped.load(Ordering::SeqCst) == 1).await;

    let got = guest.call("echo", json!({"text":"hi"}), &Stop::new()).await;
    assert!(got.failed && got.text.contains("not running"), "{}", got.text);

    let (_toy, _host) = hosted("back").await;
    assert_eq!(guest.call("echo", json!({"text":"hi"}), &Stop::new()).await.text, "hi");
}

#[tokio::test]
async fn a_second_app_waits_for_its_turn() {
    let (_toy, first) = hosted("turn").await;
    let second = Arc::new(Toy::default());
    second.extra.lock().unwrap().push(tool("only_in_the_second"));
    let _second = tokio::spawn(async move { host::host_at(&address_for("turn"), &me(), second, Arc::new(Nobody)).await });
    sleep(Duration::from_millis(20)).await;
    let has_it = |g: &Guest| g.tools().iter().any(|t| t.name == "only_in_the_second");
    assert!(!has_it(&joined("turn").await));
    first.abort();
    let began = Instant::now();
    while !join_at("turn").await.is_some_and(|g| has_it(&g)) {
        assert!(began.elapsed() < Duration::from_secs(20));
        sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn a_bug_in_a_tool_is_answered_too() {
    let (_toy, _host) = hosted("bug").await;
    let guest = joined("bug").await;
    let got = guest.call("boom", json!({}), &Stop::new()).await;
    assert!(got.failed && got.text.contains("went wrong inside Glider"));
    assert_eq!(guest.call("echo", json!({"text":"hi"}), &Stop::new()).await.text, "hi");
}

#[tokio::test]
async fn news_about_tools_spreads() {
    let (toy, _host) = hosted("news").await;
    let guest = joined("news").await;
    let before = guest.tools().len();
    toy.extra.lock().unwrap().push(tool("brand_new"));
    // Every finished call brings the news along.
    guest.call("nothing", json!({}), &Stop::new()).await;
    until(|| guest.tools().len() == before + 1).await;
}

/// Another program can ask for everything. What is risky runs only after the user's own yes.
#[tokio::test]
async fn a_guest_cannot_do_risky_things_without_the_users_yes() {
    let (toy, _host) = hosted("risky").await;
    let guest = joined("risky").await;
    let got = guest.call("risky", json!({}), &Stop::new()).await;
    assert!(got.failed && got.text.contains("needs the user's yes"), "{}", got.text);
    assert_eq!(toy.started.load(Ordering::SeqCst), 0, "it ran");

    struct Agrees;
    #[async_trait::async_trait]
    impl Asker for Agrees {
        async fn allow(&self, _: glider_core::Approval) -> glider_core::Decision {
            glider_core::Decision::Yes
        }
        async fn ask(&self, _: glider_core::Question) -> Option<String> {
            None
        }
    }
    let deck = toy.clone();
    let _asking = tokio::spawn(async move { host::host_at(&address_for("agreed"), &me(), deck, Arc::new(Agrees)).await });
    joined_soon("agreed").await.call("risky", json!({}), &Stop::new()).await;
    assert_eq!(toy.started.load(Ordering::SeqCst), 1);
}

async fn joined_soon(test: &str) -> Guest {
    drop(raw(test).await);
    joined(test).await
}

#[tokio::test]
async fn garbage_does_not_end_the_visit() {
    let (_toy, _host) = hosted("garbage").await;
    let mut raw = raw("garbage").await;
    raw.write_all(b"hello?\n{\"unknown\":{}}\n[1,2]\n{\"stop\":99}\n{\"call\":{\"id\":5}}\n").await.unwrap();
    raw.write_all(b"{\"call\":{\"id\":7,\"name\":\"echo\",\"input\":{\"text\":\"still here\"}}}\n").await.unwrap();
    let mut lines = Lines::new(raw);
    let Ok(Some(Line::Json(hello))) = lines.next().await else { panic!("no greeting") };
    assert_eq!(hello["hello"]["glider"], VERSION);
    let Ok(Some(Line::Json(done))) = lines.next().await else { panic!("no answer") };
    assert_eq!(done, json!({"done":{"id":7,"text":"still here","failed":false,"picture":null}}));
}

#[tokio::test]
async fn too_many_calls_are_refused_and_not_lost() {
    let (_toy, _host) = hosted("many").await;
    let mut raw = raw("many").await;
    for id in 0..40 {
        raw.write_all(format!("{{\"call\":{{\"id\":{id},\"name\":\"wait_for_ever\",\"input\":{{}}}}}}\n").as_bytes()).await.unwrap();
    }
    let mut lines = Lines::new(raw);
    lines.next().await.unwrap();
    for id in 32..40 {
        let Ok(Some(Line::Json(done))) = lines.next().await else { panic!("no answer") };
        assert_eq!((&done["done"]["id"], &done["done"]["failed"]), (&json!(id), &json!(true)));
    }
}

/// Opens a pipe that says `greeting` to whoever comes.
fn impostor(test: &str, greeting: &'static [u8]) -> JoinHandle<()> {
    let seat = door::seat(&address_for(test), true, &me()).unwrap();
    tokio::spawn(async move {
        seat.connect().await.unwrap();
        let mut seat = seat;
        seat.write_all(greeting).await.unwrap();
        sleep(Duration::from_secs(60)).await;
    })
}

#[tokio::test]
async fn other_versions_and_silence_mean_none() {
    let mut tries = 0;
    let took = quickest(async || {
        tries += 1;
        let old = format!("old-{tries}");
        let _old = impostor(&old, b"{\"hello\":{\"glider\":99,\"tools\":[]}}\n");
        let began = Instant::now();
        assert!(join_at(&old).await.is_none());
        began.elapsed()
    });
    assert!(took.await < Duration::from_millis(50));

    let _mute = impostor("mute", b"");
    let began = Instant::now();
    assert!(join_at("mute").await.is_none());
    let took = began.elapsed();
    assert!(took >= Duration::from_millis(290) && took < Duration::from_secs(20), "{took:?}");
}
