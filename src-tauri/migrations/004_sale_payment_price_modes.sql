-- Rebuild sales to widen the payment constraint while preserving every historical row.
DROP TRIGGER IF EXISTS sale_no_delete;
CREATE TABLE sales_new(
    id TEXT PRIMARY KEY,
    request_key TEXT NOT NULL UNIQUE,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    total INTEGER NOT NULL CHECK(total>=0),
    payment TEXT NOT NULL CHECK(payment IN ('efectivo','transferencia','tarjeta_debito','tarjeta_credito')),
    session_id TEXT NOT NULL REFERENCES cash_sessions(id)
);
INSERT INTO sales_new(id,request_key,created_at,total,payment,session_id)
SELECT id,request_key,created_at,total,payment,session_id FROM sales;
DROP TABLE sales;
ALTER TABLE sales_new RENAME TO sales;
CREATE TRIGGER sale_no_delete BEFORE DELETE ON sales BEGIN SELECT RAISE(ABORT,'Las ventas no se pueden borrar'); END;

-- Old rows cannot reveal which product price was charged; retain them as historical.
ALTER TABLE sale_lines ADD COLUMN price_mode TEXT NOT NULL DEFAULT 'historico'
    CHECK(price_mode IN ('historico','efectivo','venta','especial'));

PRAGMA user_version=4;
