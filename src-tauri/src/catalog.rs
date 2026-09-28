use crate::db::*;
use crate::pricing;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::{collections::HashSet, fs};

fn adjustment_input<'a>(v: &'a Value, confirm: bool) -> Result<(&'a str, &'a str, &'a str, bool)> {
    let fields = v.as_object().ok_or("Ajuste porcentual inválido")?;
    let allowed = if confirm {
        &["product_id", "field", "percentage", "direction", "original_cents", "currency", "request_key"][..]
    } else {
        &["product_id", "field", "percentage", "direction"][..]
    };
    if fields.len() != allowed.len() || fields.keys().any(|key| !allowed.contains(&key.as_str())) {
        return fail("Campos de ajuste porcentual inválidos");
    }
    let product_id = nonempty(v, "product_id")?;
    let field = text(v, "field")?;
    if !matches!(field, "cost" | "price" | "cash_price" | "special_price") {
        return fail("Campo de importe inválido");
    }
    let percentage = text(v, "percentage")?;
    let decrease = match text(v, "direction")? {
        "increase" => false,
        "decrease" => true,
        _ => return fail("Dirección de ajuste inválida"),
    };
    Ok((product_id, field, percentage, decrease))
}

fn configured_currency(s: &Store) -> Result<String> {
    let config: Value = serde_json::from_slice(&fs::read(s.active()?.join("config.json"))?)?;
    let currency = config["currency"].as_str().filter(|value| !value.is_empty())
        .ok_or("Selecciona la moneda de tu tienda en Copias y ajustes")?;
    Ok(currency.to_owned())
}

fn selected_amount(c: &Connection, product_id: &str, field: &str) -> Result<i64> {
    // `field` has already passed the fixed allowlist in adjustment_input.
    let sql = format!("SELECT {field} FROM products WHERE id=?1");
    let amount: Option<Option<i64>> = c.query_row(&sql, [product_id], |row| row.get(0)).optional()?;
    match amount {
        None => fail("Producto no encontrado"),
        Some(None) => fail("El campo seleccionado no tiene un importe configurado"),
        Some(Some(value)) => Ok(value),
    }
}

/// Read-only preview for a single product amount. Monetary values are cents.
pub fn preview_percentage(s: &Store, v: &Value) -> Result<Value> {
    let (product_id, field, percentage, decrease) = adjustment_input(v, false)?;
    let currency = configured_currency(s)?;
    let original_cents = selected_amount(&s.conn()?, product_id, field)?;
    let new_cents = pricing::adjust_percentage(original_cents, percentage, decrease, &currency)?;
    Ok(json!({"product_id":product_id,"field":field,"percentage":percentage,"direction":if decrease {"decrease"} else {"increase"},"original_cents":original_cents,"new_cents":new_cents,"currency":currency}))
}

/// Recalculate and commit only the selected column if the preview is current.
pub fn confirm_percentage(s: &Store, v: &Value) -> Result<Value> {
    let (product_id, field, percentage, decrease) = adjustment_input(v, true)?;
    let key = nonempty(v, "request_key")?;
    let expected_cents = v["original_cents"].as_i64().filter(|amount| *amount >= 0)
        .ok_or("Importe original inválido")?;
    let expected_currency = text(v, "currency")?;
    let mut c = s.conn()?;
    let t = c.transaction()?;
    if let Some(previous) = replay(&t, key)? {
        return Ok(previous);
    }
    let currency = configured_currency(s)?;
    let original_cents = selected_amount(&t, product_id, field)?;
    if original_cents != expected_cents || currency != expected_currency {
        return fail("La vista previa ha caducado; vuelve a calcular el ajuste");
    }
    let new_cents = pricing::adjust_percentage(original_cents, percentage, decrease, &currency)?;
    let sql = format!("UPDATE products SET {field}=?1 WHERE id=?2 AND {field}=?3");
    if t.execute(&sql, params![new_cents, product_id, original_cents])? != 1 {
        return fail("La vista previa ha caducado; vuelve a calcular el ajuste");
    }
    let result = json!({"product_id":product_id,"field":field,"original_cents":original_cents,"new_cents":new_cents,"currency":currency});
    remember(&t, key, &result)?;
    t.commit()?;
    Ok(result)
}

fn batch_field(v: &Value) -> Result<&str> {
    let field = text(v, "field")?;
    if !matches!(field, "cost" | "price" | "cash_price") {
        return fail("Campo de importe inválido");
    }
    Ok(field)
}

fn batch_direction(v: &Value) -> Result<bool> {
    match v.get("direction") {
        None => Ok(false), // Existing clients send increases without this field.
        Some(Value::String(direction)) if direction == "increase" => Ok(false),
        Some(Value::String(direction)) if direction == "decrease" => Ok(true),
        _ => fail("Dirección de ajuste inválida"),
    }
}

fn batch_product_ids(v: &Value) -> Result<Vec<&str>> {
    let items = v["product_ids"].as_array().ok_or("Selecciona productos")?;
    if items.is_empty() || items.len() > 1000 {
        return fail("Selecciona entre 1 y 1000 productos");
    }
    let mut seen = HashSet::new();
    let mut ids = Vec::with_capacity(items.len());
    for item in items {
        let id = item.as_str().filter(|id| !id.trim().is_empty()).ok_or("Producto inválido")?;
        if !seen.insert(id) {
            return fail("Hay productos repetidos en la selección");
        }
        ids.push(id);
    }
    Ok(ids)
}

fn batch_shape(v: &Value, confirm: bool) -> Result<()> {
    let fields = v.as_object().ok_or("Ajuste porcentual inválido")?;
    let required = if confirm {
        &["product_ids", "field", "percentage", "currency", "items", "request_key"][..]
    } else {
        &["product_ids", "field", "percentage"][..]
    };
    if fields.len() < required.len() || fields.len() > required.len() + 1
        || required.iter().any(|key| !fields.contains_key(*key))
        || fields.keys().any(|key| key != "direction" && !required.contains(&key.as_str())) {
        return fail("Campos de ajuste porcentual inválidos");
    }
    Ok(())
}

/// Preview one percentage direction for one amount field across the selected products.
pub fn preview_percentage_batch(s: &Store, v: &Value) -> Result<Value> {
    batch_shape(v, false)?;
    let ids = batch_product_ids(v)?;
    let field = batch_field(v)?;
    let decrease = batch_direction(v)?;
    let percentage = text(v, "percentage")?;
    let currency = configured_currency(s)?;
    let c = s.conn()?;
    let mut items = Vec::with_capacity(ids.len());
    for product_id in ids {
        let original_cents = selected_amount(&c, product_id, field)?;
        let new_cents = pricing::adjust_percentage(original_cents, percentage, decrease, &currency)?;
        let (name, code): (String, String) = c.query_row("SELECT name,code FROM products WHERE id=?1", [product_id], |r| Ok((r.get(0)?,r.get(1)?)))?;
        items.push(json!({"product_id":product_id,"name":name,"code":code,"original_cents":original_cents,"new_cents":new_cents}));
    }
    Ok(json!({"field":field,"direction":if decrease {"decrease"} else {"increase"},"percentage":percentage,"currency":currency,"items":items}))
}

/// Revalidate the full preview and update every selected product atomically.
pub fn confirm_percentage_batch(s: &Store, v: &Value) -> Result<Value> {
    batch_shape(v, true)?;
    let ids = batch_product_ids(v)?;
    let field = batch_field(v)?;
    let decrease = batch_direction(v)?;
    let percentage = text(v, "percentage")?;
    let expected_currency = text(v, "currency")?;
    let key = nonempty(v, "request_key")?;
    let expected_items = v["items"].as_array().ok_or("Vista previa inválida")?;
    if expected_items.len() != ids.len() {
        return fail("Vista previa inválida");
    }
    let mut expected = Vec::with_capacity(ids.len());
    for (id, item) in ids.iter().zip(expected_items) {
        let fields = item.as_object().ok_or("Vista previa inválida")?;
        if fields.len() != 2 || !fields.contains_key("product_id") || !fields.contains_key("original_cents")
            || item["product_id"].as_str() != Some(*id) {
            return fail("Vista previa inválida");
        }
        expected.push(item["original_cents"].as_i64().filter(|amount| *amount >= 0).ok_or("Importe original inválido")?);
    }
    let mut c = s.conn()?;
    let t = c.transaction()?;
    if let Some(previous) = replay(&t, key)? {
        return Ok(previous);
    }
    let currency = configured_currency(s)?;
    if currency != expected_currency {
        return fail("La vista previa ha caducado; vuelve a calcular el ajuste");
    }
    let mut updates = Vec::with_capacity(ids.len());
    for (product_id, original_cents) in ids.iter().zip(expected) {
        let current = selected_amount(&t, product_id, field)?;
        if current != original_cents {
            return fail("La vista previa ha caducado; vuelve a calcular el ajuste");
        }
        let new_cents = pricing::adjust_percentage(current, percentage, decrease, &currency)?;
        updates.push((*product_id, current, new_cents));
    }
    let sql = format!("UPDATE products SET {field}=?1 WHERE id=?2 AND {field}=?3");
    for (product_id, original_cents, new_cents) in &updates {
        if t.execute(&sql, params![new_cents, product_id, original_cents])? != 1 {
            return fail("La vista previa ha caducado; vuelve a calcular el ajuste");
        }
    }
    let result = json!({"field":field,"direction":if decrease {"decrease"} else {"increase"},"percentage":percentage,"currency":currency,"items":updates.iter().map(|(product_id,original_cents,new_cents)| json!({"product_id":product_id,"original_cents":original_cents,"new_cents":new_cents})).collect::<Vec<_>>()});
    remember(&t, key, &result)?;
    t.commit()?;
    Ok(result)
}

// None means the caller omitted the field; Some(None) means an explicit blank/null.
fn optional_amount(v: &Value, key: &str) -> Result<Option<Option<i64>>> {
    match v.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(Some(None)),
        Some(Value::String(_)) => Ok(Some(Some(amount(v, key)?))),
        _ => fail(&format!("Formato numérico inválido: {key}")),
    }
}

fn optional_qty(v: &Value, key: &str, unit: &str) -> Result<Option<Option<i64>>> {
    match v.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(Some(None)),
        Some(Value::String(_)) => {
            let minimum = qty(v, key, unit)?;
            if minimum < 0 {
                return fail("El mínimo de stock no puede ser negativo");
            }
            Ok(Some(Some(minimum)))
        }
        _ => fail(&format!("Formato numérico inválido: {key}")),
    }
}

// Omission preserves an existing assignment; null or a blank string clears it.
fn optional_supplier_id(v: &Value) -> Result<Option<Option<String>>> {
    match v.get("supplier_id") {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(Some(None)),
        Some(Value::String(s)) => Ok(Some(Some(s.trim().to_owned()))),
        _ => fail("Proveedor inválido"),
    }
}

pub fn save_product(s: &Store, v: &Value) -> Result<Value> {
    let mut c = s.conn()?;
    let t = c.transaction()?;
    let key = nonempty(v, "request_key")?;
    if let Some(r) = replay(&t, key)? {
        return Ok(r);
    }
    let name = nonempty(v, "name")?;
    let code = nonempty(v, "code")?;
    let barcode = text(v, "barcode")?.trim();
    let unit = text(v, "unit")?;
    if !["unidad", "kg"].contains(&unit) {
        return fail("Unidad inválida");
    }
    let price = amount(v, "price")?;
    let cost = amount(v, "cost")?;
    let cash_price = optional_amount(v, "cash_price")?;
    let special_price = optional_amount(v, "special_price")?;
    let stock_minimum = optional_qty(v, "stock_minimum", unit)?;
    let supplier_id = optional_supplier_id(v)?;
    let pid = v["id"]
        .as_str()
        .filter(|x| !x.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(id);
    let existing: bool = t.query_row(
        "SELECT EXISTS(SELECT 1 FROM products WHERE id=?1)",
        [&pid],
        |r| r.get(0),
    )?;
    if existing {
        let old: String = t.query_row("SELECT unit FROM products WHERE id=?1", [&pid], |r| {
            r.get(0)
        })?;
        if old != unit {
            return fail(
                "No se puede cambiar la unidad de un producto existente; crea otro producto",
            );
        }
    }
    let old_values: (Option<i64>, Option<i64>, Option<i64>, Option<String>) = if existing {
        t.query_row(
            "SELECT cash_price,special_price,stock_minimum,supplier_id FROM products WHERE id=?1",
            [&pid],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?
    } else {
        (None, None, None, None)
    };
    let cash_price = cash_price.unwrap_or(old_values.0);
    let special_price = special_price.unwrap_or(old_values.1);
    let stock_minimum = stock_minimum.unwrap_or(old_values.2);
    let supplier_id = supplier_id.unwrap_or(old_values.3);
    if let Some(supplier_id) = supplier_id.as_deref() {
        let exists: bool = t.query_row("SELECT EXISTS(SELECT 1 FROM suppliers WHERE id=?1)", [supplier_id], |r| r.get(0))?;
        if !exists {
            return fail("Proveedor no encontrado");
        }
    }
    t.execute("INSERT INTO products(id,code,barcode,name,category,price,cost,unit,cash_price,special_price,stock_minimum,supplier_id) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12) ON CONFLICT(id) DO UPDATE SET code=excluded.code,barcode=excluded.barcode,name=excluded.name,category=excluded.category,price=excluded.price,cost=excluded.cost,cash_price=excluded.cash_price,special_price=excluded.special_price,stock_minimum=excluded.stock_minimum,supplier_id=excluded.supplier_id",params![pid,code,if barcode.is_empty(){None}else{Some(barcode)},name,text(v,"category")?,price,cost,unit,cash_price,special_price,stock_minimum,supplier_id]).map_err(|e|format!("No se pudo guardar. Comprueba que código y código de barras sean únicos. {e}"))?;
    let out = json!({"id":pid});
    remember(&t, key, &out)?;
    t.commit()?;
    Ok(out)
}

pub fn movement(
    c: &Connection,
    pid: &str,
    delta: i64,
    kind: &str,
    reason: &str,
    reference: &str,
) -> Result<()> {
    record_movement(c, pid, delta, kind, reason, reference, None, None)
}

fn record_movement(
    c: &Connection,
    pid: &str,
    delta: i64,
    kind: &str,
    reason: &str,
    reference: &str,
    receipt_id: Option<&str>,
    receipt_line_id: Option<&str>,
) -> Result<()> {
    let n=c.execute("UPDATE products SET stock=stock+?1 WHERE id=?2 AND stock+?1>=0 AND stock+?1<=1000000000000",params![delta,pid])?;
    if n != 1 {
        return fail("Existencias insuficientes o cantidad fuera de rango");
    }
    c.execute("INSERT INTO stock_movements(id,product_id,quantity,kind,reason,reference,receipt_id,receipt_line_id) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",params![id(),pid,delta,kind,reason,reference,receipt_id,receipt_line_id])?;
    Ok(())
}
pub fn adjust(s: &Store, v: &Value) -> Result<Value> {
    let mut c = s.conn()?;
    let t = c.transaction()?;
    let key = nonempty(v, "request_key")?;
    if let Some(r) = replay(&t, key)? {
        return Ok(r);
    }
    let pid = text(v, "product_id")?;
    let unit: String = t.query_row("SELECT unit FROM products WHERE id=?1", [pid], |r| r.get(0))?;
    let delta = qty(v, "quantity", &unit)?;
    if delta == 0 {
        return fail("La cantidad debe ser distinta de cero");
    }
    let kind = text(v, "kind")?;
    if !["entrada", "ajuste"].contains(&kind) || (kind == "entrada" && delta < 0) {
        return fail("Tipo o cantidad de movimiento inválido");
    }
    movement(&t, pid, delta, kind, nonempty(v, "reason")?, key)?;
    let out = json!({"ok":true});
    remember(&t, key, &out)?;
    t.commit()?;
    Ok(out)
}
pub fn supplier(s: &Store, v: &Value) -> Result<Value> {
    let mut c = s.conn()?;
    let t = c.transaction()?;
    let key = nonempty(v, "request_key")?;
    if let Some(r) = replay(&t, key)? {
        return Ok(r);
    }
    let pid = v["id"]
        .as_str()
        .filter(|x| !x.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(id);
    t.execute("INSERT INTO suppliers VALUES(?1,?2,?3,?4,?5) ON CONFLICT(id) DO UPDATE SET name=excluded.name,phone=excluded.phone,email=excluded.email,notes=excluded.notes",params![pid,nonempty(v,"name")?,text(v,"phone")?,text(v,"email")?,text(v,"notes")?])?;
    let out = json!({"id":pid});
    remember(&t, key, &out)?;
    t.commit()?;
    Ok(out)
}

pub fn receive_supplier(s: &Store, v: &Value) -> Result<Value> {
    let fields = v.as_object().ok_or("Recepción inválida")?;
    if fields.keys().any(|field| !["request_key", "supplier_id", "reference", "lines", "role"].contains(&field.as_str())) {
        return fail("La recepción contiene campos no admitidos");
    }
    let lines = v["lines"].as_array().ok_or("Añade productos a la recepción")?;
    for line in lines {
        let fields = line.as_object().ok_or("Línea de recepción inválida")?;
        if fields.keys().any(|field| !["product_id", "quantity"].contains(&field.as_str())) {
            return fail("La línea contiene campos no admitidos");
        }
    }
    let mut c = s.conn()?;
    let t = c.transaction()?;
    let key = nonempty(v, "request_key")?;
    if let Some(result) = replay(&t, key)? {
        return Ok(result);
    }
    let supplier_id = text(v, "supplier_id")?;
    let supplier_exists: bool = t.query_row(
        "SELECT EXISTS(SELECT 1 FROM suppliers WHERE id=?1)",
        [supplier_id],
        |row| row.get(0),
    )?;
    if !supplier_exists {
        return fail("El proveedor no existe");
    }
    let reference = match v.get("reference") {
        None | Some(Value::Null) => None,
        Some(Value::String(value)) if value.trim().is_empty() => None,
        Some(Value::String(value)) if value.trim().len() <= 2000 => Some(value.trim()),
        _ => return fail("Referencia de proveedor inválida"),
    };
    if lines.is_empty() || lines.len() > 500 {
        return fail("La recepción debe tener entre 1 y 500 líneas");
    }
    let receipt_id = id();
    t.execute(
        "INSERT INTO supplier_receipts(id,request_key,supplier_id,reference) VALUES(?1,?2,?3,?4)",
        params![receipt_id, key, supplier_id, reference],
    )?;
    let mut seen = HashSet::new();
    for line in lines {
        let product_id = text(line, "product_id")?;
        if !seen.insert(product_id) {
            return fail("Producto repetido en la recepción");
        }
        let unit: String = t.query_row(
            "SELECT unit FROM products WHERE id=?1",
            [product_id],
            |row| row.get(0),
        )?;
        let quantity = qty(line, "quantity", &unit)?;
        if quantity <= 0 {
            return fail("La cantidad recibida debe ser positiva");
        }
        let line_id = id();
        t.execute(
            "INSERT INTO supplier_receipt_lines(id,receipt_id,product_id,quantity) VALUES(?1,?2,?3,?4)",
            params![line_id, receipt_id, product_id, quantity],
        )?;
        record_movement(
            &t,
            product_id,
            quantity,
            "recepcion_proveedor",
            "Recepción de proveedor",
            &receipt_id,
            Some(&receipt_id),
            Some(&line_id),
        )?;
    }
    let result = json!({"id":receipt_id,"lines":lines.len()});
    remember(&t, key, &result)?;
    t.commit()?;
    Ok(result)
}
