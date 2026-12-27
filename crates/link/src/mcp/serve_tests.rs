use std::sync::atomic::Ordering;

use rmcp::model::{ClientCapabilities, ClientConfig, ProtocolVersion, ServerNotification};
use rmcp::service::{ClientLifecycleMode, ClientServiceExt};
use serde_json::json;
use tokio::io::{AsyncWriteExt, DuplexStream, ReadHalf, WriteHalf};
use tokio::task::JoinHandle;

use super::*;
use crate::lines::{self, Line, Lines};
use crate::toy::{Toy, quickest, tool};

/// A client that writes the protocol by hand, so that the tests see what really goes
/// over the line.
struct Client {
    from: Lines<ReadHalf<DuplexStream>>,
    to: WriteHalf<DuplexStream>,
    server: JoinHandle<anyhow::Result<()>>,
    toy: Arc<Toy>,
}

impl Client {
    fn open() -> Client {
        let toy = Arc::new(Toy::default());
        // Small on purpose: everything must also work in little pieces.
        let (ours, theirs) = tokio::io::duplex(1000);
        let (from, to) = tokio::io::split(theirs);
        let server = tokio::spawn(serve_on(toy.clone(), from, to));
        let (from, to) = tokio::io::split(ours);
        Client { from: Lines::new(from), to, server, toy }
    }

    async fn greeted() -> (Client, Value) {
        let mut c = Client::open();
        let hello = json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"1"}});
        let info = c.ask(0, "initialize", hello).await;
        c.say(json!({"jsonrpc":"2.0","method":"notifications/initialized"})).await;
        (c, info["result"].clone())
    }

    async fn say(&mut self, v: Value) {
        self.to.write_all(&lines::line(&v).unwrap()).await.unwrap();
    }

    async fn hear(&mut self) -> Value {
        match timeout(Duration::from_secs(20), self.from.next()).await {
            Ok(Ok(Some(Line::Json(v)))) => v,
            other => panic!("expected a message, got {other:?}"),
        }
    }

    async fn ask(&mut self, id: u32, method: &str, params: Value) -> Value {
        self.say(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})).await;
        let answer = self.hear().await;
        assert_eq!(answer["id"], id, "{answer}");
        answer
    }

    async fn call(&mut self, id: u32, name: &str, input: Value) -> Value {
        self.ask(id, "tools/call", json!({"name":name,"arguments":input})).await["result"].clone()
    }

    /// Until the toy has begun so many calls.
    async fn begun(&self, calls: u32) {
        while self.toy.started.load(Ordering::SeqCst) < calls {
            sleep(Duration::from_millis(2)).await;
        }
    }
}

#[tokio::test]
async fn the_greeting_says_what_glider_is() {
    let (_c, info) = Client::greeted().await;
    assert_eq!(info["protocolVersion"], "2025-06-18");
    assert_eq!(info["serverInfo"]["name"], "glider");
    assert_eq!(info["capabilities"]["tools"]["listChanged"], true);
    let about = info["instructions"].as_str().unwrap();
    // Claude Code cuts it off after 4,096 letters. Others show even less.
    assert!(about.chars().count() < 4000, "{}", about.chars().count());
    let first: String = about.chars().take(500).collect();
    for word in ["Windows PC", "Use it when", "click", "ask them a question"] {
        assert!(first.contains(word), "{word}");
    }
}

#[tokio::test]
async fn tools_are_offered_as_they_are_and_only_looking_is_marked() {
    let (mut c, _) = Client::greeted().await;
    let list = c.ask(1, "tools/list", json!({})).await["result"]["tools"].clone();
    let find = |name: &str| list.as_array().unwrap().iter().find(|t| t["name"] == name).cloned().unwrap();
    let look = find("read_screen");
    assert_eq!((&look["title"], &look["annotations"]["readOnlyHint"]), (&json!("Read screen"), &json!(true)));
    assert_eq!(look["inputSchema"], tool("read_screen").schema);
    assert_eq!(look["description"], tool("read_screen").about);
    // Nothing is claimed about the others.
    assert!(find("refuse").get("annotations").is_none());
    assert!(offer(tool("search__delete_all")).annotations.is_none());
    assert!(offer(tool("send_mail__list_folders")).annotations.is_some());
}

#[tokio::test]
async fn answers_pictures_and_failures() {
    let (mut c, _) = Client::greeted().await;
    let got = c.call(1, "echo", json!({"text":"hello\nthere"})).await;
    assert_eq!((&got["content"], &got["isError"]), (&json!([{"type":"text","text":"hello\nthere"}]), &json!(false)));

    let got = c.call(2, "picture", json!({"bytes": 100_000})).await;
    assert_eq!(got["content"][0]["text"], "a picture");
    let picture = pictures::from_text(got["content"][1]["data"].as_str().unwrap(), got["content"][1]["mimeType"].as_str().unwrap()).unwrap();
    assert_eq!((picture.w, picture.h, picture.bytes.len(), picture.mime), (1176, 784, 100_000, "image/png"));

    let got = c.call(3, "refuse", json!({})).await;
    assert_eq!((&got["content"][0]["text"], &got["isError"]), (&json!("The button is gone."), &json!(true)));
    assert_eq!(c.call(4, "nothing", json!({})).await["content"][0]["text"], "Done.");
    let got = c.call(5, "boom", json!({})).await;
    assert!(got["isError"] == true && got["content"][0]["text"].as_str().unwrap().contains("went wrong inside Glider"));
    // Without any arguments at all.
    assert_eq!(c.ask(6, "tools/call", json!({"name":"nothing"})).await["result"]["isError"], false);
}

#[tokio::test]
async fn a_client_cannot_do_risky_things_when_nobody_can_be_asked() {
    let (mut c, _) = Client::greeted().await;
    let got = c.call(1, "risky", json!({})).await;
    assert!(got["isError"] == true && got["content"][0]["text"].as_str().unwrap().contains("needs the user's yes"), "{got}");
    assert_eq!(c.toy.started.load(Ordering::SeqCst), 0, "it ran");
}

#[tokio::test]
async fn garbage_is_ignored() {
    let (mut c, _) = Client::greeted().await;
    for bad in ["what?\n", "\n", "{\"jsonrpc\":\n", "\u{FEFF}\n"] {
        c.to.write_all(bad.as_bytes()).await.unwrap();
    }
    assert_eq!(c.call(1, "echo", json!({"text":"still here"})).await["content"][0]["text"], "still here");
}

#[tokio::test]
async fn a_cancelled_call_ends_and_others_go_on() {
    let (mut c, _) = Client::greeted().await;
    for (id, name) in [(1, "wait_for_ever"), (2, "stubborn")] {
        c.say(json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name}})).await;
    }
    c.begun(2).await;
    for id in [1, 2] {
        c.say(json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":id}})).await;
    }
    let began = Instant::now();
    while c.toy.stopped.load(Ordering::SeqCst) < 2 {
        sleep(Duration::from_millis(2)).await;
        assert!(began.elapsed() < Duration::from_secs(20));
    }
    // Nobody answers a cancelled call, so the next answer belongs to the next call.
    assert_eq!(c.call(3, "echo", json!({"text":"next"})).await["content"][0]["text"], "next");
}

#[tokio::test]
async fn leaving_ends_everything_at_once() {
    let took = quickest(async || {
        let (mut c, _) = Client::greeted().await;
        for (id, name) in [(1, "wait_for_ever"), (2, "stubborn")] {
            c.say(json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name}})).await;
        }
        c.begun(2).await;
        let began = Instant::now();
        drop((c.from, c.to));
        c.server.await.unwrap().unwrap();
        assert!(c.toy.stopped.load(Ordering::SeqCst) >= 1);
        began.elapsed()
    });
    assert!(took.await < Duration::from_millis(200));
}

#[tokio::test]
async fn leaving_before_saying_hello_is_fine() {
    let took = quickest(async || {
        let c = Client::open();
        let began = Instant::now();
        drop((c.from, c.to));
        c.server.await.unwrap().unwrap();
        began.elapsed()
    });
    assert!(took.await < Duration::from_millis(100));
}

#[tokio::test]
async fn long_calls_say_that_they_are_alive() {
    let (mut c, _) = Client::greeted().await;
    let params = json!({"name":"wait_for_ever","_meta":{"progressToken":"p1"}});
    c.say(json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":params})).await;
    let mut before = 0.0;
    for _ in 0..3 {
        let news = c.hear().await;
        assert_eq!((&news["method"], &news["params"]["progressToken"]), (&json!("notifications/progress"), &json!("p1")));
        let now = news["params"]["progress"].as_f64().unwrap();
        assert!(now > before, "{news}");
        before = now;
    }
    // Who does not ask for that hears nothing of the kind.
    c.say(json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":1}})).await;
    let echo = json!({"name":"echo","arguments":{"text":"done","delay":350}});
    c.say(json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":echo})).await;
    let last = loop {
        let news = c.hear().await;
        if news["params"]["progressToken"] != "p1" {
            break news;
        }
    };
    assert_eq!(last["result"]["content"][0]["text"], "done", "{last}");
}

#[tokio::test]
async fn new_tools_are_announced() {
    let (mut c, _) = Client::greeted().await;
    c.ask(1, "tools/list", json!({})).await;
    c.toy.extra.lock().unwrap().push(tool("brand_new"));
    assert_eq!(c.hear().await["method"], "notifications/tools/list_changed");
    let list = c.ask(2, "tools/list", json!({})).await;
    assert!(list.to_string().contains("brand_new"));
}

/// The newest MCP has no greeting. rmcp speaks it, so it plays the client here.
#[tokio::test]
async fn clients_of_the_newest_kind_work_too() {
    let toy = Arc::new(Toy::default());
    let (ours, theirs) = tokio::io::duplex(4000);
    let (from, to) = tokio::io::split(theirs);
    let server = tokio::spawn(serve_on(toy.clone(), from, to));
    let me = ClientConfig::new(ClientCapabilities::default(), Implementation::new("test", "1"));
    let newest = ClientLifecycleMode::Discover { preferred_versions: vec![ProtocolVersion::V_2026_07_28] };
    let client = me.serve_with_lifecycle(tokio::io::split(ours), newest).await.unwrap();
    assert_eq!(client.list_all_tools().await.unwrap().len(), toy.tools().len());
    let mut asked = CallToolRequestParams::new("echo");
    asked.arguments = json!({"text":"hi"}).as_object().cloned();
    let CallToolResponse::Complete(got) = client.call_tool_once(asked).await.unwrap() else { panic!("no result") };
    assert_eq!(got.content[0].as_text().unwrap().text, "hi");

    let mut news = client.listen(SubscriptionFilter::builder().tools_list_changed().build()).await.unwrap();
    toy.extra.lock().unwrap().push(tool("brand_new"));
    assert!(matches!(news.next().await.unwrap(), Some(ServerNotification::ToolListChangedNotification(_))));
    drop(news);
    client.cancel().await.unwrap();
    server.await.unwrap().unwrap();
}
