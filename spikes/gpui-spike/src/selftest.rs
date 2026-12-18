//! Scripted checks. Runs on its own std thread, drives the UI through `Cmd`s and
//! inspects the result with Win32 (styles, rects, WindowFromPoint, screen pixels, SendInput).
use std::sync::atomic::Ordering::Relaxed;
use std::thread::sleep;
use std::time::{Duration, Instant};

use gpui::{App, Focusable, px, size};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::win;
use crate::*;

macro_rules! log {
    ($($t:tt)*) => {{ let s = format!($($t)*); println!("{s}"); }};
}

fn ui(
    tx: &async_channel::Sender<Cmd>,
    f: impl FnOnce(&mut App, &Handles) -> String + Send + 'static,
) -> String {
    let (rtx, rrx) = std::sync::mpsc::channel();
    tx.send_blocking((Box::new(f), rtx)).expect("ui channel");
    rrx.recv_timeout(Duration::from_secs(10))
        .unwrap_or_else(|_| "<ui timeout>".into())
}

fn ms(n: u64) {
    sleep(Duration::from_millis(n));
}

fn scale(h: HWND) -> f32 {
    win::dpi(h) as f32 / 96.0
}

/// Physical screen point for a logical offset inside a window.
fn pt(h: HWND, lx: f32, ly: f32) -> POINT {
    let r = win::client_rect_screen(h);
    let s = scale(h);
    POINT {
        x: r.left + (lx * s).round() as i32,
        y: r.top + (ly * s).round() as i32,
    }
}

fn pixel(p: POINT) -> (u8, u8, u8) {
    unsafe {
        // Copy one pixel from the composed desktop (CAPTUREBLT includes layered/DComp content).
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, 1, 1);
        let old = SelectObject(mem, bmp.into());
        let _ = BitBlt(
            mem,
            0,
            0,
            1,
            1,
            Some(screen),
            p.x,
            p.y,
            SRCCOPY | CAPTUREBLT,
        );
        let c = GetPixel(mem, 0, 0);
        SelectObject(mem, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        (
            (c.0 & 0xff) as u8,
            ((c.0 >> 8) & 0xff) as u8,
            ((c.0 >> 16) & 0xff) as u8,
        )
    }
}

fn window_at(p: POINT) -> HWND {
    unsafe { GetAncestor(WindowFromPoint(p), GA_ROOT) }
}

fn name_of(h: HWND) -> String {
    for (n, raw) in win::named() {
        if raw == h.0 as isize {
            return n.to_string();
        }
    }
    if h.0.is_null() {
        "<null>".into()
    } else {
        format!("foreign 0x{:X}", h.0 as usize)
    }
}

fn ours(h: HWND) -> bool {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid == unsafe { GetCurrentProcessId() }
}

fn raise(h: HWND) {
    unsafe {
        let _ = SetWindowPos(
            h,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

/// Is `a` above `b` in z-order?
fn above(a: HWND, b: HWND) -> bool {
    let mut cur = unsafe { GetWindow(b, GW_HWNDPREV) }.unwrap_or_default();
    while !cur.0.is_null() {
        if cur == a {
            return true;
        }
        cur = unsafe { GetWindow(cur, GW_HWNDPREV) }.unwrap_or_default();
    }
    false
}

fn fg() -> HWND {
    unsafe { GetForegroundWindow() }
}

/// Clicks at a physical point, but only if the top-level window hit there is one of ours.
/// Restores the cursor afterwards. `expect_through` allows a click that should land on `target`.
fn click(p: POINT) -> bool {
    let hit = window_at(p);
    if !ours(hit) {
        log!(
            "    ! refusing to click at {:?}: window there is {}",
            (p.x, p.y),
            name_of(hit)
        );
        return false;
    }
    unsafe {
        let mut old = POINT::default();
        let _ = GetCursorPos(&mut old);
        let _ = SetCursorPos(p.x, p.y);
        ms(60);
        let mk = |flags| INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dwFlags: flags,
                    ..Default::default()
                },
            },
        };
        let mut now = POINT::default();
        let _ = GetCursorPos(&mut now);
        let lbtn = GetAsyncKeyState(VK_LBUTTON.0 as i32);
        let n = SendInput(
            &[mk(MOUSEEVENTF_LEFTDOWN), mk(MOUSEEVENTF_LEFTUP)],
            std::mem::size_of::<INPUT>() as i32,
        );
        let err = windows::Win32::Foundation::GetLastError();
        if win::LOG_MSGS.load(Relaxed) {
            log!(
                "    (click) at {:?} cursor now {:?} lbtn_state={lbtn:#x} SendInput={n} err={:?} hit={}",
                (p.x, p.y),
                (now.x, now.y),
                err,
                name_of(hit)
            );
        }
        ms(120);
        let _ = SetCursorPos(old.x, old.y);
    }
    true
}

fn key(vk: VIRTUAL_KEY, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

/// Types text with KEYEVENTF_UNICODE, but only while `guard` is the foreground window.
fn type_text(text: &str, guard: HWND) -> bool {
    for ch in text.encode_utf16() {
        if fg() != guard {
            log!("    ! foreground changed, stop typing");
            return false;
        }
        unsafe {
            SendInput(
                &[
                    key(VIRTUAL_KEY(0), ch, KEYEVENTF_UNICODE),
                    key(VIRTUAL_KEY(0), ch, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP),
                ],
                std::mem::size_of::<INPUT>() as i32,
            );
        }
        ms(40);
    }
    true
}

fn styles_line(name: &str) -> String {
    let h = win::hwnd(name);
    format!(
        "{name:6} style={} ex={} visible={} window={} client={} dpi={}",
        win::describe_style(win::style(h)),
        win::describe_ex(win::ex_style(h)),
        win::is_visible(h),
        win::fmt_rect(win::rect(h)),
        win::fmt_rect(win::client_rect_screen(h)),
        win::dpi(h)
    )
}

/// Same rules the shell uses: a visible, unowned window without WS_EX_TOOLWINDOW (or with
/// WS_EX_APPWINDOW) gets a taskbar button and an Alt+Tab entry.
fn taskbar_eligible(h: HWND) -> bool {
    let ex = win::ex_style(h);
    let owner = unsafe { GetWindow(h, GW_OWNER) }.unwrap_or_default();
    win::is_visible(h)
        && (ex & WS_EX_APPWINDOW.0 != 0 || (owner.0.is_null() && ex & WS_EX_TOOLWINDOW.0 == 0))
}

fn paints_between(a: Instant, b: Instant) -> Vec<Instant> {
    NOTCH_PAINTS
        .lock()
        .unwrap()
        .iter()
        .copied()
        .filter(|t| *t >= a && *t <= b)
        .collect()
}

fn frame_stats(frames: &[Instant]) -> String {
    if frames.len() < 2 {
        return format!("{} frames", frames.len());
    }
    let gaps: Vec<f64> = frames
        .windows(2)
        .map(|w| (w[1] - w[0]).as_secs_f64() * 1000.0)
        .collect();
    let span = (*frames.last().unwrap() - frames[0]).as_secs_f64();
    let max = gaps.iter().cloned().fold(0.0, f64::max);
    let avg = gaps.iter().sum::<f64>() / gaps.len() as f64;
    format!(
        "{} frames over {:.0} ms => {:.1} fps (avg gap {:.1} ms, max gap {:.1} ms)",
        frames.len(),
        span * 1000.0,
        (frames.len() - 1) as f64 / span,
        avg,
        max
    )
}

fn close(a: (u8, u8, u8), b: (u8, u8, u8), tol: i32) -> bool {
    (a.0 as i32 - b.0 as i32).abs() <= tol
        && (a.1 as i32 - b.1 as i32).abs() <= tol
        && (a.2 as i32 - b.2 as i32).abs() <= tol
}

pub fn run(tx: async_channel::Sender<Cmd>) {
    ms(2500);
    log!("=== GPUI SPIKE SELFTEST ===");
    log!(
        "[setup] UI thread DPI: {}",
        ui(&tx, |_, _| win::thread_dpi_awareness())
    );
    log!(
        "[setup] selftest thread DPI: {}",
        win::thread_dpi_awareness()
    );

    // ---- 9. displays as GPUI sees them vs Win32 -------------------------------------
    log!(
        "{}",
        ui(&tx, |cx, h| {
            let mut s = String::from("[displays] gpui cx.displays():\n");
            for d in cx.displays() {
                s += &format!(
                    "    id={:?} bounds={:?} visible={:?}\n",
                    d.id(),
                    d.bounds(),
                    d.visible_bounds()
                );
            }
            let _ = h.notch.update(cx, |_, w, cx| {
                s += &format!(
                    "    notch: gpui bounds={:?} scale_factor={} display={:?}\n",
                    w.bounds(),
                    w.scale_factor(),
                    w.display(cx).map(|d| d.id())
                );
            });
            s
        })
    );
    for m in win::monitors() {
        log!(
            "    win32 monitor rect={} work={} dpi={} primary={}",
            win::fmt_rect(m.rect),
            win::fmt_rect(m.work),
            m.dpi,
            m.primary
        );
    }

    // ---- 2/3/4. windows + styles --------------------------------------------------------
    log!("[styles] after setup (notch/dock got WS_EX_NOACTIVATE via SetWindowLongPtrW):");
    for n in ["notch", "dock", "start", "target"] {
        log!("    {}", styles_line(n));
        log!(
            "           taskbar/alt-tab eligible: {}",
            taskbar_eligible(win::hwnd(n))
        );
    }
    let initial_ex: Vec<(&str, u32)> = ["notch", "dock", "start"]
        .iter()
        .map(|n| (*n, win::ex_style(win::hwnd(n))))
        .collect();

    // ---- 8. background thread + keyboard hook ------------------------------------------
    log!(
        "[threads] tick sent={} rendered={}",
        TICK_SENT.load(Relaxed),
        TICK_RENDERED.load(Relaxed)
    );
    let (hb, kb) = (win::HOOK_EVENTS.load(Relaxed), KEYS_RENDERED.load(Relaxed));
    for _ in 0..3 {
        unsafe {
            SendInput(
                &[
                    key(VK_F24, 0, KEYBD_EVENT_FLAGS(0)),
                    key(VK_F24, 0, KEYEVENTF_KEYUP),
                ],
                std::mem::size_of::<INPUT>() as i32,
            );
        }
        ms(50);
    }
    ms(400);
    log!(
        "[threads] WH_KEYBOARD_LL: 3x F24 injected -> hook events +{} (last vk=0x{:X}), notch rendered key count +{}",
        win::HOOK_EVENTS.load(Relaxed) - hb,
        win::HOOK_LAST_VK.load(Relaxed),
        KEYS_RENDERED.load(Relaxed) - kb
    );
    log!(
        "[threads] tick sent={} rendered={}",
        TICK_SENT.load(Relaxed),
        TICK_RENDERED.load(Relaxed)
    );

    // ---- 7. animation frame rate + idle frames ----------------------------------------
    let t0 = Instant::now();
    ms(1500);
    let idle = paints_between(t0, Instant::now());
    log!(
        "[anim] idle notch paints in 1.5 s (only the 500 ms tick should repaint): {}",
        idle.len()
    );
    for expand in [true, false] {
        ui(&tx, move |cx, h| {
            let _ = h.notch.update(cx, |n, _, cx| {
                n.expanded = expand;
                cx.notify();
            });
            String::new()
        });
        let a = Instant::now();
        ms(900);
        log!(
            "[anim] spring expand={expand}: {}",
            frame_stats(&paints_between(a, Instant::now()))
        );
    }
    log!(
        "[anim] notch rect after animations (window itself stays fixed): {}",
        win::fmt_rect(win::rect(win::hwnd("notch")))
    );

    // ---- 7. image rendering (magenta PNG in the dock) ---------------------------------
    let dock = win::hwnd("dock");
    let img_px = pixel(pt(dock, 44., 36.));
    log!(
        "[image] pixel at dock PNG centre = {img_px:?} (expect (255,0,255)) -> {}",
        if close(img_px, (255, 0, 255), 3) {
            "PASS"
        } else {
            "FAIL"
        }
    );

    // ---- 3/4. transparency + click-through over an opaque target window ---------------
    let notch = win::hwnd("notch");
    let target = win::hwnd("target");
    let notch_home = win::rect(notch);
    {
        // Move the notch away from the real screen top: the installed Bloom (running on this
        // machine) owns that area and eats synthetic clicks there.
        win::place(
            notch,
            300,
            300,
            notch_home.right - notch_home.left,
            notch_home.bottom - notch_home.top,
        );
        ms(200);
        let nr = win::rect(notch);
        let m = 40;
        win::place(
            target,
            nr.left - m,
            nr.top.max(0),
            (nr.right - nr.left) + 2 * m,
            (nr.bottom - nr.top) + m,
        );
        win::show(target, true, false);
        unsafe {
            let _ = SetWindowPos(
                notch,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        ms(500);
    }
    let panel_x0 = (NOTCH_W - NOTCH_COLLAPSED.0) / 2.;
    let p_clear = pt(notch, 20., 100.); // transparent area of the notch window
    let p_panel = pt(notch, NOTCH_W / 2., NOTCH_PANEL_TOP + 30.); // inside panel, below text
    let p_corner = pt(
        notch,
        panel_x0 + 1.5,
        NOTCH_PANEL_TOP + NOTCH_COLLAPSED.1 - 1.5,
    ); // outside rounded corner
    let blue = (0x22, 0x66, 0xcc);
    let expected_blend = (
        (0.6 * 16.0 + 0.4 * 0x22 as f32) as u8,
        (0.6 * 16.0 + 0.4 * 0x66 as f32) as u8,
        (0.6 * 16.0 + 0.4 * 0xcc as f32) as u8,
    );
    let (c_clear, c_panel, c_corner) = (pixel(p_clear), pixel(p_panel), pixel(p_corner));
    log!("[transparency] target window (opaque {blue:?}) placed under the notch");
    log!(
        "    pixel clear area  = {c_clear:?} -> {}",
        if close(c_clear, blue, 3) {
            "PASS (target shows through)"
        } else {
            "FAIL"
        }
    );
    log!(
        "    pixel round corner= {c_corner:?} -> {}",
        if close(c_corner, blue, 12) {
            "PASS (corner is clipped/antialiased)"
        } else {
            "CHECK"
        }
    );
    log!(
        "    pixel panel       = {c_panel:?} expected ~{expected_blend:?} (60% #101010 over blue) -> {}",
        if close(c_panel, expected_blend, 6) {
            "PASS (translucent blend)"
        } else {
            "CHECK"
        }
    );
    win::show(notch, false, false);
    ms(300);
    log!(
        "    notch hidden: panel pixel = {:?} (should be target blue)",
        pixel(p_panel)
    );
    win::show(notch, true, false);
    ms(400);

    let wfp = |label: &str| {
        log!(
            "    [{label}] WindowFromPoint clear={} panel={}",
            name_of(window_at(p_clear)),
            name_of(window_at(p_panel))
        );
    };
    log!("[click-through]");
    win::LOG_MSGS.store(true, Relaxed);
    wfp("no extra styles");

    // (a) SetWindowRgn: clip window to the panel's rounded rect.
    unsafe {
        let s = scale(notch);
        let x0 = (panel_x0 * s) as i32;
        let y0 = (NOTCH_PANEL_TOP * s) as i32;
        let rgn = CreateRoundRectRgn(
            x0,
            y0,
            x0 + (NOTCH_COLLAPSED.0 * s) as i32 + 1,
            y0 + (NOTCH_COLLAPSED.1 * s) as i32 + 1,
            (32. * s) as i32,
            (32. * s) as i32,
        );
        SetWindowRgn(notch, Some(rgn), true);
    }
    ms(400);
    wfp("SetWindowRgn(panel)");
    log!(
        "    panel pixel with region = {:?} (rendering intact if ~{expected_blend:?})",
        pixel(p_panel)
    );
    let (tc, nc) = (TARGET_CLICKS.load(Relaxed), NOTCH_CLICKS.load(Relaxed));
    click(p_clear);
    ms(300);
    log!(
        "    real click on clear area: target +{} notch +{} (notch above target: {})",
        TARGET_CLICKS.load(Relaxed) - tc,
        NOTCH_CLICKS.load(Relaxed) - nc,
        above(notch, target)
    );
    raise(notch);
    ms(200);
    let (tc, nc) = (TARGET_CLICKS.load(Relaxed), NOTCH_CLICKS.load(Relaxed));
    click(p_panel);
    ms(300);
    log!(
        "    real click on panel: target +{} notch +{}",
        TARGET_CLICKS.load(Relaxed) - tc,
        NOTCH_CLICKS.load(Relaxed) - nc
    );
    raise(notch);
    ms(200);
    unsafe {
        SetWindowRgn(notch, None, true);
    }
    ms(300);

    // (b) WS_EX_TRANSPARENT only.
    win::set_ex_style(notch, WS_EX_TRANSPARENT, Default::default());
    ms(300);
    wfp("WS_EX_TRANSPARENT only");
    let (tc, nc) = (TARGET_CLICKS.load(Relaxed), NOTCH_CLICKS.load(Relaxed));
    click(p_panel);
    ms(300);
    log!(
        "    real click on panel: target +{} notch +{}",
        TARGET_CLICKS.load(Relaxed) - tc,
        NOTCH_CLICKS.load(Relaxed) - nc
    );
    raise(notch);
    ms(200);
    log!(
        "    panel pixel = {:?}, clear pixel = {:?}",
        pixel(p_panel),
        pixel(p_clear)
    );
    // (c) WS_EX_LAYERED | WS_EX_TRANSPARENT (full click-through).
    win::set_ex_style(notch, WS_EX_LAYERED | WS_EX_TRANSPARENT, Default::default());
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::SetLayeredWindowAttributes(
            notch,
            COLORREF(0),
            255,
            LWA_ALPHA,
        );
    }
    ms(500);
    wfp("WS_EX_LAYERED|WS_EX_TRANSPARENT");
    log!(
        "    panel pixel while layered = {:?} (rendering intact if ~{expected_blend:?}); clear pixel = {:?}; notch above target: {}",
        pixel(p_panel),
        pixel(p_clear),
        above(notch, target)
    );
    let (tc, nc) = (TARGET_CLICKS.load(Relaxed), NOTCH_CLICKS.load(Relaxed));
    click(p_panel);
    ms(300);
    log!(
        "    real click on panel: target +{} notch +{}",
        TARGET_CLICKS.load(Relaxed) - tc,
        NOTCH_CLICKS.load(Relaxed) - nc
    );
    // Let GPUI repaint while the styles are on, then confirm it did not strip them.
    ui(&tx, |cx, h| {
        let _ = h.notch.update(cx, |_, _, cx| cx.notify());
        String::new()
    });
    ms(1200);
    log!(
        "    exstyle after 1.2 s of GPUI repaints: {}",
        win::describe_ex(win::ex_style(notch))
    );
    win::set_ex_style(notch, Default::default(), WS_EX_LAYERED | WS_EX_TRANSPARENT);
    ms(500);
    wfp("styles removed");
    log!(
        "    panel pixel after removing layered = {:?}; clear = {:?}; notch above target: {}; notch visible={}",
        pixel(p_panel),
        pixel(p_clear),
        above(notch, target),
        win::is_visible(notch)
    );
    let (tc, nc) = (TARGET_CLICKS.load(Relaxed), NOTCH_CLICKS.load(Relaxed));
    click(p_panel);
    ms(300);
    log!(
        "    real click on panel after restoring: target +{} notch +{}",
        TARGET_CLICKS.load(Relaxed) - tc,
        NOTCH_CLICKS.load(Relaxed) - nc
    );
    win::LOG_MSGS.store(false, Relaxed);
    log!(
        "    target-only pixel (outside notch) = {:?}",
        pixel(POINT {
            x: win::rect(target).left + 5,
            y: win::rect(target).bottom - 5
        })
    );
    win::show(target, false, false);
    win::place(
        notch,
        notch_home.left,
        notch_home.top,
        notch_home.right - notch_home.left,
        notch_home.bottom - notch_home.top,
    );

    // ---- 5/6. Start menu: show + focus on demand + typing -------------------------------
    let start = win::hwnd("start");
    let prev_fg = fg();
    log!("[start] foreground before = {}", name_of(prev_fg));
    let r = ui(&tx, |cx, h| {
        let h_start = win::hwnd("start");
        // Hidden-at-creation windows keep CW_USEDEFAULT bounds until GPUI's activate()
        // applies the stored placement, so place it ourselves (physical px).
        if let Some(m) = win::monitors().into_iter().find(|m| m.primary) {
            let s = m.dpi as f32 / 96.0;
            let (w, hh) = ((START_W * s) as i32, (START_H * s) as i32);
            let x = m.rect.left + ((m.rect.right - m.rect.left) - w) / 2;
            let y = m.rect.top + ((m.rect.bottom - m.rect.top) - hh) / 2;
            win::place(h_start, x, y, w, hh);
        }
        win::show(h_start, true, true);
        let ok = unsafe { SetForegroundWindow(h_start) }.as_bool();
        let mut focused = false;
        let _ = h.start.update(cx, |view, window, cx| {
            // Not calling gpui's window.activate_window(): on a window created hidden it
            // re-applies the creation-time placement (overriding our SetWindowPos) and it
            // injects a synthetic ALT key press to win foreground rights.
            let fh = view.input.focus_handle(cx);
            window.focus(&fh, cx);
            focused = fh.is_focused(window);
        });
        format!("SetForegroundWindow={ok} gpui input focused={focused}")
    });
    ms(400);
    log!(
        "[start] show+focus: {r}; visible={} foreground={} window={} client={}",
        win::is_visible(start),
        name_of(fg()),
        win::fmt_rect(win::rect(start)),
        win::fmt_rect(win::client_rect_screen(start))
    );
    if fg() != start {
        log!("[start] not foreground (foreground lock) -> clicking the popup to activate it");
        click(pt(start, START_W / 2., START_H - 40.));
        ms(300);
        let r = ui(&tx, |cx, h| {
            let mut f = false;
            let _ = h.start.update(cx, |view, window, cx| {
                let fh = view.input.focus_handle(cx);
                window.focus(&fh, cx);
                f = fh.is_focused(window);
            });
            format!("gpui input focused={f}")
        });
        log!("[start] after click: foreground={} {r}", name_of(fg()));
    }
    log!(
        "[start] pixels: panel={:?} (expect ~#202020 at 90%) input box={:?} (expect ~#eeeeee/white) outside-rounded-corner={:?}",
        pixel(pt(start, START_W / 2., START_H - 40.)),
        pixel(pt(start, START_W / 2., 80.)),
        pixel(pt(start, 11., 11.))
    );
    if fg() == start {
        type_text("hola", start);
        ms(400);
        let content = ui(&tx, |cx, h| {
            h.start
                .update(cx, |view, _, cx| view.input.read(cx).content.to_string())
                .unwrap_or_default()
        });
        log!(
            "[text] typed 'hola' via SendInput(KEYEVENTF_UNICODE) -> input content = {content:?} -> {}",
            if content == "hola" { "PASS" } else { "FAIL" }
        );
    } else {
        log!("[text] skipped typing: popup is not foreground");
    }

    // ---- 4. WS_EX_NOACTIVATE on the dock -------------------------------------------------
    let dock_btn = pt(dock, 100., 36.);
    win::LOG_MSGS.store(true, Relaxed);
    for (label, force) in [
        ("WS_EX_NOACTIVATE only", false),
        (
            "WS_EX_NOACTIVATE + WM_MOUSEACTIVATE->MA_NOACTIVATE subclass",
            true,
        ),
    ] {
        if fg() != start {
            click(pt(start, START_W / 2., START_H - 40.));
            ms(300);
        }
        win::FORCE_MA_NOACTIVATE.store(force, Relaxed);
        let before = DOCK_CLICKS.load(Relaxed);
        let fg_before = name_of(fg());
        click(dock_btn);
        ms(400);
        log!(
            "[noactivate] {label}: fg before={fg_before} -> after dock click={} ; dock click delivered +{}",
            name_of(fg()),
            DOCK_CLICKS.load(Relaxed) - before
        );
    }
    let still = ui(&tx, |cx, h| {
        h.start
            .update(cx, |view, window, cx| {
                view.input.focus_handle(cx).is_focused(window).to_string()
            })
            .unwrap_or_default()
    });
    log!("[noactivate] start-menu input still focused in gpui after dock clicks: {still}");
    win::LOG_MSGS.store(false, Relaxed);

    let r = ui(&tx, |_, _| {
        win::show(win::hwnd("start"), false, false);
        String::new()
    });
    ms(200);
    log!(
        "[start] hidden{r}: visible={} foreground now={}",
        win::is_visible(start),
        name_of(fg())
    );

    // ---- 5. runtime hide/show/move/resize ---------------------------------------------
    win::show(dock, false, false);
    ms(200);
    let hidden = win::is_visible(dock);
    win::show(dock, true, false);
    ms(200);
    log!(
        "[runtime] dock hide -> visible={hidden}; show -> visible={}",
        win::is_visible(dock)
    );
    for (i, m) in win::monitors().iter().enumerate() {
        let (x, y, w, h) = dock_to_monitor_bottom(m);
        ms(400);
        let g = ui(&tx, |cx, h| {
            h.dock
                .update(cx, |_, w, cx| {
                    format!(
                        "gpui bounds={:?} scale={} display={:?}",
                        w.bounds(),
                        w.scale_factor(),
                        w.display(cx).map(|d| d.id())
                    )
                })
                .unwrap_or_default()
        });
        log!(
            "[dpi] monitor#{i} dpi={} target phys=({x},{y}) {w}x{h} -> GetWindowRect={} client={} GetDpiForWindow={} | {g}",
            m.dpi,
            win::fmt_rect(win::rect(dock)),
            win::fmt_rect(win::client_rect_screen(dock)),
            win::dpi(dock)
        );
    }
    if let Some(m) = win::monitors().iter().find(|m| m.primary) {
        dock_to_monitor_bottom(m);
    }
    let r = ui(&tx, |cx, h| {
        let _ = h
            .notch
            .update(cx, |_, w, _| w.resize(size(px(480.), px(140.))));
        String::new()
    });
    ms(400);
    log!(
        "[runtime] gpui window.resize(480x140 logical){r} -> notch GetWindowRect={} client={} (scale {})",
        win::fmt_rect(win::rect(notch)),
        win::fmt_rect(win::client_rect_screen(notch)),
        scale(notch)
    );
    ui(&tx, |cx, h| {
        let _ = h
            .notch
            .update(cx, |_, w, _| w.resize(size(px(NOTCH_W), px(NOTCH_H))));
        String::new()
    });
    ms(300);

    // ---- 4. style persistence ------------------------------------------------------------
    log!("[styles] after all runtime operations:");
    for (n, ex0) in initial_ex {
        let ex = win::ex_style(win::hwnd(n));
        log!(
            "    {n:6} initial={} now={} -> {}",
            win::describe_ex(ex0),
            win::describe_ex(ex),
            if ex == ex0 { "unchanged" } else { "CHANGED" }
        );
    }
    log!(
        "[threads] final tick sent={} rendered={} ; hook events total={}",
        TICK_SENT.load(Relaxed),
        TICK_RENDERED.load(Relaxed),
        win::HOOK_EVENTS.load(Relaxed)
    );
    log!("=== END ===");
    ui(&tx, |cx, _| {
        cx.quit();
        String::new()
    });
}
