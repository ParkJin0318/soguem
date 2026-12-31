use indexmap::IndexMap;

use super::command::{FlagSpec, aliases_of};

pub fn global_flags() -> Vec<FlagSpec> {
    vec![
        FlagSpec::string("format", "출력 형식").alias("f").choices(&["compact", "json", "md"]).default_value("compact"),
        FlagSpec::list("fields", "json 출력에서 남길 필드 (점 경로 a.b.c)"),
        FlagSpec::number("limit", "결과 개수 상한").alias("n"),
        FlagSpec::number("spool-threshold", "이 줄 수를 넘으면 파일로 저장 후 경로만 출력").default_value("800"),
        FlagSpec::boolean("no-spool", "스풀 비활성 (전체를 그대로 출력)"),
        FlagSpec::boolean("confirm", "쓰기 커맨드를 실제로 실행 (없으면 dry-run)"),
        FlagSpec::boolean("dry-run", "쓰기 커맨드를 강제로 dry-run"),
        FlagSpec::boolean("quiet", "보조 안내문 억제").alias("q"),
        FlagSpec::boolean("help", "도움말").alias("h"),
        FlagSpec::boolean("version", "버전").alias("V"),
    ]
}

pub fn global_aliases() -> IndexMap<String, String> {
    aliases_of(&global_flags())
}
