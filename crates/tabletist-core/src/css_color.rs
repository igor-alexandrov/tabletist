//! Reading a value that is a CSS colour, for the swatch drawn beside it:
//! hex, `rgb()`, `hsl()` and `oklch()`, as CSS Color 4 writes them.
//!
//! The whole value has to be the colour, with nothing around it. A named
//! colour (`red`) is left out: in a database it is usually only a word.

/// Bytes of the longest function read. A colour is far shorter, and a cell
/// is read on every frame, so a huge value costs nothing.
const LONGEST: usize = 128;

/// The colour `text` is, as red, green, blue and alpha (opaque when it has
/// none), or `None` when it is anything else. Nearly every value is, and
/// its first byte says so; nothing here allocates.
pub fn parse(text: &str) -> Option<[u8; 4]> {
    match text.as_bytes().first()? {
        b'#' => hex(text),
        b'r' | b'R' | b'h' | b'H' | b'o' | b'O' => function(text),
        _ => None,
    }
}

/// `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`.
fn hex(text: &str) -> Option<[u8; 4]> {
    let digits = text.strip_prefix('#')?;
    if !matches!(digits.len(), 3 | 4 | 6 | 8)
        || !digits.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return None;
    }
    // `#f80` is `#ff8800`: a short form's digits each stand for two.
    let (len, scale) = if digits.len() <= 4 { (1, 17) } else { (2, 1) };
    let channel = |index: usize| {
        let at = index * len;
        digits.get(at..at + len).map_or(Some(255), |hex| {
            Some(u8::from_str_radix(hex, 16).ok()? * scale)
        })
    };
    Some([channel(0)?, channel(1)?, channel(2)?, channel(3)?])
}

/// `rgb()`, `hsl()` or `oklch()`, with `rgba()` and `hsla()` as the other
/// names CSS gives the first two.
fn function(text: &str) -> Option<[u8; 4]> {
    use Component::{Missing, Number, Percent};

    if text.len() > LONGEST {
        return None;
    }
    let (name, inside) = text.strip_suffix(')')?.split_once('(')?;
    let named = |names: &[&str]| names.iter().any(|known| name.eq_ignore_ascii_case(known));
    let Arguments {
        channels: [a, b, c],
        alpha,
        commas,
    } = Arguments::read(inside)?;
    // The comma syntax is the older and the stricter one: it has no `none`.
    if commas && [a, b, c, alpha].contains(&Missing) {
        return None;
    }
    let [red, green, blue] = if named(&["rgb", "rgba"]) {
        // With commas the channels are all numbers or all percentages.
        let alike = matches!(
            (a, b, c),
            (Number(_), Number(_), Number(_)) | (Percent(_), Percent(_), Percent(_))
        );
        if commas && !alike {
            return None;
        }
        [
            a.of(255.0)? / 255.0,
            b.of(255.0)? / 255.0,
            c.of(255.0)? / 255.0,
        ]
    } else if named(&["hsl", "hsla"]) {
        // With commas only a percentage will do; without, `50` is `50%`.
        if commas && !matches!((b, c), (Percent(_), Percent(_))) {
            return None;
        }
        hsl(a.hue()?, b.of(100.0)? / 100.0, c.of(100.0)? / 100.0)
    } else if named(&["oklch"]) && !commas {
        // 100% chroma is 0.4.
        oklch(a.of(1.0)?, b.of(0.4)?, c.hue()?)
    } else {
        return None;
    };
    Some([byte(red)?, byte(green)?, byte(blue)?, byte(alpha.of(1.0)?)?])
}

/// A channel from 0 to 1 as a byte. One out of range is brought to the
/// nearer end, as CSS does; one too large to compute is no colour.
fn byte(channel: f64) -> Option<u8> {
    channel
        .is_finite()
        .then(|| (channel.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// The sRGB of a hue in degrees, a saturation and a lightness. These two are
/// held to 0 to 1 first, as browsers do for `hsl()`.
fn hsl(hue: f64, saturation: f64, lightness: f64) -> [f64; 3] {
    let lightness = lightness.clamp(0.0, 1.0);
    let spread = saturation.clamp(0.0, 1.0) * lightness.min(1.0 - lightness);
    [0.0, 8.0, 4.0].map(|offset| {
        let k = (offset + hue / 30.0) % 12.0;
        lightness - spread * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    })
}

/// The sRGB of an Oklab lightness (0 to 1), a chroma and a hue in degrees,
/// by the matrices of <https://bottosson.github.io/posts/oklab/>.
///
/// `oklch()` names colours sRGB does not have. They come out with channels
/// below 0 or above 1, which [`byte`] clamps one by one, rather than lowering
/// the chroma until the colour fits as CSS's gamut mapping does: a swatch
/// may be a little off in hue there, and costs a few multiplications.
fn oklch(lightness: f64, chroma: f64, hue: f64) -> [f64; 3] {
    let lightness = lightness.clamp(0.0, 1.0);
    let (sin, cos) = hue.to_radians().sin_cos();
    let a = chroma.max(0.0) * cos;
    let b = chroma.max(0.0) * sin;
    let l = (lightness + 0.3963377774 * a + 0.2158037573 * b).powi(3);
    let m = (lightness - 0.1055613458 * a - 0.0638541728 * b).powi(3);
    let s = (lightness - 0.0894841775 * a - 1.2914855480 * b).powi(3);
    [
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
    ]
    .map(|linear| {
        // sRGB's transfer function, from light to the stored channel.
        if linear <= 0.0031308 {
            12.92 * linear
        } else {
            1.055 * linear.powf(1.0 / 2.4) - 0.055
        }
    })
}

/// One argument of a colour function.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Component {
    Number(f64),
    Percent(f64),
    /// An angle with its unit, in degrees.
    Degrees(f64),
    /// `none`, which is drawn as 0.
    Missing,
}

impl Component {
    /// The argument as a number, where 100% is `full`. An angle is none.
    fn of(self, full: f64) -> Option<f64> {
        match self {
            Self::Number(number) => Some(number),
            Self::Percent(percent) => Some(percent / 100.0 * full),
            Self::Degrees(_) => None,
            Self::Missing => Some(0.0),
        }
    }

    /// The argument as a hue from 0 to 360 degrees, which a plain number
    /// counts too. A percentage is none.
    fn hue(self) -> Option<f64> {
        match self {
            Self::Number(degrees) | Self::Degrees(degrees) => Some(degrees.rem_euclid(360.0)),
            Self::Percent(_) => None,
            Self::Missing => Some(0.0),
        }
    }
}

/// What stands between a function's parentheses.
struct Arguments {
    channels: [Component; 3],
    /// 1 where none is written.
    alpha: Component,
    /// Whether commas separate them (`1, 2, 3, 0.5`), not spaces and a
    /// slash (`1 2 3 / 0.5`). The two do not mix.
    commas: bool,
}

impl Arguments {
    fn read(text: &str) -> Option<Self> {
        let mut rest = Rest(text);
        let first = rest.component()?;
        let commas = rest.take(',');
        let second = rest.component()?;
        if commas && !rest.take(',') {
            return None;
        }
        let third = rest.component()?;
        let alpha = if rest.take(if commas { ',' } else { '/' }) {
            rest.component()?
        } else {
            Component::Number(1.0)
        };
        rest.skip_space();
        rest.0.is_empty().then_some(Self {
            channels: [first, second, third],
            alpha,
            commas,
        })
    }
}

/// The arguments not read yet. As in CSS, space is needed only where two
/// would run together: `50%50%50%` is three.
struct Rest<'a>(&'a str);

impl<'a> Rest<'a> {
    fn skip_space(&mut self) {
        self.0 = self.0.trim_start_matches([' ', '\t', '\n', '\r', '\u{c}']);
    }

    /// Takes `mark` when it comes next, past any space.
    fn take(&mut self, mark: char) -> bool {
        self.skip_space();
        match self.0.strip_prefix(mark) {
            Some(rest) => {
                self.0 = rest;
                true
            }
            None => false,
        }
    }

    /// The run of letters and digits that comes next, a letter first: a
    /// unit or a word.
    fn word(&mut self) -> &'a str {
        let len = if self.0.starts_with(|c: char| c.is_ascii_alphabetic()) {
            self.0
                .bytes()
                .take_while(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
                .count()
        } else {
            0
        };
        let (word, rest) = self.0.split_at(len);
        self.0 = rest;
        word
    }

    /// The number that comes next as CSS writes one, so never `1.`, `inf`
    /// or `nan`, which Rust reads too.
    fn number(&mut self) -> Option<f64> {
        let bytes = self.0.as_bytes();
        let digits = |from: usize| {
            bytes[from..]
                .iter()
                .take_while(|byte| byte.is_ascii_digit())
                .count()
        };
        let signed = |at: usize| usize::from(matches!(bytes.get(at), Some(b'+' | b'-')));
        let mut end = signed(0);
        let whole = digits(end);
        end += whole;
        let fraction = match bytes.get(end) {
            Some(b'.') => digits(end + 1),
            _ => 0,
        };
        if fraction > 0 {
            end += 1 + fraction;
        } else if whole == 0 {
            return None;
        }
        if matches!(bytes.get(end), Some(b'e' | b'E')) {
            let from = end + 1 + signed(end + 1);
            // Without digits the `e` begins a unit.
            let exponent = digits(from.min(bytes.len()));
            if exponent > 0 {
                end = from + exponent;
            }
        }
        let (number, rest) = self.0.split_at(end);
        self.0 = rest;
        number.parse().ok()
    }

    fn component(&mut self) -> Option<Component> {
        self.skip_space();
        if self.0.starts_with(|c: char| c.is_ascii_alphabetic()) {
            return self
                .word()
                .eq_ignore_ascii_case("none")
                .then_some(Component::Missing);
        }
        let number = self.number()?;
        if let Some(rest) = self.0.strip_prefix('%') {
            self.0 = rest;
            return number.is_finite().then_some(Component::Percent(number));
        }
        let unit = self.word();
        if unit.is_empty() {
            return number.is_finite().then_some(Component::Number(number));
        }
        let is = |known: &str| unit.eq_ignore_ascii_case(known);
        let degrees = if is("deg") {
            number
        } else if is("grad") {
            number * 0.9
        } else if is("rad") {
            number.to_degrees()
        } else if is("turn") {
            number * 360.0
        } else {
            return None;
        };
        degrees.is_finite().then_some(Component::Degrees(degrees))
    }
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[track_caller]
    fn reads(text: &str, color: [u8; 4]) {
        assert_eq!(parse(text), Some(color), "{text:?}");
    }

    #[track_caller]
    fn refuses(texts: &[&str]) {
        for text in texts {
            assert_eq!(parse(text), None, "{text:?}");
        }
    }

    #[test]
    fn hex_colours_are_recognised_in_every_length() {
        reads("#3a7bd5", [0x3a, 0x7b, 0xd5, 255]);
        reads("#3a7bd580", [0x3a, 0x7b, 0xd5, 0x80]);
        reads("#FFF", [255, 255, 255, 255]);
        reads("#f80", [0xff, 0x88, 0x00, 255]);
        reads("#f808", [0xff, 0x88, 0x00, 0x88]);
        refuses(&[
            "",
            "#",
            "3a7bd5",
            "#3a",
            "#3a7bd",
            "#3a7bd5f",
            "#3a7bd5ff0",
            "#ggg",
            " #fff",
            "#fff ",
            "#é12",
        ]);
    }

    #[test]
    fn rgb_is_read_with_commas_and_with_spaces() {
        let blue = [58, 123, 213, 255];
        for text in [
            "rgb(58, 123, 213)",
            "rgb(58,123,213)",
            "rgb( 58 , 123 , 213 )",
            "rgba(58, 123, 213)",
            "rgb(58 123 213)",
            "rgb(58 123 213 / 1)",
            "RGB(58 123 213)",
            "Rgba(58\t123\n213/100%)",
            "rgb(+58 12.3e1 2130E-1)",
        ] {
            reads(text, blue);
        }
        reads("rgb(100%, 50%, 0%)", [255, 128, 0, 255]);
        reads("rgb(100% 50% 0%)", [255, 128, 0, 255]);
        reads("rgb(50%50%50%)", [128, 128, 128, 255]);
        // Only the space syntax mixes the two, and has `none`.
        reads("rgb(100% 128 none)", [255, 128, 0, 255]);
        refuses(&["rgb(100%, 128, 0)", "rgb(255, 128, none)"]);
    }

    #[test]
    fn alpha_is_a_number_or_a_percentage() {
        for text in [
            "rgba(58, 123, 213, 0.5)",
            "rgb(58, 123, 213, .5)",
            "rgba(58, 123, 213, 50%)",
            "rgb(58 123 213 / 0.5)",
            "rgba(58 123 213/50%)",
        ] {
            reads(text, [58, 123, 213, 128]);
        }
        reads("hsla(120, 100%, 50%, 0.25)", [0, 255, 0, 64]);
        reads("hsl(120 100% 50% / 25%)", [0, 255, 0, 64]);
        reads("oklch(100% 0 0 / 0.5)", [255, 255, 255, 128]);
        reads("rgb(1 2 3 / none)", [1, 2, 3, 0]);
    }

    #[test]
    fn hsl_is_read_with_its_reference_colours() {
        // The named colours, whose bytes CSS gives.
        reads("hsl(0, 100%, 50%)", [255, 0, 0, 255]);
        reads("hsl(120, 100%, 25%)", [0, 128, 0, 255]); // green
        reads("hsl(240 100% 50%)", [0, 0, 255, 255]);
        reads("hsl(270 50% 40%)", [102, 51, 153, 255]); // rebeccapurple
        reads("hsl(0 0% 50%)", [128, 128, 128, 255]);
        reads("hsl(none none 100%)", [255, 255, 255, 255]);
        // Without commas a bare number is a percentage.
        reads("hsl(270 50 40)", [102, 51, 153, 255]);
        refuses(&["hsl(270, 50, 40)", "hsl(50% 50% 50%)", "hsl(1 50deg 50%)"]);
    }

    #[test]
    fn a_hue_takes_any_unit_and_wraps() {
        for hue in [
            "120",
            "120deg",
            "120DEG",
            "480",
            "-240deg",
            "133.3333grad",
            "2.0943951rad",
            "0.3333333turn",
            "-600",
        ] {
            reads(&format!("hsl({hue} 100% 50%)"), [0, 255, 0, 255]);
            reads(&format!("hsl({hue}, 100%, 50%)"), [0, 255, 0, 255]);
        }
        reads("oklch(0.5 0.2 630deg)", [59, 81, 211, 255]);
    }

    #[test]
    fn oklch_is_converted_to_srgb() {
        // sRGB's own corners.
        reads("oklch(0 0 0)", [0, 0, 0, 255]);
        reads("oklch(1 0 0)", [255, 255, 255, 255]);
        reads("oklch(0.627955 0.257683 29.2339)", [255, 0, 0, 255]);
        reads("oklch(0.866440 0.294827 142.4953)", [0, 255, 0, 255]);
        reads("oklch(0.452014 0.313214 264.052)", [0, 0, 255, 255]);
        // The Web Platform Tests' for `oklch()`.
        reads("oklch(51.975% 0.17686 142.495)", [0, 128, 0, 255]);
        reads("oklch(50% 0.2 0)", [180, 6, 95, 255]);
        reads("oklch(50% 0.2 270)", [59, 81, 211, 255]);
        // 100% chroma is 0.4, and letter case says nothing.
        reads("OKLCH(50% 50% 270DEG)", [59, 81, 211, 255]);
        reads("oklch(0.5 none none)", [99, 99, 99, 255]);
        refuses(&[
            "oklch(50%, 0.2, 270)",
            "oklch(50% 0.2 50%)",
            "oklcha(50% 0.2 270)",
        ]);
    }

    #[test]
    fn what_is_out_of_range_is_brought_into_it() {
        reads("rgb(300, -20, 255.4)", [255, 0, 255, 255]);
        reads("rgb(120% -5% 50% / 7)", [255, 0, 128, 255]);
        reads("rgb(1 2 3 / -1)", [1, 2, 3, 0]);
        reads("hsl(0 250% 50%)", [255, 0, 0, 255]);
        reads("hsl(0 -10% 50%)", [128, 128, 128, 255]);
        reads("hsl(0 100% 140%)", [255, 255, 255, 255]);
        reads("oklch(150% 0 0)", [255, 255, 255, 255]);
        reads("oklch(-1 0 0)", [0, 0, 0, 255]);
        reads("oklch(0.5 -0.2 0)", [99, 99, 99, 255]);
        // Greener than sRGB has: red and blue stop at 0, green at 255.
        reads("oklch(0.9 0.4 142)", [0, 255, 0, 255]);
    }

    #[test]
    fn a_number_that_is_not_finite_is_no_colour() {
        refuses(&[
            "rgb(inf 0 0)",
            "rgb(nan, 0, 0)",
            "rgb(NaN 0 0)",
            "rgb(infinity 0 0)",
            "rgb(1e999 0 0)",
            "rgb(0 0 0 / 1e999)",
            "hsl(1e999 100% 50%)",
            "hsl(1e308turn 100% 50%)",
            "oklch(0.5 1e200 0)",
        ]);
    }

    #[test]
    fn anything_but_a_whole_colour_is_refused() {
        refuses(&[
            // Words, and text that only has a colour in it.
            "red",
            "r",
            "orange",
            "hello",
            "rgb",
            "rgb(58, 123, 213) ",
            " rgb(58, 123, 213)",
            "rgb(58, 123, 213);",
            "color: rgb(58, 123, 213)",
            "rgb(0 0 0) rgb(0 0 0)",
            "rgb(0 0 0))",
            // Malformed.
            "rgb()",
            "rgb(",
            "rgb)",
            "rgb (1 2 3)",
            "rgb(1 2 3",
            "rgb(1 2)",
            "rgb(1, 2)",
            "rgb(1 2 3 4)",
            "rgb(1 2 3 /)",
            "rgb(1 2 3 / 1 1)",
            "rgb(1, 2, 3,)",
            "rgb(1, 2, 3, 1, 1)",
            "rgb(1,, 2, 3)",
            "rgb(,1 2 3)",
            // The two syntaxes mixed.
            "rgb(1, 2 3)",
            "rgb(1 2, 3)",
            "rgb(1, 2, 3 / 0.5)",
            "rgb(1 2 3, 0.5)",
            // Numbers and units CSS does not have here.
            "rgb(1. 2 3)",
            "rgb(. 2 3)",
            "rgb(- 2 3)",
            "rgb(1e 2 3)",
            "rgb(1e+ 2 3)",
            "rgb(1px 2 3)",
            "rgb(1deg 2 3)",
            "rgb(0x10 2 3)",
            "rgb(1 % 2 3)",
            "rgb(1 2 3 / 1deg)",
            "hsl(1em 50% 50%)",
            "hsl(1 deg 50% 50%)",
            "rgb(é 2 3)",
            "rgb(1é 2 3)",
            "rgb(nonenone 3)",
            // Other functions, and what those here do not take.
            "hwb(0 0% 0%)",
            "oklab(0.5 0 0)",
            "rgbx(1 2 3)",
            "range(1, 2, 3)",
            "hsv(1, 2%, 3%)",
            "rgb(calc(1) 2 3)",
            "rgb(var(--brand))",
            "rgb(from red r g b)",
        ]);
    }

    #[test]
    fn a_huge_value_is_not_read() {
        let huge = format!("rgb({}1 2 3)", " ".repeat(100_000));
        assert_eq!(parse(&huge), None);
    }
}
