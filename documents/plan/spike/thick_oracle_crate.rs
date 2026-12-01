use oracle::Connection;
use std::time::{Duration, Instant};
fn main() {
    if let Ok(dir) = std::env::var("IC_DIR") {
        println!("init with oracle_client_lib_dir={dir}: {:?}", oracle::InitParams::new().oracle_client_lib_dir(dir.clone()).unwrap().init().map_err(|e| e.to_string()));
    }
    let t = Instant::now();
    let conn = match Connection::connect("tabletist", "tabletist", "127.0.0.1:51522/FREEPDB1") { Ok(c) => std::sync::Arc::new(c), Err(e) => { println!("connect failed: {e}"); return; } };
    println!("connected in {:?}; client version {:?}; server {:?}", t.elapsed(), oracle::Version::client().map(|v| v.to_string()), conn.server_version().map(|v| v.0.to_string()));
    let (v, _) = conn.server_version().unwrap();
    println!("server {v}");
    let rows = conn.query("select to_char(d,'YYYY'), systimestamp, timestamp '2026-12-01 10:11:12.5 +05:30', interval '3 04:05:06.789' day to second from (select sysdate d from dual)", &[]).unwrap();
    for r in rows { let r = r.unwrap(); for (i, c) in r.column_info().iter().enumerate() { println!("{} {} = {:?}", c.name(), c.oracle_type(), r.get::<_, Option<String>>(i)); } }
    // cancel
    let c2 = conn.clone();
    let h = std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(1500)); c2.break_execution() });
    let t = Instant::now();
    let r = conn.query("select count(*) from (select level l from dual connect by level <= 1000000) a, (select level l from dual connect by level <= 1000000) b where a.l + b.l < 0", &[]).and_then(|mut rs| rs.next().transpose().map(|_| ()));
    println!("break_execution: {:?} -> {:?}; break call {:?}", t.elapsed(), r.map_err(|e| e.to_string()), h.join().unwrap().map_err(|e| e.to_string()));
    println!("usable: {:?}", conn.query_row_as::<String>("select 'alive' from dual", &[]).map_err(|e| e.to_string()));
}
