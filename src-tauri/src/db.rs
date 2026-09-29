use fs2::FileExt;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub const STOCK_HISTORY_REPORT_LIMIT: i64 = 2_000;
pub const SALES_PRINT_REPORT_SALES_LIMIT: i64 = 2_000;
pub const SALES_PRINT_REPORT_ROWS_LIMIT: i64 = 10_000;
pub fn fail<T>(s: &str) -> Result<T> {
    Err(s.to_string().into())
}
pub fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
pub fn text<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    v[k].as_str()
        .ok_or_else(|| format!("Falta el campo {k}").into())
}
pub fn nonempty<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    let s = text(v, k)?.trim();
    if s.is_empty() || s.len() > 2000 {
        return fail(&format!("Revisa el campo {k}"));
    }
    Ok(s)
}
pub fn integer(v: &Value, k: &str) -> Result<i64> {
    v[k].as_i64()
        .ok_or_else(|| format!("Número entero requerido: {k}").into())
}
// Exact decimal conversion. Monetary amounts never pass through binary floating-point.
pub fn decimal(s: &str, scale: u32, separator: char) -> Result<i64> {
    let s = s.trim();
    if s.is_empty() {
        return fail("Número vacío");
    }
    let neg = s.starts_with('-');
    let s = s.strip_prefix('-').unwrap_or(s);
    let parts: Vec<_> = s.split(separator).collect();
    if parts.len() > 2 || parts[0].is_empty() || !parts[0].bytes().all(|b| b.is_ascii_digit()) {
        return fail("Formato numérico inválido (sin separadores de miles)");
    }
    let frac = parts.get(1).copied().unwrap_or("");
    if !frac.bytes().all(|b| b.is_ascii_digit()) || frac.len() > scale as usize {
        return fail("Demasiados decimales");
    }
    let whole = parts[0].parse::<i64>()?;
    let factor = 10_i64.pow(scale);
    let n = whole
        .checked_mul(factor)
        .and_then(|n| {
            n.checked_add(frac.parse::<i64>().unwrap_or(0) * 10_i64.pow(scale - frac.len() as u32))
        })
        .ok_or("Número demasiado grande")?;
    if n > 1_000_000_000_000 {
        return fail("Número fuera del límite admitido");
    }
    Ok(if neg { -n } else { n })
}
pub fn amount(v: &Value, k: &str) -> Result<i64> {
    let n = decimal(text(v, k)?, 2, ',')?;
    if n < 0 {
        return fail("El importe no puede ser negativo");
    }
    Ok(n)
}
pub fn qty(v: &Value, k: &str, unit: &str) -> Result<i64> {
    let n = decimal(text(v, k)?, 3, ',')?;
    if unit == "unidad" && n % 1000 != 0 {
        return fail("Este producto se vende en unidades enteras");
    }
    Ok(n)
}
pub fn line_total(price: i64, quantity: i64) -> Result<i64> {
    price
        .checked_mul(quantity)
        .and_then(|v| v.checked_add(500))
        .map(|v| v / 1000)
        .ok_or_else(|| "Importe fuera de rango".into())
}

/// Insert a pending event on the caller's connection, which may be a business
/// transaction. `content` is notification text, never a transport credential.
/// A repeated request_key is rejected by the table's unique constraint.
pub fn enqueue_notification(
    c: &Connection,
    event_type: &str,
    request_key: &str,
    content: &str,
) -> Result<String> {
    if event_type.trim().is_empty() || request_key.trim().is_empty() || content.trim().is_empty() {
        return fail("El evento de notificación está incompleto");
    }
    let notification_id = id();
    c.execute(
        "INSERT INTO notification_outbox(id,event_type,request_key,content) VALUES(?1,?2,?3,?4)",
        params![notification_id, event_type, request_key, content],
    )?;
    Ok(notification_id)
}

pub struct Store {
    pub root: PathBuf,
    _lock: File,
}

#[derive(Default, Deserialize, Serialize)]
struct TelegramDeviceSettings {
    enabled: bool,
    token: Option<String>,
    chat_id: Option<String>,
}

impl TelegramDeviceSettings {
    fn public_status(&self) -> Value {
        json!({
            "enabled": self.enabled,
            "chat_id": self.chat_id,
            "token_configured": self.token.is_some(),
        })
    }
}

impl Store {
    pub fn open(root: &Path) -> Result<Self> {
        fs::create_dir_all(root)?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(root.join("instance.lock"))?;
        lock.try_lock_exclusive()
            .map_err(|_| "DoggyApp ya está abierta con estos datos")?;
        let s = Self {
            root: root.into(),
            _lock: lock,
        };
        let ctl = s.control()?;
        ctl.execute_batch("CREATE TABLE IF NOT EXISTS state(id INTEGER PRIMARY KEY CHECK(id=1), generation TEXT NOT NULL); CREATE TABLE IF NOT EXISTS device(key TEXT PRIMARY KEY,value TEXT NOT NULL);")?;
        let exists: i64 = ctl.query_row("SELECT count(*) FROM state", [], |r| r.get(0))?;
        if exists == 0 {
            let name = id();
            let dir = s.root.join("generations").join(&name);
            fs::create_dir_all(dir.join("attachments"))?;
            let mut c = connect(&dir.join("data.sqlite"))?;
            migrate(&mut c)?;
            fs::write(
                dir.join("config.json"),
                b"{\"shop_name\":\"DoggyApp\",\"currency\":\"\",\"quantity_decimals\":3}",
            )?;
            ctl.execute("INSERT INTO state VALUES(1,?1)", [name])?;
        }
        let mut c = s.conn()?;
        migrate(&mut c)?;
        Ok(s)
    }
    pub fn control(&self) -> Result<Connection> {
        connect(&self.root.join("control.sqlite"))
    }
    pub fn active(&self) -> Result<PathBuf> {
        let name: String =
            self.control()?
                .query_row("SELECT generation FROM state WHERE id=1", [], |r| r.get(0))?;
        uuid::Uuid::parse_str(&name)?;
        Ok(self.root.join("generations").join(name))
    }
    pub fn conn(&self) -> Result<Connection> {
        connect(&self.active()?.join("data.sqlite"))
    }
    pub fn device(&self, key: &str) -> Result<Option<String>> {
        use rusqlite::OptionalExtension;
        Ok(self
            .control()?
            .query_row("SELECT value FROM device WHERE key=?1", [key], |r| r.get(0))
            .optional()?)
    }
    pub fn set_device(&self, key: &str, value: &str) -> Result<()> {
        self.control()?.execute(
            "INSERT INTO device VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![key, value],
        )?;
        Ok(())
    }
    pub fn backup_mode(&self) -> Result<String> {
        match self.device("backup_mode")?.as_deref() {
            None => Ok("every_24_hours".to_owned()),
            Some(mode @ ("disabled" | "every_24_hours" | "after_evening_shift")) => Ok(mode.to_owned()),
            Some(_) => fail("Modo de copia local inválido"),
        }
    }
    pub fn set_backup_mode(&self, mode: &str) -> Result<()> {
        if !matches!(mode, "disabled" | "every_24_hours" | "after_evening_shift") {
            return fail("Modo de copia inválido");
        }
        self.set_device("backup_mode", mode)
    }
    fn telegram_device_settings(&self) -> Result<TelegramDeviceSettings> {
        match self.device("telegram_settings")? {
            Some(saved) => Ok(serde_json::from_str(&saved)?),
            None => Ok(TelegramDeviceSettings::default()),
        }
    }
    pub fn telegram_status(&self) -> Result<Value> {
        Ok(self.telegram_device_settings()?.public_status())
    }
    pub(crate) fn telegram_token(&self) -> Result<Option<String>> {
        Ok(self.telegram_device_settings()?.token)
    }
    pub(crate) fn telegram_delivery_credentials(&self) -> Result<Option<(String, String)>> {
        let settings = self.telegram_device_settings()?;
        Ok(if settings.enabled { settings.token.zip(settings.chat_id) } else { None })
    }
    pub fn save_telegram_settings(&self, payload: &Value) -> Result<Value> {
        let fields = payload.as_object().ok_or("Configuración de Telegram inválida")?;
        if fields.is_empty() || fields.keys().any(|key| !matches!(key.as_str(), "enabled" | "token" | "chat_id")) {
            return fail("Configuración de Telegram inválida");
        }
        let mut settings = self.telegram_device_settings()?;
        if let Some(value) = fields.get("token") {
            let token = value.as_str().filter(|value| !value.is_empty() && value.len() <= 1024 && value.trim() == *value && !value.chars().any(char::is_control))
                .ok_or("Token de Telegram inválido")?;
            settings.token = Some(token.to_owned());
        }
        if let Some(value) = fields.get("chat_id") {
            let chat_id = value.as_str().filter(|value| !value.is_empty() && value.len() <= 256 && value.trim() == *value && !value.chars().any(char::is_control))
                .ok_or("Destinatario de Telegram inválido")?;
            settings.chat_id = Some(chat_id.to_owned());
        }
        if let Some(value) = fields.get("enabled") {
            settings.enabled = value.as_bool().ok_or("Estado de Telegram inválido")?;
        }
        if settings.enabled && (settings.token.is_none() || settings.chat_id.is_none()) {
            return fail("Configura el token y el destinatario antes de activar Telegram");
        }
        self.set_device("telegram_settings", &serde_json::to_string(&settings)?)?;
        Ok(settings.public_status())
    }
    pub fn snapshot(&self) -> Result<Value> {
        let c = self.conn()?;
        let config: Value = serde_json::from_slice(&fs::read(self.active()?.join("config.json"))?)?;
        let products = rows(&c, "SELECT * FROM products ORDER BY name")?;
        let inventory_capital = inventory_capital(&products)?;
        Ok(
            json!({"products":products,"inventory_capital":inventory_capital.to_string(),"movements":rows(&c,"SELECT m.*,p.name FROM stock_movements m JOIN products p ON p.id=m.product_id ORDER BY m.rowid DESC LIMIT 500")?,"sales":rows(&c,"SELECT * FROM sales ORDER BY rowid DESC LIMIT 200")?,"sale_lines":rows(&c,"SELECT * FROM sale_lines WHERE sale_id IN (SELECT id FROM sales ORDER BY rowid DESC LIMIT 200)")?,"returns":rows(&c,"SELECT * FROM returns ORDER BY rowid DESC LIMIT 200")?,"cash_sessions":rows(&c,"SELECT s.*,s.opening+COALESCE((SELECT SUM(amount) FROM cash_movements WHERE session_id=s.id),0) AS live_expected FROM cash_sessions s ORDER BY rowid DESC LIMIT 200")?,"cash_movements":rows(&c,"SELECT * FROM cash_movements ORDER BY rowid DESC LIMIT 1000")?,"suppliers":rows(&c,"SELECT * FROM suppliers ORDER BY name")?,"supplier_receipts":rows(&c,"SELECT * FROM supplier_receipts ORDER BY rowid DESC LIMIT 200")?,"supplier_receipt_lines":rows(&c,"SELECT * FROM supplier_receipt_lines WHERE receipt_id IN (SELECT id FROM supplier_receipts ORDER BY rowid DESC LIMIT 200) ORDER BY rowid")?,"imports":rows(&c,"SELECT * FROM imports ORDER BY rowid DESC LIMIT 100")?,"config":config,"backup_destination":self.device("backup_destination")?,"backup_mode":self.backup_mode()?,"afternoon_backup":self.afternoon_backup_status()?,"last_backup":self.device("last_backup")?,"backup_error":self.device("backup_error")?,"data_path":self.active()?,"attachments":fs::read_dir(self.active()?.join("attachments"))?.filter_map(|e|e.ok()).map(|e|e.file_name().to_string_lossy().to_string()).collect::<Vec<_>>() }),
        )
    }

    pub fn stock_history_report(&self, payload: &Value) -> Result<Value> {
        let from = text(payload, "from_date")?;
        let to = text(payload, "to_date")?;
        if !valid_date(from) || !valid_date(to) || from > to {
            return fail("El rango de fechas no es válido");
        }
        // created_at is stored as UTC text; comparing its date prefix includes both days.
        let mut c = self.conn()?;
        let tx = c.transaction()?;
        let total: i64 = tx.query_row(
            "SELECT COUNT(*) FROM stock_movements WHERE substr(created_at,1,10) BETWEEN ?1 AND ?2",
            params![from, to],
            |row| row.get(0),
        )?;
        if total > STOCK_HISTORY_REPORT_LIMIT {
            return fail(&format!(
                "El rango contiene {total} movimientos; el máximo es {STOCK_HISTORY_REPORT_LIMIT}. Reduce el rango de fechas antes de imprimir."
            ));
        }
        let movements = {
            let mut stmt = tx.prepare(
                "SELECT m.id,m.product_id,p.name,p.code,p.unit,m.quantity,m.kind,m.reason,m.reference,m.created_at \
                 FROM stock_movements m JOIN products p ON p.id=m.product_id \
                 WHERE substr(m.created_at,1,10) BETWEEN ?1 AND ?2 \
                 ORDER BY m.created_at DESC,m.rowid DESC",
            )?;
            let result = stmt.query_map(params![from, to], |row| {
                Ok(json!({
                    "id":row.get::<_, String>(0)?, "product_id":row.get::<_, String>(1)?,
                    "name":row.get::<_, String>(2)?, "code":row.get::<_, String>(3)?,
                    "unit":row.get::<_, String>(4)?, "quantity":row.get::<_, i64>(5)?,
                    "kind":row.get::<_, String>(6)?, "reason":row.get::<_, String>(7)?,
                    "reference":row.get::<_, String>(8)?, "created_at":row.get::<_, String>(9)?,
                }))
            })?.collect::<rusqlite::Result<Vec<_>>>()?;
            result
        };
        Ok(json!({"from_date":from,"to_date":to,"total":total,"movements":movements}))
    }

    pub fn employee_snapshot(&self) -> Result<Value> {
        let c = self.conn()?;
        let config: Value = serde_json::from_slice(&fs::read(self.active()?.join("config.json"))?)?;
        let quick_product_ids = crate::backup::quick_product_ids(&config)?;
        let products = rows(
            &c,
            "SELECT id,code,barcode,name,category,price,cash_price,unit,stock,active,supplier_id FROM products ORDER BY name",
        )?;
        let suppliers = rows(&c, "SELECT id,name FROM suppliers ORDER BY name")?;
        let active_shift = rows(
            &c,
            "SELECT business_date,shift,opened_at FROM cash_sessions WHERE closed_at IS NULL LIMIT 1",
        )?
        .into_iter()
        .next();
        Ok(json!({
            "products": products,
            "quick_product_ids": quick_product_ids,
            "suppliers": suppliers,
            "config": {
                "shop_name": config["shop_name"],
                "currency": config["currency"],
                "quantity_decimals": config["quantity_decimals"],
            },
            "active_shift": active_shift,
        }))
    }

    pub fn cash_status(&self) -> Result<Value> {
        let c = self.conn()?;
        Ok(rows(
            &c,
            "SELECT business_date,shift,opening,opening+COALESCE((SELECT SUM(amount) FROM cash_movements WHERE session_id=s.id),0) AS expected FROM cash_sessions s WHERE closed_at IS NULL LIMIT 1",
        )?
        .into_iter()
        .next()
        .unwrap_or(Value::Null))
    }

    pub fn sales_history(&self, v: &Value) -> Result<Value> {
        self.sales_history_with_projection(v, false, None)
    }

    pub fn sales_print_report(&self, payload: &Value) -> Result<Value> {
        let from = text(payload, "from_date")?;
        let to = text(payload, "to_date")?;
        if !valid_date(from) || !valid_date(to) || from > to {
            return fail("El rango de fechas no es válido");
        }
        // Sale dates select the report. Returns stay attached to their sale even
        // when the return was registered outside the selected date range.
        let mut c = self.conn()?;
        let tx = c.transaction()?;
        let (total, total_lines, total_returns, total_return_lines): (i64, i64, i64, i64) =
            tx.query_row(
                "WITH selected AS (SELECT id FROM sales WHERE substr(created_at,1,10) BETWEEN ?1 AND ?2) \
                 SELECT (SELECT COUNT(*) FROM selected), \
                        (SELECT COUNT(*) FROM sale_lines WHERE sale_id IN (SELECT id FROM selected)), \
                        (SELECT COUNT(*) FROM returns WHERE sale_id IN (SELECT id FROM selected)), \
                        (SELECT COUNT(*) FROM return_lines rl JOIN returns r ON r.id=rl.return_id WHERE r.sale_id IN (SELECT id FROM selected))",
                params![from, to],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )?;
        if total > SALES_PRINT_REPORT_SALES_LIMIT {
            return fail(&format!(
                "El rango contiene {total} ventas; el máximo es {SALES_PRINT_REPORT_SALES_LIMIT}. Reduce el rango de fechas antes de imprimir."
            ));
        }
        let record_count = i128::from(total)
            + i128::from(total_lines)
            + i128::from(total_returns)
            + i128::from(total_return_lines);
        if record_count > i128::from(SALES_PRINT_REPORT_ROWS_LIMIT) {
            return fail(&format!(
                "El rango contiene {record_count} registros de ventas, líneas y devoluciones; el máximo es {SALES_PRINT_REPORT_ROWS_LIMIT}. Reduce el rango de fechas antes de imprimir."
            ));
        }
        let sales = report_rows(
            &tx,
            "SELECT s.id,s.created_at,s.total,s.payment,(SELECT d.id FROM deliveries d WHERE d.sale_id=s.id) AS delivery_id \
             FROM sales s WHERE substr(s.created_at,1,10) BETWEEN ?1 AND ?2 \
             ORDER BY s.created_at DESC,s.rowid DESC",
            from, to,
        )?;
        let sale_lines = report_rows(
            &tx,
            "SELECT sl.id,sl.sale_id,sl.product_id,sl.description,sl.code,sl.price,sl.quantity,sl.total,sl.returned,sl.price_mode \
             FROM sale_lines sl JOIN sales s ON s.id=sl.sale_id \
             WHERE substr(s.created_at,1,10) BETWEEN ?1 AND ?2 \
             ORDER BY s.created_at DESC,s.rowid DESC,sl.rowid",
            from, to,
        )?;
        let returns = report_rows(
            &tx,
            "SELECT r.id,r.sale_id,r.created_at,r.reason,r.total, \
                    CASE WHEN rr.id IS NULL THEN 'active' ELSE 'reversed' END AS status, \
                    rr.created_at AS reversed_at \
             FROM returns r JOIN sales s ON s.id=r.sale_id \
             LEFT JOIN return_reversals rr ON rr.return_id=r.id \
             WHERE substr(s.created_at,1,10) BETWEEN ?1 AND ?2 \
             ORDER BY s.created_at DESC,s.rowid DESC,r.created_at,r.rowid",
            from, to,
        )?;
        let return_lines = report_rows(
            &tx,
            "SELECT rl.id,rl.return_id,rl.sale_line_id,rl.quantity,rl.total \
             FROM return_lines rl JOIN returns r ON r.id=rl.return_id \
             JOIN sales s ON s.id=r.sale_id \
             WHERE substr(s.created_at,1,10) BETWEEN ?1 AND ?2 \
             ORDER BY s.created_at DESC,s.rowid DESC,r.created_at,r.rowid,rl.rowid",
            from, to,
        )?;
        Ok(json!({
            "from_date":from,"to_date":to,"total":total,"total_lines":total_lines,
            "total_returns":total_returns,"total_return_lines":total_return_lines,
            "sales":sales,"sale_lines":sale_lines,"returns":returns,"return_lines":return_lines,
        }))
    }

    pub fn employee_sales_history(&self, v: &Value, actor_user_id: &str) -> Result<Value> {
        self.sales_history_with_projection(v, true, Some(actor_user_id))
    }

    fn sales_history_with_projection(&self, v: &Value, employee: bool, actor_user_id: Option<&str>) -> Result<Value> {
        let from_date = optional_date(v, "from_date")?;
        let to_date = optional_date(v, "to_date")?;
        if let (Some(from), Some(to)) = (from_date.as_deref(), to_date.as_deref()) {
            if from > to {
                return fail("La fecha inicial no puede ser posterior a la fecha final");
            }
        }
        let start_utc = optional_timestamp(v, "start_utc")?;
        let end_utc = optional_timestamp(v, "end_utc")?;
        if from_date.is_some() != start_utc.is_some() || to_date.is_some() != end_utc.is_some() {
            return fail("El rango de fechas está incompleto");
        }
        if let (Some(start), Some(end)) = (start_utc.as_deref(), end_utc.as_deref()) {
            if start >= end {
                return fail("El rango de fechas no es válido");
            }
        }
        let page = v["page"].as_i64().ok_or("Página inválida")?;
        let page_size = v["page_size"].as_i64().ok_or("Tamaño de página inválido")?;
        if page < 0 || !(1..=100).contains(&page_size) {
            return fail("La página o su tamaño no son válidos");
        }
        let offset = page.checked_mul(page_size).ok_or("Página fuera de rango")?;
        let start = start_utc.unwrap_or_default();
        let end = end_utc.unwrap_or_default();
        let c = self.conn()?;
        let total: i64 = c.query_row(
            "SELECT COUNT(*) FROM sales WHERE (?1='' OR created_at>=?1) AND (?2='' OR created_at<?2)",
            params![start, end],
            |row| row.get(0),
        )?;
        let sales = history_rows(
            &c,
            if employee {
                "SELECT s.id,s.created_at,s.total,s.payment,(SELECT d.id FROM deliveries d WHERE d.sale_id=s.id) AS delivery_id FROM sales s WHERE (?1='' OR s.created_at>=?1) AND (?2='' OR s.created_at<?2) ORDER BY s.created_at DESC,s.rowid DESC LIMIT ?3 OFFSET ?4"
            } else {
                "SELECT s.*,(SELECT d.id FROM deliveries d WHERE d.sale_id=s.id) AS delivery_id FROM sales s WHERE (?1='' OR s.created_at>=?1) AND (?2='' OR s.created_at<?2) ORDER BY s.created_at DESC,s.rowid DESC LIMIT ?3 OFFSET ?4"
            },
            &start,
            &end,
            page_size,
            offset,
        )?;
        let sale_lines = history_rows(
            &c,
            if employee {
                "SELECT id,sale_id,product_id,description,code,price,quantity,total,returned FROM sale_lines WHERE sale_id IN (SELECT id FROM sales WHERE (?1='' OR created_at>=?1) AND (?2='' OR created_at<?2) ORDER BY created_at DESC,rowid DESC LIMIT ?3 OFFSET ?4) ORDER BY rowid"
            } else {
                "SELECT * FROM sale_lines WHERE sale_id IN (SELECT id FROM sales WHERE (?1='' OR created_at>=?1) AND (?2='' OR created_at<?2) ORDER BY created_at DESC,rowid DESC LIMIT ?3 OFFSET ?4) ORDER BY rowid"
            },
            &start,
            &end,
            page_size,
            offset,
        )?;
        let server_now = i64::try_from(now())?;
        let mut returns = Vec::new();
        {
            let mut stmt = c.prepare(
                "SELECT r.id,r.sale_id,r.created_at,r.reason,r.total,r.actor_user_id,author.username, \
                        rr.created_at,reverser.username,CAST(strftime('%s',r.created_at) AS INTEGER) \
                 FROM returns r \
                 LEFT JOIN users author ON author.id=r.actor_user_id \
                 LEFT JOIN return_reversals rr ON rr.return_id=r.id \
                 LEFT JOIN users reverser ON reverser.id=rr.actor_user_id \
                 WHERE r.sale_id IN (SELECT id FROM sales WHERE (?1='' OR created_at>=?1) AND (?2='' OR created_at<?2) ORDER BY created_at DESC,rowid DESC LIMIT ?3 OFFSET ?4) \
                 ORDER BY r.created_at,r.rowid",
            )?;
            let mut rows = stmt.query(params![start, end, page_size, offset])?;
            while let Some(row) = rows.next()? {
                let return_author_id: Option<String> = row.get(5)?;
                let author_username: Option<String> = row.get(6)?;
                let reversed_at: Option<String> = row.get(7)?;
                let reversed_by_username: Option<String> = row.get(8)?;
                let created_epoch: Option<i64> = row.get(9)?;
                let within_undo_window = created_epoch.is_some_and(|created| created <= server_now && server_now - created <= 24 * 60 * 60);
                let undo_authority = if employee {
                    (return_author_id.as_deref() == actor_user_id).then_some("author")
                } else {
                    Some("admin")
                };
                let can_undo = reversed_at.is_none() && within_undo_window && undo_authority.is_some();
                returns.push(json!({
                    "id": row.get::<_, String>(0)?,
                    "sale_id": row.get::<_, String>(1)?,
                    "created_at": row.get::<_, String>(2)?,
                    "reason": row.get::<_, String>(3)?,
                    "total": row.get::<_, i64>(4)?,
                    "author_username": author_username,
                    "status": if reversed_at.is_some() { "reversed" } else { "active" },
                    "reversed_at": reversed_at,
                    "reversed_by_username": reversed_by_username,
                    "within_undo_window": within_undo_window,
                    "undo_authority": if can_undo { undo_authority } else { None },
                    "can_undo": can_undo,
                }));
            }
        }
        let return_lines = history_rows(
            &c,
            "SELECT rl.return_id,rl.sale_line_id,rl.quantity FROM return_lines rl JOIN returns r ON r.id=rl.return_id WHERE r.sale_id IN (SELECT id FROM sales WHERE (?1='' OR created_at>=?1) AND (?2='' OR created_at<?2) ORDER BY created_at DESC,rowid DESC LIMIT ?3 OFFSET ?4) ORDER BY rl.rowid",
            &start,
            &end,
            page_size,
            offset,
        )?;
        Ok(
            json!({"sales":sales,"sale_lines":sale_lines,"returns":returns,"return_lines":return_lines,"total":total,"page":page,"page_size":page_size}),
        )
    }
}

fn optional_date(v: &Value, key: &str) -> Result<Option<String>> {
    match v[key].as_str() {
        None | Some("") => Ok(None),
        Some(value) if valid_date(value) => Ok(Some(value.to_string())),
        _ => fail("La fecha debe ser válida y usar el formato AAAA-MM-DD"),
    }
}

pub(crate) fn valid_date(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 10
        || !bytes.iter().enumerate().all(|(i, b)| {
            if i == 4 || i == 7 {
                *b == b'-'
            } else {
                b.is_ascii_digit()
            }
        })
    {
        return false;
    }
    let (Ok(year), Ok(month), Ok(day)) = (
        value[0..4].parse::<i32>(),
        value[5..7].parse::<u32>(),
        value[8..10].parse::<u32>(),
    ) else {
        return false;
    };
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    day >= 1 && day <= days
}

fn optional_timestamp(v: &Value, key: &str) -> Result<Option<String>> {
    match v[key].as_str() {
        None | Some("") => Ok(None),
        Some(value)
            if value.len() == 19
                && value.is_ascii()
                && value.as_bytes()[10] == b' '
                && valid_date(&value[..10])
                && value.as_bytes()[13] == b':'
                && value.as_bytes()[16] == b':'
                && value[11..13].parse::<u32>().is_ok_and(|n| n < 24)
                && value[14..16].parse::<u32>().is_ok_and(|n| n < 60)
                && value[17..19].parse::<u32>().is_ok_and(|n| n < 60) =>
        {
            Ok(Some(value.to_string()))
        }
        _ => fail("El límite temporal del filtro no es válido"),
    }
}

fn report_rows(c: &Connection, sql: &str, from: &str, to: &str) -> Result<Vec<Value>> {
    use rusqlite::types::ValueRef;
    let mut statement = c.prepare(sql)?;
    let names: Vec<String> = statement.column_names().iter().map(|name| name.to_string()).collect();
    let mut records = statement.query(params![from, to])?;
    let mut result = Vec::new();
    while let Some(row) = records.next()? {
        let mut object = serde_json::Map::new();
        for (index, name) in names.iter().enumerate() {
            object.insert(name.clone(), match row.get_ref(index)? {
                ValueRef::Null => Value::Null,
                ValueRef::Integer(number) => json!(number),
                ValueRef::Text(value) => json!(String::from_utf8_lossy(value)),
                _ => return fail("Tipo de dato no admitido"),
            });
        }
        result.push(Value::Object(object));
    }
    Ok(result)
}

fn history_rows(
    c: &Connection,
    sql: &str,
    start: &str,
    end: &str,
    page_size: i64,
    offset: i64,
) -> Result<Vec<Value>> {
    use rusqlite::types::ValueRef;
    let mut st = c.prepare(sql)?;
    let names: Vec<String> = st.column_names().iter().map(|s| s.to_string()).collect();
    let mut rows = st.query(params![start, end, page_size, offset])?;
    let mut out = vec![];
    while let Some(row) = rows.next()? {
        let mut obj = serde_json::Map::new();
        for (i, name) in names.iter().enumerate() {
            obj.insert(
                name.clone(),
                match row.get_ref(i)? {
                    ValueRef::Null => Value::Null,
                    ValueRef::Integer(n) => json!(n),
                    ValueRef::Text(s) => json!(String::from_utf8_lossy(s)),
                    _ => return fail("Tipo de dato no admitido"),
                },
            );
        }
        out.push(Value::Object(obj));
    }
    Ok(out)
}
pub fn inventory_capital(products: &[Value]) -> Result<i64> {
    let total_milli_cents = products.iter().try_fold(0_i128, |total, product| {
        let stock = product["stock"]
            .as_i64()
            .ok_or("Stock inválido en el snapshot")?;
        if stock == 0 {
            return Ok(total);
        }
        let cost = product["cost"]
            .as_i64()
            .ok_or("Coste inválido en el snapshot")?;
        let value = i128::from(cost)
            .checked_mul(i128::from(stock))
            .ok_or("Capital de inventario fuera de rango")?;
        total
            .checked_add(value)
            .ok_or("Capital de inventario fuera de rango")
    })?;
    let rounded_cents = total_milli_cents
        .checked_add(500)
        .ok_or("Capital de inventario fuera de rango")?
        / 1000;
    i64::try_from(rounded_cents).map_err(|_| "Capital de inventario fuera de rango".into())
}
pub fn connect(path: &Path) -> Result<Connection> {
    let c = Connection::open(path)?;
    c.busy_timeout(std::time::Duration::from_secs(5))?;
    c.execute_batch(
        "PRAGMA foreign_keys=ON; PRAGMA journal_mode=DELETE; PRAGMA synchronous=FULL;",
    )?;
    Ok(c)
}
pub fn migrate(c: &mut Connection) -> Result<()> {
    let v: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if v > 20 {
        return fail("Esta base de datos necesita una versión más reciente de DoggyApp");
    }
    if v == 0 {
        let t = c.transaction()?;
        t.execute_batch(include_str!("../migrations/001_initial.sql"))?;
        t.commit()?;
    }
    if v < 2 {
        let t = c.transaction()?;
        t.execute_batch(include_str!("../migrations/002_history_guards.sql"))?;
        t.commit()?;
    }
    if v < 3 {
        let t = c.transaction()?;
        t.execute_batch(include_str!("../migrations/003_product_prices.sql"))?;
        t.commit()?;
    }
    if v < 4 {
        c.execute_batch("PRAGMA foreign_keys=OFF;")?;
        let t = c.transaction()?;
        t.execute_batch(include_str!(
            "../migrations/004_sale_payment_price_modes.sql"
        ))?;
        t.commit()?;
        c.execute_batch("PRAGMA foreign_keys=ON;")?;
        let violations: i64 =
            c.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| {
                r.get(0)
            })?;
        if violations != 0 {
            return fail("La migración encontró referencias históricas inválidas");
        }
    }
    if v < 5 {
        let t = c.transaction()?;
        t.execute_batch(include_str!("../migrations/005_cash_business_shifts.sql"))?;
        t.commit()?;
    }
    if v < 6 {
        let t = c.transaction()?;
        t.execute_batch(include_str!("../migrations/006_users.sql"))?;
        t.commit()?;
    }
    if v < 7 {
        let t = c.transaction()?;
        t.execute_batch(include_str!("../migrations/007_product_stock_minimum.sql"))?;
        t.commit()?;
    }
    if v < 8 {
        let t = c.transaction()?;
        t.execute_batch(include_str!("../migrations/008_cash_actors.sql"))?;
        t.commit()?;
    }
    if v < 9 {
        let t = c.transaction()?;
        t.execute_batch(include_str!("../migrations/009_supplier_receipts.sql"))?;
        t.commit()?;
    }
    if v < 10 {
        let t = c.transaction()?;
        t.execute_batch(include_str!("../migrations/010_supplier_receipt_reference.sql"))?;
        t.commit()?;
    }
    if v < 11 {
        let t = c.transaction()?;
        t.execute_batch(include_str!("../migrations/011_return_reversals.sql"))?;
        t.commit()?;
    }
    if v < 12 {
        let t = c.transaction()?;
        t.execute_batch(include_str!("../migrations/012_return_cash_compensation_session.sql"))?;
        t.commit()?;
    }
    if v < 13 {
        let t = c.transaction()?;
        t.execute_batch(include_str!("../migrations/013_deleted_users.sql"))?;
        t.commit()?;
    }
    if v < 14 {
        let t = c.transaction()?;
        t.execute_batch(include_str!("../migrations/014_admin_recovery_hash.sql"))?;
        t.commit()?;
    }
    if v < 15 {
        let t = c.transaction()?;
        t.execute_batch(include_str!("../migrations/015_deliveries.sql"))?;
        t.commit()?;
    }
    if v < 16 {
        let t = c.transaction()?;
        t.execute_batch(include_str!("../migrations/016_delivery_cancel_reason.sql"))?;
        t.commit()?;
    }
    if v < 17 {
        let t = c.transaction()?;
        t.execute_batch(include_str!("../migrations/017_notification_outbox.sql"))?;
        t.commit()?;
    }
    if v < 18 {
        let t = c.transaction()?;
        t.execute_batch(include_str!("../migrations/018_notification_retry.sql"))?;
        t.commit()?;
    }
    if v < 19 {
        let t = c.transaction()?;
        t.execute_batch(include_str!("../migrations/019_product_supplier.sql"))?;
        t.commit()?;
    }
    if v < 20 {
        let t = c.transaction()?;
        t.execute_batch(include_str!("../migrations/020_product_import_cleanup.sql"))?;
        t.commit()?;
    }
    Ok(())
}
pub fn rows(c: &Connection, sql: &str) -> Result<Vec<Value>> {
    let mut st = c.prepare(sql)?;
    let names: Vec<String> = st.column_names().iter().map(|s| s.to_string()).collect();
    let mut r = st.query([])?;
    let mut out = vec![];
    while let Some(row) = r.next()? {
        let mut obj = serde_json::Map::new();
        for (i, n) in names.iter().enumerate() {
            use rusqlite::types::ValueRef;
            obj.insert(
                n.clone(),
                match row.get_ref(i)? {
                    ValueRef::Null => Value::Null,
                    ValueRef::Integer(n) => json!(n),
                    ValueRef::Text(s) => json!(String::from_utf8_lossy(s)),
                    _ => return fail("Tipo de dato no admitido"),
                },
            );
        }
        out.push(Value::Object(obj));
    }
    Ok(out)
}
pub fn replay(c: &Connection, key: &str) -> Result<Option<Value>> {
    use rusqlite::OptionalExtension;
    let s: Option<String> = c
        .query_row(
            "SELECT result FROM operations WHERE request_key=?1",
            [key],
            |r| r.get(0),
        )
        .optional()?;
    s.map(|s| serde_json::from_str(&s).map_err(Into::into))
        .transpose()
}
pub fn remember(c: &Connection, key: &str, v: &Value) -> Result<()> {
    c.execute(
        "INSERT INTO operations VALUES(?1,?2)",
        params![key, v.to_string()],
    )?;
    Ok(())
}
