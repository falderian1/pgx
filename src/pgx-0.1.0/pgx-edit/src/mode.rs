#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Insert,
    Select,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Mode::Normal => "normal",
            Mode::Insert => "insert",
            Mode::Select => "select",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Mode;

    #[test]
    fn labels() {
        assert_eq!(Mode::Normal.label(), "normal");
        assert_eq!(Mode::Insert.label(), "insert");
        assert_eq!(Mode::Select.label(), "select");
    }
}
