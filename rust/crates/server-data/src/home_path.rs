use shared_base::tilde_expanded;

use crate::sys::homedir;

pub fn expand_tilde(path: &str) -> String {
    tilde_expanded(path, &homedir())
}
