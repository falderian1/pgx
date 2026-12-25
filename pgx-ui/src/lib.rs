//! ratatui widgets for pgx.

pub mod command;
pub mod completion;
pub mod context_menu;
pub mod design;
pub mod editor;
pub mod explain;
pub mod help;
pub mod hints;
pub mod layout;
pub mod modal;
pub mod pager;
pub mod pages;
pub mod picker;
pub mod results;
pub mod schema_map;
pub mod scroll;
pub mod status;
pub mod tabs;
pub mod theme;
pub mod toast;
pub mod tree;
pub mod which_key;

#[cfg(test)]
pub(crate) mod testing {
    use ratatui::{Frame, Terminal, backend::TestBackend, buffer::Buffer};

    pub fn render_to_string(width: u16, height: u16, draw: impl FnOnce(&mut Frame<'_>)) -> String {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).expect("test backend");
        terminal.draw(draw).expect("test draw");
        buffer_to_string(terminal.backend().buffer())
    }

    pub fn buffer_to_string(buffer: &Buffer) -> String {
        let mut out = String::new();
        for y in 0..buffer.area.height {
            for x in 0..buffer.area.width {
                let index = y as usize * buffer.area.width as usize + x as usize;
                out.push_str(buffer.content[index].symbol());
            }
            out.push('\n');
        }
        out
    }
}
