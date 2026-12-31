use zodlite::{object, shape, string};

use super::{by_id, none};
use crate::protocol::*;
use crate::wire::NoArgs;

intents! {
    "plugins.refresh" => PluginsRefresh(NoArgs) -> () = none();
    "plugins.document" => PluginsDocument(PluginDocumentArgs) -> PluginDocumentValue = by_id();
    "plugins.search" => PluginsSearch(PluginSearchArgs) -> Vec<String> = object(shape! { "query": string() });
}
