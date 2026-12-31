use std::rc::Rc;

use jskit::Result;
use jskit::rt::{AbortSignal, LocalFuture};
use soguem_tools::app::gateway::wiki::{WIKI_SETUP_GROUPS, WikiSetupGroup};

use super::python::{PythonTool, ToolRunOptions, run_tool, tools_folder, tools_folder_path};
use crate::sys;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WikiPrepareStep {
    pub group: WikiSetupGroup,
    pub tool: PythonTool,
    pub args: &'static [&'static str],
    pub label: &'static str,
}

pub const WIKI_PREPARE_STEPS: [WikiPrepareStep; 4] = [
    WikiPrepareStep { group: WikiSetupGroup::Extract, tool: PythonTool::DocExtract, args: &["--prepare"], label: "문서 추출(OCR) 환경과 모델" },
    WikiPrepareStep { group: WikiSetupGroup::Extract, tool: PythonTool::MlxVlmServer, args: &["--help"], label: "OCR 모델 서버 환경" },
    WikiPrepareStep { group: WikiSetupGroup::Transcribe, tool: PythonTool::Transcribe, args: &["--prepare"], label: "전사 모델" },
    WikiPrepareStep { group: WikiSetupGroup::Web, tool: PythonTool::IngestHelper, args: &["--help"], label: "웹 원본 넣기 환경" },
];

pub const WIKI_TOOLS_SETUP_NOTE: &str = "문서 추출(PaddleOCR-VL)·전사(TinyASR)·웹 원본 넣기의 python 환경(2GB 가까이)을 만들고 \
OCR 모델(약 900MB)과 전사 모델(약 40MB)을 받습니다. uv 가 없으면 Homebrew 로 함께 설치합니다. 처음엔 몇 분 걸립니다.";

fn prepared_mark(folder: &str, group: WikiSetupGroup) -> String {
    sys::join(&[folder, &format!(".prepared-{group}")])
}

pub fn wiki_tools_prepared(groups: Option<&[WikiSetupGroup]>) -> Result<bool> {
    let folder = tools_folder_path()?;
    Ok(groups.unwrap_or(WIKI_SETUP_GROUPS).iter().all(|group| sys::exists(&prepared_mark(&folder, *group))))
}

pub type RunTool = Rc<dyn Fn(PythonTool, &[String], ToolRunOptions) -> LocalFuture<Result<String>>>;

#[derive(Clone, Default)]
pub struct WikiPrepareOptions {
    pub step: Option<Rc<dyn Fn(&WikiPrepareStep)>>,
    pub signal: Option<AbortSignal>,
    pub run: Option<RunTool>,
}

pub async fn prepare_wiki_tools(groups: Option<&[WikiSetupGroup]>, options: WikiPrepareOptions) -> Result<Vec<WikiPrepareStep>> {
    let run = options.run.unwrap_or_else(|| Rc::new(run_tool));
    let mut done = Vec::new();
    for group in groups.unwrap_or(WIKI_SETUP_GROUPS) {
        for step in WIKI_PREPARE_STEPS.iter().filter(|step| step.group == *group) {
            if let Some(told) = &options.step {
                told(step);
            }
            let args: Vec<String> = step.args.iter().map(|arg| (*arg).to_owned()).collect();
            run(step.tool, &args, ToolRunOptions { cwd: None, signal: options.signal.clone() }).await?;
            done.push(*step);
        }
        sys::write_file(&prepared_mark(&tools_folder()?, *group), "")?;
    }
    Ok(done)
}
