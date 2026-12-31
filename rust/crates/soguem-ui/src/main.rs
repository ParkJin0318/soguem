fn main() {
    ui_base::report_panics();
    ui_base::apply_stored_theme();
    ui_base::ui::boot_locale();
    soguem_ui::crash::offer_reload_on_panic();
    soguem_ui::start::start();
}
