use std::collections::HashMap;

pub fn unique_keys(keys: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    let unique = |key: String| {
        let nth = seen.entry(key.clone()).and_modify(|count| *count += 1).or_insert(1);
        match *nth {
            1 => key,
            nth => format!("{key}\u{1f}{nth}"),
        }
    };
    keys.into_iter().map(unique).collect()
}

pub fn with_keys<T>(items: impl IntoIterator<Item = T>, key: impl Fn(&T) -> String) -> Vec<(String, T)> {
    let items: Vec<T> = items.into_iter().collect();
    unique_keys(items.iter().map(key)).into_iter().zip(items).collect()
}
