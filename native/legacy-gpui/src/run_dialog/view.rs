//! The Run window's view: a glass panel like the Start menu's, with the command field,
//! suggestions from the Run history and the file system, and Browse / Run as
//! administrator / Run.
use std::time::Duration;

use gpui::{
    div, prelude::*, px, Context, Entity, Focusable, HighlightStyle, KeyDownEvent, MouseButton,
    SharedString, StyledText, WeakEntity, Window,
};
use kiri_logic::run_dialog as logic;
use kiri_logic::start_menu::BlurGuard;

use crate::anim::{FrameClock, SpringConfig, SpringValue};
use crate::platform;
use crate::platform::run_dialog::RunError;
use crate::state::theme::ColorExt;
use crate::state::{Locale, Theme};
use crate::ui::glass;
use crate::ui::{self, Icon, IconName, PillButton, TextInput, TextInputEvent};
use crate::{t, win};

/// Room around the panel for its shadow.
const PAD_TOP: f32 = 20.;
const PAD_X: f32 = 20.;
const PAD_BOTTOM: f32 = 18.;
const RADIUS: f32 = ui::kiri::R_SCREEN;
/// Suggestions shown under the field.
const MAX_SUGGESTIONS: usize = 7;
const ROW_H: f32 = 32.;
/// Same entrance as the Start menu.
const ENTRANCE: SpringConfig = SpringConfig::new(520., 39., 0.7).unit();
const HIDE_AFTER: Duration = Duration::from_millis(40);
const BLUR_CONFIRM_AFTER: Duration = Duration::from_millis(60);

/// Why the window closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Close {
    Escape,
    /// A click on the window outside the panel.
    ClickOutside,
    /// Another window took the focus.
    Blur,
    /// A command started.
    Launch,
}

impl Close {
    fn restores_focus(self) -> bool {
        matches!(self, Close::Escape | Close::ClickOutside)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Hidden,
    Open,
    /// One blank frame, then the window hides (a reopen never flashes the last frame).
    Hiding,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    History,
    Folder,
    File,
}

#[derive(Clone, Debug)]
struct Suggestion {
    text: String,
    kind: Kind,
    /// Bytes of `text` that match what was typed, drawn at full contrast.
    matched: usize,
}

pub struct RunDialog {
    input: Entity<TextInput>,
    text: String,
    /// The Run history, most recent first (shared with Windows' Run dialog).
    history: Vec<String>,
    suggestions: Vec<Suggestion>,
    selected: Option<usize>,
    /// The next `Changed` comes from us (arrow keys, the reopen fill): keep the list.
    keep_suggestions: bool,
    /// Bumped per keystroke so a late folder listing for older text is dropped.
    completion_gen: u64,
    error: Option<SharedString>,
    /// A command is starting (a UAC prompt may hold the focus meanwhile).
    running: bool,
    /// The Browse dialog is open.
    browsing: bool,
    phase: Phase,
    generation: u64,
    blur: BlurGuard,
    entrance: SpringValue,
    clock: FrameClock,
    hwnd: isize,
    previous_foreground: isize,
}

impl RunDialog {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| TextInput::new(t!("runDialog.placeholder"), cx));
        cx.subscribe(&input, |this, _, event: &TextInputEvent, cx| match event {
            TextInputEvent::Changed(text) => this.on_changed(text.to_string(), cx),
            TextInputEvent::Submit(_) => this.run(false, cx),
            TextInputEvent::Cancel => this.close(Close::Escape, cx),
        })
        .detach();
        cx.observe_window_activation(window, |this, window, cx| {
            if this.phase != Phase::Open {
                return;
            }
            if this.blur.on_activation(window.is_window_active(), false) {
                this.confirm_blur(cx);
            }
        })
        .detach();
        cx.observe_global::<Theme>(|_, cx| cx.notify()).detach();
        cx.observe_global::<Locale>(|this, cx| {
            this.input.update(cx, |input, cx| {
                input.set_placeholder(t!("runDialog.placeholder"), cx)
            });
            cx.notify();
        })
        .detach();
        Self {
            input,
            text: String::new(),
            history: Vec::new(),
            suggestions: Vec::new(),
            selected: None,
            keep_suggestions: false,
            completion_gen: 0,
            error: None,
            running: false,
            browsing: false,
            phase: Phase::Hidden,
            generation: 0,
            blur: BlurGuard::default(),
            entrance: SpringValue::new(0., ENTRANCE),
            clock: FrameClock::new(),
            hwnd: win::hwnd_of(window).0 as isize,
            previous_foreground: 0,
        }
    }

    pub fn is_open(&self) -> bool {
        self.phase == Phase::Open
    }

    // ---- open / close -------------------------------------------------------------------

    /// Resets the window for a new open: the last command, selected (typing replaces it,
    /// as in Windows), and the history underneath.
    pub fn prepare_open(&mut self, previous_foreground: isize, cx: &mut Context<Self>) {
        self.generation += 1;
        self.phase = Phase::Open;
        self.blur.reset();
        self.previous_foreground = previous_foreground;
        self.error = None;
        self.running = false;
        self.browsing = false;
        self.history = read_history();
        let last = self.history.first().cloned().unwrap_or_default();
        self.text = last.clone();
        self.keep_suggestions = true;
        self.input
            .update(cx, |input, cx| input.set_text_selected(last, cx));
        self.suggestions = self.history_suggestions("");
        self.selected = None;
        self.entrance.snap(0.);
        self.entrance.set_target(1.);
        self.clock.idle();
        cx.notify();
    }

    /// Gives the field keyboard focus; `active` when the window is the foreground one.
    pub fn focus_input(&mut self, active: bool, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        if active || window.is_window_active() {
            self.blur.activated();
        }
    }

    fn confirm_blur(&mut self, cx: &mut Context<Self>) {
        let generation = self.generation;
        let hwnd = self.hwnd;
        cx.spawn(async move |this: WeakEntity<Self>, cx| {
            cx.background_executor().timer(BLUR_CONFIRM_AFTER).await;
            let _ = this.update(cx, |view, cx| {
                // The Browse dialog and UAC prompts take the focus on purpose.
                let same_open = view.generation == generation
                    && view.phase == Phase::Open
                    && !view.browsing
                    && !view.running;
                if view
                    .blur
                    .confirm(same_open, platform::start_menu::is_foreground(hwnd))
                {
                    view.close(Close::Blur, cx);
                }
            });
        })
        .detach();
    }

    pub fn close(&mut self, reason: Close, cx: &mut Context<Self>) {
        if self.phase != Phase::Open {
            return;
        }
        self.phase = Phase::Hiding;
        cx.notify();
        let generation = self.generation;
        let hwnd = self.hwnd;
        let previous = reason
            .restores_focus()
            .then_some(self.previous_foreground)
            .filter(|h| *h != 0);
        cx.spawn(async move |this: WeakEntity<Self>, cx| {
            cx.background_executor().timer(HIDE_AFTER).await;
            let current = this
                .update(cx, |view, _| {
                    let current = view.generation == generation && view.phase == Phase::Hiding;
                    if current {
                        view.phase = Phase::Hidden;
                    }
                    current
                })
                .unwrap_or(false);
            if current {
                // Outside any entity/window update: these re-enter GPUI's window procedure.
                cx.update(|_| {
                    if let Some(previous) = previous {
                        crate::start::restore_foreground(previous);
                    }
                    win::show(platform::windows::to_hwnd(hwnd), false, false);
                });
            }
        })
        .detach();
    }

    // ---- suggestions ----------------------------------------------------------------------

    fn on_changed(&mut self, text: String, cx: &mut Context<Self>) {
        self.text = text;
        if std::mem::take(&mut self.keep_suggestions) {
            return;
        }
        self.error = None;
        self.selected = None;
        self.completion_gen += 1;
        self.suggestions = self.history_suggestions(&self.text);
        if let Some((dir, prefix)) = logic::completion_query(&self.text) {
            let gen = self.completion_gen;
            let task = cx.background_executor().spawn(async move {
                let folder = logic::expand_env(&dir, env_var);
                let entries = platform::run_dialog::list_folder(&folder);
                logic::complete_names(&entries, &prefix, MAX_SUGGESTIONS)
                    .into_iter()
                    .map(|(name, folder)| Suggestion {
                        matched: dir.len() + prefix_bytes(&name, prefix.chars().count()),
                        text: format!("{dir}{name}"),
                        kind: if folder { Kind::Folder } else { Kind::File },
                    })
                    .collect::<Vec<_>>()
            });
            cx.spawn(async move |this: WeakEntity<Self>, cx| {
                let paths = task.await;
                let _ = this.update(cx, |view, cx| {
                    if view.completion_gen != gen {
                        return;
                    }
                    // Paths first, then whatever history still fits.
                    let mut list = paths;
                    for entry in std::mem::take(&mut view.suggestions) {
                        if list.len() < MAX_SUGGESTIONS
                            && !list
                                .iter()
                                .any(|s| s.text.eq_ignore_ascii_case(&entry.text))
                        {
                            list.push(entry);
                        }
                    }
                    view.suggestions = list;
                    cx.notify();
                });
            })
            .detach();
        }
        cx.notify();
    }

    fn history_suggestions(&self, text: &str) -> Vec<Suggestion> {
        let typed = text.trim().chars().count();
        logic::history_matches(&self.history, text, MAX_SUGGESTIONS)
            .into_iter()
            .map(|text| Suggestion {
                matched: prefix_bytes(&text, typed),
                text,
                kind: Kind::History,
            })
            .collect()
    }

    /// Up/Down: walks the list and shows the entry in the field (the list stays).
    fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let len = self.suggestions.len();
        if len == 0 {
            return;
        }
        let next = match (self.selected, delta < 0) {
            (None, false) => 0,
            (None, true) => len - 1,
            (Some(i), false) => (i + 1) % len,
            (Some(i), true) => (i + len - 1) % len,
        };
        self.selected = Some(next);
        let text = self.suggestions[next].text.clone();
        self.keep_suggestions = true;
        self.input.update(cx, |input, cx| input.set_text(text, cx));
        cx.notify();
    }

    /// Tab or a click: puts a suggestion in the field and completes from there (a folder
    /// gets its separator, so its contents come next).
    fn accept(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.suggestions.get(index) else {
            return;
        };
        let mut text = s.text.clone();
        if s.kind == Kind::Folder && !text.ends_with(['\\', '/']) {
            text.push('\\');
        }
        self.input.update(cx, |input, cx| input.set_text(text, cx));
        let handle = self.input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
    }

    // ---- actions --------------------------------------------------------------------------

    fn run(&mut self, admin: bool, cx: &mut Context<Self>) {
        let typed = self.text.trim().to_string();
        if typed.is_empty() || self.running {
            return;
        }
        self.running = true;
        self.error = None;
        cx.notify();
        // A thread of its own, not the background executor: from its thread-pool threads
        // `ShellExecuteExW` can report success without starting anything.
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let expanded = logic::expand_env(&typed, env_var);
            let command = logic::split_command(&expanded, platform::run_dialog::exists);
            let result = platform::run_dialog::shell_execute(&command.file, &command.args, admin);
            if result.is_ok() {
                save_history(&typed);
            }
            let _ = tx.send_blocking((command.file, result));
        });
        cx.spawn(async move |this: WeakEntity<Self>, cx| {
            let Ok((file, result)) = rx.recv().await else {
                return;
            };
            let refocus = this
                .update(cx, |view, cx| {
                    view.running = false;
                    let message = match result {
                        Ok(()) => {
                            view.close(Close::Launch, cx);
                            return false;
                        }
                        Err(RunError::Cancelled) => None,
                        Err(RunError::NotFound) => {
                            Some(SharedString::from(t!("runDialog.notFound", name = file)))
                        }
                        Err(RunError::Other(message)) => Some(SharedString::from(message)),
                    };
                    view.error = message;
                    cx.notify();
                    view.phase == Phase::Open
                })
                .unwrap_or(false);
            if refocus {
                // A UAC prompt may have taken the foreground.
                cx.update(super::refocus);
            }
        })
        .detach();
    }

    fn browse(&mut self, cx: &mut Context<Self>) {
        if self.browsing {
            return;
        }
        self.browsing = true;
        let filters = [
            (
                t!("runDialog.filterPrograms").to_string(),
                "*.exe;*.pif;*.com;*.bat;*.cmd".to_string(),
            ),
            (t!("runDialog.filterAll").to_string(), "*.*".to_string()),
        ];
        let task = cx.background_executor().spawn(async move {
            let filters: Vec<(&str, &str)> = filters
                .iter()
                .map(|(label, spec)| (label.as_str(), spec.as_str()))
                .collect();
            ui::file_dialog::pick_file(&filters)
        });
        cx.spawn(async move |this: WeakEntity<Self>, cx| {
            let picked = task.await;
            let open = this
                .update(cx, |view, cx| {
                    view.browsing = false;
                    if let Some(path) = picked {
                        let text = logic::quote_path(&path.to_string_lossy());
                        view.input.update(cx, |input, cx| input.set_text(text, cx));
                    }
                    view.phase == Phase::Open
                })
                .unwrap_or(false);
            if open {
                cx.update(super::refocus);
            }
        })
        .detach();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &event.keystroke;
        match k.key.as_str() {
            "enter" if k.modifiers.control && k.modifiers.shift => self.run(true, cx),
            "up" if !k.modifiers.control && !k.modifiers.alt => self.move_selection(-1, cx),
            "down" if !k.modifiers.control && !k.modifiers.alt => self.move_selection(1, cx),
            "tab" if !self.suggestions.is_empty() => {
                let index = self.selected.unwrap_or(0);
                self.accept(index, window, cx);
            }
            // Reached only when the field doesn't have the focus.
            "escape" => self.close(Close::Escape, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    // ---- rendering ------------------------------------------------------------------------

    fn render_suggestion(
        &self,
        index: usize,
        s: &Suggestion,
        p: &crate::state::Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let selected = self.selected == Some(index);
        // History rows are plain text; only paths say whether they are a folder or a file.
        let icon = match s.kind {
            Kind::History => None,
            Kind::Folder => Some(IconName::Folder),
            Kind::File => Some(IconName::File),
        };
        let hover = glass::text_mix(p, ui::kiri::FILL_HOVER);
        // What was typed reads at full contrast, the completion after it in the muted role.
        let matched = s.matched.min(s.text.len());
        let label = StyledText::new(SharedString::from(s.text.clone())).with_highlights([(
            0..matched,
            HighlightStyle {
                color: Some(p.text.hsla()),
                ..Default::default()
            },
        )]);
        div()
            .id(("run-suggestion", index))
            .h(px(ROW_H))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .rounded(px(ui::kiri::R_CONTROL))
            .cursor_pointer()
            .when(selected, |d| {
                d.bg(glass::text_mix(p, ui::kiri::FILL_SELECTED))
            })
            .hover(move |st| st.bg(hover))
            .children(icon.map(|icon| Icon::new(icon).size(16.).color(p.text_muted.hsla())))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(ui::kiri::TEXT_BODY))
                    .text_color(p.text_muted.hsla())
                    .child(label),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.accept(index, window, cx);
            }))
    }
}

/// The byte length of the first `chars` characters of `text` (all of it if shorter).
fn prefix_bytes(text: &str, chars: usize) -> usize {
    text.char_indices()
        .nth(chars)
        .map_or(text.len(), |(i, _)| i)
}

/// `%NAME%` lookups for [`logic::expand_env`].
fn env_var(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn read_history() -> Vec<String> {
    let list = platform::run_dialog::mru_list().unwrap_or_default();
    logic::parse_mru(&list, platform::run_dialog::mru_value)
}

fn save_history(command: &str) {
    let next = logic::push_mru(&read_history(), command);
    let (list, values) = logic::mru_values(&next);
    if let Err(e) = platform::run_dialog::write_mru(&list, &values) {
        eprintln!("kiri: {e}");
    }
}

impl Render for RunDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.phase != Phase::Open {
            self.clock.idle();
            return div().size_full().into_any_element();
        }
        let p = Theme::global(cx).palette;
        let dt = self.clock.tick();
        if self.entrance.step(dt) {
            window.request_animation_frame();
        } else {
            self.clock.idle();
        }
        let t = self.entrance.value().clamp(0., 1.);
        let dy = crate::anim::motion::RISE * (1. - t);
        let focused = self.input.read(cx).focus_handle(cx).is_focused(window);
        let muted = p.text_muted.hsla();
        let busy = self.running || self.browsing;
        let has_text = !self.text.trim().is_empty();

        let header = div()
            .text_size(px(ui::kiri::TEXT_TITLE))
            .font_weight(gpui::FontWeight::MEDIUM)
            .child(t!("runDialog.title"));

        let field = glass::well(&p)
            .flex()
            .items_center()
            .h(px(40.))
            .px(px(12.))
            .rounded(px(ui::kiri::R_CONTROL))
            .when(focused, |d| d.border_color(p.accent.hsla()))
            .when(self.error.is_some(), |d| d.border_color(glass::danger(&p)))
            .child(div().flex_1().min_w_0().child(self.input.clone()));

        let error = self.error.clone().map(|message| {
            div()
                .text_size(px(ui::kiri::TEXT_CAPTION))
                .text_color(glass::danger(&p))
                .child(message)
        });

        let suggestions = (!self.suggestions.is_empty()).then(|| {
            div().flex().flex_col().children(
                self.suggestions
                    .iter()
                    .enumerate()
                    .map(|(i, s)| self.render_suggestion(i, s, &p, cx))
                    .collect::<Vec<_>>(),
            )
        });

        // Ctrl+Shift+Enter runs as administrator, like Windows' Run box; the hint is also
        // the mouse path to it.
        let hover = glass::text_mix(&p, ui::kiri::FILL_HOVER);
        let admin = div()
            .id("run-admin")
            .h(px(32.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.))
            .px(px(8.))
            .ml(px(-8.))
            .rounded(px(ui::kiri::R_CONTROL))
            .cursor_pointer()
            .hover(move |st| st.bg(hover))
            .on_click(cx.listener(|this, _, _, cx| this.run(true, cx)))
            .child(ui::kiri::keycap(&p, t!("runDialog.keyCtrl")))
            .child(ui::kiri::keycap(&p, t!("runDialog.keyShift")))
            .child(ui::kiri::keycap(&p, t!("runDialog.keyEnter")))
            .child(
                div()
                    .pl(px(4.))
                    .text_size(px(ui::kiri::TEXT_CAPTION))
                    .text_color(muted)
                    .child(t!("runDialog.runAsAdmin")),
            );

        let footer = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(admin)
            .child(div().flex_1())
            .child(
                PillButton::new("run-browse")
                    .height(32.)
                    .label(t!("runDialog.browse"))
                    .on_click(cx.listener(|this, _, _, cx| this.browse(cx))),
            )
            .child(
                div().when(!has_text || busy, |d| d.opacity(0.5)).child(
                    PillButton::new("run-run")
                        .height(32.)
                        .active(true)
                        .label(t!("runDialog.run"))
                        .on_click(cx.listener(|this, e: &gpui::ClickEvent, _, cx| {
                            let m = e.modifiers();
                            this.run(m.control && m.shift, cx)
                        })),
                ),
            );

        let panel = glass::panel(&p, RADIUS)
            .relative()
            .top(px(dy))
            .opacity(t)
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(16.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(header)
            .child(field)
            .children(error)
            .children(suggestions)
            .child(footer);

        div()
            .id("run-root")
            .size_full()
            .font_family(ui::FONT)
            .text_color(p.text.hsla())
            .pt(px(PAD_TOP))
            .px(px(PAD_X))
            .pb(px(PAD_BOTTOM))
            .flex()
            .flex_col()
            .justify_end()
            .on_key_down(
                cx.listener(|this, e: &KeyDownEvent, window, cx| this.on_key_down(e, window, cx)),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.close(Close::ClickOutside, cx)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, _, cx| this.close(Close::ClickOutside, cx)),
            )
            .child(panel)
            .into_any_element()
    }
}
