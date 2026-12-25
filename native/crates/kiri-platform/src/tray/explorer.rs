//! Finding and pressing the buttons of Windows 11's icons in Explorer's UI Automation tree.
//! Their names are translated, so only ids and classes tell what a control is.

use std::time::Duration;

use windows::core::{w, Interface, Result};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation, IUIAutomation2, IUIAutomationCacheRequest,
    IUIAutomationCondition, IUIAutomationElement, IUIAutomationElement3,
    IUIAutomationInvokePattern, TreeScope_Descendants, UIA_AutomationIdPropertyId,
    UIA_BoundingRectanglePropertyId, UIA_ButtonControlTypeId, UIA_ClassNamePropertyId,
    UIA_ControlTypePropertyId, UIA_InvokePatternId, UIA_NamePropertyId,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_SHOWNA};

use super::exposure::{overflow, Exposure};
use super::labels::{arrange, button_for, Known};
use super::roster::{explorer_order, live_icons, Icon};
use super::win::{child, class_name, is_visible, Census};
use super::{poll, Failure};

/// An app's icon; before 26H2, only one in the overflow.
const APP_ICON: &str = "NotifyItemIcon";
/// Any other button of the notification area, and the icons on the taskbar before 26H2.
const SYSTEM_ICON: &str = "SystemTrayIcon";
const CHEVRON_CLASS: &str = "SystemTray.NormalButton";

/// Larger elements contain buttons, but aren't any.
const LARGEST_BUTTON: i32 = 128;
const POLL_STEP: Duration = Duration::from_millis(30);
/// How long the taskbar gets to offer its controls after being shown.
const TASKBAR_PATIENCE: Duration = Duration::from_millis(300);
const OVERFLOW_PATIENCE: Duration = Duration::from_millis(600);

/// A live icon to press, and the others it could be mistaken for.
pub(super) struct Target {
    icon: Icon,
    all: Vec<Icon>,
}

impl Target {
    pub(super) fn find(id: u64) -> std::result::Result<Self, Failure> {
        let all = live_icons(&Census::take());
        let icon = all.iter().find(|icon| icon.id == id).cloned();
        Ok(Self {
            icon: icon.ok_or(Failure::NotRunning)?,
            all,
        })
    }

    pub(super) fn path(&self) -> &str {
        &self.icon.path
    }

    pub(super) fn is_live(&self) -> bool {
        self.icon.identity.rect().is_some()
    }

    pub(super) fn button(&self, exposure: &Exposure) -> std::result::Result<Button, Failure> {
        let tree = Tree::connect().map_err(|_| Failure::NotIdentified)?;
        if self.icon.promoted {
            self.promoted_button(&tree, exposure.taskbar())
        } else {
            self.overflow_button(&tree, exposure)
        }
    }

    /// A promoted icon's rectangle is that of its own button.
    fn promoted_button(&self, tree: &Tree, taskbar: HWND) -> std::result::Result<Button, Failure> {
        let mut found = poll(TASKBAR_PATIENCE, POLL_STEP, || {
            let rect = self.icon.identity.rect()?;
            let buttons = tree.buttons_at(taskbar, &rect).ok()?;
            (!buttons.is_empty()).then_some(buttons)
        })?
        .unwrap_or_default();
        match (found.pop(), found.is_empty()) {
            (Some(button), true) => Ok(Button(button)),
            _ => Err(Failure::NotIdentified),
        }
    }

    /// A hidden icon's rectangle is that of the chevron, so its place and label have to do.
    fn overflow_button(
        &self,
        tree: &Tree,
        exposure: &Exposure,
    ) -> std::result::Result<Button, Failure> {
        let order = explorer_order();
        let hidden: Vec<&Icon> = self.all.iter().filter(|icon| !icon.promoted).collect();
        let hidden = arrange(
            hidden,
            |icon| order.get(&icon.id).copied(),
            |a, b| a.identity == b.identity,
        );
        let target = hidden
            .iter()
            .position(|icon| icon.identity == self.icon.identity)
            .ok_or(Failure::NotIdentified)?;
        let in_order = hidden.iter().all(|icon| order.contains_key(&icon.id));
        let known: Vec<Known> = hidden
            .iter()
            .map(|icon| Known::new(&icon.path, &icon.tooltip))
            .collect();

        let mut buttons = tree.open_overflow(exposure)?;
        let labels: Vec<String> = buttons.iter().map(|button| button.name.clone()).collect();
        let index = button_for(target, &known, in_order, &labels).ok_or(Failure::NotIdentified)?;
        Ok(Button(buttons.swap_remove(index).raw))
    }
}

/// The button of one icon.
pub(super) struct Button(IUIAutomationElement);

impl Button {
    pub(super) fn click(&self) -> std::result::Result<(), Failure> {
        invoke(&self.0).map_err(|_| Failure::Click)
    }

    pub(super) fn open_menu(&self) -> std::result::Result<(), Failure> {
        // SAFETY: a plain call on a live COM object.
        self.0
            .cast::<IUIAutomationElement3>()
            .and_then(|button| unsafe { button.ShowContextMenu() })
            .map_err(|_| Failure::Menu)
    }

    #[cfg(test)]
    pub(super) fn can_be_clicked(&self) -> bool {
        invoke_pattern(&self.0).is_ok()
    }
}

fn invoke_pattern(element: &IUIAutomationElement) -> Result<IUIAutomationInvokePattern> {
    // SAFETY: a plain call on a live COM object.
    unsafe { element.GetCurrentPatternAs(UIA_InvokePatternId) }
}

fn invoke(element: &IUIAutomationElement) -> Result<()> {
    // SAFETY: as above.
    unsafe { invoke_pattern(element)?.Invoke() }
}

/// A control and what was read with it, so that looking at many of them is one call.
struct Element {
    raw: IUIAutomationElement,
    name: String,
    id: String,
    class: String,
    bounds: RECT,
}

impl Element {
    /// `raw` must come from a search with [`Tree::details`].
    fn read(raw: IUIAutomationElement) -> Result<Self> {
        // SAFETY: plain calls on a live COM object.
        unsafe {
            Ok(Self {
                name: raw.CachedName()?.to_string(),
                id: raw.CachedAutomationId()?.to_string(),
                class: raw.CachedClassName()?.to_string(),
                bounds: raw.CachedBoundingRectangle()?,
                raw,
            })
        }
    }
}

fn is_tray_button(id: &str) -> bool {
    id == APP_ICON || id == SYSTEM_ICON
}

fn is_chevron(id: &str, class: &str) -> bool {
    id == SYSTEM_ICON && class == CHEVRON_CLASS
}

/// Whether an element is small enough for a button and has one of the points in it.
fn is_hit(bounds: &RECT, points: &[(i32, i32)]) -> bool {
    bounds.right - bounds.left <= LARGEST_BUTTON
        && bounds.bottom - bounds.top <= LARGEST_BUTTON
        && points.iter().any(|(x, y)| {
            (bounds.left..bounds.right).contains(x) && (bounds.top..bounds.bottom).contains(y)
        })
}

/// The centre in physical pixels and in those of 96 dpi: UI Automation uses either one,
/// depending on the build.
fn centres(rect: &RECT, dpi: u32) -> [(i32, i32); 2] {
    let (x, y) = (
        rect.left + (rect.right - rect.left) / 2,
        rect.top + (rect.bottom - rect.top) / 2,
    );
    let scaled = |value: i32| (i64::from(value) * 96 / i64::from(dpi.max(1))) as i32;
    [(x, y), (scaled(x), scaled(y))]
}

/// Explorer's tree of controls.
struct Tree {
    automation: IUIAutomation,
    details: IUIAutomationCacheRequest,
}

impl Tree {
    fn connect() -> Result<Self> {
        // SAFETY: a plain COM activation and calls on its result.
        unsafe {
            let automation: IUIAutomation =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            // A hung Explorer must not hang Kiri.
            if let Ok(limits) = automation.cast::<IUIAutomation2>() {
                let _ = limits.SetConnectionTimeout(1000);
                let _ = limits.SetTransactionTimeout(2000);
            }
            let details = automation.CreateCacheRequest()?;
            for property in [
                UIA_NamePropertyId,
                UIA_AutomationIdPropertyId,
                UIA_ClassNamePropertyId,
                UIA_BoundingRectanglePropertyId,
            ] {
                details.AddProperty(property)?;
            }
            // The other views can leave parts of a button out.
            details.SetTreeFilter(&automation.RawViewCondition()?)?;
            Ok(Self {
                automation,
                details,
            })
        }
    }

    /// The controls below a window, in tree order. On Windows 11 they are under a child window.
    fn find(&self, window: HWND, condition: &IUIAutomationCondition) -> Result<Vec<Element>> {
        let bridge = child(
            window,
            w!("Windows.UI.Composition.DesktopWindowContentBridge"),
        );
        // SAFETY: plain calls on live COM objects.
        unsafe {
            let found = self
                .automation
                .ElementFromHandle(bridge.unwrap_or(window))?
                .FindAllBuildCache(TreeScope_Descendants, condition, &self.details)?;
            (0..found.Length()?)
                .map(|index| Element::read(found.GetElement(index)?))
                .collect()
        }
    }

    /// The tray buttons under the centre of an icon's rectangle, each one once.
    fn buttons_at(&self, taskbar: HWND, rect: &RECT) -> Result<Vec<IUIAutomationElement>> {
        // SAFETY: plain calls on a window and a live COM object.
        let (dpi, all) = unsafe {
            (
                GetDpiForWindow(taskbar),
                self.automation.CreateTrueCondition()?,
            )
        };
        let points = centres(rect, dpi);
        let mut buttons: Vec<IUIAutomationElement> = Vec::new();
        for element in self.find(taskbar, &all)? {
            if !is_hit(&element.bounds, &points) {
                continue;
            }
            let Some(button) = self.button_of(element) else {
                continue;
            };
            let repeated = buttons.iter().any(|other| {
                // SAFETY: as above.
                unsafe { self.automation.CompareElements(other, &button) }
                    .is_ok_and(|same| same.as_bool())
            });
            if !repeated {
                buttons.push(button);
            }
        }
        Ok(buttons)
    }

    /// The tray button an element is, or is a part of: sometimes only its image is exposed.
    fn button_of(&self, mut element: Element) -> Option<IUIAutomationElement> {
        // SAFETY: a plain call on a live COM object.
        let walker = unsafe { self.automation.RawViewWalker() }.ok()?;
        for _ in 0..2 {
            if is_tray_button(&element.id) {
                break;
            }
            // SAFETY: as above.
            let parent =
                unsafe { walker.GetParentElementBuildCache(&element.raw, &self.details) }.ok()?;
            element = Element::read(parent).ok()?;
        }
        // The chevron would be hit if the icon moved to the overflow just now.
        (is_tray_button(&element.id) && !is_chevron(&element.id, &element.class))
            .then_some(element.raw)
    }

    fn chevron(&self, taskbar: HWND) -> Result<Option<Element>> {
        // SAFETY: a plain call on a live COM object.
        let condition = unsafe {
            self.automation
                .CreatePropertyCondition(UIA_AutomationIdPropertyId, &VARIANT::from(SYSTEM_ICON))
        }?;
        Ok(self
            .find(taskbar, &condition)?
            .into_iter()
            .find(|element| is_chevron(&element.id, &element.class)))
    }

    /// The icons in the overflow, whose controls only exist once it has been opened.
    fn open_overflow(&self, exposure: &Exposure) -> std::result::Result<Vec<Element>, Failure> {
        if let Some(window) = overflow() {
            if !is_visible(window) {
                exposure.will_open_overflow();
                // SAFETY: a plain call; the window may be gone.
                let _ = unsafe { ShowWindow(window, SW_SHOWNA) };
            }
            if let Some(icons) = self.visible_overflow_icons() {
                return Ok(icons);
            }
        }
        // The chevron is a toggle, and Explorer doesn't notice when Kiri hides the overflow. So
        // the first press can turn out to close it.
        for _ in 0..2 {
            let chevron = poll(TASKBAR_PATIENCE, POLL_STEP, || {
                self.chevron(exposure.taskbar()).ok().flatten()
            })?
            .ok_or(Failure::Overflow)?;
            exposure.will_open_overflow();
            invoke(&chevron.raw).map_err(|_| Failure::Overflow)?;
            let icons = poll(OVERFLOW_PATIENCE, POLL_STEP, || {
                self.visible_overflow_icons()
            })?;
            if let Some(icons) = icons {
                return Ok(icons);
            }
        }
        Err(Failure::Overflow)
    }

    fn visible_overflow_icons(&self) -> Option<Vec<Element>> {
        let window = overflow().filter(|window| is_visible(*window))?;
        self.overflow_icons(window)
            .ok()
            .filter(|icons| !icons.is_empty())
    }

    fn overflow_icons(&self, window: HWND) -> Result<Vec<Element>> {
        // SAFETY: plain calls on live COM objects.
        let (button, app_icon) = unsafe {
            let button = self.automation.CreatePropertyCondition(
                UIA_ControlTypePropertyId,
                &VARIANT::from(UIA_ButtonControlTypeId.0),
            )?;
            let id = self
                .automation
                .CreatePropertyCondition(UIA_AutomationIdPropertyId, &VARIANT::from(APP_ICON))?;
            (
                button.clone(),
                self.automation.CreateAndCondition(&button, &id)?,
            )
        };
        if class_name(window) == "NotifyIconOverflowWindow" {
            // A toolbar, whose buttons are all icons and have no such id.
            let toolbar = child(window, w!("ToolbarWindow32")).unwrap_or(window);
            return self.find(toolbar, &button);
        }
        self.find(window, &app_icon)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controls_are_told_apart_by_id_and_class() {
        assert!(is_chevron(SYSTEM_ICON, CHEVRON_CLASS));
        assert!(!is_chevron(APP_ICON, CHEVRON_CLASS));
        assert!(!is_chevron(SYSTEM_ICON, "SystemTray.OmniButton"));
        assert!(!is_chevron(SYSTEM_ICON, "SystemTray.AccentButton"));

        assert!(is_tray_button(APP_ICON) && is_tray_button(SYSTEM_ICON));
        assert!(!is_tray_button("") && !is_tray_button("TaskbarFrame"));
    }

    #[test]
    fn a_button_is_hit_in_either_kind_of_pixels() {
        let rect = |left, top, right, bottom| RECT {
            left,
            top,
            right,
            bottom,
        };
        let points = centres(&rect(2400, 1500, 2460, 1560), 144);
        assert_eq!(points, [(2430, 1530), (1620, 1020)]);
        assert!(is_hit(&rect(2400, 1500, 2460, 1560), &points));
        assert!(is_hit(&rect(1600, 1000, 1640, 1040), &points));
        assert!(!is_hit(&rect(1640, 1000, 1680, 1040), &points));
        // The whole taskbar contains the point too.
        assert!(!is_hit(&rect(0, 1500, 2560, 1560), &points));
    }
}
