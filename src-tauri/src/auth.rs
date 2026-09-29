//! Authentication and permissions for operations dispatched by Runtime::execute.

use crate::db::{fail, id, text, Result, Store};
use ring::{
    digest::{digest, SHA256},
    pbkdf2,
    rand::{SecureRandom, SystemRandom},
};
use rusqlite::{params, OptionalExtension, TransactionBehavior};
use serde_json::{json, Value};
use std::num::NonZeroU32;

const PASSWORD_ITERATIONS: u32 = 600_000;
const INVALID_CREDENTIALS: &str = "Credenciales inválidas";

#[derive(Debug)]
pub struct SessionUser {
    pub id: String,
    pub username: String,
    pub role: Role,
}

impl SessionUser {
    pub fn public_json(&self) -> Value {
        json!({"id":self.id,"username":self.username,"role":self.role.as_str()})
    }
}

pub fn needs_bootstrap(store: &Store) -> Result<bool> {
    let count: i64 = store
        .conn()?
        .query_row("SELECT COUNT(*) FROM users", [], |row| row.get(0))?;
    Ok(count == 0)
}

fn decode_hex(value: &str, expected_bytes: usize) -> Option<Vec<u8>> {
    if value.len() != expected_bytes * 2 {
        return None;
    }
    value
        .as_bytes()
        .chunks_exact(2)
        .map(|pair| {
            let digits = std::str::from_utf8(pair).ok()?;
            u8::from_str_radix(digits, 16).ok()
        })
        .collect()
}

fn verify_password(password: &str, stored: &str) -> bool {
    let parts: Vec<&str> = stored.split('$').collect();
    if parts.len() != 4
        || parts[0] != "pbkdf2-sha256"
        || parts[1] != PASSWORD_ITERATIONS.to_string()
    {
        return false;
    }
    let (Some(salt), Some(derived)) = (decode_hex(parts[2], 16), decode_hex(parts[3], 32)) else {
        return false;
    };
    pbkdf2::verify(
        pbkdf2::PBKDF2_HMAC_SHA256,
        NonZeroU32::new(PASSWORD_ITERATIONS).unwrap(),
        &salt,
        password.as_bytes(),
        &derived,
    )
    .is_ok()
}

fn valid_username(username: &str) -> bool {
    (3..=64).contains(&username.len())
        && username
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn validate_new_password(password: &str) -> Result<()> {
    if password.chars().count() < 8 || password.len() > 1024 || password.trim().is_empty() {
        return fail("La contraseña debe tener al menos 8 caracteres y como máximo 1024 bytes");
    }
    Ok(())
}

fn password_hash(password: &str) -> Result<String> {
    validate_new_password(password)?;
    let mut salt = [0u8; 16];
    SystemRandom::new()
        .fill(&mut salt)
        .map_err(|_| "No se pudo generar la sal de la contraseña")?;
    let mut derived = [0u8; 32];
    pbkdf2::derive(
        pbkdf2::PBKDF2_HMAC_SHA256,
        NonZeroU32::new(PASSWORD_ITERATIONS).unwrap(),
        &salt,
        password.as_bytes(),
        &mut derived,
    );
    let hex = |bytes: &[u8]| -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() };
    Ok(format!(
        "pbkdf2-sha256${PASSWORD_ITERATIONS}${}${}",
        hex(&salt),
        hex(&derived)
    ))
}

pub fn login(store: &Store, payload: &Value) -> Result<SessionUser> {
    let username = text(payload, "username")?.trim();
    let password = text(payload, "password")?;
    if username.is_empty() || username.len() > 64 || password.is_empty() || password.len() > 1024 {
        return fail(INVALID_CREDENTIALS);
    }
    let found: Option<(String, String, String, String, i64)> = store
        .conn()?
        .query_row(
            "SELECT id,username,role,password_hash,active FROM users WHERE username=?1 AND deleted_at IS NULL",
            [username],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .optional()?;
    let Some((id, username, role, hash, active)) = found else {
        return fail(INVALID_CREDENTIALS);
    };
    if active != 1 || !verify_password(password, &hash) {
        return fail(INVALID_CREDENTIALS);
    }
    let role = Role::from_db(&role).ok_or(INVALID_CREDENTIALS)?;
    Ok(SessionUser { id, username, role })
}

pub fn active_user(store: &Store, id: &str) -> Result<Option<SessionUser>> {
    let found: Option<(String, String, i64)> = store
        .conn()?
        .query_row(
            "SELECT username,role,active FROM users WHERE id=?1 AND deleted_at IS NULL",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let Some((username, role, 1)) = found else {
        return Ok(None);
    };
    let Some(role) = Role::from_db(&role) else {
        return Ok(None);
    };
    Ok(Some(SessionUser {
        id: id.to_owned(),
        username,
        role,
    }))
}

/// Initial enrollment only: no role may invoke this as an ordinary permission.
/// Runtime::execute accepts {"username": string, "password": string} and returns
/// only {"id": UUID, "username": string, "role": "Admin"}.
pub fn bootstrap_admin(store: &Store, payload: &Value) -> Result<Value> {
    let username = text(payload, "username")?.trim();
    if !valid_username(username) {
        return fail("El nombre de acceso debe tener entre 3 y 64 caracteres: letras, números, punto, guion o guion bajo");
    }
    let password = text(payload, "password")?;
    validate_new_password(password)?;

    let mut connection = store.conn()?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let existing: i64 =
        transaction.query_row("SELECT COUNT(*) FROM users", [], |row| row.get(0))?;
    if existing != 0 {
        return fail("El primer administrador ya no se puede crear: existen usuarios");
    }

    let password_hash = password_hash(password)?;
    let user_id = id();
    transaction.execute(
        "INSERT INTO users(id,username,role,password_hash,active) VALUES(?1,?2,'Admin',?3,1)",
        params![user_id, username, password_hash],
    )?;
    transaction.commit()?;
    Ok(json!({"id":user_id,"username":username,"role":"Admin"}))
}

pub fn list_users(store: &Store) -> Result<Value> {
    let c = store.conn()?;
    let mut stmt = c.prepare("SELECT id,username,role,active,deleted_at FROM users ORDER BY username COLLATE NOCASE")?;
    let users = stmt
        .query_map([], |row| {
            Ok(json!({
                "id": row.get::<_, String>(0)?,
                "username": row.get::<_, String>(1)?,
                "role": row.get::<_, String>(2)?,
                "active": row.get::<_, i64>(3)? == 1,
                "deleted_at": row.get::<_, Option<String>>(4)?,
            }))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(json!({"users":users}))
}

pub fn create_employee(store: &Store, payload: &Value) -> Result<Value> {
    if payload.get("role").is_some() || payload.get("active").is_some() {
        return fail("El rol y el estado no se pueden elegir al crear usuarios");
    }
    let username = text(payload, "username")?.trim();
    if !valid_username(username) {
        return fail("El nombre de acceso debe tener entre 3 y 64 caracteres: letras, números, punto, guion o guion bajo");
    }
    let hash = password_hash(text(payload, "password")?)?;
    let user_id = id();
    let mut c = store.conn()?;
    let t = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
    t.execute(
        "INSERT INTO users(id,username,role,password_hash,active) VALUES(?1,?2,'Empleado',?3,1)",
        params![user_id, username, hash],
    )?;
    t.commit()?;
    Ok(json!({"id":user_id,"username":username,"role":"Empleado","active":true}))
}

pub fn deactivate_employee(store: &Store, payload: &Value) -> Result<Value> {
    let user_id = text(payload, "user_id")?;
    let mut c = store.conn()?;
    let t = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let changed = t.execute(
        "UPDATE users SET active=0 WHERE id=?1 AND role='Empleado' AND active=1 AND deleted_at IS NULL",
        [user_id],
    )?;
    if changed != 1 {
        return fail("No existe un Empleado activo con ese ID");
    }
    t.commit()?;
    Ok(json!({"id":user_id,"active":false}))
}

fn employee_target(payload: &Value) -> Result<&str> {
    if !payload
        .as_object()
        .is_some_and(|fields| fields.len() == 1 && fields.contains_key("user_id"))
    {
        return fail("Indica únicamente el ID del Empleado");
    }
    text(payload, "user_id")
}

pub fn reactivate_employee(store: &Store, payload: &Value) -> Result<Value> {
    let user_id = employee_target(payload)?;
    let mut c = store.conn()?;
    let t = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let changed = t.execute(
        "UPDATE users SET active=1 WHERE id=?1 AND role='Empleado' AND active=0 AND deleted_at IS NULL",
        [user_id],
    )?;
    if changed != 1 {
        return fail("No existe un Empleado inactivo y recuperable con ese ID");
    }
    t.commit()?;
    Ok(json!({"id":user_id,"active":true}))
}

pub fn delete_employee(store: &Store, payload: &Value) -> Result<Value> {
    let user_id = employee_target(payload)?;
    let invalid_hash = format!("deleted${}", id());
    let mut c = store.conn()?;
    let t = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let changed = t.execute(
        "UPDATE users SET active=0,deleted_at=CURRENT_TIMESTAMP,password_hash=?1 WHERE id=?2 AND role='Empleado' AND deleted_at IS NULL",
        params![invalid_hash, user_id],
    )?;
    if changed != 1 {
        return fail("No existe un Empleado recuperable con ese ID");
    }
    let deleted_at: String = t.query_row(
        "SELECT deleted_at FROM users WHERE id=?1",
        [user_id],
        |row| row.get(0),
    )?;
    t.commit()?;
    Ok(json!({"id":user_id,"active":false,"deleted_at":deleted_at}))
}

pub fn set_employee_password(store: &Store, payload: &Value) -> Result<Value> {
    let user_id = text(payload, "user_id")?;
    let hash = password_hash(text(payload, "password")?)?;
    let mut c = store.conn()?;
    let t = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let changed = t.execute(
        "UPDATE users SET password_hash=?1 WHERE id=?2 AND role='Empleado' AND active=1 AND deleted_at IS NULL",
        params![hash, user_id],
    )?;
    if changed != 1 {
        return fail("No existe un Empleado activo con ese ID");
    }
    t.commit()?;
    Ok(json!({"id":user_id,"ok":true}))
}

pub fn change_own_admin_password(store: &Store, actor_user_id: &str, payload: &Value) -> Result<Value> {
    if !payload.as_object().is_some_and(|fields| {
        fields.len() == 2
            && fields.contains_key("current_password")
            && fields.contains_key("new_password")
    }) {
        return fail("Indica únicamente la contraseña actual y la nueva");
    }
    let current_password = text(payload, "current_password")?;
    let new_password = text(payload, "new_password")?;
    if current_password.is_empty() || current_password.len() > 1024 {
        return fail(INVALID_CREDENTIALS);
    }
    validate_new_password(new_password)?;

    let mut c = store.conn()?;
    let t = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let stored: Option<String> = t.query_row(
        "SELECT password_hash FROM users WHERE id=?1 AND role='Admin' AND active=1 AND deleted_at IS NULL",
        [actor_user_id],
        |row| row.get(0),
    ).optional()?;
    let Some(stored) = stored else {
        return fail("Operación no permitida");
    };
    if !verify_password(current_password, &stored) {
        return fail(INVALID_CREDENTIALS);
    }
    let new_hash = password_hash(new_password)?;
    let changed = t.execute(
        "UPDATE users SET password_hash=?1 WHERE id=?2 AND role='Admin' AND active=1 AND deleted_at IS NULL",
        params![new_hash, actor_user_id],
    )?;
    if changed != 1 {
        return fail("Operación no permitida");
    }
    t.commit()?;
    Ok(json!({"ok":true}))
}

pub fn admin_recovery_status(store: &Store, actor_user_id: &str, payload: &Value) -> Result<Value> {
    if !payload.as_object().is_some_and(|fields| fields.is_empty()) {
        return fail("La consulta de recuperación no acepta parámetros");
    }
    let configured: Option<i64> = store.conn()?.query_row(
        "SELECT recovery_code_hash IS NOT NULL FROM users WHERE id=?1 AND role='Admin' AND active=1 AND deleted_at IS NULL",
        [actor_user_id],
        |row| row.get(0),
    ).optional()?;
    let Some(configured) = configured else {
        return fail("Operación no permitida");
    };
    Ok(json!({"configured":configured == 1}))
}

pub fn admin_recovery_enroll(store: &Store, actor_user_id: &str, payload: &Value) -> Result<Value> {
    if !payload.as_object().is_some_and(|fields| {
        fields.len() == 1 && fields.contains_key("current_password")
    }) {
        return fail("Indica únicamente la contraseña actual");
    }
    let current_password = text(payload, "current_password")?;
    if current_password.is_empty() || current_password.len() > 1024 {
        return fail(INVALID_CREDENTIALS);
    }

    let mut c = store.conn()?;
    let t = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let stored: Option<String> = t.query_row(
        "SELECT password_hash FROM users WHERE id=?1 AND role='Admin' AND active=1 AND deleted_at IS NULL",
        [actor_user_id],
        |row| row.get(0),
    ).optional()?;
    let Some(stored) = stored else {
        return fail("Operación no permitida");
    };
    if !verify_password(current_password, &stored) {
        return fail(INVALID_CREDENTIALS);
    }

    let mut random = [0u8; 32];
    SystemRandom::new()
        .fill(&mut random)
        .map_err(|_| "No se pudo generar el código de recuperación")?;
    let recovery_code: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
    let recovery_hash: String = digest(&SHA256, recovery_code.as_bytes())
        .as_ref().iter().map(|byte| format!("{byte:02x}")).collect();
    t.execute(
        "UPDATE users SET recovery_code_hash=?1 WHERE id=?2 AND role='Admin' AND active=1 AND deleted_at IS NULL",
        params![recovery_hash, actor_user_id],
    )?;
    t.commit()?;
    Ok(json!({"recovery_code":recovery_code}))
}

pub fn auth_recovery_reset(store: &Store, payload: &Value) -> Result<Value> {
    if !payload.as_object().is_some_and(|fields| {
        fields.len() == 3
            && fields.contains_key("username")
            && fields.contains_key("recovery_code")
            && fields.contains_key("new_password")
    }) {
        return fail(INVALID_CREDENTIALS);
    }
    let username = text(payload, "username")?.trim();
    let recovery_code = text(payload, "recovery_code")?;
    let new_password = text(payload, "new_password")?;
    if username.is_empty() || username.len() > 64 || recovery_code.len() != 64 {
        return fail(INVALID_CREDENTIALS);
    }

    let mut c = store.conn()?;
    let t = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let account: Option<(String, String)> = t.query_row(
        "SELECT id,recovery_code_hash FROM users WHERE username=?1 AND role='Admin' AND active=1 AND deleted_at IS NULL AND recovery_code_hash IS NOT NULL",
        [username],
        |row| Ok((row.get(0)?, row.get(1)?)),
    ).optional()?;
    let Some((user_id, stored_hash)) = account else {
        return fail(INVALID_CREDENTIALS);
    };
    let Some(expected_hash) = decode_hex(&stored_hash, 32) else {
        return fail(INVALID_CREDENTIALS);
    };
    let candidate_hash = digest(&SHA256, recovery_code.as_bytes());
    let mut mismatch = 0u8;
    for (candidate, expected) in candidate_hash.as_ref().iter().zip(expected_hash.iter()) {
        mismatch |= candidate ^ expected;
    }
    if mismatch != 0 {
        return fail(INVALID_CREDENTIALS);
    }

    let new_hash = password_hash(new_password)?;
    let changed = t.execute(
        "UPDATE users SET password_hash=?1,recovery_code_hash=NULL WHERE id=?2 AND role='Admin' AND active=1 AND deleted_at IS NULL AND recovery_code_hash=?3",
        params![new_hash, user_id, stored_hash],
    )?;
    if changed != 1 {
        return fail(INVALID_CREDENTIALS);
    }
    t.commit()?;
    Ok(json!({"ok":true}))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role {
    Admin,
    Empleado,
}

impl Role {
    fn from_db(value: &str) -> Option<Self> {
        match value {
            "Admin" => Some(Self::Admin),
            "Empleado" => Some(Self::Empleado),
            _ => None,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Admin => "Admin",
            Self::Empleado => "Empleado",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PermissionRule {
    pub kind: &'static str,
    pub admin: bool,
    pub empleado: bool,
}

pub const PERMISSION_MATRIX: &[PermissionRule] = &[
    PermissionRule {
        kind: "snapshot",
        admin: true,
        empleado: true,
    },
    PermissionRule {
        kind: "stock_history_report",
        admin: true,
        empleado: false,
    },
    PermissionRule {
        kind: "sales_print_report",
        admin: true,
        empleado: false,
    },
    PermissionRule {
        kind: "sales_history",
        admin: true,
        empleado: true,
    },
    PermissionRule {
        kind: "statistics",
        admin: true,
        empleado: false,
    },
    PermissionRule {
        kind: "product_statistics",
        admin: true,
        empleado: false,
    },
    PermissionRule {
        kind: "print_report",
        admin: true,
        empleado: false,
    },
    PermissionRule {
        kind: "csv_export_save",
        admin: true,
        empleado: false,
    },
    PermissionRule {
        kind: "user_list",
        admin: true,
        empleado: false,
    },
    PermissionRule {
        kind: "user_create_employee",
        admin: true,
        empleado: false,
    },
    PermissionRule {
        kind: "user_deactivate_employee",
        admin: true,
        empleado: false,
    },
    PermissionRule {
        kind: "user_reactivate_employee",
        admin: true,
        empleado: false,
    },
    PermissionRule {
        kind: "user_delete_employee",
        admin: true,
        empleado: false,
    },
    PermissionRule {
        kind: "user_set_employee_password",
        admin: true,
        empleado: false,
    },
    PermissionRule {
        kind: "admin_change_own_password",
        admin: true,
        empleado: false,
    },
    PermissionRule {
        kind: "admin_recovery_status",
        admin: true,
        empleado: false,
    },
    PermissionRule {
        kind: "admin_recovery_enroll",
        admin: true,
        empleado: false,
    },
    PermissionRule {
        kind: "telegram_status",
        admin: true,
        empleado: false,
    },
    PermissionRule {
        kind: "telegram_settings_set",
        admin: true,
        empleado: false,
    },
    PermissionRule { kind: "telegram_link_start", admin: true, empleado: false },
    PermissionRule { kind: "telegram_link_check", admin: true, empleado: false },
    PermissionRule { kind: "telegram_test_send", admin: true, empleado: false },
    PermissionRule {
        kind: "product_save",
        admin: true,
        empleado: false,
    },
    PermissionRule { kind: "product_percentage_preview", admin: true, empleado: false },
    PermissionRule { kind: "product_percentage_confirm", admin: true, empleado: false },
    PermissionRule { kind: "product_percentage_batch_preview", admin: true, empleado: false },
    PermissionRule { kind: "product_percentage_batch_confirm", admin: true, empleado: false },
    PermissionRule { kind: "product_delete_preview", admin: true, empleado: false },
    PermissionRule { kind: "product_delete_confirm", admin: true, empleado: false },
    PermissionRule {
        kind: "stock_adjust",
        admin: true,
        empleado: false,
    },
    PermissionRule {
        kind: "supplier_save",
        admin: true,
        empleado: false,
    },
    PermissionRule {
        kind: "supplier_receive",
        admin: true,
        empleado: true,
    },
    PermissionRule {
        kind: "sale",
        admin: true,
        empleado: true,
    },
    PermissionRule {
        kind: "delivery_create",
        admin: true,
        empleado: true,
    },
    PermissionRule {
        kind: "delivery_list",
        admin: true,
        empleado: true,
    },
    PermissionRule {
        kind: "delivery_mark_done",
        admin: true,
        empleado: true,
    },
    PermissionRule {
        kind: "delivery_cancel",
        admin: true,
        empleado: true,
    },
    PermissionRule {
        kind: "delivery_confirm_payment",
        admin: true,
        empleado: true,
    },
    PermissionRule {
        kind: "return",
        admin: true,
        empleado: true,
    },
    PermissionRule {
        kind: "return_undo",
        admin: true,
        empleado: true,
    },
    PermissionRule {
        kind: "cash_status",
        admin: true,
        empleado: true,
    },
    PermissionRule {
        kind: "cash_open",
        admin: true,
        empleado: true,
    },
    PermissionRule {
        kind: "cash_move",
        admin: true,
        empleado: true,
    },
    PermissionRule {
        kind: "cash_close",
        admin: true,
        empleado: true,
    },
    PermissionRule {
        kind: "excel_sheets",
        admin: true,
        empleado: false,
    },
    PermissionRule {
        kind: "excel_preview",
        admin: true,
        empleado: false,
    },
    PermissionRule {
        kind: "excel_commit",
        admin: true,
        empleado: false,
    },
    PermissionRule {
        kind: "backup_destination",
        admin: true,
        empleado: false,
    },
    PermissionRule {
        kind: "backup_mode_set",
        admin: true,
        empleado: false,
    },
    PermissionRule {
        kind: "backup",
        admin: true,
        empleado: false,
    },
    PermissionRule {
        kind: "restore",
        admin: true,
        empleado: false,
    },
    PermissionRule {
        kind: "attach",
        admin: true,
        empleado: false,
    },
    PermissionRule {
        kind: "config",
        admin: true,
        empleado: false,
    },
    PermissionRule {
        kind: "quick_products_set",
        admin: true,
        empleado: false,
    },
    // These are handled before role checks; no role receives them as business permissions.
    PermissionRule {
        kind: "admin_bootstrap",
        admin: false,
        empleado: false,
    },
    PermissionRule {
        kind: "auth_status",
        admin: false,
        empleado: false,
    },
    PermissionRule {
        kind: "auth_login",
        admin: false,
        empleado: false,
    },
    PermissionRule {
        kind: "auth_logout",
        admin: false,
        empleado: false,
    },
    PermissionRule {
        kind: "auth_recovery_reset",
        admin: false,
        empleado: false,
    },
];

pub fn is_allowed(role: Role, kind: &str) -> bool {
    PERMISSION_MATRIX
        .iter()
        .find(|rule| rule.kind == kind)
        .is_some_and(|rule| match role {
            Role::Admin => rule.admin,
            Role::Empleado => rule.empleado,
        })
}

pub fn authorize_business(role: Role, kind: &str, payload: &Value) -> Result<()> {
    if !is_allowed(role, kind) {
        return fail("Operación no permitida");
    }
    // The choice of a special sale price remains reserved to Admin.
    if role == Role::Empleado
        && matches!(kind, "sale" | "delivery_create")
        && payload["lines"]
            .as_array()
            .is_some_and(|lines| lines.iter().any(|line| line["price_mode"] == "especial"))
    {
        return fail("El precio especial requiere autorización de Admin");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn permission_matrix_covers_every_runtime_kind_once() {
        let source = include_str!("app.rs");
        let arms = source
            .split_once("pub fn execute(")
            .expect("Runtime::execute must exist")
            .1
            .split_once("match kind {")
            .expect("Runtime::execute must dispatch on kind")
            .1
            .split_once("_ => fail(\"Operación desconocida\")")
            .expect("Runtime::execute must reject unknown kinds")
            .0;
        let dispatched: Vec<&str> = arms
            .lines()
            .filter(|line| line.trim_start().starts_with('"') && line.contains("=>"))
            .flat_map(|line| {
                line.split_once("=>")
                    .unwrap()
                    .0
                    .split('"')
                    .skip(1)
                    .step_by(2)
            })
            .collect();
        let documented: Vec<&str> = PERMISSION_MATRIX.iter().map(|rule| rule.kind).collect();
        let unique: BTreeSet<&str> = documented.iter().copied().collect();
        assert_eq!(unique.len(), documented.len(), "duplicate permission rule");
        assert_eq!(dispatched.into_iter().collect::<BTreeSet<_>>(), unique);
    }

    #[test]
    fn permission_matrix_denies_unknown_kinds_for_both_roles() {
        for role in [Role::Admin, Role::Empleado] {
            assert!(!is_allowed(role, "unknown_kind"));
            assert!(!is_allowed(role, ""));
        }
    }

    #[test]
    fn permission_matrix_limits_employee_to_approved_operations() {
        for rule in PERMISSION_MATRIX {
            assert_eq!(
                is_allowed(Role::Admin, rule.kind),
                !rule.kind.starts_with("auth_") && rule.kind != "admin_bootstrap",
                "admin: {}",
                rule.kind
            );
            assert_eq!(
                is_allowed(Role::Empleado, rule.kind),
                matches!(rule.kind, "sale" | "delivery_create" | "delivery_list" | "delivery_mark_done" | "delivery_cancel" | "delivery_confirm_payment" | "return" | "return_undo" | "snapshot" | "sales_history" | "cash_status" | "cash_open" | "cash_move" | "cash_close" | "supplier_receive"),
                "empleado: {}",
                rule.kind
            );
        }
    }

    #[test]
    fn permission_matrix_is_documented() {
        let docs = include_str!("../../docs/ACCESO-USUARIOS.md");
        for rule in PERMISSION_MATRIX {
            assert!(
                docs.contains(&format!("| `{}` |", rule.kind)),
                "undocumented kind: {}",
                rule.kind
            );
        }
    }
}
