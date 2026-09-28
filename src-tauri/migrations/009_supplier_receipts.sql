CREATE TABLE supplier_receipts(
    id TEXT PRIMARY KEY,
    request_key TEXT NOT NULL UNIQUE,
    supplier_id TEXT NOT NULL REFERENCES suppliers(id),
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE supplier_receipt_lines(
    id TEXT PRIMARY KEY,
    receipt_id TEXT NOT NULL REFERENCES supplier_receipts(id),
    product_id TEXT NOT NULL REFERENCES products(id),
    quantity INTEGER NOT NULL CHECK(quantity > 0),
    UNIQUE(receipt_id, product_id)
);
CREATE INDEX supplier_receipts_by_supplier ON supplier_receipts(supplier_id, created_at);
CREATE INDEX supplier_receipt_lines_by_receipt ON supplier_receipt_lines(receipt_id);

-- Historical stock movements have no attributable supplier receipt.
ALTER TABLE stock_movements ADD COLUMN receipt_id TEXT REFERENCES supplier_receipts(id);
ALTER TABLE stock_movements ADD COLUMN receipt_line_id TEXT REFERENCES supplier_receipt_lines(id);
CREATE UNIQUE INDEX stock_movement_receipt_line ON stock_movements(receipt_line_id) WHERE receipt_line_id IS NOT NULL;

CREATE TRIGGER supplier_receipt_movement_insert BEFORE INSERT ON stock_movements
WHEN (NEW.receipt_id IS NULL) != (NEW.receipt_line_id IS NULL)
  OR (NEW.kind = 'recepcion_proveedor') != (NEW.receipt_id IS NOT NULL)
  OR (NEW.receipt_line_id IS NOT NULL AND NOT EXISTS(
      SELECT 1 FROM supplier_receipt_lines l
      WHERE l.id = NEW.receipt_line_id AND l.receipt_id = NEW.receipt_id
        AND l.product_id = NEW.product_id AND l.quantity = NEW.quantity
  ))
BEGIN
    SELECT RAISE(ABORT, 'El movimiento no corresponde a la recepción');
END;

CREATE TRIGGER supplier_receipt_no_update BEFORE UPDATE ON supplier_receipts BEGIN SELECT RAISE(ABORT, 'La recepción no se puede modificar'); END;
CREATE TRIGGER supplier_receipt_no_delete BEFORE DELETE ON supplier_receipts BEGIN SELECT RAISE(ABORT, 'La recepción no se puede borrar'); END;
CREATE TRIGGER supplier_receipt_line_no_update BEFORE UPDATE ON supplier_receipt_lines BEGIN SELECT RAISE(ABORT, 'La línea de recepción no se puede modificar'); END;
CREATE TRIGGER supplier_receipt_line_no_delete BEFORE DELETE ON supplier_receipt_lines BEGIN SELECT RAISE(ABORT, 'La línea de recepción no se puede borrar'); END;

PRAGMA user_version=9;
