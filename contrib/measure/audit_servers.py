"""Supplemental standalone server queries. Requires rootless Podman and preloaded images."""
import argparse
import json
from pathlib import Path
import secrets
import shutil
import statistics
import subprocess
import tempfile
import time

from build_audit import digest
from audit import WORK, second, wait_quiet
from audit_stats import disturbed
from concurrent.futures import ThreadPoolExecutor

HERE = Path(__file__).resolve().parent
JAIL = HERE / "standalone-jail.sh"
IMAGES = {"postgres": ("postgres:17", 5432), "mysql": ("mysql:8.4", 3306)}
SQL = "SELECT id, amount FROM orders WHERE id >= 501 ORDER BY id LIMIT 50"


def podman(*args, **kwargs):
    return subprocess.check_output(["podman", *args], text=True, timeout=90, **kwargs).strip()


def setup(container, pg, password):
    cmd = (["psql", "-U", "postgres", "-d", "bookshop", "-v", "ON_ERROR_STOP=1"] if pg else
           ["sh", "-c", 'MYSQL_PWD="$MYSQL_ROOT_PASSWORD" mysql -uroot bookshop'])
    for _ in range(90):
        try:
            podman("exec", "-i", container, *cmd, input="SELECT 1;", stderr=subprocess.DEVNULL)
            # The initialization server listens on a socket only.
            probe = (["pg_isready", "-h", "127.0.0.1", "-U", "postgres"] if pg else
                     ["mysqladmin", "--protocol=tcp", "-h127.0.0.1", "ping"])
            podman("exec", container, *probe, stderr=subprocess.DEVNULL)
            break
        except subprocess.CalledProcessError:
            time.sleep(1)
    else:
        raise RuntimeError("server did not start")
    grant = (f"CREATE ROLE reader LOGIN PASSWORD '{password}'; GRANT SELECT ON orders TO reader;"
             if pg else f"CREATE USER 'reader'@'%' IDENTIFIED BY '{password}'; "
             "GRANT SELECT ON bookshop.orders TO 'reader'@'%';")
    rows = ",".join(f"({i},{i * 7})" for i in range(1, 1001))
    podman("exec", "-i", container, *cmd, input="CREATE TABLE orders(id INTEGER PRIMARY KEY, "
           f"amount INTEGER NOT NULL); INSERT INTO orders VALUES {rows}; {grant}")


def measure(engine, port, password, executable, count):
    with tempfile.TemporaryDirectory() as temp:
        programs = Path(temp) / "programs"
        programs.mkdir(mode=0o755)
        shutil.copy(executable, programs / "cli")
        shutil.copy(Path(WORK) / "clock", programs)
        tree = Path(subprocess.check_output([JAIL, "--make", temp], text=True).strip())
        base = tree / "etc/tabletist/standalone"
        (base / "profiles").mkdir(parents=True)
        (base / "secrets").mkdir()
        secret = base / "secrets/db"
        secret.write_text(password)
        secret.chmod(0o640)
        subprocess.run(["unshare", "--user", "--map-auto", "--map-root-user", "--",
                        "chgrp", "1000", secret], check=True)
        (base / "profiles/server.toml").write_text(f'''version = 1
allowed_uids = [1000]
[connections.db]
engine = "{engine}"
host = "127.0.0.1"
port = {port}
database = "bookshop"
user = "reader"
password_file = "/etc/tabletist/standalone/secrets/db"
tls = "disable"
access = "read"
rows = 50
''')
        try:
            wait_quiet(180)
            with ThreadPoolExecutor(1) as observer:
                machine = []
                job = observer.submit(subprocess.check_output,
                    [JAIL, "--net", tree, programs, "bash", "-ec", '''
for ((i=0;i<=$1;i++)); do
  /app/clock /tmp/result /app/cli --profile server query db "$2" --format json
  cat /tmp/result
  echo
done''', "audit", str(count), SQL], text=True, timeout=60)
                while not job.done() or not machine:
                    machine.append(second())
                data = job.result()
        finally:
            subprocess.run([JAIL, "--remove", tree], check=True)
        return validate(data, count), machine


def validate(data, count):
    samples = []
    decoder = json.JSONDecoder()
    for i in range(count + 1):
        sample, end = decoder.raw_decode(data.lstrip())
        if sample["exit"]:
            raise ValueError(f"query exited {sample['exit']}")
        rest = data.lstrip()[end:].lstrip()
        answer, end = decoder.raw_decode(rest)
        data = rest[end:]
        if [[str(v) for v in row] for row in answer["rows"]] != [
                [str(n), str(7*n)] for n in range(501, 551)]:
            raise ValueError("wrong rows")
        samples.append(dict(sample, warmup=i == 0))
    if data.strip():
        raise ValueError("unexpected output")
    return samples


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("engine", choices=IMAGES)
    parser.add_argument("executable", type=Path)
    parser.add_argument("--count", type=int, default=32)
    args = parser.parse_args()
    if args.count < 1 or podman("info", "--format", "{{.Host.Security.Rootless}}") != "true":
        parser.error("requires positive count and rootless Podman")
    image, port = IMAGES[args.engine]
    pg = args.engine == "postgres"
    prefix = "POSTGRES" if pg else "MYSQL"
    password = secrets.token_hex(20)
    image = "docker.io/library/" + image
    identity = podman("image", "inspect", "--format", "{{.Id}}", image)
    container = podman("run", "--pull=never", "-d", "--label", "tabletist.audit=481",
                       "-p", f"127.0.0.1::{port}", "-e", prefix + ("_DB" if pg else "_DATABASE")
                       + "=bookshop", "-e", prefix + ("_PASSWORD" if pg else "_ROOT_PASSWORD")
                       + "=" + secrets.token_hex(20), identity)
    try:
        setup(container, pg, password)
        local = int(podman("port", container, str(port)).split(":")[-1])
        samples, machine = measure(args.engine, local, password, args.executable, args.count)
        print(json.dumps(dict(image=image, image_id=identity, sha256=digest(args.executable),
                              sql=SQL, machine=machine, excluded=disturbed(machine),
                              samples=samples, median_ms=statistics.median(
                                  x["wall_ms"] for x in samples[1:])), indent=2))
    finally:
        podman("rm", "-fv", container)


if __name__ == "__main__":
    main()
