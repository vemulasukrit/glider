//! Claude Code as a plain model, played by a small program of our own. The real one belongs
//! to the user and is never started here.

use std::path::PathBuf;
use std::time::{Duration, Instant};
use std::{env, fs, process};

use glider_core::{Area, Chat, ChatError, Effort, Input, News, Picture, Reply, Setup, Stop};
use glider_link::agents::{Place, chat_in, plan};
use serde_json::Value;

const FAKE: &str = env!("CARGO_BIN_EXE_glider_fake_agent");

struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Home {
        let folder = env::temp_dir().join(format!("glider-plain-{}-{name}", process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        Home(folder)
    }
    fn open(&self, effort: Effort) -> Box<dyn Chat> {
        let setup = Setup { model: "claude-haiku-5-5".into(), system: "You are \"Glider\".\nLines only.".into(), effort, ..Setup::default() };
        chat_in(setup, Place { program: Some(FAKE.into()), glider: "glider.exe".into(), home: self.0.clone() }).unwrap()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        for _ in 0..200 {
            if fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

async fn say(chat: &mut dyn Chat, words: &str) -> Result<Reply, ChatError> {
    chat.turn(vec![Input::Text(words.into())], &mut |_| {}, &Stop::new()).await
}

#[tokio::test(flavor = "multi_thread")]
async fn it_is_started_as_a_plain_model_with_our_words_only() {
    let home = Home::new("start");
    let mut chat = home.open(Effort::Quick);
    let told: Value = serde_json::from_str(&say(&mut *chat, "setup").await.unwrap().text).unwrap();
    let args: Vec<&str> = told["args"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    let after = |name: &str| args[args.iter().position(|a| *a == name).unwrap() + 1];
    assert_eq!((after("--tools"), after("--setting-sources")), ("", ""));
    assert_eq!((after("--model"), after("--effort")), ("claude-haiku-5-5", "low"));
    assert_eq!(fs::read_to_string(after("--system-prompt-file")).unwrap(), "You are \"Glider\".\nLines only.");
    assert!(args.contains(&"--no-session-persistence") && !args.contains(&"--mcp-config"));
    assert!(told["folder"].as_str().unwrap().ends_with("work") && told["nested"] == false && told["no_thinking"] == true);
    let mut careful = home.open(Effort::High);
    let told: Value = serde_json::from_str(&say(&mut *careful, "setup").await.unwrap().text).unwrap();
    assert_eq!(told["no_thinking"], false);
}

#[tokio::test(flavor = "multi_thread")]
async fn words_stream_and_pictures_and_numbers_arrive() {
    let home = Home::new("stream");
    let mut chat = home.open(Effort::Low);
    chat.warm().await.unwrap();
    let mut news = Vec::new();
    let reply = chat.turn(vec![Input::Text("lines".into())], &mut |n| news.push(n), &Stop::new()).await.unwrap();
    assert_eq!(reply.text, "press \"New\"\nset \"To\" \"Maya\"\ndone \"Ready\"");
    assert_eq!(news[0], News::Started);
    assert_eq!(news[1], News::Text("press \"Ne".into()));
    assert_eq!((reply.usage.input, reply.usage.output, reply.context, reply.usage.cost), (5, 2, 7, 0.0));
    let picture = Picture { w: 4, h: 4, covers: Area::new(0, 0, 4, 4), bytes: vec![1; 300].into(), mime: "image/jpeg", print: 1 };
    let reply = chat.turn(vec![Input::Picture(picture), Input::Text("picture".into())], &mut |_| {}, &Stop::new()).await.unwrap();
    assert_eq!(reply.text, "image/jpeg 400");
    assert_eq!(chat.spent().input, 10);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_is_quick_and_the_same_program_goes_on() {
    let home = Home::new("stop");
    let mut chat = home.open(Effort::Low);
    assert_eq!(say(&mut *chat, "hello").await.unwrap().text, "Hello!");
    let stop = Stop::new();
    let pressed = stop.clone();
    let at = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        pressed.cancel();
        Instant::now()
    });
    let end = chat.turn(vec![Input::Text("slow".into())], &mut |_| {}, &stop).await;
    let took = at.await.unwrap().elapsed();
    assert_eq!(end.unwrap_err(), ChatError::Stopped);
    assert!(took < Duration::from_millis(50), "{took:?}");
    // The third message to the same program, so nothing was started again and nothing is lost.
    let reply = chat.turn(vec![Input::Text("hello".into())], &mut |_| {}, &Stop::new()).await.unwrap();
    assert!(reply.text.contains("Hello"), "{}", reply.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_that_forgot_everything_is_not_taken_for_the_old_one() {
    let home = Home::new("crash");
    let mut chat = home.open(Effort::Low);
    say(&mut *chat, "hello").await.unwrap();
    let end = say(&mut *chat, "die").await.unwrap_err();
    assert!(matches!(&end, ChatError::Other(w) if w.contains("out of memory")), "{end}");
    assert_eq!(say(&mut *chat, "repeat").await.unwrap_err(), ChatError::Full, "only once, and nothing was sent");
    assert_eq!(say(&mut *chat, "repeat").await.unwrap().text, "repeat", "nothing of the old conversation is told");
}

/// A strong model may think for minutes. Whoever waits hears that it lives, and gets no words that are none.
#[tokio::test(flavor = "multi_thread")]
async fn thinking_without_a_word_is_a_sign_of_life() {
    let home = Home::new("think");
    let mut chat = home.open(Effort::High);
    let mut news = Vec::new();
    let reply = chat.turn(vec![Input::Text("think".into())], &mut |n| news.push(n), &Stop::new()).await.unwrap();
    assert_eq!(reply.text, "thought");
    assert_eq!(news.pop(), Some(News::Text("thought".into())));
    assert!(!news.is_empty() && news.iter().all(|n| *n == News::Thinking(String::new())), "{news:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn signed_out_and_used_up_are_said_in_one_sentence() {
    let home = Home::new("trouble");
    fs::write(home.0.join("signed-out"), "").unwrap();
    let mut chat = home.open(Effort::Low);
    let end = say(&mut *chat, "hello").await.unwrap_err();
    assert!(matches!(&end, ChatError::Other(w) if w.contains("signed out") && w.contains("claude auth login")), "{end}");
    fs::remove_file(home.0.join("signed-out")).unwrap();

    say(&mut *chat, "plan").await.unwrap();
    assert_eq!(plan().five_hours.unwrap().used, 0.42);
    let end = say(&mut *chat, "limit").await.unwrap_err();
    assert!(matches!(&end, ChatError::Money(w) if w.starts_with("Your Claude plan's limit is reached. It opens again on 1") && w.contains("January at")), "{end}");
}

#[test]
fn another_makers_model_is_refused_before_anything_starts() {
    let setup = Setup { model: "gpt-6-luna".into(), ..Setup::default() };
    assert!(chat_in(setup, Place { program: Some(FAKE.into()), ..Place::default() }).is_err());
}
