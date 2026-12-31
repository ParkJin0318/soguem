#[path = "support/env.rs"]
mod env_support;

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use env_support::Env;
use jskit::{err, rt};
use server_data::integrations::wiki::prepare::{RunTool, WikiPrepareOptions, WikiPrepareStep, prepare_wiki_tools, wiki_tools_prepared};
use server_data::integrations::wiki::python::{tools_folder, tools_folder_path};
use soguem_tools::app::gateway::wiki::WikiSetupGroup;

fn prepared(groups: Option<&[WikiSetupGroup]>) -> bool {
    wiki_tools_prepared(groups).unwrap()
}

fn running(run: RunTool) -> WikiPrepareOptions {
    WikiPrepareOptions { run: Some(run), ..Default::default() }
}

#[test]
fn 모든_도구의_환경을_만들고_ocr_전사는_모델까지_받은_뒤에야_갖춘_것으로_친다() {
    let _env = Env::sandbox();
    let ran = Rc::new(RefCell::new(Vec::new()));
    let steps = Rc::new(RefCell::new(Vec::new()));
    assert!(!prepared(None));
    let (told, called) = (steps.clone(), ran.clone());
    let options = WikiPrepareOptions {
        step: Some(Rc::new(move |step: &WikiPrepareStep| told.borrow_mut().push(step.label))),
        ..running(Rc::new(move |tool, args, _| {
            called.borrow_mut().push(format!("{} {}", tool.as_str(), args.join(" ")));
            rt::ready(Ok(String::new()))
        }))
    };
    let done = rt::run(prepare_wiki_tools(None, options)).unwrap();
    assert_eq!(*ran.borrow(), ["doc_extract --prepare", "mlx_vlm_server --help", "transcribe --prepare", "ingest_helper --help"]);
    assert_eq!(*steps.borrow(), ["문서 추출(OCR) 환경과 모델", "OCR 모델 서버 환경", "전사 모델", "웹 원본 넣기 환경"]);
    let tools: Vec<&str> = done.iter().map(|step| step.tool.as_str()).collect();
    assert_eq!(tools, ["doc_extract", "mlx_vlm_server", "transcribe", "ingest_helper"]);
    assert!(prepared(None));
    assert_eq!(tools_folder_path().unwrap(), tools_folder().unwrap());
}

#[test]
fn 한_갈래만_갖추면_그_갈래만_갖춘_것이고_실패한_갈래는_표식을_남기지_않는다() {
    let _env = Env::sandbox();
    let quiet: RunTool = Rc::new(|_, _, _| rt::ready(Ok(String::new())));
    rt::run(prepare_wiki_tools(Some(&[WikiSetupGroup::Web]), running(quiet))).unwrap();
    assert!(prepared(Some(&[WikiSetupGroup::Web])));
    assert!(!prepared(None));

    let failing: RunTool = Rc::new(|_, _, _| rt::ready(Err(err!("받지 못했다"))));
    let error = rt::run(prepare_wiki_tools(Some(&[WikiSetupGroup::Transcribe]), running(failing))).unwrap_err();
    assert!(error.to_string().contains("받지 못했다"));
    assert!(!prepared(Some(&[WikiSetupGroup::Transcribe])));
    assert!(!Path::new(&tools_folder_path().unwrap()).join(".prepared-transcribe").exists());
}

#[test]
fn 스크립트마다_모델만_받는_길이_있다() {
    let _env = Env::sandbox();
    let folder = tools_folder().unwrap();
    for name in ["doc_extract.py", "transcribe.py"] {
        let script = std::fs::read_to_string(Path::new(&folder).join(name)).unwrap();
        assert!(script.contains(r#"add_argument("--prepare""#), "{name}");
    }
}
