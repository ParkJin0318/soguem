# 레포에 담아 둔 바깥 크레이트

## 고친 Dioxus 크레이트

crates.io 의 0.7.10 사본이고 `../Cargo.toml` 의 `[patch.crates-io]` 가 이쪽을 쓴다. 라이선스는 MIT OR Apache-2.0 이고 여기서는 Apache-2.0 을 따른다(크레이트마다 `LICENSE-APACHE`). 고친 파일은 첫 줄에 그 사실을 적는다.

- `generational-box/src/lib.rs` — `Owner::owns`: 상자가 이 주인의 것인지 본다.
- `dioxus-core/src/events.rs` — `EventHandler::__update`·`__keep`: 새 props 의 핸들러를 이미 붙은 컴포넌트의 props 로 옮긴다. 옛 props 의 상자일 때만 그 자리에서 고치고, 남의 상자는 건드리지 않는다.
- `dioxus-core-macro/src/props/mod.rs` — `#[component]` 의 `memoize` 가 두 주인을 넘겨 위의 둘을 부른다.

원본은 핸들러가 바뀐 채 다시 그리면 `use_callback` 으로 만든 핸들러끼리 서로의 일을 하게 되고, `None` 이던 핸들러가 생기면 다음 그리기에 이미 버린 상자를 가리킨다. `crates/ui-base/tests/event_handlers.rs` 가 그 경우를 적는다.

새 Dioxus 에서 `[patch.crates-io]` 의 세 줄을 빼고도 그 테스트가 지나가면 세 폴더를 지운다.

## TinyASR

`tinyasr/` 는 https://github.com/dkaraush/tinyasr 의 커밋 `c2e03f26442ab2e4b9e14c3919a85eede2f86d84` 에서 `src/`·`Cargo.toml`·`LICENSE`·`README.md` 만 옮긴 것이고 고치지 않았다. 라이선스는 Apache-2.0 이다. `crates/meeting-audio` 의 `transcribe` 명령이 쓴다.

crates.io 의 0.1.0 은 파일 전사와 용어 힌트가 들어가기 전의 판이고, git 의존성으로 걸면 레포에 든 모델까지 1GB 넘게 받아서 소스만 담았다. 그 기능이 든 판이 crates.io 에 나오면 `../Cargo.toml` 의 `tinyasr` 를 그 판으로 바꾸고 이 폴더를 지운다. 모델 파일의 판은 `crates/server-data/resources/transcription/setup-transcription.sh` 가 정한다.
