use jskit::num;

pub struct Flags(Vec<String>);

impl Flags {
    pub fn new(args: Vec<String>) -> Self {
        Flags(args)
    }

    pub fn only(&self, names: &[&str]) -> bool {
        let known = |word: &String| names.contains(&word.as_str());
        self.0.iter().enumerate().all(|(at, word)| known(word) || at > 0 && known(&self.0[at - 1]))
    }

    pub fn has(&self, name: &str) -> bool {
        self.0.iter().any(|arg| arg == name)
    }

    pub fn value(&self, name: &str) -> Option<&str> {
        let at = self.0.iter().position(|arg| arg == name)?;
        self.0.get(at + 1).map(String::as_str)
    }

    pub fn number(&self, name: &str, fallback: f64) -> f64 {
        self.value(name).map_or(fallback, num::parse)
    }

    pub fn list(&self, name: &str) -> Option<Vec<String>> {
        Some(self.value(name)?.split(',').map(str::to_owned).collect())
    }
}
