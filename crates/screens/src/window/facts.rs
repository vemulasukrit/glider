//! What the main window shows and what can be pressed in it. Plain data only.

use glider_core::face::Status;
use glider_ui::Pic;

#[derive(Clone, Debug, PartialEq)]
pub enum Tap {
    // Left side
    Tab(Tab),
    Side,
    New,
    Go(Place),
    Chat(u64),
    PinChat(u64),
    DeleteChat(u64),
    Section(usize),
    // Window
    Minimise,
    Maximise,
    Close,
    // Conversation
    Pane(Pane),
    /// Shows the turns that were folded away.
    Earlier,
    /// Opens or folds a group of steps.
    Steps(usize),
    Step(usize, usize),
    Undo(usize),
    Copy(usize),
    CopyCode(String),
    Link(String),
    // Message box
    Typed,
    Send,
    Stop,
    Talk,
    Attach,
    DropFile(usize),
    Unqueue(usize),
    Open(Menu),
    Model(usize),
    Effort(usize),
    /// A switch in the model menu: think longer, quick answers.
    Extra(usize),
    Mode(usize),
    Command(usize),
    Folder,
    /// A row in the list of files, one folder up, and taking the open folder.
    Shelf(usize),
    ShelfUp,
    ShelfHere,
    Reply(usize),
    Idea(usize),
    // Right side
    File(usize),
    OpenJob(u64),
    StopJob(u64),
    // Browser
    WebGo,
    WebBack,
    WebForward,
    WebAgain,
    EndGoal,
    /// Lists what fills the model's view, or folds the list.
    Fill,
    // Pages
    Find,
    Project(u64),
    EditMemory(u64),
    ForgetMemory(u64),
    PauseMemory,
    ToggleTool(usize),
    RunRecipe(usize),
    DeleteRecipe(usize),
    ToggleTimer(usize),
    Setting(usize),
    Choose(usize, usize),
    SignIn(usize),
}

/// Talking and small jobs, or work inside a folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tab {
    #[default]
    Chat,
    Code,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Place {
    #[default]
    Chat,
    Search,
    Projects,
    Timers,
    Memory,
    Tools,
    Recipes,
    Settings,
}

/// What is open beside the conversation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Pane {
    #[default]
    None,
    Overview,
    Changes,
    Plan,
    Jobs,
    Terminal,
    /// Glider's own browser.
    Web,
}

/// The menu that is open at the message box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Menu {
    #[default]
    None,
    Models,
    Modes,
    /// The list after "/". It opens by typing.
    Commands,
    /// Our own list of files and folders.
    Files,
}

/// The same four states everywhere: list, orb and notifications.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Light {
    #[default]
    Quiet,
    Running,
    NeedsYou,
    Ready,
    Blocked,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChatRow {
    pub id: u64,
    pub title: String,
    /// "3h"
    pub age: String,
    /// "Pinned", "Today", or the folder in the Code tab.
    pub group: String,
    pub light: Light,
    pub pinned: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShelfRow {
    pub pic: Pic,
    pub name: String,
    pub folder: bool,
}

/// Files and folders to pick from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shelf {
    pub title: String,
    pub rows: Vec<ShelfRow>,
    /// There is a way up.
    pub inside: bool,
    /// The open folder itself can be taken.
    pub choose: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum How {
    #[default]
    Done,
    Running,
    Waiting,
    Failed,
    /// Refused, by the user or by a rule. Never shown as done.
    NotRun,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Step {
    pub pic: Option<Pic>,
    /// "Read Food costs.xlsx"
    pub text: String,
    pub how: How,
    pub seconds: f32,
    /// What came back, in full. Shown when the step is opened.
    pub more: String,
    pub open: bool,
    /// What it thinks about this step, in a sentence or two.
    pub note: String,
    /// Where its facts came from.
    pub from: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    User { text: String, files: Vec<String>, spoken: bool },
    Answer { text: String, writing: bool },
    /// `open` is the user's choice and is never changed behind their back.
    Steps { steps: Vec<Step>, seconds: f32, tokens: u32, running: bool, open: bool },
    /// Old turns of a long session, in one line: how many, and what they were about.
    Earlier { turns: u32, text: String },
    /// A quiet line: "Saved to memory", "Shortened the chat".
    Note { pic: Pic, text: String, undo: bool },
    Trouble { what: String, fix: String },
}

/// How full the model's view of this chat is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fill {
    /// Of the part that stays cheap and sharp, 0 to 1.
    pub full: f32,
    /// Instructions, tools, memory, pictures, results, chat: name and tokens.
    pub parts: Vec<(String, u32)>,
    pub most: u32,
    /// The parts are listed one by one.
    pub open: bool,
}

/// A limit of the plan, or a budget: "This week", 0.07, "resets Monday".
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Limit {
    pub name: String,
    pub used: f32,
    pub note: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Note {
    pub id: u64,
    pub text: String,
    /// "You said it on 12 December"
    pub from: String,
    pub kind: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToolRow {
    pub pic: Pic,
    pub name: String,
    pub note: String,
    pub on: bool,
    pub group: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recipe {
    pub name: String,
    pub say: String,
    pub steps: u32,
    pub seconds: f32,
}

/// A task that starts by itself: when something happens or at a time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Timer {
    pub name: String,
    pub when: String,
    pub on: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Knob {
    Switch(bool),
    Choice(Vec<String>, usize),
    /// An account: who is signed in, or none.
    Account(Option<String>),
    Fact(String),
    /// A shortcut: "Ctrl + Shift + Space".
    Keys(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Setting {
    /// The page of the settings it is on.
    pub section: String,
    pub group: String,
    pub name: String,
    pub note: String,
    pub knob: Knob,
}

/// A helper or a command that works beside the conversation.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Job {
    pub id: u64,
    pub helper: bool,
    pub name: String,
    /// What it is doing now, or what came out.
    pub note: String,
    pub how: How,
    pub seconds: f32,
    pub tokens: u32,
}

/// A goal that lasts until it is reached, however long that takes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Goal {
    pub text: String,
    /// Checks that hold, out of all that must hold.
    pub done: u32,
    pub of: u32,
    /// "2 h 14 min"
    pub since: String,
    /// Ways that were tried and cannot work, with the reason.
    pub ruled_out: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Change {
    pub file: String,
    pub plus: u32,
    pub minus: u32,
    /// Line number, sign (`+`, `-` or space) and words.
    pub lines: Vec<(u32, char, String)>,
    pub open: bool,
}

/// Something only the user can decide. The answer can always be spoken.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ask {
    pub what: String,
    /// The exact command, amount or receiver.
    pub detail: String,
    /// Name and explanation. Empty for a plain yes or no, which is spoken.
    pub options: Vec<(String, String)>,
}

/// Where the drawing left room for the page of the browser, in units of the window.
#[derive(Clone, Debug, Default)]
pub struct Hole(std::sync::Arc<std::sync::Mutex<Option<glider_ui::Rect>>>);
impl PartialEq for Hole {
    /// It is written while drawing and changes nothing that is drawn.
    fn eq(&self, _: &Hole) -> bool {
        true
    }
}
impl Hole {
    pub fn get(&self) -> Option<glider_ui::Rect> {
        *self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub(super) fn set(&self, r: glider_ui::Rect) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
    }
}

/// The browser beside the conversation.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Web {
    pub title: String,
    pub loading: bool,
    /// Why there is none.
    pub trouble: String,
    pub hole: Hole,
}

/// Everything shown in the window. The app fills it in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    pub tab: Tab,
    pub side_closed: bool,
    pub place: Place,
    pub chats: Vec<ChatRow>,
    pub now: u64,
    pub title: String,
    pub items: Vec<Item>,
    pub waiting: Vec<String>,
    pub files: Vec<String>,
    pub status: Status,
    /// The message box is empty, so there is nothing to send.
    pub empty: bool,
    pub mic: bool,
    pub menu: Menu,
    pub models: Vec<(String, String)>,
    pub model: usize,
    pub efforts: Vec<String>,
    pub effort: usize,
    /// Switches below the effort: name, explanation, on.
    pub extras: Vec<(String, String, bool)>,
    /// How much it may do by itself: name and explanation.
    pub modes: Vec<(String, String)>,
    pub mode: usize,
    /// The commands that fit what was typed after "/".
    pub commands: Vec<(String, String)>,
    pub folder: String,
    pub shelf: Shelf,
    pub branch: String,
    pub ask: Option<Ask>,
    pub pane: Pane,
    pub goal: Option<Goal>,
    pub plan: Vec<(String, How)>,
    pub jobs: Vec<Job>,
    pub changes: Vec<Change>,
    pub terminal: String,
    pub web: Web,
    pub fill: Fill,
    /// "Included in your plan" or "$0.004".
    pub spend: String,
    pub limits: Vec<Limit>,
    /// Who uses it, and which plan.
    pub who: (String, String),
    pub ideas: Vec<(Pic, String)>,
    pub projects: Vec<(u64, String, String)>,
    pub memory: Vec<Note>,
    pub memory_on: bool,
    pub tools: Vec<ToolRow>,
    pub recipes: Vec<Recipe>,
    pub timers: Vec<Timer>,
    pub settings: Vec<Setting>,
    /// The open page of the settings.
    pub section: usize,
    pub found: Vec<ChatRow>,
}

impl Facts {
    pub(super) fn busy(&self) -> bool {
        matches!(self.status, Status::Thinking | Status::Working { .. })
    }
}
