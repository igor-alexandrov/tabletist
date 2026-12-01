use std::error::Error as _;
fn main() {
    let cfg = oracledb::Config::default().set_credentials("tabletist", "tabletist").set_connect_string("127.0.0.1:51599/FREEPDB1").unwrap();
    let e = oracledb::connect(cfg).err().unwrap();
    println!("unreachable: kind={:?} display={e} source={:?}", e.kind(), e.source().map(|s| s.to_string()));
    let cfg = oracledb::Config::default().set_credentials("tabletist", "tabletist").set_connect_string("nonexistent.invalid:1521/X").unwrap();
    let e = oracledb::connect(cfg).err().unwrap();
    println!("dns: kind={:?} display={e} source={:?}", e.kind(), e.source().map(|s| s.to_string()));
    let cfg = oracledb::Config::default().set_credentials("tabletist", "tabletist").set_connect_string("127.0.0.1:51522/FREEPDB1").unwrap();
    let conn = oracledb::connect(cfg).unwrap();
    for sql in ["select * from nope", "select 1/0 from dual", "selec 1 from dual", "select 1 from dual where"] {
        match conn.query(sql, &[]) {
            Ok(c) => { let r: Vec<_> = c.collect(); println!("{sql}: rows {:?}", r.iter().map(|x| x.as_ref().err().map(|e| e.to_string())).collect::<Vec<_>>()); }
            Err(e) => match e.kind() {
                oracledb::ErrorKind::DbError(d) => println!("{sql}: ORA code={} offset={} msg={:?}", d.code(), d.offset(), d.message()),
                k => println!("{sql}: other {k:?}"),
            },
        }
    }
    // lock: another session holds row lock, then FOR UPDATE NOWAIT
    conn.execute("create table spike_lock(id number primary key)", &[]).ok();
    conn.execute("insert into spike_lock values (1)", &[]).unwrap();
    conn.commit().unwrap();
    conn.query("select * from spike_lock for update", &[]).unwrap().for_each(drop);
    let cfg2 = oracledb::Config::default().set_credentials("tabletist", "tabletist").set_connect_string("127.0.0.1:51522/FREEPDB1").unwrap();
    let c2 = oracledb::connect(cfg2).unwrap();
    match c2.query("select * from spike_lock for update nowait", &[]) {
        Ok(c) => { for r in c { if let Err(e) = r { println!("nowait: {:?}", e.db_error_code()); } } }
        Err(e) => println!("nowait: code={:?} {e}", e.db_error_code()),
    }
    conn.rollback().unwrap();
    conn.execute("drop table spike_lock purge", &[]).unwrap();
}
