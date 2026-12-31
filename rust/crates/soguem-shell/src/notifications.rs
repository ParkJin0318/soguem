use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use block2::{DynBlock, RcBlock};
use jskit::time;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, DefinedClass, define_class, msg_send};
use objc2_foundation::{NSArray, NSBundle, NSDictionary, NSError, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotification, UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationResponse,
    UNNotificationSound, UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};
use serde::Deserialize;
use tauri::{AppHandle, Manager};

use crate::main_window::show_main_window;
use crate::shell::{MAIN_LABEL, Shell, send_to_page};

const ID_KEY: &str = "id";
const GROUP_KEY: &str = "group";

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationPayload {
    pub id: String,
    pub title: String,
    pub body: String,
    #[serde(default)]
    pub group: Option<String>,
}

#[derive(Default)]
pub struct Notifications {
    groups: Mutex<HashMap<String, String>>,
    sent: AtomicU64,
}

impl Notifications {
    fn groups(&self) -> MutexGuard<'_, HashMap<String, String>> {
        self.groups.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn forget(&self, group: &str, request: &str) {
        let mut groups = self.groups();
        if groups.get(group).is_some_and(|shown| shown == request) {
            groups.remove(group);
        }
    }

    fn next_request(&self) -> String {
        format!("{}-{}", time::now_ms(), self.sent.fetch_add(1, Ordering::Relaxed))
    }
}

struct DelegateState {
    app: AppHandle,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "SoguemNotificationDelegate"]
    #[ivars = DelegateState]
    struct NotificationDelegate;

    unsafe impl NSObjectProtocol for NotificationDelegate {}

    unsafe impl UNUserNotificationCenterDelegate for NotificationDelegate {
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _center: &UNUserNotificationCenter,
            _notification: &UNNotification,
            present: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            present.call((UNNotificationPresentationOptions::Banner | UNNotificationPresentationOptions::List | UNNotificationPresentationOptions::Sound,));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn received(&self, _center: &UNUserNotificationCenter, response: &UNNotificationResponse, finish: &DynBlock<dyn Fn()>) {
            let request = response.notification().request();
            let info = request.content().userInfo();
            let text =
                |key: &str| info.objectForKey(&NSString::from_str(key)).and_then(|value| value.downcast::<NSString>().ok()).map(|value| value.to_string());
            clicked(&self.ivars().app, request.identifier().to_string(), text(ID_KEY), text(GROUP_KEY));
            finish.call(());
        }
    }
);

fn clicked(app: &AppHandle, request: String, id: Option<String>, group: Option<String>) {
    let owner = app.clone();
    let shown = app.run_on_main_thread(move || {
        show_main_window(&owner);
        if let Some(id) = id {
            send_to_page(&owner, MAIN_LABEL, "notification-clicked", &id);
        }
        if let Some(group) = group {
            owner.state::<Shell>().notifications.forget(&group, &request);
        }
    });
    if let Err(error) = shown {
        jskit::console_error!("{error}");
    }
}

fn supported() -> bool {
    let bundle = NSBundle::mainBundle();
    bundle.bundleIdentifier().is_some() && bundle.bundlePath().to_string().ends_with(".app")
}

pub fn receive_clicks(app: &AppHandle) {
    if !supported() {
        return;
    }
    let delegate = NotificationDelegate::alloc().set_ivars(DelegateState { app: app.clone() });
    let delegate: Retained<NotificationDelegate> = unsafe { msg_send![super(delegate), init] };
    UNUserNotificationCenter::currentNotificationCenter().setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    std::mem::forget(delegate);
}

pub fn close_notifications(app: &AppHandle, group: &str) {
    if let Some(request) = app.state::<Shell>().notifications.groups().remove(group) {
        withdraw(&request);
    }
}

fn withdraw(request: &str) {
    let identifiers = NSArray::from_retained_slice(&[NSString::from_str(request)]);
    let center = UNUserNotificationCenter::currentNotificationCenter();
    center.removePendingNotificationRequestsWithIdentifiers(&identifiers);
    center.removeDeliveredNotificationsWithIdentifiers(&identifiers);
}

pub fn notify(app: &AppHandle, payload: &NotificationPayload) {
    if !supported() {
        return;
    }
    let shell = app.state::<Shell>();
    let request = shell.notifications.next_request();
    if let Some(group) = &payload.group
        && let Some(previous) = shell.notifications.groups().insert(group.clone(), request.clone())
    {
        withdraw(&previous);
    }
    let request = notification_request(&request, payload);
    let add = RcBlock::new(move |_granted: Bool, _error: *mut NSError| {
        let failed = RcBlock::new(|error: *mut NSError| {
            if let Some(error) = unsafe { error.as_ref() } {
                jskit::console_error!("알림을 띄우지 못했습니다: {}", error.localizedDescription());
            }
        });
        UNUserNotificationCenter::currentNotificationCenter().addNotificationRequest_withCompletionHandler(&request, Some(&failed));
    });
    let options = UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound | UNAuthorizationOptions::Badge;
    UNUserNotificationCenter::currentNotificationCenter().requestAuthorizationWithOptions_completionHandler(options, &add);
}

fn notification_request(identifier: &str, payload: &NotificationPayload) -> Retained<UNNotificationRequest> {
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(&payload.title));
    content.setBody(&NSString::from_str(&payload.body));
    content.setSound(Some(&UNNotificationSound::defaultSound()));
    let mut entries = vec![(NSString::from_str(ID_KEY), NSString::from_str(&payload.id))];
    entries.extend(payload.group.as_deref().map(|group| (NSString::from_str(GROUP_KEY), NSString::from_str(group))));
    let keys: Vec<&NSString> = entries.iter().map(|(key, _)| &**key).collect();
    let values: Vec<&NSString> = entries.iter().map(|(_, value)| &**value).collect();
    let info = NSDictionary::<NSString, NSString>::from_slices(&keys, &values);
    unsafe { content.setUserInfo(info.cast_unchecked::<AnyObject, AnyObject>()) };
    UNNotificationRequest::requestWithIdentifier_content_trigger(&NSString::from_str(identifier), &content, None)
}
