//! macOS window: AppKit through the Objective-C runtime.

use crate::collect;
use crate::ui::{App, DEFAULT_SIZE, Event, Key, MIN_SIZE, Response, TITLE};
use std::ffi::{CStr, CString, c_char, c_void};
use std::ptr::{null, null_mut};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

type Id = *mut c_void;
type Sel = *const c_void;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Point {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RectF {
    origin: Point,
    /// Width and height.
    size: Point,
}

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> Id;
    fn sel_registerName(name: *const c_char) -> Sel;
    fn objc_msgSend();
    #[cfg(target_arch = "x86_64")]
    fn objc_msgSend_stret();
    fn objc_allocateClassPair(superclass: Id, name: *const c_char, extra: usize) -> Id;
    fn objc_registerClassPair(class: Id);
    fn class_addMethod(class: Id, name: Sel, imp: *const c_void, types: *const c_char) -> i8;
    fn objc_autoreleasePoolPush() -> Id;
    fn objc_autoreleasePoolPop(pool: Id);
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    static kCGColorSpaceSRGB: Id;
    fn CGColorSpaceCreateWithName(name: Id) -> Id;
    fn CGColorSpaceRelease(space: Id);
    fn CGDataProviderCreateWithData(info: Id, data: *const c_void, size: usize, release: *const c_void)
    -> Id;
    fn CGDataProviderRelease(provider: Id);
    fn CGImageCreate(
        width: usize,
        height: usize,
        bits_per_component: usize,
        bits_per_pixel: usize,
        bytes_per_row: usize,
        space: Id,
        info: u32,
        provider: Id,
        decode: *const f64,
        interpolate: bool,
        intent: i32,
    ) -> Id;
    fn CGImageRelease(image: Id);
    fn CGContextDrawImage(context: Id, rect: RectF, image: Id);
    fn CGContextTranslateCTM(context: Id, x: f64, y: f64);
    fn CGContextScaleCTM(context: Id, x: f64, y: f64);
}

unsafe extern "C" {
    static _dispatch_main_q: c_void;
    fn dispatch_async_f(queue: *const c_void, context: Id, work: extern "C" fn(Id));
}

/// Sends an Objective-C message. The argument and return types are spelled out
/// at every call because the runtime cannot check them.
macro_rules! send {
    ($object:expr, $selector:literal $(, $value:expr => $type:ty)* ; $return:ty) => {{
        let function: unsafe extern "C" fn(Id, Sel $(, $type)*) -> $return =
            std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        function($object, sel_registerName($selector.as_ptr()) $(, $value)*)
    }};
}

static APP: Mutex<Option<App>> = Mutex::new(None);
/// Address of the content view, which lives as long as the process.
static VIEW: OnceLock<usize> = OnceLock::new();

fn app() -> MutexGuard<'static, Option<App>> {
    APP.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn run(state: App) -> Result<(), String> {
    *app() = Some(state);
    // SAFETY: called on the main thread; every selector and signature below
    // matches the AppKit headers.
    unsafe {
        let pool = objc_autoreleasePoolPush();
        let ns_app = send!(class(c"NSApplication"), c"sharedApplication"; Id);
        const REGULAR: isize = 0;
        send!(ns_app, c"setActivationPolicy:", REGULAR => isize; i8);
        send!(ns_app, c"setMainMenu:", main_menu() => Id; ());

        // Titled, closable, miniaturizable, resizable.
        const STYLE: usize = 1 | 2 | 4 | 8;
        const BUFFERED: usize = 2;
        let frame = rect(f64::from(DEFAULT_SIZE.0), f64::from(DEFAULT_SIZE.1));
        let window = send!(class(c"NSWindow"), c"alloc"; Id);
        let window = send!(window, c"initWithContentRect:styleMask:backing:defer:",
            frame => RectF, STYLE => usize, BUFFERED => usize, 0 => i8; Id);
        if window.is_null() {
            return Err("could not create a window".into());
        }
        let view = send!(send!(view_class(), c"alloc"; Id), c"initWithFrame:", frame => RectF; Id);
        let _ = VIEW.set(view as usize);
        // Mouse moved, entered and exited; while the app is active; follow the view's size.
        const TRACKING: usize = 0x01 | 0x02 | 0x40 | 0x200;
        let tracking = send!(class(c"NSTrackingArea"), c"alloc"; Id);
        let tracking = send!(tracking, c"initWithRect:options:owner:userInfo:",
            frame => RectF, TRACKING => usize, view => Id, null_mut() => Id; Id);
        send!(view, c"addTrackingArea:", tracking => Id; ());

        send!(window, c"setTitle:", string(TITLE) => Id; ());
        send!(window, c"setContentView:", view => Id; ());
        let minimum = Point { x: f64::from(MIN_SIZE.0), y: f64::from(MIN_SIZE.1) };
        send!(window, c"setContentMinSize:", minimum => Point; ());
        send!(window, c"center"; ());
        send!(window, c"setFrameAutosaveName:", string("Main") => Id; i8);
        send!(window, c"makeFirstResponder:", view => Id; i8);
        send!(window, c"makeKeyAndOrderFront:", null_mut() => Id; ());
        send!(ns_app, c"setDelegate:", view => Id; ());
        send!(ns_app, c"activateIgnoringOtherApps:", 1 => i8; ());

        // Without this macOS slows the sampling down while the window is hidden.
        const KEEP_SAMPLING: u64 = 0x00ff_ffff & !(1 << 20);
        let process = send!(class(c"NSProcessInfo"), c"processInfo"; Id);
        let activity = send!(process, c"beginActivityWithOptions:reason:",
            KEEP_SAMPLING => u64, string("Measuring network traffic") => Id; Id);
        send!(activity, c"retain"; Id);

        collect::spawn(|update| {
            if let Some(app) = app().as_mut() {
                app.update(update);
            }
            dispatch_async_f(&raw const _dispatch_main_q, null_mut(), redraw_on_main);
        });
        send!(ns_app, c"run"; ());
        objc_autoreleasePoolPop(pool);
    }
    Ok(())
}

fn class(name: &CStr) -> Id {
    // SAFETY: `name` is NUL-terminated.
    unsafe { objc_getClass(name.as_ptr()) }
}

fn string(text: &str) -> Id {
    let text = CString::new(text).unwrap_or_default();
    // SAFETY: NSString copies the NUL-terminated UTF-8 text.
    unsafe { send!(class(c"NSString"), c"stringWithUTF8String:", text.as_ptr() => *const c_char; Id) }
}

const fn rect(width: f64, height: f64) -> RectF {
    RectF { origin: Point { x: 0.0, y: 0.0 }, size: Point { x: width, y: height } }
}

/// A menu bar with the standard Hide, Close and Quit shortcuts.
unsafe fn main_menu() -> Id {
    // SAFETY: plain AppKit object construction on the main thread.
    unsafe {
        let new_menu = |title: &str| {
            let menu = send!(class(c"NSMenu"), c"alloc"; Id);
            send!(menu, c"initWithTitle:", string(title) => Id; Id)
        };
        let add = |menu: Id, title: &str, action: Option<&CStr>, key: &str| {
            let action = action.map_or(null(), |a| sel_registerName(a.as_ptr()));
            send!(menu, c"addItemWithTitle:action:keyEquivalent:",
                string(title) => Id, action => Sel, string(key) => Id; Id)
        };
        let bar = new_menu("");
        let application = new_menu(TITLE);
        add(application, &format!("Hide {TITLE}"), Some(c"hide:"), "h");
        add(application, &format!("Quit {TITLE}"), Some(c"terminate:"), "q");
        let window = new_menu("Window");
        add(window, "Minimize", Some(c"performMiniaturize:"), "m");
        add(window, "Close", Some(c"performClose:"), "w");
        for (title, menu) in [(TITLE, application), ("Window", window)] {
            let item = add(bar, title, None, "");
            send!(item, c"setSubmenu:", menu => Id; ());
        }
        bar
    }
}

/// Registers the content view, which also acts as the application delegate.
fn view_class() -> Id {
    // SAFETY: method implementations match their type encodings; called once.
    unsafe {
        let class = objc_allocateClassPair(class(c"NSView"), c"BytewatchView".as_ptr(), 0);
        let add = |name: &CStr, imp: *const c_void, types: &CStr| {
            class_addMethod(class, sel_registerName(name.as_ptr()), imp, types.as_ptr());
        };
        let yes = always_yes as *const c_void;
        add(c"isFlipped", yes, c"c@:");
        add(c"acceptsFirstResponder", yes, c"c@:");
        add(c"acceptsFirstMouse:", yes, c"c@:@");
        add(c"applicationShouldTerminateAfterLastWindowClosed:", yes, c"c@:@");
        add(c"drawRect:", draw as *const c_void, c"v@:{CGRect={CGPoint=dd}{CGSize=dd}}");
        add(c"viewDidChangeEffectiveAppearance", appearance_changed as *const c_void, c"v@:");
        add(c"mouseDown:", mouse_down as *const c_void, c"v@:@");
        add(c"mouseMoved:", mouse_moved as *const c_void, c"v@:@");
        add(c"mouseDragged:", mouse_moved as *const c_void, c"v@:@");
        add(c"mouseExited:", mouse_exited as *const c_void, c"v@:@");
        add(c"scrollWheel:", scroll as *const c_void, c"v@:@");
        add(c"keyDown:", key_down as *const c_void, c"v@:@");
        objc_registerClassPair(class);
        class
    }
}

extern "C" fn always_yes(_: Id, _: Sel) -> i8 {
    1
}

extern "C" fn redraw_on_main(_: Id) {
    if let Some(&view) = VIEW.get() {
        redraw(view as Id);
    }
}

extern "C" fn appearance_changed(view: Id, _: Sel) {
    redraw(view);
}

fn redraw(view: Id) {
    // SAFETY: `view` is our live NSView and this runs on the main thread.
    unsafe { send!(view, c"setNeedsDisplay:", 1 => i8; ()) };
}

fn dispatch(view: Id, event: Event) {
    let response = app().as_mut().map_or(Response::Nothing, |app| app.handle(event));
    if response != Response::Nothing {
        redraw(view);
    }
}

/// Pointer position in view coordinates (origin at the top left).
fn position(view: Id, event: Id) -> (f32, f32) {
    // SAFETY: AppKit passes a valid NSEvent to event handlers.
    let point = unsafe {
        let in_window = send!(event, c"locationInWindow"; Point);
        send!(view, c"convertPoint:fromView:", in_window => Point, null_mut() => Id; Point)
    };
    (point.x as f32, point.y as f32)
}

extern "C" fn mouse_down(view: Id, _: Sel, event: Id) {
    let (x, y) = position(view, event);
    dispatch(view, Event::Click(x, y));
}

extern "C" fn mouse_moved(view: Id, _: Sel, event: Id) {
    let (x, y) = position(view, event);
    dispatch(view, Event::PointerMoved(x, y));
}

extern "C" fn mouse_exited(view: Id, _: Sel, _: Id) {
    dispatch(view, Event::PointerLeft);
}

extern "C" fn scroll(view: Id, _: Sel, event: Id) {
    // SAFETY: AppKit passes a valid NSEvent to event handlers.
    let (delta, precise) = unsafe {
        (send!(event, c"scrollingDeltaY"; f64), send!(event, c"hasPreciseScrollingDeltas"; i8) != 0)
    };
    // Mouse wheels report lines, trackpads report points.
    let points = if precise { delta } else { delta * 28.0 };
    dispatch(view, Event::Scroll(-points as f32));
}

extern "C" fn key_down(view: Id, _: Sel, event: Id) {
    // SAFETY: AppKit passes a valid NSEvent to event handlers.
    let key = match unsafe { send!(event, c"keyCode"; u16) } {
        49 => Key::Space,
        53 => Key::Escape,
        125 => Key::Down,
        126 => Key::Up,
        _ => return,
    };
    dispatch(view, Event::Key(key));
}

fn bounds(view: Id) -> RectF {
    // SAFETY: `bounds` returns a CGRect. Intel Macs return structs of this size
    // through a hidden pointer, which needs the `_stret` entry point.
    unsafe {
        #[cfg(target_arch = "x86_64")]
        {
            let function: unsafe extern "C" fn(*mut RectF, Id, Sel) =
                std::mem::transmute(objc_msgSend_stret as unsafe extern "C" fn());
            let mut out = RectF::default();
            function(&mut out, view, sel_registerName(c"bounds".as_ptr()));
            out
        }
        #[cfg(not(target_arch = "x86_64"))]
        send!(view, c"bounds"; RectF)
    }
}

fn is_dark(view: Id) -> bool {
    // SAFETY: the appearance name is an NSString such as "NSAppearanceNameDarkAqua".
    unsafe {
        let appearance = send!(view, c"effectiveAppearance"; Id);
        let name = send!(appearance, c"name"; Id);
        !name.is_null() && send!(name, c"containsString:", string("Dark") => Id; i8) != 0
    }
}

extern "C" fn draw(view: Id, _: Sel, _: RectF) {
    let area = bounds(view);
    // SAFETY: inside drawRect: the view has a window and a current context.
    let (scale, context) = unsafe {
        let window = send!(view, c"window"; Id);
        let current = send!(class(c"NSGraphicsContext"), c"currentContext"; Id);
        (send!(window, c"backingScaleFactor"; f64), send!(current, c"CGContext"; Id))
    };
    let width = (area.size.x * scale).round() as usize;
    let height = (area.size.y * scale).round() as usize;
    if width == 0 || height == 0 || context.is_null() {
        return;
    }
    let dark = is_dark(view);
    let mut app = app();
    let Some(app) = app.as_mut() else { return };
    let pixels = app.render(width, height, scale as f32, dark);

    // Little-endian 32-bit pixels whose top byte is unused.
    const PIXEL_FORMAT: u32 = 2 << 12 | 6;
    // SAFETY: `pixels` outlives the image, which is drawn and released here.
    unsafe {
        let space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        let provider =
            CGDataProviderCreateWithData(null_mut(), pixels.as_ptr().cast(), size_of_val(pixels), null());
        let image =
            CGImageCreate(width, height, 8, 32, width * 4, space, PIXEL_FORMAT, provider, null(), false, 0);
        // The view is flipped, images are not.
        CGContextTranslateCTM(context, 0.0, area.size.y);
        CGContextScaleCTM(context, 1.0, -1.0);
        CGContextDrawImage(context, area, image);
        CGImageRelease(image);
        CGDataProviderRelease(provider);
        CGColorSpaceRelease(space);
    }
}
