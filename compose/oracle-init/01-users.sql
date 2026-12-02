-- Run once, at the first start of the container, by the image's entrypoint
-- as SYS in the root container, so each script switches to FREEPDB1 itself. The app user `tabletist` is made by the image
-- (APP_USER); these are the others, so schema listing has more than one and
-- the privilege tests have users to compare.
--
-- `billing` owns a table `tabletist` may read, as MySQL's `billing` does.
-- `tabletist_dba` can read the data dictionary, so DBMS_METADATA works for
-- it; `tabletist` cannot, so the DDL falls back to what the catalog builds.
WHENEVER SQLERROR EXIT FAILURE
ALTER SESSION SET CONTAINER = FREEPDB1;

CREATE USER billing IDENTIFIED BY billing QUOTA UNLIMITED ON users;
GRANT CREATE SESSION, CREATE TABLE TO billing;

CREATE TABLE billing.invoices (
    id NUMBER(10) PRIMARY KEY,
    customer_name VARCHAR2(100) NOT NULL,
    amount NUMBER(10, 2) NOT NULL
);
INSERT INTO billing.invoices (id, customer_name, amount) VALUES (1, 'Ada Brandt', 176.25);
INSERT INTO billing.invoices (id, customer_name, amount) VALUES (2, 'Bo Castellan', 116.00);
COMMIT;
GRANT SELECT ON billing.invoices TO tabletist;

CREATE USER tabletist_dba IDENTIFIED BY tabletist_dba;
GRANT CREATE SESSION, SELECT_CATALOG_ROLE TO tabletist_dba;

-- A user who writes and is shown no more: it has no CREATE of any kind.
CREATE USER writer IDENTIFIED BY writer;
GRANT CREATE SESSION TO writer;
