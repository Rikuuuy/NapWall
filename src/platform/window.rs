//! The hidden controller window with the message loop, and the wallpaper windows.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicIsize, Ordering};

use windows::Win32::Foundation::{
    COLORREF, ERROR_CLASS_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, HGDIOBJ, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWLP_USERDATA, GetClientRect,
    GetMessageW, GetWindowLongPtrW, HTTRANSPARENT, HWND_TOP, IsWindow, LWA_ALPHA, MA_NOACTIVATE, MSG,
    PostMessageW, PostQuitMessage, RegisterClassExW, SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos,
    SET_WINDOW_POS_FLAGS, TranslateMessage, WM_APP, WM_CLOSE, WM_DESTROY, WM_ERASEBKGND, WM_MOUSEACTIVATE,
    WM_NCHITTEST, WM_PAINT, WNDCLASSEXW, WNDPROC, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{PCWSTR, w};

use crate::geom::{Rect, Size, to_host_client};
use crate::platform::desktop::{AttachError, Host, host_client_origin};

pub const WM_APP_RENDER: u32 = WM_APP + 1;
pub const WM_APP_TRAY: u32 = WM_APP + 2;
pub const WM_APP_REEVALUATE: u32 = WM_APP + 3;
pub const WM_APP_WALLPAPER_DESTROYED: u32 = WM_APP + 4;

/// Test-pattern background `#2040A0` as a GDI `COLORREF` (0x00BBGGRR).
const FILL_COLOR: COLORREF = COLORREF(0x20 | (0x40 << 8) | (0xA0 << 16));

/// `GWLP_USERDATA` marker set by `WallpaperWindow::destroy` before `DestroyWindow`.
const DESTROYING: isize = 1;

/// The controller window, for code that has no `Ui` (console handler, wallpaper wndproc).
static CONTROLLER: AtomicIsize = AtomicIsize::new(0);

/// A raw window handle that can cross threads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowHandle(pub isize);

impl WindowHandle {
    pub fn is_alive(self) -> bool {
        self.0 != 0 && unsafe { IsWindow(Some(self.hwnd())) }.as_bool()
    }

    pub(crate) fn hwnd(self) -> HWND {
        HWND(self.0 as *mut core::ffi::c_void)
    }

    fn from_hwnd(h: HWND) -> Self {
        WindowHandle(h.0 as isize)
    }
}

/// Something the UI thread has to react to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiEvent {
    Close,
    EndSession,
    TaskbarCreated,
    WallpaperDestroyed,
    LayoutChanged,
    Render,
    TrayMenuRequested,
    Reevaluate,
    ForegroundChanged,
    SessionLock(bool),
    PowerSource { on_battery: bool },
    Resumed,
}

thread_local! {
    /// Events produced by the controller wndproc, consumed only by `Ui::run`.
    static EVENTS: RefCell<VecDeque<UiEvent>> = const { RefCell::new(VecDeque::new()) };
}

fn push_event(e: UiEvent) {
    EVENTS.with(|q| q.borrow_mut().push_back(e));
}

fn pop_event() -> Option<UiEvent> {
    EVENTS.with(|q| q.borrow_mut().pop_front())
}

/// The hidden top-level controller window and the UI thread's message loop.
pub struct Ui {
    hwnd: HWND,
}

impl Ui {
    /// Creates the controller. It is a never-shown top-level `WS_POPUP` tool window rather than
    /// a message-only window, because broadcasts like `TaskbarCreated` and `WM_DISPLAYCHANGE`
    /// never reach message-only windows.
    pub fn create() -> windows::core::Result<Ui> {
        let instance = instance()?;
        register_class(instance, w!("NapwallController"), Some(controller_proc))?;
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("NapwallController"),
                w!("Napwall"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )
        }?;
        CONTROLLER.store(hwnd.0 as isize, Ordering::SeqCst);
        Ok(Ui { hwnd })
    }

    pub fn handle(&self) -> WindowHandle {
        WindowHandle::from_hwnd(self.hwnd)
    }

    /// Runs the message loop until `Ui::quit`. The wndproc only queues events; `handler` is
    /// called from here alone, after each dispatched message. An event that arrives while
    /// `handler` runs a nested loop (modal dialog, popup menu) waits in the queue and is handled
    /// after `handler` returns, so `handler` is never re-entered.
    pub fn run(self, mut handler: impl FnMut(UiEvent)) -> windows::core::Result<()> {
        let mut msg = MSG::default();
        let result = loop {
            let r = unsafe { GetMessageW(&mut msg, None, 0, 0) };
            if r.0 == -1 {
                break Err(windows::core::Error::from_thread());
            }
            if r.0 == 0 {
                break Ok(());
            }
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            while let Some(e) = pop_event() {
                handler(e);
            }
        };
        CONTROLLER.store(0, Ordering::SeqCst);
        let _ = unsafe { DestroyWindow(self.hwnd) };
        result
    }

    /// Ends `Ui::run` after the current event.
    pub fn quit() {
        unsafe { PostQuitMessage(0) };
    }
}

unsafe extern "system" fn controller_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE => {
            push_event(UiEvent::Close);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// A non-activating child window behind the desktop icons, covering one monitor.
pub struct WallpaperWindow {
    hwnd: HWND,
}

impl WallpaperWindow {
    /// Creates a hidden wallpaper window under `host` covering `screen_rect` (physical pixels).
    pub fn create_attached(host: &Host, screen_rect: Rect) -> Result<WallpaperWindow, AttachError> {
        let instance = instance()?;
        register_class(instance, w!("NapwallWallpaper"), Some(wallpaper_proc))?;
        let r = to_host_client(screen_rect, host_client_origin(host));
        let ex_style = match host {
            Host::Raised { .. } => WS_EX_NOACTIVATE | WS_EX_LAYERED,
            Host::Classic { .. } => WS_EX_NOACTIVATE,
        };
        let hwnd = unsafe {
            CreateWindowExW(
                ex_style,
                w!("NapwallWallpaper"),
                w!("Napwall wallpaper"),
                WS_CHILD | WS_CLIPSIBLINGS | WS_CLIPCHILDREN,
                r.left,
                r.top,
                r.width(),
                r.height(),
                Some(host.parent()),
                None,
                Some(instance),
                None,
            )
        }?;
        let window = WallpaperWindow { hwnd };
        let placed = unsafe {
            match *host {
                Host::Raised { defview, .. } => {
                    SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA).and_then(|()| {
                        // Directly below DefView, so the icons stay on top.
                        SetWindowPos(
                            hwnd,
                            Some(HWND(defview as *mut core::ffi::c_void)),
                            r.left,
                            r.top,
                            r.width(),
                            r.height(),
                            SWP_NOACTIVATE,
                        )
                    })
                }
                Host::Classic { .. } => {
                    SetWindowPos(hwnd, Some(HWND_TOP), r.left, r.top, r.width(), r.height(), SWP_NOACTIVATE)
                }
            }
        };
        if let Err(e) = placed {
            window.destroy();
            return Err(e.into());
        }
        Ok(window)
    }

    pub fn handle(&self) -> WindowHandle {
        WindowHandle::from_hwnd(self.hwnd)
    }

    pub fn show(&self) {
        self.set_flags(SWP_SHOWWINDOW);
    }

    pub fn hide(&self) {
        self.set_flags(SWP_HIDEWINDOW);
    }

    /// Moves and resizes the window to cover `screen_rect` again (after a layout change).
    pub fn set_rect(&self, host: &Host, screen_rect: Rect) {
        let r = to_host_client(screen_rect, host_client_origin(host));
        let _ = unsafe {
            SetWindowPos(self.hwnd, None, r.left, r.top, r.width(), r.height(), SWP_NOACTIVATE | SWP_NOZORDER)
        };
    }

    pub fn client_size(&self) -> Size {
        let mut rc = RECT::default();
        let _ = unsafe { GetClientRect(self.hwnd, &mut rc) };
        Size { width: (rc.right - rc.left).max(0) as u32, height: (rc.bottom - rc.top).max(0) as u32 }
    }

    /// Destroys the window without reporting it as lost to the controller.
    pub fn destroy(self) {
        unsafe {
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, DESTROYING);
            let _ = DestroyWindow(self.hwnd);
        }
    }

    fn set_flags(&self, show: SET_WINDOW_POS_FLAGS) {
        let flags = show | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER;
        let _ = unsafe { SetWindowPos(self.hwnd, None, 0, 0, 0, 0, flags) };
    }
}

unsafe extern "system" fn wallpaper_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe {
                let hdc = BeginPaint(hwnd, &mut ps);
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                let brush = CreateSolidBrush(FILL_COLOR);
                FillRect(hdc, &rc, brush);
                let _ = DeleteObject(HGDIOBJ(brush.0));
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            // Destroyed by someone else (Explorer restart took the host down): tell the controller.
            if unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } != DESTROYING {
                let controller = CONTROLLER.load(Ordering::SeqCst);
                if controller != 0 {
                    let _ = unsafe {
                        PostMessageW(
                            Some(WindowHandle(controller).hwnd()),
                            WM_APP_WALLPAPER_DESTROYED,
                            WPARAM(hwnd.0 as usize),
                            LPARAM(0),
                        )
                    };
                }
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn instance() -> windows::core::Result<HINSTANCE> {
    Ok(unsafe { GetModuleHandleW(None) }?.into())
}

/// Registers a window class; a class that is already registered is fine.
fn register_class(instance: HINSTANCE, name: PCWSTR, proc_: WNDPROC) -> windows::core::Result<()> {
    let class = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: proc_,
        hInstance: instance,
        lpszClassName: name,
        ..Default::default()
    };
    if unsafe { RegisterClassExW(&class) } == 0 {
        let e = windows::core::Error::from_thread();
        if e.code() != ERROR_CLASS_ALREADY_EXISTS.to_hresult() {
            return Err(e);
        }
    }
    Ok(())
}
