use shared_base::tilde_expanded;

const HOME: &str = "/Users/dev";

#[test]
fn 물결표와_그_아래만_홈으로_편다() {
    assert_eq!(tilde_expanded("~", HOME), "/Users/dev");
    assert_eq!(tilde_expanded("~/work/repo", HOME), "/Users/dev/work/repo");
    assert_eq!(tilde_expanded("~/", HOME), "/Users/dev/");
}

#[test]
fn 다른_사용자의_홈_가운데의_물결표_절대와_상대_경로는_그대로_둔다() {
    for path in ["~other/work", "/tmp/~/x", "a/~", "/abs", "rel/path", ""] {
        assert_eq!(tilde_expanded(path, HOME), path);
    }
}
