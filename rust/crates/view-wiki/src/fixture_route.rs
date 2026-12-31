use ui_base::prelude::*;

pub fn wiki_fixture_requested() -> bool {
    window().location().hash().is_ok_and(|hash| hash.starts_with("#/wiki/fixture"))
}
