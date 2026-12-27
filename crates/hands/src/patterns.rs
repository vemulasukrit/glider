//! What a control can be asked to do, without touching mouse or keyboard.

use glider_core::Area;
use windows::Win32::UI::Accessibility::*;
use windows_core::{BSTR, Interface};

use crate::coords::area_of;
use crate::node::Maker;
use crate::uia::{Element, Fault};

type Done = Result<(), Fault>;

/// Where typed text goes in a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Over {
    /// Replaces all that is there.
    Everything,
    /// Goes behind what is there.
    End,
    /// Goes where the caret is, over what is selected.
    Caret,
}

/// How far a list or page is scrolled, in percent, and how much of it shows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Along {
    pub movable: bool,
    /// 0 is the start, 100 the end.
    pub at: f64,
    /// How much of the whole is on screen, in percent.
    pub shows: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Scrolled {
    pub down: Along,
    pub right: Along,
}

impl Element {
    fn pattern<T: Interface>(&self, id: UIA_PATTERN_ID) -> Result<T, Fault> {
        Ok(unsafe { self.0.GetCurrentPatternAs(id) }?)
    }

    /// Where it is right now, on the screen or not.
    pub fn place(&self) -> Result<Area, Fault> {
        Ok(area_of(unsafe { self.0.CurrentBoundingRectangle() }?))
    }

    /// Where it is right now. Empty if it cannot be seen.
    pub fn shown_place(&self) -> Result<Area, Fault> {
        let hidden = unsafe { self.0.CurrentIsOffscreen() }?.as_bool();
        if hidden { Ok(Area::default()) } else { self.place() }
    }

    pub fn press(&self) -> Done {
        Ok(unsafe { self.pattern::<IUIAutomationInvokePattern>(UIA_InvokePatternId)?.Invoke() }?)
    }

    pub fn toggle(&self) -> Done {
        Ok(unsafe { self.pattern::<IUIAutomationTogglePattern>(UIA_TogglePatternId)?.Toggle() }?)
    }

    /// `None` is the state between on and off.
    pub fn is_on(&self) -> Result<Option<bool>, Fault> {
        let state = unsafe { self.pattern::<IUIAutomationTogglePattern>(UIA_TogglePatternId)?.CurrentToggleState() }?;
        Ok((state != ToggleState_Indeterminate).then_some(state == ToggleState_On))
    }

    /// On or off, for switches as well as for things that are picked. `None` in between.
    pub fn state(&self) -> Result<Option<bool>, Fault> {
        match self.is_on() {
            Err(Fault::Unsupported) => self.is_selected().map(Some),
            state => state,
        }
    }

    fn selection(&self) -> Result<IUIAutomationSelectionItemPattern, Fault> {
        self.pattern(UIA_SelectionItemPatternId)
    }

    pub fn select(&self) -> Done {
        Ok(unsafe { self.selection()?.Select() }?)
    }

    /// Adds to what is selected, or takes out what already is, like a click with Ctrl.
    pub fn select_too(&self) -> Done {
        let item = self.selection()?;
        unsafe {
            if item.CurrentIsSelected()?.as_bool() {
                item.RemoveFromSelection()?;
            } else {
                item.AddToSelection()?;
            }
        }
        Ok(())
    }

    pub fn is_selected(&self) -> Result<bool, Fault> {
        Ok(unsafe { self.selection()?.CurrentIsSelected() }?.as_bool())
    }

    fn unfolding(&self) -> Result<IUIAutomationExpandCollapsePattern, Fault> {
        self.pattern(UIA_ExpandCollapsePatternId)
    }

    pub fn open(&self) -> Done {
        Ok(unsafe { self.unfolding()?.Expand() }?)
    }

    pub fn close(&self) -> Done {
        Ok(unsafe { self.unfolding()?.Collapse() }?)
    }

    pub fn is_open(&self) -> Result<bool, Fault> {
        Ok(unsafe { self.unfolding()?.CurrentExpandCollapseState() }? != ExpandCollapseState_Collapsed)
    }

    fn contents(&self) -> Result<IUIAutomationValuePattern, Fault> {
        self.pattern(UIA_ValuePatternId)
    }

    pub fn fill(&self, text: &str) -> Done {
        Ok(unsafe { self.contents()?.SetValue(&BSTR::from(text)) }?)
    }

    pub fn value(&self) -> Result<String, Fault> {
        Ok(String::from_utf16_lossy(&unsafe { self.contents()?.CurrentValue() }?))
    }

    fn range(&self) -> Result<IUIAutomationRangeValuePattern, Fault> {
        self.pattern(UIA_RangeValuePatternId)
    }

    pub fn set_amount(&self, amount: f64) -> Done {
        Ok(unsafe { self.range()?.SetValue(amount) }?)
    }

    pub fn amount(&self) -> Result<f64, Fault> {
        Ok(unsafe { self.range()?.CurrentValue() }?)
    }

    fn text(&self) -> Result<IUIAutomationTextPattern, Fault> {
        self.pattern(UIA_TextPatternId)
    }

    /// An empty field has only one place for the caret. Edge says that the grey hint in
    /// such a field is its text, so looking for the caret there would lead nowhere.
    fn is_empty(&self) -> bool {
        self.value().is_ok_and(|text| text.is_empty())
    }

    /// Selects the text that is about to be replaced, or puts the caret behind it all.
    pub fn place_caret(&self, over: Over) -> Done {
        if over == Over::Caret || self.is_empty() {
            return Ok(());
        }
        let all = unsafe { self.text()?.DocumentRange() }?;
        if over == Over::End {
            unsafe { all.MoveEndpointByRange(TextPatternRangeEndpoint_Start, &all, TextPatternRangeEndpoint_End) }?;
        }
        Ok(unsafe { all.Select() }?)
    }

    /// True once the selection is where `place_caret` wanted it. Programs take a moment.
    ///
    /// Looks at the text left over on either side, because Edge never says that two
    /// places are the same, not even for the end of a selection of everything.
    pub fn caret_is_placed(&self, over: Over) -> Result<bool, Fault> {
        if over == Over::Caret || self.is_empty() {
            return Ok(true);
        }
        let text = self.text()?;
        let is_empty = |range: &IUIAutomationTextRange| unsafe { range.GetText(1) }.map(|t| t.is_empty());
        unsafe {
            let selected = text.GetSelection()?.GetElement(0)?;
            let (ahead, behind) = (text.DocumentRange()?, text.DocumentRange()?);
            ahead.MoveEndpointByRange(TextPatternRangeEndpoint_End, &selected, TextPatternRangeEndpoint_Start)?;
            behind.MoveEndpointByRange(TextPatternRangeEndpoint_Start, &selected, TextPatternRangeEndpoint_End)?;
            Ok(is_empty(&behind)? && if over == Over::Everything { is_empty(&ahead)? } else { is_empty(&selected)? })
        }
    }

    fn old_ways(&self) -> Result<IUIAutomationLegacyIAccessiblePattern, Fault> {
        self.pattern(UIA_LegacyIAccessiblePatternId)
    }

    /// The old way in, which some programs offer for controls that offer nothing else.
    /// Fails if the control names no action, because then asking for it does nothing.
    pub fn old_style_press(&self) -> Done {
        let old = self.old_ways()?;
        let action = String::from_utf16_lossy(&unsafe { old.CurrentDefaultAction() }?);
        // Chromium says "clickAncestor" for plain text inside something clickable.
        if action.trim().is_empty() || action == "clickAncestor" {
            return Err(Fault::Unsupported);
        }
        Ok(unsafe { old.DoDefaultAction() }?)
    }

    pub fn open_menu(&self) -> Done {
        let newer: IUIAutomationElement3 = self.0.cast().map_err(|_| Fault::Unsupported)?;
        Ok(unsafe { newer.ShowContextMenu() }?)
    }

    /// Gives it the keyboard inside its own window, which can stay behind others.
    ///
    /// The newer way first pulls that window to the front, and waits two seconds when
    /// Windows does not allow it. The older one is done after some 5 milliseconds, but
    /// for old Windows controls it is the other way round.
    pub fn take_keyboard(&self, maker: Maker) -> Done {
        const TAKE_FOCUS: i32 = 1; // SELFLAG_TAKEFOCUS
        if maker != Maker::Classic && self.old_ways().is_ok_and(|old| unsafe { old.Select(TAKE_FOCUS) }.is_ok()) {
            return Ok(());
        }
        Ok(unsafe { self.0.SetFocus() }?)
    }

    pub fn has_keyboard(&self) -> Result<bool, Fault> {
        Ok(unsafe { self.0.CurrentHasKeyboardFocus() }?.as_bool())
    }

    pub fn scroll_here(&self) -> Done {
        Ok(unsafe { self.pattern::<IUIAutomationScrollItemPattern>(UIA_ScrollItemPatternId)?.ScrollIntoView() }?)
    }

    fn scrolling(&self) -> Result<IUIAutomationScrollPattern, Fault> {
        self.pattern(UIA_ScrollPatternId)
    }

    pub fn scrolled(&self) -> Result<Scrolled, Fault> {
        let s = self.scrolling()?;
        let along = |movable: windows_core::Result<windows_core::BOOL>, at: windows_core::Result<f64>, shows: windows_core::Result<f64>| {
            let movable = movable.is_ok_and(|b| b.as_bool());
            Along { movable, at: at.unwrap_or(0.0).clamp(0.0, 100.0), shows: shows.unwrap_or(100.0).clamp(0.1, 100.0) }
        };
        unsafe {
            Ok(Scrolled {
                down: along(s.CurrentVerticallyScrollable(), s.CurrentVerticalScrollPercent(), s.CurrentVerticalViewSize()),
                right: along(s.CurrentHorizontallyScrollable(), s.CurrentHorizontalScrollPercent(), s.CurrentHorizontalViewSize()),
            })
        }
    }

    /// Moves a list or page to these percentages. `None` leaves that direction alone.
    pub fn scroll_to(&self, right: Option<f64>, down: Option<f64>) -> Done {
        let place = |p: Option<f64>| p.map_or(UIA_ScrollPatternNoScroll, |p| p.clamp(0.0, 100.0));
        Ok(unsafe { self.scrolling()?.SetScrollPercent(place(right), place(down)) }?)
    }

    /// Moves by one screenful, for lists that do not accept percentages.
    pub fn scroll_page(&self, right: i32, down: i32) -> Done {
        let step = |n: i32| match n {
            0 => ScrollAmount_NoAmount,
            n if n > 0 => ScrollAmount_LargeIncrement,
            _ => ScrollAmount_LargeDecrement,
        };
        Ok(unsafe { self.scrolling()?.Scroll(step(right), step(down)) }?)
    }
}
