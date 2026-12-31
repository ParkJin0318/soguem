use jskit::{Result, bail, text};

const MIN_PREFIX: usize = 4;

pub fn pick_by_id<'a, T>(items: &'a [T], input: &str, id_of: impl Fn(&T) -> &str, noun: &str) -> Result<&'a T> {
    let id = text::trim(input);
    if let Some(exact) = items.iter().find(|item| id_of(item) == id) {
        return Ok(exact);
    }
    let prefix = id.to_lowercase();
    let matches: Vec<&T> =
        if text::len(&prefix) < MIN_PREFIX { Vec::new() } else { items.iter().filter(|item| id_of(item).to_lowercase().starts_with(&prefix)).collect() };
    match matches[..] {
        [] => bail!("없는 {noun} id 입니다: {id}"),
        [only] => Ok(only),
        _ => {
            let shown = matches.iter().take(5).map(|item| id_of(item)).collect::<Vec<_>>().join(", ");
            let more = if matches.len() > 5 { " …" } else { "" };
            bail!("{noun} id 가 {}개 맞습니다: {shown}{more} — 더 길게 적어 주십시오", matches.len())
        }
    }
}
