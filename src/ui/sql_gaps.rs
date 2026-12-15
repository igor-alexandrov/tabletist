//! Room the SQL editor leaves open between two lines of its script, for
//! what it draws there and is not the script: the card of a block the
//! assistant suggested. The rows under a gap move down by its height, so
//! the caret, a click, the gutter's numbers and the bands behind the text
//! all go by where the rows are drawn, and the gap holds no text.

use std::sync::Arc;

use egui::Galley;

/// Room `height` tall under the 1-based `line` of a script: under its
/// last row, where a long line wraps to several.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gap {
    pub line: usize,
    pub height: f32,
}

/// `galley`, a script laid out one galley row per row the editor shows,
/// with `gaps` open: each row under a gap's line moves down by its
/// height, and the galley grows by them all. A gap under a line the
/// script does not have, or of no height, opens nothing.
pub fn open(galley: Arc<Galley>, gaps: &[Gap]) -> Arc<Galley> {
    let under = |line: usize| -> f32 {
        gaps.iter()
            .filter(|gap| gap.line == line && gap.height > 0.0)
            .map(|gap| gap.height)
            .sum()
    };
    if gaps.iter().all(|gap| gap.height <= 0.0) {
        return galley;
    }
    let mut galley = Arc::unwrap_or_clone(galley);
    let (mut line, mut down) = (1, 0.0);
    for row in &mut galley.rows {
        row.pos.y += down;
        if row.ends_with_newline {
            down += under(line);
            line += 1;
        }
    }
    // The last line has no newline after it.
    down += under(line);
    galley.rect.max.y += down;
    galley.mesh_bounds.max.y += down;
    Arc::new(galley)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `text` laid out in egui's own font, a row per line.
    fn laid(text: &str) -> Arc<Galley> {
        let mut galley = None;
        let mut harness = crate::testing::Harness::new();
        harness.frame_with(|ui| {
            let font = egui::FontId::monospace(13.0);
            let laid = ui.fonts_mut(|fonts| {
                fonts.layout_no_wrap(text.to_owned(), font, egui::Color32::WHITE)
            });
            galley = Some(laid);
        });
        galley.expect("laid out")
    }

    fn tops(galley: &Galley) -> Vec<f32> {
        galley.rows.iter().map(|row| row.pos.y).collect()
    }

    #[test]
    fn the_rows_under_a_gap_move_down_by_its_height_and_the_galley_grows() {
        let before = laid("select 1;\nselect 2;\nselect 3;");
        let after = open(
            before.clone(),
            &[Gap {
                line: 1,
                height: 40.0,
            }],
        );
        let (was, is) = (tops(&before), tops(&after));
        assert_eq!(is[0], was[0]);
        assert_eq!(is[1], was[1] + 40.0);
        assert_eq!(is[2], was[2] + 40.0);
        assert_eq!(after.rect.height(), before.rect.height() + 40.0);
        // The text is the same text: a gap holds none.
        assert_eq!(after.text(), before.text());
    }

    #[test]
    fn gaps_add_up_and_one_under_the_last_line_only_grows_the_galley() {
        let before = laid("a\nb\nc");
        let gaps = [
            Gap {
                line: 1,
                height: 10.0,
            },
            Gap {
                line: 2,
                height: 5.0,
            },
            Gap {
                line: 3,
                height: 7.0,
            },
        ];
        let after = open(before.clone(), &gaps);
        let (was, is) = (tops(&before), tops(&after));
        assert_eq!(is, [was[0], was[1] + 10.0, was[2] + 15.0]);
        assert_eq!(after.rect.height(), before.rect.height() + 22.0);
    }

    #[test]
    fn a_gap_of_no_height_or_under_no_line_opens_nothing() {
        let before = laid("a\nb");
        let none = Gap {
            line: 1,
            height: 0.0,
        };
        assert!(Arc::ptr_eq(&open(before.clone(), &[none]), &before));
        let past = Gap {
            line: 9,
            height: 30.0,
        };
        assert_eq!(tops(&open(before.clone(), &[past])), tops(&before));
    }

    #[test]
    fn a_click_in_the_rows_under_a_gap_finds_their_text_and_the_caret_goes_by_them() {
        let before = laid("select 1;\nselect 2;");
        let after = open(
            before.clone(),
            &[Gap {
                line: 1,
                height: 50.0,
            }],
        );
        let second = after.rows[1].rect();
        let was = before.rows[1].rect();
        assert!(second.top() >= was.top() + 50.0, "{second:?} {was:?}");
        // Where the second line was is in the gap now: not on it.
        let gap = after.cursor_from_pos(egui::vec2(was.left() + 1.0, was.center().y));
        assert!(gap.index.0 < 10, "{}", gap.index.0);
        let at = after.cursor_from_pos(egui::vec2(second.left() + 1.0, second.center().y));
        // "select 1;\n" is ten characters: the click is on the second line.
        assert_eq!(at.index.0, 10);
        let caret = after.pos_from_cursor(egui::text::CCursor::new(12));
        assert!(caret.top() >= second.top() && caret.bottom() <= second.bottom());
    }
}
