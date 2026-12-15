//! The sum, the average, the smallest and the largest of the numbers a
//! grid has selected, for its footer. A table's grid and a SQL result's
//! share it.
//!
//! Numbers are added as their decimal digits, whole numbers of any size
//! with a scale, and never through `f64`: a database holds money in
//! decimals and ids past 2^53. A float counts as its shortest text, the
//! one the grid shows.

use std::borrow::Cow;
use std::collections::BTreeMap;

use num_bigint::{BigInt, Sign};
use tabletist_db::{ColumnMeta, NewValue, Structure, Value, ValueKind};

use crate::backend::RequestId;
use crate::format::float_text;
use crate::model::{CellPos, ObjectTab, SqlTab};
use crate::selection::{Range, Selection};

/// The most digits a number that counts is written out in, its exponent's
/// zeros among them: one cell never holds up the window.
const MAX_DIGITS: usize = 1_000;
/// The decimals the average has past those of the numbers.
const AVERAGE_DECIMALS: usize = 2;
/// The longest a sum with a float in it is written out digit by digit.
/// Past it the digits say nothing: a float's exponent made them.
const MAX_WITH_FLOATS: usize = 40;

/// What the footer says of the numbers selected. The texts are as a
/// database takes them, with no grouping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Totals {
    pub sum: String,
    pub average: String,
    pub smallest: String,
    pub largest: String,
    /// How many of the selected cells counted.
    pub numbers: usize,
    /// How many cells are selected.
    pub cells: usize,
}

/// Whether `name` is a column of the table's primary key or of one of its
/// foreign keys: a number that names a row, which grouping would only make
/// harder to read and a sum says nothing of. Nothing is, until the table is
/// described.
pub fn is_key(name: &str, structure: Option<&Structure>) -> bool {
    structure.is_some_and(|structure| {
        structure.primary_key.iter().any(|column| column == name)
            || structure
                .foreign_keys
                .iter()
                .any(|foreign| foreign.columns.iter().any(|column| column == name))
    })
}

/// A number as its digits: `digits` with the last `scale` of them after the
/// point.
struct Decimal {
    digits: BigInt,
    scale: usize,
}

impl Decimal {
    /// `text` as a number: digits with a sign, a point and an exponent
    /// where it has them. `None` for anything else (`NaN`, `$1.00`) and for
    /// one of more than [`MAX_DIGITS`].
    fn read(text: &str) -> Option<Self> {
        let text = text.trim();
        let (negative, rest) = match text.as_bytes().first()? {
            b'-' => (true, &text[1..]),
            b'+' => (false, &text[1..]),
            _ => (false, text),
        };
        let (number, exponent) = match rest.split_once(['e', 'E']) {
            Some((number, exponent)) => (number, exponent.parse::<i32>().ok()?),
            None => (rest, 0),
        };
        let (whole, fraction) = number.split_once('.').unwrap_or((number, ""));
        let count = whole.len() + fraction.len();
        let exponent_size = usize::try_from(exponent.unsigned_abs()).ok()?;
        if count == 0 || count.checked_add(exponent_size)? > MAX_DIGITS {
            return None;
        }
        let all = || whole.bytes().chain(fraction.bytes());
        if !all().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        // Most numbers fit in 128 bits, which holds any 38 digits.
        let digits = if count <= 38 {
            let digits = all().fold(0_i128, |sum, byte| sum * 10 + i128::from(byte - b'0'));
            BigInt::from(if negative { -digits } else { digits })
        } else {
            let text: Vec<u8> = all().collect();
            let digits = BigInt::parse_bytes(&text, 10)?;
            if negative { -digits } else { digits }
        };
        let scale = i64::try_from(fraction.len()).ok()? - i64::from(exponent);
        Some(match usize::try_from(scale) {
            Ok(scale) => Self { digits, scale },
            // An exponent past the fraction: zeros at the end.
            Err(_) => Self {
                digits: digits * power(usize::try_from(scale.unsigned_abs()).ok()?),
                scale: 0,
            },
        })
    }

    /// The same number with `scale` digits after the point, no fewer than
    /// it has.
    fn at_scale(&self, scale: usize) -> BigInt {
        match scale.saturating_sub(self.scale) {
            0 => self.digits.clone(),
            more => &self.digits * power(more),
        }
    }

    fn text(&self) -> String {
        let digits = self.digits.magnitude().to_string();
        let sign = match self.digits.sign() {
            Sign::Minus => "-",
            Sign::NoSign | Sign::Plus => "",
        };
        if self.scale == 0 {
            return format!("{sign}{digits}");
        }
        // A nought before the point, where the digits are all after it.
        let digits = format!("{digits:0>width$}", width = self.scale + 1);
        let (whole, fraction) = digits.split_at(digits.len() - self.scale);
        format!("{sign}{whole}.{fraction}")
    }

    /// The number as the grid writes a float.
    fn as_float(&self) -> String {
        let text = self.text();
        match text.parse::<f64>() {
            Ok(number) if number.is_finite() => float_text(number),
            _ => text,
        }
    }
}

/// Ten to the `zeros`.
fn power(zeros: usize) -> BigInt {
    let mut text = vec![b'0'; zeros + 1];
    text[0] = b'1';
    BigInt::parse_bytes(&text, 10).unwrap_or_default()
}

/// A number a cell holds, and whether it is a float. `None` where the cell
/// holds no number, or one that is no number to add (`NaN`, an infinity).
fn number(value: &Value) -> Option<(Decimal, bool)> {
    match value {
        Value::Int(number) => Some((
            Decimal {
                digits: BigInt::from(*number),
                scale: 0,
            },
            false,
        )),
        Value::Float(number) if number.is_finite() => {
            Some((Decimal::read(&float_text(*number))?, true))
        }
        Value::Text(text) => Some((Decimal::read(text)?, false)),
        Value::Float(_) | Value::Null | Value::Bool(_) | Value::Bytes(_) => None,
    }
}

/// The numbers of one scale, added and compared as whole numbers. Each
/// extreme says whether a float is it.
struct OfScale {
    sum: BigInt,
    smallest: (BigInt, bool),
    largest: (BigInt, bool),
}

/// The totals of `values`, out of `cells` selected. `None` under two
/// numbers: the totals of one are the number itself.
fn of_values<'a>(values: impl Iterator<Item = Cow<'a, Value>>, cells: usize) -> Option<Totals> {
    // By scale, so that numbers are brought to one scale once, not each.
    let mut scales: BTreeMap<usize, OfScale> = BTreeMap::new();
    let (mut numbers, mut floats) = (0_usize, 0_usize);
    for value in values {
        let Some((Decimal { digits, scale }, float)) = number(&value) else {
            continue;
        };
        numbers += 1;
        floats += usize::from(float);
        match scales.entry(scale) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(OfScale {
                    sum: digits.clone(),
                    smallest: (digits.clone(), float),
                    largest: (digits, float),
                });
            }
            std::collections::btree_map::Entry::Occupied(mut entry) => {
                let of = entry.get_mut();
                of.sum += &digits;
                if digits < of.smallest.0 {
                    of.smallest = (digits, float);
                } else if digits > of.largest.0 {
                    of.largest = (digits, float);
                }
            }
        }
    }
    if numbers < 2 {
        return None;
    }
    let scale = *scales.last_key_value()?.0;
    let mut sum = BigInt::ZERO;
    for (&own, of) in &scales {
        sum += &of.sum * power(scale - own);
    }
    let average = average(&sum, scale, numbers);
    let written = |number: &Decimal| {
        let text = number.text();
        let digits = text.bytes().filter(u8::is_ascii_digit).count();
        if floats == numbers || (floats > 0 && digits > MAX_WITH_FLOATS) {
            number.as_float()
        } else {
            text
        }
    };
    // Each scale's extreme, compared at the one scale and written at its
    // own: as its cell is.
    let extreme = |(digits, float): (BigInt, bool), own: usize| {
        let number = Decimal { digits, scale: own };
        (number.at_scale(scale), number, float)
    };
    let said = |(_, number, float): (BigInt, Decimal, bool)| match float {
        true => number.as_float(),
        false => number.text(),
    };
    let (smallest, largest): (Vec<_>, Vec<_>) = scales
        .into_iter()
        .map(|(own, of)| (extreme(of.smallest, own), extreme(of.largest, own)))
        .unzip();
    let smallest = smallest.into_iter().min_by(|a, b| a.0.cmp(&b.0))?;
    let largest = largest.into_iter().max_by(|a, b| a.0.cmp(&b.0))?;
    Some(Totals {
        sum: written(&Decimal { digits: sum, scale }),
        average: written(&average),
        smallest: said(smallest),
        largest: said(largest),
        numbers,
        cells,
    })
}

/// `sum`, of `scale`, over `numbers`: rounded half away from zero to
/// [`AVERAGE_DECIMALS`] more, without the noughts past `scale`.
fn average(sum: &BigInt, scale: usize, numbers: usize) -> Decimal {
    let count = BigInt::from(numbers);
    let scaled = sum * power(AVERAGE_DECIMALS);
    let twice = BigInt::from(scaled.magnitude().clone()) * 2 + &count;
    let mut digits: BigInt = twice / (count * 2);
    if scaled.sign() == Sign::Minus {
        digits = -digits;
    }
    let mut decimals = scale + AVERAGE_DECIMALS;
    let ten = BigInt::from(10);
    while decimals > scale && &digits % &ten == BigInt::ZERO {
        digits /= &ten;
        decimals -= 1;
    }
    Decimal {
        digits,
        scale: decimals,
    }
}

/// A selected cell's value, as the grid shows it.
enum Cell<'a> {
    /// What the page or the result holds.
    Loaded(&'a Value),
    /// What the person typed, not saved yet.
    Typed(Value),
}

/// The totals of what `selected` covers in a grid of `columns`, whose cells
/// `value` reads: those of numeric columns that are no key.
fn of_selection<'a>(
    selected: &Selection<'_>,
    columns: &[ColumnMeta],
    structure: Option<&Structure>,
    value: impl Fn(usize, usize) -> Option<Cell<'a>>,
) -> Option<Totals> {
    let (first, last) = selected.cols(columns.len())?;
    let counted: Vec<usize> = (first..=last)
        .filter(|&col| counts(&columns[col], structure))
        .collect();
    if counted.is_empty() {
        return None;
    }
    // A column with no declared type took its kind from its first value
    // (SQLite's): text loaded into it is text, whatever it reads as. What
    // the person typed into it is read as a number, as a save sends it.
    let typed = |col: usize| !columns[col].type_name.is_empty();
    let rows = selected.rows();
    // One whole row is a record: its price and its stock make no sum.
    if rows.len() == 1 && selected.range.is_some_and(Range::rows) {
        return None;
    }
    let cells = rows.len() * (last - first + 1);
    let (value, typed) = (&value, &typed);
    let values = rows.iter().flat_map(|&row| {
        counted
            .iter()
            .filter_map(move |&col| match value(row, col)? {
                Cell::Loaded(Value::Text(_)) if !typed(col) => None,
                Cell::Loaded(value) => Some(Cow::Borrowed(value)),
                Cell::Typed(value) => Some(Cow::Owned(value)),
            })
    });
    of_values(values, cells)
}

/// Whether the numbers of `column` are amounts.
fn counts(column: &ColumnMeta, structure: Option<&Structure>) -> bool {
    column.kind == ValueKind::Numeric && !is_key(&column.name, structure)
}

/// What totals were made of: while none of it changes, they stand.
#[derive(PartialEq)]
struct Source {
    /// The answers the rows and the table's keys came with.
    rows: Option<RequestId>,
    structure: Option<RequestId>,
    /// A save writes into the page it has: the rows it adds and deletes
    /// change how many there are.
    height: usize,
    cursor: CellPos,
    range: Range,
    /// The new rows, and where each stands.
    added: Vec<(usize, usize)>,
    /// What is pending in the columns that count, by row and column.
    pending: Vec<((usize, usize), NewValue)>,
}

/// A selection's totals, kept with what they were made of. Views draw every
/// frame and up to 10,000 rows can be selected.
pub struct Kept {
    source: Source,
    totals: Option<Totals>,
}

/// Without the values: a pending one is what the person typed, which stays
/// out of logs and panics.
impl std::fmt::Debug for Kept {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Kept").finish_non_exhaustive()
    }
}

impl ObjectTab {
    /// The totals of the selection, as [`Self::refresh_totals`] left them.
    pub fn totals(&self) -> Option<&Totals> {
        self.totals.as_ref()?.totals.as_ref()
    }

    /// Makes the selection's totals again where what they were made of
    /// changed. What is pending counts as it reads, as a copy takes it.
    /// None until the structure is known: it says which columns are keys.
    pub fn refresh_totals(&mut self) {
        self.totals = self.made_totals();
    }

    fn made_totals(&mut self) -> Option<Kept> {
        let kept = self.totals.take();
        let selected = self.selected()?;
        let range = selected.range?;
        let page = self.page()?;
        let structure = self.structure.value.as_ref();
        // Ids are no amounts, and only the structure says which they are.
        structure?;
        let counted: Vec<bool> = page
            .columns
            .iter()
            .map(|column| counts(column, structure))
            .collect();
        let cells = &self.edits.cells;
        let pending = || {
            cells
                .iter()
                .filter(|((_, col), _)| counted.get(*col) == Some(&true))
                .map(|(at, pending)| (at, &pending.new))
        };
        let added = self.edits.added.iter().map(|new| (new.id, new.before));
        let stands = |source: &Source| {
            source.rows == self.rows.loaded
                && source.structure == self.structure.loaded
                && source.height == page.rows.len()
                && source.cursor == selected.cursor
                && source.range == *range
                && source.added.iter().copied().eq(added.clone())
                && source.pending.len() == pending().count()
                && pending()
                    .zip(&source.pending)
                    .all(|((at, new), (was_at, was))| at == was_at && new == was)
        };
        if let Some(kept) = kept.filter(|kept| stands(&kept.source)) {
            return Some(kept);
        }
        let totals = of_selection(&selected, &page.columns, structure, |row, col| match cells
            .get(&(row, col))
        {
            Some(pending) => Some(Cell::Typed(crate::edit::shown_value(&pending.new))),
            None => Some(Cell::Loaded(page.rows.get(row)?.get(col)?)),
        });
        Some(Kept {
            source: Source {
                rows: self.rows.loaded,
                structure: self.structure.loaded,
                height: page.rows.len(),
                cursor: selected.cursor,
                range: range.clone(),
                added: added.collect(),
                pending: pending().map(|(at, new)| (*at, new.clone())).collect(),
            },
            totals,
        })
    }
}

impl SqlTab {
    /// As [`ObjectTab::totals`].
    pub fn totals(&self) -> Option<&Totals> {
        self.totals.as_ref()?.totals.as_ref()
    }

    /// As [`ObjectTab::refresh_totals`]. A result says of no column that it
    /// is a key, and nothing in it is pending.
    pub fn refresh_totals(&mut self) {
        self.totals = self.made_totals();
    }

    fn made_totals(&mut self) -> Option<Kept> {
        let kept = self.totals.take();
        let selected = self.selected()?;
        let range = selected.range?;
        let (columns, rows, _) = self.shown_rows()?;
        let stands = |source: &Source| {
            source.rows == self.run.loaded
                && source.height == rows.len()
                && source.cursor == selected.cursor
                && source.range == *range
        };
        if let Some(kept) = kept.filter(|kept| stands(&kept.source)) {
            return Some(kept);
        }
        let totals = of_selection(&selected, columns, None, |row, col| {
            Some(Cell::Loaded(rows.get(row)?.get(col)?))
        });
        Some(Kept {
            source: Source {
                rows: self.run.loaded,
                structure: None,
                height: rows.len(),
                cursor: selected.cursor,
                range: range.clone(),
                added: Vec::new(),
                pending: Vec::new(),
            },
            totals,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::{Order, Pending, Place, State, new_row};
    use crate::selection::{Held, Reach};
    use tabletist_db::{ForeignKeyInfo, RowPage};

    fn text(text: &str) -> Value {
        Value::Text(text.into())
    }

    fn totals(values: &[Value]) -> Option<Totals> {
        of_values(values.iter().map(Cow::Borrowed), values.len())
    }

    /// The sum, the average, the smallest and the largest of `values`.
    fn four(values: &[Value]) -> [String; 4] {
        let made = totals(values).expect("two numbers or more");
        [made.sum, made.average, made.smallest, made.largest]
    }

    #[test]
    fn integers_past_the_floats_are_added_whole() {
        // 2^53 + 1 is the first integer an f64 has no room for.
        let odd = Value::Int(9_007_199_254_740_993);
        assert_eq!(four(&[odd.clone(), Value::Int(0)])[0], "9007199254740993");
        // Past 64 bits, and past 128.
        assert_eq!(
            four(&[Value::Int(i64::MAX), Value::Int(i64::MAX), Value::Int(1)]),
            [
                "18446744073709551615",
                "6148914691236517205",
                "1",
                "9223372036854775807"
            ]
        );
        let nines = "9".repeat(60);
        let sum = format!("1{}", "0".repeat(60));
        assert_eq!(
            four(&[text(&nines), Value::Int(1)]),
            [
                sum.as_str(),
                &format!("5{}", "0".repeat(59)),
                "1",
                nines.as_str()
            ]
        );
    }

    #[test]
    fn decimals_of_several_scales_are_added_exactly() {
        assert_eq!(
            four(&[text("1.50"), text("2.5"), Value::Int(10)]),
            ["14.00", "4.6667", "1.50", "10"]
        );
        // A tenth and two tenths are three tenths, and their digits stay.
        assert_eq!(four(&[text("0.1"), text("0.2")])[0], "0.3");
        assert_eq!(
            four(&[
                text("0.000000000000000000001"),
                text("12345678901234567890")
            ])[0],
            "12345678901234567890.000000000000000000001"
        );
        // The same amount at two scales is one amount.
        assert_eq!(four(&[text("2"), text("2.00")])[0..2], ["4.00", "2.00"]);
    }

    #[test]
    fn negatives_are_added_and_rounded_away_from_zero() {
        assert_eq!(
            four(&[text("-1.05"), text("0.50"), Value::Int(-3)]),
            ["-3.55", "-1.1833", "-3", "0.50"]
        );
        // -0.000005 is half of the last place: away from zero.
        assert_eq!(
            four(&[text("-0.01"), text("0.00")])[0..2],
            ["-0.01", "-0.005"]
        );
        assert_eq!(
            four(&[text("-0.01"), Value::Int(0), Value::Int(0), Value::Int(0)])[1],
            "-0.0025"
        );
        let eighth: Vec<Value> = std::iter::once(Value::Int(-1))
            .chain(std::iter::repeat_n(Value::Int(0), 7))
            .collect();
        assert_eq!(four(&eighth)[1], "-0.13");
        assert_eq!(four(&[Value::Int(5), Value::Int(-5)])[0..2], ["0", "0"]);
    }

    #[test]
    fn the_average_drops_the_noughts_past_the_numbers_own() {
        assert_eq!(four(&[Value::Int(1), Value::Int(3)])[1], "2");
        assert_eq!(four(&[Value::Int(1), Value::Int(2)])[1], "1.5");
        assert_eq!(
            four(&[Value::Int(1), Value::Int(2), Value::Int(2)])[1],
            "1.67"
        );
        assert_eq!(four(&[text("10.00"), text("15.00")])[1], "12.50");
    }

    #[test]
    fn floats_read_as_the_grid_writes_them() {
        let float = Value::Float;
        assert_eq!(
            four(&[float(0.1), float(0.2)]),
            ["0.3", "0.15", "0.1", "0.2"]
        );
        assert_eq!(
            four(&[float(1e20), float(3e20)]),
            ["4e20", "2e20", "1e20", "3e20"]
        );
        assert_eq!(four(&[float(-2.5), float(1.0)])[0], "-1.5");
        // Beside an exact number the digits stay exact.
        let odd = Value::Int(9_007_199_254_740_993);
        assert_eq!(four(&[odd, float(0.5)])[0], "9007199254740993.5");
        // Forty digits stay exact, a point and a sign aside.
        let forty = four(&[text("9007199254740993"), float(1e-24)])[0].clone();
        assert_eq!(forty, "9007199254740993.000000000000000000000001");
        // Until a float's exponent would write a line of them.
        assert_eq!(four(&[Value::Int(1), float(1e-60)])[0], "1");
        assert_eq!(four(&[Value::Int(1), float(1e-60)])[2], "1e-60");
    }

    #[test]
    fn what_is_no_number_is_skipped_and_said() {
        let values = [
            Value::Int(1),
            Value::Null,
            Value::Float(f64::NAN),
            Value::Float(f64::INFINITY),
            text("NaN"),
            text("$1.00"),
            text("DEFAULT"),
            text(""),
            text("."),
            text("1.2.3"),
            text("1e"),
            text("--1"),
            Value::Bool(true),
            Value::Bytes(vec![1].into()),
            text("2"),
        ];
        let made = totals(&values).expect("two numbers");
        assert_eq!((made.numbers, made.cells), (2, values.len()));
        assert_eq!((made.sum.as_str(), made.average.as_str()), ("3", "1.5"));
        // One number is its own sum, and none has none.
        assert_eq!(totals(&values[..8]), None);
        assert_eq!(totals(&[Value::Null, Value::Null]), None);
        assert_eq!(totals(&[]), None);
    }

    #[test]
    fn a_number_reads_with_its_sign_point_and_exponent() {
        let read = |text: &str| Decimal::read(text).map(|number| number.text());
        for (written, says) in [
            ("+5", "5"),
            (" 7 ", "7"),
            ("00042", "42"),
            (".5", "0.5"),
            ("-.25", "-0.25"),
            ("5.", "5"),
            ("1.5e3", "1500"),
            ("1.2345E+2", "123.45"),
            ("12e-4", "0.0012"),
            ("-0.00", "0.00"),
        ] {
            assert_eq!(read(written).as_deref(), Some(says), "{written}");
        }
        // Nothing a cell holds makes a number of more than a thousand
        // digits.
        assert!(Decimal::read(&"9".repeat(MAX_DIGITS)).is_some());
        assert!(Decimal::read(&"9".repeat(MAX_DIGITS + 1)).is_none());
        assert!(Decimal::read("1e1000000000").is_none());
        assert!(Decimal::read("1e-2147483648").is_none());
        assert!(Decimal::read("1e99999999999").is_none());
    }

    fn meta(name: &str, kind: ValueKind) -> ColumnMeta {
        ColumnMeta {
            name: name.into(),
            type_name: "NUMERIC".into(),
            kind,
        }
    }

    /// Three rows: a key, a foreign key, a price, its title and its stock.
    fn books() -> (Vec<ColumnMeta>, Vec<Vec<Value>>, Structure) {
        let columns = vec![
            meta("id", ValueKind::Numeric),
            meta("publisher_id", ValueKind::Numeric),
            meta("price", ValueKind::Numeric),
            // Text that reads as a number is text.
            meta("title", ValueKind::Text),
            meta("stock", ValueKind::Numeric),
        ];
        let row = |id: i64, price: Value, stock: i64| {
            vec![
                Value::Int(id),
                Value::Int(70 + id),
                price,
                text("1984"),
                Value::Int(stock),
            ]
        };
        let rows = vec![
            row(1, text("10.50"), 4),
            row(2, Value::Null, 5),
            row(3, text("20.00"), 6),
        ];
        let structure = Structure {
            primary_key: vec!["id".into()],
            foreign_keys: vec![ForeignKeyInfo {
                columns: vec!["publisher_id".into()],
                ..ForeignKeyInfo::default()
            }],
            ..Structure::default()
        };
        (columns, rows, structure)
    }

    fn at(row: usize, col: usize) -> CellPos {
        CellPos { row, col }
    }

    fn select(from: CellPos, to: CellPos, keys: bool) -> Option<Totals> {
        let (columns, rows, structure) = books();
        let range = Range::Cells {
            anchor: from,
            held: Held::No,
        };
        let selected = Selection {
            cursor: to,
            range: Some(&range),
            order: Order::of(&[], rows.len()),
        };
        let structure = keys.then_some(&structure);
        of_selection(&selected, &columns, structure, |row, col| {
            Some(Cell::Loaded(&rows[row][col]))
        })
    }

    #[test]
    fn text_in_a_column_of_no_declared_type_is_text() {
        // SQLite's `SELECT 10 UNION ALL SELECT '20' UNION ALL SELECT 30`.
        let columns = [ColumnMeta {
            type_name: String::new(),
            ..meta("amount", ValueKind::Numeric)
        }];
        let rows = [Value::Int(10), text("20"), Value::Int(30)];
        let range = Range::Cells {
            anchor: at(0, 0),
            held: Held::No,
        };
        let selected = Selection {
            cursor: at(2, 0),
            range: Some(&range),
            order: Order::of(&[], rows.len()),
        };
        let made_with = |columns: &[ColumnMeta], typed: Option<(usize, &str)>| {
            of_selection(&selected, columns, None, |row, _| {
                Some(match typed {
                    Some((at, text)) if at == row => Cell::Typed(Value::Text(text.into())),
                    _ => Cell::Loaded(&rows[row]),
                })
            })
            .map(|totals| (totals.sum, totals.numbers, totals.cells))
        };
        let made = |columns: &[ColumnMeta]| made_with(columns, None);
        assert_eq!(made(&columns), Some(("40".into(), 2, 3)));
        // A number typed into the cell counts: a save sends it as one.
        let typed = made_with(&columns, Some((1, "25")));
        assert_eq!(typed, Some(("65".into(), 3, 3)));
        // A declared numeric column sends its decimals as text.
        let typed = [ColumnMeta {
            type_name: "NUMERIC".into(),
            ..meta("amount", ValueKind::Numeric)
        }];
        assert_eq!(made(&typed), Some(("60".into(), 3, 3)));
    }

    #[test]
    fn a_key_is_a_column_of_the_primary_key_or_of_a_foreign_one() {
        let (_, _, structure) = books();
        assert!(is_key("id", Some(&structure)));
        assert!(is_key("publisher_id", Some(&structure)));
        assert!(!is_key("price", Some(&structure)));
        // Not described yet: nothing is known to be a key.
        assert!(!is_key("id", None));
    }

    #[test]
    fn numeric_columns_count_and_keys_and_text_do_not() {
        // Every column: the two prices and the three stocks of 15 cells.
        let all = select(at(0, 0), at(2, 4), true).expect("numbers");
        assert_eq!((all.sum.as_str(), all.numbers, all.cells), ("45.50", 5, 15));
        // Keys alone, and text alone, have no totals.
        assert_eq!(select(at(0, 0), at(2, 1), true), None);
        assert_eq!(select(at(0, 3), at(2, 3), true), None);
        // A result does not say which of its columns are keys.
        let ids = select(at(0, 0), at(2, 0), false).expect("numbers");
        assert_eq!((ids.sum.as_str(), ids.numbers, ids.cells), ("6", 3, 3));
        // A column with a NULL in it.
        let prices = select(at(0, 2), at(2, 2), true).expect("numbers");
        assert_eq!(prices.average, "15.25");
        assert_eq!((prices.numbers, prices.cells), (2, 3));
    }

    /// A table's tab of [`books`], its prices selected.
    fn tab() -> ObjectTab {
        let (columns, rows, structure) = books();
        let mut tab = ObjectTab::new(
            crate::model::TabId(1),
            tabletist_db::ObjectRef::new("main", "books"),
            tabletist_db::ObjectKind::Table,
            true,
            100,
            None,
        );
        tab.rows.value = Some(RowPage {
            positions: None,
            columns,
            rows,
            has_more: false,
            ordered_by_key: true,
            elapsed: std::time::Duration::ZERO,
        });
        tab.structure.value = Some(structure);
        tab.set_cursor(Some(at(0, 2)), Reach::End);
        tab.set_cursor(Some(at(2, 2)), Reach::Extend);
        tab.refresh_totals();
        tab
    }

    fn sum(tab: &mut ObjectTab) -> Option<String> {
        tab.refresh_totals();
        tab.totals().map(|totals| totals.sum.clone())
    }

    #[test]
    fn what_is_pending_counts_as_it_reads() {
        let mut tab = tab();
        assert_eq!(sum(&mut tab).as_deref(), Some("30.50"));
        let put = |tab: &mut ObjectTab, at, new| {
            let state = State::Ready;
            tab.edits.put(at, Pending { new, state });
        };
        put(&mut tab, (1, 2), NewValue::Text("1.25".into()));
        assert_eq!(sum(&mut tab).as_deref(), Some("31.75"));
        put(&mut tab, (1, 2), NewValue::Text("2.25".into()));
        assert_eq!(sum(&mut tab).as_deref(), Some("32.75"));
        // A DEFAULT is the database's to make, and a NULL is nothing.
        put(&mut tab, (0, 2), NewValue::Default { expression: None });
        assert_eq!(sum(&mut tab).as_deref(), Some("22.25"));
        tab.edits.revert((0, 2));
        // A row marked for deletion reads as it was loaded, and counts.
        tab.edits.mark(1);
        assert_eq!(sum(&mut tab).as_deref(), Some("30.50"));
        tab.edits.restore(1);
        // A new row inside the selection counts once something is set.
        let id = tab.edits.add_row(Place::Below(0), 3);
        assert_eq!(sum(&mut tab).as_deref(), Some("32.75"));
        put(&mut tab, (new_row(id), 2), NewValue::Text("100".into()));
        assert_eq!(sum(&mut tab).as_deref(), Some("132.75"));
        assert_eq!(tab.totals().map(|totals| totals.cells), Some(4));
    }

    #[test]
    fn totals_are_kept_until_what_they_are_of_changes() {
        let mut tab = tab();
        // A page changed behind their back is not read again: nothing
        // they look at says it changed.
        let page = tab.rows.value.as_mut().expect("a page");
        page.rows[0][2] = text("99.00");
        assert_eq!(sum(&mut tab).as_deref(), Some("30.50"));
        // A smaller selection, then one cell, then none.
        tab.set_cursor(Some(at(1, 2)), Reach::Extend);
        assert_eq!(sum(&mut tab), None);
        tab.set_cursor(Some(at(2, 2)), Reach::Extend);
        assert_eq!(sum(&mut tab).as_deref(), Some("119.00"));
        // A page that has fewer rows after a save.
        tab.rows.value.as_mut().expect("a page").rows.remove(1);
        tab.set_cursor(Some(at(1, 2)), Reach::Keep);
        assert_eq!(sum(&mut tab).as_deref(), Some("119.00"));
        assert_eq!(tab.totals().map(|totals| totals.cells), Some(2));
        tab.set_cursor(Some(at(1, 2)), Reach::End);
        assert_eq!(sum(&mut tab), None);
    }

    #[test]
    fn one_whole_row_has_no_totals_and_cells_of_one_row_have() {
        let mut tab = tab();
        tab.set_cursor(Some(at(0, 2)), Reach::End);
        tab.set_cursor(Some(at(0, 4)), Reach::Extend);
        assert_eq!(sum(&mut tab).as_deref(), Some("14.50"));
        tab.select_rows_of_cursor();
        assert_eq!(sum(&mut tab), None);
        tab.set_cursor(Some(at(1, 4)), Reach::Extend);
        assert_eq!(sum(&mut tab).as_deref(), Some("19.50"));
    }

    #[test]
    fn nothing_is_added_while_the_keys_are_not_known() {
        let mut tab = tab();
        let structure = tab.structure.value.take();
        tab.structure.start(RequestId(7));
        assert_eq!(sum(&mut tab), None);
        let structure = structure.expect("a structure");
        assert!(tab.structure.finish(RequestId(7), Ok(structure)));
        assert_eq!(sum(&mut tab).as_deref(), Some("30.50"));
        // A describe that failed says no more of the keys.
        tab.structure = crate::model::Fetch::default();
        tab.structure.start(RequestId(8));
        assert!(
            tab.structure
                .finish(RequestId(8), Err(tabletist_db::Error::query("no")))
        );
        assert_eq!(sum(&mut tab), None);
    }

    #[test]
    fn the_kept_totals_print_no_value() {
        let printed = format!("{:?}", tab().totals);
        assert!(!printed.contains("30.50") && !printed.contains("10.50"));
    }
}
