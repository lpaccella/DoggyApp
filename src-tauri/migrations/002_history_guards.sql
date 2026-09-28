CREATE INDEX cash_by_session ON cash_movements(session_id);
CREATE INDEX returns_by_sale ON returns(sale_id);
CREATE TRIGGER stock_no_delete BEFORE DELETE ON stock_movements BEGIN SELECT RAISE(ABORT,'El historial de inventario no se puede borrar'); END;
CREATE TRIGGER stock_no_update BEFORE UPDATE ON stock_movements BEGIN SELECT RAISE(ABORT,'El historial de inventario no se puede modificar'); END;
CREATE TRIGGER cash_no_delete BEFORE DELETE ON cash_movements BEGIN SELECT RAISE(ABORT,'El historial de caja no se puede borrar'); END;
CREATE TRIGGER cash_no_update BEFORE UPDATE ON cash_movements BEGIN SELECT RAISE(ABORT,'El historial de caja no se puede modificar'); END;
CREATE TRIGGER sale_no_delete BEFORE DELETE ON sales BEGIN SELECT RAISE(ABORT,'Las ventas no se pueden borrar'); END;
CREATE TRIGGER line_no_delete BEFORE DELETE ON sale_lines BEGIN SELECT RAISE(ABORT,'Las líneas de venta no se pueden borrar'); END;
PRAGMA user_version=2;
