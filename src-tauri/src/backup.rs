use crate::db::*;
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};
const MAX_TOTAL: u64 = 1_073_741_824;
#[derive(Serialize, Deserialize)]
struct Manifest {
    format: String,
    version: u32,
    schema: u32,
    created_at: u64,
    files: BTreeMap<String, String>,
}
pub fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn validate_db(path: &Path) -> Result<i64> {
    let c =
        rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let v: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if !(1..=20).contains(&v) {
        return fail("Versión de datos incompatible");
    }
    let check: String = c.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    if check != "ok" {
        return fail("Base de datos dañada");
    }
    if c.prepare("PRAGMA foreign_key_check")?
        .query([])?
        .next()?
        .is_some()
    {
        return fail("Relaciones de datos dañadas");
    }
    for table in [
        "products",
        "suppliers",
        "sales",
        "sale_lines",
        "returns",
        "return_lines",
        "stock_movements",
        "cash_sessions",
        "cash_movements",
        "imports",
        "operations",
    ] {
        c.prepare(&format!("SELECT * FROM {table} LIMIT 0"))?;
    }
    if v >= 7 {
        c.prepare("SELECT stock_minimum FROM products LIMIT 0")?;
        let bad_stock_minimum: i64 = c.query_row(
            "SELECT COUNT(*) FROM products WHERE stock_minimum IS NOT NULL AND stock_minimum < 0",
            [],
            |r| r.get(0),
        )?;
        if bad_stock_minimum != 0 {
            return fail("Los mínimos de stock de la copia no son válidos");
        }
    }
    if v >= 8 {
        c.prepare("SELECT opened_by_user_id,closed_by_user_id FROM cash_sessions LIMIT 0")?;
        c.prepare("SELECT actor_user_id FROM cash_movements LIMIT 0")?;
    }
    if v >= 9 {
        c.prepare("SELECT id,request_key,supplier_id FROM supplier_receipts LIMIT 0")?;
        c.prepare("SELECT id,receipt_id,product_id,quantity FROM supplier_receipt_lines LIMIT 0")?;
        c.prepare("SELECT receipt_id,receipt_line_id FROM stock_movements LIMIT 0")?;
        let missing_movements: i64 = c.query_row(
            "SELECT COUNT(*) FROM supplier_receipt_lines l WHERE NOT EXISTS (SELECT 1 FROM stock_movements m WHERE m.receipt_line_id=l.id AND m.receipt_id=l.receipt_id AND m.product_id=l.product_id AND m.quantity=l.quantity AND m.kind='recepcion_proveedor')",
            [],
            |row| row.get(0),
        )?;
        let invalid_movements: i64 = c.query_row(
            "SELECT COUNT(*) FROM stock_movements m WHERE (m.receipt_id IS NULL)!=(m.receipt_line_id IS NULL) OR (m.kind='recepcion_proveedor')!=(m.receipt_id IS NOT NULL) OR (m.receipt_line_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM supplier_receipt_lines l WHERE l.id=m.receipt_line_id AND l.receipt_id=m.receipt_id AND l.product_id=m.product_id AND l.quantity=m.quantity))",
            [],
            |row| row.get(0),
        )?;
        if missing_movements != 0 || invalid_movements != 0 {
            return fail("Las recepciones de la copia no coinciden con el inventario");
        }
    }
    if v >= 10 {
        c.prepare("SELECT reference FROM supplier_receipts LIMIT 0")?;
    }
    if v >= 11 {
        c.prepare("SELECT actor_user_id FROM returns LIMIT 0")?;
        c.prepare("SELECT id,return_id,actor_user_id FROM return_reversals LIMIT 0")?;
        c.prepare("SELECT id,session_id,return_id,reversal_id,actor_user_id,amount FROM cash_compensations LIMIT 0")?;
        let invalid_compensations: i64 = c.query_row(
            "SELECT COUNT(*) FROM cash_compensations cc WHERE NOT EXISTS(SELECT 1 FROM cash_sessions cs WHERE cs.id=cc.session_id AND cs.closed_at IS NOT NULL) OR (cc.return_id IS NOT NULL AND NOT EXISTS(SELECT 1 FROM returns r JOIN sales s ON s.id=r.sale_id WHERE r.id=cc.return_id AND s.session_id=cc.session_id AND s.payment='efectivo') AND NOT EXISTS(SELECT 1 FROM cash_movements m WHERE m.session_id=cc.session_id AND m.reference=cc.return_id AND m.kind='devolución')) OR (cc.reversal_id IS NOT NULL AND NOT EXISTS(SELECT 1 FROM return_reversals rr JOIN returns r ON r.id=rr.return_id JOIN sales s ON s.id=r.sale_id WHERE rr.id=cc.reversal_id AND s.session_id=cc.session_id AND s.payment='efectivo') AND NOT EXISTS(SELECT 1 FROM return_reversals rr JOIN cash_movements m ON m.reference=rr.return_id AND m.kind='devolución' WHERE rr.id=cc.reversal_id AND m.session_id=cc.session_id))",
            [],
            |r| r.get(0),
        )?;
        if invalid_compensations != 0 {
            return fail("Las compensaciones de caja de la copia no son válidas");
        }
    }
    if v >= 6 {
        c.prepare("SELECT id,username,role,password_hash,active FROM users LIMIT 0")?;
        let bad_users: i64 = c.query_row(
            "SELECT COUNT(*) FROM users WHERE id IS NULL OR trim(id)='' OR username IS NULL OR trim(username)='' OR password_hash IS NULL OR trim(password_hash)='' OR role IS NULL OR role NOT IN ('Admin','Empleado') OR active IS NULL OR active NOT IN (0,1)",
            [],
            |r| r.get(0),
        )?;
        if bad_users != 0 {
            return fail("Las cuentas de la copia no son válidas");
        }
        let no_admin: i64 = c.query_row(
            "SELECT EXISTS(SELECT 1 FROM users) AND NOT EXISTS(SELECT 1 FROM users WHERE role='Admin' AND active=1)",
            [],
            |r| r.get(0),
        )?;
        if no_admin != 0 {
            return fail("La copia contiene cuentas, pero ningún Admin activo");
        }
    }
    if v >= 13 {
        c.prepare("SELECT deleted_at FROM users LIMIT 0")?;
    }
    if v >= 14 {
        c.prepare("SELECT recovery_code_hash FROM users LIMIT 0")?;
        let invalid_recovery_hashes: i64 = c.query_row(
            "SELECT COUNT(*) FROM users WHERE recovery_code_hash IS NOT NULL AND (role!='Admin' OR length(trim(recovery_code_hash))=0)",
            [],
            |r| r.get(0),
        )?;
        if invalid_recovery_hashes != 0 {
            return fail("Los hashes de recuperación de la copia no son válidos");
        }
    }
    if v >= 15 {
        c.prepare("SELECT id,request_key,customer_name,customer_surname,customer_address,customer_phone,delivery_date,delivery_slot,payment_method,delivery_status,payment_status,total,created_at,created_by_user_id,delivered_at,delivered_by_user_id,paid_at,paid_by_user_id,sale_id,cancelled_at,cancelled_by_user_id FROM deliveries LIMIT 0")?;
        c.prepare("SELECT id,delivery_id,product_id,description,code,unit,price_mode,price,cost,quantity,total FROM delivery_lines LIMIT 0")?;
        let invalid_deliveries: i64 = c.query_row(
            "SELECT COUNT(*) FROM deliveries d WHERE NOT EXISTS (SELECT 1 FROM delivery_lines l WHERE l.delivery_id=d.id) OR d.total != (SELECT SUM(l.total) FROM delivery_lines l WHERE l.delivery_id=d.id) OR (d.payment_status='cobrado' AND NOT EXISTS (SELECT 1 FROM sales s WHERE s.id=d.sale_id AND s.total=d.total AND s.payment=d.payment_method))",
            [],
            |r| r.get(0),
        )?;
        if invalid_deliveries != 0 {
            return fail("Los envíos de la copia no son consistentes");
        }
    }
    if v >= 16 {
        c.prepare("SELECT cancel_reason FROM deliveries LIMIT 0")?;
        let invalid_reasons: i64 = c.query_row(
            "SELECT COUNT(*) FROM deliveries WHERE cancel_reason IS NOT NULL AND (delivery_status!='cancelado' OR length(trim(cancel_reason))=0)",
            [], |r| r.get(0),
        )?;
        if invalid_reasons != 0 {
            return fail("Los motivos de cancelación de la copia no son válidos");
        }
    }
    if v >= 17 {
        c.prepare("SELECT id,event_type,request_key,content,status,attempts,created_at FROM notification_outbox LIMIT 0")?;
        let invalid_notifications: i64 = c.query_row(
            "SELECT COUNT(*) FROM notification_outbox WHERE length(trim(id))=0 OR length(trim(event_type))=0 OR length(trim(request_key))=0 OR length(trim(content))=0 OR status NOT IN ('pending','sent','failed') OR attempts<0",
            [],
            |r| r.get(0),
        )?;
        if invalid_notifications != 0 {
            return fail("Los avisos de la copia no son válidos");
        }
    }
    if v >= 18 {
        c.prepare("SELECT next_attempt_at,lease_token,lease_until FROM notification_outbox LIMIT 0")?;
        let invalid_retries: i64 = c.query_row(
            "SELECT COUNT(*) FROM notification_outbox WHERE next_attempt_at<0 OR (lease_token IS NULL)!=(lease_until IS NULL) OR (lease_token IS NOT NULL AND (length(trim(lease_token))=0 OR lease_until<0 OR status!='pending'))",
            [], |r| r.get(0),
        )?;
        if invalid_retries != 0 {
            return fail("Los reintentos de avisos de la copia no son válidos");
        }
    }
    if v >= 19 {
        c.prepare("SELECT supplier_id FROM products LIMIT 0")?;
        let invalid_suppliers: i64 = c.query_row(
            "SELECT COUNT(*) FROM products p WHERE p.supplier_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM suppliers s WHERE s.id=p.supplier_id)",
            [],
            |r| r.get(0),
        )?;
        if invalid_suppliers != 0 {
            return fail("Los proveedores de productos de la copia no son válidos");
        }
    }
    let bad:i64=c.query_row("SELECT COUNT(*) FROM products p WHERE stock != COALESCE((SELECT SUM(quantity) FROM stock_movements WHERE product_id=p.id),0)",[],|r|r.get(0))?;
    if bad != 0 {
        return fail("El inventario de la copia no es consistente");
    }
    Ok(v)
}
fn validate_config(bytes: &[u8]) -> Result<()> {
    let v: Value = serde_json::from_slice(bytes)?;
    nonempty(&v, "shop_name")?;
    let currency = text(&v, "currency")?;
    if ![
        "", "EUR", "USD", "ARS", "CLP", "COP", "MXN", "PEN", "UYU", "BRL",
    ]
    .contains(&currency)
        || v["quantity_decimals"] != 3
    {
        return fail("Configuración portable incompatible");
    }
    quick_product_ids(&v)?;
    Ok(())
}
pub fn quick_product_ids(config: &Value) -> Result<Vec<String>> {
    let Some(value) = config.get("quick_product_ids") else { return Ok(vec![]); };
    let items = value.as_array().ok_or("La lista de productos frecuentes no es válida")?;
    if items.len() > 8 { return fail("Máximo ocho productos frecuentes"); }
    let mut ids = Vec::with_capacity(items.len());
    for item in items {
        let product_id = item.as_str().filter(|id| !id.is_empty() && id.len() <= 64)
            .ok_or("ID de producto frecuente inválido")?;
        if ids.iter().any(|id| id == product_id) { return fail("Producto frecuente duplicado"); }
        ids.push(product_id.to_owned());
    }
    Ok(ids)
}
fn safe_name(name: &str) -> bool {
    if name == "data.sqlite" || name == "config.json" {
        return true;
    }
    if let Some(n) = name.strip_prefix("attachments/") {
        return !n.is_empty()
            && n.len() < 240
            && !n.contains(['/', '\\', ':'])
            && !n.starts_with('.')
            && n.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    }
    false
}
pub fn unpack(path: &Path, dest: &Path) -> Result<()> {
    if fs::metadata(path)?.len() > MAX_TOTAL {
        return fail("El respaldo supera el límite de 1 GB");
    }
    let mut archive = ZipArchive::new(File::open(path)?)?;
    if archive.len() > 10_002 {
        return fail("Demasiados archivos en el respaldo");
    }
    let manifest: Manifest = {
        let mut entry = archive.by_name("manifest.json")?;
        if entry.size() > 2_000_000 {
            return fail("Manifiesto demasiado grande");
        }
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes)?;
        serde_json::from_slice(&bytes)?
    };
    if manifest.format != "DoggyApp.petbackup"
        || manifest.version != 1
        || !(1..=17).contains(&manifest.schema)
    {
        return fail("Respaldo incompatible con esta versión de DoggyApp");
    }
    if !manifest.files.contains_key("data.sqlite")
        || !manifest.files.contains_key("config.json")
        || archive.len() != manifest.files.len() + 1
    {
        return fail("Respaldo incompleto o con archivos inesperados");
    }
    fs::create_dir_all(dest.join("attachments"))?;
    let mut total = 0u64;
    let mut seen = std::collections::HashSet::new();
    for i in 0..archive.len() {
        let mut e = archive.by_index(i)?;
        let name = e.name().to_string();
        if !seen.insert(name.clone()) {
            return fail("Archivos duplicados en el respaldo");
        }
        if name == "manifest.json" {
            continue;
        }
        if !safe_name(&name)
            || e.is_dir()
            || e.unix_mode().is_some_and(|m| m & 0o170000 == 0o120000)
        {
            return fail("Ruta no permitida en el respaldo");
        }
        total = total.checked_add(e.size()).ok_or("Tamaño inválido")?;
        if total > MAX_TOTAL {
            return fail("Respaldo descomprimido demasiado grande");
        }
        let expected = manifest.files.get(&name).ok_or("Archivo no declarado")?;
        let mut bytes = Vec::new();
        e.by_ref().take(MAX_TOTAL + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_TOTAL || hash(&bytes) != *expected {
            return fail("Respaldo corrupto: la verificación de archivos ha fallado");
        }
        if name == "config.json" {
            validate_config(&bytes)?;
        }
        let mut out = File::create(dest.join(&name))?;
        out.write_all(&bytes)?;
        out.sync_all()?;
    }
    let db_version = validate_db(&dest.join("data.sqlite"))?;
    if manifest.schema == 3 && db_version != 6 {
        return fail("El esquema de cuentas del respaldo es incompatible");
    }
    if manifest.schema == 4 && db_version != 7 {
        return fail("El esquema de mínimos de stock del respaldo es incompatible");
    }
    if manifest.schema == 5 && db_version != 8 {
        return fail("El esquema de actores de caja del respaldo es incompatible");
    }
    if manifest.schema == 6 && db_version != 9 {
        return fail("El esquema de recepciones del respaldo es incompatible");
    }
    if manifest.schema == 7 && db_version != 10 {
        return fail("El esquema de referencias de recepciones del respaldo es incompatible");
    }
    if manifest.schema == 8 && db_version != 11 {
        return fail("El esquema de reversiones del respaldo es incompatible");
    }
    if manifest.schema == 9 && db_version != 12 {
        return fail("El esquema de compensaciones del respaldo es incompatible");
    }
    if manifest.schema == 10 && db_version != 13 {
        return fail("El esquema de cuentas eliminadas del respaldo es incompatible");
    }
    if manifest.schema == 11 && db_version != 14 {
        return fail("El esquema de recuperación del respaldo es incompatible");
    }
    if manifest.schema == 12 && db_version != 15 {
        return fail("El esquema de envíos del respaldo es incompatible");
    }
    if manifest.schema == 13 && db_version != 16 {
        return fail("El esquema de cancelación de envíos del respaldo es incompatible");
    }
    if manifest.schema == 14 && db_version != 17 {
        return fail("El esquema de avisos del respaldo es incompatible");
    }
    if manifest.schema == 15 && db_version != 18 {
        return fail("El esquema de reintentos de avisos del respaldo es incompatible");
    }
    if manifest.schema == 16 && db_version != 19 {
        return fail("El esquema de proveedores de productos del respaldo es incompatible");
    }
    if manifest.schema == 17 && db_version != 20 {
        return fail("El esquema de limpieza de productos importados del respaldo es incompatible");
    }
    Ok(())
}
impl Store {
    pub fn backup(&self, dest: &Path, record: bool) -> Result<PathBuf> {
        self.backup_to_target(dest, record, None)
    }
    fn backup_to_target(&self, dest: &Path, record: bool, name: Option<&str>) -> Result<PathBuf> {
        if !dest.is_dir() {
            return fail("El destino de las copias no está disponible. Conecta el disco o selecciona otra carpeta.");
        }
        let active = self.active()?;
        let target = dest.join(name.map(str::to_owned).unwrap_or_else(|| format!("DoggyApp-{}-{}.petbackup", now(), id())));
        if target.exists() {
            return fail("Ya existe una copia con ese nombre");
        }
        let stage = self.root.join(format!("backup-stage-{}", id()));
        fs::create_dir_all(&stage)?;
        let partial = target.with_extension("partial");
        let result = (|| -> Result<PathBuf> {
            let source = self.conn()?;
            let mut target_db = connect(&stage.join("data.sqlite"))?;
            {
                let backup = rusqlite::backup::Backup::new(&source, &mut target_db)?;
                backup.run_to_completion(100, std::time::Duration::from_millis(5), None)?;
            }
            drop(target_db);
            validate_db(&stage.join("data.sqlite"))?;
            let mut files = BTreeMap::<String, Vec<u8>>::new();
            files.insert("data.sqlite".into(), fs::read(stage.join("data.sqlite"))?);
            let config = fs::read(active.join("config.json"))?;
            validate_config(&config)?;
            files.insert("config.json".into(), config);
            for entry in fs::read_dir(active.join("attachments"))? {
                let e = entry?;
                let name = format!("attachments/{}", e.file_name().to_string_lossy());
                if !e.file_type()?.is_file() || !safe_name(&name) {
                    return fail("Adjunto con nombre o tipo no admitido");
                }
                files.insert(name, fs::read(e.path())?);
            }
            if files.values().map(|v| v.len() as u64).sum::<u64>() > MAX_TOTAL {
                return fail("Los datos superan el límite de respaldo de 1 GB");
            }
            let manifest = Manifest {
                format: "DoggyApp.petbackup".into(),
                version: 1,
                schema: 17,
                created_at: now(),
                files: files.iter().map(|(n, b)| (n.clone(), hash(b))).collect(),
            };
            let f = File::create(&partial)?;
            let mut z = ZipWriter::new(f);
            let opts =
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            z.start_file("manifest.json", opts)?;
            z.write_all(&serde_json::to_vec(&manifest)?)?;
            for (n, b) in files {
                z.start_file(n, opts)?;
                z.write_all(&b)?;
            }
            let f = z.finish()?;
            f.sync_all()?;
            drop(f);
            unpack(&partial, &stage.join("verify"))?;
            fs::rename(&partial, &target)?;
            if record {
                self.set_device(
                    "last_backup",
                    &json!({"time":now(),"path":target}).to_string(),
                )?;
                self.set_device("backup_error", "")?;
            }
            Ok(target.clone())
        })();
        let _ = fs::remove_dir_all(&stage);
        if result.is_err() {
            let _ = fs::remove_file(&partial);
        }
        result
    }
    fn backup_afternoon(&self, dest: &Path, session_id: &str) -> Result<PathBuf> {
        let generation = self.active()?;
        let key = format!("{}:{session_id}", generation.file_name().ok_or("Generación inválida")?.to_string_lossy());
        let name = format!("DoggyApp-afternoon-{}.petbackup", hash(key.as_bytes()));
        let target = dest.join(&name);
        if !target.exists() {
            return self.backup_to_target(dest, true, Some(&name));
        }
        // A previous run may have finished the verified file before saving the marker.
        let stage = self.root.join(format!("backup-verify-{}", id()));
        let result = (|| -> Result<PathBuf> {
            unpack(&target, &stage)?;
            let archived = connect(&stage.join("data.sqlite"))?;
            let closed: i64 = archived.query_row(
                "SELECT COUNT(*) FROM cash_sessions WHERE id=?1 AND shift='tarde' AND closed_at IS NOT NULL",
                [session_id],
                |row| row.get(0),
            )?;
            if closed != 1 {
                return fail("La copia existente no corresponde al cierre de tarde");
            }
            self.set_device("last_backup", &json!({"time":now(),"path":target}).to_string())?;
            self.set_device("backup_error", "")?;
            Ok(target.clone())
        })();
        let _ = fs::remove_dir_all(stage);
        result
    }
    pub fn restore(&self, path: &Path, confirmed: bool) -> Result<Value> {
        if !confirmed {
            return fail("Confirma explícitamente la sustitución de los datos actuales");
        }
        let name = id();
        let next = self.root.join("generations").join(&name);
        let result = (|| -> Result<Value> {
            unpack(path, &next)?;
            let mut upgraded = connect(&next.join("data.sqlite"))?;
            migrate(&mut upgraded)?;
            // Restored pending events are historical. Keep their content, but
            // move them to the terminal failed state so a future sender that
            // reads only pending rows cannot resend them. Attempts stay intact.
            let suppressed_notifications = upgraded.execute(
                "UPDATE notification_outbox SET status='failed',lease_token=NULL,lease_until=NULL WHERE status='pending'",
                [],
            )?;
            drop(upgraded);
            validate_db(&next.join("data.sqlite"))?;
            let recovery = self.root.join("recovery");
            fs::create_dir_all(&recovery)?;
            let safety = self.backup(&recovery, false)?;
            let old = self.active()?;
            let mut c = self.control()?;
            let t = c.transaction()?;
            t.execute("UPDATE state SET generation=?1 WHERE id=1", [name])?;
            t.execute(
                "DELETE FROM device WHERE key IN ('last_backup','backup_error')",
                [],
            )?;
            t.commit()?;
            Ok(json!({"ok":true,"previous_data":old,"safety_backup":safety,"suppressed_notifications":suppressed_notifications}))
        })();
        if result.is_err() {
            let _ = fs::remove_dir_all(next);
        }
        result
    }
    pub fn automatic_backup(&self) -> Result<()> {
        let mode = self.backup_mode()?;
        if mode == "disabled" {
            return Ok(());
        }
        let Some(dest) = self.device("backup_destination")? else {
            return Ok(());
        };
        if mode == "every_24_hours" {
            let last = self
                .device("last_backup")?
                .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                .and_then(|v| v["time"].as_u64())
                .unwrap_or(0);
            if now().saturating_sub(last) >= 86400 {
                if let Err(e) = self.backup(Path::new(&dest), true) {
                    self.set_device("backup_error", &e.to_string())?;
                }
            }
        } else {
            while let Some(session_id) = self.pending_afternoon_backup()? {
                let result = self.backup_afternoon(Path::new(&dest), &session_id)
                    .and_then(|_| self.mark_afternoon_backup_complete(&session_id));
                if let Err(e) = result {
                    self.set_device("backup_error", &e.to_string())?;
                    break;
                }
            }
        }
        Ok(())
    }
    /// The cash session ID is committed with closed_at; no post-close write is needed.
    /// The device marker is advanced only after a future backup succeeds.
    pub fn pending_afternoon_backup(&self) -> Result<Option<String>> {
        if self.backup_mode()? != "after_evening_shift" {
            return Ok(None);
        }
        let last = self.device("last_afternoon_backup_session_id")?;
        Ok(self.conn()?.query_row(
            "SELECT id FROM cash_sessions WHERE shift='tarde' AND closed_at IS NOT NULL \
             AND rowid > COALESCE((SELECT rowid FROM cash_sessions WHERE id=?1 AND shift='tarde' AND closed_at IS NOT NULL),0) \
             ORDER BY rowid LIMIT 1",
            [last.as_deref()],
            |row| row.get(0),
        ).optional()?)
    }
    pub fn afternoon_backup_status(&self) -> Result<Value> {
        let latest: Option<(String, String)> = self.conn()?.query_row(
            "SELECT id,business_date FROM cash_sessions WHERE shift='tarde' AND closed_at IS NOT NULL ORDER BY rowid DESC LIMIT 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        ).optional()?;
        let Some((session_id, business_date)) = latest else {
            return Ok(Value::Null);
        };
        let backed_up = self.device("last_afternoon_backup_session_id")?.as_deref() == Some(session_id.as_str());
        Ok(json!({"session_id":session_id,"business_date":business_date,"backed_up":backed_up}))
    }
    /// Call only after a successful automatic backup of this pending close.
    pub fn mark_afternoon_backup_complete(&self, session_id: &str) -> Result<()> {
        if self.pending_afternoon_backup()?.as_deref() != Some(session_id) {
            return fail("El cierre de tarde ya no está pendiente de copia");
        }
        self.set_device("last_afternoon_backup_session_id", session_id)
    }
    pub fn attach(&self, path: &Path) -> Result<Value> {
        if !path.is_file() || fs::metadata(path)?.len() > 25_000_000 {
            return fail("Elige un archivo de hasta 25 MB");
        }
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .filter(|s| s.len() < 10 && s.bytes().all(|b| b.is_ascii_alphanumeric()))
            .unwrap_or("bin");
        let name = format!("{}.{}", id(), ext);
        let dest = self.active()?.join("attachments").join(&name);
        fs::copy(path, &dest)?;
        fs::OpenOptions::new().write(true).open(dest)?.sync_all()?;
        Ok(json!({"name":name}))
    }
    pub fn save_config(&self, v: &Value) -> Result<Value> {
        let dir = self.active()?;
        let old: Value = serde_json::from_slice(&fs::read(dir.join("config.json"))?)?;
        let mut next = old.clone();
        for key in ["shop_name", "currency", "quantity_decimals"] {
            next[key] = v[key].clone();
        }
        validate_config(&serde_json::to_vec(&next)?)?;
        if old["currency"] != v["currency"] {
            let used: i64 = self.conn()?.query_row(
                "SELECT (SELECT COUNT(*) FROM sales)+(SELECT COUNT(*) FROM cash_sessions)",
                [],
                |r| r.get(0),
            )?;
            if used > 0 {
                return fail(
                    "La moneda no se puede cambiar después de abrir caja o registrar ventas",
                );
            }
        }
        let tmp = dir.join("config.tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(&next)?)?;
        fs::OpenOptions::new().write(true).open(&tmp)?.sync_all()?;
        // Replace via SQLite-backed generation is unnecessary for settings; retain recoverable previous copy.
        fs::copy(dir.join("config.json"), dir.join("config.previous.json"))?;
        fs::rename(&tmp, dir.join("config.json"))?;
        Ok(json!({"ok":true}))
    }
    pub fn save_quick_products(&self, v: &Value) -> Result<Value> {
        let fields = v.as_object().ok_or("Lista de productos frecuentes inválida")?;
        if !fields.contains_key("quick_product_ids") || fields.keys().any(|key| key != "quick_product_ids" && key != "request_key") {
            return fail("Solo se admiten IDs de productos frecuentes");
        }
        let ids = quick_product_ids(v)?;
        let c = self.conn()?;
        for product_id in &ids {
            let active: i64 = c.query_row(
                "SELECT COUNT(*) FROM products WHERE id=?1 AND active=1", [product_id], |r| r.get(0)
            )?;
            if active != 1 { return fail("Producto frecuente inexistente o inactivo"); }
        }
        let dir = self.active()?;
        let mut config: Value = serde_json::from_slice(&fs::read(dir.join("config.json"))?)?;
        config["quick_product_ids"] = json!(ids);
        let tmp = dir.join("config.tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(&config)?)?;
        fs::OpenOptions::new().write(true).open(&tmp)?.sync_all()?;
        fs::copy(dir.join("config.json"), dir.join("config.previous.json"))?;
        fs::rename(&tmp, dir.join("config.json"))?;
        Ok(json!({"quick_product_ids":ids}))
    }
}
