-- A delivery keeps its commercial snapshot independently of sales and cash.
CREATE TABLE deliveries(
    id TEXT PRIMARY KEY,
    request_key TEXT NOT NULL UNIQUE,
    customer_name TEXT NOT NULL CHECK(length(trim(customer_name)) > 0),
    customer_surname TEXT NOT NULL CHECK(length(trim(customer_surname)) > 0),
    customer_address TEXT NOT NULL CHECK(length(trim(customer_address)) > 0),
    customer_phone TEXT NOT NULL CHECK(length(trim(customer_phone)) > 0),
    delivery_date TEXT NOT NULL CHECK(length(delivery_date) = 10 AND delivery_date GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'),
    delivery_slot TEXT NOT NULL CHECK(length(trim(delivery_slot)) > 0),
    payment_method TEXT NOT NULL CHECK(payment_method IN ('efectivo','transferencia','tarjeta_debito','tarjeta_credito')),
    delivery_status TEXT NOT NULL CHECK(delivery_status IN ('pendiente','entregado','cancelado')),
    payment_status TEXT NOT NULL CHECK(payment_status IN ('pendiente','cobrado')),
    total INTEGER NOT NULL CHECK(total >= 0),
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    created_by_user_id TEXT NOT NULL REFERENCES users(id),
    delivered_at TEXT,
    delivered_by_user_id TEXT REFERENCES users(id),
    paid_at TEXT,
    paid_by_user_id TEXT REFERENCES users(id),
    sale_id TEXT UNIQUE REFERENCES sales(id),
    cancelled_at TEXT,
    cancelled_by_user_id TEXT REFERENCES users(id),
    CHECK((delivered_at IS NULL) = (delivered_by_user_id IS NULL)),
    CHECK((cancelled_at IS NULL) = (cancelled_by_user_id IS NULL)),
    CHECK((delivery_status = 'entregado') = (delivered_at IS NOT NULL AND delivered_by_user_id IS NOT NULL)),
    CHECK((delivery_status = 'cancelado') = (cancelled_at IS NOT NULL AND cancelled_by_user_id IS NOT NULL)),
    CHECK(payment_status = 'cobrado' OR (paid_at IS NULL AND paid_by_user_id IS NULL AND sale_id IS NULL)),
    CHECK(payment_status != 'cobrado' OR (paid_at IS NOT NULL AND paid_by_user_id IS NOT NULL AND sale_id IS NOT NULL)),
    CHECK(delivery_status != 'cancelado' OR payment_status = 'pendiente')
);

CREATE TABLE delivery_lines(
    id TEXT PRIMARY KEY,
    delivery_id TEXT NOT NULL REFERENCES deliveries(id),
    product_id TEXT NOT NULL REFERENCES products(id),
    description TEXT NOT NULL CHECK(length(trim(description)) > 0),
    code TEXT NOT NULL CHECK(length(trim(code)) > 0),
    unit TEXT NOT NULL CHECK(unit IN ('unidad','kg')),
    price_mode TEXT NOT NULL CHECK(price_mode IN ('venta','efectivo','especial')),
    price INTEGER NOT NULL CHECK(price >= 0),
    cost INTEGER NOT NULL CHECK(cost >= 0),
    quantity INTEGER NOT NULL CHECK(quantity > 0 AND (unit != 'unidad' OR quantity % 1000 = 0)),
    total INTEGER NOT NULL CHECK(total >= 0),
    UNIQUE(delivery_id, product_id)
);

CREATE INDEX deliveries_by_date ON deliveries(delivery_date, delivery_slot);
CREATE INDEX delivery_lines_by_delivery ON delivery_lines(delivery_id);

PRAGMA user_version=15;
