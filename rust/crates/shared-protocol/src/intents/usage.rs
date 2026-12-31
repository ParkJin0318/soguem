use zodlite::{boolean, enumeration, object, shape};

use crate::protocol::*;

intents! {
    "usage.refresh" => UsageRefresh(UsageRefreshArgs) -> () = object(shape! { "force": boolean().optional() });
    "usage.tokens" => UsageTokens(UsageTokensArgs) -> UsageTokensValue = object(shape! { "range": enumeration(USAGE_RANGES) });
}
