use std::sync::Arc;
use std::time::{Duration, Instant};
use oracledb::{Config, Connection};

fn conn(user: &str, pw: &str) -> Connection {
    oracledb::connect(Config::default().set_credentials(user, pw).set_connect_string("127.0.0.1:51522/FREEPDB1").unwrap()).unwrap()
}
const LONG: &str = "select count(*) from (select level l from dual connect by level <= 1000000) a, (select level l from dual connect by level <= 1000000) b where a.l + b.l < 0";

fn run_long(c: &Connection) -> String {
    let t = Instant::now();
    let r = c.query(LONG, &[]).and_then(|mut cur| cur.next().transpose());
    format!("{:?} -> {}", t.elapsed(), match r { Ok(_) => "finished".into(), Err(e) => format!("code={:?} kind={:?}", e.db_error_code(), e.kind()) })
}

fn main() {
    // A: call timeout
    let c = conn("tabletist", "tabletist");
    c.set_call_timeout(Some(Duration::from_secs(2))).unwrap();
    println!("A call_timeout 2s: {}", run_long(&c));
    println!("A after: usable={:?}", c.query_row("select 'alive' from dual", &[]).map(|r| r.get::<String>(0).unwrap()));
    c.set_call_timeout(None).unwrap();

    // B: ALTER SYSTEM CANCEL SQL from second session, as app user and as SYSTEM
    for (who, user, pw) in [("app user", "tabletist", "tabletist"), ("SYSTEM", "system", "oracle")] {
        let victim = Arc::new(conn("tabletist", "tabletist"));
        let sid = victim.session_id().unwrap(); let serial = victim.serial_num().unwrap();
        let v2 = victim.clone();
        let h = std::thread::spawn(move || run_long(&v2));
        std::thread::sleep(Duration::from_secs(1));
        let killer = conn(user, pw);
        let t = Instant::now();
        let sql = format!("alter system cancel sql '{sid},{serial}'");
        let res = killer.execute(&sql, &[]);
        println!("B [{who}] {sql}: {:?} in {:?}", res.map(|_| "ok").map_err(|e| e.to_string()), t.elapsed());
        // what does the victim do?
        let start = Instant::now();
        while !h.is_finished() && start.elapsed() < Duration::from_secs(10) { std::thread::sleep(Duration::from_millis(50)); }
        if h.is_finished() { println!("B [{who}] victim: {}", h.join().unwrap()); println!("B victim reusable: {:?}", victim.query_row("select 'alive' from dual", &[]).map(|r| r.get::<String>(0).unwrap()).map_err(|e| e.to_string())); }
        else { println!("B [{who}] victim still running after 10s (not cancelled); killing via kill session"); let k = conn("system","oracle"); let r = k.execute(&format!("alter system kill session '{sid},{serial}' immediate"), &[]); println!("   kill session: {:?}", r.map(|_| ()).map_err(|e| e.to_string())); println!("   victim: {}", h.join().unwrap()); }
    }
    // does the app user have the privilege?
    let c = conn("tabletist", "tabletist");
    let mut cur = c.query("select privilege from session_privs where privilege in ('ALTER SYSTEM','ALTER SESSION','CREATE SESSION') order by 1", &[]).unwrap();
    while let Some(r) = cur.next() { println!("priv: {}", r.unwrap().get::<String>(0).unwrap()); }
}
