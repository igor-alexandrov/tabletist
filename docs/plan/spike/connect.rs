use oracledb::Config;

fn try_connect(label: &str, user: &str, pw: &str, cs: &str) {
    let cfg = Config::default().set_credentials(user, pw).set_connect_string(cs).unwrap();
    let t = std::time::Instant::now();
    match oracledb::connect(cfg) {
        Ok(conn) => {
            let row = conn.query_row("select sys_context('userenv','service_name'), sys_context('userenv','con_name'), user from dual", &[]).unwrap();
            let s: String = row.get(0).unwrap();
            let c: String = row.get(1).unwrap();
            let u: String = row.get(2).unwrap();
            println!("{label}: OK in {:?} service={s} con={c} user={u} version={:?} sid={:?} serial={:?} db_name={:?}", t.elapsed(), conn.version(), conn.session_id(), conn.serial_num(), conn.db_name());
        }
        Err(e) => println!("{label}: ERR code={:?} kind={:?} msg={}", e.db_error_code(), e.kind(), e),
    }
}

fn main() {
    let host = "127.0.0.1:51522";
    try_connect("easy", "tabletist", "tabletist", &format!("{host}/FREEPDB1"));
    try_connect("easy //", "tabletist", "tabletist", &format!("//{host}/FREEPDB1"));
    try_connect("easy+opts", "tabletist", "tabletist", &format!("tcp://{host}/FREEPDB1?connect_timeout=5"));
    try_connect("sid descriptor", "system", "oracle", "(DESCRIPTION=(ADDRESS=(PROTOCOL=TCP)(HOST=127.0.0.1)(PORT=51522))(CONNECT_DATA=(SID=FREE)))");
    try_connect("service descriptor", "tabletist", "tabletist", "(DESCRIPTION=(ADDRESS=(PROTOCOL=TCP)(HOST=127.0.0.1)(PORT=51522))(CONNECT_DATA=(SERVICE_NAME=FREEPDB1)))");
    try_connect("sid in easy-connect (invalid?)", "tabletist", "tabletist", &format!("{host}/FREE"));
    try_connect("bad password", "tabletist", "nope", &format!("{host}/FREEPDB1"));
    try_connect("unreachable", "tabletist", "tabletist", "127.0.0.1:51599/FREEPDB1");
    try_connect("bad service", "tabletist", "tabletist", &format!("{host}/NOPE"));
    try_connect("garbage", "tabletist", "tabletist", "%%%");
}
