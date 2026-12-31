use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol};
use objc2::{ClassType, msg_send, sel};
use objc2_foundation::{NSArray, NSNumber, NSObjectNSKeyValueCoding, NSString, ns_string};
use objc2_web_kit::{WKPreferences, WKWebView};

const SCROLLER_BOUNCE: &str = "RubberBandingForSubScrollableRegionsEnabled";
const NO_EDGES: usize = 0;

pub fn set_preferences(webview: &WKWebView) {
    let preferences = unsafe { webview.configuration().preferences() };
    unsafe { preferences.setValue_forKey(Some(&NSNumber::numberWithBool(true)), ns_string!("javaScriptCanAccessClipboard")) };
    if webview.respondsToSelector(sel!(_setRubberBandingEnabled:)) {
        let _: () = unsafe { msg_send![webview, _setRubberBandingEnabled: NO_EDGES] };
    }
    switch_off(&preferences, SCROLLER_BOUNCE);
}

fn switch_off(preferences: &WKPreferences, wanted: &str) {
    let class = WKPreferences::class();
    if class.class_method(sel!(_features)).is_none() || !preferences.respondsToSelector(sel!(_setEnabled:forFeature:)) {
        return;
    }
    let features: Retained<NSArray<AnyObject>> = unsafe { msg_send![class, _features] };
    let found = features.iter().find(|feature| {
        let key: Retained<NSString> = unsafe { msg_send![&**feature, key] };
        key.to_string() == wanted
    });
    if let Some(feature) = found {
        let _: () = unsafe { msg_send![preferences, _setEnabled: false, forFeature: &*feature] };
    }
}
