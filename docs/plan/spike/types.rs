use oracledb::{Config, Connection, JsonValue, Lob, OracleIntervalDS, OracleIntervalYM, OracleNumber, OracleTimestamp, Row};
use std::io::Read;

fn connect() -> Connection {
    let cfg = Config::default().set_credentials("tabletist", "tabletist").set_connect_string("127.0.0.1:51522/FREEPDB1").unwrap();
    oracledb::connect(cfg).unwrap()
}

fn json_text(v: &JsonValue) -> String {
    match v {
        JsonValue::Null => "null".into(),
        JsonValue::Boolean(b) => b.to_string(),
        JsonValue::String(s) => format!("{s:?}"),
        JsonValue::Number(n) => n.to_string(),
        JsonValue::BinaryDouble(d) => d.to_string(),
        JsonValue::BinaryFloat(d) => d.to_string(),
        JsonValue::JsonArray(a) => format!("[{}]", a.iter().map(json_text).collect::<Vec<_>>().join(",")),
        JsonValue::JsonObject(m) => format!("{{{}}}", m.iter().map(|(k, v)| format!("{k:?}:{}", json_text(v))).collect::<Vec<_>>().join(",")),
        other => format!("{other:?}"),
    }
}

/// Render any column of a row as text, by DbType name.
fn render(row: &Row, i: usize) -> String {
    let m = &row.columns()[i];
    let name = m.db_type().name().to_string();
    let r: Result<String, String> = (|| -> Result<String, oracledb::Error> {
        let opt = |f: Result<String, oracledb::Error>| match f { Err(e) if matches!(e.kind(), oracledb::ErrorKind::ValueWasNull) => Ok("NULL".to_string()), o => o };
        match name.as_str() {
            "DB_TYPE_NUMBER" | "DB_TYPE_BINARY_INTEGER" => opt(row.get::<OracleNumber>(i).map(|n| n.to_string())),
            "DB_TYPE_BINARY_DOUBLE" => opt(row.get::<f64>(i).map(|n| n.to_string())),
            "DB_TYPE_BINARY_FLOAT" => opt(row.get::<f32>(i).map(|n| n.to_string())),
            "DB_TYPE_BOOLEAN" => opt(row.get::<bool>(i).map(|n| n.to_string())),
            "DB_TYPE_DATE" | "DB_TYPE_TIMESTAMP" | "DB_TYPE_TIMESTAMP_TZ" | "DB_TYPE_TIMESTAMP_LTZ" => opt(row.get::<OracleTimestamp>(i).map(|t| t.to_string())),
            "DB_TYPE_INTERVAL_DS" => opt(row.get::<OracleIntervalDS>(i).map(|t| t.to_string())),
            "DB_TYPE_INTERVAL_YM" => opt(row.get::<OracleIntervalYM>(i).map(|t| t.to_string())),
            "DB_TYPE_RAW" | "DB_TYPE_LONG_RAW" => opt(row.get::<Vec<u8>>(i).map(|b| b.iter().map(|x| format!("{x:02X}")).collect::<String>())),
            "DB_TYPE_CLOB" | "DB_TYPE_NCLOB" => opt((|| { let mut l: Lob = row.get(i)?; let mut s = String::new(); l.read_to_string(&mut s).map_err(|e| oracledb::Error::from(e))?; Ok(format!("<{} chars> {}", s.chars().count(), s.chars().take(20).collect::<String>())) })()),
            "DB_TYPE_BLOB" => opt((|| { let mut l: Lob = row.get(i)?; let mut s = Vec::new(); l.read_to_end(&mut s).map_err(|e| oracledb::Error::from(e))?; Ok(format!("<{} bytes>", s.len())) })()),
            "DB_TYPE_JSON" => opt(row.get::<JsonValue>(i).map(|j| json_text(&j))),
            _ => opt(row.get::<String>(i)),
        }
    })().map_err(|e| format!("ERR {e}"));
    format!("{} = {}", name, r.unwrap_or_else(|e| e))
}

fn main() {
    let c = connect();
    let _ = c.execute("drop table spike_types purge", &[]);
    c.execute("create table spike_types (
        n number, n38 number(38), n102 number(10,2), nint integer, bd binary_double, bf binary_float,
        v varchar2(100), nv nvarchar2(100), ch char(10), nch nchar(5), d date, ts timestamp(6), ts9 timestamp(9),
        tstz timestamp(6) with time zone, tsltz timestamp(6) with local time zone,
        ids interval day(3) to second(6), iym interval year(3) to month,
        cl clob, ncl nclob, bl blob, rw raw(16), ur urowid, lg long, js json, bo boolean, vec vector(3, float32), fl float(63), emp varchar2(10))", &[]).unwrap();
    c.execute("insert into spike_types (n,n38,n102,nint,bd,bf,v,nv,ch,nch,d,ts,ts9,tstz,tsltz,ids,iym,cl,ncl,bl,rw,lg,js,bo,vec,fl,emp) values (
        123456789.123456789, 12345678901234567890123456789012345678, 12345678.12, 42, 3.14159265358979, 1.5,
        'héllo ☃ wörld', 'ñandú ☃', 'abc', 'äb', date '2026-12-01' + 14/24 + 5/1440 + 7/86400, timestamp '2026-12-01 10:11:12.123456', timestamp '2026-12-01 10:11:12.123456789',
        timestamp '2026-12-01 10:11:12.5 +05:30', timestamp '2026-12-01 10:11:12.5 +00:00',
        interval '3 04:05:06.789' day to second, interval '12-5' year to month,
        rpad('x', 1048576, 'y'), 'ncl text ☃', utl_raw.cast_to_raw('blob bytes'), hextoraw('DEADBEEF00FF'), 'long text',
        '{\"a\":1,\"b\":[true,null,\"s\"],\"c\":{\"d\":1.5}}', true, '[1.5,2,3]', 1.1, '')", &[]).unwrap();
    c.execute("insert into spike_types (n, v) values (null, null)", &[]).unwrap();
    c.commit().unwrap();
    c.execute("alter session set time_zone = '+02:00'", &[]).ok();
    let cur = c.query("select t.*, rowid as rid, dump(n) dn from spike_types t order by n nulls last", &[]).unwrap();
    let cols: Vec<_> = cur.columns().iter().map(|m| (m.name().to_string(), m.data_type(), m.precision(), m.scale(), m.max_size(), m.nullable())).collect();
    println!("{:#?}", cols);
    for (ri, r) in cur.enumerate() {
        let r = r.unwrap();
        println!("--- row {ri}");
        for i in 0..r.columns().len() {
            println!("{:8} {}", r.columns()[i].name(), render(&r, i));
        }
    }
    // numbers via select from dual
    for lit in ["0", "-0.000001", "1e125", "1e-130", "123456789012345678901234567890.123456789", "3.0", ".5", "to_number(null)", "1/3", "binary_double_infinity", "binary_double_nan", "1.0f", "to_binary_double(0.1)"] {
        let sql = format!("select {lit} from dual");
        match c.query_row(&sql, &[]) { Ok(r) => println!("{lit:50} {}", render(&r, 0)), Err(e) => println!("{lit:50} ERR {e}") }
    }
    // ints
    let r = c.query_row("select 1 from dual", &[]).unwrap();
    println!("number as i64: {:?} f64 {:?} string {:?}", r.get::<i64>(0), r.get::<f64>(0), r.get::<String>(0));
    // client side charset check: nvarchar for emoji
    let r = c.query_row("select '😀' , n'😀', unistr('\\D83D\\DE00') from dual", &[]).unwrap();
    println!("emoji: {:?} {:?} {:?}", r.get::<String>(0), r.get::<String>(1), r.get::<String>(2));
    // sysdate / dates before year 1, BC
    let r = c.query_row("select date '-0100-01-01', date '9999-12-31', timestamp '2026-01-01 00:00:00 Europe/Amsterdam', current_timestamp, systimestamp, sysdate from dual", &[]).unwrap();
    for i in 0..6 { println!("dt{i}: {}", render(&r, i)); }
    println!("to_char fmt: {:?}", c.query_row("select to_char(timestamp '2026-01-01 00:00:00 Europe/Amsterdam','YYYY-MM-DD HH24:MI:SS.FF6 TZR TZH:TZM') from dual", &[]).unwrap().get::<String>(0));
    let _ = c.execute("drop table spike_types purge", &[]);
}
