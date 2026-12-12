//! Editing a text string with a caret and a selection: the keys a text field understands.
//! Pure logic over a [`TextLayout`]; the application feeds it keystrokes and shows the result.

use parley::editing::Selection as WordSelection;
use parley::{Affinity, Cursor};

use crate::TextLayout;

/// The caret and the other end of the selection (the same when nothing is selected), as byte
/// offsets into the text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub anchor: usize,
    pub caret: usize,
}

impl Selection {
    pub fn at(index: usize) -> Self {
        Self {
            anchor: index,
            caret: index,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.anchor == self.caret
    }

    /// The selected range, start first.
    pub fn range(&self) -> (usize, usize) {
        (self.anchor.min(self.caret), self.anchor.max(self.caret))
    }

    /// Move the caret to `index`; the anchor follows unless the selection is being extended.
    pub fn move_to(&mut self, index: usize, extend: bool) {
        self.caret = index;
        if !extend {
            self.anchor = index;
        }
    }
}

/// What a key press asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    Backspace,
    Delete,
    Left,
    Right,
    WordLeft,
    WordRight,
    Up,
    Down,
    Home,
    End,
    /// Start of the whole text.
    TextStart,
    /// End of the whole text.
    TextEnd,
    Enter,
    SelectAll,
    /// Typed or pasted text, replacing the selection.
    Insert(String),
}

impl TextLayout {
    fn cursor(&self, index: usize) -> Cursor {
        Cursor::from_byte_index(
            &self.layout,
            index.min(self.text.len()),
            Affinity::Downstream,
        )
    }

    /// One character (cluster) to the left or right.
    pub fn step(&self, index: usize, forward: bool) -> usize {
        let c = self.cursor(index);
        if forward {
            c.next_visual(&self.layout).index()
        } else {
            c.previous_visual(&self.layout).index()
        }
    }

    /// One word to the left or right.
    pub fn word_step(&self, index: usize, forward: bool) -> usize {
        let c = self.cursor(index);
        if forward {
            c.next_visual_word(&self.layout).index()
        } else {
            c.previous_visual_word(&self.layout).index()
        }
    }

    /// The byte range of the word at layout point `(x, y)`, without the spaces after it. Past the
    /// end of the text it is the last word.
    pub fn word_at(&self, x: f64, y: f64) -> (usize, usize) {
        let r = WordSelection::word_from_point(&self.layout, x as f32, y as f32).text_range();
        let len = self.text.len();
        let (a, b) = (r.start.min(len), r.end.min(len));
        let kept = self.text[a..b].trim_end().len();
        (a, if kept > 0 { a + kept } else { b })
    }

    /// The start or end of the line holding `index`.
    pub fn line_edge(&self, index: usize, end: bool) -> usize {
        let y = self.caret(index).center().y;
        self.hit(if end { 1e9 } else { -1e9 }, y)
    }

    /// The position one line up or down, keeping the horizontal position. At the first or last
    /// line it goes to the start or end of the text, as text fields do.
    pub fn line_step(&self, index: usize, down: bool) -> usize {
        let c = self.caret(index);
        let y = if down {
            c.y1 + c.height() * 0.5
        } else {
            c.y0 - c.height() * 0.5
        };
        if y < 0.0 {
            return 0;
        }
        if y > self.height {
            return self.text.len();
        }
        self.hit(c.x0, y)
    }
}

/// Apply `key` to `text` with selection `sel`. Returns the new text if it changed; the
/// selection is updated either way. `extend` (Shift) grows the selection instead of moving it.
pub fn apply(
    sel: &mut Selection,
    text: &str,
    layout: &TextLayout,
    key: Key,
    extend: bool,
) -> Option<String> {
    let len = text.len();
    sel.anchor = sel.anchor.min(len);
    sel.caret = sel.caret.min(len);
    let replace = |sel: &mut Selection, from: usize, to: usize, with: &str| -> Option<String> {
        let (from, to) = (from.min(len), to.min(len));
        let mut s = String::with_capacity(len + with.len());
        s.push_str(&text[..from]);
        s.push_str(with);
        s.push_str(&text[to..]);
        *sel = Selection::at(from + with.len());
        Some(s)
    };
    match key {
        Key::Insert(s) => {
            let s: String = s
                .chars()
                .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
                .collect();
            if s.is_empty() && sel.is_empty() {
                return None;
            }
            let (a, b) = sel.range();
            replace(sel, a, b, &s)
        }
        Key::Enter => {
            let (a, b) = sel.range();
            replace(sel, a, b, "\n")
        }
        Key::Backspace | Key::Delete => {
            if !sel.is_empty() {
                let (a, b) = sel.range();
                return replace(sel, a, b, "");
            }
            let forward = key == Key::Delete;
            let other = layout.step(sel.caret, forward);
            if other == sel.caret {
                return None;
            }
            let (a, b) = (other.min(sel.caret), other.max(sel.caret));
            replace(sel, a, b, "")
        }
        Key::Left | Key::Right => {
            let forward = key == Key::Right;
            if !extend && !sel.is_empty() {
                // Collapse to the edge the arrow points at.
                let (a, b) = sel.range();
                *sel = Selection::at(if forward { b } else { a });
            } else {
                sel.move_to(layout.step(sel.caret, forward), extend);
            }
            None
        }
        Key::WordLeft | Key::WordRight => {
            sel.move_to(layout.word_step(sel.caret, key == Key::WordRight), extend);
            None
        }
        Key::Up | Key::Down => {
            sel.move_to(layout.line_step(sel.caret, key == Key::Down), extend);
            None
        }
        Key::Home => {
            sel.move_to(layout.line_edge(sel.caret, false), extend);
            None
        }
        Key::End => {
            sel.move_to(layout.line_edge(sel.caret, true), extend);
            None
        }
        Key::TextStart => {
            sel.move_to(0, extend);
            None
        }
        Key::TextEnd => {
            sel.move_to(len, extend);
            None
        }
        Key::SelectAll => {
            *sel = Selection {
                anchor: 0,
                caret: len,
            };
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{layout, TextStyle};

    /// Apply a sequence of keys, laying the text out again after every change.
    fn run(start: &str, mut sel: Selection, keys: &[(Key, bool)]) -> (String, Selection) {
        let mut text = start.to_string();
        for (k, extend) in keys {
            let l = layout(&text, &TextStyle::default(), None);
            if let Some(t) = apply(&mut sel, &text, &l, k.clone(), *extend) {
                text = t;
            }
        }
        (text, sel)
    }

    fn ins(s: &str) -> (Key, bool) {
        (Key::Insert(s.into()), false)
    }

    #[test]
    fn typing_builds_a_string_and_moves_the_caret() {
        let (t, s) = run("", Selection::at(0), &[ins("H"), ins("i"), ins(" there")]);
        assert_eq!((t.as_str(), s), ("Hi there", Selection::at(8)));
        // Insert in the middle.
        let (t, s) = run("Hello", Selection::at(2), &[ins("--")]);
        assert_eq!((t.as_str(), s.caret), ("He--llo", 4));
    }

    #[test]
    fn backspace_and_delete_remove_one_character_or_the_selection() {
        let (t, s) = run("abc", Selection::at(3), &[(Key::Backspace, false)]);
        assert_eq!((t.as_str(), s.caret), ("ab", 2));
        let (t, s) = run("abc", Selection::at(0), &[(Key::Delete, false)]);
        assert_eq!((t.as_str(), s.caret), ("bc", 0));
        // Nothing to remove at the ends.
        let (t, _) = run("abc", Selection::at(0), &[(Key::Backspace, false)]);
        assert_eq!(t, "abc");
        let (t, _) = run("abc", Selection::at(3), &[(Key::Delete, false)]);
        assert_eq!(t, "abc");
        // A selection goes in one piece, and typing replaces it.
        let (t, s) = run(
            "hello world",
            Selection {
                anchor: 0,
                caret: 5,
            },
            &[(Key::Backspace, false)],
        );
        assert_eq!((t.as_str(), s), (" world", Selection::at(0)));
        let (t, _) = run(
            "hello world",
            Selection {
                anchor: 6,
                caret: 11,
            },
            &[ins("there")],
        );
        assert_eq!(t, "hello there");
    }

    #[test]
    fn deleting_removes_whole_characters_not_bytes() {
        let (t, s) = run(
            "aé日😀",
            Selection::at("aé日😀".len()),
            &[(Key::Backspace, false)],
        );
        assert_eq!((t.as_str(), s.caret), ("aé日", "aé日".len()));
        let (t, _) = run(&t, s, &[(Key::Backspace, false), (Key::Backspace, false)]);
        assert_eq!(t, "a");
        // A letter with a combining accent is one character to the user.
        let word = "e\u{301}x";
        let (t, _) = run(
            word,
            Selection::at(word.len()),
            &[(Key::Backspace, false), (Key::Backspace, false)],
        );
        assert_eq!(t, "");
    }

    #[test]
    fn arrows_move_collapse_and_extend() {
        let (_, s) = run(
            "abc",
            Selection::at(0),
            &[(Key::Right, false), (Key::Right, false)],
        );
        assert_eq!(s, Selection::at(2));
        let (_, s) = run(
            "abc",
            Selection::at(1),
            &[(Key::Right, true), (Key::Right, true)],
        );
        assert_eq!(
            s,
            Selection {
                anchor: 1,
                caret: 3
            }
        );
        // Without Shift an arrow collapses to the edge it points at.
        let (_, s) = run(
            "abc",
            Selection {
                anchor: 0,
                caret: 3,
            },
            &[(Key::Left, false)],
        );
        assert_eq!(s, Selection::at(0));
        let (_, s) = run(
            "abc",
            Selection {
                anchor: 0,
                caret: 3,
            },
            &[(Key::Right, false)],
        );
        assert_eq!(s, Selection::at(3));
        // They stop at the ends.
        let (_, s) = run("ab", Selection::at(0), &[(Key::Left, false)]);
        assert_eq!(s, Selection::at(0));
        let (_, s) = run("ab", Selection::at(2), &[(Key::Right, false)]);
        assert_eq!(s, Selection::at(2));
    }

    #[test]
    fn the_word_under_a_point_has_no_trailing_space_and_clamps_at_the_ends() {
        let text = "hello brave  new\nworld";
        let l = layout(text, &TextStyle::default(), None);
        let at = |i: usize| {
            let r = l.caret(i);
            (r.x0 + 1.0, r.center().y)
        };
        let word = |i: usize| {
            let (x, y) = at(i);
            let (a, b) = l.word_at(x, y);
            &text[a..b]
        };
        assert_eq!(word(1), "hello");
        assert_eq!(word(8), "brave");
        assert_eq!(word(14), "new");
        assert_eq!(word(19), "world", "a word on the second line");
        // Far past the end of the line and of the text: the last word.
        let (a, b) = l.word_at(1e6, l.caret(19).center().y);
        assert_eq!(&text[a..b], "world");
        // An empty text has no word.
        let e = layout("", &TextStyle::default(), None);
        assert_eq!(e.word_at(5.0, 5.0), (0, 0));
    }

    #[test]
    fn words_lines_and_whole_text() {
        let (_, s) = run(
            "one two three",
            Selection::at(0),
            &[(Key::WordRight, false)],
        );
        assert!(s.caret >= 3 && s.caret <= 4, "{s:?}");
        let (_, s) = run(
            "one two three",
            Selection::at(13),
            &[(Key::WordLeft, false)],
        );
        assert_eq!(s.caret, 8);
        let text = "first line\nsecond line";
        let (_, s) = run(text, Selection::at(15), &[(Key::Home, false)]);
        assert_eq!(s.caret, 11);
        let (_, s) = run(text, Selection::at(2), &[(Key::End, false)]);
        assert_eq!(s.caret, 10);
        let (_, s) = run(
            text,
            Selection::at(5),
            &[(Key::TextEnd, false), (Key::TextStart, true)],
        );
        assert_eq!(
            s,
            Selection {
                anchor: text.len(),
                caret: 0
            }
        );
        let (_, s) = run(text, Selection::at(3), &[(Key::SelectAll, false)]);
        assert_eq!(
            s,
            Selection {
                anchor: 0,
                caret: text.len()
            }
        );
    }

    #[test]
    fn up_and_down_keep_the_column() {
        let text = "abcdef\nghijkl\nmnopqr";
        // The caret keeps its horizontal position, not its character count, so in a
        // proportional font it may land one character either side of the same column.
        let near = |got: usize, want: usize| got.abs_diff(want) <= 1;
        let (_, s) = run(text, Selection::at(3), &[(Key::Down, false)]);
        assert!(near(s.caret, 10), "next line, same column: {s:?}");
        let (_, s) = run(
            text,
            Selection::at(3),
            &[(Key::Down, false), (Key::Down, false)],
        );
        assert!(near(s.caret, 17), "{s:?}");
        let (_, s) = run(text, Selection::at(10), &[(Key::Up, false)]);
        assert!(near(s.caret, 3), "{s:?}");
        // The top line goes to the start, the bottom line to the end.
        let (_, s) = run(text, Selection::at(3), &[(Key::Up, false)]);
        assert_eq!(s.caret, 0);
        let (_, s) = run(text, Selection::at(17), &[(Key::Down, false)]);
        assert_eq!(s.caret, text.len());
        // Shift extends.
        let (_, s) = run(text, Selection::at(3), &[(Key::Down, true)]);
        assert_eq!(s.anchor, 3);
        assert!(near(s.caret, 10), "{s:?}");
    }

    #[test]
    fn enter_and_odd_input() {
        let (t, s) = run("ab", Selection::at(1), &[(Key::Enter, false)]);
        assert_eq!((t.as_str(), s.caret), ("a\nb", 2));
        // Control characters are not typed; a tab and a newline are.
        let (t, _) = run("", Selection::at(0), &[ins("a\u{7}b\tc\nd\u{1b}")]);
        assert_eq!(t, "ab\tc\nd");
        // Empty insertions change nothing (and do not count as an edit).
        let l = layout("x", &TextStyle::default(), None);
        let mut sel = Selection::at(1);
        assert_eq!(
            apply(&mut sel, "x", &l, Key::Insert(String::new()), false),
            None
        );
        // Out-of-range selections from a stale state are clamped, not a crash.
        let mut sel = Selection {
            anchor: 99,
            caret: 77,
        };
        let _ = apply(&mut sel, "x", &l, Key::Backspace, false);
        assert!(sel.caret <= 1);
    }
}
