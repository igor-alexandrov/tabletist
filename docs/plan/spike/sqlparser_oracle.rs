use sqlparser::dialect::OracleDialect;
use sqlparser::parser::Parser;
fn main() {
    let cases: Vec<(&str, &str)> = vec![
        ("nocycle only", "select ename from emp start with mgr is null connect by nocycle prior empno = mgr"),
        ("siblings only", "select ename from emp start with mgr is null connect by prior empno = mgr order siblings by ename"),
        ("plain", "select * from emp where deptno = 10 order by ename"),
        ("cte", "with a as (select 1 x from dual), b as (select x+1 y from a) select * from b"),
        ("fetch first", "select * from emp order by sal desc fetch first 10 rows only"),
        ("offset fetch", "select * from emp order by sal offset 5 rows fetch next 10 rows only"),
        ("fetch with ties", "select * from emp order by sal fetch first 5 percent rows with ties"),
        ("connect by", "select level, ename from emp start with mgr is null connect by prior empno = mgr"),
        ("connect by nocycle siblings", "select ename from emp start with mgr is null connect by nocycle prior empno = mgr order siblings by ename"),
        ("(+) join", "select e.ename, d.dname from emp e, dept d where e.deptno = d.deptno(+)"),
        ("ansi outer join", "select * from emp e left outer join dept d on e.deptno = d.deptno"),
        ("pivot", "select * from (select deptno, job, sal from emp) pivot (sum(sal) for job in ('CLERK' as clerk, 'MANAGER' as mgr))"),
        ("unpivot", "select * from t unpivot (val for col in (a, b, c))"),
        ("analytic", "select ename, sal, rank() over (partition by deptno order by sal desc) rk, sum(sal) over (order by hiredate rows between unbounded preceding and current row) run from emp"),
        ("listagg", "select deptno, listagg(ename, ', ') within group (order by ename) from emp group by deptno"),
        ("q-quote", "select q'[it's]' from dual"),
        ("q-quote2", "select q'{a'b}' , q'!x!' from dual"),
        ("nq-quote", "select nq'[abc]' from dual"),
        ("dual", "select sysdate, systimestamp, user from dual"),
        ("rownum", "select * from (select e.*, rownum rn from emp e where rownum <= 20) where rn > 10"),
        ("minus", "select a from t1 minus select a from t2"),
        ("decode/nvl", "select decode(a, 1, 'x', 'y'), nvl(b, 0), nvl2(c, 1, 2), coalesce(d, e) from t"),
        ("to_char/date lit", "select to_char(d, 'YYYY-MM-DD'), date '2026-01-01', timestamp '2026-01-01 10:00:00', interval '1' day from dual"),
        ("bind :name", "select * from emp where empno = :id and ename = :1"),
        ("quoted ident", "select \"Weird Col\" from \"MySchema\".\"My Table\""),
        ("dblink", "select * from emp@remote_db"),
        ("sample", "select * from emp sample (10)"),
        ("flashback as of", "select * from emp as of timestamp (systimestamp - interval '1' hour)"),
        ("lateral/cross apply", "select * from dept d cross apply (select * from emp e where e.deptno = d.deptno)"),
        ("json_table", "select * from json_table('{\"a\":1}', '$' columns (a number path '$.a'))"),
        ("xmltable", "select * from xmltable('/a' passing xmltype('<a/>') columns x varchar2(10) path '.')"),
        ("model", "select * from t model dimension by (a) measures (b) rules (b[1] = 2)"),
        ("hint", "select /*+ index(e emp_pk) */ * from emp e"),
        ("for update", "select * from emp for update nowait"),
        ("for update skip locked", "select * from emp for update skip locked"),
        ("subquery factoring recursive", "with r(n) as (select 1 from dual union all select n+1 from r where n < 5) select * from r"),
        ("select into plsql", "begin null; end;"),
        ("insert", "insert into t (a) values (1)"),
        ("merge", "merge into t using s on (t.a = s.a) when matched then update set t.b = s.b when not matched then insert (a) values (s.a)"),
        ("truncate", "truncate table t"),
        ("explain", "explain plan for select * from dual"),
        ("regexp", "select regexp_substr(a, '[0-9]+') from t where regexp_like(a, '^x')"),
        ("cast multiset / table()", "select * from table(sys.odcinumberlist(1,2,3))"),
        ("lnnvl/bool", "select * from t where lnnvl(a > 1)"),
        ("trailing semicolon", "select 1 from dual;"),
        ("pivot xml", "select * from t pivot xml (sum(a) for b in (any))"),
        ("with function", "with function f(x number) return number is begin return x; end; select f(1) from dual"),
        ("values", "select * from (values (1), (2)) v(a)"),
        ("limit (23ai)", "select 1 from dual where 1=1 fetch first 1 row only"),
        ("if exists (23ai ddl)", "drop table if exists t"),
        ("sequence", "select seq.nextval, seq.currval from dual"),
        ("analytic keep", "select min(sal) keep (dense_rank first order by hiredate) from emp"),
        ("multi-table", "select 1 from a, b, c where a.x = b.x(+) and b.y = c.y(+)"),
    ];
    let mut fails = vec![];
    for (name, sql) in &cases {
        match Parser::parse_sql(&OracleDialect {}, sql) {
            Ok(st) => println!("OK   {name}  ({} stmt)", st.len()),
            Err(e) => { println!("FAIL {name}: {e}"); fails.push(*name); }
        }
    }
    println!("{} of {} fail: {:?}", fails.len(), cases.len(), fails);
}
