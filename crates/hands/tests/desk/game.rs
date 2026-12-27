//! Loops as a model writes them, in a real browser that nobody can see: one on a page that exists nowhere else, and
//! one on the well-known number game. Glider's own code knows neither of them. In the end the page itself is asked.

use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use glider_brain::mind::{Lane, NoMind};
use glider_brain::{Body, Brain, Doors};
use glider_core::face::{Placed, Question, Spend, Status};
use glider_core::{Act, Approval, Area, Command, Decision, Effort, Eyes, Face, Hands, Input, Kind, Look, LookAt, Picture, Point, Read, Scene, Screen, Settings, Silent, Stop, Target};
use glider_models::scripted::{Scripted, Turn};
use windows::Win32::Graphics::Gdi::*;

use crate::browser::Browser;
use crate::kit::*;

windows_core::link!("user32.dll" "system" fn PrintWindow(window: isize, dc: HDC, how: u32) -> i32);

/// The picture of one window. The screen itself shows the user's desktop and not this one.
pub struct WindowEyes(pub isize, pub Area);

impl Eyes for WindowEyes {
    fn look(&self, ask: &Look) -> anyhow::Result<Picture> {
        let a = if let LookAt::Area(a) = ask.at { a } else { self.1 };
        let (w, h) = (self.1.w, self.1.h);
        let mut px = vec![0u8; (w * h * 4) as usize];
        unsafe {
            let screen = GetDC(None);
            let (dc, map) = (CreateCompatibleDC(Some(screen)), CreateCompatibleBitmap(screen, w, h));
            let old = SelectObject(dc, map.into());
            const EVERYTHING_DRAWN: u32 = 2;
            let is_done = PrintWindow(self.0, dc, EVERYTHING_DRAWN) != 0;
            let mut info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
            GetDIBits(dc, map, 0, h as u32, Some(px.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
            SelectObject(dc, old);
            let _ = (DeleteObject(map.into()), DeleteDC(dc), ReleaseDC(None, screen));
            anyhow::ensure!(is_done, "the window gives no picture");
        }
        // Smaller, but never out of shape, as the real eyes do it.
        let small = (ask.max_w as f32 / a.w as f32).min(ask.max_h as f32 / a.h as f32).min(1.0);
        let (tw, th) = (((a.w as f32 * small) as i32).max(1), ((a.h as f32 * small) as i32).max(1));
        let mut rgb = Vec::with_capacity((tw * th * 3) as usize);
        for y in 0..th {
            for x in 0..tw {
                let (sx, sy) = (a.x - self.1.x + x * a.w / tw, a.y - self.1.y + y * a.h / th);
                let at = ((sy.clamp(0, h - 1) * w + sx.clamp(0, w - 1)) * 4) as usize;
                rgb.extend([px[at + 2], px[at + 1], px[at]]);
            }
        }
        let mut hash = std::hash::DefaultHasher::new();
        rgb.hash(&mut hash);
        let mut bytes = Vec::new();
        let mut png = png::Encoder::new(&mut bytes, tw as u32, th as u32);
        png.set_color(png::ColorType::Rgb);
        png.set_compression(png::Compression::Fast);
        png.write_header()?.write_image_data(&rgb)?;
        Ok(Picture { w: tw as u32, h: th as u32, covers: a, bytes: bytes.into(), mime: "image/png", print: hash.finish() })
    }
    fn settle(&self, _: Duration, _: Duration) -> bool {
        true
    }
    fn screens(&self) -> Vec<Screen> {
        Vec::new()
    }
}

/// Says when the task is over, and prints what the user would see.
#[derive(Default)]
struct Ends(AtomicBool);

#[async_trait::async_trait]
impl Face for Ends {
    fn status(&self, s: Status) {
        println!("    {s:?}");
        if matches!(s, Status::Done { .. } | Status::Trouble { .. }) {
            self.0.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }
    fn heard(&self, _: &str, _: bool) {}
    fn saying(&self, t: &str) {
        println!("    says {t}");
    }
    fn show(&self, _: Placed) {}
    fn spend(&self, _: Spend) {}
    fn fly(&self, _: Point, _: bool) -> u32 {
        0
    }
    async fn ask(&self, _: Question) -> Option<String> {
        None
    }
    async fn approve(&self, _: Approval) -> Decision {
        Decision::No
    }
}

pub struct NoFace;

#[async_trait::async_trait]
impl Face for NoFace {
    fn status(&self, _: Status) {}
    fn heard(&self, _: &str, _: bool) {}
    fn saying(&self, _: &str) {}
    fn show(&self, _: Placed) {}
    fn spend(&self, _: Spend) {}
    fn fly(&self, _: Point, _: bool) -> u32 {
        0
    }
    async fn ask(&self, _: Question) -> Option<String> {
        None
    }
    async fn approve(&self, _: Approval) -> Decision {
        Decision::No
    }
}

/// What a model would write for a page that it sees for the first time.
const BUOYS: &str = "
function item(name){return see().items.filter(function(i){return i.name.indexOf(name)==0})[0]}
var sea=item('Sea chart'),u=sea.w/700,n=0;
for(var harbour=1;harbour<=4;harbour++){
  var flag=pic(sea.x,sea.y,sea.w,Math.floor(40*u))[0][0],board=pic(sea.x,sea.y+Math.floor(40*u),sea.w,Math.floor(480*u),10,6);
  for(var r=0;r<6;r++)for(var c=0;c<10;c++)if(near(board[r][c],flag)<30){
    if(!act('press @'+Math.round(sea.x+(c*70+35)*u)+','+Math.round(sea.y+(80+r*80)*u)+' \"buoy\"'))return {stuck:[r,c],board:board,flag:flag};n++}
  if(harbour<4)act('press \"Next harbour\"');
}
return {pressed:n};";

/// The same for the number game: colours in, keys out, thinking in between.
const NUMBERS: &str = "
var b=see().items.filter(function(i){return i.name=='Game board'})[0],C=[['cdc1b4',0],['eee4da',1],['ede0c8',2],['f2b179',3],['f59563',4],['f67c5f',5],['f65e3b',6],['edcf72',7],['edcc61',8],['edc850',9],['edc53f',10],['edc22e',11]];
var p=15/500*b.w,s=121.25/500*b.w,q=106.25/500*b.w;
function look(){var g=pic(Math.round(b.x+p),Math.round(b.y+p),Math.round(3*s+q),Math.round(3*s+q),4,4),o=[];for(var r=0;r<4;r++)for(var c=0;c<4;c++){var m=C.map(function(k){return near(g[r][c],k[0])}),i=m.indexOf(Math.min.apply(null,m));o.push(m[i]>3?-1:C[i][1])}return o}
function row(a){var v=a.filter(function(x){return x}),o=[],e=0;for(var i=0;i<v.length;i++){if(v[i]==v[i+1]){o.push(v[i]+1);e+=1<<(v[i]+1);i++}else o.push(v[i])}while(o.length<4)o.push(0);return [o,e]}
function move(g,d){var o=g.slice(),e=0;for(var i=0;i<4;i++){var ix=[0,1,2,3].map(function(j){return d==0?i*4+j:d==1?i*4+3-j:d==2?j*4+i:(3-j)*4+i}),r=row(ix.map(function(k){return g[k]}));e+=r[1];ix.forEach(function(k,j){o[k]=r[0][j]})}return o.join()==g.join()?null:[o,e]}
var W=[16,15,14,13,9,10,11,12,8,7,6,5,1,2,3,4];
function worth(g){var v=0,f=0;for(var i=0;i<16;i++){v+=(1<<g[i])*W[i];if(!g[i])f++}return v*0.4+f*60}
function best(g,d){var m=-1e9,w=-1;for(var k=0;k<4;k++){var t=move(g,k);if(!t)continue;var v=t[1]+(d?after(t[0],d-1):worth(t[0]));if(v>m){m=v;w=k}}return [w,w<0?worth(g)-9999:m]}
function after(g,d){var f=[];for(var i=0;i<16;i++)if(!g[i])f.push(i);if(!f.length)return worth(g);var v=0,u=f.slice(0,5);u.forEach(function(i){var h=g.slice();h[i]=1;v+=best(h,d)[1]});return v/u.length}
var K=['left','right','up','down'],n=0,t=Date.now(),g=look();
while(Date.now()-t<LONG){if(g.indexOf(-1)>=0){wait(10);g=look();continue}var k=best(g,1)[0];if(k<0)break;var want=move(g,k)[0];act('key '+K[k]);n++;
  g=until(function(){var x=look();if(x.indexOf(-1)>=0)return false;var d=0;for(var i=0;i<16;i++)if(x[i]!=want[i])d++;return d==1&&x},900)||look()}
return {moves:n,best:Math.pow(2,Math.max.apply(null,g))};";

/// The user's own Claude, with everything written down that it says and costs.
struct Printed(Box<dyn glider_core::Chat>, String, Instant);

#[async_trait::async_trait]
impl glider_core::Chat for Printed {
    async fn turn(&mut self, new: Vec<Input>, news: &mut (dyn FnMut(glider_core::News) + Send), stop: &Stop) -> Result<glider_core::Reply, glider_core::ChatError> {
        for i in &new {
            if let Input::Text(t) = i {
                println!("  {:.1} TO {}: {}", self.2.elapsed().as_secs_f32(), self.1, t.chars().take(900).collect::<String>());
            }
        }
        let reply = self.0.turn(new, news, stop).await;
        match &reply {
            Ok(r) => println!("  {:.1} FROM {} (in {} cached {} written {} out {}): {}", self.2.elapsed().as_secs_f32(), self.1, r.usage.input, r.usage.cache_read, r.usage.cache_write, r.usage.output, r.text),
            Err(e) => println!("  {:.1} {} failed: {e}", self.2.elapsed().as_secs_f32(), self.1),
        }
        reply
    }
    async fn warm(&mut self) -> Result<(), glider_core::ChatError> {
        self.0.warm().await
    }
    fn spent(&self) -> glider_core::Usage {
        self.0.spent()
    }
}

/// Real Claude on the page that nobody knows. It uses a little of the user's plan, so only `LIVE=1` starts it.
pub fn page_live_claude_on_a_page_that_nobody_knows() {
    if std::env::var_os("LIVE").is_none() {
        return println!("  only with LIVE=1");
    }
    let words = std::env::var("LIVE_WORDS").unwrap_or_else(|_| "on this chart press every buoy that has the colour of the flag, that's the long bar on top, then go to the next harbour. do four harbours".into());
    let (page, _) = on_a_page("unseen.html", "Glider buoy desk", "Right: 0", None, Mode::Live(&words), 150);
    println!("  the page says: Right: {}", page.items.iter().find_map(|i| i.name.strip_prefix("Right: ")).expect("the page counts"));
}

/// Tasks of the kind people show in films about such helpers, with the user's own Claude. `LIVE=1` and `TASK=quiz`.
pub fn page_live_video_tasks() {
    const TASKS: [(&str, &str, &str); 8] = [
        ("quiz", "press start, then look up the rarest answer to that question in the answer list, go back, type it in and submit it. you only have 25 seconds", "right"),
        ("type", "type this text into the box as fast as you can", " 0 wrong"),
        ("beat", "turn the clap up a bit, then add one more clap right before the last one, and take the very first clap out", "Clap 7,14,15 at"),
        ("edit", "let's put the exposure at one || no, I don't like that, go back || raise Steve's audio by two, then export it and title it I love me", "Exposure 0; Steve audio dB -2; Music audio dB -9; exported \"I love me\""),
        ("feed", "keep scrolling until there's one with a boat, then like that one", "liked 8"),
        ("cards", "put the knight on the bridge on the left, then heal my weak tower", "Knight at row"),
        ("claw", "pick up the green can with the arm and put it into the grey tray", "can in the tray"),
        ("watch", "pause the film the moment the red light turns green", "ms after green"),
    ];
    if std::env::var_os("LIVE").is_none() {
        return println!("  only with LIVE=1");
    }
    let task = std::env::var("TASK").expect("TASK says which");
    let (name, words, want) = *TASKS.iter().find(|t| t.0 == task).expect("a task");
    let (page, _) = on_a_page(&format!("video.html?{name}"), "Glider video desk", "State: ", None, Mode::Live(words), 100);
    let state = page.items.iter().find_map(|i| i.name.strip_prefix("State: ")).expect("the page tells").to_string();
    println!("  the page says: {state}");
    assert!(state.contains(want), "wanted: {want}");
}

enum Mode<'a> {
    /// The pretend model writes this program.
    Program(&'a str),
    /// The user's own Claude gets these words.
    Live(&'a str),
}

fn with_a_loop(file: &str, title: &str, ready: &str, before: Option<&str>, program: &str, longest: u64) -> (String, Scene) {
    let (page, result) = on_a_page(file, title, ready, before, Mode::Program(program), longest);
    (result, page)
}

/// The whole brain with a pretend model that writes this loop, on one page in a hidden browser.
fn on_a_page(file: &str, title: &str, ready: &str, before: Option<&str>, mode: Mode, longest: u64) -> (Scene, String) {
    let (file, query) = file.split_once('?').map_or((file, String::new()), |(f, q)| (f, format!("?{q}")));
    let browser = Browser::open(file, &query);
    assert!(browser.is_some(), "Edge is not installed");
    let hands = Arc::new(start_hands(&[]));
    let look = || hands.read(&Read { window: Some(title.into()), ..Read::default() }).ok();
    let began = Instant::now();
    let scene = loop {
        if let Some(scene) = look().filter(|s| s.items.iter().any(|i| i.name.contains(ready))) {
            break scene;
        }
        assert!(began.elapsed() < Duration::from_secs(40), "the page never showed");
        std::thread::sleep(Duration::from_millis(100));
    };
    // The press also makes this the window that Glider works in.
    if let Some(name) = before {
        assert!(hands.act(&Act::press(Target::Id(find(&scene, Kind::Button, name).id)), &Stop::new()).ok);
        std::thread::sleep(Duration::from_millis(500));
    }
    let window = scene.window.clone().expect("a window");
    let face = Arc::new(Ends::default());
    let body = Body { eyes: Arc::new(WindowEyes(window.hwnd, window.area)), hands: hands.clone(), face: face.clone(), talk: Arc::new(Silent) };
    let (program, live) = match mode {
        Mode::Program(p) => (p, None),
        Mode::Live(words) => ("", Some(words.to_string())),
    };
    let written = format!("use loop {{\"name\":\"test\"}} script <<{program}\n>>");
    let model = Scripted::new(["look".to_string(), written, "done \"ok\"".into()].map(Turn::says).to_vec());
    let (door, lane) = (model.clone(), |m: &str| Lane { model: m.into(), effort: Effort::Low, fast: false });
    let is_live = live.is_some();
    // What is said one after the other, each when the one before is done.
    let mut said: std::collections::VecDeque<String> = live.iter().flat_map(|l| l.split(" || ")).map(str::to_string).collect();
    let first = said.pop_front();
    let doors = Doors {
        library: None,
        imagine: None,
        free: Arc::new(AtomicBool::new(true)),
        chat: Arc::new(move |setup| {
            if !is_live {
                return Ok(Box::new(door.clone()));
            }
            let name = setup.model.clone();
            Ok(Box::new(Printed(glider_link::agents::chat(setup)?, name, began)))
        }),
        agent: Arc::new(|_| Err(glider_core::ChatError::Other("none here".into()))),
        mind: Arc::new(NoMind { quick: lane(&Settings::default().model), strong: lane(&Settings::default().adviser) }),
        clock: Arc::new(move || began.elapsed().as_secs_f64()),
    };
    // Only into a folder of our own, never into the user's.
    let timeline = std::env::var_os("GLIDER_HOME").map(|home| std::path::Path::new(&home).join("last-talk.txt"));
    if timeline.is_some() {
        glider_core::trail::begin(began);
    }
    let result = tokio::runtime::Runtime::new().expect("a runtime").block_on(async {
        let brain = Brain::start(body, Settings::default(), Vec::new(), doors);
        brain.send(Command::Say(first.unwrap_or_else(|| "do the whole thing on this page by its rule".into())));
        let until = Instant::now() + Duration::from_secs(longest);
        loop {
            if is_live {
                if face.0.load(std::sync::atomic::Ordering::Relaxed)
                    && let Some(next) = said.pop_front()
                {
                    face.0.store(false, std::sync::atomic::Ordering::Relaxed);
                    println!("  {:.1} the user says: {next}", began.elapsed().as_secs_f32());
                    brain.send(Command::Say(next));
                }
                if face.0.load(std::sync::atomic::Ordering::Relaxed) || Instant::now() > until {
                    // A rule works on when the answer is long over.
                    if file == "video.html" && query == "?watch" {
                        tokio::time::sleep(Duration::from_secs(14)).await;
                    }
                    return String::new();
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
            let heard = model.heard();
            let texts = heard.iter().flatten().filter_map(|i| if let Input::Text(t) = i { Some(t.clone()) } else { None });
            if let Some(line) = texts.flat_map(|t| t.lines().map(str::to_string).collect::<Vec<_>>()).find(|l| l.contains("RESULT loop") || l.contains("use loop") && l.contains("FAILED")) {
                return line;
            }
            assert!(Instant::now() < until, "no end: {heard:#?}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    });
    println!("  {result}");
    if let Some(text) = timeline.and_then(|t| std::fs::read_to_string(t).ok()) {
        text.lines().filter(|l| l.contains("loop \"") || l.contains("used ")).for_each(|l| println!("  {l}"));
    }
    std::thread::sleep(Duration::from_millis(400));
    (look().expect("the page can be read"), result)
}

pub fn page_loop_on_a_page_that_nobody_knows() {
    let (result, page) = with_a_loop("unseen.html", "Glider buoy desk", "Right: 0", None, BUOYS, 60);
    let told = page.items.iter().find_map(|i| i.name.strip_prefix("Right: ")).expect("the page counts").to_string();
    println!("  the page says: Right: {told}");
    let pressed: u32 = result.split("\"pressed\":").nth(1).and_then(|t| t.split('}').next()?.parse().ok()).unwrap_or_else(|| panic!("{result}"));
    assert!(pressed > 30 && told == format!("{pressed} Wrong: 0 Harbour: 4"), "{result}, the page says {told}");
}

/// An arm that is steered by what the picture shows, as a model once wrote it. The page itself says where the can is.
const ARM: &str = r#"
var cam=see().items.filter(function(i){return i.name.indexOf('Robot arm')==0})[0],L=cam.x,T=cam.y,W=cam.w,H=cam.h,u=W/700,looks=0,spent=0;
function dark(s){return parseInt(s.substr(-6,2),16)<110&&parseInt(s.substr(-4,2),16)<110&&parseInt(s.substr(-2,2),16)<110}
function claw(){var t=Date.now(),p=pic(L,T,W,H,140,96);looks++;spent+=Date.now()-t;var w=W/p[0].length,h=H/p.length,x0=1e9,x1=-1,y1=-1;for(var r=0;r<p.length;r++)for(var c=0;c<p[r].length;c++)if(dark(p[r][c])){var x=L+(c+0.5)*w;x0=Math.min(x0,x);x1=Math.max(x1,x);y1=Math.max(y1,T+(r+0.5)*h)}return x1<0?null:{x:(x0+x1)/2,y:y1-28*u}}
function go(tx,ty){for(var i=0;i<120;i++){var c=claw();if(!c)return false;var dx=tx-c.x,dy=ty-c.y,k=Math.abs(dx)>6*u?(dx>0?'D':'A'):Math.abs(dy)>6*u?(dy>0?'S':'W'):null;if(!k)return true;act('press "'+k+'"')}return false}
var a=go(L+520*u,T+330*u);act('press "E"');var b=go(L+190*u,T+370*u);act('press "E"');
return {can:a,tray:b,looks:looks,each:Math.round(spent/looks)};"#;

pub fn page_loop_steers_an_arm_by_what_it_sees() {
    let (result, page) = with_a_loop("video.html?claw", "Glider video desk", "State: ", None, ARM, 100);
    let state = page.items.iter().find_map(|i| i.name.strip_prefix("State: ")).expect("the page tells").to_string();
    println!("  the page says: {state}");
    assert!(state.starts_with("can in the tray"), "{result}");
}

pub fn page_loop_plays_by_rules_that_only_the_model_knows() {
    let long = std::env::var("GAME_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(30u64);
    let (result, page) = with_a_loop("game.html", "Glider test game", "Board: ", Some("New Game"), &NUMBERS.replace("LONG", &(long * 1000).to_string()), long + 30);
    let board = page.items.iter().find_map(|i| i.name.strip_prefix("Board: ")).expect("the page tells").to_string();
    println!("  the page says: {board}");
    let number = |after: &str, text: &str| -> u32 { text.split(after).nth(1).map(|t| t.chars().take_while(char::is_ascii_digit).collect::<String>()).and_then(|t| t.parse().ok()).unwrap_or(0) };
    let (pressed, moved) = (number("\"moves\":", &result), number(" after ", &board));
    assert!(moved > 40 && pressed.abs_diff(moved) <= 1 + pressed / 50, "{result}, the page says {board}");
}
