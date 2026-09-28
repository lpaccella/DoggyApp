use crate::{auth::Role, catalog::movement, db::*, statistics};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::HashSet;
fn session(c: &Connection) -> Result<String> {
    c.query_row(
        "SELECT id FROM cash_sessions WHERE closed_at IS NULL",
        [],
        |r| r.get(0),
    )
    .optional()?
    .ok_or_else(|| "Abre la caja antes de registrar esta operación".into())
}
fn validate_business_date(value: &str) -> Result<()> {
    let bytes = value.as_bytes();
    if bytes.len() != 10
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || !bytes
            .iter()
            .enumerate()
            .all(|(i, b)| [4, 7].contains(&i) || b.is_ascii_digit())
    {
        return fail("La fecha comercial debe tener formato AAAA-MM-DD");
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
        return fail("La fecha comercial no es válida");
    }
    Ok(())
}
fn validate_shift(value: &str) -> Result<()> {
    if !["manana", "tarde"].contains(&value) {
        return fail("El turno debe ser manana o tarde");
    }
    Ok(())
}
fn session_for_turn(c: &Connection, business_date: &str, shift: &str) -> Result<String> {
    c.query_row(
        "SELECT id FROM cash_sessions WHERE business_date=?1 AND shift=?2 AND closed_at IS NULL",
        params![business_date, shift],
        |r| r.get(0),
    )
    .optional()?
    .ok_or_else(|| "No hay una caja abierta para esa fecha y turno".into())
}
fn cash(
    c: &Connection,
    sid: &str,
    amount: i64,
    kind: &str,
    reason: &str,
    reference: &str,
    actor_user_id: Option<&str>,
) -> Result<()> {
    c.execute("INSERT INTO cash_movements(id,session_id,amount,kind,reason,reference,actor_user_id) VALUES(?1,?2,?3,?4,?5,?6,?7)",params![id(),sid,amount,kind,reason,reference,actor_user_id])?;
    Ok(())
}
pub fn sell(s: &Store, v: &Value) -> Result<Value> {
    sell_with_actor(s, v, None)
}
pub fn sell_with_actor(s: &Store, v: &Value, actor_user_id: Option<&str>) -> Result<Value> {
    let mut c = s.conn()?;
    let t = c.transaction()?;
    let key = nonempty(v, "request_key")?;
    if let Some(r) = replay(&t, key)? {
        return Ok(r);
    }
    let config: Value = serde_json::from_slice(&std::fs::read(s.active()?.join("config.json"))?)?;
    if config["currency"].as_str().unwrap_or("").is_empty() {
        return fail("Selecciona la moneda de tu tienda en Copias y ajustes");
    }
    let sid = session(&t)?;
    let payment = text(v, "payment")?;
    if ![
        "efectivo",
        "transferencia",
        "tarjeta_debito",
        "tarjeta_credito",
    ]
    .contains(&payment)
    {
        return fail("Forma de pago inválida");
    }
    let lines = v["lines"].as_array().ok_or("Añade productos a la venta")?;
    if lines.is_empty() || lines.len() > 500 {
        return fail("La venta debe tener entre 1 y 500 líneas");
    }
    let sale = id();
    let mut total = 0i64;
    let mut seen = HashSet::new();
    t.execute(
        "INSERT INTO sales(id,request_key,total,payment,session_id) VALUES(?1,?2,0,?3,?4)",
        params![sale, key, payment, sid],
    )?;
    for l in lines {
        let pid = text(l, "product_id")?;
        if !seen.insert(pid) {
            return fail("Producto repetido: reúne las cantidades en una línea");
        }
        let (name, code, sale_price, cash_price, special_price, unit, cost): (String, String, i64, Option<i64>, Option<i64>, String, i64) = t.query_row(
            "SELECT name,code,price,cash_price,special_price,unit,cost FROM products WHERE id=?1 AND active=1",
            [pid],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
        )?;
        let price_mode = text(l, "price_mode")?;
        let price = match (payment, price_mode) {
            ("efectivo", "efectivo") => cash_price.unwrap_or(sale_price),
            ("efectivo", _) => return fail("El pago en efectivo requiere el precio en efectivo"),
            (_, "venta") => sale_price,
            (_, "especial") => special_price.ok_or("El producto no tiene precio especial")?,
            _ => return fail("La modalidad de precio no es válida para esta forma de pago"),
        };
        let q = qty(l, "quantity", &unit)?;
        if q <= 0 {
            return fail("La cantidad de venta debe ser positiva");
        }
        let lt = line_total(price, q)?;
        total = total.checked_add(lt).ok_or("Total fuera de rango")?;
        movement(&t, pid, -q, "venta", &name, &sale)?;
        t.execute("INSERT INTO sale_lines(id,sale_id,product_id,description,code,price,quantity,total,cost,price_mode) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",params![id(),sale,pid,name,code,price,q,lt,cost,price_mode])?;
    }
    if total > 1_000_000_000_000 {
        return fail("Total fuera de rango");
    }
    t.execute(
        "UPDATE sales SET total=?1 WHERE id=?2",
        params![total, sale],
    )?;
    if payment == "efectivo" {
        cash(&t, &sid, total, "venta", "Cobro de venta", &sale, actor_user_id)?;
    }
    let out = json!({"id":sale,"total":total});
    remember(&t, key, &out)?;
    t.commit()?;
    Ok(out)
}
pub fn return_sale(s: &Store, v: &Value) -> Result<Value> {
    return_sale_with_actor(s, v, None)
}
pub fn return_sale_with_actor(s: &Store, v: &Value, actor_user_id: Option<&str>) -> Result<Value> {
    let mut c = s.conn()?;
    let t = c.transaction()?;
    let key = nonempty(v, "request_key")?;
    if let Some(r) = replay(&t, key)? {
        return Ok(r);
    }
    let sid = session(&t)?;
    let sale = text(v, "sale_id")?;
    let reason = nonempty(v, "reason")?;
    let payment: String = t.query_row("SELECT payment FROM sales WHERE id=?1", [sale], |r| {
        r.get(0)
    })?;
    let rid = id();
    let mut total = 0i64;
    t.execute(
        "INSERT INTO returns(id,request_key,sale_id,reason,total,actor_user_id) VALUES(?1,?2,?3,?4,0,?5)",
        params![rid, key, sale, reason, actor_user_id],
    )?;
    let lines = v["lines"]
        .as_array()
        .ok_or("Selecciona líneas a devolver")?;
    if lines.is_empty() {
        return fail("No hay cantidades para devolver");
    }
    let mut seen = HashSet::new();
    for l in lines {
        let lid = text(l, "line_id")?;
        if !seen.insert(lid) {
            return fail("Línea repetida");
        }
        let(pid,quantity,returned,lt,unit):(String,i64,i64,i64,String)=t.query_row("SELECT l.product_id,l.quantity,l.returned,l.total,p.unit FROM sale_lines l JOIN products p ON p.id=l.product_id WHERE l.id=?1 AND l.sale_id=?2",params![lid,sale],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)))?;
        let q = qty(l, "quantity", &unit)?;
        if q <= 0 || q > quantity - returned {
            return fail("La devolución supera la cantidad pendiente");
        }
        // Cumulative proportional allocation: partial refunds sum to the exact original cents.
        let allocated = |n: i64| -> i64 {
            ((lt as i128 * n as i128 + quantity as i128 / 2) / quantity as i128) as i64
        };
        let refund = allocated(returned + q) - allocated(returned);
        movement(&t, &pid, q, "devolución", reason, &rid)?;
        t.execute(
            "UPDATE sale_lines SET returned=returned+?1 WHERE id=?2",
            params![q, lid],
        )?;
        t.execute(
            "INSERT INTO return_lines VALUES(?1,?2,?3,?4,?5)",
            params![id(), rid, lid, q, refund],
        )?;
        total = total.checked_add(refund).ok_or("Total fuera de rango")?;
    }
    t.execute(
        "UPDATE returns SET total=?1 WHERE id=?2",
        params![total, rid],
    )?;
    if payment == "efectivo" {
        cash(&t, &sid, -total, "devolución", reason, &rid, actor_user_id)?;
    }
    let out = json!({"id":rid,"total":total});
    remember(&t, key, &out)?;
    t.commit()?;
    Ok(out)
}
pub fn undo_return(s: &Store, v: &Value, actor_user_id: &str, role: Role) -> Result<Value> {
    let mut c = s.conn()?;
    let t = c.transaction()?;
    let key = nonempty(v, "request_key")?;
    let return_id = text(v, "return_id")?;
    let reason = nonempty(v, "reason")?;
    let (original_actor, created_at, total, payment): (Option<String>, Option<i64>, i64, String) = t.query_row(
        "SELECT r.actor_user_id,CAST(strftime('%s',r.created_at) AS INTEGER),r.total,s.payment FROM returns r JOIN sales s ON s.id=r.sale_id WHERE r.id=?1",
        [return_id],
        |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?)),
    )?;
    if role != Role::Admin && original_actor.as_deref() != Some(actor_user_id) {
        return fail("Solo Admin o el autor de la devolución puede revertirla");
    }
    let created_at = created_at.ok_or("Fecha de devolución inválida")?;
    let server_now = i64::try_from(now())?;
    if created_at > server_now || server_now - created_at > 24 * 60 * 60 {
        return fail("La devolución supera el plazo de 24 horas");
    }
    let existing: Option<String> = t.query_row(
        "SELECT return_id FROM return_reversals WHERE request_key=?1",
        [key],
        |row| row.get(0),
    ).optional()?;
    if let Some(existing_return) = existing {
        if existing_return != return_id {
            return fail("La clave de solicitud ya se utilizó para otra reversión");
        }
        return replay(&t, key)?.ok_or_else(|| "Reversión previa sin resultado registrado".into());
    }
    let already_reversed: bool = t.query_row(
        "SELECT EXISTS(SELECT 1 FROM return_reversals WHERE return_id=?1)",
        [return_id],
        |row| row.get(0),
    )?;
    if already_reversed {
        return fail("La devolución ya fue revertida");
    }
    let lines: Vec<(String,String,i64)> = {
        let mut statement = t.prepare(
            "SELECT sl.id,sl.product_id,rl.quantity FROM return_lines rl JOIN sale_lines sl ON sl.id=rl.sale_line_id WHERE rl.return_id=?1 ORDER BY rl.rowid",
        )?;
        let rows = statement.query_map([return_id], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        rows
    };
    if lines.is_empty() { return fail("La devolución no tiene líneas"); }
    let reversal_id = id();
    t.execute(
        "INSERT INTO return_reversals(id,request_key,return_id,actor_user_id,reason) VALUES(?1,?2,?3,?4,?5)",
        params![reversal_id,key,return_id,actor_user_id,reason],
    )?;
    for (sale_line_id,product_id,quantity) in lines {
        movement(&t,&product_id,-quantity,"reversion_devolucion",reason,&reversal_id)?;
        if t.execute("UPDATE sale_lines SET returned=returned-?1 WHERE id=?2 AND returned>=?1",params![quantity,sale_line_id])? != 1 {
            return fail("La cantidad devuelta ya no está disponible para revertir");
        }
    }
    let mut cash_result = "none";
    if payment == "efectivo" && total > 0 {
        let (refund_session,refund_amount):(String,i64)=t.query_row(
            "SELECT session_id,amount FROM cash_movements WHERE kind='devolución' AND reference=?1 ORDER BY rowid LIMIT 1",
            [return_id],
            |row| Ok((row.get(0)?,row.get(1)?)),
        )?;
        if refund_amount != -total { return fail("La salida original de caja no coincide con la devolución"); }
        let closed: Option<String> = t.query_row("SELECT closed_at FROM cash_sessions WHERE id=?1",[&refund_session],|row|row.get(0))?;
        if closed.is_none() {
            cash(&t,&refund_session,total,"reversion_devolucion",reason,&reversal_id,Some(actor_user_id))?;
            cash_result = "movement";
        } else {
            t.execute("INSERT INTO cash_compensations(id,session_id,reversal_id,actor_user_id,amount,reason) VALUES(?1,?2,?3,?4,?5,?6)",params![id(),refund_session,reversal_id,actor_user_id,total,reason])?;
            cash_result = "compensation";
        }
    }
    let result = json!({"id":reversal_id,"return_id":return_id,"total":total,"cash":cash_result});
    remember(&t,key,&result)?;
    t.commit()?;
    Ok(result)
}
pub fn cash_action(s: &Store, action: &str, v: &Value) -> Result<Value> {
    cash_action_with_actor(s, action, v, None)
}
fn notification_money(value: &Value, currency: &str) -> Result<String> {
    if value.is_null() {
        return Ok("no disponible".to_string());
    }
    let cents = value.as_str().ok_or("Importe del resumen inválido")?.parse::<i128>()?;
    let absolute = cents.unsigned_abs();
    Ok(format!("{}{},{:02} {}", if cents < 0 { "-" } else { "" }, absolute / 100, absolute % 100, currency))
}
fn day_notification_content(summary: &Value, currency: &str) -> Result<String> {
    let day = summary["business_date"].as_str().ok_or("Fecha comercial inválida")?;
    let mut content = format!("Resumen de fecha comercial: {day}");
    for (key, label) in [("manana", "Mañana"), ("tarde", "Tarde")] {
        let row = &summary[key];
        let state = match row["session_status"].as_str() {
            Some("closed") => "cerrado",
            Some("absent") => "sin turno",
            Some("open") => "abierto",
            _ => return fail("Estado del turno inválido"),
        };
        content.push_str(&format!(
            "\n\n{label} ({state})\nVentas netas: {}\nGanancia neta: {}",
            notification_money(&row["net_sales_cents"], currency)?,
            notification_money(&row["net_profit_cents"], currency)?,
        ));
        if state == "cerrado" {
            let cash = &row["cash"];
            content.push_str(&format!(
                "\nEfectivo esperado: {}\nEfectivo contado: {}\nDiferencia: {}",
                notification_money(&cash["expected_cents"], currency)?,
                notification_money(&cash["counted_cents"], currency)?,
                notification_money(&cash["difference_cents"], currency)?,
            ));
        }
    }
    let total = &summary["total"];
    content.push_str(&format!(
        "\n\nTotal del día\nVentas netas: {}\nGanancia neta: {}",
        notification_money(&total["net_sales_cents"], currency)?,
        notification_money(&total["net_profit_cents"], currency)?,
    ));
    Ok(content)
}
fn queue_day_notification(s: &Store, business_date: &str) -> Result<()> {
    if s.telegram_status()?["enabled"] != true {
        return Ok(());
    }
    let summary = statistics::business_day_summary(s, business_date)?;
    let config: Value = serde_json::from_slice(&std::fs::read(s.active()?.join("config.json"))?)?;
    let currency = config["currency"].as_str().ok_or("Moneda no configurada")?;
    let content = day_notification_content(&summary, currency)?;
    enqueue_notification(&s.conn()?, "cash_day_summary", &format!("cash_day_summary:{business_date}"), &content)?;
    Ok(())
}
pub fn cash_action_with_actor(s: &Store, action: &str, v: &Value, actor_user_id: Option<&str>) -> Result<Value> {
    let mut c = s.conn()?;
    let t = c.transaction()?;
    let key = nonempty(v, "request_key")?;
    if let Some(r) = replay(&t, key)? {
        return Ok(r);
    }
    let mut closed_afternoon_date = None;
    let out = match action {
        "cash_open" => {
            let config: Value =
                serde_json::from_slice(&std::fs::read(s.active()?.join("config.json"))?)?;
            if config["currency"].as_str().unwrap_or("").is_empty() {
                return fail("Selecciona la moneda de tu tienda en Copias y ajustes");
            }
            let business_date = text(v, "business_date")?;
            validate_business_date(business_date)?;
            let shift = text(v, "shift")?;
            validate_shift(shift)?;
            let duplicate: bool = t.query_row(
                "SELECT EXISTS(SELECT 1 FROM cash_sessions WHERE business_date=?1 AND shift=?2)",
                params![business_date, shift],
                |r| r.get(0),
            )?;
            if duplicate {
                return fail("Este turno ya tiene una sesión y no se puede reabrir");
            }
            if session(&t).is_ok() {
                return fail("Ya hay una caja abierta");
            }
            let sid = id();
            t.execute(
                "INSERT INTO cash_sessions(id,opening,business_date,shift,opened_by_user_id) VALUES(?1,?2,?3,?4,?5)",
                params![sid, amount(v, "amount")?, business_date, shift, actor_user_id],
            )?;
            json!({"id":sid,"business_date":business_date,"shift":shift})
        }
        "cash_move" => {
            let sid = session(&t)?;
            let mut n = amount(v, "amount")?;
            if n == 0 {
                return fail("Indica un importe mayor que cero");
            }
            let kind = text(v, "kind")?;
            if !["entrada", "salida"].contains(&kind) {
                return fail("Tipo de movimiento inválido");
            }
            if kind == "salida" {
                n = -n;
            }
            cash(&t, &sid, n, kind, nonempty(v, "reason")?, key, actor_user_id)?;
            json!({"ok":true})
        }
        "cash_close" => {
            let business_date = text(v, "business_date")?;
            validate_business_date(business_date)?;
            let shift = text(v, "shift")?;
            validate_shift(shift)?;
            let sid = session_for_turn(&t, business_date, shift)?;
            let expected:i64=t.query_row("SELECT opening+COALESCE((SELECT SUM(amount) FROM cash_movements WHERE session_id=?1),0) FROM cash_sessions WHERE id=?1",[&sid],|r|r.get(0))?;
            let counted = amount(v, "amount")?;
            t.execute("UPDATE cash_sessions SET closed_at=CURRENT_TIMESTAMP,expected=?1,counted=?2,closed_by_user_id=?3 WHERE id=?4",params![expected,counted,actor_user_id,sid])?;
            if shift == "tarde" {
                closed_afternoon_date = Some(business_date.to_string());
            }
            json!({"expected":expected,"counted":counted,"difference":counted-expected})
        }
        _ => return fail("Operación de caja desconocida"),
    };
    remember(&t, key, &out)?;
    t.commit()?;
    if let Some(day) = closed_afternoon_date {
        // The outbox stores a snapshot after the committed close; notification errors never alter cash.
        let _ = queue_day_notification(s, &day);
    }
    Ok(out)
}
