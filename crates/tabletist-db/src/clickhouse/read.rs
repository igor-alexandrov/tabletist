//! Reading what ClickHouse answers: `TabSeparatedWithNamesAndTypes` rows,
//! the cells they hold, and the errors it writes, before the rows or among
//! them.

use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt};

use super::types::{self, Reading};
use crate::{ColumnMeta, Error, Result, Value};

/// What was read of an answer.
#[derive(Debug)]
pub(super) struct Read {
    pub columns: Vec<ColumnMeta>,
    pub rows: Vec<Vec<Value>>,
    /// Whether a row follows those kept.
    pub more: bool,
    /// What of the budget they took.
    pub held: usize,
}

/// The most memory that one statement's columns and rows may hold here,
/// what the allocator adds included. Past it there is no result, rather
/// than a part of one.
pub(super) const MAX_HELD: usize = 64 * 1024 * 1024;

/// What an answer past its [`Budget`] is refused with.
pub(super) const TOO_LARGE: &str = "the result takes more memory than Tabletist keeps of one \
     (64 MiB), so none of it is shown; ask for fewer rows, fewer columns or shorter values";

/// How much of an answer is kept, and what becomes of one that is more.
#[derive(Debug, Clone, Copy)]
pub(super) struct Room {
    /// The bytes that its columns and rows may hold here.
    pub held: usize,
    /// Whether the rows that fit are kept and said to be cut, where there
    /// is at least one; else there is no result.
    pub cuts: bool,
}

/// What may still be held of an answer. Everything is charged before it is
/// kept, and what comes by the cell before any cell of it is read: a cell
/// of one digit is two bytes as sent and a whole [`Value`] here.
struct Budget(usize);

impl Budget {
    fn charge(&mut self, bytes: usize) -> Result<()> {
        self.0 = self
            .0
            .checked_sub(bytes)
            .ok_or_else(|| Error::query(TOO_LARGE))?;
        Ok(())
    }

    /// Charges `count` values of `size` bytes in one allocation.
    fn charge_many(&mut self, count: usize, size: usize) -> Result<()> {
        self.charge(count.saturating_mul(size).saturating_add(ALLOCATION))
    }

    /// Charges a text or bytes of `length`, held by its own allocation.
    fn charge_text(&mut self, length: usize) -> Result<()> {
        if length == 0 {
            return Ok(());
        }
        self.charge(length.saturating_add(ALLOCATION))
    }
}

/// What an allocator keeps beside each block, rounding included.
const ALLOCATION: usize = 16;

/// Lets other work of the thread in, a cancel among it, after so much was
/// decoded: what is already here is read without ever waiting.
#[derive(Default)]
struct Pace(usize);

impl Pace {
    async fn did(&mut self, bytes: usize) {
        // A cell costs something however short it is.
        self.0 += bytes + 16;
        if self.0 >= 256 * 1024 {
            self.0 = 0;
            tokio::task::yield_now().await;
        }
    }
}

/// The error ClickHouse wrote, with its numeric code where it gave one
/// (in a header before the rows, in the message after).
pub(super) fn server_error(code: Option<&str>, message: &str) -> Error {
    let message = message.trim();
    let code = code
        .map(str::to_owned)
        .or_else(|| {
            let rest = message.strip_prefix("Code: ")?;
            let end = rest.find('.')?;
            Some(rest[..end].to_owned())
        })
        .filter(|code| !code.is_empty() && code.bytes().all(|b| b.is_ascii_digit()));
    match code.as_deref() {
        // QUERY_WAS_CANCELLED
        Some("394") => Error::Cancelled,
        // TIMEOUT_EXCEEDED
        Some("159") => Error::Timeout,
        // AUTHENTICATION_FAILED, REQUIRED_PASSWORD
        Some("516" | "194") => Error::Auth(message.to_owned()),
        _ => Error::Query {
            code,
            message: message.to_owned(),
            detail: None,
            hint: None,
            named: Box::default(),
        },
    }
}

/// Reads `TabSeparatedWithNamesAndTypes`: names, types, then at most
/// `limit` rows, and the line after them for whether there are more. That
/// one is not decoded. All that is kept is held to `budget` bytes
/// ([`MAX_HELD`]): past it the answer is an error.
///
/// An error after the rows began is written into the body: a line ending
/// in `\r` (which a row cannot hold, for TSV escapes it) starts it.
/// Newer servers (26.10) put `__exception__` lines and the
/// `X-ClickHouse-Exception-Tag` around it; older ones (25.8) write
/// `__exception__` and the message and close the connection.
///
/// An empty line where no row can be one is an error: ClickHouse writes it
/// before `WITH TOTALS`' row and the extremes, which are no rows of the
/// result, and dropping them would say nothing of it. One column whose cells
/// can be empty text leaves that line no different from a row, so there they
/// still read as rows (`extremes` is off in the request, and a statement
/// with totals is for the caller to refuse).
///
/// An error after the rows wanted is not read. The server sends a block's
/// rows only once the whole block is computed, so such an error is of
/// rows past the page, which the next page meets, as a `LIMIT` on the
/// other engines never computes them.
///
/// `ended` is set once the answer was read to its end, with rows or with
/// the server's error. Left unset, on a full page as on an error of ours,
/// the statement may still run: nothing more is read to find out, for that
/// read could wait as long as the statement runs.
#[cfg(test)]
pub(super) async fn read_tsv(
    body: impl AsyncBufRead + Unpin,
    limit: u32,
    budget: usize,
    tag: Option<&str>,
    ended: &mut bool,
) -> Result<Read> {
    let room = Room {
        held: budget,
        cuts: false,
    };
    read_into(body, limit, room, tag, ended).await
}

/// [`read_tsv`] into `room`. Where that cuts, a line is not read past it
/// either: a row longer than all that may be kept is not one to keep.
pub(super) async fn read_into(
    mut body: impl AsyncBufRead + Unpin,
    limit: u32,
    room: Room,
    tag: Option<&str>,
    ended: &mut bool,
) -> Result<Read> {
    let whole = room.held;
    let most = match room.cuts {
        true => MAX_LINE.min(whole as u64),
        false => MAX_LINE,
    };
    let mut budget = Budget(whole);
    let mut pace = Pace::default();
    let mut line = Vec::new();
    header(&mut body, &mut line, tag, ended).await?;
    let width = fields(&line).count();
    // Each column's place in the three lists, before any is made: a line of
    // tabs alone names millions of columns.
    budget.charge_many(
        width,
        size_of::<String>() + size_of::<ColumnMeta>() + size_of::<Reading>(),
    )?;
    let mut names = Vec::with_capacity(width);
    for field in fields(&line) {
        names.push(header_text(field, &mut budget)?);
        pace.did(field.len()).await;
    }
    header(&mut body, &mut line, tag, ended).await?;
    if fields(&line).count() != width {
        return Err(Error::query(
            "ClickHouse sent names and types that disagree",
        ));
    }
    let mut columns = Vec::with_capacity(width);
    let mut readings = Vec::with_capacity(width);
    for (name, field) in names.into_iter().zip(fields(&line)) {
        let type_name = header_text(field, &mut budget)?;
        if !types::is_type(&type_name) {
            return Err(Error::query(BAD_HEADER));
        }
        readings.push(types::reading(&type_name));
        columns.push(ColumnMeta {
            kind: types::kind(&type_name),
            name,
            type_name,
        });
        pace.did(field.len()).await;
    }
    let mut rows = Vec::new();
    loop {
        match next(&mut body, &mut line, most, ended).await? {
            // Where no row can be empty: a row of two cells holds a tab, but
            // one `String` cell may be no text.
            Line::Row if line.is_empty() && !may_be_empty(&columns) => {
                return Err(Error::query(EMPTY_ROW));
            }
            Line::Row => {
                // Counted first: a zip would drop the fields of a long row.
                if fields(&line).count() != width {
                    return Err(Error::query("ClickHouse sent a row of another width"));
                }
                if rows.len() == limit as usize {
                    return Ok(Read {
                        columns,
                        rows,
                        more: true,
                        held: whole - budget.0,
                    });
                }
                let before = budget.0;
                match row(&line, &readings, &mut budget, &mut pace).await {
                    Ok(row) => rows.push(row),
                    Err(_) if room.cuts && !rows.is_empty() => {
                        return Ok(Read {
                            columns,
                            rows,
                            more: true,
                            held: whole - before,
                        });
                    }
                    Err(error) => return Err(error),
                }
            }
            Line::Long if room.cuts && !rows.is_empty() => {
                return Ok(Read {
                    columns,
                    rows,
                    more: true,
                    held: whole - budget.0,
                });
            }
            Line::Long if room.cuts => return Err(Error::query(TOO_LARGE)),
            Line::Long => return Err(too_long()),
            Line::Exception(rest) => return Err(exception(&rest, tag)),
            Line::End => break,
        }
    }
    Ok(Read {
        columns,
        rows,
        more: false,
        held: whole - budget.0,
    })
}

/// The cells of a row's `line`, charged to `budget` as they are read.
async fn row(
    line: &[u8],
    readings: &[Reading],
    budget: &mut Budget,
    pace: &mut Pace,
) -> Result<Vec<Value>> {
    // Twice its place among the rows: a list that grows holds up to as much
    // again, unused.
    budget.charge(2 * size_of::<Vec<Value>>())?;
    budget.charge_many(readings.len(), size_of::<Value>())?;
    let mut row = Vec::with_capacity(readings.len());
    for (field, reading) in fields(line).zip(readings) {
        let value = value(*reading, field);
        budget.charge_text(match &value {
            Value::Text(text) => text.len(),
            Value::Bytes(bytes) => bytes.len(),
            Value::Null | Value::Bool(_) | Value::Int(_) | Value::Float(_) => 0,
        })?;
        row.push(value);
        pace.did(field.len()).await;
    }
    Ok(row)
}

/// Whether a row of `columns` can be an empty line: one column, of a type
/// whose text can be empty.
fn may_be_empty(columns: &[ColumnMeta]) -> bool {
    match columns {
        [column] => types::may_be_empty(&column.type_name),
        _ => false,
    }
}

pub(super) const EMPTY_ROW: &str = "ClickHouse sent an empty row where none can be, as it does before the \
     totals of WITH TOTALS, which Tabletist does not read";

pub(super) const BAD_HEADER: &str = "ClickHouse sent column names or types that cannot be read";

/// A column's name or type. One that is no text is refused, not mended: it
/// could pass for another column's.
fn header_text(field: &[u8], budget: &mut Budget) -> Result<String> {
    let text = String::from_utf8(unescape(field)).map_err(|_| Error::query(BAD_HEADER))?;
    budget.charge_text(text.capacity())?;
    Ok(text)
}

/// The most of an error's message read after the line that began it: a
/// server's message is a few lines, and one with no end would hold all it
/// sends.
const MAX_EXCEPTION: u64 = 64 * 1024;

/// How long the rest of an error's message is waited for: the old servers
/// end it by closing the connection, which one that stays silent and open
/// never does.
const EXCEPTION_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// The longest line read, a row as the server writes it: one with no end
/// would hold all it sends.
const MAX_LINE: u64 = 64 * 1024 * 1024;

/// The next line into `line`, without its `\n`. Of one longer than `most`
/// bytes with it the rest is not read, so the statement is still to be
/// stopped. `ended` is as in [`read_tsv`].
async fn next(
    body: &mut (impl AsyncBufRead + Unpin),
    line: &mut Vec<u8>,
    most: u64,
    ended: &mut bool,
) -> Result<Line> {
    line.clear();
    match (&mut *body).take(most).read_until(b'\n', line).await {
        Ok(0) => {
            *ended = true;
            Ok(Line::End)
        }
        Ok(_) if line.ends_with(b"\r\n") => {
            let mut rest = std::mem::take(line);
            // The old servers close the connection after the message. What
            // came before a cap or the wait ran out is kept.
            let mut message = (&mut *body).take(MAX_EXCEPTION);
            let read = tokio::time::timeout(EXCEPTION_WAIT, message.read_to_end(&mut rest)).await;
            // A failed read is an end too: that is how the close shows.
            *ended = read.is_ok() && message.limit() > 0;
            Ok(Line::Exception(rest))
        }
        Ok(_) if line.last() == Some(&b'\n') => {
            line.pop();
            Ok(Line::Row)
        }
        Ok(_) if line.len() as u64 == most => Ok(Line::Long),
        Ok(_) => Err(Error::ConnectionLost("the server stopped mid-row".into())),
        Err(error) => Err(Error::ConnectionLost(error.to_string())),
    }
}

/// The line of the names or of the types, into `line`.
async fn header(
    body: &mut (impl AsyncBufRead + Unpin),
    line: &mut Vec<u8>,
    tag: Option<&str>,
    ended: &mut bool,
) -> Result<()> {
    match next(body, line, MAX_LINE, ended).await? {
        Line::Row => Ok(()),
        Line::Exception(rest) => Err(exception(&rest, tag)),
        Line::Long => Err(too_long()),
        Line::End => Err(Error::query("ClickHouse sent no column names")),
    }
}

fn too_long() -> Error {
    Error::ConnectionLost("the server sent a row too long to read".into())
}

enum Line {
    Row,
    /// One longer than is read: the rest of it was left.
    Long,
    Exception(Vec<u8>),
    End,
}

fn fields(line: &[u8]) -> impl Iterator<Item = &[u8]> {
    line.split(|&byte| byte == b'\t')
}

/// The message of an error written into the body, from the line that
/// began it to the end.
fn exception(rest: &[u8], tag: Option<&str>) -> Error {
    let text = String::from_utf8_lossy(rest);
    let message = text
        .lines()
        .map(|line| line.trim_end_matches('\r'))
        .filter(|line| !line.is_empty() && *line != "__exception__" && Some(*line) != tag)
        // The tagged form ends with the message's length and the tag.
        .filter(|line| tag.is_none_or(|tag| !line.ends_with(&format!(" {tag}"))))
        .collect::<Vec<_>>()
        .join("\n");
    server_error(None, &message)
}

/// A field of TSV as the bytes it stands for.
pub(super) fn unescape(field: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(field.len());
    let mut bytes = field.iter().copied();
    while let Some(byte) = bytes.next() {
        if byte != b'\\' {
            out.push(byte);
            continue;
        }
        match bytes.next() {
            Some(b'b') => out.push(0x08),
            Some(b'f') => out.push(0x0c),
            Some(b'r') => out.push(b'\r'),
            Some(b'n') => out.push(b'\n'),
            Some(b't') => out.push(b'\t'),
            Some(b'0') => out.push(0),
            Some(b'a') => out.push(0x07),
            Some(b'v') => out.push(0x0b),
            Some(other) => out.push(other),
            None => out.push(b'\\'),
        }
    }
    out
}

/// One field as a cell. Integers that fit `i64` are `Int`, wider ones and
/// decimals stay the server's text, as on MySQL. Text that is not UTF-8 is
/// `Bytes`, as an aggregate function's state always is.
fn value(reading: Reading, field: &[u8]) -> Value {
    if field == b"\\N" {
        return Value::Null;
    }
    let bytes = match reading {
        Reading::Written => field.to_vec(),
        Reading::Integer | Reading::Float | Reading::Bool | Reading::State | Reading::Text => {
            unescape(field)
        }
    };
    if reading == Reading::State {
        return Value::Bytes(bytes.into());
    }
    let text = match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(error) => return Value::Bytes(error.into_bytes().into()),
    };
    let parsed = match reading {
        Reading::Integer => text.parse().ok().map(Value::Int),
        Reading::Float => match text.as_str() {
            "nan" | "-nan" => Some(Value::Float(f64::NAN)),
            "inf" | "+inf" => Some(Value::Float(f64::INFINITY)),
            "-inf" => Some(Value::Float(f64::NEG_INFINITY)),
            other => other.parse().ok().map(Value::Float),
        },
        Reading::Bool => match text.as_str() {
            "true" => Some(Value::Bool(true)),
            "false" => Some(Value::Bool(false)),
            _ => None,
        },
        Reading::State | Reading::Text | Reading::Written => None,
    };
    parsed.unwrap_or_else(|| Value::Text(text.into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ValueKind;

    async fn read(
        body: &str,
        limit: u32,
        tag: Option<&str>,
    ) -> Result<(Vec<ColumnMeta>, Vec<Vec<Value>>)> {
        let read = read_tsv(body.as_bytes(), limit, MAX_HELD, tag, &mut false).await?;
        Ok((read.columns, read.rows))
    }

    fn value(type_name: &str, field: &[u8]) -> Value {
        super::value(types::reading(type_name), field)
    }

    #[tokio::test]
    async fn names_and_types_become_columns_and_rows_values() {
        let body = "a\tb\tc\td\nUInt64\tNullable(String)\tDateTime64(3, \\'UTC\\')\tArray(UInt8)\n\
                    1\t\\N\t2026-01-02 03:04:05.123\t[1,2]\n";
        let (columns, rows) = read(body, 10, None).await.unwrap();
        let names: Vec<_> = columns.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["a", "b", "c", "d"]);
        // A type name comes escaped as a field does.
        assert_eq!(columns[2].type_name, "DateTime64(3, 'UTC')");
        let kinds: Vec<_> = columns.iter().map(|c| c.kind).collect();
        assert_eq!(
            kinds,
            [
                ValueKind::Numeric,
                ValueKind::Text,
                ValueKind::Temporal,
                ValueKind::Other
            ]
        );
        assert_eq!(
            rows,
            [vec![
                Value::Int(1),
                Value::Null,
                Value::Text("2026-01-02 03:04:05.123".into()),
                Value::Text("[1,2]".into()),
            ]]
        );
    }

    #[tokio::test]
    async fn reading_stops_at_the_rows_wanted() {
        let body = "n\nUInt8\n1\n2\n3\n4\n";
        let (_, rows) = read(body, 2, None).await.unwrap();
        assert_eq!(rows, [vec![Value::Int(1)], vec![Value::Int(2)]]);
    }

    #[tokio::test]
    async fn an_empty_row_where_none_can_be_is_an_error() {
        for body in [
            // `SELECT number % 2 AS k, count() AS c FROM numbers(4) GROUP BY
            // k WITH TOTALS`, with `extremes = 1`.
            "k\tc\nUInt8\tUInt64\n0\t2\n1\t2\n\n0\t4\n\n0\t2\n1\t2\n",
            // One column that cannot be empty, first, among and last.
            "c\nUInt64\n\n",
            "c\nUInt64\n4\n\n4\n",
            "c\nNullable(Decimal(9, 2))\n4.00\n\n",
            "a\tb\nString\tString\n\n",
        ] {
            let mut ended = false;
            let error = read_tsv(body.as_bytes(), 10, MAX_HELD, None, &mut ended)
                .await
                .unwrap_err();
            assert_eq!(error, Error::query(EMPTY_ROW), "{body:?}");
            assert!(!ended, "more may follow: {body:?}");
        }
    }

    #[tokio::test]
    async fn an_empty_string_in_one_column_is_a_row() {
        let body = "s\nString\na\n\nb\n";
        let (_, rows) = read(body, 10, None).await.unwrap();
        assert_eq!(
            rows,
            [
                vec![Value::Text("a".into())],
                vec![Value::Text("".into())],
                vec![Value::Text("b".into())]
            ]
        );
    }

    #[tokio::test]
    async fn a_row_of_another_width_is_an_error() {
        for body in ["a\tb\nUInt8\tUInt8\n1\n", "a\tb\nUInt8\tUInt8\n1\t2\t3\n"] {
            let error = read(body, 10, None).await.unwrap_err();
            assert_eq!(
                error,
                Error::query("ClickHouse sent a row of another width"),
                "{body:?}"
            );
        }
    }

    #[test]
    fn escapes_are_undone_and_a_string_that_is_not_utf8_is_bytes() {
        assert_eq!(
            value("String", b"x\\ty\\\\z\\nw"),
            Value::Text("x\ty\\z\nw".into())
        );
        // A non-null `\N` comes escaped, so only the bare one is NULL.
        assert_eq!(value("String", b"\\\\N"), Value::Text("\\N".into()));
        assert_eq!(
            value("String", b"\xff\\0"),
            Value::Bytes(vec![0xff, 0].into())
        );
    }

    #[test]
    fn numbers_floats_and_booleans_are_typed() {
        assert_eq!(value("Int64", b"-42"), Value::Int(-42));
        assert_eq!(
            value("LowCardinality(Nullable(UInt32))", b"7"),
            Value::Int(7)
        );
        assert_eq!(value("UInt64", b"5"), Value::Int(5));
        assert_eq!(
            value("UInt64", b"18446744073709551615"),
            Value::Text("18446744073709551615".into())
        );
        assert_eq!(value("Decimal(10, 2)", b"1.50"), Value::Text("1.50".into()));
        assert!(matches!(value("Float64", b"nan"), Value::Float(f) if f.is_nan()));
        assert_eq!(value("Float32", b"-inf"), Value::Float(f64::NEG_INFINITY));
        assert_eq!(value("Float64", b"99.5"), Value::Float(99.5));
        assert_eq!(value("Bool", b"true"), Value::Bool(true));
    }

    #[tokio::test]
    async fn an_error_after_the_rows_began_is_the_servers_error() {
        // 25.8: the message, then the connection closes.
        let old = "n\nUInt64\n1\n2\n__exception__\r\nCode: 395. DB::Exception: boom. \
                   (FUNCTION_THROW_IF_VALUE_IS_NON_ZERO)\n";
        // 26.10: a tag around it, and the message's length.
        let tagged = "n\nUInt64\n1\n2\n\r\n__exception__\r\ntjtg\r\nCode: 395. DB::Exception: \
                      boom. (FUNCTION_THROW_IF_VALUE_IS_NON_ZERO)\n78 tjtg\r\n__exception__\r\n";
        for (body, tag) in [(old, None), (tagged, Some("tjtg"))] {
            let error = read(body, 10, tag).await.unwrap_err();
            let Error::Query { code, message, .. } = error else {
                panic!("{error:?}");
            };
            assert_eq!(code.as_deref(), Some("395"));
            assert_eq!(
                message,
                "Code: 395. DB::Exception: boom. (FUNCTION_THROW_IF_VALUE_IS_NON_ZERO)"
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn an_error_whose_message_has_no_end_is_cut_short() {
        use tokio::io::{AsyncWriteExt, BufReader};
        let begun = "n\nUInt64\n1\n__exception__\r\nCode: 395. DB::Exception: boom.\n";
        let expect = |error: Error| {
            let Error::Query { code, message, .. } = error else {
                panic!("{error:?}");
            };
            assert_eq!(code.as_deref(), Some("395"));
            assert!(message.starts_with("Code: 395. DB::Exception: boom."));
            assert!(message.len() <= MAX_EXCEPTION as usize + begun.len());
        };

        // More than the cap, and no end.
        let endless = begun.as_bytes().chain(tokio::io::repeat(b'x'));
        let mut ended = false;
        expect(
            read_tsv(BufReader::new(endless), 10, MAX_HELD, None, &mut ended)
                .await
                .unwrap_err(),
        );
        assert!(!ended);

        // Silent, with the connection open: the wait ends it.
        let (mut server, client) = tokio::io::duplex(1024);
        server.write_all(begun.as_bytes()).await.unwrap();
        expect(
            read_tsv(BufReader::new(client), 10, MAX_HELD, None, &mut ended)
                .await
                .unwrap_err(),
        );
        assert!(!ended);
        drop(server);
    }

    #[tokio::test]
    async fn a_body_that_ends_mid_row_is_a_lost_connection() {
        let error = read("n\nUInt8\n1\n2", 10, None).await.unwrap_err();
        assert!(error.is_connection_lost(), "{error:?}");
    }

    #[tokio::test]
    async fn a_line_past_the_most_is_a_lost_connection() {
        let mut line = Vec::new();
        let mut body = &b"1234567\nnext\n"[..];
        let ended = &mut false;
        assert!(matches!(
            next(&mut body, &mut line, 8, ended).await,
            Ok(Line::Row)
        ));
        assert_eq!(line, b"1234567");
        // The next line is still there, whole.
        assert!(matches!(
            next(&mut body, &mut line, 8, ended).await,
            Ok(Line::Row)
        ));
        assert_eq!(line, b"next");

        // One byte more, and a line with no end.
        let long = &b"12345678\n"[..];
        let endless = tokio::io::BufReader::new(tokio::io::repeat(b'x'));
        for mut body in [
            Box::new(long) as Box<dyn AsyncBufRead + Unpin>,
            Box::new(endless),
        ] {
            let read = next(&mut body, &mut line, 8, ended).await;
            assert!(matches!(read, Ok(Line::Long)), "the line was taken");
            assert_eq!(line.len(), 8);
            assert!(!*ended);
        }
        // Where an answer may not be cut.
        assert!(too_long().is_connection_lost());
    }

    #[tokio::test]
    async fn a_long_row_is_read_whole_across_buffers() {
        // Seven bytes at a time, which cuts characters and escapes in two.
        let text = "aé漢🙂\t\n\\".repeat(20_000);
        let sent = text
            .replace('\\', "\\\\")
            .replace('\t', "\\t")
            .replace('\n', "\\n");
        let body = format!("s\tn\tt\nString\tNullable(String)\tString\n{sent}\t\\N\tend\n");
        let body = tokio::io::BufReader::with_capacity(7, body.as_bytes());
        let rows = read_tsv(body, 10, MAX_HELD, None, &mut false)
            .await
            .unwrap()
            .rows;
        assert_eq!(
            rows,
            [vec![
                Value::Text(text.into()),
                Value::Null,
                Value::Text("end".into())
            ]]
        );
    }

    #[test]
    fn known_codes_become_their_errors() {
        assert_eq!(
            server_error(Some("394"), "Code: 394. Query was cancelled."),
            Error::Cancelled
        );
        assert_eq!(
            server_error(None, "Code: 159. Timeout exceeded"),
            Error::Timeout
        );
        assert!(matches!(
            server_error(Some("516"), "Code: 516. bad password"),
            Error::Auth(_)
        ));
        let Error::Query { code, .. } = server_error(Some("47"), "Code: 47. Unknown") else {
            panic!();
        };
        assert_eq!(code.as_deref(), Some("47"));
    }

    #[tokio::test]
    async fn the_row_past_the_limit_is_seen_and_not_kept() {
        let body = b"n\nUInt8\n1\n2\n3\n";
        for (limit, kept, more) in [(2, 2, true), (3, 3, false), (0, 0, true)] {
            let read = read_tsv(&body[..], limit, MAX_HELD, None, &mut false)
                .await
                .unwrap();
            assert_eq!((read.rows.len(), read.more), (kept, more), "{limit}");
        }
        // Too large to keep, and not to be kept.
        let long = format!("s\nString\na\n{}\n", "x".repeat(4096));
        let read = read_tsv(long.as_bytes(), 1, 1024, None, &mut false)
            .await
            .unwrap();
        assert!(read.more);
    }

    async fn held(body: &str, budget: usize) -> Result<Read> {
        read_tsv(body.as_bytes(), 1_000_000, budget, None, &mut false).await
    }

    #[track_caller]
    fn too_large(read: Result<Read>) {
        assert_eq!(read.unwrap_err(), Error::query(TOO_LARGE));
    }

    /// Nothing of a result is kept past the budget, whichever part of it
    /// goes over: none is a part of the rows.
    #[tokio::test]
    async fn a_result_past_the_budget_is_an_error_and_no_part_of_one() {
        // Cells of one digit: 10 KB as sent, and some thirty times that here.
        let small = format!("n\nUInt8\n{}", "1\n".repeat(5_000));
        too_large(held(&small, 100 * 1024).await);
        assert_eq!(held(&small, 1024 * 1024).await.unwrap().rows.len(), 5_000);
        // One long value, and its header alone.
        let long = format!("s\nString\n{}\n", "x".repeat(4096));
        too_large(held(&long, 4096).await);
        held(&long, 8192).await.unwrap();
        // A long name, and a long type.
        let wide = "a".repeat(4096);
        too_large(held(&format!("{wide}\nUInt8\n1\n"), 4096).await);
        too_large(held(&format!("a\n{wide}\n1\n"), 4096).await);
    }

    /// What is charged is no less than what is held.
    #[tokio::test]
    async fn the_budget_counts_what_the_cells_take() {
        let body = format!("a\tb\nUInt8\tString\n{}", "1\tabc\n".repeat(1_000));
        let read = held(&body, MAX_HELD).await.unwrap();
        let rows = read.rows.capacity() * size_of::<Vec<Value>>();
        let cells: usize = read
            .rows
            .iter()
            .map(|row| row.capacity() * size_of::<Value>() + 3)
            .sum();
        too_large(held(&body, rows + cells).await);
    }

    /// A line of tabs is refused by its count, before a place is made for
    /// any of its columns or cells.
    #[tokio::test]
    async fn a_pathological_width_is_refused_before_it_is_collected() {
        let tabs = "\t".repeat(4 * 1024 * 1024);
        too_large(held(&format!("{tabs}\n"), MAX_HELD).await);
        // Columns that fit, and a row of them that does not.
        let columns = 1_000;
        let names = vec!["a"; columns].join("\t");
        let kinds = vec!["UInt8"; columns].join("\t");
        let cells = vec!["1"; columns].join("\t");
        let body = format!("{names}\n{kinds}\n{cells}\n");
        let fits = held(&format!("{names}\n{kinds}\n"), 130 * 1024).await;
        assert_eq!(fits.unwrap().columns.len(), columns);
        too_large(held(&body, 130 * 1024).await);
        held(&body, 200 * 1024).await.unwrap();
    }

    #[tokio::test]
    async fn a_header_that_cannot_be_read_is_refused() {
        let bodies: [&[u8]; 6] = [
            b"a\xff\nUInt8\n1\n",
            b"a\nUInt8\xff\n1\n",
            b"a\n\n1\n",
            b"a\nArray(UInt8\n1\n",
            b"a\nEnum8(\\'a)\n1\n",
            b"<html>\n<body>\n1\n",
        ];
        for body in bodies {
            let error = read_tsv(body, 10, MAX_HELD, None, &mut false)
                .await
                .unwrap_err();
            assert_eq!(error, Error::query(BAD_HEADER), "{body:?}");
        }
    }

    #[test]
    fn a_state_is_bytes_and_a_type_not_known_is_text() {
        // `A` and seven zero bytes, which are text too.
        assert_eq!(
            value("AggregateFunction(sum, UInt64)", b"A\\0\\0\\0\\0\\0\\0\\0"),
            Value::Bytes(vec![b'A', 0, 0, 0, 0, 0, 0, 0].into())
        );
        assert_eq!(
            value("SimpleAggregateFunction(sum, UInt64)", b"3"),
            Value::Int(3)
        );
        assert_eq!(value("SomethingNew(1)", b"17"), Value::Text("17".into()));
        // As sent: its escapes may be its own.
        for holds in ["Array(String)", "Dynamic", "SomethingNew(1)"] {
            assert_eq!(
                value(holds, br"['it\'s','a\tb']"),
                Value::Text(r"['it\'s','a\tb']".into())
            );
        }
        assert_eq!(
            value("Int256", b"-9223372036854775809"),
            Value::Text("-9223372036854775809".into())
        );
    }

    /// What is all here already never waits, so the reader makes room
    /// itself: a task beside it on the one thread runs before it is done.
    #[tokio::test]
    async fn a_long_answer_lets_a_cancel_in() {
        let many = format!("n\nUInt8\n{}", "1\n".repeat(200_000));
        let wide = {
            let line = |cell: &str| vec![cell; 200_000].join("\t");
            format!("{}\n{}\n{}\n", line("a"), line("UInt8"), line("1"))
        };
        for body in [many, wide] {
            let mut ended = false;
            let reading = read_tsv(body.as_bytes(), u32::MAX, MAX_HELD, None, &mut ended);
            let cancelled = tokio::select! {
                biased;
                _ = async { tokio::task::yield_now().await } => true,
                _ = reading => false,
            };
            assert!(cancelled);
            read_tsv(body.as_bytes(), u32::MAX, MAX_HELD, None, &mut false)
                .await
                .unwrap();
        }
    }

    /// A program's answer keeps the rows that fit, whole, and says that
    /// there were more; a row that does not fit alone is an error.
    #[tokio::test]
    async fn an_answer_that_may_be_cut_is_cut_between_rows() {
        let body = |lengths: &[usize]| {
            let rows = lengths.iter().map(|length| "x".repeat(*length) + "\n");
            format!("a\nString\n{}", rows.collect::<String>())
        };
        for (lengths, kept) in [
            (&[100, 100][..], Ok((2, false))),
            (&[1500, 1500, 1500], Ok((2, true))),
            // Longer than is read of a line.
            (&[100, 9000], Ok((1, true))),
            (&[3990], Err(())),
            (&[9000], Err(())),
        ] {
            let room = Room {
                held: 4000,
                cuts: true,
            };
            let body = body(lengths);
            let read = read_into(body.as_bytes(), 10, room, None, &mut false).await;
            match (read, kept) {
                (Ok(read), Ok(kept)) => {
                    assert_eq!((read.rows.len(), read.more), kept, "{lengths:?}");
                    assert!(read.held <= 4000);
                }
                (Err(error), Err(())) => assert_eq!(error, Error::query(TOO_LARGE)),
                (read, _) => panic!("{lengths:?}: {read:?}"),
            }
        }
        // The shortest row as JSON takes no more here than it was given.
        let most = 2 * size_of::<Vec<Value>>() + size_of::<Value>() + ALLOCATION;
        assert!(most * crate::agent::MAX_ANSWER_BYTES <= 4 * crate::agent::MAX_ANSWER_HELD);
    }
}
