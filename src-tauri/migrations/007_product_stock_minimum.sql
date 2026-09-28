ALTER TABLE products ADD COLUMN stock_minimum INTEGER CHECK(stock_minimum IS NULL OR stock_minimum >= 0);

PRAGMA user_version=7;
