-- Rebuild the guide downloads in an empty directory with DuckDB CLI:
-- duckdb shop.duckdb < /path/to/docs/scripts/examples.sql
-- Copy the three files to docs/public/examples/ after checking the guides.
CREATE TABLE orders (id INTEGER PRIMARY KEY, title VARCHAR);
INSERT INTO orders VALUES (101, 'Jane Eyre'), (102, 'Emma'), (103, 'Persuasion');

COPY (SELECT * FROM (VALUES (101, 2), (102, 1), (103, 0)) AS s(order_id, copies))
TO 'shipments.parquet' (FORMAT PARQUET, COMPRESSION ZSTD);

COPY (SELECT * FROM (VALUES (101, 'damaged'), (103, 'wrong title'), (104, 'damaged')) AS r(order_id, reason))
TO 'returns.csv' (FORMAT CSV, HEADER);
