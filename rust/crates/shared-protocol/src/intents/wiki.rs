use zodlite::{Schema, boolean, enumeration, number, object, shape, string};

use super::{by_id, none};
use crate::protocol;
use crate::protocol::*;
use crate::wire::NoArgs;

fn link() -> Schema {
    object(shape! { "from": string(), "href": string() })
}

intents! {
    "wiki.refresh" => WikiRefresh(NoArgs) -> () = none();
    "wiki.page" => WikiPage(WikiPageArgs) -> WikiPageValue = by_id();
    "wiki.image" => WikiImage(WikiImageArgs) -> WikiImageValue = link();
    "wiki.search" => WikiSearch(WikiSearchArgs) -> Vec<WikiSearchHitValue> = object(shape! {
        "query": string(), "limit": number().int().positive().optional(), "rerank": boolean().optional(),
    });
    "wiki.graph" => WikiGraph(WikiGraphArgs) -> WikiGraphValue = object(shape! {
        "scope": enumeration(WikiGraphScope::ALL).optional(), "includeUnresolved": boolean().optional(),
        "includeOrphans": boolean().optional(), "search": string().optional(),
    });
    "wiki.resolveLink" => WikiResolveLink(WikiResolveLinkArgs) -> WikiLinkResolution = link();
    "wiki.preview" => WikiPreview(WikiResolveLinkArgs) -> protocol::WikiLinkPreview = link();
}
