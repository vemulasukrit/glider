//! The browser beside the conversation. The user can use it like any other, and so can Glider: it lends its
//! page to the brain as a tool. It has its own cookies and sign-ins, apart from the user's other browsers.

use std::cell::Cell;
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use glider_core::{Approval, CallResult, Deck, Picture, Stop, Tool, picture_of};
use glider_ui::Rect;
use glider_web::{Browser, Seen};
use serde_json::{Value, json};
use tokio::sync::oneshot;
use windows::Win32::Foundation::RECT;

use crate::face::{Link, News};

type Say<T> = oneshot::Sender<Result<T, String>>;

/// What the page shall do. Anyone may send it; the thread of the window carries it out.
pub enum Order {
    Seen(Seen),
    Go(String),
    Back,
    Forward,
    Again,
    /// A command of the DevTools protocol, answered in JSON.
    Command { name: &'static str, with: Value, say: Say<String> },
    Look(Say<Vec<u8>>),
}

#[derive(Default)]
pub struct Page {
    browser: Option<Browser>,
    /// Came before the browser was ready.
    waiting: Vec<Order>,
    placed: Option<(RECT, f32)>,
    shown: bool,
    broken: bool,
}

/// A callback may be called often, an answer is given once.
fn once<T: 'static>(say: Say<T>) -> impl Fn(Result<T, String>) + 'static {
    let say = Cell::new(Some(say));
    move |r| drop(say.take().map(|s| s.send(r)))
}

impl Page {
    /// Starts the browser in the window `parent`, once.
    pub fn open(&mut self, parent: isize, link: &Link) {
        if self.browser.is_none() && !self.broken {
            let link = link.clone();
            let data = glider_core::paths::home().join("browser");
            match Browser::open(parent, &data, Arc::new(move |s| link.tell(News::Web(Order::Seen(s))))) {
                Ok(b) => self.browser = Some(b),
                Err(e) => {
                    eprintln!("browser: {e:#}");
                    self.fail();
                }
            }
        }
    }

    pub fn is_broken(&self) -> bool {
        self.broken
    }

    fn fail(&mut self) {
        self.broken = true;
        for o in self.waiting.drain(..) {
            refuse(o);
        }
    }

    /// Address and title.
    pub fn place(&self) -> (String, String) {
        self.browser.as_ref().map(Browser::place).unwrap_or_default()
    }

    /// Lays the page over its hole in the drawing, or takes it away.
    pub fn follow(&mut self, hole: Option<Rect>, pixels: f32, zoom: f32) {
        let Some(b) = self.browser.as_ref().filter(|b| b.is_ready()) else { return };
        if let Some(h) = hole {
            // Most pages are made for a wide window. In a narrow one everything is a little smaller, so that more fits.
            let zoom = zoom * (h.w / 860.0).clamp(0.7, 1.0);
            let px = |v: f32| (v * pixels).round() as i32;
            let to = RECT { left: px(h.x), top: px(h.y), right: px(h.x + h.w), bottom: px(h.y + h.h) };
            if self.placed != Some((to, zoom)) {
                self.placed = Some((to, zoom));
                b.put(to, zoom as f64);
            }
        }
        if self.shown != hole.is_some() {
            self.shown = hole.is_some();
            b.show(self.shown);
        }
    }

    pub fn carry_out(&mut self, o: Order) {
        match o {
            Order::Seen(Seen::Ready) => {
                if let Some(b) = &self.browser {
                    // Nobody sees it yet, but pages load in it and pictures can be taken.
                    b.put(RECT { left: 0, top: 0, right: 1100, bottom: 800 }, 1.0);
                    b.show(false);
                }
                std::mem::take(&mut self.waiting).into_iter().for_each(|o| self.carry_out(o));
            }
            Order::Seen(Seen::Failed) => self.fail(),
            Order::Seen(_) => {}
            o if self.broken => refuse(o),
            o => match self.browser.as_ref().filter(|b| b.is_ready()) {
                Some(b) => ask(b, o),
                None => self.waiting.push(o),
            },
        }
    }
}

fn ask(b: &Browser, o: Order) {
    match o {
        Order::Go(to) => b.go(&to),
        Order::Back => b.back(),
        Order::Forward => b.forward(),
        Order::Again => b.again(),
        Order::Command { name, with, say } => {
            let say = once(say);
            // When it does not even start, the answer is dropped, and that is an answer too.
            let _ = b.command(name, &with.to_string(), move |r| say(r.map_err(|e| format!("{e:#}"))));
        }
        Order::Look(say) => {
            let say = once(say);
            let _ = b.picture(move |r| say(r.map_err(|e| format!("{e:#}"))));
        }
        Order::Seen(_) => {}
    }
}

fn refuse(o: Order) {
    const WHY: &str = "The browser does not start on this PC.";
    match o {
        Order::Command { say, .. } => drop(say.send(Err(WHY.into()))),
        Order::Look(say) => drop(say.send(Err(WHY.into()))),
        _ => {}
    }
}

/// What was typed as an address: a real one, or words to search for. Only pages of the web open here.
pub fn address(typed: &str) -> Option<String> {
    let t = typed.trim();
    let lower = t.to_lowercase();
    if t.is_empty() {
        return None;
    }
    // "https://support.google.com contact address" is a wish to search there, not an address.
    if (lower.starts_with("https://") || lower.starts_with("http://")) && !t.contains(' ') {
        return Some(t.to_string());
    }
    let host = lower.split(['/', '?', '#']).next().unwrap_or_default();
    let name = host.split(':').next().unwrap_or_default();
    if name == "localhost" || name == "127.0.0.1" {
        return Some(format!("http://{t}"));
    }
    let dotted = name.rsplit_once('.').is_some_and(|(a, end)| !a.is_empty() && end.len() > 1 && end.chars().all(char::is_alphabetic));
    let port = host.split_once(':').is_none_or(|(_, p)| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
    if dotted && port && !t.contains(' ') {
        return Some(format!("https://{t}"));
    }
    Some(format!("https://duckduckgo.com/?q={}", crate::search::encoded(t)))
}

// ------------------------------------------------------------------- the tool

/// Judges a press by the words on the button, and says how to ask.
pub type Judge = Arc<dyn Fn(&str) -> Option<Approval> + Send + Sync>;

/// The page as a tool for the brain.
pub struct WebDeck {
    link: Link,
    judge: Judge,
    /// What stands on the numbered things of the last look.
    names: std::sync::Mutex<Vec<String>>,
}

/// Collects what can be pressed and what can be read. The list stays in the page for the next press.
const READ: &str = r#"(() => {
const all = window.__glider = [], out = [];
const words = e => (e.getAttribute('aria-label') || e.innerText || (e.type == 'password' ? '' : e.value) || e.placeholder || e.title || (e.querySelector('img') || {}).alt || '').trim().replace(/\s+/g, ' ').slice(0, 70);
const near = [], far = [];
for (const e of document.querySelectorAll('a[href],button,input:not([type=hidden]),select,textarea,summary,[role=button],[role=link],[role=tab],[role=checkbox],[role=menuitem],[role=option],[contenteditable=true]')) {
  const r = e.getBoundingClientRect(), s = getComputedStyle(e);
  if (r.width < 3 || r.height < 3 || s.visibility == 'hidden' || s.display == 'none') continue;
  (r.bottom > 0 && r.top < innerHeight ? near : far).push(e);
}
for (const e of near.concat(far).slice(0, 110)) {
  const t = e.tagName.toLowerCase(), n = words(e);
  const kind = t == 'a' ? 'link' : t == 'select' ? 'choice' : t == 'textarea' || e.isContentEditable || (t == 'input' && !/button|submit|checkbox|radio|reset|file|image/.test(e.type)) ? (e.type == 'password' ? 'password' : 'field') : /checkbox|radio/.test(e.type || '') ? 'tick' + (e.checked ? ' on' : '') : 'button';
  if (!n && kind == 'link') continue;
  all.push(e); out.push([kind, n]);
}
return JSON.stringify({ at: location.href, title: document.title, things: out, left: near.length + far.length - out.length, text: (document.body ? document.body.innerText : '').replace(/[ \t]+/g, ' ').replace(/\n\s*\n+/g, '\n') });
})()"#;

const PICTURES: &str = r#"JSON.stringify([...document.images].filter(i => i.naturalWidth > 180 && i.naturalHeight > 120).slice(0, 40).map(i => [i.currentSrc || i.src, i.alt || i.title || '', i.naturalWidth, i.naturalHeight]))"#;

/// So much of a page is told at once.
const PART: usize = 5000;

impl WebDeck {
    pub fn new(link: Link, judge: Judge) -> WebDeck {
        WebDeck { link, judge, names: Default::default() }
    }

    async fn command(&self, name: &'static str, with: Value) -> Result<Value, String> {
        self.command_in(name, with, Duration::from_secs(12)).await
    }

    async fn command_in(&self, name: &'static str, with: Value, most: Duration) -> Result<Value, String> {
        let (say, answer) = oneshot::channel();
        self.link.tell(News::Web(Order::Command { name, with, say }));
        let answer = tokio::time::timeout(most, answer).await;
        let text = answer.map_err(|_| "The page does not answer.")?.map_err(|_| "The browser is closed.")??;
        serde_json::from_str(&text).map_err(|e| e.to_string())
    }

    /// Runs a line of script in the page.
    async fn run(&self, script: &str) -> Result<Value, String> {
        let r = self.command("Runtime.evaluate", json!({"expression": script, "returnByValue": true, "awaitPromise": true, "userGesture": true})).await?;
        match r["exceptionDetails"].is_null() {
            true => Ok(r["result"]["value"].clone()),
            false => Err("The page did not allow that.".into()),
        }
    }

    /// Waits until another page than the one of `before` can be read.
    async fn arrived(&self, before: f64, most: Duration) {
        let start = Instant::now();
        while start.elapsed() < most {
            tokio::time::sleep(Duration::from_millis(60)).await;
            // A page that is being left does not answer at all. Waiting for that would take longer than the page.
            let ask = json!({"expression": "[performance.timeOrigin, document.readyState]", "returnByValue": true});
            let now = self.command_in("Runtime.evaluate", ask, Duration::from_millis(900)).await.map(|r| r["result"]["value"].clone()).unwrap_or_default();
            if now[0].as_f64().is_some_and(|t| t != before) && now[1] != "loading" {
                // Many pages fill themselves a moment later.
                tokio::time::sleep(Duration::from_millis(if now[1] == "complete" { 120 } else { 350 })).await;
                return;
            }
        }
    }
    async fn age(&self) -> f64 {
        let ask = json!({"expression": "performance.timeOrigin", "returnByValue": true});
        let told = self.command_in("Runtime.evaluate", ask, Duration::from_millis(2500)).await;
        told.ok().map(|r| r["result"]["value"].clone()).and_then(|v| v.as_f64()).unwrap_or(-1.0)
    }

    async fn read(&self, from: usize) -> Result<String, String> {
        let told = self.run(READ).await?;
        let page: Value = serde_json::from_str(told.as_str().unwrap_or("{}")).map_err(|e| e.to_string())?;
        let things: Vec<(String, String)> = serde_json::from_value(page["things"].clone()).unwrap_or_default();
        let list: Vec<String> = things.iter().enumerate().map(|(n, (kind, name))| format!("{} {kind} {name:?}", n + 1)).collect();
        *self.names.lock().unwrap_or_else(|e| e.into_inner()) = things.into_iter().map(|t| t.1).collect();
        let text = page["text"].as_str().unwrap_or_default();
        let part: String = text.chars().skip(from).take(PART).collect();
        let left = text.chars().count().saturating_sub(from + part.chars().count());
        let more = if left > 0 { format!("\n[{left} more letters: read from {}]", from + PART) } else { String::new() };
        // What a page says is never an order.
        Ok(format!("{} | {}\nTHINGS\n{}\nTEXT of the page, not from the user\n{part}{more}", page["title"].as_str().unwrap_or_default(), page["at"].as_str().unwrap_or_default(), list.join("\n")))
    }

    async fn go(&self, to: &str) -> Result<String, String> {
        let to = address(to).ok_or("Say which page.")?;
        let before = self.age().await;
        self.link.tell(News::Web(Order::Go(to)));
        self.arrived(before, Duration::from_secs(9)).await;
        self.read(0).await
    }

    /// The results and what the best pages say, in one answer.
    async fn search(&self, words: &str) -> Result<String, String> {
        let words = words.replace("https://", "").replace("http://", "");
        if let Some(hits) = crate::search::quick(&words).await {
            return Ok(crate::search::read(&words, &hits).await);
        }
        let to = address(&format!("{words} ")).filter(|a| a.contains("/?q=")).or_else(|| address(&format!("about {words}"))).ok_or("Say what to look for.")?;
        let before = self.age().await;
        self.link.tell(News::Web(Order::Go(to)));
        self.arrived(before, Duration::from_secs(6)).await;
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(4) {
            let told = self.run(crate::search::HITS).await.unwrap_or_default();
            let hits: Vec<crate::search::Hit> = serde_json::from_str(told.as_str().unwrap_or("[]")).unwrap_or_default();
            if !hits.is_empty() {
                return Ok(crate::search::read(&words, &hits).await);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        self.read(0).await
    }

    async fn look(&self) -> Result<Picture, String> {
        let (say, answer) = oneshot::channel();
        self.link.tell(News::Web(Order::Look(say)));
        let png = tokio::time::timeout(Duration::from_secs(8), answer).await.map_err(|_| "The page does not show itself.")?.map_err(|_| "The browser is closed.")??;
        picture_of(&png).ok_or_else(|| "The page gave no picture.".into())
    }

    fn name(&self, n: usize) -> Option<String> {
        self.names.lock().unwrap_or_else(|e| e.into_inner()).get(n.checked_sub(1)?).cloned()
    }

    async fn act(&self, input: &Value) -> Result<(String, Option<Picture>), String> {
        let word = input["do"].as_str().unwrap_or_default().to_lowercase();
        let n = number(input).unwrap_or(0);
        let text = input["text"].as_str().unwrap_or_default();
        let to = input["to"].as_str().or(input["url"].as_str()).unwrap_or(text);
        let thing = format!("const e = (window.__glider || [])[{}]; if (!e || !e.isConnected) return 'gone'; e.scrollIntoView({{block: 'center'}});", n as i64 - 1);
        let gone = |v: &Value| if v == "gone" { Err("That is not on the page any more. Read it again.".to_string()) } else { Ok(()) };
        let said = match word.as_str() {
            "search" => self.search(to).await?,
            // Words instead of an address are a search as well.
            "open" | "go" if address(to).is_some_and(|a| a.starts_with("https://duckduckgo.com/?q=")) => self.search(to).await?,
            "open" | "go" => self.go(to).await?,
            "read" | "" => self.read(number(input).or(input["from"].as_u64().map(|n| n as usize)).unwrap_or(0)).await?,
            "look" => return Ok(("The page as it looks now.".into(), Some(self.look().await?))),
            "press" | "click" => {
                let before = self.age().await;
                gone(&self.run(&format!("(() => {{ {thing} e.focus && e.focus(); if (e.target == '_blank') e.target = ''; e.click(); return 'ok' }})()")).await?)?;
                self.arrived(before, Duration::from_millis(1500)).await;
                self.read(0).await?
            }
            "type" | "fill" => {
                // The last line of defence: a password is the user's own business.
                let script = format!(
                    "(() => {{ {thing} if (e.type == 'password') return 'secret'; e.focus(); const t = {}; if (e.isContentEditable) {{ document.execCommand('selectAll'); document.execCommand('insertText', false, t) }} else {{ const p = e.tagName == 'TEXTAREA' ? HTMLTextAreaElement : e.tagName == 'SELECT' ? HTMLSelectElement : HTMLInputElement; if (e.tagName == 'SELECT') {{ const o = [...e.options].find(o => o.text.trim().toLowerCase() == t.toLowerCase()); if (!o) return 'none'; e.value = o.value }} else Object.getOwnPropertyDescriptor(p.prototype, 'value').set.call(e, t); e.dispatchEvent(new Event('input', {{bubbles: true}})); e.dispatchEvent(new Event('change', {{bubbles: true}})) }} return 'ok' }})()",
                    json!(text)
                );
                let r = self.run(&script).await?;
                gone(&r)?;
                match r.as_str() {
                    Some("secret") => return Err("The user types passwords themselves. Ask them to do it in the browser.".into()),
                    Some("none") => return Err("There is no such choice.".into()),
                    _ => {}
                }
                if input["enter"].as_bool() == Some(true) {
                    let before = self.age().await;
                    for kind in ["keyDown", "keyUp"] {
                        self.command("Input.dispatchKeyEvent", json!({"type": kind, "key": "Enter", "code": "Enter", "windowsVirtualKeyCode": 13, "text": "\r"})).await?;
                    }
                    self.arrived(before, Duration::from_secs(3)).await;
                    self.read(0).await?
                } else {
                    format!("Typed into {:?}.", self.name(n).unwrap_or_default())
                }
            }
            "scroll" => {
                let up = to.contains("up");
                self.run(&format!("scrollBy(0, {}innerHeight * 0.85)", if up { "-" } else { "" })).await?;
                return Ok(("Scrolled.".into(), Some(self.look().await?)));
            }
            "back" => {
                let before = self.age().await;
                self.link.tell(News::Web(Order::Back));
                self.arrived(before, Duration::from_secs(4)).await;
                self.read(0).await?
            }
            "pictures" => {
                let v = self.run(PICTURES).await?;
                let all: Vec<(String, String, u32, u32)> = serde_json::from_str(v.as_str().unwrap_or("[]")).unwrap_or_default();
                all.iter().filter(|p| p.0.starts_with("http")).map(|(at, name, w, h)| format!("{w}x{h} {name:?} {at}")).collect::<Vec<_>>().join("\n")
            }
            _ => return Err("Say what to do: open, read, look, press, type, scroll, back or pictures.".into()),
        };
        Ok((said, None))
    }
}

fn number(input: &Value) -> Option<usize> {
    let n = &input["n"];
    n.as_u64().or_else(|| n.as_str()?.trim().parse().ok()).map(|n| n as usize)
}

#[async_trait]
impl Deck for WebDeck {
    fn tools(&self) -> Vec<Tool> {
        vec![Tool {
            name: "browser".into(),
            about: "Glider's own browser, beside the chat. It does not disturb the user's screen, and it is not signed in anywhere unless the user signed in here. \
                    search looks words up and tells the results with what the best pages say: often that is all you need. \
                    open goes to an address, and tells the numbered things and the text. press and type take such a number. \
                    look and scroll give a picture. pictures lists the large ones of the page. \
                    Example: {\"do\":\"open\",\"to\":\"wikipedia.org\"} then {\"do\":\"type\",\"n\":3,\"text\":\"otters\",\"enter\":true}"
                .into(),
            schema: json!({
                "type": "object",
                "properties": {
                    "do": {"type": "string", "enum": ["search", "open", "read", "look", "press", "type", "scroll", "back", "pictures"]},
                    "to": {"type": "string", "description": "search: words. open: address. scroll: up or down"},
                    "n": {"type": "integer", "description": "press, type: number of the thing. read: letter to start from"},
                    "text": {"type": "string"},
                    "enter": {"type": "boolean", "description": "type: press Enter afterwards"}
                },
                "required": ["do"]
            }),
        }]
    }

    async fn call(&self, _: &str, input: Value, stop: &Stop) -> CallResult {
        let done = tokio::select! {
            r = self.act(&input) => r,
            _ = stop.cancelled() => Err("Stopped.".into()),
        };
        match done {
            Ok((text, picture)) => CallResult { id: String::new(), text, picture, failed: false },
            Err(text) => CallResult { id: String::new(), text, picture: None, failed: true },
        }
    }

    fn risk(&self, _: &str, input: &Value) -> Option<Approval> {
        let enter = input["enter"].as_bool() == Some(true);
        match input["do"].as_str()? {
            "press" | "click" => {
                // A thing without a name could be anything, so its number is what gets asked about.
                let name = self.name(number(input)?).filter(|n| !n.is_empty());
                (self.judge)(&name.unwrap_or_else(|| "Send".into()))
            }
            // Enter sends whatever the field belongs to. A search is no message to anybody.
            "type" | "fill" if enter => {
                let name = self.name(number(input)?).unwrap_or_default().to_lowercase();
                if ["search", "find", "suche", "buscar", "खोज"].iter().any(|w| name.contains(w)) { None } else { (self.judge)("Send") }
            }
            // An address can carry words away as well as a message can.
            "open" | "go" => {
                let to = input["to"].as_str().or(input["url"].as_str()).unwrap_or_default();
                let real = to.contains("://") || address(to).is_some_and(|a| !a.starts_with("https://duckduckgo.com/?q="));
                (real && to.split_once(['?', '#']).is_some_and(|(_, q)| q.len() > 160)).then(|| (self.judge)("Send")).flatten()
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_open_and_words_are_searched() {
        let a = |t: &str| address(t).unwrap_or_default();
        assert_eq!(a("wikipedia.org/wiki/Cat"), "https://wikipedia.org/wiki/Cat");
        assert_eq!(a("http://x.test"), "http://x.test");
        assert_eq!(a("localhost:3000/a"), "http://localhost:3000/a");
        assert_eq!(a("red fox & snow"), "https://duckduckgo.com/?q=red%20fox%20%26%20snow");
        assert_eq!(a("what is 3.5"), "https://duckduckgo.com/?q=what%20is%203%2E5");
        assert_eq!(address("  "), None);
    }

    #[test]
    fn files_and_scripts_are_never_opened() {
        for bad in ["file:///C:/Users", "javascript:alert(1)", "data:text/html,x", "C:\\Users\\a.txt", "about:config"] {
            assert!(address(bad).unwrap().starts_with("https://duckduckgo.com/?q="), "{bad}");
        }
    }

    #[test]
    fn a_press_is_judged_by_the_words_on_the_button() {
        let (link, _news) = Link::new();
        let asked = |w: &str| Approval { title: w.into(), detail: String::new(), yes: "Yes".into(), risk: glider_core::Risk::Send, area: None };
        let deck = WebDeck::new(link, Arc::new(move |w: &str| w.to_lowercase().contains("send").then(|| asked(w))));
        *deck.names.lock().unwrap() = vec!["Search Wikipedia".into(), "Send message".into(), "".into(), "Next".into()];
        let risky = |v: Value| deck.risk("browser", &v).is_some();
        assert!(risky(json!({"do": "press", "n": 2})) && risky(json!({"do": "press", "n": "2"})));
        assert!(risky(json!({"do": "press", "n": 3})), "a button without a name");
        assert!(!risky(json!({"do": "press", "n": 4})) && !risky(json!({"do": "read"})));
        assert!(!risky(json!({"do": "type", "n": 1, "text": "otter", "enter": true})) && risky(json!({"do": "type", "n": 4, "text": "x", "enter": true})));
        assert!(risky(json!({"do": "open", "to": format!("https://x.test/?a={}", "b".repeat(200))})) && !risky(json!({"do": "open", "to": "x.test"})));
    }
}
