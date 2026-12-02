-- 23ai only: BOOLEAN and its literals. This image is 23ai; a 19c server
-- would refuse this file, and the tests that need it skip on the version.
-- Kept apart so the other scripts stay valid on 19c.
WHENEVER SQLERROR EXIT FAILURE
ALTER SESSION SET CONTAINER = FREEPDB1;

CREATE TABLE tabletist.flags_23 (
    id NUMBER(10) PRIMARY KEY,
    flag BOOLEAN
);
INSERT INTO tabletist.flags_23 VALUES (1, TRUE);
INSERT INTO tabletist.flags_23 VALUES (2, FALSE);
INSERT INTO tabletist.flags_23 VALUES (3, NULL);
COMMIT;
