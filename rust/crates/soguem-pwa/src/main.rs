fn main() {
    ui_base::report_panics();
    ui_base::ui::boot_locale();
    soguem_pwa::crash::offer_reload_after_panic();
    soguem_pwa::start::start();
}
