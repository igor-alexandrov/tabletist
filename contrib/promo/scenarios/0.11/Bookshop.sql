-- The Bookshop for the 0.11 feature videos: the Bookshop fixture
-- (crates/tabletist-db/fixtures/bookshop/sqlite.sql), with what the videos
-- show that it lacks: books.format to filter by, orders.public_id (UUIDv7)
-- and shipments keyed by ULIDs for when an id was made, and genres with
-- CSS colours for the swatches. The new columns sit beside the keys, so
-- the grid shows them in the 1200-point window. A sqlite3 .dump.
PRAGMA foreign_keys=OFF;
BEGIN TRANSACTION;
CREATE TABLE publishers (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    city TEXT
);
INSERT INTO publishers VALUES(1,'Northlight Books','Bergen');
INSERT INTO publishers VALUES(2,'Harbor Press','Halifax');
INSERT INTO publishers VALUES(3,'Harbor Lights','Lisbon');
INSERT INTO publishers VALUES(4,'Studio 91','Kyoto');
INSERT INTO publishers VALUES(5,'100% Books',NULL);
CREATE TABLE authors (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL
);
INSERT INTO authors VALUES(1,'Ines Calloway');
INSERT INTO authors VALUES(2,'Tomas Varga');
INSERT INTO authors VALUES(3,'Mei Arakawa');
INSERT INTO authors VALUES(4,'Rufus Oyelaran');
INSERT INTO authors VALUES(5,'Zoë Lindqvist');
INSERT INTO authors VALUES(6,'N. K. O''Dell');
CREATE TABLE books (
    id INTEGER PRIMARY KEY,
    title TEXT NOT NULL,
    price NUMERIC(8, 2) NOT NULL,
    format TEXT,
    author_id INTEGER NOT NULL REFERENCES authors (id),
    publisher_id INTEGER NOT NULL REFERENCES publishers (id),
    published DATE,
    in_print BOOLEAN NOT NULL DEFAULT 1
);
INSERT INTO books VALUES(1,'The Salt Road',18.5,'hardcover',1,1,'2019-03-14',1);
INSERT INTO books VALUES(2,'A Field Guide to Fog',24,'paperback',2,1,'2021-09-02',1);
INSERT INTO books VALUES(3,'Lanterns',12.99,'ebook',3,2,'2017-11-20',1);
INSERT INTO books VALUES(4,'The Cartographer''s Daughter',21.75,'paperback',6,2,'2022-05-05',1);
INSERT INTO books VALUES(5,'Small Engines',15,'hardcover',4,3,'2015-01-30',0);
INSERT INTO books VALUES(6,'Winter Harbour',19.99,'paperback',1,3,'2023-10-10',1);
INSERT INTO books VALUES(7,'Notes on Bread',30,'hardcover',5,4,'2020-02-29',1);
INSERT INTO books VALUES(8,'Ninety-One Doors',16.4,'ebook',3,4,'2018-07-07',1);
INSERT INTO books VALUES(9,'The Quiet Ledger',9.99,'paperback',2,5,'2012-12-12',0);
INSERT INTO books VALUES(10,'Tidewater',22,'hardcover',4,2,'2024-04-18',1);
INSERT INTO books VALUES(11,'An Atlas of Small Things',27.3,'paperback',5,1,'2025-06-01',1);
INSERT INTO books VALUES(12,'100% Rain',11.25,'ebook',6,5,'2016-08-23',1);
CREATE TABLE book_covers (
    id INTEGER PRIMARY KEY,
    book_id INTEGER NOT NULL REFERENCES books (id),
    kind TEXT NOT NULL,
    image BLOB
);
INSERT INTO book_covers VALUES(1,1,'front',x'89504e470d0a1a0a');
INSERT INTO book_covers VALUES(2,1,'back',x'ffd8ffe000104a46');
INSERT INTO book_covers VALUES(3,7,'front',x'47494638396101');
CREATE TABLE customers (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    email TEXT NOT NULL,
    phone TEXT
);
INSERT INTO customers VALUES(1,'Ada Brandt','ada.brandt@example.com','+1 555 0101');
INSERT INTO customers VALUES(2,'Bo Castellan','bo@example.com','+1 555 0102');
INSERT INTO customers VALUES(3,'Chidi Okafor','chidi.okafor@example.com',NULL);
INSERT INTO customers VALUES(4,'Dana Whitlock','dana@example.org','+44 20 7946 0104');
INSERT INTO customers VALUES(5,'Emil Sørensen','emil@example.com','+45 55 50 01 05');
INSERT INTO customers VALUES(6,'Farah Qureshi','farah.q@example.net',NULL);
INSERT INTO customers VALUES(7,'Greta O''Malley','greta@example.com','+353 1 555 0107');
INSERT INTO customers VALUES(8,'Hiro Tanabe','hiro@example.org','+81 3 5550 0108');
CREATE TABLE orders (
    id INTEGER PRIMARY KEY,
    public_id TEXT,
    customer_id INTEGER NOT NULL REFERENCES customers (id),
    email TEXT NOT NULL,
    phone TEXT,
    placed_at DATETIME NOT NULL,
    total NUMERIC(10, 2) NOT NULL
);
INSERT INTO orders VALUES(1,'0194e4d5-de36-7ecb-9b5b-5fab8f4d3e27',6,'farah.q@example.net',NULL,'2025-02-08 09:13:00',176.25);
INSERT INTO orders VALUES(2,'019638fc-2a5d-779e-830c-71c2cdcc6929',3,'chidi.okafor@example.com',NULL,'2025-04-15 10:26:00',201.7);
INSERT INTO orders VALUES(3,'0197976f-aeb6-789c-9736-2f25244caf9c',8,'hiro@example.org','+81 3 5550 0108','2025-06-22 11:39:00',94.19);
INSERT INTO orders VALUES(4,'01986ad7-417d-7a66-9d95-847ebd299753',5,'emil@example.com','+45 55 50 01 05','2025-08-02 12:52:00',192.5);
INSERT INTO orders VALUES(5,'0199c913-383c-7e10-b0b1-7d0b09208a65',2,'bo@example.com','+1 555 0102','2025-10-09 13:05:00',116);
INSERT INTO orders VALUES(6,'01a27f37-e9a3-7323-97a9-4ded97491e23',7,'greta@example.com','+353 1 555 0107','2026-12-16 14:18:00',73.72);
INSERT INTO orders VALUES(7,'019c8b20-ac8d-7a98-812d-0ea67ff12229',4,'dana@example.org','+44 20 7946 0104','2026-02-23 15:31:00',144.5);
INSERT INTO orders VALUES(8,'019d543b-74f2-7b50-954c-d2aad7185dda',1,'ada.brandt@example.com','+1 555 0101','2026-04-03 16:44:00',124.5);
INSERT INTO orders VALUES(9,'019eb2ae-744e-7c42-902a-174f11fa2ac0',6,'farah.q@example.net',NULL,'2026-06-10 17:57:00',71.45999999999999);
INSERT INTO orders VALUES(10,'01a00ec5-91c4-7d8c-8452-ef05f542441d',3,'chidi.okafor@example.com',NULL,'2026-08-17 08:10:00',121.25);
INSERT INTO orders VALUES(11,'01a16d39-5be5-7fad-a01e-5b4578511608',8,'hiro@example.org','+81 3 5550 0108','2026-10-24 09:23:00',135.9);
INSERT INTO orders VALUES(12,'01a240a0-3c7d-7561-8510-0358acc6d8f2',5,'emil@example.com','+45 55 50 01 05','2026-12-04 10:36:00',97.2);
CREATE TABLE order_items (
    id INTEGER PRIMARY KEY,
    order_id INTEGER NOT NULL REFERENCES orders (id) ON DELETE CASCADE,
    book_id INTEGER NOT NULL REFERENCES books (id),
    quantity INTEGER NOT NULL,
    price NUMERIC(8, 2) NOT NULL
);
INSERT INTO order_items VALUES(1,1,1,2,18.5);
INSERT INTO order_items VALUES(2,1,4,3,21.75);
INSERT INTO order_items VALUES(3,1,7,1,30);
INSERT INTO order_items VALUES(4,1,10,2,22);
INSERT INTO order_items VALUES(5,2,2,3,24);
INSERT INTO order_items VALUES(6,2,5,1,15);
INSERT INTO order_items VALUES(7,2,8,2,16.4);
INSERT INTO order_items VALUES(8,2,11,3,27.3);
INSERT INTO order_items VALUES(9,3,3,1,12.99);
INSERT INTO order_items VALUES(10,3,6,2,19.99);
INSERT INTO order_items VALUES(11,3,9,3,9.99);
INSERT INTO order_items VALUES(12,3,12,1,11.25);
INSERT INTO order_items VALUES(13,4,4,2,21.75);
INSERT INTO order_items VALUES(14,4,7,3,30);
INSERT INTO order_items VALUES(15,4,10,1,22);
INSERT INTO order_items VALUES(16,4,1,2,18.5);
INSERT INTO order_items VALUES(17,5,5,3,15);
INSERT INTO order_items VALUES(18,5,8,1,16.4);
INSERT INTO order_items VALUES(19,5,11,2,27.3);
INSERT INTO order_items VALUES(20,6,6,1,19.99);
INSERT INTO order_items VALUES(21,6,9,2,9.99);
INSERT INTO order_items VALUES(22,6,12,3,11.25);
INSERT INTO order_items VALUES(23,7,7,2,30);
INSERT INTO order_items VALUES(24,7,10,3,22);
INSERT INTO order_items VALUES(25,7,1,1,18.5);
INSERT INTO order_items VALUES(26,8,8,3,16.4);
INSERT INTO order_items VALUES(27,8,11,1,27.3);
INSERT INTO order_items VALUES(28,8,2,2,24);
INSERT INTO order_items VALUES(29,9,9,1,9.99);
INSERT INTO order_items VALUES(30,9,12,2,11.25);
INSERT INTO order_items VALUES(31,9,3,3,12.99);
INSERT INTO order_items VALUES(32,10,10,2,22);
INSERT INTO order_items VALUES(33,10,1,3,18.5);
INSERT INTO order_items VALUES(34,10,4,1,21.75);
INSERT INTO order_items VALUES(35,11,11,3,27.3);
INSERT INTO order_items VALUES(36,11,2,1,24);
INSERT INTO order_items VALUES(37,11,5,2,15);
INSERT INTO order_items VALUES(38,12,12,1,11.25);
INSERT INTO order_items VALUES(39,12,3,2,12.99);
INSERT INTO order_items VALUES(40,12,6,3,19.99);
CREATE TABLE genres (id INTEGER PRIMARY KEY, name TEXT NOT NULL, color TEXT);
INSERT INTO genres VALUES(1,'Fiction','rgb(155 89 182)');
INSERT INTO genres VALUES(2,'Mystery','rgb(52, 101, 164)');
INSERT INTO genres VALUES(3,'Poetry','hsl(340 70% 60%)');
INSERT INTO genres VALUES(4,'Travel','oklch(0.72 0.15 150)');
INSERT INTO genres VALUES(5,'Cookery','rgba(230, 126, 34, 0.9)');
INSERT INTO genres VALUES(6,'Science','#3d7ea6');
INSERT INTO genres VALUES(7,'Children','hsl(48, 95%, 55%)');
INSERT INTO genres VALUES(8,'History','oklch(55% 0.12 30)');
CREATE TABLE shipments (
    id TEXT PRIMARY KEY,
    order_id INTEGER NOT NULL REFERENCES orders (id),
    carrier TEXT NOT NULL,
    shipped_at DATETIME NOT NULL
);
INSERT INTO shipments VALUES('01JKNBNA1PJSFDNS25A2103RNX',1,'Parcelwise','2025-02-09 12:41:28');
INSERT INTO shipments VALUES('01JRZRZMFX30C2ZA8M4Q5G122K',2,'Harbor Freight','2025-04-16 17:05:12');
INSERT INTO shipments VALUES('01JYEY2XKPCNNFPW876JC6X1PB',3,'Northwind Post','2025-06-23 17:41:28');
INSERT INTO shipments VALUES('01K1QV6X8XGX1X9TK5T01XE5M4',4,'Parcelwise','2025-08-03 11:31:28');
INSERT INTO shipments VALUES('01K772AVZWEV2CECGWR03V6ZGM',5,'Harbor Freight','2025-10-10 12:43:04');
INSERT INTO shipments VALUES('01KJ7VSJFDD0H4EDDF3JKT254G',7,'Parcelwise','2026-02-24 13:00:40');
INSERT INTO shipments VALUES('01KNCQ883JGD63NJV2CV10Q8P2',8,'Harbor Freight','2026-04-04 17:04:35');
INSERT INTO shipments VALUES('01KTVMDT1E99WDHEDMBGDSHYZ4',9,'Northwind Post','2026-06-11 15:22:18');
INSERT INTO shipments VALUES('01M0AKB164XN93BC0AAGVAG2YZ',10,'Parcelwise','2026-08-18 14:10:24');
INSERT INTO shipments VALUES('01M5SEARN5M4HS1X9R1R9B590M',11,'Harbor Freight','2026-10-25 11:49:58');
INSERT INTO shipments VALUES('01M92K6CGXYV6G7R6PG5AJ8N7H',12,'Northwind Post','2026-12-05 07:55:12');
CREATE VIEW recent_orders AS
    SELECT id, email, placed_at, total FROM orders WHERE placed_at >= '2026-01-01';
CREATE VIEW customer_names AS SELECT id, name FROM customers;
CREATE VIEW in_stock AS
    SELECT b.id AS book_id, b.title, p.name AS publisher
    FROM books b JOIN publishers p ON p.id = b.publisher_id
    WHERE b.in_print;
CREATE TRIGGER book_covers_lower_kind AFTER INSERT ON book_covers
BEGIN
    UPDATE book_covers SET kind = lower(NEW.kind) WHERE id = NEW.id;
END;
CREATE TRIGGER book_covers_keep_kind AFTER UPDATE OF kind ON book_covers
BEGIN
    UPDATE book_covers SET kind = lower(NEW.kind) WHERE id = NEW.id;
END;
CREATE INDEX book_covers_book_id ON book_covers (book_id);
CREATE UNIQUE INDEX book_covers_book_id_kind ON book_covers (book_id, kind);
COMMIT;
