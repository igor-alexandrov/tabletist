-- The Bookshop (crates/tabletist-db/fixtures/bookshop/postgres.sql) as
-- Oracle SQL, owned by `tabletist`. Same tables, columns, keys, indexes,
-- comments and rows as the other engines. Run as SYS, so every name is
-- qualified with the schema.
--
-- Oracle has no IF EXISTS before 23ai (and 19c is the floor), so the drops
-- go through a block that ignores "does not exist". The entrypoint runs the
-- scripts only on a first start, so this matters for a hand re-run only.
WHENEVER SQLERROR EXIT FAILURE
ALTER SESSION SET CONTAINER = FREEPDB1;

BEGIN
    FOR o IN (SELECT object_name, object_type FROM all_objects
              WHERE owner = 'TABLETIST'
                AND object_name IN ('IN_STOCK', 'RECENT_ORDERS', 'CUSTOMER_NAMES')) LOOP
        EXECUTE IMMEDIATE 'DROP VIEW tabletist.' || o.object_name;
    END LOOP;
    FOR t IN (SELECT table_name FROM all_tables
              WHERE owner = 'TABLETIST'
                AND table_name IN ('ORDER_ITEMS', 'ORDERS', 'CUSTOMERS', 'BOOK_COVERS',
                                   'BOOKS', 'AUTHORS', 'PUBLISHERS')) LOOP
        EXECUTE IMMEDIATE 'DROP TABLE tabletist.' || t.table_name || ' CASCADE CONSTRAINTS PURGE';
    END LOOP;
END;
/

CREATE TABLE tabletist.publishers (
    id NUMBER(10) PRIMARY KEY,
    name VARCHAR2(200) NOT NULL,
    city VARCHAR2(200)
);
CREATE TABLE tabletist.authors (
    id NUMBER(10) PRIMARY KEY,
    name VARCHAR2(200) NOT NULL
);
-- in_print is NUMBER(1): BOOLEAN exists only from 23ai, and 19c is the floor.
CREATE TABLE tabletist.books (
    id NUMBER(10) PRIMARY KEY,
    title VARCHAR2(200) NOT NULL,
    author_id NUMBER(10) NOT NULL REFERENCES tabletist.authors (id),
    publisher_id NUMBER(10) NOT NULL REFERENCES tabletist.publishers (id),
    price NUMBER(8, 2) NOT NULL,
    published DATE,
    in_print NUMBER(1) DEFAULT 1 NOT NULL CHECK (in_print IN (0, 1))
);
CREATE TABLE tabletist.book_covers (
    id NUMBER(10) PRIMARY KEY,
    book_id NUMBER(10) NOT NULL REFERENCES tabletist.books (id),
    kind VARCHAR2(50) NOT NULL,
    image BLOB
);
CREATE TABLE tabletist.customers (
    id NUMBER(10) PRIMARY KEY,
    name VARCHAR2(200) NOT NULL,
    email VARCHAR2(200) NOT NULL,
    phone VARCHAR2(50)
);
CREATE TABLE tabletist.orders (
    id NUMBER(10) PRIMARY KEY,
    customer_id NUMBER(10) NOT NULL REFERENCES tabletist.customers (id),
    email VARCHAR2(200) NOT NULL,
    phone VARCHAR2(50),
    placed_at TIMESTAMP NOT NULL,
    total NUMBER(10, 2) NOT NULL
);
CREATE TABLE tabletist.order_items (
    id NUMBER(10) PRIMARY KEY,
    order_id NUMBER(10) NOT NULL REFERENCES tabletist.orders (id) ON DELETE CASCADE,
    book_id NUMBER(10) NOT NULL REFERENCES tabletist.books (id),
    quantity NUMBER(10) NOT NULL,
    price NUMBER(8, 2) NOT NULL
);

INSERT INTO tabletist.publishers (id, name, city) VALUES (1, 'Northlight Books', 'Bergen');
INSERT INTO tabletist.publishers (id, name, city) VALUES (2, 'Harbor Press', 'Halifax');
INSERT INTO tabletist.publishers (id, name, city) VALUES (3, 'Harbor Lights', 'Lisbon');
INSERT INTO tabletist.publishers (id, name, city) VALUES (4, 'Studio 91', 'Kyoto');
INSERT INTO tabletist.publishers (id, name, city) VALUES (5, '100% Books', NULL);

INSERT INTO tabletist.authors (id, name) VALUES (1, 'Ines Calloway');
INSERT INTO tabletist.authors (id, name) VALUES (2, 'Tomas Varga');
INSERT INTO tabletist.authors (id, name) VALUES (3, 'Mei Arakawa');
INSERT INTO tabletist.authors (id, name) VALUES (4, 'Rufus Oyelaran');
INSERT INTO tabletist.authors (id, name) VALUES (5, 'Zoë Lindqvist');
INSERT INTO tabletist.authors (id, name) VALUES (6, 'N. K. O''Dell');

INSERT INTO tabletist.books (id, title, author_id, publisher_id, price, published, in_print) VALUES (1, 'The Salt Road', 1, 1, 18.50, DATE '2019-03-14', 1);
INSERT INTO tabletist.books (id, title, author_id, publisher_id, price, published, in_print) VALUES (2, 'A Field Guide to Fog', 2, 1, 24.00, DATE '2021-09-02', 1);
INSERT INTO tabletist.books (id, title, author_id, publisher_id, price, published, in_print) VALUES (3, 'Lanterns', 3, 2, 12.99, DATE '2017-11-20', 1);
INSERT INTO tabletist.books (id, title, author_id, publisher_id, price, published, in_print) VALUES (4, 'The Cartographer''s Daughter', 6, 2, 21.75, DATE '2022-05-05', 1);
INSERT INTO tabletist.books (id, title, author_id, publisher_id, price, published, in_print) VALUES (5, 'Small Engines', 4, 3, 15.00, DATE '2015-01-30', 0);
INSERT INTO tabletist.books (id, title, author_id, publisher_id, price, published, in_print) VALUES (6, 'Winter Harbour', 1, 3, 19.99, DATE '2023-10-10', 1);
INSERT INTO tabletist.books (id, title, author_id, publisher_id, price, published, in_print) VALUES (7, 'Notes on Bread', 5, 4, 30.00, DATE '2020-02-29', 1);
INSERT INTO tabletist.books (id, title, author_id, publisher_id, price, published, in_print) VALUES (8, 'Ninety-One Doors', 3, 4, 16.40, DATE '2018-07-07', 1);
INSERT INTO tabletist.books (id, title, author_id, publisher_id, price, published, in_print) VALUES (9, 'The Quiet Ledger', 2, 5, 9.99, DATE '2012-12-12', 0);
INSERT INTO tabletist.books (id, title, author_id, publisher_id, price, published, in_print) VALUES (10, 'Tidewater', 4, 2, 22.00, DATE '2024-04-18', 1);
INSERT INTO tabletist.books (id, title, author_id, publisher_id, price, published, in_print) VALUES (11, 'An Atlas of Small Things', 5, 1, 27.30, DATE '2025-06-01', 1);
INSERT INTO tabletist.books (id, title, author_id, publisher_id, price, published, in_print) VALUES (12, '100% Rain', 6, 5, 11.25, DATE '2016-08-23', 1);

INSERT INTO tabletist.book_covers (id, book_id, kind, image) VALUES (1, 1, 'front', HEXTORAW('89504e470d0a1a0a'));
INSERT INTO tabletist.book_covers (id, book_id, kind, image) VALUES (2, 1, 'back', HEXTORAW('ffd8ffe000104a46'));
INSERT INTO tabletist.book_covers (id, book_id, kind, image) VALUES (3, 7, 'front', HEXTORAW('47494638396101'));

INSERT INTO tabletist.customers (id, name, email, phone) VALUES (1, 'Ada Brandt', 'ada.brandt@example.com', '+1 555 0101');
INSERT INTO tabletist.customers (id, name, email, phone) VALUES (2, 'Bo Castellan', 'bo@example.com', '+1 555 0102');
INSERT INTO tabletist.customers (id, name, email, phone) VALUES (3, 'Chidi Okafor', 'chidi.okafor@example.com', NULL);
INSERT INTO tabletist.customers (id, name, email, phone) VALUES (4, 'Dana Whitlock', 'dana@example.org', '+44 20 7946 0104');
INSERT INTO tabletist.customers (id, name, email, phone) VALUES (5, 'Emil Sørensen', 'emil@example.com', '+45 55 50 01 05');
INSERT INTO tabletist.customers (id, name, email, phone) VALUES (6, 'Farah Qureshi', 'farah.q@example.net', NULL);
INSERT INTO tabletist.customers (id, name, email, phone) VALUES (7, 'Greta O''Malley', 'greta@example.com', '+353 1 555 0107');
INSERT INTO tabletist.customers (id, name, email, phone) VALUES (8, 'Hiro Tanabe', 'hiro@example.org', '+81 3 5550 0108');

INSERT INTO tabletist.orders (id, customer_id, email, phone, placed_at, total) VALUES (1, 6, 'farah.q@example.net', NULL, TIMESTAMP '2025-02-08 09:13:00', 176.25);
INSERT INTO tabletist.orders (id, customer_id, email, phone, placed_at, total) VALUES (2, 3, 'chidi.okafor@example.com', NULL, TIMESTAMP '2025-04-15 10:26:00', 201.70);
INSERT INTO tabletist.orders (id, customer_id, email, phone, placed_at, total) VALUES (3, 8, 'hiro@example.org', '+81 3 5550 0108', TIMESTAMP '2025-06-22 11:39:00', 94.19);
INSERT INTO tabletist.orders (id, customer_id, email, phone, placed_at, total) VALUES (4, 5, 'emil@example.com', '+45 55 50 01 05', TIMESTAMP '2025-08-02 12:52:00', 192.50);
INSERT INTO tabletist.orders (id, customer_id, email, phone, placed_at, total) VALUES (5, 2, 'bo@example.com', '+1 555 0102', TIMESTAMP '2025-10-09 13:05:00', 116.00);
INSERT INTO tabletist.orders (id, customer_id, email, phone, placed_at, total) VALUES (6, 7, 'greta@example.com', '+353 1 555 0107', TIMESTAMP '2026-12-16 14:18:00', 73.72);
INSERT INTO tabletist.orders (id, customer_id, email, phone, placed_at, total) VALUES (7, 4, 'dana@example.org', '+44 20 7946 0104', TIMESTAMP '2026-02-23 15:31:00', 144.50);
INSERT INTO tabletist.orders (id, customer_id, email, phone, placed_at, total) VALUES (8, 1, 'ada.brandt@example.com', '+1 555 0101', TIMESTAMP '2026-04-03 16:44:00', 124.50);
INSERT INTO tabletist.orders (id, customer_id, email, phone, placed_at, total) VALUES (9, 6, 'farah.q@example.net', NULL, TIMESTAMP '2026-06-10 17:57:00', 71.46);
INSERT INTO tabletist.orders (id, customer_id, email, phone, placed_at, total) VALUES (10, 3, 'chidi.okafor@example.com', NULL, TIMESTAMP '2026-08-17 08:10:00', 121.25);
INSERT INTO tabletist.orders (id, customer_id, email, phone, placed_at, total) VALUES (11, 8, 'hiro@example.org', '+81 3 5550 0108', TIMESTAMP '2026-10-24 09:23:00', 135.90);
INSERT INTO tabletist.orders (id, customer_id, email, phone, placed_at, total) VALUES (12, 5, 'emil@example.com', '+45 55 50 01 05', TIMESTAMP '2026-12-04 10:36:00', 97.20);

INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (1, 1, 1, 2, 18.50);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (2, 1, 4, 3, 21.75);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (3, 1, 7, 1, 30.00);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (4, 1, 10, 2, 22.00);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (5, 2, 2, 3, 24.00);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (6, 2, 5, 1, 15.00);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (7, 2, 8, 2, 16.40);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (8, 2, 11, 3, 27.30);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (9, 3, 3, 1, 12.99);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (10, 3, 6, 2, 19.99);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (11, 3, 9, 3, 9.99);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (12, 3, 12, 1, 11.25);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (13, 4, 4, 2, 21.75);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (14, 4, 7, 3, 30.00);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (15, 4, 10, 1, 22.00);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (16, 4, 1, 2, 18.50);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (17, 5, 5, 3, 15.00);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (18, 5, 8, 1, 16.40);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (19, 5, 11, 2, 27.30);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (20, 6, 6, 1, 19.99);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (21, 6, 9, 2, 9.99);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (22, 6, 12, 3, 11.25);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (23, 7, 7, 2, 30.00);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (24, 7, 10, 3, 22.00);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (25, 7, 1, 1, 18.50);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (26, 8, 8, 3, 16.40);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (27, 8, 11, 1, 27.30);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (28, 8, 2, 2, 24.00);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (29, 9, 9, 1, 9.99);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (30, 9, 12, 2, 11.25);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (31, 9, 3, 3, 12.99);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (32, 10, 10, 2, 22.00);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (33, 10, 1, 3, 18.50);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (34, 10, 4, 1, 21.75);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (35, 11, 11, 3, 27.30);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (36, 11, 2, 1, 24.00);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (37, 11, 5, 2, 15.00);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (38, 12, 12, 1, 11.25);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (39, 12, 3, 2, 12.99);
INSERT INTO tabletist.order_items (id, order_id, book_id, quantity, price) VALUES (40, 12, 6, 3, 19.99);

-- Two ways to a table's rows that do not name it.
CREATE VIEW tabletist.recent_orders AS
    SELECT id, email, placed_at, total FROM tabletist.orders
    WHERE placed_at >= TIMESTAMP '2026-01-01 00:00:00';
CREATE VIEW tabletist.customer_names AS SELECT id, name FROM tabletist.customers;

-- What the DDL view is tested on: a table with indexes and comments, and a view.
CREATE INDEX tabletist.book_covers_book_id ON tabletist.book_covers (book_id);
CREATE UNIQUE INDEX tabletist.book_covers_book_id_kind ON tabletist.book_covers (book_id, kind);
COMMENT ON TABLE tabletist.book_covers IS 'Cover images, one for each side of a book';
COMMENT ON COLUMN tabletist.book_covers.kind IS 'front or back, as the shop''s scanner names it';
CREATE VIEW tabletist.in_stock AS
    SELECT b.id AS book_id, b.title, p.name AS publisher
    FROM tabletist.books b JOIN tabletist.publishers p ON p.id = b.publisher_id
    WHERE b.in_print = 1;
COMMENT ON TABLE tabletist.in_stock IS 'Books in print, with their publisher''s name';

COMMIT;
