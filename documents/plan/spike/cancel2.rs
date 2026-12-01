use std::time::{Duration, Instant};
use oracledb::{Config, Connection};
fn conn() -> Connection {
    oracledb::connect(Config::default().set_credentials("tabletist", "tabletist").set_connect_string("127.0.0.1:51522/FREEPDB1").unwrap()).unwrap()
}
const LONG: &str = "select count(*) from (select level l from dual connect by level <= 1000000) a, (select level l from dual connect by level <= 1000000) b where a.l + b.l < 0";
fn main() {
    let c = conn();
    let h = c.cancel_handle().unwrap();
    // 1: cancel during execute (server computing, no rows yet)
    for (label, sql) in [("execute phase (cartesian count)", LONG.to_string()), ("slow rows (fetch phase)", "select level, (select count(*) from (select level l from dual connect by level <= 3000) a, (select level l from dual connect by level <= 3000) b where a.l + b.l > 0) c from dual connect by level <= 20000".to_string())] {
        let h2 = h.clone();
        let t = Instant::now();
        std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(1500)); h2.cancel(); });
        let r = c.query(&sql, &[]).and_then(|cur| { let mut n = 0; for x in cur { x?; n += 1; } Ok(n) });
        println!("{label}: {:?} -> {:?}", t.elapsed(), r.map_err(|e| (e.db_error_code(), format!("{:?}", e.kind()))));
        let t = Instant::now();
        println!("  next query: {:?} in {:?}", c.query_row("select 'alive' from dual", &[]).map(|r| r.get::<String>(0).unwrap()).map_err(|e| e.to_string()), t.elapsed());
    }
    // 2: stale cancel (nothing running) must not hit next call
    h.cancel();
    println!("stale cancel then query: {:?}", c.query_row("select 'alive' from dual", &[]).map(|r| r.get::<String>(0).unwrap()).map_err(|e| e.to_string()));
    // 3: session state after cancel: is the server session still sane (open cursors, txn)?
    c.execute("create table spike_c(x number)", &[]).ok();
    c.execute("insert into spike_c values (1)", &[]).unwrap();
    let h2 = h.clone();
    std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(500)); h2.cancel(); });
    let _ = c.query(LONG, &[]).and_then(|mut cur| cur.next().transpose());
    println!("txn survives cancel (rollback then count must be 0): {:?}", { c.rollback().unwrap(); c.query_row("select count(*) from spike_c", &[]).unwrap().get::<i64>(0) });
    c.execute("drop table spike_c purge", &[]).unwrap();
    // 4: call_timeout still works with slices
    c.set_call_timeout(Some(Duration::from_secs(1))).unwrap();
    let t = Instant::now();
    let r = c.query(LONG, &[]).and_then(|mut cur| cur.next().transpose());
    println!("call_timeout 1s: {:?} {:?}", t.elapsed(), r.map(|_| ()).map_err(|e| format!("{:?}", e.kind())));
    c.set_call_timeout(None).unwrap();
    // 5: cancel then check v$session for status of server side
    println!("final alive: {:?}", c.query_row("select 'alive' from dual", &[]).map(|r| r.get::<String>(0).unwrap()).map_err(|e| e.to_string()));
}
