mod support;

use std::fs;
use std::time::{Duration, UNIX_EPOCH};

use jskit::value;
use server_data::{KnowledgeIndex, LocalStore};
use server_host::KnowledgeSeam;
use server_knowledge::{library_chunks, page_anchor};
use shared_protocol::{KnowledgeSearchArgs, KnowledgeSourceName};
use soguem_tools::{AppKnowledgeSearch, AppLibraryCollection, AppLibraryRemove, KnowledgeSyncArgs};
use support::{make, make_with, run, temp};

const EXTRACTED: &str = "# 선형대수 3장

> 원본 `ch3.pdf` — 페이지 2개.

## 페이지 1

고유값은 행렬이 늘리는 배율이다.

## 페이지 2

## 대각화

대각화는 고유벡터로 기저를 바꾸는 일이다.
![image p2-1](ch3_imgs/p002_01.jpg)";

fn asked(query: &str, sources: Option<Vec<KnowledgeSourceName>>) -> KnowledgeSearchArgs {
    KnowledgeSearchArgs { query: query.to_owned(), sources, ..KnowledgeSearchArgs::default() }
}

fn library_only(wait: Option<bool>) -> KnowledgeSyncArgs {
    KnowledgeSyncArgs { sources: Some(vec![KnowledgeSourceName::Library]), wait }
}

fn ids(found: &AppKnowledgeSearch) -> Vec<&str> {
    found.hits.iter().map(|hit| hit.id.as_str()).collect()
}

#[test]
fn 쪽_머리를_anchor_로_바꾸고_제목은_첫_샵_줄에서_읽는다() {
    assert_eq!(page_anchor(Some("페이지 12")).as_deref(), Some("p12"));
    assert_eq!(page_anchor(Some("슬라이드 3")).as_deref(), Some("p3"));
    assert_eq!(page_anchor(Some("Page 7")).as_deref(), Some("p7"));
    assert_eq!(page_anchor(Some("요약")), None);
    let extracted = library_chunks(EXTRACTED, "ch3", true);
    assert_eq!(extracted.title, "선형대수 3장");
    let heads: Vec<_> = extracted.chunks.iter().map(|entry| (entry.chunk.heading.as_str(), entry.chunk.anchor.as_deref())).collect();
    assert_eq!(heads, [("선형대수 3장", None), ("선형대수 3장 > 페이지 1", Some("p1")), ("선형대수 3장 > 대각화", Some("p2"))]);
    assert!(extracted.chunks[2].chunk.text.contains("ch3_imgs/p002_01.jpg"));
    let plain = library_chunks("그냥 글", "메모", false);
    assert_eq!(plain.title, "메모");
    assert_eq!(plain.chunks.iter().map(|entry| entry.chunk.text.as_str()).collect::<Vec<_>>(), ["그냥 글"]);
}

#[test]
fn 컬렉션을_등록하면_폴더의_md_를_색인하고_컬렉션_안에서_조각_단위로_찾는다() {
    run(async {
        let made = make();
        let (_first, root) = temp();
        fs::write(format!("{root}/ch3.md"), EXTRACTED).unwrap();
        fs::create_dir(format!("{root}/ch3_imgs")).unwrap();
        fs::write(format!("{root}/ch3_imgs/note.md"), "그림 폴더는 건너뛴다").unwrap();
        fs::write(format!("{root}/notes.txt"), "대각화 연습 문제는 3번부터 푼다").unwrap();
        fs::File::options().write(true).open(format!("{root}/notes.txt")).unwrap().set_modified(UNIX_EPOCH + Duration::from_millis(1_700_000_000_750)).unwrap();
        let (_second, other) = temp();
        fs::write(format!("{other}/x.md"), "# 다른 책\n\n## 페이지 1\n\n대각화와 무관한 대각선 이야기").unwrap();

        let added: AppLibraryCollection = made.cli("knowledge.library.add", value!({ "name": "linear", "root": root, "label": "선형대수" })).await.unwrap();
        assert_eq!((added.name.as_str(), &added.root, added.label.as_deref()), ("linear", &root, Some("선형대수")));
        made.cli::<AppLibraryCollection>("knowledge.library.add", value!({ "name": "other", "root": other })).await.unwrap();
        made.module.sync_now(library_only(Some(true))).await.unwrap();

        let list: Vec<AppLibraryCollection> = made.cli("knowledge.library.list", value!({})).await.unwrap();
        assert_eq!(list.iter().map(|entry| (entry.name.as_str(), entry.documents)).collect::<Vec<_>>(), [("linear", 2), ("other", 1)]);

        let found: AppKnowledgeSearch = made.cli("knowledge.search", value!({ "query": "대각화", "within": "library:linear", "k": 5 })).await.unwrap();
        assert!(!found.hits.is_empty());
        assert!(found.hits.iter().all(|hit| hit.id.starts_with("library:linear/")));
        let page = found.hits.iter().find(|hit| hit.id == "library:linear/ch3.md").unwrap();
        assert_eq!((page.source, page.anchor.as_deref(), page.title.as_str()), (KnowledgeSourceName::Library, Some("p2"), "선형대수 3장"));
        assert_eq!(page.location, Some(format!("{root}/ch3.md#p2")));

        let one: AppKnowledgeSearch = made.cli("knowledge.search", value!({ "query": "대각화", "within": "library:linear/notes.txt" })).await.unwrap();
        assert_eq!(ids(&one), ["library:linear/notes.txt"]);
        assert_eq!(one.hits[0].updated.as_deref(), Some("2023-11-14T22:13:20.750Z"));

        assert_eq!(made.module.search(asked("대각화", None)).await.unwrap().hits, []);
        let named = made.module.search(asked("대각화", Some(vec![KnowledgeSourceName::Library]))).await.unwrap();
        let mut named = ids(&named);
        named.sort_unstable();
        assert_eq!(named, ["library:linear/ch3.md", "library:linear/notes.txt", "library:other/x.md"]);
    });
}

#[test]
fn 파일을_지우거나_컬렉션을_빼면_색인에서도_빠지고_등록은_서버를_다시_띄워도_남는다() {
    run(async {
        let store = LocalStore::temporary().unwrap();
        let index = KnowledgeIndex::temporary().unwrap();
        let made = make_with(store.clone(), index.clone(), false);
        let (_folder, root) = temp();
        fs::write(format!("{root}/a.md"), "# 가\n\n적분 정리").unwrap();
        fs::write(format!("{root}/b.md"), "# 나\n\n미분 정리").unwrap();
        made.cli::<AppLibraryCollection>("knowledge.library.add", value!({ "name": "calc", "root": root })).await.unwrap();
        made.module.sync_now(library_only(None)).await.unwrap();
        fs::remove_file(format!("{root}/b.md")).unwrap();
        made.module.sync_now(library_only(None)).await.unwrap();
        let list: Vec<AppLibraryCollection> = made.cli("knowledge.library.list", value!({})).await.unwrap();
        assert_eq!(list[0].documents, 1);

        let again = make_with(store, index, false);
        let names: Vec<_> = again.module.status().unwrap().sources.into_iter().map(|entry| entry.name).collect();
        assert_eq!(names, [KnowledgeSourceName::Library]);

        let removed: AppLibraryRemove = again.cli("knowledge.library.remove", value!({ "name": "calc" })).await.unwrap();
        assert_eq!(removed, AppLibraryRemove { removed: true });
        assert_eq!(again.module.status().unwrap().sources, []);
        let left = again.module.search(asked("적분", Some(vec![KnowledgeSourceName::Library]))).await.unwrap();
        assert_eq!(left.hits, []);
        let removed: AppLibraryRemove = again.cli("knowledge.library.remove", value!({ "name": "calc" })).await.unwrap();
        assert_eq!(removed, AppLibraryRemove { removed: false });
    });
}

#[test]
fn 이름과_폴더를_검사한다() {
    run(async {
        let made = make();
        let (_folder, root) = temp();
        let add = "knowledge.library.add";
        assert!(made.failure(add, value!({ "name": "a/b", "root": root.clone() })).await.contains("컬렉션 이름으로 쓸 수 없습니다"));
        assert!(made.failure(add, value!({ "name": "a", "root": "relative" })).await.contains("절대 경로"));
        assert!(made.failure(add, value!({ "name": "a", "root": format!("{root}/없음") })).await.contains("폴더가 없습니다"));
    });
}
