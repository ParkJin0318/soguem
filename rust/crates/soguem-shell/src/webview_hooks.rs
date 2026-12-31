use std::ffi::{CStr, c_void};
use std::path::PathBuf;
use std::ptr;
use std::sync::OnceLock;

use block2::{DynBlock, RcBlock};
use jskit::time;
use objc2::ffi;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, NSObject, NSObjectProtocol, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::{NSEvent, NSMenu, NSModalResponse, NSModalResponseOK, NSOpenPanel, NSPasteboard, NSPasteboardTypeFileURL};
use objc2_foundation::{NSArray, NSNumber, NSObjectNSKeyValueCoding, NSString, NSURL, ns_string};
use objc2_web_kit::{WKFrameInfo, WKNavigationAction, WKNavigationActionPolicy, WKOpenPanelParameters, WKWebView};
use serde::Serialize;
use tauri::{Url, WebviewWindow};

use crate::dropped_files::describe_files;
use crate::files::{open_external, url_path};
use crate::page_rules::{Navigation, event_script, judge_navigation};
use crate::renderer_recovery::RendererRecovery;
use crate::webview_preferences::set_preferences;

const PATHS_CHANNEL: &str = "paths";
const PRESS_BEHIND_CHANNEL: &str = "press-behind";

#[derive(Serialize)]
struct PagePoint {
    x: f64,
    y: f64,
}

struct NavigationState {
    original: Retained<AnyObject>,
    page: Url,
    recovery: RendererRecovery,
}

struct PanelState {
    original: Retained<AnyObject>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SoguemNavigationDelegate"]
    #[ivars = NavigationState]
    struct NavigationDelegate;

    unsafe impl NSObjectProtocol for NavigationDelegate {}

    impl NavigationDelegate {
        #[unsafe(method(respondsToSelector:))]
        fn responds(&self, selector: Sel) -> bool {
            responds_or_forwards(NavigationDelegate::class_of(), &self.ivars().original, selector)
        }

        #[unsafe(method(forwardingTargetForSelector:))]
        fn forwarding_target(&self, _selector: Sel) -> *mut AnyObject {
            Retained::as_ptr(&self.ivars().original).cast_mut()
        }

        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide(&self, webview: &WKWebView, action: &WKNavigationAction, decide: &DynBlock<dyn Fn(WKNavigationActionPolicy)>) {
            match unsafe { self.judge(action) } {
                Navigation::Allow => {
                    let original = &*self.ivars().original;
                    let _: () = unsafe { msg_send![original, webView: webview, decidePolicyForNavigationAction: action, decisionHandler: decide] };
                }
                refused => {
                    decide.call((WKNavigationActionPolicy::Cancel,));
                    if refused == Navigation::OpenExternally
                        && let Some(url) = unsafe { action.request() }.URL().and_then(|url| url.absoluteString())
                    {
                        open_external(&url.to_string());
                    }
                }
            }
        }

        #[unsafe(method(_webView:webContentProcessDidTerminateWithReason:))]
        fn terminated_with_reason(&self, webview: &WKWebView, reason: isize) {
            self.recover(webview, match reason {
                0 => "oom",
                1 => "cpu",
                2 => "killed",
                3 => "crashed",
                _ => "terminated",
            });
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn terminated(&self, webview: &WKWebView) {
            self.recover(webview, "terminated");
        }
    }
);

impl NavigationDelegate {
    fn new(mtm: MainThreadMarker, state: NavigationState) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(state);
        unsafe { msg_send![super(this), init] }
    }

    fn class_of() -> &'static AnyClass {
        <Self as objc2::ClassType>::class()
    }

    unsafe fn judge(&self, action: &WKNavigationAction) -> Navigation {
        let main_frame = unsafe { action.targetFrame() }.is_some_and(|frame| unsafe { frame.isMainFrame() });
        if !main_frame || unsafe { action.shouldPerformDownload() } {
            return Navigation::Allow;
        }
        let target = unsafe { action.request() }.URL().and_then(|url| url.absoluteString());
        match target.and_then(|target| Url::parse(&target.to_string()).ok()) {
            Some(target) => judge_navigation(&self.ivars().page, &target),
            None => Navigation::Refuse,
        }
    }

    fn recover(&self, webview: &WKWebView, reason: &str) {
        let recovery = self.ivars().recovery.renderer_gone(time::now_ms(), reason);
        jskit::console_error!("{}", recovery.log);
        if recovery.reload {
            unsafe { webview.reload() };
        }
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SoguemPanelDelegate"]
    #[ivars = PanelState]
    struct PanelDelegate;

    unsafe impl NSObjectProtocol for PanelDelegate {}

    impl PanelDelegate {
        #[unsafe(method(respondsToSelector:))]
        fn responds(&self, selector: Sel) -> bool {
            responds_or_forwards(PanelDelegate::class_of(), &self.ivars().original, selector)
        }

        #[unsafe(method(forwardingTargetForSelector:))]
        fn forwarding_target(&self, _selector: Sel) -> *mut AnyObject {
            Retained::as_ptr(&self.ivars().original).cast_mut()
        }

        #[unsafe(method(webView:runOpenPanelWithParameters:initiatedByFrame:completionHandler:))]
        fn choose_files(
            &self,
            webview: &WKWebView,
            parameters: &WKOpenPanelParameters,
            _frame: &WKFrameInfo,
            finish: &DynBlock<dyn Fn(*mut NSArray<NSURL>)>,
        ) {
            let panel = NSOpenPanel::openPanel(self.mtm());
            let directories = unsafe { parameters.allowsDirectories() };
            panel.setAllowsMultipleSelection(unsafe { parameters.allowsMultipleSelection() });
            panel.setCanChooseDirectories(directories);
            panel.setCanCreateDirectories(directories);
            panel.setCanChooseFiles(!directories);
            let finish = finish.copy();
            let chosen = panel.clone();
            let page = webview.retain();
            let handler = RcBlock::new(move |response: NSModalResponse| {
                if response != NSModalResponseOK {
                    finish.call((ptr::null_mut(),));
                    return;
                }
                let urls = chosen.URLs();
                tell_paths(&page, &urls);
                finish.call((Retained::as_ptr(&urls).cast_mut(),));
            });
            match webview.window() {
                Some(window) => panel.beginSheetModalForWindow_completionHandler(&window, &handler),
                None => panel.beginWithCompletionHandler(&handler),
            }
        }
    }
);

impl PanelDelegate {
    fn new(mtm: MainThreadMarker, state: PanelState) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(state);
        unsafe { msg_send![super(this), init] }
    }

    fn class_of() -> &'static AnyClass {
        <Self as objc2::ClassType>::class()
    }
}

fn responds_or_forwards(class: &AnyClass, original: &AnyObject, selector: Sel) -> bool {
    class.responds_to(selector) || unsafe { msg_send![original, respondsToSelector: selector] }
}

fn tell_paths(webview: &WKWebView, urls: &NSArray<NSURL>) {
    let paths = urls.iter().filter_map(|url| url_path(&url)).map(PathBuf::from);
    let files = describe_files(paths);
    if files.is_empty() {
        return;
    }
    tell_page(webview, PATHS_CHANNEL, &files);
}

fn tell_page(webview: &WKWebView, channel: &str, value: &impl Serialize) {
    let script = event_script(channel, value);
    unsafe { webview.evaluateJavaScript_completionHandler(&NSString::from_str(&script), None) };
}

fn tell_pasteboard_files(webview: &WKWebView, pasteboard: &NSPasteboard) {
    let Some(items) = pasteboard.pasteboardItems() else { return };
    let urls = items.iter().filter_map(|item| item.stringForType(unsafe { NSPasteboardTypeFileURL })).filter_map(|url| NSURL::URLWithString(&url));
    let urls: Vec<_> = urls.collect();
    if !urls.is_empty() {
        tell_paths(webview, &NSArray::from_retained_slice(&urls));
    }
}

type DraggingEntered = extern "C-unwind" fn(&WKWebView, Sel, &AnyObject) -> usize;
type Paste = extern "C-unwind" fn(&WKWebView, Sel, *mut AnyObject);
type AcceptsFirstMouse = extern "C-unwind" fn(&WKWebView, Sel, Option<&NSEvent>) -> Bool;
type WillOpenMenu = extern "C-unwind" fn(&WKWebView, Sel, &NSMenu, Option<&NSEvent>);

static DRAGGING_ENTERED: OnceLock<Imp> = OnceLock::new();
static PASTE: OnceLock<Imp> = OnceLock::new();
static ACCEPTS_FIRST_MOUSE: OnceLock<Imp> = OnceLock::new();
static WILL_OPEN_MENU: OnceLock<Imp> = OnceLock::new();

extern "C-unwind" fn dragging_entered(webview: &WKWebView, selector: Sel, dragging: &AnyObject) -> usize {
    let pasteboard: Retained<NSPasteboard> = unsafe { msg_send![dragging, draggingPasteboard] };
    tell_pasteboard_files(webview, &pasteboard);
    let Some(original) = DRAGGING_ENTERED.get() else { return 0 };
    let original: DraggingEntered = unsafe { std::mem::transmute(*original) };
    original(webview, selector, dragging)
}

extern "C-unwind" fn paste(webview: &WKWebView, selector: Sel, sender: *mut AnyObject) {
    tell_pasteboard_files(webview, &NSPasteboard::generalPasteboard());
    let Some(original) = PASTE.get() else { return };
    let original: Paste = unsafe { std::mem::transmute(*original) };
    original(webview, selector, sender);
}

extern "C-unwind" fn accepts_first_mouse(webview: &WKWebView, selector: Sel, event: Option<&NSEvent>) -> Bool {
    let Some(original) = ACCEPTS_FIRST_MOUSE.get() else { return Bool::NO };
    let original: AcceptsFirstMouse = unsafe { std::mem::transmute(*original) };
    let accepted = original(webview, selector, event);
    if !accepted.as_bool()
        && let Some(event) = event
    {
        let point = webview.convertPoint_fromView(event.locationInWindow(), None);
        let zoom = unsafe { webview.pageZoom() };
        tell_page(webview, PRESS_BEHIND_CHANNEL, &PagePoint { x: point.x / zoom, y: point.y / zoom });
    }
    accepted
}

extern "C-unwind" fn will_open_menu(webview: &WKWebView, selector: Sel, menu: &NSMenu, event: Option<&NSEvent>) {
    if let Some(original) = WILL_OPEN_MENU.get() {
        let original: WillOpenMenu = unsafe { std::mem::transmute(*original) };
        original(webview, selector, menu, event);
    }
    menu.removeAllItems();
}

unsafe fn replace_method(class: &AnyClass, selector: Sel, replacement: Imp, types: &CStr, original: &OnceLock<Imp>) {
    if original.get().is_some() {
        return;
    }
    let Some(method) = class.instance_method(selector) else { return };
    if original.set(method.implementation()).is_ok() {
        unsafe { ffi::class_replaceMethod(ptr::from_ref(class).cast_mut(), selector, replacement, types.as_ptr()) };
    }
}

unsafe fn replace_methods(webview: &WKWebView) {
    let class: &AnyClass = unsafe { msg_send![webview, class] };
    unsafe {
        replace_method(class, sel!(draggingEntered:), std::mem::transmute::<DraggingEntered, Imp>(dragging_entered), c"Q@:@", &DRAGGING_ENTERED);
        replace_method(class, sel!(paste:), std::mem::transmute::<Paste, Imp>(paste), c"v@:@", &PASTE);
        replace_method(class, sel!(acceptsFirstMouse:), std::mem::transmute::<AcceptsFirstMouse, Imp>(accepts_first_mouse), c"B@:@", &ACCEPTS_FIRST_MOUSE);
        replace_method(class, sel!(willOpenMenu:withEvent:), std::mem::transmute::<WillOpenMenu, Imp>(will_open_menu), c"v@:@@", &WILL_OPEN_MENU);
    }
}

static NAVIGATION_KEY: u8 = 0;
static PANEL_KEY: u8 = 0;

unsafe fn keep_with(owner: &AnyObject, key: &'static u8, value: &AnyObject) {
    let key: *const c_void = ptr::from_ref(key).cast();
    unsafe { ffi::objc_setAssociatedObject(ptr::from_ref(owner).cast_mut(), key, ptr::from_ref(value).cast_mut(), ffi::OBJC_ASSOCIATION_RETAIN_NONATOMIC) };
}

pub fn hook_webview(window: &WebviewWindow, crash_label: &'static str, page: Url) -> tauri::Result<()> {
    window.with_webview(move |platform| {
        let Some(mtm) = MainThreadMarker::new() else { return };
        unsafe {
            let webview = &*platform.inner().cast::<WKWebView>();
            if let Some(original) = webview.navigationDelegate() {
                let original = Retained::cast_unchecked::<AnyObject>(original);
                let state = NavigationState { original, page, recovery: RendererRecovery::new(crash_label) };
                let delegate = NavigationDelegate::new(mtm, state);
                keep_with(webview, &NAVIGATION_KEY, &delegate);
                let _: () = msg_send![webview, setNavigationDelegate: &*delegate];
            }
            if let Some(original) = webview.UIDelegate() {
                let original = Retained::cast_unchecked::<AnyObject>(original);
                let delegate = PanelDelegate::new(mtm, PanelState { original });
                keep_with(webview, &PANEL_KEY, &delegate);
                let _: () = msg_send![webview, setUIDelegate: &*delegate];
            }
            replace_methods(webview);
            set_preferences(webview);
        }
    })
}

pub fn show_window_colour(window: &WebviewWindow) -> tauri::Result<()> {
    window.with_webview(|platform| unsafe {
        let webview = &*platform.inner().cast::<WKWebView>();
        webview.setValue_forKey(Some(&NSNumber::numberWithBool(false)), ns_string!("drawsBackground"));
    })
}

pub fn reload_from_origin(window: &WebviewWindow) -> tauri::Result<()> {
    window.with_webview(|platform| {
        let webview = unsafe { &*platform.inner().cast::<WKWebView>() };
        unsafe { webview.reloadFromOrigin() };
    })
}
