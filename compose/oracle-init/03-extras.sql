-- What only Oracle has, for the tests of the Oracle driver: owned by
-- `tabletist`, run as SYS like 02-bookshop.sql. Rerunnable by hand.
WHENEVER SQLERROR EXIT FAILURE
ALTER SESSION SET CONTAINER = FREEPDB1;

-- The tests of a save and of DDL create their own objects.
GRANT CREATE VIEW, CREATE SYNONYM, CREATE MATERIALIZED VIEW, CREATE SEQUENCE,
      CREATE PROCEDURE, CREATE TRIGGER TO tabletist;

-- Everything below is made by the owner itself: SYS cannot make a
-- materialized view of another schema's tables (ORA-01031).
CONNECT tabletist/tabletist@//localhost:1521/FREEPDB1

BEGIN
    FOR o IN (SELECT object_name, object_type FROM all_objects
              WHERE owner = 'TABLETIST'
                AND object_name IN ('PUBLISHER_TOTALS', 'BOOKS_SYN', 'ORDER_NUMBERS',
                                    'PRICE_CHANGES', 'Mixed Case', 'MixedCase',
                                    'ALL_TYPES', 'NULLS_AND_EMPTIES', 'FLAGS_23')) LOOP
        IF o.object_type = 'MATERIALIZED VIEW' THEN
            EXECUTE IMMEDIATE 'DROP MATERIALIZED VIEW tabletist."' || o.object_name || '"';
        ELSIF o.object_type = 'SYNONYM' THEN
            EXECUTE IMMEDIATE 'DROP SYNONYM tabletist."' || o.object_name || '"';
        ELSIF o.object_type = 'SEQUENCE' THEN
            EXECUTE IMMEDIATE 'DROP SEQUENCE tabletist."' || o.object_name || '"';
        ELSIF o.object_type = 'TABLE' THEN
            EXECUTE IMMEDIATE 'DROP TABLE tabletist."' || o.object_name || '" CASCADE CONSTRAINTS PURGE';
        END IF;
    END LOOP;
END;
/

-- A sequence, and an identity column (12c and later): ids the server makes.
CREATE SEQUENCE tabletist.order_numbers START WITH 1000 INCREMENT BY 1 NOCACHE;
CREATE TABLE tabletist.price_changes (
    id NUMBER GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    book_id NUMBER(10) NOT NULL REFERENCES tabletist.books (id),
    old_price NUMBER(8, 2) NOT NULL,
    new_price NUMBER(8, 2) NOT NULL,
    change NUMBER(8, 2) GENERATED ALWAYS AS (new_price - old_price) VIRTUAL,
    changed_on DATE DEFAULT SYSDATE NOT NULL
);
INSERT INTO tabletist.price_changes (book_id, old_price, new_price) VALUES (1, 17.50, 18.50);
INSERT INTO tabletist.price_changes (book_id, old_price, new_price) VALUES (2, 25.00, 24.00);

-- A synonym, a view and a materialized view (with a unique index).
CREATE SYNONYM tabletist.books_syn FOR tabletist.books;
CREATE MATERIALIZED VIEW tabletist.publisher_totals
    BUILD IMMEDIATE REFRESH COMPLETE ON DEMAND AS
    SELECT p.id AS publisher_id, COUNT(b.id) AS books
    FROM tabletist.publishers p LEFT JOIN tabletist.books b ON b.publisher_id = p.id
    GROUP BY p.id;
CREATE UNIQUE INDEX tabletist.publisher_totals_publisher_id
    ON tabletist.publisher_totals (publisher_id);

-- Quoted identifiers: Oracle folds unquoted names to upper case, so these
-- two are different from MIXEDCASE and from each other, and only a quoted
-- name reaches them. The second one has a space and a lower case column.
CREATE TABLE tabletist."MixedCase" (
    "Id" NUMBER(10) PRIMARY KEY,
    "displayName" VARCHAR2(100)
);
INSERT INTO tabletist."MixedCase" VALUES (1, 'one');
INSERT INTO tabletist."MixedCase" VALUES (2, NULL);
CREATE TABLE tabletist."Mixed Case" (
    "id" NUMBER(10) PRIMARY KEY,
    "the note" VARCHAR2(100)
);
INSERT INTO tabletist."Mixed Case" VALUES (1, 'with a space');

-- Every common type, one row of values and one of NULLs. The BLOB and the
-- RAW hold the PNG signature, as the covers do.
CREATE TABLE tabletist.all_types (
    id NUMBER(10) PRIMARY KEY,
    n_int NUMBER(10),
    n_dec NUMBER(12, 4),
    n_any NUMBER,
    n_float BINARY_DOUBLE,
    c_var VARCHAR2(100),
    c_char CHAR(5),
    c_nvar NVARCHAR2(100),
    d_date DATE,
    d_ts TIMESTAMP(6),
    d_tstz TIMESTAMP(6) WITH TIME ZONE,
    d_tsltz TIMESTAMP(6) WITH LOCAL TIME ZONE,
    d_iv INTERVAL DAY(3) TO SECOND(3),
    l_clob CLOB,
    l_blob BLOB,
    r_raw RAW(16)
);
INSERT INTO tabletist.all_types VALUES (
    1, 42, 12345.6789, 3.14159265358979, 2.5,
    'Zoë', 'ab', 'Ünïcode',
    DATE '2026-12-01', TIMESTAMP '2026-12-01 13:14:15.123456',
    TIMESTAMP '2026-12-01 13:14:15.123456 +05:30',
    TIMESTAMP '2026-12-01 13:14:15.123456',
    INTERVAL '3 04:05:06.789' DAY TO SECOND,
    TO_CLOB('a long text'), HEXTORAW('89504e470d0a1a0a'), HEXTORAW('00112233445566778899aabbccddeeff'));
INSERT INTO tabletist.all_types (id) VALUES (2);

-- Oracle stores an empty string as NULL: the two rows below read the same.
CREATE TABLE tabletist.nulls_and_empties (
    id NUMBER(10) PRIMARY KEY,
    note VARCHAR2(100),
    amount NUMBER(10, 2)
);
INSERT INTO tabletist.nulls_and_empties VALUES (1, 'text', 1.5);
INSERT INTO tabletist.nulls_and_empties VALUES (2, NULL, NULL);
INSERT INTO tabletist.nulls_and_empties VALUES (3, '', 0);
INSERT INTO tabletist.nulls_and_empties VALUES (4, ' ', 0);

COMMIT;
