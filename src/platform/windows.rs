//! Windows window: plain Win32 and GDI.

use crate::collect;
use crate::ui::{App, DEFAULT_SIZE, Event, Key, MIN_SIZE, Response, TITLE};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::{Mutex, MutexGuard, PoisonError};

type Handle = *mut c_void;

const WM_DESTROY: u32 = 0x0002;
const WM_PAINT: u32 = 0x000f;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_SETTINGCHANGE: u32 = 0x001a;
const WM_GETMINMAXINFO: u32 = 0x0024;
const WM_KEYDOWN: u32 = 0x0100;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_MOUSEWHEEL: u32 = 0x020a;
const WM_MOUSELEAVE: u32 = 0x02a3;
const WM_DPICHANGED: u32 = 0x02e0;
/// Posted by the collector thread after each measurement.
const WM_MEASURED: u32 = 0x8000;

const SWP_NOMOVE: u32 = 0x0002;
const SWP_NOZORDER: u32 = 0x0004;

type WindowProc = unsafe extern "system" fn(Handle, u32, usize, isize) -> isize;

#[repr(C)]
struct WindowClass {
    style: u32,
    procedure: WindowProc,
    class_extra: i32,
    window_extra: i32,
    instance: Handle,
    icon: Handle,
    cursor: Handle,
    background: Handle,
    menu_name: *const u16,
    class_name: *const u16,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Point {
    x: i32,
    y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
struct Message {
    window: Handle,
    message: u32,
    wparam: usize,
    lparam: isize,
    time: u32,
    point: Point,
}

#[repr(C)]
struct PaintStruct {
    context: Handle,
    erase: i32,
    area: Rect,
    reserved: [u8; 40],
}

#[repr(C)]
struct BitmapInfoHeader {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bit_count: u16,
    compression: u32,
    image_size: u32,
    x_per_meter: i32,
    y_per_meter: i32,
    colors_used: u32,
    colors_important: u32,
}

#[repr(C)]
struct MinMaxInfo {
    reserved: Point,
    max_size: Point,
    max_position: Point,
    min_track: Point,
    max_track: Point,
}

#[repr(C)]
struct TrackMouse {
    size: u32,
    flags: u32,
    window: Handle,
    hover_time: u32,
}

// Compared with the Windows SDK; a mismatch would corrupt memory.
#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(size_of::<WindowClass>() == 72);
    assert!(size_of::<Message>() == 48);
    assert!(size_of::<PaintStruct>() == 72);
    assert!(size_of::<BitmapInfoHeader>() == 40);
};

#[link(name = "user32")]
unsafe extern "system" {
    fn SetProcessDpiAwarenessContext(context: isize) -> i32;
    fn LoadCursorW(instance: Handle, name: usize) -> Handle;
    fn RegisterClassW(class: *const WindowClass) -> u16;
    fn CreateWindowExW(
        extended_style: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: Handle,
        menu: Handle,
        instance: Handle,
        parameter: *const c_void,
    ) -> Handle;
    fn DefWindowProcW(window: Handle, message: u32, wparam: usize, lparam: isize) -> isize;
    fn GetMessageW(message: *mut Message, window: Handle, first: u32, last: u32) -> i32;
    fn TranslateMessage(message: *const Message) -> i32;
    fn DispatchMessageW(message: *const Message) -> isize;
    fn PostMessageW(window: Handle, message: u32, wparam: usize, lparam: isize) -> i32;
    fn PostQuitMessage(code: i32);
    fn DestroyWindow(window: Handle) -> i32;
    fn ShowWindow(window: Handle, command: i32) -> i32;
    fn SetWindowPos(window: Handle, after: Handle, x: i32, y: i32, w: i32, h: i32, flags: u32) -> i32;
    fn GetDpiForWindow(window: Handle) -> u32;
    fn AdjustWindowRectExForDpi(rect: *mut Rect, style: u32, menu: i32, extended: u32, dpi: u32) -> i32;
    fn GetClientRect(window: Handle, rect: *mut Rect) -> i32;
    fn InvalidateRect(window: Handle, rect: *const Rect, erase: i32) -> i32;
    fn BeginPaint(window: Handle, paint: *mut PaintStruct) -> Handle;
    fn EndPaint(window: Handle, paint: *const PaintStruct) -> i32;
    fn TrackMouseEvent(track: *mut TrackMouse) -> i32;
    fn MessageBoxW(window: Handle, text: *const u16, title: *const u16, kind: u32) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn SetDIBitsToDevice(
        context: Handle,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        source_x: i32,
        source_y: i32,
        first_line: u32,
        lines: u32,
        pixels: *const c_void,
        info: *const BitmapInfoHeader,
        usage: u32,
    ) -> i32;
}

#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmSetWindowAttribute(window: Handle, attribute: u32, value: *const c_void, size: u32) -> i32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteW(
        window: Handle,
        verb: *const u16,
        file: *const u16,
        parameters: *const u16,
        directory: *const u16,
        show: i32,
    ) -> isize;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegGetValueW(
        key: isize,
        path: *const u16,
        name: *const u16,
        flags: u32,
        kind: *mut u32,
        data: *mut c_void,
        size: *mut u32,
    ) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> Handle;
    fn AttachConsole(process: u32) -> i32;
    fn SetDefaultDllDirectories(flags: u32) -> i32;
}

static APP: Mutex<Option<App>> = Mutex::new(None);

fn app() -> MutexGuard<'static, Option<App>> {
    APP.lock().unwrap_or_else(PoisonError::into_inner)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub fn run(state: App) -> Result<(), String> {
    const PER_MONITOR_AWARE_V2: isize = -4;
    const ARROW: usize = 32512;
    const OVERLAPPED_WINDOW: u32 = 0x00cf_0000;
    const DEFAULT_POSITION: i32 = i32::MIN;
    const SHOW_NORMAL: i32 = 1;

    *app() = Some(state);
    let (class_name, title) = (wide("BytewatchWindow"), wide(TITLE));
    // SAFETY: every pointer refers to a live local value for the whole call,
    // and the window procedure matches the expected signature.
    let window = unsafe {
        SetProcessDpiAwarenessContext(PER_MONITOR_AWARE_V2);
        let instance = GetModuleHandleW(null());
        let class = WindowClass {
            style: 0x1 | 0x2, // Redraw everything when resized.
            procedure: window_procedure,
            class_extra: 0,
            window_extra: 0,
            instance,
            icon: null_mut(),
            cursor: LoadCursorW(null_mut(), ARROW),
            background: null_mut(),
            menu_name: null(),
            class_name: class_name.as_ptr(),
        };
        RegisterClassW(&class);
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            OVERLAPPED_WINDOW,
            DEFAULT_POSITION,
            DEFAULT_POSITION,
            DEFAULT_SIZE.0 as i32,
            DEFAULT_SIZE.1 as i32,
            null_mut(),
            null_mut(),
            instance,
            null(),
        )
    };
    if window.is_null() {
        return Err(format!("could not create a window: {}", std::io::Error::last_os_error()));
    }
    let size = outer_size(window, DEFAULT_SIZE);
    apply_title_bar_theme(window);
    // SAFETY: `window` is valid until the message loop ends.
    unsafe {
        SetWindowPos(window, null_mut(), 0, 0, size.x, size.y, SWP_NOMOVE | SWP_NOZORDER);
        ShowWindow(window, SHOW_NORMAL);
    }

    let address = window as usize;
    collect::spawn(move |update| {
        if let Some(app) = app().as_mut() {
            app.update(update);
        }
        // SAFETY: posting to a window that is already gone fails harmlessly.
        unsafe { PostMessageW(address as Handle, WM_MEASURED, 0, 0) };
    });

    // SAFETY: standard message loop; an all-zero MSG is a valid value.
    unsafe {
        let mut message: Message = std::mem::zeroed();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    collect::shutdown();
    Ok(())
}

pub fn message_box(text: &str) {
    const ERROR_ICON: u32 = 0x10;
    let (text, title) = (wide(text), wide(TITLE));
    // SAFETY: both strings are NUL-terminated and outlive the call.
    unsafe { MessageBoxW(null_mut(), text.as_ptr(), title.as_ptr(), ERROR_ICON) };
}

/// Bytewatch may run as administrator from a downloads folder, so libraries
/// placed next to it must not be loaded. `build.rs` covers those loaded at start.
pub fn load_libraries_from_system_only() {
    const SYSTEM32: u32 = 0x800;
    // SAFETY: no pointers involved.
    unsafe { SetDefaultDllDirectories(SYSTEM32) };
}

/// Lets command-line output reach the terminal that started us.
pub fn attach_console() {
    const PARENT: u32 = u32::MAX;
    // SAFETY: no pointers involved; failing means there is no terminal.
    unsafe { AttachConsole(PARENT) };
}

fn scale(window: Handle) -> f32 {
    // SAFETY: `window` is valid.
    let dpi = unsafe { GetDpiForWindow(window) };
    if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 }
}

/// Window size, including borders, whose content has the given logical size.
fn outer_size(window: Handle, (width, height): (f32, f32)) -> Point {
    const OVERLAPPED_WINDOW: u32 = 0x00cf_0000;
    let scale = scale(window);
    let mut rect = Rect { right: (width * scale) as i32, bottom: (height * scale) as i32, ..Rect::default() };
    // SAFETY: `rect` is a valid in-out parameter.
    unsafe { AdjustWindowRectExForDpi(&mut rect, OVERLAPPED_WINDOW, 0, 0, (scale * 96.0) as u32) };
    Point { x: rect.right - rect.left, y: rect.bottom - rect.top }
}

fn prefers_dark() -> bool {
    const CURRENT_USER: isize = 0x8000_0001u32.cast_signed() as isize;
    const REG_DWORD: u32 = 0x10;
    let path = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let name = wide("AppsUseLightTheme");
    let (mut light, mut size) = (1u32, 4u32);
    // SAFETY: the output buffer is a u32 and `size` says so.
    let status = unsafe {
        let data = (&raw mut light).cast();
        RegGetValueW(CURRENT_USER, path.as_ptr(), name.as_ptr(), REG_DWORD, null_mut(), data, &mut size)
    };
    status == 0 && light == 0
}

fn apply_title_bar_theme(window: Handle) {
    const USE_IMMERSIVE_DARK_MODE: u32 = 20;
    let dark = i32::from(prefers_dark());
    // SAFETY: the attribute is a 4-byte BOOL. Older versions ignore it.
    unsafe { DwmSetWindowAttribute(window, USE_IMMERSIVE_DARK_MODE, (&raw const dark).cast(), 4) };
}

fn dispatch(window: Handle, event: Event) {
    let response = app().as_mut().map_or(Response::Nothing, |app| app.handle(event));
    match response {
        Response::Nothing => {}
        Response::Redraw => redraw(window),
        Response::RequestAccess => restart_as_administrator(window),
    }
}

fn redraw(window: Handle) {
    // SAFETY: a null rectangle means the whole window.
    unsafe { InvalidateRect(window, null(), 0) };
}

/// Starts an elevated copy, which makes Windows ask for permission, and closes
/// this one. If the user declines, nothing changes.
fn restart_as_administrator(window: Handle) {
    const SHOW_NORMAL: i32 = 1;
    let Ok(program) = std::env::current_exe() else { return };
    let (verb, program) = (wide("runas"), wide(&program.to_string_lossy()));
    // SAFETY: all strings are NUL-terminated and outlive the call.
    unsafe {
        let result = ShellExecuteW(window, verb.as_ptr(), program.as_ptr(), null(), null(), SHOW_NORMAL);
        if result > 32 {
            DestroyWindow(window);
        }
    }
}

unsafe extern "system" fn window_procedure(
    window: Handle,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    // Signed 16-bit coordinates packed into `lparam`.
    let point = || {
        let scale = scale(window);
        (f32::from(lparam as i16) / scale, f32::from((lparam >> 16) as i16) / scale)
    };
    match message {
        WM_PAINT => paint(window),
        WM_ERASEBKGND => return 1, // Painting covers everything.
        WM_MEASURED => redraw(window),
        WM_SETTINGCHANGE => {
            apply_title_bar_theme(window);
            redraw(window);
        }
        WM_MOUSEMOVE => {
            const LEAVE: u32 = 0x2;
            let size = size_of::<TrackMouse>() as u32;
            let mut track = TrackMouse { size, flags: LEAVE, window, hover_time: 0 };
            // SAFETY: `track` is a valid, fully initialised structure.
            unsafe { TrackMouseEvent(&mut track) };
            let (x, y) = point();
            dispatch(window, Event::PointerMoved(x, y));
        }
        WM_MOUSELEAVE => dispatch(window, Event::PointerLeft),
        WM_LBUTTONDOWN => {
            let (x, y) = point();
            dispatch(window, Event::Click(x, y));
        }
        WM_MOUSEWHEEL => {
            let notches = f32::from((wparam >> 16) as i16) / 120.0;
            dispatch(window, Event::Scroll(-notches * 84.0));
        }
        WM_KEYDOWN => {
            let key = match wparam {
                0x20 => Key::Space,
                0x1b => Key::Escape,
                0x26 => Key::Up,
                0x28 => Key::Down,
                _ => return 0,
            };
            dispatch(window, Event::Key(key));
        }
        WM_GETMINMAXINFO => {
            // SAFETY: for this message `lparam` points to a MINMAXINFO.
            unsafe { (*(lparam as *mut MinMaxInfo)).min_track = outer_size(window, MIN_SIZE) };
        }
        WM_DPICHANGED => {
            // SAFETY: for this message `lparam` points to the suggested RECT.
            unsafe {
                let r = *(lparam as *const Rect);
                let (width, height) = (r.right - r.left, r.bottom - r.top);
                SetWindowPos(window, null_mut(), r.left, r.top, width, height, SWP_NOZORDER);
            }
        }
        // SAFETY: called on the thread that runs the message loop.
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        // SAFETY: forwards the unmodified arguments.
        _ => return unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
    0
}

fn paint(window: Handle) {
    let mut area = Rect::default();
    // SAFETY: both structures are plain data for which zero is valid.
    let (mut paint, context) = unsafe {
        let mut paint: PaintStruct = std::mem::zeroed();
        let context = BeginPaint(window, &mut paint);
        GetClientRect(window, &mut area);
        (paint, context)
    };
    let (width, height) = (area.right.max(0), area.bottom.max(0));
    if width > 0
        && height > 0
        && let Some(app) = app().as_mut()
    {
        let pixels = app.render(width as usize, height as usize, scale(window), prefers_dark());
        let info = BitmapInfoHeader {
            size: size_of::<BitmapInfoHeader>() as u32,
            width,
            height: -height, // Negative: rows run from top to bottom.
            planes: 1,
            bit_count: 32,
            compression: 0,
            image_size: 0,
            x_per_meter: 0,
            y_per_meter: 0,
            colors_used: 0,
            colors_important: 0,
        };
        let (w, h) = (width as u32, height as u32);
        // SAFETY: `pixels` holds width * height 32-bit values as described by `info`.
        unsafe { SetDIBitsToDevice(context, 0, 0, w, h, 0, 0, 0, h, pixels.as_ptr().cast(), &info, 0) };
    }
    // SAFETY: matches the BeginPaint above.
    unsafe { EndPaint(window, &raw mut paint) };
}
