use jskit::num;
use shared_base::{intl_locale, t};
use shared_session::tokens_label;

pub fn amount_label(value: f64) -> String {
    if value < 999_950_000.0 {
        return tokens_label(value);
    }
    let text = num::to_fixed(value / 1_000_000_000.0, 2);
    format!("{}B", text.trim_end_matches('0').trim_end_matches('.'))
}

pub fn exact_label(value: f64) -> String {
    let text = jskit::intl::number(&intl_locale(), value);
    t!("{text} {value, plural, one {token} other {tokens}}", text = text, value = value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 십억부터는_단위를_바꿔_줄여_쓴다() {
        let labels = [
            0.0,
            999.0,
            1500.0,
            12_400.0,
            999_949_999.0,
            999_950_000.0,
            1_000_000_000.0,
            1_234_000_000.0,
            1_500_000_000.0,
            10_000_000_000.0,
            100_000_000_000.0,
        ];
        assert_eq!(labels.map(amount_label), ["0", "999", "1.5k", "12k", "999.9M", "1B", "1B", "1.23B", "1.5B", "10B", "100B"]);
    }

    #[test]
    fn 정확한_수는_세_자리마다_끊고_단위를_붙인다() {
        assert_eq!([1.0, 0.0, 1_234_567.0].map(exact_label), ["1 token", "0 tokens", "1,234,567 tokens"]);
    }
}
