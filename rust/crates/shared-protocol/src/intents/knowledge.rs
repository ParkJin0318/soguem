use zodlite::{array, boolean, enumeration, number, object, shape, string};

use crate::protocol::*;

intents! {
    "knowledge.search" => KnowledgeSearch(KnowledgeSearchArgs) -> KnowledgeSearchValue = object(shape! {
        "query": string(),
        "sources": array(enumeration(KNOWLEDGE_SOURCES)).optional(),
        "k": number().int().positive().max(50).optional(),
        "rerank": boolean().optional(),
        "fresh": boolean().optional(),
        "within": string().optional(),
    });
    "knowledge.get" => KnowledgeGet(KnowledgeGetArgs) -> Option<KnowledgeDocumentValue> = object(shape! {
        "id": string(), "offset": number().int().nonnegative().optional(),
    });
}
