use std::fs::OpenOptions;
use std::io::{ErrorKind, Write};
use std::rc::Rc;

use jskit::{Num, Value, json, text, value};

use crate::app::client::{call_app, reply_of};
use crate::app::format::{duration_text, local_time, require_id, short_id};
use crate::app::protocol::{APP_MEETING_PARTS, APP_OPERATIONS, AppMeeting, AppMeetingDocument, AppMeetingExport};
use crate::core::command::{CommandDef, Ctx, FlagSpec, NamespaceDef, absolute_path, assert_confirmed, given};
use crate::core::errors::{fs_error, usage_error, wt_error};
use crate::core::output::{Renderable, Row, TABLE_CELL_WIDTH, emit, render_table};

const DEFAULT_LIMIT: f64 = 20.0;

fn started(meeting: &AppMeeting) -> String {
    local_time(meeting.started_at.as_deref().unwrap_or(&meeting.scheduled_at))
}

fn length(meeting: &AppMeeting) -> Option<String> {
    meeting.duration_seconds.map(|seconds| duration_text(Some(seconds.0)))
}

fn row(meeting: &AppMeeting) -> Row {
    let cells = [
        ("id", short_id(&meeting.id).to_owned()),
        ("at", started(meeting)),
        ("length", length(meeting).unwrap_or_default()),
        ("status", meeting.status.to_string()),
        ("title", meeting.title.clone()),
    ];
    cells.into_iter().map(|(key, value)| (key.to_owned(), Value::from(value))).collect()
}

fn length_mark(meeting: &AppMeeting) -> String {
    length(meeting).map(|length| format!(" · {length}")).unwrap_or_default()
}

fn header(document: &AppMeetingDocument) -> Vec<String> {
    let meeting = &document.meeting;
    let speakers: Vec<String> = document
        .speakers
        .iter()
        .map(|speaker| match speaker.name.as_ref().filter(|name| !name.is_empty()) {
            Some(name) => format!("{name}({})", speaker.label),
            None => speaker.label.clone(),
        })
        .collect();
    let mut lines =
        vec![format!("# {}", meeting.title), format!("id: {}", meeting.id), format!("{}{} · {}", started(meeting), length_mark(meeting), meeting.status)];
    if !speakers.is_empty() {
        lines.push(format!("화자: {}", speakers.join(", ")));
    }
    lines
}

fn list() -> CommandDef {
    CommandDef::new(
        "list",
        "미팅을 최근 순으로 나열한다 (검색어를 주면 지식 검색이 찾은 순위가 먼저, 그다음 제목·요약·전사에 낱말이 나온 미팅)",
        "soguem meeting list [검색어] [-n 20]",
        |ctx: Rc<Ctx>| async move {
            let query = ctx.positional.join(" ");
            let query = text::trim(&query);
            let args = given([
                ("query", (!query.is_empty()).then(|| Value::from(query))),
                ("limit", Some(json::to_value(Num::from(ctx.out.limit.unwrap_or(DEFAULT_LIMIT))))),
            ]);
            let meetings = call_app(APP_OPERATIONS.meeting_list, &args).await?;
            let compact = |d: &Vec<AppMeeting>| {
                if d.is_empty() {
                    return "미팅이 없습니다.".to_owned();
                }
                render_table(&d.iter().map(row).collect::<Vec<_>>(), Some(&["id", "at", "length", "status", "title"]), TABLE_CELL_WIDTH)
            };
            let line = |meeting: &AppMeeting| format!("- **{}** `{}` — {}{}", meeting.title, short_id(&meeting.id), started(meeting), length_mark(meeting));
            emit(
                Renderable::new("meeting-list", meetings, compact)
                    .summary(|d| format!("미팅 {}개", d.len()))
                    .md(|d| d.iter().map(line).collect::<Vec<_>>().join("\n")),
                &ctx.out,
            )
        },
    )
    .examples(&["soguem meeting list", "soguem meeting list 릴리스 일정 -n 5", "soguem meeting list --format json"])
}

fn show() -> CommandDef {
    CommandDef::new("show", "미팅의 요약이나 전사를 보여 준다", "soguem meeting show <id> [--part summary|transcript|all]", |ctx: Rc<Ctx>| async move {
        let id = require_id(&ctx, "soguem meeting show 1A2B3C4D")?;
        let part = ctx.flags.choice("part", APP_MEETING_PARTS)?.unwrap_or_else(|| "summary".to_owned());
        let document = call_app(APP_OPERATIONS.meeting_show, &value!({ "id": id, "part": part })).await?;
        let empty = if part == "transcript" { "(전사가 없습니다)" } else { "(요약이 없습니다)" };
        let compact = |d: &AppMeetingDocument| {
            let mut lines = header(d);
            lines.push(String::new());
            lines.push(if text::trim(&d.text).is_empty() { empty.to_owned() } else { d.text.clone() });
            lines.join("\n")
        };
        emit(Renderable::new("meeting-show", document, compact).whole(), &ctx.out)
    })
    .details("요약은 앱에 저장된 것이다. 전사는 지금 붙인 화자 이름으로 다시 그린 것이다. 길면 파일로 스풀된다.")
    .flags(vec![FlagSpec::string("part", "보일 부분").choices(APP_MEETING_PARTS).default_value("summary")])
    .examples(&["soguem meeting show 1A2B3C4D", "soguem meeting show 1A2B3C4D --part transcript"])
}

fn export() -> CommandDef {
    CommandDef::new(
        "export",
        "미팅 하나를 markdown 파일 한 장으로 내보낸다",
        "soguem meeting export <id> [--out <파일>] [--force]",
        |ctx: Rc<Ctx>| async move {
            let id = require_id(&ctx, "soguem meeting export 1A2B3C4D")?;
            let reply = call_app(APP_OPERATIONS.meeting_export, &value!({ "id": id })).await?;
            let exported: AppMeetingExport = reply_of(&reply)?;
            let path = absolute_path(&ctx.flags.str("out")?.unwrap_or(exported.file_name))?;
            let end = if exported.markdown.ends_with('\n') { "" } else { "\n" };
            let force = ctx.flags.bool("force")?;
            let mut options = OpenOptions::new();
            options.write(true);
            if force {
                options.create(true).truncate(true)
            } else {
                options.create_new(true)
            };
            options.open(&path).and_then(|mut file| file.write_all(format!("{}{end}", exported.markdown).as_bytes())).map_err(|error| {
                if error.kind() == ErrorKind::AlreadyExists {
                    wt_error(&format!("이미 있는 파일입니다: {path}"), Some("다른 --out 을 주거나 --force 로 덮어쓰세요."))
                } else {
                    fs_error(&error, "open", &path)
                }
            })?;
            let shown = format!("내보냈습니다: {path}");
            let data = value!({ "path": path, "meeting": reply["meeting"].clone() });
            emit(Renderable::new("meeting-export", data, move |_: &Value| shown.clone()), &ctx.out)
        },
    )
    .details(
        "머리(일시·길이·화자)·요약·전사를 한 장에 쓴다. --out 이 없으면 지금 디렉터리에 「날짜-제목.md」로 쓴다. \
         있는 파일은 덮지 않는다(--force 로 덮는다). 앱의 미팅은 그대로 두고, 내보낸 파일은 앱이 따라가지 않는다.",
    )
    .flags(vec![FlagSpec::string("out", "이 파일에 쓴다"), FlagSpec::boolean("force", "있는 파일을 덮어쓴다")])
    .examples(&["soguem meeting export 1A2B3C4D", "soguem meeting export 1A2B3C4D --out ~/Downloads/주간.md"])
}

fn rename() -> CommandDef {
    CommandDef::new("rename", "미팅 제목을 바꾼다", "soguem meeting rename <id> <새 제목>", |ctx: Rc<Ctx>| async move {
        let id = require_id(&ctx, "soguem meeting rename 1A2B3C4D 새 제목")?;
        let title = ctx.positional.get(1..).unwrap_or_default().join(" ");
        let title = text::trim(&title);
        if title.is_empty() {
            return Err(usage_error("새 제목이 필요합니다.", Some("예: soguem meeting rename 1A2B3C4D 주간 릴리스 점검")));
        }
        let meeting = call_app(APP_OPERATIONS.meeting_rename, &value!({ "id": id, "title": title })).await?;
        emit(Renderable::new("meeting-rename", meeting, |d: &AppMeeting| format!("{}  {}", short_id(&d.id), d.title)), &ctx.out)
    })
    .examples(&["soguem meeting rename 1A2B3C4D 주간 릴리스 점검"])
    .writes_app()
}

fn speaker() -> CommandDef {
    CommandDef::new("speaker", "화자 라벨에 이름을 붙인다", "soguem meeting speaker <id> <라벨> <이름> | --clear", |ctx: Rc<Ctx>| async move {
        let id = require_id(&ctx, "soguem meeting speaker 1A2B3C4D 상대1 홍길동")?;
        let label = ctx.positional.get(1).filter(|label| !label.is_empty());
        let name = ctx.positional.get(2..).unwrap_or_default().join(" ");
        let name = text::trim(&name);
        let clear = ctx.flags.bool("clear")?;
        let Some(label) = label.filter(|_| name.is_empty() == clear) else {
            return Err(usage_error("라벨과 이름, 또는 라벨과 --clear 가 필요합니다.", Some("예: soguem meeting speaker 1A2B3C4D 상대1 홍길동")));
        };
        let args = value!({ "id": id, "label": label, "name": if clear { "" } else { name } });
        let document = call_app(APP_OPERATIONS.meeting_rename_speaker, &args).await?;
        emit(Renderable::new("meeting-speaker", document, |d: &AppMeetingDocument| header(d).join("\n")), &ctx.out)
    })
    .details("라벨은 meeting show 의 「화자」 줄에 괄호로 보인다(나·상대1·화자1). 전사가 새 이름으로 다시 그려진다.")
    .flags(vec![FlagSpec::boolean("clear", "붙인 이름을 지우고 라벨로 되돌린다")])
    .examples(&["soguem meeting speaker 1A2B3C4D 상대1 홍길동", "soguem meeting speaker 1A2B3C4D 상대1 --clear"])
    .writes_app()
}

fn remove() -> CommandDef {
    CommandDef::new("delete", "미팅을 지운다", "soguem meeting delete <id> --confirm", |ctx: Rc<Ctx>| async move {
        let id = require_id(&ctx, "soguem meeting delete 1A2B3C4D --confirm")?;
        let document: AppMeetingDocument = reply_of(&call_app(APP_OPERATIONS.meeting_show, &value!({ "id": id })).await?)?;
        assert_confirmed(&ctx, "미팅 삭제 — 녹음 파일까지 (되돌릴 수 없음)", Some(&header(&document).join("\n")))?;
        let meeting = call_app(APP_OPERATIONS.meeting_delete, &value!({ "id": document.meeting.id })).await?;
        emit(Renderable::new("meeting-delete", meeting, |d: &AppMeeting| format!("지웠습니다: {}  {}", short_id(&d.id), d.title)), &ctx.out)
    })
    .details("녹음 파일까지 지우고 되돌릴 수 없다. 내보낸 markdown 파일은 지우지 않는다. 녹음 중인 미팅은 지우지 않는다.")
    .mutating()
}

pub fn meeting_namespace() -> NamespaceDef {
    NamespaceDef {
        name: "meeting".to_owned(),
        summary: "soguem 앱의 미팅 녹음·요약·전사 (앱이 떠 있어야 한다)".to_owned(),
        commands: vec![list(), show(), export(), rename(), speaker(), remove()],
    }
}
