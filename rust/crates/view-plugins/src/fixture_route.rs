pub fn plugins_fixture_requested() -> bool {
    ui_base::window().location().hash().is_ok_and(|hash| hash.starts_with("#/plugins/fixture"))
}
