//! UI Automation: the door Windows gives screen readers to the controls of every program.
//!
//! Everything in here waits for other programs, so it must only be called on the
//! threads of `crew`, never on a thread that has windows of its own.

use std::time::{Duration, Instant};

use glider_core::{Can, Kind, Point};
use windows::Win32::Foundation::{E_NOINTERFACE, E_NOTIMPL, RPC_E_DISCONNECTED, RPC_E_SERVERFAULT, S_OK};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, SAFEARRAY};
use windows::Win32::System::Ole::{SafeArrayAccessData, SafeArrayGetLBound, SafeArrayGetUBound, SafeArrayUnaccessData};
use windows::Win32::System::Variant::{VARIANT, VT_ARRAY, VT_I4};
use windows::Win32::UI::Accessibility::*;
use windows_core::{BSTR, HRESULT, Interface};

use crate::coords::{area_of, to_win};
use crate::desktop::old_dropdown_is_open;
use crate::messages::is_plain_dropdown;
use crate::node::{Maker, Node};
use crate::win::{Handle, hwnd};
use crate::words::{tidy, without_memory_use};

/// How long a program may take to answer at all, and to finish one question.
const CONNECT_MS: u32 = 500;
const ANSWER_MS: u32 = 3000;
/// More controls than this in one window help nobody.
const MOST_NODES: usize = 12_000;
const DEEPEST: usize = 200;

/// One live control in another program.
#[derive(Clone)]
pub struct Element(pub(crate) IUIAutomationElement);

// SAFETY: UI Automation's own objects are free threaded. They are only ever used from
// threads in the multithreaded apartment, which `crew` guarantees and which is kept
// alive for as long as `DeskHands` lives.
unsafe impl Send for Element {}
unsafe impl Sync for Element {}

/// Why a control did not do what it was asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The control does not exist any more.
    Gone,
    /// It has no such ability. Another way may work.
    Unsupported,
    /// It is greyed out.
    Disabled,
    /// The program did not answer in time. It may still do what it was asked.
    Slow,
    /// The program said no.
    Refused(HRESULT),
}

impl From<windows_core::Error> for Fault {
    fn from(e: windows_core::Error) -> Fault {
        const SERVER_GONE: HRESULT = HRESULT(0x8007_06BA_u32 as i32);
        const SERVER_LEFT: HRESULT = HRESULT(0x8007_06BE_u32 as i32);
        let code = e.code();
        match code.0 as u32 {
            UIA_E_ELEMENTNOTAVAILABLE => Fault::Gone,
            UIA_E_ELEMENTNOTENABLED => Fault::Disabled,
            UIA_E_NOTSUPPORTED => Fault::Unsupported,
            UIA_E_TIMEOUT => Fault::Slow,
            _ => match code {
                // A missing pattern comes back as "fine, but here is nothing".
                S_OK | E_NOTIMPL | E_NOINTERFACE => Fault::Unsupported,
                SERVER_GONE | SERVER_LEFT | RPC_E_DISCONNECTED | RPC_E_SERVERFAULT => Fault::Gone,
                other => Fault::Refused(other),
            },
        }
    }
}

/// Everything found in a window, and the live control behind every node.
#[derive(Default)]
pub struct Snapshot {
    pub nodes: Vec<Node>,
    pub elements: Vec<Element>,
    /// Nodes before this belong to menus and lists floating above the window.
    pub popups_end: usize,
}

impl Snapshot {
    /// The top window a node is in.
    pub fn top_of(&self, node: usize) -> Handle {
        std::iter::successors(Some(node), |&n| self.nodes[n].parent).last().map_or(0, |root| self.nodes[root].hwnd)
    }
}

/// The facts fetched about every control, in one go for a whole window.
const FACTS: [UIA_PROPERTY_ID; 38] = [
    UIA_RuntimeIdPropertyId,
    UIA_ControlTypePropertyId,
    UIA_NamePropertyId,
    UIA_BoundingRectanglePropertyId,
    UIA_IsEnabledPropertyId,
    UIA_IsOffscreenPropertyId,
    UIA_HasKeyboardFocusPropertyId,
    UIA_IsKeyboardFocusablePropertyId,
    UIA_IsPasswordPropertyId,
    UIA_AutomationIdPropertyId,
    UIA_ClassNamePropertyId,
    UIA_HelpTextPropertyId,
    UIA_FullDescriptionPropertyId,
    UIA_FrameworkIdPropertyId,
    UIA_NativeWindowHandlePropertyId,
    UIA_HeadingLevelPropertyId,
    UIA_IsDialogPropertyId,
    UIA_IsInvokePatternAvailablePropertyId,
    UIA_IsTogglePatternAvailablePropertyId,
    UIA_IsExpandCollapsePatternAvailablePropertyId,
    UIA_IsSelectionItemPatternAvailablePropertyId,
    UIA_IsValuePatternAvailablePropertyId,
    UIA_IsRangeValuePatternAvailablePropertyId,
    UIA_IsScrollPatternAvailablePropertyId,
    UIA_IsTextPatternAvailablePropertyId,
    UIA_ValueValuePropertyId,
    UIA_ValueIsReadOnlyPropertyId,
    UIA_ToggleToggleStatePropertyId,
    UIA_ExpandCollapseExpandCollapseStatePropertyId,
    UIA_SelectionItemIsSelectedPropertyId,
    UIA_RangeValueValuePropertyId,
    UIA_RangeValueIsReadOnlyPropertyId,
    UIA_RangeValueMinimumPropertyId,
    UIA_RangeValueMaximumPropertyId,
    UIA_ScrollHorizontallyScrollablePropertyId,
    UIA_ScrollVerticallyScrollablePropertyId,
    UIA_ScrollHorizontalViewSizePropertyId,
    UIA_ScrollVerticalViewSizePropertyId,
];

/// Enough to know what stands where.
const WORDS: [UIA_PROPERTY_ID; 9] = [
    UIA_ControlTypePropertyId,
    UIA_NamePropertyId,
    UIA_BoundingRectanglePropertyId,
    UIA_ClassNamePropertyId,
    UIA_FrameworkIdPropertyId,
    UIA_HeadingLevelPropertyId,
    UIA_IsDialogPropertyId,
    UIA_IsPasswordPropertyId,
    UIA_IsInvokePatternAvailablePropertyId,
];

pub struct Client {
    auto: IUIAutomation,
    /// Asks for a control and everything inside it that is on screen. On a long web
    /// page that is a fifth of the work of asking for all of it.
    in_sight: IUIAutomationCacheRequest,
    /// Asks for a control and everything inside it.
    whole: IUIAutomationCacheRequest,
    /// The same without leaving out what the program marks as unimportant.
    /// A few toolkits mark everything that way.
    raw: IUIAutomationCacheRequest,
    /// Asks for the words in a control and everything inside it.
    words: IUIAutomationCacheRequest,
    words_in_sight: IUIAutomationCacheRequest,
    /// Asks for one control only.
    one: IUIAutomationCacheRequest,
    /// Goes from a control to the one around it, scrolling parts of pages included.
    outward: IUIAutomationTreeWalker,
    is_password: IUIAutomationCondition,
}

// SAFETY: as for `Element`.
unsafe impl Send for Client {}
unsafe impl Sync for Client {}

impl Client {
    pub fn start() -> windows_core::Result<Client> {
        unsafe {
            let auto: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            let patient: IUIAutomation2 = auto.cast()?;
            // Otherwise pressing a button would first pull the keyboard over to it.
            patient.SetAutoSetFocus(false)?;
            patient.SetConnectionTimeout(CONNECT_MS)?;
            patient.SetTransactionTimeout(ANSWER_MS)?;
            if let Ok(newer) = auto.cast::<IUIAutomation6>() {
                // Lets Windows give up sooner on a program it already knows to hang.
                let _ = newer.SetConnectionRecoveryBehavior(ConnectionRecoveryBehaviorOptions_Enabled);
            }
            let request = |facts: &[UIA_PROPERTY_ID], scope: TreeScope, filter: IUIAutomationCondition| -> windows_core::Result<IUIAutomationCacheRequest> {
                let ask = auto.CreateCacheRequest()?;
                for &fact in facts {
                    ask.AddProperty(fact)?;
                }
                ask.SetTreeScope(scope)?;
                ask.SetTreeFilter(&filter)?;
                Ok(ask)
            };
            let is = |fact: UIA_PROPERTY_ID, value: bool| auto.CreatePropertyCondition(fact, &VARIANT::from(value));
            // Pages leave their scrolling parts out of the usual view, but without them
            // nobody could tell how much more there is, or scroll it.
            let useful = auto.CreateOrCondition(&auto.ControlViewCondition()?, &is(UIA_IsScrollPatternAvailablePropertyId, true)?)?;
            let useful_in_sight = auto.CreateAndCondition(&is(UIA_IsOffscreenPropertyId, false)?, &useful)?;
            Ok(Client {
                outward: auto.CreateTreeWalker(&useful)?,
                in_sight: request(&FACTS, TreeScope_Subtree, useful_in_sight.clone())?,
                words_in_sight: request(&WORDS, TreeScope_Subtree, useful_in_sight)?,
                words: request(&WORDS, TreeScope_Subtree, useful.clone())?,
                whole: request(&FACTS, TreeScope_Subtree, useful)?,
                raw: request(&FACTS, TreeScope_Subtree, auto.CreateTrueCondition()?)?,
                one: request(&FACTS, TreeScope_Element, auto.ControlViewCondition()?)?,
                is_password: is(UIA_IsPasswordPropertyId, true)?,
                auto,
            })
        }
    }

    pub fn window(&self, h: Handle) -> Result<Element, Fault> {
        Ok(Element(unsafe { self.auto.ElementFromHandle(hwnd(h)) }?))
    }

    /// Adds a window and what is in it to `into`, with a single question to its program.
    /// `everything` includes what is scrolled away.
    pub fn read_window(&self, h: Handle, everything: bool, into: &mut Snapshot) -> Result<(), Fault> {
        const HARDLY_ANYTHING: usize = 8;
        let root = self.window(h)?;
        let before = into.nodes.len();
        // A few programs claim that all they have is off the screen, or leave everything
        // out of the usual view. Such windows look empty, so asking again costs little.
        let ways = [(!everything).then_some(&self.in_sight), Some(&self.whole), Some(&self.raw)];
        for ask in ways.into_iter().flatten() {
            into.nodes.truncate(before);
            into.elements.truncate(before);
            copy_tree(&self.fetch(&root.0, ask)?, into);
            if into.nodes.len() - before >= HARDLY_ANYTHING {
                break;
            }
        }
        Ok(())
    }

    /// Everything inside one control.
    pub fn read_inside(&self, e: &Element) -> Result<Snapshot, Fault> {
        self.read_part(e, &self.whole)
    }

    /// The same, but only what is there, what it says and where it is. `everything` includes
    /// what is scrolled away.
    pub fn read_words(&self, e: &Element, everything: bool) -> Result<Snapshot, Fault> {
        self.read_part(e, if everything { &self.words } else { &self.words_in_sight })
    }

    fn read_part(&self, e: &Element, ask: &IUIAutomationCacheRequest) -> Result<Snapshot, Fault> {
        const LONGEST: Duration = Duration::from_millis(1000);
        let mut found = Snapshot::default();
        if old_dropdown_is_open() {
            self.walk(&e.0, Instant::now() + LONGEST, &mut found)?;
        } else {
            copy_tree(&self.fetch(&e.0, ask)?, &mut found);
        }
        Ok(found)
    }

    /// Programs that are busy drawing now and then answer "failed" once and are fine
    /// a moment later.
    fn fetch(&self, e: &IUIAutomationElement, ask: &IUIAutomationCacheRequest) -> Result<IUIAutomationElement, Fault> {
        let mut tries = 0;
        loop {
            match unsafe { e.BuildUpdatedCache(ask) }.map_err(Fault::from) {
                Err(Fault::Refused(_)) if tries < 2 => {
                    tries += 1;
                    std::thread::sleep(Duration::from_millis(40));
                }
                answer => return answer,
            }
        }
    }

    /// The way for windows that choke on the one big question: control by control, so it
    /// can be ended at any time.
    pub fn walk_window(&self, h: Handle, until: Instant, into: &mut Snapshot) -> Result<(), Fault> {
        self.walk(&self.window(h)?.0, until, into)
    }

    fn walk(&self, root: &IUIAutomationElement, until: Instant, into: &mut Snapshot) -> Result<(), Fault> {
        let walker = unsafe { self.auto.ControlViewWalker() }?;
        let before = into.nodes.len();
        let mut waiting = vec![(self.fetch(root, &self.one)?, None, 0)];
        while let Some((e, parent, depth)) = waiting.pop() {
            let me = add_node(&e, parent, into);
            if into.nodes.len() >= MOST_NODES || Instant::now() >= until {
                break;
            }
            if depth > 0
                && let Ok(next) = unsafe { walker.GetNextSiblingElementBuildCache(&e, &self.one) }
            {
                waiting.push((next, parent, depth));
            }
            if depth < DEEPEST
                && !is_open_old_dropdown(&into.nodes[me])
                && let Ok(first) = unsafe { walker.GetFirstChildElementBuildCache(&e, &self.one) }
            {
                waiting.push((first, Some(me), depth + 1));
            }
        }
        close_ends(&mut into.nodes, before);
        Ok(())
    }

    /// The facts about one control as they are right now.
    pub fn look(&self, e: &Element) -> Result<Node, Fault> {
        Ok(node_of(&unsafe { e.0.BuildUpdatedCache(&self.one) }?))
    }

    /// A control that was found a while ago, with fresh facts. If it is a window of its own,
    /// it is looked up anew: what was found before the first click in an old program takes
    /// ten times as long to answer after that click (measured on Windows 11).
    pub fn look_anew(&self, e: &Element, its_window: Handle, runtime: &[i32]) -> Result<(Element, Node), Fault> {
        if its_window != 0
            && let Ok(found) = unsafe { self.auto.ElementFromHandleBuildCache(hwnd(its_window), &self.one) }
        {
            let node = node_of(&found);
            if node.runtime == runtime {
                return Ok((Element(found), node));
            }
        }
        Ok((e.clone(), self.look(e)?))
    }

    pub fn at(&self, p: Point) -> Result<(Element, Node), Fault> {
        self.with_facts(unsafe { self.auto.ElementFromPointBuildCache(to_win(p), &self.one) }?)
    }

    pub fn focused(&self) -> Result<(Element, Node), Fault> {
        self.with_facts(unsafe { self.auto.GetFocusedElementBuildCache(&self.one) }?)
    }

    pub fn parent(&self, e: &Element) -> Result<(Element, Node), Fault> {
        self.with_facts(unsafe { self.auto.ControlViewWalker()?.GetParentElementBuildCache(&e.0, &self.one) }?)
    }

    /// The control around this one, scrolling parts of pages included.
    pub fn around(&self, e: &Element) -> Result<(Element, Node), Fault> {
        self.with_facts(unsafe { self.outward.GetParentElementBuildCache(&e.0, &self.one) }?)
    }

    /// True if a click at this spot reaches this control: what is there is the control
    /// itself, something in it, or the box around it that takes clicks for it.
    pub fn is_at(&self, e: &Element, p: Point) -> bool {
        const MOST_STEPS: usize = 12;
        let Ok((hit, _)) = self.at(p) else { return false };
        self.is_inside(&hit, e, MOST_STEPS) || self.is_inside(e, &hit, MOST_STEPS)
    }

    /// True if `inner` is `outer` or lies in it, at most `steps` levels down.
    pub fn is_inside(&self, inner: &Element, outer: &Element, steps: usize) -> bool {
        let mut at = inner.clone();
        for _ in 0..steps {
            if unsafe { self.auto.CompareElements(&at.0, &outer.0) }.is_ok_and(|same| same.as_bool()) {
                return true;
            }
            match self.parent(&at) {
                Ok((around, _)) => at = around,
                Err(_) => return false,
            }
        }
        false
    }

    fn with_facts(&self, e: IUIAutomationElement) -> Result<(Element, Node), Fault> {
        let node = node_of(&e);
        Ok((Element(e), node))
    }

    pub fn passwords_in(&self, h: Handle) -> Result<Vec<Element>, Fault> {
        if old_dropdown_is_open() {
            return Err(Fault::Slow);
        }
        let root = self.window(h)?;
        let found = unsafe { root.0.FindAll(TreeScope_Subtree, &self.is_password) }?;
        let count = unsafe { found.Length() }?;
        Ok((0..count).filter_map(|n| unsafe { found.GetElement(n) }.ok()).map(Element).collect())
    }

    /// Chrome, Edge and everything built on them only describe their pages once
    /// somebody asks. Reading the name of the page counts as asking.
    pub fn wake_page(&self, page_window: Handle) -> Result<(), Fault> {
        let window = self.window(page_window)?;
        let walker = unsafe { self.auto.RawViewWalker() }?;
        let page = unsafe { walker.GetFirstChildElement(&window.0) }.unwrap_or(window.0);
        unsafe { page.CurrentName() }?;
        Ok(())
    }
}

/// Copies a fetched tree out of UI Automation, parents before children.
fn copy_tree(root: &IUIAutomationElement, into: &mut Snapshot) {
    let before = into.nodes.len();
    let mut waiting = vec![(root.clone(), None, 0)];
    while let Some((e, parent, depth)) = waiting.pop() {
        let me = add_node(&e, parent, into);
        if into.nodes.len() - before >= MOST_NODES {
            break;
        }
        // No children is reported as an error with a success code.
        let Ok(children) = (unsafe { e.GetCachedChildren() }) else { continue };
        let count = unsafe { children.Length() }.unwrap_or(0);
        if depth < DEEPEST {
            let children = (0..count).rev().filter_map(|n| unsafe { children.GetElement(n) }.ok());
            waiting.extend(children.map(|c| (c, Some(me), depth + 1)));
        }
    }
    close_ends(&mut into.nodes, before);
}

fn add_node(e: &IUIAutomationElement, parent: Option<usize>, into: &mut Snapshot) -> usize {
    let me = into.nodes.len();
    let mut node = Node { parent, end: me + 1, ..node_of(e) };
    if node.kind == Kind::Row && is_in_row(&into.nodes, parent) {
        // Web pages call rows and cells by the same name.
        node.kind = Kind::Cell;
    }
    into.nodes.push(node);
    into.elements.push(Element(e.clone()));
    me
}

/// While an old dropdown is open, Windows 11 says that the whole window is inside of it,
/// with the same dropdown in it again, and so on. Asked for all of that at once, it takes
/// many seconds. The options hang in a window of their own, where they are found as well.
fn is_open_old_dropdown(n: &Node) -> bool {
    n.kind == Kind::Combo && n.maker == Maker::Classic && n.open == Some(true)
}

fn is_in_row(nodes: &[Node], parent: Option<usize>) -> bool {
    std::iter::successors(parent, |&p| nodes[p].parent).take(3).any(|p| nodes[p].kind == Kind::Row)
}

/// Works out where the inside of every node ends, from the last node to the first.
fn close_ends(nodes: &mut [Node], from: usize) {
    for i in (from..nodes.len()).rev() {
        if let Some(p) = nodes[i].parent {
            nodes[p].end = nodes[p].end.max(nodes[i].end);
        }
    }
}

/// Copies the fetched facts about one control into plain data.
fn node_of(e: &IUIAutomationElement) -> Node {
    let yes = |r: windows_core::Result<windows_core::BOOL>| r.is_ok_and(|b| b.as_bool());
    let raw = |r: windows_core::Result<BSTR>| r.map(|s| start_of(&s)).unwrap_or_default();
    let what = unsafe { e.CachedControlType() }.unwrap_or_default();
    let class = raw(unsafe { e.CachedClassName() });
    let maker = maker(&raw(unsafe { e.CachedFrameworkId() }));
    let password = yes(unsafe { e.CachedIsPassword() });
    let (kind, junk) = kind_of(what);
    let mut n = Node {
        runtime: runtime_id(e),
        kind,
        junk: junk || class.ends_with("CaptionButtonContainer") || class == "Intermediate D3D Window",
        dialog: what == UIA_WindowControlTypeId || flag(e, UIA_IsDialogPropertyId),
        name: tidy(&raw(unsafe { e.CachedName() })),
        help: tidy(&raw(unsafe { e.CachedHelpText() })),
        code_name: raw(unsafe { e.CachedAutomationId() }),
        class,
        maker,
        area: unsafe { e.CachedBoundingRectangle() }.map(area_of).unwrap_or_default(),
        enabled: yes(unsafe { e.CachedIsEnabled() }),
        focused: yes(unsafe { e.CachedHasKeyboardFocus() }),
        focusable: yes(unsafe { e.CachedIsKeyboardFocusable() }),
        offscreen: yes(unsafe { e.CachedIsOffscreen() }),
        password,
        hwnd: unsafe { e.CachedNativeWindowHandle() }.map(|h| h.0 as Handle).unwrap_or_default(),
        ..Node::default()
    };
    if n.help.is_empty() {
        n.help = text(e, UIA_FullDescriptionPropertyId);
    }
    if kind == Kind::Tab {
        n.name.truncate(without_memory_use(&n.name).len());
    } else if n.name == "Chrome Legacy Window" {
        // Not a name but a leftover, the same in every program built on Chromium.
        n.name.clear();
    }
    if matches!(kind, Kind::Text | Kind::Group | Kind::Other) && number(e, UIA_HeadingLevelPropertyId).is_some_and(|l| l > HeadingLevel_None.0) {
        n.kind = Kind::Heading;
    }
    add_abilities(e, &mut n);
    n
}

/// What can be done with a control, and the state it is in.
fn add_abilities(e: &IUIAutomationElement, n: &mut Node) {
    let mut can = Can { press: flag(e, UIA_IsInvokePatternAvailablePropertyId), ..Can::default() };
    if flag(e, UIA_IsTogglePatternAvailablePropertyId) {
        let state = number(e, UIA_ToggleToggleStatePropertyId).unwrap_or(ToggleState_Off.0);
        can.toggle = true;
        n.partly = state == ToggleState_Indeterminate.0;
        n.on = Some(state == ToggleState_On.0);
    }
    if flag(e, UIA_IsSelectionItemPatternAvailablePropertyId) {
        can.select = true;
        n.on = n.on.or(Some(flag(e, UIA_SelectionItemIsSelectedPropertyId)));
    }
    if flag(e, UIA_IsExpandCollapsePatternAvailablePropertyId) {
        let state = number(e, UIA_ExpandCollapseExpandCollapseStatePropertyId).unwrap_or(ExpandCollapseState_LeafNode.0);
        can.expand = state != ExpandCollapseState_LeafNode.0;
        n.open = can.expand.then_some(state != ExpandCollapseState_Collapsed.0);
    }
    let on_page_without_caret = n.maker == Maker::Web && !flag(e, UIA_IsTextPatternAvailablePropertyId);
    if flag(e, UIA_IsValuePatternAvailablePropertyId) {
        let pressed_not_filled = matches!(n.kind, Kind::Check | Kind::Radio | Kind::Button | Kind::Link | Kind::Slider);
        let read_only = flag(e, UIA_ValueIsReadOnlyPropertyId);
        // Pages and old programs say of every dropdown that it can be filled, and then do nothing.
        let only_picked = n.kind == Kind::Combo && (on_page_without_caret || is_plain_dropdown(n.hwnd));
        can.fill = !pressed_not_filled && !read_only && !only_picked;
        n.in_parts = can.fill && on_page_without_caret && matches!(n.kind, Kind::Edit | Kind::Group | Kind::Other);
        n.read_only = read_only && matches!(n.kind, Kind::Edit | Kind::Document | Kind::Spinner);
        // The dots in a password box are nobody's business either.
        if !n.password {
            n.value = Some(text(e, UIA_ValueValuePropertyId)).filter(|v| !v.is_empty());
        }
    }
    if flag(e, UIA_IsRangeValuePatternAvailablePropertyId) {
        can.range = !flag(e, UIA_RangeValueIsReadOnlyPropertyId);
        let range = (decimal(e, UIA_RangeValueMinimumPropertyId), decimal(e, UIA_RangeValueMaximumPropertyId));
        n.most = range.1;
        n.amount = decimal(e, UIA_RangeValueValuePropertyId).filter(|now| now.is_finite());
        if on_page_without_caret && n.kind == Kind::Spinner && n.amount < range.0 {
            // An empty part of a date says that it is 0, in a range from 1 to 12.
            (n.amount, n.value) = (None, None);
        }
        // An amount with its limits says more than "3", but "March" says more than 3.
        let only_number = n.value.as_ref().is_none_or(|v| v.trim().parse::<f64>().is_ok());
        n.value = n.amount.filter(|_| only_number).map(|now| describe_amount(now, range)).or(n.value.take());
    }
    if flag(e, UIA_IsScrollPatternAvailablePropertyId) {
        let (down, right) = (flag(e, UIA_ScrollVerticallyScrollablePropertyId), flag(e, UIA_ScrollHorizontallyScrollablePropertyId));
        let share = |movable: bool, size: UIA_PROPERTY_ID| decimal(e, size).filter(|_| movable).map_or(1.0, |s| (s / 100.0).clamp(0.001, 1.0));
        can.scroll = down || right;
        n.shows = share(down, UIA_ScrollVerticalViewSizePropertyId) * share(right, UIA_ScrollHorizontalViewSizePropertyId);
    }
    n.kind = match n.kind {
        // A whole window that is one big text field, like Notepad.
        Kind::Document if can.fill => Kind::Edit,
        _ if n.in_parts => Kind::Edit,
        // Only the two little arrows of a number field.
        Kind::Spinner if !can.fill && !can.range && n.value.is_none() => Kind::Group,
        kind => kind,
    };
    n.can = can;
}

/// "30 (0 to 100)", so that a model knows what it can set.
fn describe_amount(now: f64, range: (Option<f64>, Option<f64>)) -> String {
    let short = |v: f64| if v.fract() == 0.0 { format!("{v:.0}") } else { format!("{v:.2}") };
    match range {
        (Some(low), Some(high)) if high > low && high.is_finite() && low.is_finite() => {
            format!("{} ({} to {})", short(now), short(low), short(high))
        }
        _ => short(now),
    }
}

fn maker(framework: &str) -> Maker {
    match framework {
        "Chrome" | "Gecko" | "InternetExplorer" | "WebKit" => Maker::Web,
        "XAML" => Maker::Xaml,
        "WPF" => Maker::Wpf,
        _ => Maker::Classic,
    }
}

/// A control type in plain words, and whether it is only decoration.
#[allow(non_upper_case_globals, reason = "Windows chose these names")]
fn kind_of(what: UIA_CONTROLTYPE_ID) -> (Kind, bool) {
    let junk = matches!(what, UIA_ScrollBarControlTypeId | UIA_ThumbControlTypeId | UIA_TitleBarControlTypeId | UIA_SeparatorControlTypeId);
    let kind = match what {
        UIA_ButtonControlTypeId | UIA_SplitButtonControlTypeId | UIA_HeaderItemControlTypeId => Kind::Button,
        UIA_CheckBoxControlTypeId => Kind::Check,
        UIA_ComboBoxControlTypeId => Kind::Combo,
        UIA_EditControlTypeId => Kind::Edit,
        UIA_HyperlinkControlTypeId => Kind::Link,
        UIA_ImageControlTypeId => Kind::Image,
        UIA_ListItemControlTypeId => Kind::Item,
        UIA_ListControlTypeId | UIA_SemanticZoomControlTypeId => Kind::List,
        UIA_MenuControlTypeId | UIA_MenuBarControlTypeId => Kind::Menu,
        UIA_MenuItemControlTypeId => Kind::MenuItem,
        UIA_ProgressBarControlTypeId => Kind::Progress,
        UIA_RadioButtonControlTypeId => Kind::Radio,
        UIA_SliderControlTypeId => Kind::Slider,
        UIA_SpinnerControlTypeId => Kind::Spinner,
        UIA_TabItemControlTypeId => Kind::Tab,
        UIA_TextControlTypeId | UIA_ToolTipControlTypeId => Kind::Text,
        UIA_ToolBarControlTypeId | UIA_AppBarControlTypeId => Kind::Toolbar,
        UIA_TreeControlTypeId => Kind::Tree,
        UIA_TreeItemControlTypeId => Kind::TreeItem,
        UIA_DataGridControlTypeId | UIA_TableControlTypeId => Kind::Table,
        UIA_DataItemControlTypeId => Kind::Row,
        UIA_DocumentControlTypeId => Kind::Document,
        UIA_CustomControlTypeId => Kind::Other,
        _ => Kind::Group,
    };
    (kind, junk)
}

fn fact(e: &IUIAutomationElement, id: UIA_PROPERTY_ID) -> Option<VARIANT> {
    unsafe { e.GetCachedPropertyValue(id) }.ok()
}

fn flag(e: &IUIAutomationElement, id: UIA_PROPERTY_ID) -> bool {
    fact(e, id).is_some_and(|v| bool::try_from(&v).unwrap_or(false))
}

fn number(e: &IUIAutomationElement, id: UIA_PROPERTY_ID) -> Option<i32> {
    i32::try_from(&fact(e, id)?).ok()
}

fn decimal(e: &IUIAutomationElement, id: UIA_PROPERTY_ID) -> Option<f64> {
    f64::try_from(&fact(e, id)?).ok()
}

fn text(e: &IUIAutomationElement, id: UIA_PROPERTY_ID) -> String {
    fact(e, id).and_then(|v| BSTR::try_from(&v).ok()).map(|s| tidy(&start_of(&s))).unwrap_or_default()
}

/// Enough of a text to show. A text field can hold a whole book.
fn start_of(s: &BSTR) -> String {
    String::from_utf16_lossy(&s[..s.len().min(2000)])
}

fn runtime_id(e: &IUIAutomationElement) -> Vec<i32> {
    fact(e, UIA_RuntimeIdPropertyId).map(|v| numbers_in(&v)).unwrap_or_default()
}

/// The list of numbers inside a VARIANT. The list stays the VARIANT's own, which frees
/// it when it goes out of scope.
fn numbers_in(v: &VARIANT) -> Vec<i32> {
    if v.vt() != VT_ARRAY | VT_I4 {
        return Vec::new();
    }
    let list: *mut SAFEARRAY = unsafe { v.Anonymous.Anonymous.Anonymous.parray };
    unsafe {
        let (Ok(first), Ok(last)) = (SafeArrayGetLBound(list, 1), SafeArrayGetUBound(list, 1)) else { return Vec::new() };
        let mut data = std::ptr::null_mut();
        if last < first || SafeArrayAccessData(list, &mut data).is_err() {
            return Vec::new();
        }
        let numbers = std::slice::from_raw_parts(data.cast::<i32>(), (last - first + 1) as usize).to_vec();
        let _ = SafeArrayUnaccessData(list);
        numbers
    }
}

#[cfg(test)]
mod tests {
    use std::mem::ManuallyDrop;

    use windows::Win32::System::Com::{CY, IDispatch};
    use windows::Win32::System::Ole::{FONTDESC, OleCreateFontIndirect, SafeArrayCreateVector};
    use windows::Win32::System::Variant::{VARIANT_0, VARIANT_0_0, VARIANT_0_0_0};
    use windows_core::PWSTR;

    use super::*;

    /// Any object that fits into a VARIANT will do. This one is a font.
    fn some_object() -> IDispatch {
        let mut name: Vec<u16> = "Arial\0".encode_utf16().collect();
        let about = FONTDESC {
            cbSizeofstruct: size_of::<FONTDESC>() as u32,
            lpstrName: PWSTR(name.as_mut_ptr()),
            cySize: CY { int64: 90_000 },
            sWeight: 400,
            ..Default::default()
        };
        let mut raw = std::ptr::null_mut();
        unsafe {
            OleCreateFontIndirect(&about, &IDispatch::IID, &mut raw).expect("a font");
            IDispatch::from_raw(raw)
        }
    }

    fn owners(object: &IDispatch) -> u32 {
        let known = &object.vtable().base__;
        unsafe {
            (known.AddRef)(object.as_raw());
            (known.Release)(object.as_raw())
        }
    }

    fn list(numbers: &[i32]) -> VARIANT {
        let list = unsafe { SafeArrayCreateVector(VT_I4, 0, numbers.len() as u32) };
        let mut data = std::ptr::null_mut();
        unsafe {
            SafeArrayAccessData(list, &mut data).expect("its numbers");
            std::ptr::copy_nonoverlapping(numbers.as_ptr(), data.cast(), numbers.len());
            SafeArrayUnaccessData(list).expect("it is let go");
        }
        let inside = VARIANT_0_0 { vt: VT_ARRAY | VT_I4, Anonymous: VARIANT_0_0_0 { parray: list }, ..Default::default() };
        VARIANT { Anonymous: VARIANT_0 { Anonymous: ManuallyDrop::new(inside) } }
    }

    #[test]
    fn what_programs_tell_is_freed_by_itself() {
        // Nothing here calls VariantClear. Should the `windows` crate ever stop doing that,
        // every fact about every control would stay in memory for good.
        let object = some_object();
        assert_eq!(owners(&object), 1);
        let told = VARIANT::from(object.clone());
        let copy = told.clone();
        assert_eq!(owners(&object), 3);
        drop(told);
        assert_eq!(owners(&object), 2);
        drop(copy);
        assert_eq!(owners(&object), 1);
    }

    #[test]
    fn a_list_of_numbers_is_read_and_stays_whole() {
        let told = list(&[42, 7, -1]);
        assert_eq!(numbers_in(&told), [42, 7, -1]);
        assert_eq!(numbers_in(&told), [42, 7, -1], "a second time");
        assert!(numbers_in(&list(&[])).is_empty() && numbers_in(&VARIANT::from(5)).is_empty());
    }

    #[test]
    fn amounts_come_with_their_limits() {
        assert_eq!(describe_amount(30.0, (Some(0.0), Some(100.0))), "30 (0 to 100)");
        assert_eq!(describe_amount(0.25, (Some(0.0), Some(1.0))), "0.25 (0 to 1)");
        assert_eq!(describe_amount(3.0, (Some(0.0), Some(f64::INFINITY))), "3");
        assert_eq!(describe_amount(3.0, (None, None)), "3");
    }

    #[test]
    fn trouble_is_named_so_that_the_right_thing_is_tried_next() {
        let fault = |code: u32| Fault::from(windows_core::Error::from_hresult(HRESULT(code as i32)));
        assert_eq!(fault(UIA_E_ELEMENTNOTAVAILABLE), Fault::Gone);
        assert_eq!(fault(0x8001_0108), Fault::Gone, "its program ended");
        assert_eq!(fault(UIA_E_TIMEOUT), Fault::Slow);
        assert_eq!(fault(0), Fault::Unsupported, "fine, but nothing there");
        assert_eq!(fault(0x8000_4005), Fault::Refused(HRESULT(0x8000_4005_u32 as i32)));
    }
}
