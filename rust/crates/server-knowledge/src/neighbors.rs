use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use indexmap::IndexMap;
use jskit::num::{Num, round};
use jskit::regex::{RegexExt, js};
use jskit::{Error, Result, bail, err, text};
use server_data::sys::read_text;
use server_data::{Embedder, EmbedderDocument, IndexDocument, KeyedVector, KnowledgeIndex, SkipPair, StoredChunk, chunk_key, document_id};
use server_host::KnowledgeSource;
use shared_protocol::KnowledgeSourceName;
use soguem_tools::{
    AppKnowledgeLink, AppKnowledgeLinks, AppKnowledgeNear, AppKnowledgePair, AppKnowledgePairSide, KnowledgeFrame, KnowledgeLinksArgs, KnowledgePairsArgs,
};

const NEAR_DEFAULT: usize = 5;
const NEAR_SCAN: usize = 40;
const PAIRS_MIN: f64 = 0.8;
const PAIRS_LIMIT: usize = 500;
const MAX_SAFE_INTEGER: usize = 9_007_199_254_740_991;

#[derive(Clone)]
pub struct NeighborContext {
    pub index: Rc<KnowledgeIndex>,
    pub embedder: Rc<dyn Fn() -> Option<Rc<dyn Embedder>>>,
    pub source: Rc<dyn Fn(KnowledgeSourceName) -> Option<Rc<dyn KnowledgeSource>>>,
}

struct Passage {
    id: Option<i64>,
    key: Option<String>,
    heading: String,
    text: String,
}

fn framed(frame: &KnowledgeFrame, title: &str, heading: &str, r#type: Option<&str>) -> bool {
    let names = frame.frame_headings.iter().flatten();
    if names.into_iter().any(|name| heading == format!("{title} > {name}")) {
        return true;
    }
    heading == title && r#type.is_some_and(|own| frame.frame_head_types.iter().flatten().any(|name| name == own))
}

fn chunk_framed(frame: &KnowledgeFrame, chunk: &StoredChunk) -> bool {
    framed(frame, &chunk.title, &chunk.heading, chunk.info.r#type.as_deref())
}

fn rounded(score: f64) -> Num {
    Num(round(score * 1000.0) / 1000.0)
}

fn side(chunk: &StoredChunk) -> AppKnowledgePairSide {
    AppKnowledgePairSide { id: chunk.doc_id.clone(), title: chunk.title.clone(), heading: chunk.heading.clone(), r#type: chunk.info.r#type.clone() }
}

#[derive(Default)]
struct Seen {
    chunks: HashMap<i64, Rc<StoredChunk>>,
    failed: Option<Error>,
}

pub struct KnowledgeNeighbors {
    context: NeighborContext,
}

impl KnowledgeNeighbors {
    pub fn new(context: NeighborContext) -> Rc<Self> {
        Rc::new(KnowledgeNeighbors { context })
    }

    fn source(&self, name: KnowledgeSourceName) -> Option<Rc<dyn KnowledgeSource>> {
        (self.context.source)(name)
    }

    fn embedder(&self) -> Option<Rc<dyn Embedder>> {
        (self.context.embedder)()
    }

    fn frame_for(&self, source: KnowledgeSourceName, headings: Option<&Vec<String>>, head_types: Option<&Vec<String>>) -> KnowledgeFrame {
        if headings.is_some() || head_types.is_some() {
            return KnowledgeFrame { frame_headings: headings.cloned(), frame_head_types: head_types.cloned() };
        }
        self.source(source).and_then(|source| source.graph()?.frame()).unwrap_or_default()
    }

    fn resolve_id(&self, text: &str) -> Result<Option<String>> {
        if self.context.index.document(text)?.is_some() {
            return Ok(Some(text.to_owned()));
        }
        let reference = self.source(KnowledgeSourceName::Wiki).and_then(|wiki| wiki.resolve(text.strip_prefix("wiki:").unwrap_or(text)));
        Ok(reference.map(|reference| document_id("wiki", &reference)))
    }

    fn title_of(&self, id: &str) -> Result<String> {
        let document = self.context.index.document(id)?;
        Ok(document.map_or_else(|| js("^[a-z]+:", "").replace_with(id, |_| String::new()), |document| document.title))
    }

    async fn vectors_of(&self, chunks: &[Passage]) -> Result<Vec<Option<Vec<f32>>>> {
        let index = &self.context.index;
        let mut out = chunks.iter().map(|chunk| chunk.id.map_or(Ok(None), |id| index.vector_of(id))).collect::<Result<Vec<_>>>()?;
        let missing: Vec<usize> = (0..chunks.len()).filter(|at| out[*at].is_none()).collect();
        let Some(embedder) = self.embedder().filter(|_| !missing.is_empty()) else { return Ok(out) };
        let items: Vec<_> = missing.iter().map(|at| EmbedderDocument { heading: chunks[*at].heading.clone(), text: chunks[*at].text.clone() }).collect();
        let mut stored = Vec::new();
        for (at, vector) in missing.into_iter().zip(embedder.documents(&items).await?) {
            stored.extend(chunks[at].key.clone().map(|key| KeyedVector { key, vector: vector.clone() }));
            out[at] = Some(vector);
        }
        if !stored.is_empty() {
            index.put_vectors(&stored)?;
        }
        Ok(out)
    }

    fn parse_file(&self, file: &str) -> Result<IndexDocument> {
        let text = read_text(file).map_err(|error| err!("파일을 읽지 못했습니다: {file} ({error})"))?;
        let graph = self.source(KnowledgeSourceName::Wiki).and_then(|wiki| wiki.graph());
        let document = graph.map_or(Ok(None), |graph| graph.parse(file, &text))?;
        document.ok_or_else(|| err!("위키 문서(마크다운·HTML)가 아닙니다: {file}"))
    }

    pub async fn links(&self, args: KnowledgeLinksArgs) -> Result<AppKnowledgeLinks> {
        let index = &self.context.index;
        let k = args.k.map_or(NEAR_DEFAULT, |k| k.0 as usize);
        let mut answer = AppKnowledgeLinks::default();
        let own_type;
        let chunks: Vec<Passage>;
        if let Some(file) = &args.file {
            let document = self.parse_file(file)?;
            answer.title = document.title;
            chunks = document
                .chunks
                .into_iter()
                .filter(|chunk| chunk.dense)
                .map(|chunk| Passage { id: None, key: None, heading: chunk.chunk.heading, text: chunk.chunk.text })
                .collect();
            own_type = document.info.r#type;
            answer.id = self.resolve_id(args.id.as_deref().unwrap_or_default())?;
        } else {
            let resolved = args.id.as_deref().map_or(Ok(None), |id| self.resolve_id(id))?;
            let Some(id) = resolved else {
                bail!("색인에 없는 문서입니다: {} — wiki:<경로>·vault 상대 경로·slug 나 --file 을 주십시오", args.id.as_deref().unwrap_or("(없음)"));
            };
            answer.title = self.title_of(&id)?;
            own_type = index.document(&id)?.and_then(|document| document.info.r#type);
            chunks = index
                .document_chunks(&id)?
                .into_iter()
                .filter(|chunk| chunk.dense)
                .map(|chunk| Passage { id: Some(chunk.id), key: Some(chunk_key(&chunk.heading, &chunk.text)), heading: chunk.heading, text: chunk.text })
                .collect();
            let (source, reference) = id.split_once(':').unwrap_or((&id, ""));
            let graph = KnowledgeSourceName::parse(source).and_then(|name| self.source(name)?.graph());
            if let Some(linked) = graph.map_or(Ok(None), |graph| graph.links(reference))? {
                for link in linked.outgoing {
                    let id = document_id(source, &link.reference);
                    let title = self.title_of(&id)?;
                    answer.outgoing.push(AppKnowledgeLink { id, title, rel: link.rel, missing: link.missing.filter(|missing| *missing) });
                }
                for link in linked.incoming {
                    let id = document_id(source, &link.reference);
                    let title = self.title_of(&id)?;
                    answer.incoming.push(AppKnowledgeLink { id, title, rel: link.rel, missing: None });
                }
            }
            answer.id = Some(id);
        }
        let mut linked: HashSet<String> = answer.outgoing.iter().chain(&answer.incoming).map(|link| link.id.clone()).collect();
        linked.extend(answer.id.clone());
        if self.embedder().is_none() {
            let mut embedded = false;
            for id in chunks.iter().filter_map(|chunk| chunk.id) {
                embedded = embedded || index.vector_of(id)?.is_some();
            }
            if !embedded {
                answer.note = Some("임베딩 모델이 없어 가까운 쪽을 셀 수 없습니다.".to_owned());
                return Ok(answer);
            }
        }
        let vectors = self.vectors_of(&chunks).await?;
        let frame = self.frame_for(KnowledgeSourceName::Wiki, args.frame_headings.as_ref(), args.frame_head_types.as_ref());
        let sources = ["wiki".to_owned()];
        let mut best: IndexMap<String, AppKnowledgeNear> = IndexMap::new();
        let mut candidates: HashMap<i64, StoredChunk> = HashMap::new();
        for (chunk, vector) in chunks.iter().zip(&vectors) {
            let Some(vector) = vector else { continue };
            let mine_framed = framed(&frame, &answer.title, &chunk.heading, own_type.as_deref());
            for hit in index.dense_scored(vector, NEAR_SCAN, Some(&sources), None)? {
                if !candidates.contains_key(&hit.id) {
                    candidates.extend(index.chunks(&[hit.id])?);
                }
                let Some(found) = candidates.get(&hit.id) else { continue };
                if linked.contains(&found.doc_id) || (mine_framed && chunk_framed(&frame, found)) {
                    continue;
                }
                if best.get(&found.doc_id).is_some_and(|previous| previous.score.0 >= hit.score) {
                    continue;
                }
                let near = AppKnowledgeNear {
                    id: found.doc_id.clone(),
                    title: found.title.clone(),
                    score: rounded(hit.score),
                    heading: chunk.heading.clone(),
                    other_heading: found.heading.clone(),
                    location: found.info.location.clone(),
                };
                best.insert(near.id.clone(), near);
            }
        }
        answer.near = best.into_values().collect();
        answer.near.sort_by(|a, b| b.score.0.partial_cmp(&a.score.0).unwrap_or(Ordering::Equal));
        answer.near.truncate(k);
        let stats = index.stats()?;
        let waiting = stats.dense_chunks - stats.embedded_chunks;
        if vectors.iter().any(Option::is_none) {
            answer.note = Some("벡터를 아직 채우는 중인 절이 있어 그 절은 견주지 않았습니다.".to_owned());
        } else if waiting > 0 {
            answer.note = Some(format!(
                "다른 쪽의 벡터를 아직 채우는 중이라({waiting}개) 가까운 쪽이 빠질 수 있습니다. 바로 채우려면 soguem knowledge sync --wait 를 부릅니다."
            ));
        }
        Ok(answer)
    }

    pub async fn pairs(&self, args: KnowledgePairsArgs) -> Result<Vec<AppKnowledgePair>> {
        let source = args.source.unwrap_or(KnowledgeSourceName::Wiki);
        let limit = args.limit.map_or(PAIRS_LIMIT, |limit| limit.0 as usize);
        let per_document = args.per_document == Some(true);
        let frame = self.frame_for(source, args.frame_headings.as_ref(), args.frame_head_types.as_ref());
        let skip: HashSet<String> = args.skip_headings.into_iter().flatten().collect();
        let seen = Rc::new(RefCell::new(Seen::default()));

        let (known, index) = (seen.clone(), self.context.index.clone());
        let accept = Rc::new(move |id: i64| {
            let kept = known.borrow().chunks.get(&id).cloned();
            let chunk = kept.or_else(|| match index.chunks(&[id]) {
                Ok(mut found) => found.shift_remove(&id).map(Rc::new),
                Err(error) => {
                    known.borrow_mut().failed.get_or_insert(error);
                    None
                }
            });
            let Some(chunk) = chunk.filter(|chunk| chunk.source == source.as_str()) else { return false };
            let last = chunk.heading.split(" > ").last().map(text::trim).unwrap_or_default();
            let wanted = !skip.contains(last);
            known.borrow_mut().chunks.insert(id, chunk);
            wanted
        });

        let bare = frame.frame_headings.iter().flatten().chain(frame.frame_head_types.iter().flatten()).next().is_none();
        let known = seen.clone();
        let both_framed: SkipPair = Rc::new(move |a, b| {
            let known = known.borrow();
            [a, b].iter().all(|id| known.chunks.get(id).is_some_and(|chunk| chunk_framed(&frame, chunk)))
        });
        let most = if per_document { MAX_SAFE_INTEGER } else { limit };
        let min = args.min.map_or(PAIRS_MIN, |min| min.0);
        let found = self.context.index.dense_pairs(min, accept, most, (!bare).then_some(both_framed)).await?;
        let seen = std::mem::take(&mut *seen.borrow_mut());
        if let Some(error) = seen.failed {
            return Err(error);
        }
        let mut documents = HashSet::new();
        let pairs = found.into_iter().filter_map(|pair| {
            let (a, b) = (seen.chunks.get(&pair.a)?, seen.chunks.get(&pair.b)?);
            if per_document {
                let mut both = [a.doc_id.clone(), b.doc_id.clone()];
                both.sort();
                if !documents.insert(both) {
                    return None;
                }
            }
            Some(AppKnowledgePair { score: rounded(pair.score), a: side(a), b: side(b) })
        });
        Ok(pairs.take(limit).collect())
    }
}
