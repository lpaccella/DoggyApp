use crate::db::{fail, nonempty, remember, replay, Result, Store};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior};
use serde_json::{json, Value};
use std::{collections::HashSet, fs};

fn selected_ids(v: &Value, confirm: bool) -> Result<Vec<&str>> {
    let fields = v.as_object().ok_or("Solicitud de borrado inválida")?;
    let valid_shape = if confirm {
        fields.len() == 2 && fields.contains_key("product_ids") && fields.contains_key("request_key")
    } else {
        fields.len() == 1 && fields.contains_key("product_ids")
    };
    if !valid_shape {
        return fail("Campos de borrado inválidos");
    }
    let values = v["product_ids"].as_array().ok_or("Selecciona productos")?;
    if values.is_empty() || values.len() > 10_000 {
        return fail("Selecciona entre 1 y 10000 productos");
    }
    let mut seen = HashSet::with_capacity(values.len());
    let mut ids = Vec::with_capacity(values.len());
    for value in values {
        let product_id = value.as_str().filter(|id| !id.trim().is_empty() && id.len() <= 64)
            .ok_or("ID de producto inválido")?;
        if !seen.insert(product_id) {
            return fail("Hay productos repetidos en la selección");
        }
        ids.push(product_id);
    }
    Ok(ids)
}

fn frequent_ids(s: &Store) -> Result<HashSet<String>> {
    let config: Value = serde_json::from_slice(&fs::read(s.active()?.join("config.json"))?)?;
    Ok(crate::backup::quick_product_ids(&config)?.into_iter().collect())
}

fn inspect(c: &Connection, ids: &[&str], frequent: &HashSet<String>) -> Result<Vec<Value>> {
    let mut stmt = c.prepare(
        "SELECT p.name,p.code, \
         EXISTS(SELECT 1 FROM sale_lines WHERE product_id=p.id), \
         EXISTS(SELECT 1 FROM delivery_lines WHERE product_id=p.id), \
         EXISTS(SELECT 1 FROM supplier_receipt_lines WHERE product_id=p.id), \
         (SELECT COUNT(*) FROM stock_movements WHERE product_id=p.id), \
         (SELECT COUNT(*) FROM stock_movements m WHERE m.product_id=p.id \
          AND m.kind='saldo inicial Nextar' AND m.reason='Importación de saldo inicial' \
          AND m.receipt_id IS NULL AND m.receipt_line_id IS NULL \
          AND EXISTS(SELECT 1 FROM imports i WHERE i.id=m.reference)) \
         FROM products p WHERE p.id=?1"
    )?;
    let mut items = Vec::with_capacity(ids.len());
    for product_id in ids {
        let row: Option<(String, String, bool, bool, bool, i64, i64)> = stmt.query_row(
            [product_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
        ).optional()?;
        let (name, code, sold, delivered, received, movements, initial) = row.ok_or("Producto no encontrado")?;
        let reason = if frequent.contains(*product_id) {
            Some("frequent")
        } else if sold {
            Some("sale")
        } else if delivered {
            Some("delivery")
        } else if received {
            Some("receipt")
        } else if movements != 0 && !(movements == 1 && initial == 1) {
            Some("movement")
        } else {
            None
        };
        items.push(json!({"product_id":product_id,"name":name,"code":code,"eligible":reason.is_none(),"block_reason":reason}));
    }
    Ok(items)
}

/// Read-only inspection of the complete SQLite history, in request order.
pub fn preview(s: &Store, v: &Value) -> Result<Value> {
    let ids = selected_ids(v, false)?;
    let frequent = frequent_ids(s)?;
    Ok(json!({"items":inspect(&s.conn()?, &ids, &frequent)?}))
}

/// Recheck every selected product before the first delete, then commit all or none.
pub fn confirm(s: &Store, v: &Value, actor_user_id: &str) -> Result<Value> {
    let mut c = s.conn()?;
    let t = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let ids = selected_ids(v, true)?;
    let key = nonempty(v, "request_key")?;
    let admin: bool = t.query_row(
        "SELECT EXISTS(SELECT 1 FROM users WHERE id=?1 AND role='Admin' AND active=1 AND deleted_at IS NULL)",
        [actor_user_id], |r| r.get(0),
    )?;
    if !admin {
        return fail("Operación no permitida");
    }
    if let Some(previous) = replay(&t, key)? {
        if previous["kind"] != "product_delete_confirm" || previous["product_ids"] != json!(ids) {
            return fail("La clave de solicitud ya se usó para otra operación");
        }
        return Ok(previous);
    }
    let frequent = frequent_ids(s)?;
    let items = inspect(&t, &ids, &frequent)?;
    if let Some(blocked) = items.iter().find(|item| item["eligible"] != true) {
        return fail(&format!("Producto no elegible: {} ({})", blocked["product_id"], blocked["block_reason"]));
    }
    let mut affected_imports = HashSet::new();
    for product_id in &ids {
        let import_id: Option<String> = t.query_row(
            "SELECT reference FROM stock_movements WHERE product_id=?1 \
             AND kind='saldo inicial Nextar' AND reason='Importación de saldo inicial' \
             AND receipt_id IS NULL AND receipt_line_id IS NULL \
             AND EXISTS(SELECT 1 FROM imports WHERE id=reference)",
            [product_id], |r| r.get(0),
        ).optional()?;
        if let Some(import_id) = import_id {
            affected_imports.insert(import_id);
        }
        // v20 permits precisely the sole initial balance of a valid import.
        t.execute("DELETE FROM stock_movements WHERE product_id=?1", [product_id])?;
        if t.execute("DELETE FROM products WHERE id=?1", [product_id])? != 1 {
            return fail("La selección cambió durante el borrado");
        }
    }
    for import_id in affected_imports {
        t.execute(
            "DELETE FROM imports WHERE id=?1 AND NOT EXISTS ( \
             SELECT 1 FROM stock_movements WHERE reference=?1 \
             AND kind='saldo inicial Nextar' AND reason='Importación de saldo inicial' \
             AND receipt_id IS NULL AND receipt_line_id IS NULL)",
            [&import_id],
        )?;
    }
    let result = json!({"kind":"product_delete_confirm","product_ids":ids,"deleted":ids.len()});
    remember(&t, key, &result)?;
    t.commit()?;
    Ok(result)
}
