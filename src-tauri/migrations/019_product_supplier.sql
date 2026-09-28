-- Existing products have no assigned supplier. A linked supplier cannot be deleted.
ALTER TABLE products ADD COLUMN supplier_id TEXT REFERENCES suppliers(id);

PRAGMA user_version=19;
