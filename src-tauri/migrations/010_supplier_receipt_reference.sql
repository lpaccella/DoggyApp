-- Existing receipts have no external supplier reference.
ALTER TABLE supplier_receipts ADD COLUMN reference TEXT
    CHECK(reference IS NULL OR (length(trim(reference)) BETWEEN 1 AND 2000));

PRAGMA user_version=10;
