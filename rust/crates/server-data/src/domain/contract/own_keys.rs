use indexmap::IndexMap;

pub fn get_own<'a, T>(target: &'a IndexMap<String, T>, key: &str) -> Option<&'a T> {
    target.get(key)
}
