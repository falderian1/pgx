//! Pure editor engine for pgx: buffer, selections, modes, motions, operators,
//! undo, registers, keymap, and SQL highlighting. No UI, DB, or I/O dependencies.

pub mod buffer;
pub mod command;
pub mod context;
pub mod editor;
pub mod format;
pub mod highlight;
pub mod keymap;
pub mod mode;
pub mod motion;
pub mod operator;
pub mod register;
pub mod selection;
pub mod syntax;
pub mod undo;

#[cfg(test)]
mod tests {
    use crate::{
        command::Command,
        editor::EditorState,
        keymap::{Key, Keymap},
        mode::Mode,
        motion::Motion,
        operator::Operator,
        selection::Selection,
    };

    /// One row of the 200-case table. Expected values come from naive reference
    /// implementations below, independent of the engine's rope-based logic.
    struct Case {
        name: String,
        text: &'static str,
        kind: Kind,
    }

    enum Kind {
        Motion(Motion, usize),
        Operator(Operator, String),
        Edit(Command, String),
    }

    const SAMPLES: &[&str] = &[
        "a",
        "hello",
        "hello world",
        "one two three",
        "  indented",
        "abc\ndef",
        "select id from users;",
        "déjà vu",
        "E'quoted' -- tail",
        "x = 1;\ny = 2;",
        "alpha_beta gamma",
        "MiXeD Case",
        "a  b   c",
        "select\n  a,\n  b\nfrom t;",
        "trailing   ",
        "'' embedded ''",
        "line1\r\nline2",
        "fn(a,b) + fn(c,d)",
        "日本語 test",
        "end",
    ];

    fn naive_word_forward(chars: &[char], from: usize) -> usize {
        let word = |ch: char| ch.is_alphanumeric() || ch == '_';
        let mut i = from.min(chars.len());
        while i < chars.len() && word(chars[i]) {
            i += 1;
        }
        while i < chars.len() && !word(chars[i]) {
            i += 1;
        }
        i
    }

    fn naive_swap_case(text: &str) -> String {
        text.chars()
            .map(|ch| {
                if ch.is_uppercase() {
                    ch.to_lowercase().next().unwrap_or(ch)
                } else {
                    ch.to_uppercase().next().unwrap_or(ch)
                }
            })
            .collect()
    }

    fn cases() -> Vec<Case> {
        let mut cases = Vec::with_capacity(200);

        for text in SAMPLES {
            let chars: Vec<char> = text.chars().collect();
            let len = chars.len();
            let line_end = text
                .find('\n')
                .map(|index| {
                    if index > 0 && text.as_bytes()[index - 1] == b'\r' {
                        index - 1
                    } else {
                        index
                    }
                })
                .unwrap_or(len);
            let motions = [
                ("right", Motion::Right, 1.min(len)),
                (
                    "word_forward",
                    Motion::WordForward,
                    naive_word_forward(&chars, 0),
                ),
                ("line_end", Motion::LineEnd, line_end),
                ("doc_end", Motion::DocEnd, len),
                ("left_from_end", Motion::Left, len.saturating_sub(1)),
            ];
            for (name, motion, expected) in motions {
                cases.push(Case {
                    name: format!("motion:{name}"),
                    text,
                    kind: Kind::Motion(motion, expected),
                });
            }
        }

        for text in SAMPLES {
            let mut chars: Vec<char> = text.chars().collect();
            let _removed: Vec<char> = chars.drain(..1).collect();
            let remaining: String = chars.into_iter().collect();
            cases.push(Case {
                name: "operator:delete".into(),
                text,
                kind: Kind::Operator(Operator::Delete, remaining),
            });
            cases.push(Case {
                name: "operator:yank".into(),
                text,
                kind: Kind::Operator(Operator::Yank, text.to_string()),
            });
            cases.push(Case {
                name: "operator:swap_case".into(),
                text,
                kind: Kind::Operator(Operator::SwapCase, naive_swap_case(text)),
            });
        }

        for text in SAMPLES {
            let inserted = format!("{text}X");
            cases.push(Case {
                name: "edit:insert_text".into(),
                text,
                kind: Kind::Edit(Command::InsertText("X".into()), inserted),
            });
            cases.push(Case {
                name: "edit:open_below".into(),
                text,
                kind: Kind::Edit(Command::OpenBelow, format!("{text}\n")),
            });
        }

        cases
    }

    #[test]
    fn table_driven_motions_operators_and_edits() {
        let cases = cases();
        assert_eq!(cases.len(), 200);

        for case in cases {
            let mut editor = EditorState::new(case.text);
            match case.kind {
                Kind::Motion(motion, expected) => {
                    let start = if motion == Motion::Left {
                        case.text.chars().count()
                    } else {
                        0
                    };
                    editor.set_selection(Selection::point(start));
                    crate::command::apply(&mut editor, Command::Motion(motion));
                    assert_eq!(
                        editor.selection.head(),
                        expected,
                        "case {} on {:?}",
                        case.name,
                        case.text
                    );
                }
                Kind::Operator(operator, expected) => {
                    editor.set_selection(Selection::point(0));
                    if operator == Operator::SwapCase {
                        editor.set_selection(Selection {
                            anchor: 0,
                            head: editor.buffer.len_chars(),
                        });
                    }
                    crate::operator::apply(&mut editor, operator);
                    assert_eq!(
                        editor.buffer.text(),
                        expected,
                        "case {} on {:?}",
                        case.name,
                        case.text
                    );
                }
                Kind::Edit(command, expected) => {
                    crate::command::apply(&mut editor, command);
                    assert_eq!(
                        editor.buffer.text(),
                        expected,
                        "case {} on {:?}",
                        case.name,
                        case.text
                    );
                }
            }
        }
    }

    #[test]
    fn keymap_table_covers_all_document_keys() {
        let keymap = Keymap::normal();
        let keys = [
            'h', 'j', 'k', 'l', 'w', 'b', 'e', 'g', 'f', 't', 'F', 'T', '%', 'x', ';', 'v', 'i',
            'a', 'I', 'A', 'o', 'O', 'd', 'c', 'y', 'p', 'P', 'u', 'U', '>', '<', '~',
        ];
        for key in keys {
            assert!(
                keymap.lookup(&[Key::Char(key)]).is_some() || keymap.is_prefix(&[Key::Char(key)]),
                "key {key} is not bound"
            );
        }
        assert_eq!(Mode::Normal.label(), "normal");
    }
}
