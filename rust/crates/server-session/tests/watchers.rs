mod workspace;

use std::cell::{Cell, RefCell};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::rc::Rc;

use indexmap::IndexMap;
use jskit::rt;
use server_data::ShellProcessRunner;
use server_session::{
    BrowserShim, BrowserShimInit, EditorChoice, ExternalEditorTools, choose_editor, edit_externally, keybindings_file, read_input_preferences, toggle_vim_mode,
    watch_input_preferences,
};
use workspace::{Folder, run};

type Seen = Rc<RefCell<Vec<String>>>;

async fn until(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..500 {
        if done() {
            return;
        }
        rt::sleep(10).await;
    }
    panic!("{what}");
}

fn append(path: &str, line: &str) {
    OpenOptions::new().create(true).append(true).open(path).unwrap().write_all(line.as_bytes()).unwrap();
}

#[test]
fn 셸의_브라우저는_로컬_주소를_미리보기로_열고_나머지는_밖에서_연다() {
    run(async {
        let root = Folder::new();
        let (opened, external) = (Seen::default(), Seen::default());
        let (previews, outside) = (opened.clone(), external.clone());
        let shim = BrowserShim::new(BrowserShimInit {
            open_preview: Rc::new(move |session, url| {
                previews.borrow_mut().push(format!("{session} {url}"));
                true
            }),
            open_external: Rc::new(move |url| outside.borrow_mut().push(url.to_owned())),
            root: Some(root.at("shim")),
        });
        let environment = shim.environment("s1").unwrap();
        let inbox = &environment["SOGUEM_PREVIEW_INBOX"];
        assert_eq!(*inbox, root.at("shim/inbox/s1"));
        let status = std::process::Command::new(&environment["BROWSER"])
            .args(["http://localhost:3000/a", "https://example.com/", "file:///etc/hosts"])
            .env("SOGUEM_PREVIEW_INBOX", inbox)
            .status()
            .unwrap();
        assert!(status.success());
        until("첫 주소", || !external.borrow().is_empty()).await;
        assert_eq!(*opened.borrow(), ["s1 http://localhost:3000/a"]);
        assert_eq!(*external.borrow(), ["https://example.com/"]);
        append(inbox, "http://127.0.0.1:5173/\n");
        until("둘째 주소", || opened.borrow().len() == 2).await;
        assert_eq!(opened.borrow()[1], "s1 http://127.0.0.1:5173/");
        assert_eq!(external.borrow().len(), 1);
        shim.close();
        append(inbox, "http://127.0.0.1:9/\n");
        rt::sleep(300).await;
        assert_eq!(opened.borrow().len(), 2);
    });
}

#[test]
fn 키_설정이_바뀌면_잦아든_뒤_한_번_알린다() {
    run(async {
        let home = Folder::new();
        home.write(".claude/settings.json", "{}");
        let count = Rc::new(Cell::new(0));
        let counted = count.clone();
        let stop = watch_input_preferences(home.path(), move || counted.set(counted.get() + 1));
        assert!(!read_input_preferences(home.path()).vim);
        assert!(toggle_vim_mode(home.path(), home.path()).unwrap());
        assert_eq!(keybindings_file(home.path()).unwrap(), home.at(".claude/keybindings.json"));
        until("설정이 바뀌었다", || count.get() > 0).await;
        rt::sleep(400).await;
        assert_eq!(count.get(), 1);
        assert!(read_input_preferences(home.path()).vim);
        home.write(".claude/other.json", "{}");
        rt::sleep(500).await;
        assert_eq!(count.get(), 1);
        stop();
        home.write(".claude/settings.json", "{\"a\":1}");
        rt::sleep(500).await;
        assert_eq!(count.get(), 1);
    });
}

#[test]
fn 그만_본_뒤에는_밀려_있던_변경도_알리지_않는다() {
    run(async {
        let home = Folder::new();
        home.write(".claude/settings.json", "{}");
        let count = Rc::new(Cell::new(0));
        let counted = count.clone();
        let stop = watch_input_preferences(home.path(), move || counted.set(counted.get() + 1));
        rt::sleep(400).await;
        count.set(0);
        home.write(".claude/settings.json", "{\"a\":1}");
        std::thread::sleep(std::time::Duration::from_millis(400));
        stop();
        rt::sleep(500).await;
        assert_eq!(count.get(), 0);
    });
}

fn environment(pairs: &[(&str, &str)]) -> IndexMap<String, String> {
    pairs.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect()
}

fn choice(command: &str, gui: bool) -> Option<EditorChoice> {
    Some(EditorChoice { command: command.to_owned(), gui })
}

#[test]
fn 편집기는_visual_editor_깔린_것의_차례로_고르고_창을_여는_것은_기다리게_한다() {
    let none = |_: &str| None;
    assert_eq!(choose_editor(&environment(&[("EDITOR", "vim"), ("VISUAL", "code")]), none), choice("code -w", true));
    assert_eq!(choose_editor(&environment(&[("VISUAL", " "), ("EDITOR", "/usr/local/bin/subl --wait")]), none), choice("/usr/local/bin/subl --wait", true));
    assert_eq!(choose_editor(&environment(&[("EDITOR", "emacs -nw")]), none), choice("emacs -nw", false));
    let nano = |name: &str| (name == "nano").then(|| "/my bin/nano".to_owned());
    assert_eq!(choose_editor(&environment(&[]), nano), choice("'/my bin/nano'", false));
    assert_eq!(choose_editor(&environment(&[]), none), None);
}

fn tools(editor: &str, commands: &Seen) -> ExternalEditorTools {
    let commands = commands.clone();
    ExternalEditorTools {
        runner: Rc::new(ShellProcessRunner),
        environment: environment(&[("VISUAL", editor), ("PATH", "/usr/bin:/bin")]),
        resolve: Rc::new(|_| None),
        open_terminal: Rc::new(move |command| {
            commands.borrow_mut().push(command.to_owned());
            rt::ready(Ok(()))
        }),
    }
}

#[test]
fn 창을_여는_편집기는_닫힐_때_한_번_글을_돌려준다() {
    run(async {
        let bin = Folder::new();
        bin.write("mate", "#!/bin/sh\n[ \"$1\" = -w ] || exit 1\nprintf ' 고침\\n' >> \"$2\"\n");
        fs::set_permissions(bin.join("mate"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let (texts, commands) = (Seen::default(), Seen::default());
        let seen = texts.clone();
        edit_externally("초안", &tools(&bin.at("mate"), &commands), move |text| seen.borrow_mut().push(text.to_owned())).await.unwrap();
        assert_eq!(*texts.borrow(), ["초안 고침"]);
        assert!(commands.borrow().is_empty());
    });
}

#[test]
fn 터미널_편집기는_저장할_때마다_글을_돌려준다() {
    run(async {
        let (texts, commands) = (Seen::default(), Seen::default());
        let seen = texts.clone();
        edit_externally("초안", &tools("vim", &commands), move |text| seen.borrow_mut().push(text.to_owned())).await.unwrap();
        let command = commands.borrow()[0].clone();
        let file = command.strip_prefix("vim ").unwrap().trim_matches('\'').to_owned();
        assert_eq!(fs::read_to_string(&file).unwrap(), "초안");
        fs::write(&file, "첫 저장\n").unwrap();
        until("첫 저장", || texts.borrow().len() == 1).await;
        fs::write(&file, "둘째 저장\n").unwrap();
        until("둘째 저장", || texts.borrow().len() == 2).await;
        assert_eq!(*texts.borrow(), ["첫 저장", "둘째 저장"]);
        fs::remove_dir_all(std::path::Path::new(&file).parent().unwrap()).unwrap();
    });
}
