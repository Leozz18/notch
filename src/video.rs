//! Player di YouTube in una finestra sopra le altre.
//!
//! Usa il motore di Edge già presente in Windows e il player ufficiale. Il motore
//! parte con il primo video e si chiude del tutto con la finestra.

use crate::gfx::Palette;
use crate::link::Video;
use crate::settings;
use std::cell::RefCell;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, Interface, PCWSTR, PWSTR, Result, w};

const PAGE: &str = include_str!("video.html");
/// Indirizzo riservato agli esempi: non esiste in rete, risponde solo il notch.
const HOST: &str = "notch.example";
const BAR: f32 = 36.0;
const CORNER: f32 = 18.0;
const MIN: f32 = 320.0;

struct Player {
    hwnd: HWND,
    video: Video,
    title: String,
    colors: String,
    scale: f32,
    /// Il mouse è sopra: la barra si vede.
    hover: bool,
    /// Posizione da ripristinare uscendo dallo schermo intero.
    full: Option<RECT>,
    control: Option<ICoreWebView2Controller>,
    grab: Option<Grab>,
    /// In cima allo schermo la barra non ci sta: quando si nasconde il video sale di tanto.
    lift: i32,
    /// Il video è già salito.
    raised: bool,
}

/// Spostamento o ridimensionamento in corso: mouse e finestra alla partenza.
#[derive(Clone, Copy)]
struct Grab {
    sizing: bool,
    mouse: POINT,
    x: i32,
    y: i32,
    w: i32,
}

thread_local! {
    static PLAYER: RefCell<Option<Player>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Player) -> R) -> Option<R> {
    PLAYER.with(|p| p.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn browse(url: &str) {
    if url.starts_with("https://") || url.starts_with("http://") {
        unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(url), None, None, SW_SHOWNORMAL) };
    }
}

/// Altezza della finestra per una data larghezza: video 16:9 più la barra.
fn height(w: i32, scale: f32) -> i32 {
    (w as f32 * 9.0 / 16.0 + BAR * scale).round() as i32
}

fn address(v: &Video, colors: &str) -> String {
    format!("https://{HOST}/video.html?v={}&t={}&l={}&{colors}", v.id, v.start, crate::lang::now())
}

/// Taglia gli angoli e, a mouse lontano, toglie la barra senza spostare il video.
fn shape(hwnd: HWND, scale: f32, hover: bool, full: bool) {
    unsafe {
        let mut r = RECT::default();
        let _ = GetClientRect(hwnd, &mut r);
        let rgn = if full {
            None
        } else {
            let top = if hover { 0 } else { (BAR * scale).round() as i32 };
            let c = (CORNER * 2.0 * scale) as i32;
            Some(CreateRoundRectRgn(0, top, r.right + 1, r.bottom + 1, c, c))
        };
        SetWindowRgn(hwnd, rgn, true);
    }
}

fn reshape() {
    if let Some((h, k, hover, full)) = with(|p| (p.hwnd, p.scale, p.hover, p.full.is_some())) {
        shape(h, k, hover, full);
    }
}

fn window(hwnd: HWND) -> RECT {
    let mut r = RECT::default();
    let _ = unsafe { GetWindowRect(hwnd, &mut r) };
    r
}

/// Lo schermo più vicino a un punto.
fn screen(p: POINT) -> RECT {
    let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = unsafe { GetMonitorInfoW(MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST), &mut mi) };
    mi.rcMonitor
}

/// Libero ovunque, anche in parte fuori: resta solo sempre un pezzo di barra da afferrare.
fn reachable(x: i32, y: i32, w: i32, s: RECT, scale: f32) -> (i32, i32) {
    let (hold, bar) = ((90.0 * scale) as i32, (BAR * scale).round() as i32);
    (x.clamp(s.left - w + hold, s.right - hold), y.clamp(s.top, s.bottom - bar))
}

/// "x,y" se indicato, altrimenti dove si trova il mouse.
fn mouse(arg: &str) -> POINT {
    if let Some((x, y)) = arg.split_once(',').and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?))) {
        return POINT { x, y };
    }
    let mut p = POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    p
}

fn follow(hwnd: HWND, p: POINT) {
    let Some((g, k)) = with(|v| v.grab.map(|g| (g, v.scale))).flatten() else { return };
    let (dx, dy, s) = (p.x - g.mouse.x, p.y - g.mouse.y, screen(p));
    let (x, y, w) = if g.sizing {
        (g.x, g.y, (g.w + dx).clamp((MIN * k) as i32, s.right - s.left))
    } else {
        let (x, y) = reachable(g.x + dx, g.y + dy, g.w, s, k);
        (x, y, g.w)
    };
    let flags = SWP_NOZORDER | SWP_NOACTIVATE | if g.sizing { SWP_NOMOVE } else { SWP_NOSIZE };
    let _ = unsafe { SetWindowPos(hwnd, None, x, y, w, height(w, k), flags) };
}

/// Alza o riabbassa il video appoggiato al bordo alto, al comparire della barra.
fn nudge(hwnd: HWND, hover: bool) {
    let step = |p: &mut Player| {
        let turn = p.raised == hover && p.full.is_none();
        p.raised ^= turn;
        if turn { p.lift } else { 0 }
    };
    let Some(by) = with(step) else { return };
    if by != 0 {
        let r = window(hwnd);
        let y = if hover { r.top + by } else { r.top - by };
        let _ = unsafe { SetWindowPos(hwnd, None, r.left, y, 0, 0, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSIZE) };
    }
}

fn message(text: &str) {
    let Some(hwnd) = with(|p| p.hwnd) else { return };
    let (cmd, arg) = text.split_once(':').unwrap_or((text, ""));
    unsafe {
        match cmd {
            "drag" | "size" => {
                let (r, sizing) = (window(hwnd), cmd == "size");
                let g = Grab { sizing, mouse: mouse(arg), x: r.left, y: r.top, w: r.right - r.left };
                with(|p| p.grab = p.full.is_none().then_some(g));
            }
            "move" => follow(hwnd, mouse(arg)),
            "drop" => {
                follow(hwnd, mouse(arg));
                let r = window(hwnd);
                let top = screen(POINT { x: (r.left + r.right) / 2, y: r.top }).top;
                with(|p| {
                    if p.grab.take().is_some_and(|g| !g.sizing) {
                        let near = r.top - top < (12.0 * p.scale) as i32;
                        p.raised = false;
                        p.lift = if near { r.top - top + (BAR * p.scale).round() as i32 } else { 0 };
                    }
                });
                remember(hwnd);
            }
            "alpha" => {
                let a = arg.parse::<u32>().unwrap_or(100).clamp(30, 100);
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), (a * 255 / 100) as u8, LWA_ALPHA);
            }
            "pin" => {
                let z = if arg == "1" { HWND_TOPMOST } else { HWND_NOTOPMOST };
                let _ = SetWindowPos(hwnd, Some(z), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
            "hover" => {
                nudge(hwnd, arg == "1");
                with(|p| p.hover = arg == "1");
                reshape();
            }
            "title" => {
                let t: String = arg.chars().take(200).collect();
                let _ = SetWindowTextW(hwnd, &HSTRING::from(t.as_str()));
                with(|p| p.title = t);
            }
            "mini" => {
                let _ = ShowWindow(hwnd, SW_HIDE);
                crate::video_reduced(with(|p| p.title.clone()));
            }
            "close" => _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)),
            // L'autore vieta la riproduzione fuori da YouTube, o la rete non risponde.
            "error" => fail(crate::lang::tr(["Aperto nel browser", "Opened in the browser"])),
            _ => {}
        }
    }
}

/// Se qui non si può vedere, il video si apre comunque: nel browser.
fn fail(why: &str) {
    if let Some((h, url)) = with(|p| (p.hwnd, p.video.url())) {
        unsafe {
            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        browse(&url);
        crate::notice(why);
    }
}

fn text(read: impl FnOnce(*mut PWSTR) -> Result<()>) -> String {
    let mut p = PWSTR::null();
    if read(&mut p).is_ok() { take_pwstr(p) } else { String::new() }
}

fn start_engine(hwnd: HWND) -> Result<()> {
    let data = settings::dir().join("video");
    let page = data.join("pagina");
    std::fs::create_dir_all(&page)?;
    std::fs::write(page.join("video.html"), PAGE)?;
    let options = CoreWebView2EnvironmentOptions::default();
    unsafe { options.set_additional_browser_arguments("--autoplay-policy=no-user-gesture-required".into()) };
    let options: ICoreWebView2EnvironmentOptions = options.into();
    let ready = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |err, env| {
        let made = err.and_then(|_| {
            let env = env.ok_or(windows::core::Error::from(E_POINTER))?;
            let page = page.clone();
            let ready = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |err, control| {
                let done = err.and_then(|_| {
                    let c = control.ok_or(windows::core::Error::from(E_POINTER))?;
                    attach(hwnd, c, &HSTRING::from(page.as_path()))
                });
                if done.is_err() {
                    fail(crate::lang::tr(["Aperto nel browser", "Opened in the browser"]));
                }
                Ok(())
            }));
            unsafe { env.CreateCoreWebView2Controller(hwnd, &ready) }
        });
        if made.is_err() {
            fail(crate::lang::tr(["Aperto nel browser", "Opened in the browser"]));
        }
        Ok(())
    }));
    unsafe {
        CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &HSTRING::from(data.as_path()), &options, &ready)
    }
}

fn attach(hwnd: HWND, control: ICoreWebView2Controller, page: &HSTRING) -> Result<()> {
    // La finestra può essere stata chiusa mentre il motore partiva.
    let Some(url) = with(|p| (p.hwnd == hwnd).then(|| address(&p.video, &p.colors))).flatten() else {
        return unsafe { control.Close() };
    };
    unsafe {
        let mut r = RECT::default();
        GetClientRect(hwnd, &mut r)?;
        control.SetBounds(r)?;
        let web = control.CoreWebView2()?;
        let s = web.Settings()?;
        s.SetAreDevToolsEnabled(false)?;
        s.SetAreDefaultContextMenusEnabled(false)?;
        s.SetIsStatusBarEnabled(false)?;
        web.cast::<ICoreWebView2_3>()?.SetVirtualHostNameToFolderMapping(
            &HSTRING::from(HOST),
            page,
            COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_DENY,
        )?;
        let mut token = 0;
        web.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new(|_, args| {
                if let Some(a) = args {
                    message(&text(|p| a.TryGetWebMessageAsString(p)));
                }
                Ok(())
            })),
            &mut token,
        )?;
        // Questa finestra mostra solo la nostra pagina: ogni altro link va al browser.
        web.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(|_, args| {
                if let Some(a) = args
                    && !text(|p| a.Uri(p)).starts_with(&format!("https://{HOST}/"))
                {
                    a.SetCancel(true)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
        web.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(|_, args| {
                if let Some(a) = args {
                    a.SetHandled(true)?;
                    browse(&text(|p| a.Uri(p)));
                }
                Ok(())
            })),
            &mut token,
        )?;
        web.add_ContainsFullScreenElementChanged(
            &ContainsFullScreenElementChangedEventHandler::create(Box::new(|web, _| {
                if let Some(w) = web {
                    let mut on = windows::core::BOOL(0);
                    w.ContainsFullScreenElement(&mut on)?;
                    fullscreen(on.as_bool());
                }
                Ok(())
            })),
            &mut token,
        )?;
        web.add_ProcessFailed(
            &ProcessFailedEventHandler::create(Box::new(|_, args| {
                let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                if let Some(a) = args {
                    a.ProcessFailedKind(&mut kind)?;
                }
                if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED
                    || kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED
                {
                    fail(crate::lang::tr(["Aperto nel browser", "Opened in the browser"]));
                }
                Ok(())
            })),
            &mut token,
        )?;
        web.Navigate(&HSTRING::from(url))?;
    }
    with(|p| p.control = Some(control));
    Ok(())
}

fn fullscreen(on: bool) {
    let Some((hwnd, old)) = with(|p| (p.hwnd, p.full)) else { return };
    unsafe {
        let r = if on {
            let mut r = RECT::default();
            let _ = GetWindowRect(hwnd, &mut r);
            with(|p| p.full = Some(old.unwrap_or(r)));
            let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi);
            mi.rcMonitor
        } else {
            with(|p| p.full = None);
            let Some(r) = old else { return };
            r
        };
        let flags = SWP_NOZORDER | SWP_NOACTIVATE;
        let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, flags);
    }
    reshape();
}

/// Ricorda dove e quanto grande l'utente vuole il video.
fn remember(hwnd: HWND) {
    if with(|p| p.full.is_none()) == Some(true) {
        let mut r = RECT::default();
        if unsafe { GetWindowRect(hwnd, &mut r) }.is_ok() {
            crate::video_moved([r.left, r.top, r.right - r.left]);
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            // Bordo ridimensionabile ma invisibile: la pagina occupa tutto.
            WM_NCCALCSIZE if wp.0 != 0 => return LRESULT(0),
            WM_SIZING => {
                let r = &mut *(lp.0 as *mut RECT);
                let k = with(|p| p.scale).unwrap_or(1.0);
                let w = (r.right - r.left).max((MIN * k) as i32);
                r.right = r.left + w;
                r.bottom = r.top + height(w, k);
                return LRESULT(1);
            }
            WM_SIZE => {
                let mut r = RECT::default();
                let _ = GetClientRect(hwnd, &mut r);
                if let Some(c) = with(|p| p.control.clone()).flatten() {
                    let _ = c.SetBounds(r);
                }
                reshape();
            }
            WM_MOVE => {
                if let Some(c) = with(|p| p.control.clone()).flatten() {
                    let _ = c.NotifyParentWindowPositionChanged();
                }
            }
            WM_SETFOCUS => {
                if let Some(c) = with(|p| p.control.clone()).flatten() {
                    let _ = c.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
                }
            }
            WM_ENTERSIZEMOVE => crate::modal(true),
            WM_EXITSIZEMOVE => {
                crate::modal(false);
                remember(hwnd);
            }
            WM_DPICHANGED => {
                let r = *(lp.0 as *const RECT);
                let k = (wp.0 & 0xFFFF) as f32 / 96.0;
                with(|p| {
                    // Su uno schermo con altro ingrandimento la presa resta nello stesso punto.
                    if let Some(g) = &mut p.grab {
                        g.mouse = mouse("");
                        (g.x, g.y, g.w) = (r.left, r.top, r.right - r.left);
                    }
                    p.scale = k;
                });
                let w = r.right - r.left;
                let _ = SetWindowPos(hwnd, None, r.left, r.top, w, height(w, k), SWP_NOZORDER | SWP_NOACTIVATE);
            }
            WM_DESTROY => {
                let old = PLAYER.with(|p| p.try_borrow_mut().ok().and_then(|mut p| p.take()));
                if let Some(c) = old.and_then(|p| p.control) {
                    let _ = c.Close();
                }
                crate::video_reduced(None);
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
    LRESULT(0)
}

pub fn show() {
    if let Some(h) = with(|p| p.hwnd) {
        unsafe {
            let _ = ShowWindow(h, SW_SHOW);
        }
        crate::video_reduced(None);
    }
}

pub fn close() {
    if let Some(h) = with(|p| p.hwnd) {
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
}

pub fn open(video: Video, saved: Option<[i32; 3]>, colors: Palette) {
    let hex = |c: crate::gfx::Color| c.print();
    let colors = format!(
        "bg={}&fg={}&sf={}&ac={}",
        hex(colors.bg),
        hex(colors.fg),
        hex(colors.raised),
        hex(colors.accent)
    );
    // Una finestra sola: un nuovo link sostituisce il video che si stava guardando.
    let running = with(|p| {
        p.video = video.clone();
        p.colors = colors.clone();
        p.title = "Video".into();
        (p.control.clone(), address(&p.video, &p.colors))
    });
    if let Some((control, url)) = running {
        if let Some(c) = control {
            let _ = unsafe { c.CoreWebView2().and_then(|w| w.Navigate(&HSTRING::from(url))) };
        }
        return show();
    }
    if create(video.clone(), saved, colors).is_err() {
        close();
        browse(&video.url());
        crate::notice(crate::lang::tr(["Aperto nel browser", "Opened in the browser"]));
    }
}

fn create(video: Video, saved: Option<[i32; 3]>, colors: String) -> Result<()> {
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            lpszClassName: w!("NotchVideo"),
            ..Default::default()
        };
        RegisterClassW(&class);
        // Ripete l'ultima posizione, se quello schermo c'è ancora.
        let monitor = saved
            .map(|[x, y, w]| RECT { left: x, top: y, right: x + w, bottom: y + w / 2 })
            .map(|r| MonitorFromRect(&r, MONITOR_DEFAULTTONULL))
            .filter(|m| !m.is_invalid());
        let place = saved.filter(|_| monitor.is_some());
        let monitor = monitor.unwrap_or_else(|| MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY));
        let (mut dx, mut dy) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let scale = dx as f32 / 96.0;
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(monitor, &mut mi);
        let a = mi.rcWork;
        let widest = a.right - a.left;
        let w = place.map_or((480.0 * scale) as i32, |p| p[2]).clamp((MIN * scale) as i32, widest);
        let h = height(w, scale);
        let gap = (24.0 * scale) as i32;
        let (x, y) = place.map_or((a.right - w - gap, a.bottom - h - gap), |p| (p[0], p[1]));
        // Mai fuori portata: la barra deve restare raggiungibile.
        let x = x.clamp(a.left - w / 2, a.right - w / 2);
        let y = y.clamp(a.top, (a.bottom - h / 2).max(a.top));
        let hwnd = CreateWindowExW(
            WS_EX_APPWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED,
            class.lpszClassName,
            w!("Video"),
            WS_POPUP | WS_THICKFRAME | WS_CLIPCHILDREN,
            x,
            y,
            w,
            h,
            None,
            None,
            Some(instance),
            None,
        )?;
        SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)?;
        PLAYER.with(|p| {
            *p.borrow_mut() = Some(Player {
                hwnd,
                video,
                title: "Video".into(),
                colors,
                scale,
                hover: true,
                full: None,
                control: None,
                grab: None,
                lift: 0,
                raised: false,
            })
        });
        SetWindowPos(hwnd, None, x, y, w, h, SWP_FRAMECHANGED | SWP_NOZORDER | SWP_NOACTIVATE)?;
        reshape();
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        start_engine(hwnd)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn si_sposta_ovunque_ma_resta_raggiungibile() {
        let s = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        for p in [(0, 0), (1320, 0), (0, 697), (1320, 697), (700, 400), (-200, 900)] {
            assert_eq!(reachable(p.0, p.1, 600, s, 1.25), p);
        }
        assert_eq!(reachable(-5000, -5000, 600, s, 1.25), (-488, 0));
        assert_eq!(reachable(5000, 5000, 600, s, 1.25), (1808, 1035));
        let left = RECT { left: -1920, right: 0, ..s };
        assert_eq!(reachable(-1500, 50, 600, left, 1.0), (-1500, 50));
    }

    #[test]
    fn proporzioni_e_indirizzo() {
        assert_eq!(height(480, 1.0), 306);
        assert_eq!(height(800, 1.25), 495);
        let v = Video { id: "jNQXAC9IVRw".into(), start: 5 };
        assert_eq!(address(&v, "bg=000000"), "https://notch.example/video.html?v=jNQXAC9IVRw&t=5&l=0&bg=000000");
    }
}
