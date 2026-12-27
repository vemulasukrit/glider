//! Puts all parts together. Every part works without knowing the others; only this file does.

use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Instant;

use anyhow::{Result, anyhow};
use glider_brain::{Body, Brain, Doors};
use glider_core::{By, Clock, Deck, Eyes, Hands, Heard, Mic, Settings, Silent, Talk, Wire, trail};
use glider_experts::ExpertDeck;
use glider_eyes::ScreenEyes;
use glider_hands::{DeskHands, HandsOptions};
use glider_link::inside::Inside;
use glider_live::{Link, News, Options};
use glider_tools::{CaptureDeck, PcDeck};
use glider_ui::Pic;
use glider_voice::{Better, Exact, Voice, Warm};
use tokio::runtime::Runtime;

use crate::engine::{Works, see_accounts, show_tools};
use crate::switch::{Build, Switches};

/// The running Glider's tools for another program. That Glider asks the user itself before
/// anything that needs a yes.
pub async fn lend() -> Result<()> {
    let deck = glider_link::pipe::join().await.ok_or_else(|| anyhow!("Glider is not open. Start it, then try again."))?;
    glider_link::mcp::serve(deck).await
}

/// Everything that can be switched off on the tools page.
///
/// `inside` the Claude app files, commands and code are the app's own work.
fn tools(settings: &Settings, link: &Link, eyes: &ScreenEyes, inside: bool) -> Switches {
    let taken: Arc<dyn Deck> = Arc::new(CaptureDeck::new(Arc::new(eyes.clone())));
    let pc: Arc<dyn Deck> = Arc::new(PcDeck::new(settings));
    let judge = Arc::new(|words: &str| glider_tools::risk::press(words, "browser").map(|r| glider_tools::risk::approval(r, words)));
    let web: Arc<dyn Deck> = Arc::new(glider_live::WebDeck::new(link.clone(), judge));
    let news = link.clone();
    // The last line a long job printed stands under its step.
    let experts: Arc<dyn Deck> = Arc::new(ExpertDeck::new(Some(Arc::new(move |line: &str| news.tell(News::Because { note: line.into(), from: Vec::new() })))));
    let found: Vec<&str> = if inside { Vec::new() } else { glider_experts::programs::find().iter().map(|f| f.program.name).collect() };
    let here = if found.is_empty() { "None found on this PC".into() } else { found.join(", ") };
    let mut all = Build::default();
    if !inside {
        all = all
            .add("files", "On this PC", Pic::Folder, "Files", "Read, write and tidy, with a way back", pc.clone(), &["files"])
            .add("shell", "On this PC", Pic::Terminal, "Commands", "Anything that changes the PC needs your word first", pc.clone(), &["shell"]);
    }
    // Work in other programs by script is Claude's own there too. It needs no list of programs.
    if !inside {
        all = all.add("experts", "Expert programs", Pic::Layers, "Exact work, measured afterwards", &here, experts, &["expert", "measure"]);
    }
    all.add("clipboard", "On this PC", Pic::Copy, "Clipboard", "Copy and paste between programs", pc.clone(), &["clipboard"])
        .add("pc", "On this PC", Pic::Tune, "Sound, light and music", "The small controls of Windows", pc, &["pc"])
        .add("capture", "On this PC", Pic::Eye, "Photos, clips and camera", "Pictures of the screen as files. The camera asks first", taken, &["capture"])
        .add("browser", "On this PC", Pic::Globe, "Browser", "Its own, beside the chat, with its own sign-ins", web, &["browser"])
        .done()
}

/// How the app is started.
#[derive(Default)]
pub struct How {
    pub window: bool,
    pub hidden: bool,
    /// The Claude app has started it as its add-on.
    pub inside: Option<Inside>,
    /// Claude's own dictation, as the ear.
    pub ear: Option<Warm>,
    /// The sign in the app's message box, which shows what Glider is doing.
    pub spot: Option<glider_spot::Spot>,
    /// For the Glider that takes over when this one goes away with its session.
    pub awake: Option<Arc<crate::one::Mark>>,
    /// The Claude app is set to "bypass permissions" right now.
    pub free: Arc<std::sync::atomic::AtomicBool>,
}

/// Runs the app until it is closed. The screen stays on this thread, everything else goes to `rt`.
pub fn app(rt: &Runtime, link: Link, news: Receiver<News>, how: How) -> Result<()> {
    let How { window, hidden, inside, ear, spot, awake, free } = how;
    let alone = inside.is_some();
    let now = inside.clone().map(|app| {
        Box::new(move |doing: &'static str| {
            app.tell(serde_json::json!({"now": doing}));
            if let Some(awake) = &awake {
                awake.set(matches!(doing, "listening" | "working"));
            }
            if let Some(spot) = &spot {
                spot.show(match doing {
                    "waiting" => glider_spot::Look::Waiting,
                    "listening" => glider_spot::Look::Listening,
                    "working" => glider_spot::Look::Working,
                    _ => glider_spot::Look::Off,
                });
            }
        }) as Box<dyn Fn(&'static str)>
    });
    let mut settings = Settings::load();
    if alone {
        // Which model thinks is our choice there, whatever an older Glider has written down.
        let usual = Settings::default();
        (settings.engine, settings.model, settings.adviser, settings.effort) = (usual.engine, usual.model, usual.adviser, usual.effort);
    }
    let start = Instant::now();
    trail::begin(start);
    let clock: Clock = Arc::new(move || start.elapsed().as_secs_f64());
    // Tests want to know how long each part takes to get ready.
    let ready = |part: &str| if hidden { eprintln!("{:6.2} s  {part}", start.elapsed().as_secs_f32()) };
    let eyes = ScreenEyes::start(Default::default())?;
    ready("eyes");
    let hands: Arc<dyn Hands> = Arc::new(DeskHands::start(HandsOptions { hidden_apps: settings.hidden_apps.clone(), ignore_pid: std::process::id() })?);
    let hands = if hidden { Arc::new(crate::tied::Tied(hands)) as Arc<dyn Hands> } else { hands };
    ready("hands");
    let secret = hands.clone();
    eyes.set_private(Arc::new(move || secret.private_areas()));

    let _inside = rt.enter();
    let switches = tools(&settings, &link, &eyes, alone);
    ready("tools");
    // Voice and brain need each other. Voice comes first and gets the brain a moment later;
    // nobody has spoken by then.
    let brain: Arc<OnceLock<Brain>> = Arc::default();
    // One line to the user's own ChatGPT program, for hearing and for pictures. It starts with the first need.
    // Inside the Claude app there is only Claude.
    let codex: Option<Arc<dyn Wire>> = if alone { None } else { glider_link::agents::program("codex").map(glider_voice::codex) };
    let better = ear.map(Better::Claude).or_else(|| codex.clone().map(|w| Better::ChatGpt(Exact::real(w))));
    let voice = if hidden { None } else { voice(&settings, clock.clone(), brain.clone(), link.clone(), better, alone) };
    let talk: Arc<dyn Talk> = match &voice {
        Some(v) => Arc::new(v.clone()),
        None => Arc::new(Silent),
    };
    let shared = Arc::new(RwLock::new(settings.clone()));
    let body = Body { eyes: Arc::new(eyes.clone()) as Arc<dyn Eyes>, hands, face: Arc::new(link.clone()), talk };
    let desk = glider_link::desk::Desk::default();
    desk.open(settings.engine == glider_core::Engine::ClaudeApp);
    let doors: Doors = crate::doors::open(shared.clone(), desk.clone(), inside, link.clone(), clock, free);
    let mind = Brain::start(body, settings.clone(), vec![Arc::new(switches.clone())], doors);
    let _ = brain.set(mind.clone());
    ready("brain");

    let accounts = Arc::new(Mutex::new(Vec::new()));
    rt.spawn(glider_link::pipe::host(desk.with(mind.deck())));
    if !alone {
        rt.spawn(crate::doors::watch_plan(link.clone()));
        rt.spawn(see_accounts(link.clone(), accounts.clone()));
    }
    show_tools(&link, &switches);
    if hidden && !alone {
        type_from_stdin(link.clone(), start, brain.clone());
    }
    trail::note(&format!("ready, {} ear", if voice.is_some() { "with an" } else { "without an" }));
    link.tell(News::Mic(voice.is_some() && settings.mic == Mic::Open));

    let sight = eyes.clone();
    let works = Works { eyes: sight, rt: rt.handle().clone(), link: link.clone(), brain: mind, voice, switches, accounts, desk, settings: shared };
    let commands = crate::doors::commands();
    glider_live::run(Options { eyes, commands, window, alone, now, hidden, pretend: false, watch: None }, link, news, Box::new(works))
}

/// A test has no window to type into, so it writes its words here, one line each. With "~" before them they come like
/// from a microphone: word by word at the pace of a speaker, and with the delay that was measured on the real line.
fn type_from_stdin(link: Link, start: Instant, brain: Arc<OnceLock<Brain>>) {
    std::thread::spawn(move || {
        for (take, words) in std::io::stdin().lines().map_while(Result::ok).enumerate() {
            eprintln!("{:6.2} s  typed", start.elapsed().as_secs_f32());
            match (words.strip_prefix('~'), brain.get()) {
                (Some(words), Some(b)) => pretend_to_say(words.trim(), 1 + take as u64, b, start),
                _ => link.tell(News::Typed(words)),
            }
        }
        link.tell(News::Quit);
    });
}

fn pretend_to_say(words: &str, take: u64, brain: &Brain, start: Instant) {
    const PER_WORD: f32 = 0.37;
    const LATE: f32 = 0.6;
    let now = || start.elapsed().as_secs_f64();
    let wait = |s: f32| std::thread::sleep(std::time::Duration::from_secs_f32(s));
    trail::note(&format!("SPEAKS {words}"));
    brain.hear(Heard::Began { take, at: now() });
    wait(LATE);
    let mut text = String::new();
    for word in words.split_whitespace() {
        wait(PER_WORD);
        text.push_str(if text.is_empty() { "" } else { " " });
        text.push_str(word);
        brain.hear(Heard::Words { take, text: text.clone(), calm: false, at: now() });
    }
    trail::note("(the last word was over 0.6 s ago)");
    brain.hear(Heard::Ended { take, at: now() });
    wait(0.25);
    trail::note(&format!("HEARD {text}"));
    brain.hear(Heard::Final { take, text, by: By::Call, at: now() });
}

fn voice(settings: &Settings, clock: Clock, brain: Arc<OnceLock<Brain>>, link: Link, better: Option<Better>, alone: bool) -> Option<Voice> {
    let heard = link.clone();
    let on = Arc::new(move |h: Heard| {
        match &h {
            Heard::Final { text, by, .. } => trail::note(&format!("HEARD ({by:?}) {text}")),
            Heard::Words { text, calm, .. } => trail::note(&format!("  so far{} {text}", if *calm { " (pause)" } else { "" })),
            Heard::Door(d) => trail::note(&format!("  line {d:?}")),
            Heard::Trouble(t) => trail::note(&format!("  trouble: {t}")),
            _ => {}
        }
        if let Heard::Level(l) = h {
            // Only the orb wants to know how loud it is.
            heard.tell(News::Level(l));
        } else if let Some(b) = brain.get() {
            b.hear(h);
        }
    });
    let mut how = glider_voice::real(settings.mic, clock);
    // Both understand far better than Windows. Without them Windows has to do.
    how.exact = better;
    if alone {
        // Claude's dictation has no limit, and it begins with the first word only while the line is open. So it stays
        // open until Glider goes to sleep.
        (how.hearing.linger_s, how.hearing.lively_s) = (3600.0, 3600.0);
    }
    match Voice::start(how, on) {
        Ok(v) => Some(v),
        Err(e) => {
            let text = format!("I can't use the microphone: {e:#}. You can type instead.");
            trail::note(&format!("  trouble: {text}"));
            // Without a window nobody would read a quiet line.
            link.tell(if alone { News::Saying(text) } else { News::Note(text) });
            None
        }
    }
}
