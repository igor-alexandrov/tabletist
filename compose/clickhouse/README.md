# ClickHouse's test server

## The certificate

HTTPS on the compose server's 8443 (`tls.xml`), for the TLS tests in
`crates/tabletist-db`. Public test material: never trust it elsewhere.

- `ca.pem`: a test CA, valid for 100 years. Its key was thrown away.
- `server.pem`, `server.key`: the server's certificate, signed by it, for
  `localhost`, `clickhouse` (the compose network's name, which a test
  reaches through the SSH service) and `127.0.0.1`.

Made with OpenSSL 3, from this directory:

```bash
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes \
  -keyout ca.key -out ca.pem -days 36500 -subj "/CN=Tabletist test CA" \
  -addext "basicConstraints=critical,CA:TRUE" -addext "keyUsage=critical,keyCertSign,cRLSign"
openssl req -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes \
  -keyout server.key -out server.csr -subj "/CN=localhost"
printf 'subjectAltName=DNS:localhost,DNS:clickhouse,IP:127.0.0.1\nbasicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\nextendedKeyUsage=serverAuth\n' > ext.cnf
openssl x509 -req -in server.csr -CA ca.pem -CAkey ca.key -CAcreateserial \
  -out server.pem -days 36500 -extfile ext.cnf
rm ca.key ca.srl server.csr ext.cnf
chmod 644 server.key
```

## The receive timeout

`timeout.xml` sets `http_receive_timeout` to 5 seconds in the `default`
profile, which the test user has. The server's own default is 30.

The TLS tests also open a TLS handshake on the plain HTTP port. A
ClientHello holds random bytes, and some of them read as the start of an
HTTP request that has not ended. The server then waits for the rest, for
longer than the 15 seconds the client gives a handshake, and the test
failed with a timeout now and then. At 5 seconds the server closes the
connection first, with room to spare.

The client's timeout must never be what makes `prefer` go on in plain
HTTP. Silence does not say that a server has no TLS: a slow one, or
someone holding back its packets, looks the same, and the password would
then be sent unencrypted. Only what the server does, an answer that is not
TLS or a close, is taken for that. So the fixture answers sooner, and
neither the client nor the tests are changed or retried.
