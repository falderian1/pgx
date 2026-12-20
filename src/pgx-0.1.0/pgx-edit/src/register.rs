use crate::buffer::Buffer;

/// Unnamed yank register. The binary mirrors this to the system clipboard.
#[derive(Debug, Clone, Default)]
pub struct Register {
    value: String,
}

impl Register {
    pub fn set(&mut self, value: String) {
        self.value = value;
    }

    pub fn get(&self) -> &str {
        &self.value
    }

    pub fn yank(&mut self, buffer: &Buffer, start: usize, end: usize) {
        let value = buffer.slice(start, end);
        if !value.is_empty() {
            self.value = value;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Register;
    use crate::buffer::Buffer;

    #[test]
    fn yank_stores_slice() {
        let buffer = Buffer::new("hello world");
        let mut register = Register::default();
        register.yank(&buffer, 6, 11);
        assert_eq!(register.get(), "world");
    }

    #[test]
    fn empty_yank_does_not_overwrite() {
        let buffer = Buffer::new("hello");
        let mut register = Register::default();
        register.set("keep".into());
        register.yank(&buffer, 5, 5);
        assert_eq!(register.get(), "keep");
    }
}
