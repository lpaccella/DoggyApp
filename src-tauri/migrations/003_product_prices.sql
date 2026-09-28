ALTER TABLE products ADD COLUMN cash_price INTEGER CHECK(cash_price IS NULL OR cash_price >= 0);
ALTER TABLE products ADD COLUMN special_price INTEGER CHECK(special_price IS NULL OR special_price >= 0);
ALTER TABLE sale_lines ADD COLUMN cost INTEGER CHECK(cost IS NULL OR cost >= 0);

CREATE TRIGGER sale_line_cost_snapshot
AFTER INSERT ON sale_lines
WHEN NEW.cost IS NULL
BEGIN
    UPDATE sale_lines
    SET cost = (SELECT cost FROM products WHERE id = NEW.product_id)
    WHERE id = NEW.id;
END;

PRAGMA user_version=3;
