DROP TRIGGER stock_no_delete;
CREATE TRIGGER stock_no_delete BEFORE DELETE ON stock_movements
WHEN NOT EXISTS (
    SELECT 1
    FROM products p
    JOIN imports i ON i.id = OLD.reference
    WHERE p.id = OLD.product_id
      AND OLD.kind = 'saldo inicial Nextar'
      AND OLD.reason = 'Importación de saldo inicial'
      AND OLD.receipt_id IS NULL
      AND OLD.receipt_line_id IS NULL
      AND NOT EXISTS (SELECT 1 FROM stock_movements m WHERE m.product_id = p.id AND m.id != OLD.id)
      AND NOT EXISTS (SELECT 1 FROM sale_lines sl WHERE sl.product_id = p.id)
      AND NOT EXISTS (SELECT 1 FROM delivery_lines dl WHERE dl.product_id = p.id)
      AND NOT EXISTS (SELECT 1 FROM supplier_receipt_lines rl WHERE rl.product_id = p.id)
)
BEGIN
    SELECT RAISE(ABORT, 'El historial de inventario no se puede borrar');
END;
PRAGMA user_version=20;
