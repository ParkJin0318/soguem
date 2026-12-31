use std::rc::Rc;

use jskit::{text, value};

use crate::app::client::{call_app, reply_of};
use crate::app::protocol::{APP_OPERATIONS, AppAgentPackState, AppPackLinkState, AppPackLinks};
use crate::core::command::{CommandDef, Ctx, NamespaceDef};
use crate::core::output::{Renderable, emit};

fn pack_line(name: &str, width: usize, label: &str, detail: Option<&String>) -> String {
    let detail = detail.map(|detail| format!(" — {detail}")).unwrap_or_default();
    format!("  {}  {label}{detail}", text::pad_end(name, width, ' '))
}

fn marked<'a>(mark: &'a str, entries: Option<&'a Vec<String>>) -> impl Iterator<Item = String> + 'a {
    entries.into_iter().flatten().map(move |entry| format!("{mark}  {entry}"))
}

fn links_text(value: &AppPackLinks) -> String {
    let root = if value.packs_root.is_empty() { "(모름 — 앱 설정의 soguem 레포를 확인하세요)" } else { &value.packs_root };
    let mut lines = vec![format!("링크 자리  {}", value.skills_dir), format!("팩 자리  {root}")];
    if !value.rows.is_empty() {
        lines.push(String::new());
        let width = value.rows.iter().map(|row| text::len(&row.name)).max().unwrap_or(0);
        lines.extend(value.rows.iter().map(|row| pack_line(&row.name, width, &row.label, row.detail.as_ref())));
    }
    lines.extend(marked("만듦", value.created.as_ref()));
    lines.extend(marked("지움", value.removed.as_ref()));
    lines.extend(marked("지울 링크", Some(&value.stale)));
    lines.extend(marked("실패", value.failed.as_ref()));
    let agents = value.agents.as_deref().unwrap_or_default();
    for other in agents {
        lines.extend([String::new(), format!("{} 의 플러그인 자리  {}", other.agent, other.directory)]);
        let span = other.rows.iter().map(|row| text::len(&row.name)).max().unwrap_or(0);
        lines.extend(other.rows.iter().map(|row| pack_line(&row.name, span, &row.label, row.detail.as_ref())));
        lines.extend(marked("지음", other.created.as_ref()));
        lines.extend(marked("거둠", other.removed.as_ref()));
        lines.extend(marked("실패", other.failed.as_ref()));
    }
    let agents_wait = || agents.iter().flat_map(|other| &other.rows).any(|row| matches!(row.state, AppAgentPackState::Missing | AppAgentPackState::Stale));
    let links_wait = value.rows.iter().any(|row| row.state == AppPackLinkState::Missing) || !value.stale.is_empty();
    if value.created.is_none() && (links_wait || agents_wait()) {
        lines.extend([String::new(), "맞추려면 soguem packs link".to_owned()]);
    }
    lines.join("\n")
}

fn status() -> CommandDef {
    CommandDef::new(
        "status",
        "터미널 에이전트에 싣는 팩(claude 의 ~/.claude/skills/<팩> 링크·agy 의 플러그인)의 지금을 본다",
        "soguem packs status",
        |ctx: Rc<Ctx>| async move {
            let value = call_app(APP_OPERATIONS.packs_status, &value!({})).await?;
            emit(Renderable::new("packs-status", value, links_text).summary(|d| format!("팩 {}개", d.rows.len())), &ctx.out)
        },
    )
    .details("팩마다 실림·링크 없음·끔(앱 설정)·앱 세션에만·막힘(같은 이름의 다른 것)을 보인다. 아무것도 바꾸지 않는다.")
    .examples(&["soguem packs status", "soguem packs status --format json"])
}

fn link() -> CommandDef {
    CommandDef::new(
        "link",
        "서버에 팩 링크를 맞추게 한다 — 켠 팩은 만들고 끈 팩·없어진 팩의 링크는 지운다",
        "soguem packs link",
        |ctx: Rc<Ctx>| async move {
            let data = call_app(APP_OPERATIONS.packs_link, &value!({})).await?;
            let value: AppPackLinks = reply_of(&data)?;
            let count = |entries: &Option<Vec<String>>| entries.as_ref().map_or(0, Vec::len);
            emit(
                Renderable::new("packs-link", data, links_text).summary(|d| format!("만듦 {} · 지움 {}", count(&d.created), count(&d.removed))),
                &ctx.out,
            )?;
            if count(&value.failed) > 0 || value.agents.iter().flatten().any(|other| count(&other.failed) > 0) {
                ctx.exit_code.set(Some(1));
            }
            Ok(())
        },
    )
    .details(
        "서버가 기동 때와 설정을 저장할 때 스스로 하는 일을 지금 한다. 지우는 것은 팩 이름(soguem·soguem-…)이고 어떤 레포의 packs/ 의 같은 이름 폴더를 가리키는 링크와 이름을 바꾸기 전의 soguem-pack- 링크뿐이다 — 진짜 폴더와 남이 만든 링크는 건드리지 않는다. 설치 스크립트가 끝에 부른다.",
    )
    .examples(&["soguem packs link", "soguem packs link --format json"])
    .writes_app()
}

pub fn packs_namespace() -> NamespaceDef {
    NamespaceDef {
        name: "packs".to_owned(),
        summary: "앱 밖 터미널 에이전트(claude·agy)에 싣는 스킬 팩 — 상태·맞추기".to_owned(),
        commands: vec![status(), link()],
    }
}
