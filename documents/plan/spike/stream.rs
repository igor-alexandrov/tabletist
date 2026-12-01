use std::io::Read;
use std::time::Instant;
fn rss_mb() -> f64 {
    let out = std::process::Command::new("ps").args(["-o", "rss=", "-p", &std::process::id().to_string()]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().parse::<f64>().unwrap() / 1024.0
}
fn main() {
    let cfg = oracledb::Config::default().set_credentials("tabletist", "tabletist").set_connect_string("127.0.0.1:51522/FREEPDB1").unwrap();
    let c = oracledb::connect(cfg).unwrap();
    for (label, array) in [("default", None), ("array 1000", Some(1000u32)), ("array 100", Some(100))] {
        let sql = "select level id, 'row ' || level txt, sysdate d, level * 1.5 n from dual connect by level <= 1000000";
        let mut sb = c.statement(sql).unwrap();
        if let Some(a) = array { sb = sb.fetch_array_size(a).prefetch_rows(a); }
        let mut st = sb.build().unwrap();
        let t = Instant::now();
        let mut cur = st.query(&[]).unwrap();
        let first = cur.next().unwrap().unwrap();
        let ttfr = t.elapsed();
        let _: String = first.get(1).unwrap();
        let mut n = 1u64; let mut max_rss = rss_mb(); let rss0 = max_rss;
        for r in cur { let r = r.unwrap(); let _id: i64 = r.get(0).unwrap(); n += 1; if n % 100_000 == 0 { max_rss = max_rss.max(rss_mb()); } }
        println!("{label}: rows={n} first_row={ttfr:?} total={:?} rss_start={rss0:.0}MB rss_peak={max_rss:.0}MB", t.elapsed());
    }
    // drop cursor early: is the connection usable after dropping a half-read cursor?
    {
        let mut cur = c.query("select level from dual connect by level <= 10000000", &[]).unwrap();
        for _ in 0..10 { cur.next(); }
    }
    let t = Instant::now();
    println!("after dropping half-read cursor: {:?} in {:?}", c.query_row("select 1 from dual", &[]).map(|r| r.get::<i64>(0).unwrap()), t.elapsed());

    // LOBs
    c.execute("create table spike_lob (id number, c clob, b blob)", &[]).ok();
    c.execute("truncate table spike_lob", &[]).unwrap();
    c.execute("insert into spike_lob select 1, to_clob(rpad('x',4000,'x')), utl_raw.cast_to_raw('a') from dual", &[]).unwrap();
    // grow to 64 MB clob
    c.execute("begin for i in 1..14 loop update spike_lob set c = c || c; end loop; commit; end;", &[]).unwrap();
    let t = Instant::now();
    let r = c.query_row("select c from spike_lob", &[]).unwrap();
    println!("inline 64MB clob: type={} rss={:.0}MB in {:?} len={:?}", r.columns()[0].db_type().name(), rss_mb(), t.elapsed(), r.get::<String>(0).map(|s| s.len()));
    drop(r);
    let t = Instant::now();
    let mut r = c.statement("select c, dbms_lob.getlength(c) from spike_lob").unwrap().fetch_lobs().build().unwrap().query_row(&[]).unwrap();
    println!("locator: type={} len={:?} in {:?}", r.columns()[0].db_type().name(), r.get::<i64>(1), t.elapsed());
    let mut lob: oracledb::Lob = r.take(0).unwrap();
    let mut buf = vec![0u8; 100]; 
    let t = Instant::now();
    lob.read_exact(&mut buf).unwrap();
    println!("lob first 100 bytes via read: {:?} size={:?} in {:?} rss={:.0}MB", String::from_utf8_lossy(&buf[..10]), lob.get_size(), t.elapsed(), rss_mb());
    c.execute("drop table spike_lob purge", &[]).unwrap();
}
