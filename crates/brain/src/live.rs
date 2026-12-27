//! One task owns everything that changes, and takes one message after the other from one queue.
//! It never waits for anything itself: steps, models and questions run beside it and send a
//! message when they are done. So a stop is always heard at once.

mod hear;
mod steps;
mod turns;
mod marks;
mod watch;

use std::collections::VecDeque;
use std::sync::Arc;

use glider_core::{
    Blocked, CallResult, ChatError, Clock, Command, Deck, Decision, Decks, Heard, How, Mood, Picture, Reply, Risk, Scene, Settings, Spend, Status, Stop, Take, Usage,
};
use tokio::sync::mpsc::{self, UnboundedSender, WeakUnboundedSender};
use tokio::sync::{broadcast, oneshot};
use tokio::task::JoinHandle;

use crate::cards::Cards;
use crate::consent::Consent;
use crate::diary::{Diary, Past};
use crate::meant::Meant;
use crate::lines::{Cond, Line, Reach, Reader};
use crate::look::{Found, View, blocking, read};
use crate::mind::{Advice, After, Claim, Lane, Over, Seen, Tried};
use crate::back::Much;
use crate::run::{Ready, Report, Runner, Undo};
use crate::senses::Senses;
use crate::signs::Signs;
use crate::talk::{Convo, Letter};
use crate::words::{cut, inner};
use crate::{Body, Doors, OpenChat};

/// An older chat may bring so many letters, about 1,000 tokens.
const BACKGROUND: usize = 4000;

pub enum Msg {
    Command(Command),
    Heard(Heard),
    GetReady,
    Note(String),
    /// The screen was read because somebody began to speak or to type.
    Glance(Scene),
    /// The screen as the free look that never ends has just seen it. `by_hand` = the user touched mouse or keyboard.
    Watched { scene: Scene, by_hand: bool },
    /// The screen as the next message will show it.
    Screen { turn: u64, scene: Scene, picture: Option<Picture> },
    Piece { turn: u64, text: String },
    Answered { turn: u64, lane: Lane, result: Result<Reply, ChatError> },
    /// The model has said nothing for a while.
    Slow { turn: u64 },
    Prepared { step: u64, result: Result<Ready, Report> },
    Carried { step: u64, report: Report },
    /// The mind has looked whether the task is really done.
    Claimed { step: u64, text: String, claim: Claim },
    /// Earlier steps were taken back, or could not be.
    TakenBack(Vec<String>),
    /// The direct way back is gone: the page is another one now, or the control is not there any more.
    NotPutBack(String),
    /// One look before `until ... do` goes round once more. `print` is of a small picture.
    Checked { step: u64, holds: bool, scene: Scene, print: Option<u64> },
    Hit { rule: u64, found: Option<Found> },
    /// Nobody has needed Glider since then.
    Quiet(f64),
    /// This rule cannot fire any more.
    RuleOver(u64),
    /// A stronger model has thought about the task.
    Plan { goal: u64, lane: Lane, reply: Reply },
    /// The user pressed a button on the card, or it went away.
    Decided { step: u64, decision: Decision },
    Replied { step: u64, answer: Option<String> },
    /// Who these words were said to. None = nobody could tell.
    Whom { words: Words, for_us: Option<bool> },
    /// The screen is slow to read, and the words have waited long enough for it.
    ReadsSlowly,
    /// Nobody understood what was said during a step. Counts only if nothing came since.
    Unheard { take: Take, beat: u64 },
    /// The user stopped in the middle of a sentence a while ago.
    GoesOn { id: u64 },
    NoAnswer { step: u64 },
    Retry { goal: u64 },
    Outside(Request),
    /// What the other program was shown.
    OutsideSaw(Scene),
    /// The program does not want the answer to this request any more.
    OutsideStop(u64),
    /// The user said "undo" a while ago, and this step still runs.
    Enough { step: u64 },
}

/// Another program wants something done on the screen.
pub struct Request {
    pub id: u64,
    pub lines: String,
    pub picture: bool,
    pub reply: oneshot::Sender<CallResult>,
}

/// How far the words may be trusted. Later ones allow more.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Sure {
    /// Guessed on this PC while the user still speaks.
    Draft,
    /// Exact words, but the sentence may go on.
    Loose,
    /// A whole phrase, or quiet after exact words.
    Calm,
    /// The whole sentence, but only this PC heard it.
    Local,
    /// The whole sentence in exact words, or typed.
    Exact,
}

impl Sure {
    const fn allows(self) -> Reach {
        match self {
            Sure::Draft | Sure::Loose => Reach::Harmless,
            Sure::Calm => Reach::Undoable,
            Sure::Local | Sure::Exact => Reach::Lasting,
        }
    }
}

/// Who wants a step.
#[derive(Clone, Debug, PartialEq)]
enum From {
    Model,
    /// A known command or a recipe. If it fails, a model takes over.
    Known,
    /// The step of `until ... do`, over and over.
    Loop,
    /// A rule. Inside are the words of its task, those of them that are surely the user's own, what
    /// set it off, and whether it fires every time.
    Rule { id: u64, goal: u64, said: String, own: String, cond: Cond, always: bool },
    Outside,
}

struct Job {
    line: Line,
    from: From,
    it: Option<Found>,
}

/// What the step is waiting for.
enum Phase {
    /// The control is being looked for.
    Preparing,
    /// The user still speaks, or the words are not sure enough yet.
    Held,
    /// The user was asked for a yes. `card` closes when it is dropped.
    /// `kind` is what "yes, and don't ask again" would allow, if it may.
    Asking { _card: Card, since: f64, risk: Risk, kind: Option<Risk> },
    /// A question of the model.
    Question { _card: Card, since: f64 },
    /// The model says that the task is done, and the mind looks at it.
    Proving,
    /// Something is being done. If it is stopped now, it may have happened.
    Doing { name: String, reach: Reach, app: String },
}

struct Step {
    id: u64,
    job: Job,
    /// The model put a ! before it.
    careful: bool,
    /// It sends, pays, deletes or the like: something that needs the user's word.
    is_grave: bool,
    /// The mind's number for it.
    ticket: u64,
    phase: Phase,
    stop: Stop,
}

/// A step that the mind has not heard about yet: an `expect` right behind it belongs to it.
struct Untold {
    ticket: u64,
    tried: Tried,
    before: Arc<Scene>,
    after: Arc<Scene>,
    how: How,
    blocked: Option<Blocked>,
    wanted: Option<(Cond, bool, bool)>,
    pixels: Option<bool>,
    ms: u32,
    /// All that was said about a failure. The model only gets the short note.
    error: String,
}

/// A question on the screen. It goes away when nobody waits for its answer any more.
struct Card(JoinHandle<()>);

impl Drop for Card {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// `until`, `expect`: the lines behind it wait, but rules may go on meanwhile.
struct Waiting {
    step: Step,
    /// `do LINE`, and how often it changed nothing in a row.
    again: Option<Line>,
    useless: u32,
    /// When it began, and how often it went round.
    since: f64,
    rounds: u32,
    /// How the screen looked before the last round.
    looked: Option<(Arc<Scene>, Option<u64>)>,
}

struct Turn {
    id: u64,
    stop: Stop,
    reader: Reader,
    /// Later lines do not count: the answer ended, a step failed, or the user said something else.
    closed: bool,
    /// The message is on its way, and something of the answer has come back.
    sent: bool,
    heard: bool,
    lines: u32,
    /// It set a rule, and did nothing but that and talking. Then there is nothing to do until it fires.
    rules: u32,
    others: u32,
    /// How many of the others were drawings or signs: with a word behind them they can be a whole answer.
    drawn: u32,
    /// It said something that is no promise of more: "One moment" is one.
    has_told: bool,
    has_asked: bool,
    /// The letter that was sent, in case it has to be sent again.
    letter: Letter,
}

struct Rule {
    id: u64,
    goal: u64,
    cond: Cond,
    line: Line,
    always: bool,
    said: String,
    own: String,
    stop: Stop,
}

/// What the user wants right now.
struct Task {
    goal: u64,
    said: Vec<String>,
    /// The last of them without what was misheard. For looking back only: it agrees to nothing.
    meant: Option<String>,
    /// When the last of them came. "In ten minutes" counts from there.
    said_at: f64,
    /// Those of them that were typed by hand or heard exactly. Only these can agree to something.
    own: Vec<String>,
    /// Questions of the model that the user said yes to.
    agreed: Vec<String>,
    /// Words came in between that were perhaps for somebody else.
    overheard: bool,
    /// The message that the model answers now had words in it, and not only what became of the steps.
    asked_words: bool,
    sure: Sure,
    /// It was started by this stretch of speech.
    take: Option<Take>,
    began: f64,
    tried: Vec<Tried>,
    letter: Letter,
    signs: Signs,
    turns: u32,
    usage: Usage,
    /// Runs from known lines. No model was needed so far.
    known: bool,
    /// The steps that code alone made of the user's words, those that ran already as well.
    code: Vec<Line>,
    refused_done: bool,
    last: Option<(String, Seen)>,
    /// How the screen looked when a step last failed. None = something is different since.
    failed_on: Option<Arc<Scene>>,
    /// What the last step should have brought and had not yet, when the model was told. With the name of that step.
    awaited: Option<(String, Cond)>,
    /// Glider changed nothing since the user last spoke.
    untouched: bool,
    /// It began with the first part of a sentence. No model is asked before there is more of it.
    waits: bool,
    /// What the user was told last.
    told: String,
    /// It has shown something, so what earlier tasks left on the screen is gone.
    answered: bool,
    /// Nothing happened since it was told. What is said now belongs to the same answer.
    goes_on: bool,
    /// The last answer of the model was nothing but words for the user.
    was_told: bool,
    typed: String,
    /// Kinds the user allowed for the whole task.
    free: Vec<Risk>,
    retries: u32,
    /// Something ran since the model last saw the screen.
    stirred: bool,
    /// Waits a moment, because the model is busy or cannot be reached.
    resting: bool,
    /// Remembered steps were tried already.
    recipe: bool,
    /// It puts back what was done before.
    undoes: bool,
    /// What the mind said just before earlier steps had to be taken back.
    advice: Option<Advice>,
    /// The stronger model that thinks beside the quick one. It ends together with the task.
    helper: Option<Card>,
}

struct Speech {
    take: Take,
    /// When the user began to speak.
    at: f64,
    /// It was quiet at least once. The user may still go on in the same take.
    ended: bool,
    /// Grows with every report about this take.
    beat: u64,
    /// This PC heard a clear "yes" as a whole phrase.
    clear_yes: bool,
    /// It has been over for a while, and nobody has understood it yet.
    lost: bool,
}

/// A stretch of speech that did its work before its last report came.
struct Handled {
    take: Take,
    /// The words that did it. None = they were a stop.
    words: Option<String>,
}

/// One thing that Glider can take back.
enum Back {
    Step(Undo),
    /// Where it is. None = in the middle.
    Drawing(Option<crate::lines::Part>),
    Files,
    /// These steps put it back.
    Lines(Vec<Line>),
    /// It cannot be put back by a rule. `before` is how the screen looked.
    Unsure { before: Arc<Scene> },
}

/// One entry of the way back: for which wish, when, and how.
struct Trace {
    goal: u64,
    at: f64,
    back: Back,
}

/// What became of "undo".
enum Undone {
    /// It is being put back.
    Yes,
    /// These steps do it. The note is for the model, in case they fail.
    By(Vec<Line>, String),
    /// Only the model can find a way.
    Ask(String),
    /// There is nothing of Glider's own.
    Nothing,
}

struct Entry {
    goal: u64,
    line: String,
    app: String,
    /// "" or what was wrong.
    but: &'static str,
}

struct Outside {
    id: u64,
    reply: oneshot::Sender<CallResult>,
    letter: Letter,
    picture: Option<Picture>,
}

pub struct Words {
    text: String,
    sure: Sure,
    take: Option<Take>,
    /// Perhaps they were said to somebody else. The model finds out.
    unsure: bool,
}

impl Words {
    fn no() -> Words {
        Words { text: "no".into(), sure: Sure::Exact, take: None, unsure: false }
    }
}

struct Live {
    me: WeakUnboundedSender<Msg>,
    clock: Clock,
    open_chat: OpenChat,
    runner: Arc<Runner>,
    settings: Settings,
    cards: Cards,
    system: String,

    scene: Arc<Scene>,
    scene_at: f64,
    /// Glider has changed something since then.
    scene_stale: bool,
    /// How the window looked just before the list was read, if somebody looked.
    scene_looked: Option<u64>,
    glancing: bool,
    /// Words that wait for the screen to be read.
    pending: Vec<Words>,

    convo: Option<Convo>,
    /// The quick conversation, while a stronger model works.
    resting: Option<Convo>,
    task: Option<Task>,
    /// Told at the beginning of the next message, whatever it is about.
    carry: Vec<String>,

    jobs: VecDeque<Job>,
    untold: Option<Untold>,
    /// Earlier steps are being taken back. Nothing else may happen meanwhile.
    taking_back: bool,
    /// Steps to take back as soon as the running one has ended.
    late_undos: Vec<Undo>,
    /// "Undo", said while a step was running.
    undo_waits: VecDeque<Words>,
    /// Ends whatever is being taken back or put back.
    mending: Stop,
    step: Option<Step>,
    waiting: Option<Waiting>,
    /// `use agent`: another agent works for the task. The lines behind it wait, but its own calls to
    /// the screen are served.
    helping: Option<Step>,
    turn: Option<Turn>,
    rules: Vec<Rule>,
    outside: Option<Outside>,
    /// An agent may ask for several things at once. They wait in line.
    outside_next: VecDeque<Request>,
    /// The task whose model was asked what is at a bare place. Once is enough. 0 = another program.
    asked_name: Option<u64>,
    /// What another program was last shown.
    outside_shown: Option<Scene>,
    outside_picture: Option<Arc<Picture>>,

    consent: Consent,
    /// What a timed wish has sent already: its task, the receiver, and when.
    sent_on_time: Vec<(u64, String, f64)>,
    speech: Option<Speech>,
    handled: Option<Handled>,
    /// Half a sentence that waits for its end: its number, the words, and when they came.
    half: Option<(u64, String, f64)>,
    /// What was said last and was not clearly meant for Glider, and when.
    talk_nearby: Vec<(String, Meant, f64)>,
    /// Tells talk in the room from words to Glider. Opened when there is some.
    judge: Option<crate::whom::Judge>,
    /// When words turned out not to be meant for Glider.
    not_for_us: Vec<f64>,
    /// See `Doors::free`.
    free: Arc<std::sync::atomic::AtomicBool>,
    /// The model has passed over the beginning of this sentence.
    passed: Option<Take>,
    /// He was told that the stronger model takes more of his plan.
    told_of_cost: bool,
    /// When words last went on to the work.
    ours_at: f64,
    /// When the user last wanted something, and whether Glider sleeps.
    used: f64,
    dozing: bool,
    /// The screen is only watched while this is true.
    awake: tokio::sync::watch::Sender<bool>,
    /// What the user did by hand lately, and when.
    lately: Vec<(f64, String)>,
    /// Something that Glider drew is on the screen.
    drawn: bool,
    /// What circles, arrows and notes on the screen point at.
    marks: Vec<marks::Mark>,
    diary: Diary,
    notice: crate::notice::Notice,
    learned: crate::misheard::Learned,
    /// Words that stand in the chat only if they were meant for Glider.
    unshown: Option<String>,
    /// When Glider last ended a task.
    ended_at: f64,
    /// This PC alone heard the sentence that is being looked at, but its yes was clear.
    clear_yes: bool,
    /// When the user began to say the sentence that is being looked at. None = it was typed.
    spoken_at: Option<f64>,
    paused: bool,
    /// The last step belonged to a rule, so now it is the turn of somebody else.
    rule_ran: bool,
    by_voice: bool,
    mood: Mood,

    back: Vec<Trace>,
    /// The next task takes something back, so it leaves no way back of its own.
    undoing: bool,
    /// The words that asked for it, in case the direct way fails.
    undo_words: String,
    record: Vec<Entry>,
    last_known: Vec<Line>,
    spent: Usage,
    /// Goals, steps, turns and rules all get their numbers here.
    count: u64,
}

pub fn start(body: Body, settings: Settings, more: Vec<Arc<dyn Deck>>, doors: Doors, senses: Senses) -> UnboundedSender<Msg> {
    let (queue, mut inbox) = mpsc::unbounded_channel();
    let more = Decks(more);
    let cards = Cards::new(&more);
    let system = crate::talk::prompt(&cards, &settings);
    let (sounds, _) = broadcast::channel(16);
    let runner = Runner { body: Arc::new(body), more, mind: doors.mind, senses, sounds, agent: doors.agent, chat: doors.chat.clone(), library: doors.library, imagine: doors.imagine, made: Default::default(), settings: settings.clone(), tab: Default::default(), late: Default::default(), titles: Default::default() };
    {
        let body = runner.body.clone();
        tokio::task::spawn_blocking(move || crate::places::set_programs(body.hands.programs()));
    }
    let mut live = Live {
        me: queue.downgrade(),
        clock: doors.clock,
        open_chat: doors.chat,
        runner: Arc::new(runner),
        settings,
        cards,
        system,
        scene: Arc::default(),
        scene_at: f64::NEG_INFINITY,
        scene_stale: false,
        scene_looked: None,
        glancing: false,
        pending: Vec::new(),
        convo: None,
        resting: None,
        task: None,
        carry: Vec::new(),
        jobs: VecDeque::new(),
        untold: None,
        taking_back: false,
        late_undos: Vec::new(),
        undo_waits: VecDeque::new(),
        mending: Stop::new(),
        step: None,
        waiting: None,
        helping: None,
        turn: None,
        rules: Vec::new(),
        outside: None,
        outside_next: VecDeque::new(),
        asked_name: None,
        outside_shown: None,
        outside_picture: None,
        consent: Consent::default(),
        sent_on_time: Vec::new(),
        speech: None,
        handled: None,
        half: None,
        talk_nearby: Vec::new(),
        judge: None,
        not_for_us: Vec::new(),
        free: doors.free,
        passed: None,
        told_of_cost: false,
        ours_at: f64::MIN,
        used: f64::MIN,
        dozing: false,
        awake: tokio::sync::watch::Sender::new(false),
        lately: Vec::new(),
        drawn: false,
        marks: Vec::new(),
        diary: Diary::default(),
        notice: crate::notice::Notice::default(),
        learned: crate::misheard::Learned::load(),
        unshown: None,
        ended_at: f64::NEG_INFINITY,
        clear_yes: false,
        spoken_at: None,
        paused: false,
        rule_ran: false,
        by_voice: false,
        mood: Mood::default(),
        back: Vec::new(),
        undoing: false,
        undo_words: String::new(),
        record: Vec::new(),
        last_known: Vec::new(),
        spent: Usage::default(),
        count: 0,
    };
    tokio::spawn(watch::watch(live.runner.clone(), live.awake.subscribe(), live.me.clone()));
    tokio::spawn(async move {
        // Ends when the last handle is gone: everything inside only holds a weak one.
        while let Some(msg) = inbox.recv().await {
            live.take(msg);
            live.tell_mood();
        }
        live.halt();
    });
    queue
}

impl Past {
    fn of(task: &Task, how: Over, at: f64) -> Past {
        let did: Vec<String> = task.tried.iter().filter(|t| matches!(t.seen, Seen::Confirmed | Seen::CannotTell)).map(|t| cut(&t.line, 80)).collect();
        let how = match how {
            Over::Done => "",
            Over::Stopped => " (the user stopped it)",
            Over::Failed => " (it did not work)",
            Over::Replaced => " (then the user wanted something else)",
        };
        let said = match (&task.meant, task.said.split_last()) {
            (Some(meant), Some((_, first))) => first.iter().chain([meant]).cloned().collect::<Vec<_>>().join(" / "),
            _ => task.said.join(" / "),
        };
        Past { at, said, did: did[did.len().saturating_sub(6)..].to_vec(), told: task.told.clone(), how }
    }
}

impl Live {
    fn take(&mut self, msg: Msg) {
        match msg {
            Msg::Command(c) => self.command(c),
            Msg::Heard(h) => self.heard(h),
            Msg::GetReady => self.get_ready(),
            Msg::Note(text) => {
                // Every line is moved in, so that none can look like the user's own.
                let text = cut(text.trim(), BACKGROUND).replace('\n', "\n  ");
                self.tell_later(format!("NOTE, only for background: {text}"));
            }
            Msg::Glance(scene) => self.glanced(scene),
            Msg::Watched { scene, by_hand } => self.watched(scene, by_hand),
            Msg::Screen { turn, scene, picture } => self.send_turn(turn, scene, picture),
            Msg::Piece { turn, text } => self.piece(turn, &text),
            Msg::Answered { turn, lane, result } => self.answered(turn, &lane, result),
            Msg::Prepared { step, result } => self.prepared(step, result),
            Msg::Carried { step, report } => {
                self.carried(step, report);
                self.undo_late();
            }
            Msg::Claimed { step, text, claim } => self.claimed(step, &text, claim),
            Msg::TakenBack(notes) => {
                self.taking_back = false;
                match &mut self.task {
                    Some(task) => task.letter.facts.extend(notes),
                    None => notes.into_iter().for_each(|n| _ = self.tell_later(n)),
                }
                self.undo_late();
                self.pump();
            }
            Msg::NotPutBack(note) => {
                self.taking_back = false;
                match &mut self.task {
                    Some(task) => task.letter.facts.push(note),
                    None => {
                        _ = self.tell_later(note);
                        let text = std::mem::take(&mut self.undo_words);
                        self.undoing = true;
                        self.new_task(Words { text, sure: Sure::Exact, take: None, unsure: false }, None, true);
                    }
                }
                self.undo_late();
                self.pump();
            }
            Msg::Checked { step, holds, scene, print } => self.checked(step, holds, scene, print),
            Msg::Hit { rule, found } => self.hit(rule, found),
            Msg::Quiet(since) => self.rest_if_unused(since),
            Msg::RuleOver(id) => self.rules.retain(|r| r.id != id),
            Msg::Plan { goal, lane, reply } => {
                // It costs like any other answer, also when nobody needs it any more.
                self.runner.mind.spent(&lane, &reply.usage);
                self.spent += reply.usage;
                if let Some(task) = self.task.as_mut().filter(|t| t.goal == goal) {
                    task.usage += reply.usage;
                    task.letter.plan = inner(&cut(reply.text.trim(), 1500));
                }
                self.show_spend();
            }
            Msg::Decided { step, decision } => self.decided(step, decision),
            Msg::Replied { step, answer } => self.replied(step, answer, Sure::Exact, true),
            Msg::Slow { turn } => {
                if self.turn.as_ref().is_some_and(|t| t.id == turn) {
                    self.body().face.saying("The model is still thinking. Say stop if it takes too long.");
                }
            }
            Msg::GoesOn { id } => self.goes_on(id),
            Msg::Whom { words, for_us } => self.whom(words, for_us),
            Msg::ReadsSlowly => self.go_without_reading(),
            Msg::Unheard { take, beat } => self.unheard(take, beat),
            Msg::NoAnswer { step } => self.no_answer(step),
            Msg::Retry { goal } => {
                if let Some(task) = self.task.as_mut().filter(|t| t.goal == goal) {
                    task.resting = false;
                    self.pump();
                }
            }
            Msg::Outside(request) => self.serve_outside(request),
            Msg::OutsideSaw(scene) => {
                self.outside_shown = Some(scene.clone());
                self.see(scene);
            }
            Msg::OutsideStop(id) => self.outside_stopped(id),
            Msg::Enough { step } => self.enough(step),
        }
    }

    fn command(&mut self, c: Command) {
        match c {
            Command::Say(text) => {
                self.by_voice = false;
                self.words(Words { text, sure: Sure::Exact, take: None, unsure: false });
            }
            Command::Stop => self.stop_all(),
            Command::Resume => self.resume(),
            Command::Fresh => self.forget_all(),
            Command::Reload => self.reload(Settings::load()),
        }
    }

    fn now(&self) -> f64 {
        (self.clock)()
    }

    fn next(&mut self) -> u64 {
        self.count += 1;
        self.count
    }

    /// The number of the running task, or 0.
    fn goal(&self) -> u64 {
        self.task.as_ref().map_or(0, |t| t.goal)
    }

    /// Tells the mind about the last step, once nothing more can belong to it.
    fn tell_mind(&mut self) {
        let Some(u) = self.untold.take() else { return };
        self.runner.mind.saw(&After {
            step: u.ticket,
            tried: &u.tried,
            scene: &u.after,
            how: u.how,
            blocked: u.blocked,
            error: if u.tried.seen == Seen::Failed { &u.error } else { "" },
            wanted: u.wanted.as_ref().map(|(cond, before, now)| (cond, *before, *now)),
            pixels: u.pixels,
            user: u.blocked == Some(Blocked::UserTookOver),
            ms: u.ms,
        });
    }

    /// Takes back steps that Glider did itself, the newest first, unless somebody changed the same
    /// thing since.
    fn take_back(&mut self, undos: Vec<Undo>) {
        if undos.is_empty() {
            return;
        }
        if self.is_doing() {
            // Two hands on one screen would only get in each other's way.
            self.late_undos.extend(undos);
            return;
        }
        self.taking_back = true;
        let (runner, stop) = (self.runner.clone(), self.mending.clone());
        self.beside(async move {
            let mut notes = Vec::new();
            for undo in undos {
                if stop.is_cancelled() {
                    break;
                }
                let what = undo.what.clone();
                let outcome = runner.put_back_own(undo, &stop).await;
                notes.push(if outcome.ok { format!("NOTE: taken back: {what}") } else { format!("NOTE: not taken back: {what}, {}", outcome.note) });
            }
            Msg::TakenBack(notes)
        });
    }

    /// Something is being done on the PC right now.
    fn is_doing(&self) -> bool {
        self.step.as_ref().is_some_and(|s| matches!(s.phase, Phase::Doing { .. }))
    }

    /// Nothing new may begin: the user is at work, or something is still to be taken back.
    fn is_blocked(&self) -> bool {
        self.paused || self.taking_back || !self.late_undos.is_empty() || !self.undo_waits.is_empty()
    }

    /// "Undo" while a step runs means that step, so its end is waited for.
    fn undo_after_step(&mut self, words: Words) {
        const LONG: std::time::Duration = std::time::Duration::from_millis(1500);
        self.undo_waits.push_back(Words { take: None, ..words });
        // Hands are quick. A tool may take minutes, and nobody wants to wait for what he does not want.
        if let Some(step) = self.step.as_ref().map(|s| s.id) {
            self.beside(async move {
                tokio::time::sleep(LONG).await;
                Msg::Enough { step }
            });
        }
    }

    fn enough(&mut self, id: u64) {
        if self.undo_waits.is_empty() || !self.is_doing() {
            return;
        }
        let Some(step) = self.step.take_if(|s| s.id == id && matches!(s.job.line, Line::Use { .. })) else { return };
        self.break_off(&step);
        let what = if let Phase::Doing { name, .. } = &step.phase { name.clone() } else { String::new() };
        // To stop it is what "undo" could mean here. The step before it stays, unless he asks again.
        self.undo_waits.pop_front();
        self.speak(&format!("I stopped \"{what}\". Say undo again for the step before it."));
        self.fail(&step.job.from, format!("FAILED: {what} -> the user said undo, so it was stopped in the middle"));
        self.undo_late();
        self.pump();
    }

    /// Whatever had to wait for the end of a step is taken back now, one after the other.
    fn undo_late(&mut self) {
        let mut any = false;
        while !self.is_doing() && !self.taking_back {
            if !self.late_undos.is_empty() {
                let undos = std::mem::take(&mut self.late_undos);
                self.take_back(undos);
            } else if let Some(words) = self.undo_waits.pop_front() {
                self.understand(words);
            } else {
                break;
            }
            any = true;
        }
        if any {
            self.pump();
        }
    }

    /// The newest steps that can be taken back, at most so many.
    fn newest_undos(&mut self, most: usize) -> Vec<Undo> {
        let (mut undos, goal) = (Vec::new(), self.goal());
        for _ in 0..most {
            match self.back.pop_if(|t| t.goal == goal && !matches!(t.back, Back::Drawing(_) | Back::Files)) {
                Some(Trace { back: Back::Step(undo), .. }) => undos.push(undo),
                Some(_) => {}
                None => break,
            }
        }
        undos
    }

    fn body(&self) -> &Body {
        &self.runner.body
    }

    /// Runs something beside the loop. Its message is lost if the brain ended meanwhile.
    fn beside(&self, work: impl Future<Output = Msg> + Send + 'static) -> JoinHandle<()> {
        let me = self.me.clone();
        tokio::spawn(async move {
            let msg = work.await;
            if let Some(queue) = me.upgrade() {
                let _ = queue.send(msg);
            }
        })
    }

    fn status(&self, s: Status) {
        self.body().face.status(s);
    }

    /// Shows words, and says them if the user speaks or wants to be spoken to.
    fn speak(&self, text: &str) {
        self.body().face.saying(text);
        if self.by_voice {
            self.body().talk.say(text);
        }
    }

    /// The microphone side must know when words are likely.
    fn tell_mood(&mut self) {
        let asking = self.step.as_ref().is_some_and(|s| matches!(s.phase, Phase::Asking { .. } | Phase::Question { .. }));
        let lesson = self.waiting.as_ref().is_some_and(|w| matches!(w.step.job.line, Line::Until { cond: Cond::User(_), .. }));
        // Also while a rule or another program acts: then a lone "stop" must get through.
        let working = self.is_busy();
        let mood = Mood { working, asking: asking || self.paused, live: lesson };
        if mood != self.mood {
            self.mood = mood;
            self.body().talk.mood(mood);
        }
    }

    // ---------------------------------------------------------------- getting ready

    /// Reads the screen and opens the conversation. All of it is free.
    fn get_ready(&mut self) {
        if let Some(maker) = &self.runner.imagine {
            maker.get_ready();
        }
        self.glance();
        if self.convo.is_none() {
            let lane = self.quick_lane();
            // If it cannot be opened, the first task says why.
            let _ = self.open(&lane);
        }
    }

    fn glance(&mut self) {
        if !std::mem::replace(&mut self.glancing, true) {
            let body = self.runner.body.clone();
            self.beside(async move { Msg::Glance(blocking(move || read(&body)).await.unwrap_or_default()) });
        }
    }

    fn glanced(&mut self, scene: Scene) {
        self.glancing = false;
        self.see(scene);
        self.runner.mind.noticed(self.goal(), &self.scene);
        // Open pages first: they are what people speak of.
        let mut names = crate::misheard::open_names(&self.scene);
        names.truncate(40);
        names.extend(self.learned.names().chain(self.diary.names()));
        self.body().talk.hint(crate::instant::hint(&self.scene, names));
        for words in std::mem::take(&mut self.pending) {
            self.understand(words);
        }
    }

    fn see(&mut self, scene: Scene) {
        self.see_shared(Arc::new(scene));
    }

    fn see_shared(&mut self, scene: Arc<Scene>) {
        self.scene = scene;
        self.scene_at = self.now();
        (self.scene_stale, self.scene_looked) = (false, None);
        self.tidy_marks();
    }

    /// The user still has the same window in front. That is asked in a moment, while a full list may take seconds.
    fn is_same_window(&self) -> bool {
        let Some(was) = &self.scene.window else { return false };
        !self.scene_stale && self.body().hands.windows().iter().find(|w| w.front).is_some_and(|w| w.hwnd == was.hwnd)
    }

    fn view(&self, from: &From, it: Option<Found>) -> View {
        let picture = if *from == From::Outside { self.outside_picture.clone() } else { self.convo.as_ref().and_then(|c| c.picture.clone()) };
        /// So long, in seconds, nobody has to look twice.
        const FRESH: f64 = 0.8;
        View { scene: self.scene.clone(), picture, it, stale: self.scene_stale, fresh: !self.scene_stale && self.now() - self.scene_at < FRESH }
    }

    /// For the beginning of the next message, whenever that is. A rule that fails all night must not
    /// fill it: the same thing is told once, and of many different ones the newest.
    /// True if it was not on the list yet.
    fn tell_later(&mut self, what: String) -> bool {
        const MOST: usize = 20;
        let before = self.carry.len();
        self.carry.retain(|old| *old != what);
        let is_new = self.carry.len() == before;
        self.carry.push(what);
        let is_note = |t: &String| t.starts_with("NOTE, only for background");
        if self.carry.iter().filter(|t| !is_note(t)).count() > MOST
            && let Some(oldest) = self.carry.iter().position(|t| !is_note(t))
        {
            self.carry.remove(oldest);
        }
        is_new
    }

    /// Something that can be taken back later. So many steps back are enough for anybody.
    fn keep_back(&mut self, back: Back) {
        if self.back.len() >= 2000 {
            self.back.remove(0);
        }
        self.back.push(Trace { goal: self.goal(), at: self.now(), back });
    }

    // ---------------------------------------------------------------- the end of things

    /// Silent and still at once. Everything that was planned is forgotten.
    fn halt(&mut self) {
        self.tell_mind();
        self.pending.clear();
        self.jobs.clear();
        if let Some(turn) = self.turn.take() {
            turn.stop.cancel();
        }
        std::mem::take(&mut self.mending).cancel();
        self.late_undos.clear();
        self.undo_waits.clear();
        if let Some(task) = &mut self.task {
            task.helper = None;
        }
        let waiting = self.waiting.take().map(|w| w.step);
        for step in self.step.take().into_iter().chain(waiting).chain(self.helping.take()) {
            self.break_off(&step);
        }
        let running = self.outside.take().map(|o| o.reply);
        for reply in running.into_iter().chain(self.outside_next.drain(..).map(|r| r.reply)) {
            let _ = reply.send(CallResult { text: "The user stopped it.".into(), failed: true, ..CallResult::default() });
        }
        self.paused = false;
        self.consent.forget();
    }

    fn break_off(&mut self, step: &Step) {
        step.stop.cancel();
        if let Phase::Doing { name, reach, app } = &step.phase
            && *reach > Reach::Harmless
        {
            let goal = self.goal();
            self.record.push(Entry { goal, line: name.clone(), app: app.clone(), but: " (stopped in the middle)" });
        }
    }

    /// Nobody waits for this answer any more. What other programs want goes on.
    fn outside_stopped(&mut self, id: u64) {
        self.outside_next.retain(|r| r.id != id);
        if self.outside.as_ref().is_some_and(|o| o.id == id) {
            self.end_outside("Stopped.");
            if !self.is_busy() {
                self.status(Status::Idle);
            }
            self.pump();
        }
    }

    /// Ends what another program is doing on the screen, and nothing else.
    fn end_outside(&mut self, why: &str) {
        let Some(outside) = self.outside.take() else { return };
        self.jobs.retain(|j| j.from != From::Outside);
        if let Some(step) = self.step.take_if(|s| s.job.from == From::Outside) {
            self.break_off(&step);
            if matches!(step.phase, Phase::Asking { .. }) {
                self.consent.close();
            }
        }
        if let Some(waiting) = self.waiting.take_if(|w| w.step.job.from == From::Outside) {
            waiting.step.stop.cancel();
            self.jobs.retain(|j| j.from != From::Loop);
        }
        let ran = if outside.letter.ran.is_empty() { String::new() } else { format!(" ran: {}", outside.letter.ran.join(" | ")) };
        let text = format!("{why}{ran}");
        let _ = outside.reply.send(CallResult { text, failed: true, ..CallResult::default() });
    }

    /// Something is going on, whoever wanted it.
    fn is_busy(&self) -> bool {
        self.task.is_some() || self.outside.is_some() || self.step.is_some() || self.helping.is_some()
    }

    /// One stop ends all that is going on. Rules that wait for something else stay, and are named, so
    /// that nobody is surprised by them later. With nothing going on, "stop" means the rules.
    fn stop_all(&mut self) {
        let was_busy = self.is_busy();
        // A rule whose step was just stopped would only begin again.
        let from = self.step.iter().chain(&self.helping).map(|s| &s.job.from).chain(self.jobs.iter().map(|j| &j.from));
        let acting: Vec<u64> = from.filter_map(|f| if let From::Rule { id, .. } = f { Some(*id) } else { None }).collect();
        self.halt();
        self.body().talk.hush();
        let goal = self.task.as_ref().map(|t| t.goal);
        self.rules.retain(|r| {
            let stays = was_busy && Some(r.goal) != goal && !acting.contains(&r.id);
            if !stays {
                r.stop.cancel();
            }
            stays
        });
        if let Some(task) = &self.task {
            let ran = task.letter.ran.join(" | ");
            self.tell_later(format!("The user stopped the last task.{}", if ran.is_empty() { String::new() } else { format!(" ran: {ran}") }));
        }
        self.end(Over::Stopped);
        self.status(Status::Idle);
        if !self.rules.is_empty() {
            let watched = crate::rules::in_words(self.rules.iter().map(|r| &r.cond));
            self.speak(&format!("I still watch for {watched}; say stop again to end that."));
        }
    }

    /// The task is over, one way or the other.
    fn end(&mut self, how: Over) {
        self.tell_mind();
        let Some(task) = self.task.take() else { return };
        self.runner.mind.over(task.goal, how);
        self.diary.add(Past::of(&task, how, self.now()));
        self.is_used();
        self.ended_at = self.now();
        self.consent.forget();
        self.jobs.retain(|j| matches!(j.from, From::Rule { .. } | From::Outside));
        self.drop_steps();
        // An answer that ended with "done" may come to its end: that is quicker than cutting it off.
        if let Some(turn) = self.turn.take().filter(|t| !t.closed) {
            turn.stop.cancel();
        }
        // The stronger model goes home, the quick one hears what came of it.
        if let Some(quick) = self.resting.take() {
            self.convo = Some(quick);
            self.tell_later(format!("A stronger model took over and ended the last task ({how:?})."));
        }
        self.renew_if_long();
    }

    /// Steps of a task that is over. A question must not wait for a yes that nobody needs any more, and
    /// a wait must not hold up the next task. What is being done right now comes to its end.
    fn drop_steps(&mut self) {
        let is_ours = |from: &From| !matches!(from, From::Rule { .. } | From::Outside);
        if let Some(waiting) = self.waiting.take_if(|w| is_ours(&w.step.job.from)) {
            waiting.step.stop.cancel();
        }
        self.step.take_if(|s| is_ours(&s.job.from) && !matches!(s.phase, Phase::Doing { .. }));
        // An agent could go on for an hour, and nobody would wait for it.
        if let Some(step) = self.helping.take_if(|s| is_ours(&s.job.from)) {
            self.break_off(&step);
            self.agent_is_gone();
        }
    }

    /// What it still wanted from the screen is not needed any more.
    fn agent_is_gone(&mut self) {
        const WHY: &str = "The work that this was for is over.";
        self.end_outside(WHY);
        for request in self.outside_next.drain(..) {
            let _ = request.reply.send(CallResult { text: WHY.into(), failed: true, ..CallResult::default() });
        }
    }

    fn finish(&mut self, text: &str) {
        if let Some(task) = self.task.as_mut().filter(|t| t.told.is_empty()) {
            text.clone_into(&mut task.told);
        }
        let Some(task) = &self.task else { return };
        let (seconds, cost) = ((self.now() - task.began) as f32, task.usage.cost);
        // The next message begins with what happened after the last one.
        let ran = task.letter.ran.join(" | ");
        if !ran.is_empty() {
            self.tell_later(format!("Before that, ran: {ran}"));
        }
        self.answers();
        self.end(Over::Done);
        self.status(Status::Done { text: text.to_string(), seconds, cost });
    }

    fn trouble(&mut self, what: &str, fix: &str) {
        self.answers();
        self.speak(what);
        self.end(Over::Failed);
        self.status(Status::Trouble { what: what.into(), fix: fix.into() });
    }

    fn pause(&mut self, why: &str) {
        self.jobs.retain(|j| matches!(j.from, From::Rule { .. } | From::Outside));
        self.drop_turn();
        if let Some(waiting) = self.waiting.take() {
            waiting.step.stop.cancel();
        }
        if let Some(task) = &mut self.task {
            task.letter.facts.push(format!("NOTE: {why}"));
            task.known = false;
        }
        self.paused = true;
        self.status(Status::YourTurn);
    }

    /// Nobody needs the rest of this answer. True if some of it was heard.
    fn drop_turn(&mut self) -> bool {
        let Some(turn) = self.turn.take() else { return false };
        turn.stop.cancel();
        if turn.sent && !turn.heard {
            self.send_again(turn.letter);
        }
        turn.sent && turn.heard
    }

    fn resume(&mut self) {
        if std::mem::take(&mut self.paused) {
            if let Some(task) = &mut self.task {
                (task.untouched, task.failed_on) = (true, None);
                task.signs.fresh_start();
            }
            self.pump();
        }
    }

    fn forget_all(&mut self) {
        self.stop_all();
        self.carry.clear();
        self.diary = Diary::default();
        (self.convo, self.resting) = (None, None);
        self.get_ready();
    }

    fn reload(&mut self, settings: Settings) {
        self.stop_all();
        self.system = crate::talk::prompt(&self.cards, &settings);
        let old = &self.runner;
        self.runner = Arc::new(Runner {
            body: old.body.clone(),
            more: old.more.clone(),
            mind: old.mind.clone(),
            senses: old.senses.clone(),
            sounds: old.sounds.clone(),
            agent: old.agent.clone(),
            chat: old.chat.clone(),
            library: old.library.clone(),
            imagine: old.imagine.clone(),
            made: old.made.clone(),
            settings: settings.clone(),
            tab: Default::default(),
            late: Default::default(),
            titles: Default::default(),
        });
        self.settings = settings;
        (self.convo, self.resting) = (None, None);
    }

    fn quick_lane(&self) -> Lane {
        Lane { model: self.settings.model.clone(), effort: self.settings.effort, fast: false }
    }

    fn show_spend(&self) {
        let task = self.task.as_ref().map_or(0.0, |t| t.usage.cost);
        let total = self.spent.cost;
        // Days and months are counted by whoever keeps them on disk.
        self.body().face.spend(Spend { task, today: total, month: total, day_cap: self.settings.day_cap });
    }

    /// "What did you change?" is answered from the record, not by a model.
    fn tell_changes(&self) {
        let Some(goal) = self.record.last().map(|e| e.goal) else {
            self.speak("Nothing so far.");
            return;
        };
        let steps: Vec<String> = self.record.iter().filter(|e| e.goal == goal).map(|e| format!("{}{}", e.line, e.but)).collect();
        let app = self.record.last().map(|e| e.app.as_str()).filter(|a| !a.is_empty()).map(|a| format!(" in {a}")).unwrap_or_default();
        let shown = steps.len().min(8);
        let more = if steps.len() > shown { format!(", and {} more", steps.len() - shown) } else { String::new() };
        self.speak(&cut(&format!("My last steps{app}: {}{more}.", steps[steps.len() - shown..].join(", ")), 600));
    }

    /// Takes back what Glider did, the newest first. The next step waits for it.
    fn undo(&mut self, much: Much, text: &str) -> Undone {
        /// After this long, "undo" more likely means what the user did himself meanwhile.
        const FRESH: f64 = 15.0 * 60.0;
        text.clone_into(&mut self.undo_words);
        let now = self.now();
        while self.back.pop_if(|t| now - t.at > FRESH && matches!(t.back, Back::Lines(_) | Back::Unsure { .. })).is_some() {}
        let Some(goal) = self.back.last().map(|t| t.goal) else { return Undone::Nothing };
        let steps: Vec<String> = self.record.iter().filter(|e| e.goal == goal).map(|e| format!("{}{}", e.line, e.but)).collect();
        let done = cut(&steps.join(" | "), 700);
        if let Some(Trace { back: Back::Unsure { before }, .. }) = self.back.last() {
            // "7 conversations moved to Trash. Undo"
            if let Some(line) = crate::back::offered(&self.scene, before) {
                self.back.retain(|t| t.goal != goal);
                return Undone::By(vec![line], format!("The user took this back: {done}"));
            }
            if much == Much::Step && crate::back::has_its_own(&self.scene) {
                self.back.pop();
                return Undone::By(vec![Line::Key { combo: "ctrl+z".into(), times: 1 }], format!("The user took this back: {done}"));
            }
            self.back.retain(|t| t.goal != goal);
            return Undone::Ask(format!("NOTE: the user wants this taken back, all of it that changed something: {done}. Find the way: an Undo button on the screen, key ctrl+z, the trash, the same switch again. Then say in a few words what is back."));
        }
        if much == Much::Wish {
            let mut lines = Vec::new();
            while let Some(trace) = self.back.pop_if(|t| t.goal == goal) {
                match trace.back {
                    Back::Drawing(_) => self.body().face.undo_drawing(),
                    Back::Files => lines.push(Line::Use { tool: "files".into(), input: serde_json::json!({"do": "undo"}) }),
                    Back::Step(undo) => lines.extend(undo.line()),
                    Back::Lines(more) => lines.extend(more),
                    Back::Unsure { .. } => {
                        self.back.retain(|t| t.goal != goal);
                        return Undone::Ask(format!("NOTE: the user wants all of this taken back: {done}. Put everything back as it was before. Then say in a few words what is back."));
                    }
                }
            }
            return if lines.is_empty() { Undone::Yes } else { Undone::By(lines, format!("The user took this back: {done}")) };
        }
        match self.back.pop().map(|t| t.back) {
            Some(Back::Drawing(_)) => self.body().face.undo_drawing(),
            Some(Back::Files) => {
                let (more, me, stop) = (self.runner.more.clone(), self.runner.body.face.clone(), self.mending.clone());
                self.taking_back = true;
                self.beside(async move {
                    let answer = more.call("files", serde_json::json!({"do": "undo"}), &stop).await;
                    me.saying(&cut(&answer.text, 200));
                    Msg::TakenBack(Vec::new())
                });
            }
            Some(Back::Step(undo)) => {
                let (runner, stop) = (self.runner.clone(), self.mending.clone());
                self.tell_later(format!("The user took this back: {}", undo.what));
                self.taking_back = true;
                self.beside(async move {
                    let (what, was) = (undo.what.clone(), undo.line().map(|l| l.to_string()).unwrap_or_default());
                    let outcome = runner.put_back(undo, &stop).await;
                    if outcome.ok || stop.is_cancelled() {
                        runner.body.face.saying(&format!("Put back: {what}"));
                        return Msg::TakenBack(Vec::new());
                    }
                    Msg::NotPutBack(format!("NOTE: this should be taken back: {what}. The way it was: {was}. It did not work directly: {}. Go to where it is and put it back.", outcome.note))
                });
            }
            Some(Back::Lines(lines)) => return Undone::By(lines, format!("The user took this back: {}", steps.last().cloned().unwrap_or_default())),
            Some(Back::Unsure { .. }) | None => return Undone::Nothing,
        }
        Undone::Yes
    }

    /// "7 conversations moved to Trash. Undo" comes up a moment after the step, so the list from then does not have it.
    fn may_be_offered(&self, text: &str) -> bool {
        matches!(self.back.last(), Some(Trace { back: Back::Unsure { .. }, .. })) && crate::back::wants_back(&crate::instant::bare(text)).is_some()
    }

    /// "Turn it back on", and it was switched off just now.
    fn was_switched(&self, back_to: bool) -> bool {
        let lines = match self.back.last().map(|t| &t.back) {
            Some(Back::Lines(lines)) => lines.clone(),
            Some(Back::Step(undo)) => undo.line().into_iter().collect(),
            _ => return false,
        };
        crate::back::switches(&lines) == Some(back_to)
    }
}
