use soguem_tools::app::client::relaunch_without_loopback_proxy;
use soguem_tools::core::io::process_io;
use soguem_tools::core::paths::process_env;
use soguem_tools::run::run;

fn main() {
    let argv: Vec<String> = std::env::args_os().map(|arg| arg.to_string_lossy().into_owned()).collect();
    if let Some(code) = relaunch_without_loopback_proxy(&process_env(), &argv) {
        std::process::exit(code);
    }
    jskit::rt::run(async move {
        let code = run(argv.get(1..).unwrap_or_default(), process_io()).await;
        std::process::exit(code)
    })
}
