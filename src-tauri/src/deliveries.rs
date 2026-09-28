use crate::{auth::Role, catalog::movement, db::*};
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};
use std::collections::HashSet;

fn validate_delivery_date(value: &str) -> Result<()> {
    let bytes = value.as_bytes();
    if bytes.len() != 10
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || !bytes
            .iter()
            .enumerate()
            .all(|(i, b)| [4, 7].contains(&i) || b.is_ascii_digit())
    {
        return fail("La fecha de entrega debe tener formato AAAA-MM-DD");
    }
    let year = value[0..4].parse::<u32>()?;
    let month = value[5..7].parse::<u32>()?;
    let day = value[8..10].parse::<u32>()?;
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => 0,
    };
    if year == 0 || day == 0 || day > days {
        return fail("La fecha de entrega no es válida");
    }
    Ok(())
}

fn notification_quantity(quantity: i64) -> String {
    if quantity % 1000 == 0 {
        (quantity / 1000).to_string()
    } else {
        format!("{},{:03}", quantity / 1000, quantity % 1000)
            .trim_end_matches('0')
            .to_string()
    }
}

fn notification_single_line(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn create(s: &Store, v: &Value, actor_user_id: &str) -> Result<Value> {
    let mut c = s.conn()?;
    let t = c.transaction()?;
    let key = nonempty(v, "request_key")?;
    let previous_delivery: Option<String> = t
        .query_row(
            "SELECT id FROM deliveries WHERE request_key=?1",
            [key],
            |row| row.get(0),
        )
        .optional()?;
    if previous_delivery.is_some() {
        return replay(&t, key)?.ok_or_else(|| "El envío previo no tiene resultado registrado".into());
    }
    if replay(&t, key)?.is_some() {
        return fail("La clave de solicitud ya se utilizó en otra operación");
    }
    // Device settings are separate from commercial data. A read error must not block the delivery.
    let notify = s.telegram_status().ok().and_then(|status| status["enabled"].as_bool()).unwrap_or(false);

    let customer_name = nonempty(v, "customer_name")?;
    let customer_surname = nonempty(v, "customer_surname")?;
    let customer_address = nonempty(v, "customer_address")?;
    let customer_phone = nonempty(v, "customer_phone")?;
    let delivery_date = text(v, "delivery_date")?;
    validate_delivery_date(delivery_date)?;
    let delivery_slot = nonempty(v, "delivery_slot")?;
    let payment_method = text(v, "payment_method")?;
    if ![
        "efectivo",
        "transferencia",
        "tarjeta_debito",
        "tarjeta_credito",
    ]
    .contains(&payment_method)
    {
        return fail("Forma de pago inválida");
    }
    let lines = v["lines"].as_array().ok_or("Añade productos al envío")?;
    if lines.is_empty() || lines.len() > 500 {
        return fail("El envío debe tener entre 1 y 500 líneas");
    }
    let config: Value = serde_json::from_slice(&std::fs::read(s.active()?.join("config.json"))?)?;
    if config["currency"].as_str().unwrap_or("").is_empty() {
        return fail("Selecciona la moneda de tu tienda en Copias y ajustes");
    }

    let delivery_id = id();
    t.execute(
        "INSERT INTO deliveries(id,request_key,customer_name,customer_surname,customer_address,customer_phone,delivery_date,delivery_slot,payment_method,delivery_status,payment_status,total,created_by_user_id) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,'pendiente','pendiente',0,?10)",
        params![delivery_id,key,customer_name,customer_surname,customer_address,customer_phone,delivery_date,delivery_slot,payment_method,actor_user_id],
    )?;
    let mut total = 0i64;
    let mut notification_lines = Vec::new();
    let mut seen = HashSet::new();
    for line in lines {
        let product_id = text(line, "product_id")?;
        if !seen.insert(product_id) {
            return fail("Producto repetido: reúne las cantidades en una línea");
        }
        let (name, code, sale_price, cash_price, special_price, unit, cost):
            (String, String, i64, Option<i64>, Option<i64>, String, i64) = t.query_row(
            "SELECT name,code,price,cash_price,special_price,unit,cost FROM products WHERE id=?1 AND active=1",
            [product_id],
            |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?,row.get(4)?,row.get(5)?,row.get(6)?)),
        )?;
        let price_mode = text(line, "price_mode")?;
        let price = match (payment_method, price_mode) {
            ("efectivo", "efectivo") => cash_price.unwrap_or(sale_price),
            ("efectivo", _) => return fail("El pago en efectivo requiere el precio en efectivo"),
            (_, "venta") => sale_price,
            (_, "especial") => special_price.ok_or("El producto no tiene precio especial")?,
            _ => return fail("La modalidad de precio no es válida para esta forma de pago"),
        };
        let quantity = qty(line, "quantity", &unit)?;
        if quantity <= 0 {
            return fail("La cantidad del envío debe ser positiva");
        }
        let line_amount = line_total(price, quantity)?;
        total = total.checked_add(line_amount).ok_or("Total fuera de rango")?;
        movement(&t, product_id, -quantity, "envio", &name, &delivery_id)?;
        t.execute(
            "INSERT INTO delivery_lines(id,delivery_id,product_id,description,code,unit,price_mode,price,cost,quantity,total) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            params![id(),delivery_id,product_id,name,code,unit,price_mode,price,cost,quantity,line_amount],
        )?;
        if notify {
            let unit_label = if unit == "unidad" && quantity != 1000 { "unidades" } else { &unit };
            notification_lines.push(format!("- {} {} · {}", notification_quantity(quantity), unit_label, notification_single_line(&name)));
        }
    }
    if total > 1_000_000_000_000 {
        return fail("Total fuera de rango");
    }
    t.execute("UPDATE deliveries SET total=?1 WHERE id=?2", params![total,delivery_id])?;
    let result = json!({"id":delivery_id,"total":total});
    remember(&t, key, &result)?;
    if notify {
        let content = format!(
            "Envío pendiente de entrega y cobro\nCliente: {} {}\nDirección: {}\nTeléfono: {}\nFecha: {delivery_date}\nFranja: {}\nProductos:\n{}\nTotal: {},{:02} {}\nRef. interna: {delivery_id}",
            notification_single_line(customer_name), notification_single_line(customer_surname),
            notification_single_line(customer_address), notification_single_line(customer_phone),
            notification_single_line(delivery_slot), notification_lines.join("\n"),
            total / 100, total % 100, config["currency"].as_str().unwrap_or("")
        );
        // The outbox is best effort: notification failures never undo stock or delivery creation.
        let _ = enqueue_notification(&t, "delivery_created", &format!("delivery_created:{delivery_id}"), &content);
    }
    t.commit()?;
    Ok(result)
}

pub fn mark_done(s: &Store, v: &Value, actor_user_id: &str) -> Result<Value> {
    let delivery_id = nonempty(v, "delivery_id")?;
    let key = nonempty(v, "request_key")?;
    let mut c = s.conn()?;
    let t = c.transaction()?;
    if let Some(previous) = replay(&t, key)? {
        if previous["id"] == delivery_id && previous["delivery_status"] == "entregado" {
            return Ok(previous);
        }
        return fail("La clave de solicitud ya se utilizó en otra operación");
    }
    let status: Option<String> = t.query_row(
        "SELECT delivery_status FROM deliveries WHERE id=?1",
        [delivery_id],
        |row| row.get(0),
    ).optional()?;
    match status.as_deref() {
        None => return fail("Envío no encontrado"),
        Some("cancelado") => return fail("No se puede realizar un envío cancelado"),
        Some("entregado") => return fail("El envío ya está realizado"),
        Some("pendiente") => {}
        _ => return fail("Estado de entrega inválido"),
    }
    t.execute(
        "UPDATE deliveries SET delivery_status='entregado',delivered_at=CURRENT_TIMESTAMP,delivered_by_user_id=?1 WHERE id=?2 AND delivery_status='pendiente'",
        params![actor_user_id, delivery_id],
    )?;
    let delivered_at: String = t.query_row(
        "SELECT delivered_at FROM deliveries WHERE id=?1",
        [delivery_id],
        |row| row.get(0),
    )?;
    let result = json!({"id":delivery_id,"delivery_status":"entregado","delivered_at":delivered_at,"delivered_by_user_id":actor_user_id});
    remember(&t, key, &result)?;
    t.commit()?;
    Ok(result)
}

pub fn cancel(s: &Store, v: &Value, actor_user_id: &str) -> Result<Value> {
    let delivery_id = nonempty(v, "delivery_id")?;
    let key = nonempty(v, "request_key")?;
    let reason = nonempty(v, "reason")?;
    let mut c = s.conn()?;
    let t = c.transaction()?;
    if let Some(previous) = replay(&t, key)? {
        if previous["id"] == delivery_id && previous["delivery_status"] == "cancelado" {
            return Ok(previous);
        }
        return fail("La clave de solicitud ya se utilizó en otra operación");
    }
    let state: Option<(String, String, Option<String>, Option<String>)> = t.query_row(
        "SELECT delivery_status,payment_status,sale_id,delivered_at FROM deliveries WHERE id=?1",
        [delivery_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    ).optional()?;
    let (delivery_status, payment_status, sale_id, delivered_at) = state.ok_or("Envío no encontrado")?;
    if delivery_status == "cancelado" {
        return fail("El envío ya está cancelado");
    }
    if payment_status != "pendiente" || sale_id.is_some() {
        return fail("No se puede cancelar un envío cobrado");
    }
    if delivery_status != "pendiente" || delivered_at.is_some() {
        return fail("No se puede cancelar un envío realizado");
    }
    let lines: Vec<(String, i64)> = {
        let mut stmt = t.prepare("SELECT product_id,quantity FROM delivery_lines WHERE delivery_id=?1 ORDER BY rowid")?;
        let rows = stmt.query_map([delivery_id], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        rows
    };
    if lines.is_empty() || lines.iter().any(|(_, quantity)| *quantity <= 0) {
        return fail("El envío no tiene artículos válidos");
    }
    for (product_id, quantity) in lines {
        movement(&t, &product_id, quantity, "cancelacion_envio", reason, delivery_id)?;
    }
    if t.execute(
        "UPDATE deliveries SET delivery_status='cancelado',cancelled_at=CURRENT_TIMESTAMP,cancelled_by_user_id=?1,cancel_reason=?2 WHERE id=?3 AND delivery_status='pendiente' AND payment_status='pendiente' AND sale_id IS NULL AND delivered_at IS NULL",
        params![actor_user_id, reason, delivery_id],
    )? != 1 {
        return fail("El envío ya no se puede cancelar");
    }
    let cancelled_at: String = t.query_row(
        "SELECT cancelled_at FROM deliveries WHERE id=?1", [delivery_id], |row| row.get(0),
    )?;
    let result = json!({"id":delivery_id,"delivery_status":"cancelado","cancelled_at":cancelled_at,"cancelled_by_user_id":actor_user_id,"cancel_reason":reason});
    remember(&t, key, &result)?;
    t.commit()?;
    Ok(result)
}

/// Internal payment conversion retained for backend callers and tests.
/// The delivery already reserved its stock, so this does not touch inventory.
pub fn convert_to_sale(s: &Store, delivery_id: &str, actor_user_id: &str) -> Result<Value> {
    let mut c = s.conn()?;
    let t = c.transaction()?;
    let result = convert_to_sale_in_tx(&t, delivery_id, actor_user_id)?;
    t.commit()?;
    Ok(result)
}

pub fn confirm_payment(s: &Store, v: &Value, actor_user_id: &str) -> Result<Value> {
    let delivery_id = nonempty(v, "delivery_id")?;
    let key = nonempty(v, "request_key")?;
    let mut c = s.conn()?;
    let t = c.transaction()?;
    if let Some(previous) = replay(&t, key)? {
        if previous["delivery_id"] == delivery_id && previous["payment_status"] == "cobrado" {
            return Ok(previous);
        }
        return fail("La clave de solicitud ya se utilizó en otra operación");
    }
    let payment_status: Option<String> = t.query_row(
        "SELECT payment_status FROM deliveries WHERE id=?1", [delivery_id], |row| row.get(0),
    ).optional()?;
    if payment_status.as_deref() == Some("cobrado") {
        return fail("El envío ya está cobrado");
    }
    let mut result = convert_to_sale_in_tx(&t, delivery_id, actor_user_id)?;
    result["delivery_id"] = json!(delivery_id);
    remember(&t, key, &result)?;
    t.commit()?;
    Ok(result)
}

fn convert_to_sale_in_tx(t: &rusqlite::Transaction<'_>, delivery_id: &str, actor_user_id: &str) -> Result<Value> {
    if delivery_id.is_empty() || actor_user_id.is_empty() {
        return fail("Falta el envío o el usuario del cobro");
    }
    let delivery: Option<(String, String, String, i64, Option<String>)> = t.query_row(
        "SELECT delivery_status,payment_status,payment_method,total,sale_id FROM deliveries WHERE id=?1",
        [delivery_id],
        |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?,row.get(4)?)),
    ).optional()?;
    let (delivery_status, payment_status, payment_method, expected_total, previous_sale) =
        delivery.ok_or("Envío no encontrado")?;
    if delivery_status == "cancelado" {
        return fail("No se puede cobrar un envío cancelado");
    }
    if payment_status == "cobrado" {
        let sale_id = previous_sale.ok_or("El envío cobrado no tiene venta vinculada")?;
        return Ok(json!({"sale_id":sale_id,"total":expected_total,"payment_status":"cobrado"}));
    }
    if payment_status != "pendiente" || previous_sale.is_some() {
        return fail("Estado de cobro del envío inválido");
    }
    let session_id: String = t.query_row(
        "SELECT id FROM cash_sessions WHERE closed_at IS NULL", [], |row| row.get(0),
    ).optional()?.ok_or("Abre la caja antes de registrar esta operación")?;
    let lines: Vec<(String, String, String, String, i64, i64, i64, i64)> = {
        let mut stmt = t.prepare(
            "SELECT product_id,description,code,price_mode,price,cost,quantity,total FROM delivery_lines WHERE delivery_id=?1 ORDER BY rowid",
        )?;
        let rows = stmt.query_map([delivery_id], |row| {
            Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?,row.get(4)?,row.get(5)?,row.get(6)?,row.get(7)?))
        })?.collect::<rusqlite::Result<_>>()?;
        rows
    };
    if lines.is_empty() {
        return fail("El envío no tiene artículos");
    }
    let mut total = 0_i64;
    for (_, _, _, _, price, _, quantity, line_amount) in &lines {
        if *quantity <= 0 || line_total(*price, *quantity)? != *line_amount {
            return fail("Importes del envío inconsistentes");
        }
        total = total.checked_add(*line_amount).ok_or("Total fuera de rango")?;
    }
    if total != expected_total {
        return fail("El total del envío no coincide con sus artículos");
    }
    let sale_id = id();
    let sale_key = format!("delivery-sale:{delivery_id}");
    t.execute(
        "INSERT INTO sales(id,request_key,total,payment,session_id) VALUES(?1,?2,?3,?4,?5)",
        params![sale_id,sale_key,total,payment_method,session_id],
    )?;
    for (product_id, description, code, price_mode, price, cost, quantity, line_amount) in lines {
        t.execute(
            "INSERT INTO sale_lines(id,sale_id,product_id,description,code,price,quantity,total,cost,price_mode) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![id(),sale_id,product_id,description,code,price,quantity,line_amount,cost,price_mode],
        )?;
    }
    if payment_method == "efectivo" {
        t.execute(
            "INSERT INTO cash_movements(id,session_id,amount,kind,reason,reference,actor_user_id) VALUES(?1,?2,?3,'venta','Cobro de envío',?4,?5)",
            params![id(),session_id,total,sale_id,actor_user_id],
        )?;
    }
    if t.execute(
        "UPDATE deliveries SET payment_status='cobrado',paid_at=CURRENT_TIMESTAMP,paid_by_user_id=?1,sale_id=?2 WHERE id=?3 AND payment_status='pendiente' AND sale_id IS NULL",
        params![actor_user_id,sale_id,delivery_id],
    )? != 1 {
        return fail("El envío ya fue cobrado");
    }
    Ok(json!({"sale_id":sale_id,"total":total,"payment_status":"cobrado"}))
}

fn optional_filter<'a>(v: &'a Value, key: &str, allowed: &[&str]) -> Result<Option<&'a str>> {
    match v.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) if value.is_empty() => Ok(None),
        Some(Value::String(value)) if allowed.contains(&value.as_str()) => Ok(Some(value)),
        _ => fail("Filtro de estado inválido"),
    }
}

fn optional_delivery_date<'a>(v: &'a Value, key: &str) -> Result<Option<&'a str>> {
    match v.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) if value.is_empty() => Ok(None),
        Some(Value::String(value)) => {
            validate_delivery_date(value)?;
            Ok(Some(value))
        }
        _ => fail("La fecha de entrega debe tener formato AAAA-MM-DD"),
    }
}

pub fn list(s: &Store, v: &Value, role: Role) -> Result<Value> {
    let page = v["page"].as_i64().ok_or("Página inválida")?;
    let page_size = v["page_size"].as_i64().ok_or("Tamaño de página inválido")?;
    if page < 0 || !(1..=100).contains(&page_size) {
        return fail("Página o tamaño de página inválido");
    }
    let offset = page.checked_mul(page_size).ok_or("Página fuera de rango")?;
    let delivery_status = optional_filter(v, "delivery_status", &["pendiente", "entregado", "cancelado"])?;
    let payment_status = optional_filter(v, "payment_status", &["pendiente", "cobrado"])?;
    let from_date = optional_delivery_date(v, "from_date")?;
    let to_date = optional_delivery_date(v, "to_date")?;
    if from_date.zip(to_date).is_some_and(|(from, to)| from > to) {
        return fail("El inicio del rango no puede ser posterior al final");
    }

    let mut c = s.conn()?;
    let t = c.transaction()?;
    let filter = " FROM deliveries d WHERE (?1 IS NULL OR d.delivery_status=?1) AND (?2 IS NULL OR d.payment_status=?2) AND (?3 IS NULL OR d.delivery_date>=?3) AND (?4 IS NULL OR d.delivery_date<=?4)";
    let total: i64 = t.query_row(
        &format!("SELECT COUNT(*){filter}"),
        params![delivery_status, payment_status, from_date, to_date],
        |r| r.get(0),
    )?;
    let mut deliveries = Vec::new();
    let mut headers = t.prepare(&format!(
        "SELECT d.id,d.customer_name,d.customer_surname,d.customer_address,d.customer_phone,d.delivery_date,d.delivery_slot,d.payment_method,d.delivery_status,d.payment_status,d.total,d.created_at,created.username,d.delivered_at,delivered.username,d.paid_at,paid.username,d.cancelled_at,cancelled.username,d.sale_id,d.cancel_reason \
         FROM deliveries d \
         JOIN users created ON created.id=d.created_by_user_id \
         LEFT JOIN users delivered ON delivered.id=d.delivered_by_user_id \
         LEFT JOIN users paid ON paid.id=d.paid_by_user_id \
         LEFT JOIN users cancelled ON cancelled.id=d.cancelled_by_user_id \
         WHERE (?1 IS NULL OR d.delivery_status=?1) AND (?2 IS NULL OR d.payment_status=?2) AND (?3 IS NULL OR d.delivery_date>=?3) AND (?4 IS NULL OR d.delivery_date<=?4) \
         ORDER BY d.delivery_date DESC,d.rowid DESC LIMIT ?5 OFFSET ?6"
    ))?;
    let rows = headers.query_map(
        params![delivery_status, payment_status, from_date, to_date, page_size, offset],
        |r| {
            Ok(json!({
                "id":r.get::<_, String>(0)?,
                "customer_name":r.get::<_, String>(1)?,
                "customer_surname":r.get::<_, String>(2)?,
                "customer_address":r.get::<_, String>(3)?,
                "customer_phone":r.get::<_, String>(4)?,
                "delivery_date":r.get::<_, String>(5)?,
                "delivery_slot":r.get::<_, String>(6)?,
                "payment_method":r.get::<_, String>(7)?,
                "delivery_status":r.get::<_, String>(8)?,
                "payment_status":r.get::<_, String>(9)?,
                "total":r.get::<_, i64>(10)?,
                "created_at":r.get::<_, String>(11)?,
                "created_by":r.get::<_, String>(12)?,
                "delivered_at":r.get::<_, Option<String>>(13)?,
                "delivered_by":r.get::<_, Option<String>>(14)?,
                "paid_at":r.get::<_, Option<String>>(15)?,
                "paid_by":r.get::<_, Option<String>>(16)?,
                "cancelled_at":r.get::<_, Option<String>>(17)?,
                "cancelled_by":r.get::<_, Option<String>>(18)?,
                "sale_id":r.get::<_, Option<String>>(19)?,
                "cancel_reason":r.get::<_, Option<String>>(20)?,
            }))
        },
    )?;
    for row in rows {
        deliveries.push(row?);
    }
    drop(headers);

    let line_sql = match role {
        Role::Admin => "SELECT id,delivery_id,product_id,description,code,unit,price_mode,price,cost,quantity,total FROM delivery_lines WHERE delivery_id=?1 ORDER BY rowid",
        Role::Empleado => "SELECT id,delivery_id,product_id,description,code,unit,price,quantity,total FROM delivery_lines WHERE delivery_id=?1 ORDER BY rowid",
    };
    let mut line_stmt = t.prepare(line_sql)?;
    for delivery in &mut deliveries {
        let id = delivery["id"].as_str().ok_or("Envío sin identificador")?;
        let lines = line_stmt.query_map([id], |r| {
            let mut line = json!({
                "id":r.get::<_, String>(0)?,
                "delivery_id":r.get::<_, String>(1)?,
                "product_id":r.get::<_, String>(2)?,
                "description":r.get::<_, String>(3)?,
                "code":r.get::<_, String>(4)?,
                "unit":r.get::<_, String>(5)?,
            });
            match role {
                Role::Admin => {
                    line["price_mode"] = json!(r.get::<_, String>(6)?);
                    line["price"] = json!(r.get::<_, i64>(7)?);
                    line["cost"] = json!(r.get::<_, i64>(8)?);
                    line["quantity"] = json!(r.get::<_, i64>(9)?);
                    line["total"] = json!(r.get::<_, i64>(10)?);
                }
                Role::Empleado => {
                    line["price"] = json!(r.get::<_, i64>(6)?);
                    line["quantity"] = json!(r.get::<_, i64>(7)?);
                    line["total"] = json!(r.get::<_, i64>(8)?);
                }
            }
            Ok(line)
        })?.collect::<std::result::Result<Vec<_>, _>>()?;
        delivery["lines"] = json!(lines);
    }
    Ok(json!({"deliveries":deliveries,"total":total,"page":page,"page_size":page_size}))
}
