// SPDX-License-Identifier: MIT
pub fn display(tag: &str) -> String {
    if let Some(number) = tag.strip_prefix("v0.2.0-beta.") {
        if !number.is_empty() && number.bytes().all(|c| c.is_ascii_digit()) {
            return format!("CLBB BETA-{number}");
        }
    }
    tag.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_series_preserves_the_full_sequence_number() {
        assert_eq!(display("v0.2.0-beta.1"), "CLBB BETA-1");
        assert_eq!(display("v0.2.0-beta.123"), "CLBB BETA-123");
        assert_eq!(display("v0.1.0-beta.3"), "v0.1.0-beta.3");
    }
}
