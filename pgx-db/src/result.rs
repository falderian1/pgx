use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultSet {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Option<String>>>,
    pub command_tag: String,
    pub elapsed: Duration,
    pub truncated: bool,
}

impl ResultSet {
    pub fn new(command_tag: String, elapsed: Duration) -> Self {
        Self {
            columns: Vec::new(),
            rows: Vec::new(),
            command_tag,
            elapsed,
            truncated: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ResultSet;
    use std::time::Duration;

    #[test]
    fn tracks_truncation() {
        let mut set = ResultSet::new("SELECT 1".into(), Duration::from_millis(5));
        set.truncated = true;
        assert!(set.truncated);
        assert_eq!(set.command_tag, "SELECT 1");
    }
}
