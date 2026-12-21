//! Grapheme clusters: a cell's base character plus the zero-width characters the terminal stored with it.
//! Combining accents are drawn over the base; emoji sequences are shaped whole, so they need the platform's shaper.

/// How to draw a cell's text.
#[derive(Debug, PartialEq, Eq)]
pub enum Cluster<'a> {
    /// Just the base character.
    Single(char),
    /// A base with combining marks to overlay on it.
    Combining(char, &'a [char]),
    /// An emoji sequence (ZWJ, skin tone, keycap, flag) that has to be shaped as one glyph.
    Sequence(char, &'a [char]),
}

const VS15: char = '\u{FE0E}';

fn is_regional_indicator(c: char) -> bool {
    ('\u{1F1E6}'..='\u{1F1FF}').contains(&c)
}

/// Marks that join or modify an emoji: ZWJ, VS16, the keycap, skin tones and tags.
fn is_emoji_joiner(c: char) -> bool {
    matches!(c, '\u{200D}' | '\u{FE0F}' | '\u{20E3}' | '\u{1F3FB}'..='\u{1F3FF}' | '\u{E0020}'..='\u{E007F}')
}

/// Classifies the cell's character `c` and its zero-width characters.
pub fn cluster(c: char, zerowidth: Option<&[char]>) -> Cluster<'_> {
    let Some(marks) = zerowidth.filter(|m| m.iter().any(|&z| z != VS15)) else {
        return Cluster::Single(c);
    };
    if is_regional_indicator(c) || marks.iter().any(|&m| is_emoji_joiner(m)) {
        Cluster::Sequence(c, marks)
    } else {
        Cluster::Combining(c, marks)
    }
}

/// Replaces `out` with the base followed by its marks.
pub fn write_text(base: char, marks: &[char], out: &mut String) {
    out.clear();
    out.push(base);
    out.extend(marks);
}

#[cfg(test)]
mod tests {
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::grid::Dimensions;
    use alacritty_terminal::index::{Column, Line};
    use alacritty_terminal::term::test::TermSize;
    use alacritty_terminal::term::{Config, Term};
    use alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};

    use super::*;

    #[test]
    fn plain_character_is_single() {
        assert_eq!(cluster('a', None), Cluster::Single('a'));
        assert_eq!(cluster('a', Some(&[])), Cluster::Single('a'));
    }

    #[test]
    fn accent_is_combining() {
        assert_eq!(cluster('e', Some(&['\u{301}'])), Cluster::Combining('e', &['\u{301}']));
    }

    #[test]
    fn text_presentation_selector_alone_is_single() {
        assert_eq!(cluster('☺', Some(&['\u{FE0E}'])), Cluster::Single('☺'));
    }

    #[test]
    fn emoji_joiners_make_sequences() {
        let zwj = ['\u{200D}', '💻'];
        assert_eq!(cluster('👩', Some(&zwj)), Cluster::Sequence('👩', &zwj));
        let tone = ['\u{1F3FD}'];
        assert_eq!(cluster('👍', Some(&tone)), Cluster::Sequence('👍', &tone));
        let keycap = ['\u{FE0F}', '\u{20E3}'];
        assert_eq!(cluster('1', Some(&keycap)), Cluster::Sequence('1', &keycap));
        let flag = ['🇪'];
        assert_eq!(cluster('🇸', Some(&flag)), Cluster::Sequence('🇸', &flag));
    }

    #[test]
    fn writes_base_then_marks() {
        let mut out = String::from("old");
        write_text('e', &['\u{301}'], &mut out);
        assert_eq!(out, "e\u{301}");
    }

    fn zerowidth_at(term: &Term<VoidListener>, col: usize) -> Vec<char> {
        term.grid()[Line(0)][Column(col)].zerowidth().unwrap_or(&[]).to_vec()
    }

    #[test]
    fn terminal_stores_marks_on_the_base_cell() {
        let mut term = Term::new(Config::default(), &TermSize::new(20, 2), VoidListener);
        Processor::<StdSyncHandler>::new().advance(&mut term, "e\u{301} 👩\u{200d}💻 🇸🇪".as_bytes());
        assert_eq!(term.columns(), 20);
        assert_eq!(zerowidth_at(&term, 0), ['\u{301}']);
        // The ZWJ joins 👩 in cell 2, but 💻 starts a cell of its own (4).
        assert_eq!(zerowidth_at(&term, 2), ['\u{200D}']);
        assert_eq!(term.grid()[Line(0)][Column(4)].c, '💻');
        // A flag's two indicators are two cells, so flags need grid work.
        let row = &term.grid()[Line(0)];
        let second = (0..20).find(|&col| row[Column(col)].c == '🇪').expect("🇪 has a cell of its own");
        assert!(row[Column(second - 2)].zerowidth().is_none());
    }
}
