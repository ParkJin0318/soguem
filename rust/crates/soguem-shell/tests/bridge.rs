use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{class, msg_send};
use objc2_foundation::NSString;

#[link(name = "JavaScriptCore", kind = "framework")]
unsafe extern "C" {}

const PAGE: &str = r#"
var window = globalThis;
var sent = [], timers = [], listeners = {};
var __TAURI_INTERNALS__ = { invoke: (command, payload) => { sent.push([command, payload]); return Promise.resolve(); } };
var console = { error() {} };
var addEventListener = (type, listener) => { (listeners[type] ??= []).push(listener); };
var setTimeout = (work) => { timers.push(work); };
var settle = () => { for (const work of timers.splice(0)) work(); };
class File { constructor(name, size, lastModified) { Object.assign(this, { name, size, lastModified }); } }
class Element {
  constructor(name, attributes = {}, parent = null) { Object.assign(this, { name, attributes: { ...attributes }, parentElement: parent }); }
  hasAttribute(key) { return key in this.attributes; }
  setAttribute(key, value) { this.attributes[key] = value; }
  removeAttribute(key) { delete this.attributes[key]; }
  matches(selectors) {
    return selectors.split(",").some((selector) => {
      const [, name, attribute, enabled] = /^(\w*)(?:\[(\w+)\])?(:enabled)?$/.exec(selector.trim());
      return (!name || name === this.name) && (!attribute || this.hasAttribute(attribute)) && (!enabled || !this.hasAttribute("disabled"));
    });
  }
  closest(selectors) { for (let at = this; at; at = at.parentElement) if (at.matches(selectors)) return at; return null; }
  contains(other) { for (let at = other; at; at = at.parentElement) if (at === this) return true; return false; }
}
class HTMLElement extends Element { focus(options) { shown = options?.focusVisible === true; } }
var under = null, shown = null;
var document = { elementFromPoint: () => under };
var getComputedStyle = (element) => ({ getPropertyValue: () => element.closest("[drag]") ? " drag" : "" });
var fire = (type, values) => {
  const event = { button: 0, ctrlKey: false, isTrusted: true, pointerType: "mouse", detail: 1, stopped: false, preventDefault() {}, stopImmediatePropagation() { this.stopped = true; }, ...values };
  for (const listener of listeners[type] ?? []) if (!event.stopped) listener(event);
  return event;
};
var press = (target) => { fire("mousedown", { target }); const focusable = target.closest("[tabindex]"); settle(); return focusable; };
"#;

struct Page(Retained<AnyObject>);

impl Page {
    fn open() -> Self {
        let class: &AnyClass = class!(JSContext);
        let page = Page(unsafe { msg_send![class, new] });
        page.run(PAGE);
        page.run(include_str!("../src/bridge.js"));
        page
    }

    fn run(&self, script: &str) -> String {
        let script = NSString::from_str(script);
        let value: Option<Retained<AnyObject>> = unsafe { msg_send![&*self.0, evaluateScript: &*script] };
        let failed: Option<Retained<AnyObject>> = unsafe { msg_send![&*self.0, exception] };
        assert!(failed.is_none(), "{}", failed.map(|failed| text(&failed)).unwrap_or_default());
        value.map(|value| text(&value)).unwrap_or_default()
    }
}

fn text(value: &AnyObject) -> String {
    let text: Retained<NSString> = unsafe { msg_send![value, toString] };
    text.to_string()
}

const COMPOSER: &str = r#"
var messages = 0;
var type = (events) => {
  messages = 0;
  for (const [kind, keyCode, isComposing] of events) {
    const event = Object.create({ isComposing }, { key: { value: "Enter" }, keyCode: { value: keyCode } });
    for (const listener of listeners[kind] ?? []) listener(event);
    if (kind === "keydown" && event.key === "Enter" && !event.isComposing) messages += 1;
  }
  return messages;
};
"#;

#[test]
fn 글자를_정하는_엔터는_어느_순서로_와도_보내기가_아니다() {
    let page = Page::open();
    page.run(COMPOSER);
    assert_eq!(page.run(r#"type([["compositionend", 0, false], ["keydown", 229, false], ["keyup", 13, false]])"#), "0");
    assert_eq!(page.run(r#"type([["keydown", 229, true], ["compositionend", 0, false], ["keyup", 13, false]])"#), "0");
    assert_eq!(page.run(r#"type([["compositionend", 0, false], ["keydown", 13, false], ["keyup", 13, false]])"#), "1");
    assert_eq!(page.run(r#"type([["keydown", 229, true], ["compositionend", 0, false], ["keydown", 13, false], ["keyup", 13, false]])"#), "1");
}

#[test]
fn 누른_버튼과_링크가_초점을_받고_흔적은_남지_않는다() {
    let page = Page::open();
    page.run(
        r#"
        var row = new Element("div", { tabindex: "-1" });
        var button = new Element("button", {}, row), icon = new Element("svg", {}, button);
        var off = new Element("button", { disabled: "" }, row), plain = new Element("a", {}, row), link = new Element("a", { href: "/wiki" }, row);
        var kept = new Element("button", { tabindex: "-1" }, row);
        "#,
    );
    assert_eq!(page.run("press(icon) === button && press(button) === button && press(link) === link"), "true");
    assert_eq!(page.run("press(off) === row && press(plain) === row"), "true");
    assert_eq!(page.run("press(kept) === kept && kept.attributes.tabindex"), "-1");
    assert_eq!(page.run("[button, link, off].some((element) => element.hasAttribute('tabindex'))"), "false");
}

#[test]
fn 자판으로_다루던_중에_옮긴_초점은_고리를_보인다() {
    let page = Page::open();
    page.run(
        r#"
        var field = new HTMLElement("input");
        var ring = (key, held = {}) => { if (key) fire("keydown", { key, ...held }); field.focus(); return shown; };
        "#,
    );
    assert_eq!(page.run("ring()"), "false");
    assert_eq!(
        page.run("[ring('Shift'), ring('u', { metaKey: true }), ring('u', { ctrlKey: true }), ring('u', { altKey: true })].join()"),
        "false,false,false,false"
    );
    assert_eq!(page.run("[ring('ArrowRight'), ring()].join()"), "true,true");
    assert_eq!(page.run("field.focus({ focusVisible: false }); shown"), "false");
    assert_eq!(page.run("fire('mousedown', { target: field }); ring()"), "false");
}

#[test]
fn 이름표를_누르면_이름표가_가리키는_칸이_초점을_받는다() {
    let page = Page::open();
    page.run(
        r#"
        var label = new Element("label"), words = new Element("span", {}, label), box = new Element("input", {}, label);
        label.control = box;
        "#,
    );
    assert_eq!(page.run("fire('click', { target: words }); box.attributes.tabindex"), "0");
    assert_eq!(page.run("settle(); box.hasAttribute('tabindex')"), "false");
    assert_eq!(page.run("fire('click', { target: box }); box.hasAttribute('tabindex')"), "false");
}

#[test]
fn 뒤에_있던_창도_끄는_자리를_누르면_끌린다() {
    let page = Page::open();
    page.run(r#"var bar = new Element("div", { drag: "" }), body = new Element("p");"#);
    assert_eq!(page.run("under = body; __soguemShellEmit('press-behind', { x: 1, y: 2 }); sent.length"), "0");
    assert_eq!(page.run("under = null; __soguemShellEmit('press-behind', { x: 1, y: 2 }); sent.length"), "0");
    assert_eq!(page.run("under = bar; __soguemShellEmit('press-behind', { x: 1, y: 2 }); sent.map(([command]) => command).join()"), "drag_window");
}

#[test]
fn 끄는_자리를_누르면_창을_끌고_화면에는_알리지_않는다() {
    let page = Page::open();
    page.run(r#"var bar = new Element("div", { drag: "" }), body = new Element("p");"#);
    assert_eq!(page.run("fire('mousedown', { target: bar }).stopped"), "true");
    assert_eq!(page.run("fire('mousedown', { target: bar, detail: 2, screenX: 3, screenY: 4 }); fire('mouseup', { target: bar, screenX: 3, screenY: 4 }); sent.map(([command]) => command).join()"), "drag_window,title_bar_double_click");
    assert_eq!(page.run("fire('mousedown', { target: body }).stopped"), "false");
}

#[test]
fn 끌어다_놓은_파일은_이름과_크기와_때로_자리를_찾는다() {
    let page = Page::open();
    page.run(
        r#"
        __soguemShellEmit("paths", [
          { path: "/a/note.txt", name: "note.txt", size: 3, modified: 10, directory: false },
          { path: "/b/note.txt", name: "note.txt", size: 3, modified: 20, directory: false },
          { path: "/c/폴더", name: "폴더".normalize("NFD"), size: 64, modified: 5, directory: true },
        ]);
        "#,
    );
    assert_eq!(page.run("soguemShell.pathForFile(new File('note.txt', 3, 10900))"), "/a/note.txt");
    assert_eq!(page.run("soguemShell.pathForFile(new File('note.txt', 3, 20000))"), "/b/note.txt");
    assert_eq!(page.run("soguemShell.pathForFile(new File('폴더', 0, 0))"), "/c/폴더");
    assert_eq!(page.run("soguemShell.pathForFile(new File('other.txt', 3, 10000))"), "");
}
