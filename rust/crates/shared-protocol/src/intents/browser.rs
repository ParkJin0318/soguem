use zodlite::{boolean, enumeration, number, object, shape, string};

use super::{by_id, none};
use crate::protocol::*;
use crate::wire::{IDArgs, NoArgs};

intents! {
    "browser.refresh" => BrowserRefresh(NoArgs) -> BrowserStatusValue = none();
    "browser.navigate" => BrowserNavigate(BrowserNavigateArgs) -> () = object(shape! { "id": string(), "url": string() });
    "browser.history" => BrowserHistory(BrowserHistoryArgs) -> () = object(shape! { "id": string(), "action": enumeration(BrowserHistoryAction::ALL) });
    "browser.tab.new" => BrowserTabNew(BrowserTabNewArgs) -> () = object(shape! { "id": string(), "url": string().optional() });
    "browser.tab.select" => BrowserTabSelect(BrowserTabSelectArgs) -> () = object(shape! { "id": string(), "tab": string() });
    "browser.tab.close" => BrowserTabClose(BrowserTabCloseArgs) -> () = object(shape! { "id": string(), "tab": string() });
    "browser.viewport" => BrowserViewport(BrowserViewportArgs) -> () = object(shape! {
        "id": string(),
        "width": number().int().min(200).max(4000),
        "height": number().int().min(200).max(4000),
        "scale": number().min(1).max(3),
    });
    "browser.pick" => BrowserPick(IDArgs) -> Option<BrowserPickedElement> = by_id();
    "browser.allowDomain" => BrowserAllowDomain(BrowserAllowDomainArgs) -> () = object(shape! { "host": string(), "allow": boolean() });
}
