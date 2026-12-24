//! The totals of the selected numbers as the footers write them: a table's
//! and the SQL editor's in the desktop looks, and Omarchy's status line.

use egui::{CursorIcon, Rect, Response, Role, Sense, Ui, WidgetInfo, pos2, vec2};

use crate::i18n::{Locale, Msgid, fill, gettext, msgid, ngettext, number, numbers::group_number};
use crate::settings::Settings;
use crate::totals::Totals;
use crate::typography::Text;
use crate::ui::focus::{self, Link as _};
use crate::ui::{Paint, widgets};

/// How tall the place of a number to click is.
const HEIGHT: f32 = 20.0;

/// One thing a footer says of the numbers selected.
pub struct Piece {
    /// "Sum 1,240.50", as the look writes it.
    pub text: String,
    /// What a click copies: the number as a database takes it. None for
    /// how many cells counted.
    copies: Option<String>,
}

/// What a footer says of `totals`, the first to stay first: the sum, how
/// many cells counted where not every one did, the average, the smallest
/// and the largest.
pub fn pieces(totals: &Totals, paint: Paint, settings: &Settings) -> Vec<Piece> {
    let locale = paint.locale;
    let grouped = settings.grouped(paint.layout());
    // Our words are lower case in the terminal look; the number is not
    // ours.
    let say =
        |words: Msgid, values: &[(&str, &str)]| fill(&paint.look.label(&words.say(locale)), values);
    let one = |words: Msgid, plain: &str| {
        let shown = match grouped {
            true => group_number(locale, plain),
            false => plain.into(),
        };
        Piece {
            text: say(words, &[("{n}", &shown)]),
            copies: Some(plain.to_owned()),
        }
    };
    // Translators: the sum of the numbers selected, in the footer.
    let mut pieces = vec![one(msgid("Sum {n}"), &totals.sum)];
    if totals.numbers < totals.cells {
        let counted = ngettext(
            locale,
            // Translators: how many of the selected cells the sum beside
            // it is of: the others are empty or no number. The form
            // follows {total}.
            "{n} of {total} cell",
            "{n} of {total} cells",
            totals.cells,
        );
        pieces.push(Piece {
            text: fill(
                &paint.look.label(&counted),
                &[
                    ("{n}", &number(locale, totals.numbers)),
                    ("{total}", &number(locale, totals.cells)),
                ],
            ),
            copies: None,
        });
    }
    pieces.extend([
        // Translators: the average of the numbers selected, kept short.
        one(msgid("Avg {n}"), &totals.average),
        // Translators: the smallest of the numbers selected, kept short.
        one(msgid("Min {n}"), &totals.smallest),
        // Translators: the largest of the numbers selected, kept short.
        one(msgid("Max {n}"), &totals.largest),
    ]);
    pieces
}

/// Keeps of `pieces` what fits `room`, each as wide as `width` says and
/// `gap` apart. They go from the end, and a sum that is not of every cell
/// never stands without saying so.
pub fn fit(pieces: &mut Vec<Piece>, room: f32, gap: f32, width: impl Fn(&str) -> f32) {
    let mut taken = 0.0;
    let mut keep = pieces
        .iter()
        .take_while(|piece| {
            taken += width(&piece.text) + gap;
            taken <= room
        })
        .count();
    if keep == 1 && pieces.get(1).is_some_and(|piece| piece.copies.is_none()) {
        keep = 0;
    }
    pieces.truncate(keep);
}

/// Keeps of `pieces` the sum, with how many cells it is of.
pub fn sum_alone(pieces: &mut Vec<Piece>) {
    let counted = pieces.get(1).is_some_and(|piece| piece.copies.is_none());
    pieces.truncate(1 + usize::from(counted));
}

/// How much room `pieces` take, each as wide as `width` says and with
/// `gap` after it.
pub fn taken(pieces: &[Piece], gap: f32, width: impl Fn(&str) -> f32) -> f32 {
    pieces.iter().map(|piece| width(&piece.text) + gap).sum()
}

/// Says what the response of a drawn `piece` is, and copies its number on a
/// click.
fn act(ui: &Ui, response: Response, piece: &Piece, locale: Locale) {
    let Some(copies) = &piece.copies else {
        return;
    };
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &piece.text));
    let response = response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(gettext(locale, "Click to copy"));
    if response.clicked() {
        ui.ctx().copy_text(copies.clone());
        let said = gettext(locale, "Copied {what}");
        crate::ui::toast::say(ui.ctx(), &fill(&said, &[("{what}", copies)]));
    }
}

/// Draws `piece` in the layout, in `color`. A click on a number copies it.
pub fn label(ui: &mut Ui, piece: &Piece, color: egui::Color32, paint: Paint) {
    let look = &paint.look;
    let sense = match piece.copies {
        Some(_) => Sense::click(),
        None => Sense::hover(),
    };
    let response = Text::one(look, widgets::secondary(look), &piece.text, color)
        .layout(ui.ctx())
        .label_sense(ui, sense);
    act(ui, response, piece, paint.locale);
}

/// Paints `piece` with its left end at `x` around `y`, in `color`. A click
/// on a number copies it. Says how wide it is.
pub fn show(ui: &Ui, (x, y): (f32, f32), piece: &Piece, color: egui::Color32, paint: Paint) -> f32 {
    let look = &paint.look;
    let text = Text::one(look, widgets::secondary(look), &piece.text, color);
    if piece.copies.is_none() {
        return widgets::paint_label(ui, x, y, text);
    }
    let width = widgets::paint_text(ui, x, y, text);
    let place = Rect::from_min_size(pos2(x, y - HEIGHT / 2.0), vec2(width, HEIGHT));
    // By its first word, not the number: the pointer and the keyboard stay
    // on it while the selection changes.
    let word = piece.text.split(' ').next().unwrap_or_default();
    let id = ui.scope_id().with(("total", word));
    let response = ui.interact(place, id, Sense::click());
    // The tight ring of a text that is clicked.
    focus::hint(ui, &response, place, focus::Ring::Outer { radius: 3 });
    act(ui, response, piece, paint.locale);
    width
}
