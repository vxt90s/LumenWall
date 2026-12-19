use std::{
    ptr::null_mut,
    sync::atomic::{AtomicU32, Ordering},
};

use anyhow::{Context, Result, bail};
use lumenwall_shared::Display;
use windows::{
    Win32::{
        Foundation::{ERROR_ACCESS_DENIED, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::ClientToScreen,
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::*,
    },
    core::{BOOL, PCWSTR, w},
};

pub const WAKE: u32 = WM_APP + 7;
pub const REFRESH: u32 = WM_APP + 9;
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

const EVENTS_CLASS: PCWSTR = w!("LumenWallEvents");
const SURFACE_CLASS: PCWSTR = w!("LumenWallFrame");

unsafe extern "system" fn event_wnd(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if matches!(msg, WM_DISPLAYCHANGE | WM_SETTINGCHANGE | WM_DPICHANGED)
        || (msg == WM_POWERBROADCAST
            && matches!(
                wparam.0 as u32,
                PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND
            ))
        || msg == TASKBAR_CREATED.load(Ordering::Relaxed)
    {
        // SAFETY: This is a live message window.
        let _ = unsafe { PostMessageW(Some(hwnd), REFRESH, WPARAM(0), LPARAM(0)) };
    } else if msg == WM_QUERYENDSESSION {
        return LRESULT(1);
    } else if msg == WM_CLOSE || (msg == WM_ENDSESSION && wparam.0 != 0) {
        // SAFETY: Requests a clean daemon shutdown on Restart Manager / logoff.
        unsafe { PostQuitMessage(0) };
        return LRESULT(0);
    }
    // SAFETY: Forwards the original message data to Win32.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

unsafe extern "system" fn surface_wnd(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

pub struct Window(pub HWND);

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: The owning thread destroys this window.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

pub struct Events {
    pub window: Window,
}

impl Events {
    pub fn new() -> Result<Self> {
        // SAFETY: Registered classes and callbacks outlive these windows.
        unsafe {
            let module = GetModuleHandleW(None)?;
            let classes: [(PCWSTR, WNDPROC); 2] = [
                (EVENTS_CLASS, Some(event_wnd)),
                (SURFACE_CLASS, Some(surface_wnd)),
            ];
            for (name, proc) in classes {
                if RegisterClassW(&WNDCLASSW {
                    hInstance: module.into(),
                    lpfnWndProc: proc,
                    lpszClassName: name,
                    ..Default::default()
                }) == 0
                {
                    bail!(
                        "Register LumenWall window class: {}",
                        windows::core::Error::from_win32()
                    );
                }
            }
            TASKBAR_CREATED.store(
                RegisterWindowMessageW(w!("TaskbarCreated")),
                Ordering::Relaxed,
            );
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                EVENTS_CLASS,
                w!("LumenWall events"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(module.into()),
                None,
            )?;
            Ok(Self {
                window: Window(hwnd),
            })
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl From<&Display> for Bounds {
    fn from(d: &Display) -> Self {
        Self {
            x: d.x,
            y: d.y,
            width: d.width,
            height: d.height,
        }
    }
}

pub fn span(displays: &[Display]) -> Option<Bounds> {
    let x = displays.iter().map(|d| d.x).min()?;
    let y = displays.iter().map(|d| d.y).min()?;
    let right = displays
        .iter()
        .map(|d| d.x.saturating_add(d.width as i32))
        .max()?;
    let bottom = displays
        .iter()
        .map(|d| d.y.saturating_add(d.height as i32))
        .max()?;
    let width = u32::try_from(right.checked_sub(x)?)
        .ok()
        .filter(|&w| w > 0)?;
    let height = u32::try_from(bottom.checked_sub(y)?)
        .ok()
        .filter(|&h| h > 0)?;
    Some(Bounds {
        x,
        y,
        width,
        height,
    })
}

/// Where the wallpaper surface is parented inside the desktop.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DesktopSlot {
    /// Classic Explorer layout (Windows 10, Windows 11 up to 23H2):
    /// a top-level WorkerW behind the desktop icons.
    WorkerW(HWND),
    /// Raised desktop layout (Windows 11 24H2+, build 26100/26200+):
    /// Progman hosts the icon layer, so the wallpaper becomes a Progman
    /// child slotted directly below SHELLDLL_DefView.
    Raised(HWND),
}

impl DesktopSlot {
    pub fn hwnd(self) -> HWND {
        match self {
            Self::WorkerW(hwnd) | Self::Raised(hwnd) => hwnd,
        }
    }
}

unsafe fn usable_worker(hwnd: HWND) -> bool {
    // SAFETY: Read-only window state and client rect query.
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() || !IsWindowVisible(hwnd).as_bool() {
            return false;
        }
        let mut rect = RECT::default();
        GetClientRect(hwnd, &mut rect).is_ok() && rect.right > rect.left && rect.bottom > rect.top
    }
}

pub fn desktop_slot() -> Result<DesktopSlot> {
    unsafe extern "system" fn scan(window: HWND, param: LPARAM) -> BOOL {
        // SAFETY: EnumWindows calls back before result storage is dropped.
        unsafe {
            if IsWindowVisible(window).as_bool()
                && FindWindowExW(Some(window), None, w!("SHELLDLL_DefView"), None).is_ok()
                && let Ok(worker) = FindWindowExW(None, Some(window), w!("WorkerW"), None)
                && usable_worker(worker)
            {
                *(param.0 as *mut HWND) = worker;
                return BOOL(0);
            }
        }
        BOOL(1)
    }
    // SAFETY: These are Explorer class lookups.
    unsafe {
        let progman =
            FindWindowW(w!("Progman"), None).context("Windows Explorer desktop is unavailable")?;
        // Prefer Raised Desktop (Windows 11 24H2+) when Progman carries
        // WS_EX_NOREDIRECTIONBITMAP and hosts SHELLDLL_DefView directly: a
        // child WorkerW may also exist in 24H2 but can be hidden or mis-sized.
        let style = GetWindowLongPtrW(progman, GWL_EXSTYLE);
        if style & WS_EX_NOREDIRECTIONBITMAP.0 as isize != 0
            && IsWindowVisible(progman).as_bool()
            && FindWindowExW(Some(progman), None, w!("SHELLDLL_DefView"), None).is_ok()
        {
            return Ok(DesktopSlot::Raised(progman));
        }
        // Classic Windows 10 / Windows 11 22H2-23H2: top-level WorkerW sibling
        // immediately behind the WorkerW hosting SHELLDLL_DefView.
        let mut found = HWND(null_mut());
        let _ = EnumWindows(Some(scan), LPARAM(&mut found as *mut HWND as isize));
        if !found.0.is_null() {
            return Ok(DesktopSlot::WorkerW(found));
        }
        // Fallback: visible WorkerW child positioned behind SHELLDLL_DefView inside Progman.
        if let Ok(icons) = FindWindowExW(Some(progman), None, w!("SHELLDLL_DefView"), None)
            && let Ok(worker) = FindWindowExW(Some(progman), Some(icons), w!("WorkerW"), None)
            && usable_worker(worker)
        {
            return Ok(DesktopSlot::WorkerW(worker));
        }
        bail!("Explorer has no compatible wallpaper layer")
    }
}

pub fn request_desktop(legacy: bool) {
    // SAFETY: Sends the undocumented Explorer WorkerW spawn message with a bounded timeout.
    unsafe {
        if let Ok(progman) = FindWindowW(w!("Progman"), None) {
            let (wparam, lparam) = if legacy { (0, 0) } else { (0xD, 1) };
            let mut result = 0usize;
            let _ = SendMessageTimeoutW(
                progman,
                0x052C,
                WPARAM(wparam),
                LPARAM(lparam),
                SMTO_NORMAL | SMTO_ABORTIFHUNG,
                1000,
                Some(&mut result),
            );
        }
    }
}

/// Find a compatible desktop slot, asking Explorer to spawn WorkerW on demand
/// if needed (e.g. first apply on Windows 10 / Windows 11 22H2-23H2).
pub fn ensure_desktop_slot() -> Result<DesktopSlot> {
    if let Ok(slot) = desktop_slot() {
        return Ok(slot);
    }
    if unsafe { FindWindowW(w!("Progman"), None) }.is_ok() {
        request_desktop(false);
        if let Ok(slot) = desktop_slot() {
            return Ok(slot);
        }
        request_desktop(true);
    }
    desktop_slot()
}

pub fn wallpaper_window(host: HWND, bounds: Bounds) -> Result<Window> {
    anyhow::ensure!(
        bounds.width > 0 && bounds.height > 0,
        "Display has zero dimensions"
    );
    // SAFETY: The hidden host belongs to this daemon thread.
    unsafe {
        let module = GetModuleHandleW(None)?;
        let hwnd = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP,
            SURFACE_CLASS,
            w!("LumenWall wallpaper"),
            WS_CHILD | WS_DISABLED | WS_CLIPSIBLINGS,
            0,
            0,
            bounds.width as i32,
            bounds.height as i32,
            Some(host),
            None,
            Some(module.into()),
            None,
        )?;
        Ok(Window(hwnd))
    }
}

pub fn attach(window: &Window, slot: DesktopSlot, bounds: Bounds) -> Result<()> {
    // SAFETY: The caller owns the child, and it stays hidden until ready.
    unsafe {
        let parent = slot.hwnd();
        let mut origin = POINT::default();
        if !ClientToScreen(parent, &mut origin).as_bool() {
            bail!("Explorer wallpaper layer disappeared");
        }
        if let Err(error) = SetParent(window.0, Some(parent)) {
            if error.code() == ERROR_ACCESS_DENIED.to_hresult() {
                bail!("Cannot attach wallpaper because Windows Explorer is running elevated");
            }
            return Err(error).context("Attach wallpaper to Explorer");
        }
        let x = bounds.x - origin.x;
        let y = bounds.y - origin.y;
        let w = bounds.width as i32;
        let h = bounds.height as i32;
        match slot {
            DesktopSlot::WorkerW(_) => {
                // Explicitly pass physical width/height synchronously so per-monitor
                // DPI scaling during SetParent cannot shrink or clip the surface.
                SetWindowPos(window.0, Some(HWND_TOP), x, y, w, h, SWP_NOACTIVATE)?;
            }
            DesktopSlot::Raised(_) => {
                // Slot directly below the icon layer so the wallpaper sits
                // behind SHELLDLL_DefView without covering the icons.
                let icons = FindWindowExW(Some(parent), None, w!("SHELLDLL_DefView"), None)
                    .context("Desktop icon layer is unavailable")?;
                SetWindowPos(window.0, Some(icons), x, y, w, h, SWP_NOACTIVATE)?;
            }
        }
    }
    Ok(())
}

/// Verify the wallpaper window is still attached, visible, and correctly layered
/// relative to Explorer's desktop icons.
pub fn slot_healthy(slot: DesktopSlot, window: &Window) -> bool {
    // SAFETY: Read-only window hierarchy and Z-order checks.
    unsafe {
        let parent = slot.hwnd();
        if !IsWindow(Some(parent)).as_bool() || !IsWindowVisible(parent).as_bool() {
            return false;
        }
        if GetAncestor(window.0, GA_PARENT) != parent || !IsWindowVisible(window.0).as_bool() {
            return false;
        }
        if let DesktopSlot::Raised(_) = slot {
            let Ok(icons) = FindWindowExW(Some(parent), None, w!("SHELLDLL_DefView"), None) else {
                return false;
            };
            let mut next = GetWindow(icons, GW_HWNDNEXT);
            while let Ok(hwnd) = next {
                if hwnd == window.0 {
                    return true;
                }
                next = GetWindow(hwnd, GW_HWNDNEXT);
            }
            return false;
        }
        true
    }
}
