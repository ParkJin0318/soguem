use shared_protocol::{SHELL_DATA_FOLDER, folder_key, shell_data_folder};

const LIVE: &str = "/Users/a/Library/Application Support/soguem";

#[test]
fn 실데이터_서버에_붙는_창만_맨_이름을_쓴다_설치본의_창_상태를_그대로_잇는다() {
    assert_eq!(shell_data_folder(LIVE, LIVE), SHELL_DATA_FOLDER);
}

#[test]
fn 다른_데이터_폴더의_창은_폴더_열쇠를_붙여_설치본의_단일_실행_잠금과_저장소를_나눈다() {
    let dev = "/Users/a/Library/Application Support/soguem-dev";
    let sandbox = "/tmp/sandbox-home";
    assert_eq!(shell_data_folder(dev, LIVE), format!("{SHELL_DATA_FOLDER}.{}", folder_key(dev)));
    assert_ne!(shell_data_folder(sandbox, LIVE), shell_data_folder(dev, LIVE));
}
