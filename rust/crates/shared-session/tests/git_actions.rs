use shared_session::COMMIT_PROMPT;

#[test]
fn 커밋_지시는_데스크톱과_같은_문장이다() {
    assert_eq!(COMMIT_PROMPT, "Commit the working tree changes with a sensible message.");
}
