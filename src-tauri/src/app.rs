use crate::{auth, catalog, db::*, deliveries, export, import, notifications::{self, HttpTransport, LinkScan}, product_deletion, sales, statistics};
use serde_json::{json, Value};
use std::{path::Path, sync::Arc};
pub struct Runtime {
    pub store: Arc<Store>,
    preview: Option<(String, Value)>,
    session_user_id: Option<String>,
    telegram_link: Option<TelegramLink>,
}
struct TelegramLink {
    code: String,
    issued_at: i64,
    expires_at: i64,
    offset: Option<i64>,
}
pub enum TelegramNetworkAction {
    Check { user_id: String, token: String, code: String, issued_at: i64, offset: Option<i64> },
    Test { user_id: String, token: String, chat_id: String },
}
pub enum TelegramNetworkOutcome { Check(LinkScan), TestSent }
impl TelegramNetworkAction {
    pub fn perform<T: HttpTransport>(&self, transport: &T) -> Result<TelegramNetworkOutcome> {
        match self {
            Self::Check { token, code, issued_at, offset, .. } => Ok(TelegramNetworkOutcome::Check(notifications::scan_link_code_with(transport, token, code, *issued_at, *offset)?)),
            Self::Test { token, chat_id, .. } => {
                notifications::send_message_with(transport, token, chat_id, "Prueba de Telegram de DoggyApp. El chat está configurado correctamente.")?;
                Ok(TelegramNetworkOutcome::TestSent)
            }
        }
    }
}
impl Runtime {
    pub fn new(store: Store) -> Self {
        Self {
            store: Arc::new(store),
            preview: None,
            session_user_id: None,
            telegram_link: None,
        }
    }
    fn clear_session(&mut self) {
        self.session_user_id = None;
        self.preview = None;
        self.telegram_link = None;
    }
    pub fn prepare_telegram_network(&mut self, kind: &str, payload: &Value) -> Result<TelegramNetworkAction> {
        let user = self.current_user()?.ok_or("Inicia sesión para continuar")?;
        auth::authorize_business(user.role, kind, payload)?;
        match kind {
            "telegram_link_check" => {
                let link = self.telegram_link.as_ref().ok_or("Genera primero un código de vinculación")?;
                if now() as i64 >= link.expires_at { return fail("El código de vinculación ha caducado"); }
                let token = self.store.telegram_token()?.ok_or("Configura primero el token del bot")?;
                Ok(TelegramNetworkAction::Check { user_id:user.id, token, code:link.code.clone(), issued_at:link.issued_at, offset:link.offset })
            }
            "telegram_test_send" => {
                let (token, chat_id) = self.store.telegram_delivery_credentials()?.ok_or("Activa Telegram con un destinatario configurado")?;
                Ok(TelegramNetworkAction::Test { user_id:user.id, token, chat_id })
            }
            _ => fail("Operación desconocida"),
        }
    }
    pub fn complete_telegram_network(&mut self, action: TelegramNetworkAction, outcome: TelegramNetworkOutcome) -> Result<Value> {
        let user = self.current_user()?.ok_or("Inicia sesión para continuar")?;
        let (kind, action_user) = match &action {
            TelegramNetworkAction::Check { user_id, .. } => ("telegram_link_check", user_id),
            TelegramNetworkAction::Test { user_id, .. } => ("telegram_test_send", user_id),
        };
        auth::authorize_business(user.role, kind, &json!({}))?;
        if &user.id != action_user { return fail("La sesión cambió durante la operación"); }
        match (action, outcome) {
            (TelegramNetworkAction::Check { token, code, .. }, TelegramNetworkOutcome::Check(scan)) => {
                let link = self.telegram_link.as_mut().ok_or("El código de vinculación ya no está vigente")?;
                if link.code != code || now() as i64 >= link.expires_at || self.store.telegram_token()?.as_deref() != Some(token.as_str()) {
                    return fail("El código de vinculación ya no está vigente");
                }
                link.offset = scan.next_offset;
                if let Some(chat_id) = scan.chat_id {
                    let status = self.store.save_telegram_settings(&json!({"chat_id":chat_id}))?;
                    self.telegram_link = None;
                    Ok(json!({"linked":true,"status":status}))
                } else { Ok(json!({"linked":false})) }
            }
            (TelegramNetworkAction::Test { token, chat_id, .. }, TelegramNetworkOutcome::TestSent) => {
                if self.store.telegram_delivery_credentials()?.as_ref() != Some(&(token, chat_id)) { return fail("La configuración de Telegram cambió durante la prueba"); }
                Ok(json!({"sent":true}))
            }
            _ => fail("Respuesta de Telegram inválida"),
        }
    }
    fn current_user(&mut self) -> Result<Option<auth::SessionUser>> {
        let Some(id) = self.session_user_id.as_deref() else {
            return Ok(None);
        };
        let user = auth::active_user(&self.store, id)?;
        if user.is_none() {
            self.clear_session();
        }
        Ok(user)
    }
    pub fn execute(&mut self, kind: &str, payload: Value) -> Result<Value> {
        // Only these operations can be called without an authenticated session.
        match kind {
            "auth_status" => {
                let user = self.current_user()?;
                return Ok(json!({
                    "needs_bootstrap": auth::needs_bootstrap(&self.store)?,
                    "authenticated": user.is_some(),
                    "user": user.map(|user| user.public_json()),
                }));
            }
            "auth_login" => {
                self.clear_session();
                let user = auth::login(&self.store, &payload)?;
                self.session_user_id = Some(user.id.clone());
                return Ok(json!({"authenticated":true,"user":user.public_json()}));
            }
            "auth_logout" => {
                self.clear_session();
                return Ok(json!({"authenticated":false}));
            }
            "admin_bootstrap" => return auth::bootstrap_admin(&self.store, &payload),
            "auth_recovery_reset" => {
                let result = auth::auth_recovery_reset(&self.store, &payload)?;
                self.clear_session();
                return Ok(result);
            }
            _ => {}
        }
        let user = self.current_user()?.ok_or("Inicia sesión para continuar")?;
        auth::authorize_business(user.role, kind, &payload)?;
        let s = &self.store;
        match kind {
            "snapshot" => match user.role {
                auth::Role::Admin => s.snapshot(),
                auth::Role::Empleado => s.employee_snapshot(),
            },
            "stock_history_report" => s.stock_history_report(&payload),
            "sales_print_report" => s.sales_print_report(&payload),
            "sales_history" => match user.role {
                auth::Role::Admin => s.sales_history(&payload),
                auth::Role::Empleado => s.employee_sales_history(&payload, &user.id),
            },
            "statistics" => statistics::calculate(s),
            "product_statistics" => statistics::products(s, &payload),
            "print_report" => Ok(json!({"ok":true})),
            "csv_export_save" => {
                let kind = export::CsvKind::parse(text(&payload, "kind")?)?;
                export::save(s, kind, Path::new(text(&payload, "path")?))?;
                Ok(json!({"ok":true}))
            }
            "user_list" => auth::list_users(s),
            "user_create_employee" => auth::create_employee(s, &payload),
            "user_deactivate_employee" => auth::deactivate_employee(s, &payload),
            "user_reactivate_employee" => auth::reactivate_employee(s, &payload),
            "user_delete_employee" => auth::delete_employee(s, &payload),
            "user_set_employee_password" => auth::set_employee_password(s, &payload),
            "admin_change_own_password" => {
                let result = auth::change_own_admin_password(s, &user.id, &payload)?;
                self.clear_session();
                Ok(result)
            }
            "admin_recovery_status" => auth::admin_recovery_status(s, &user.id, &payload),
            "admin_recovery_enroll" => auth::admin_recovery_enroll(s, &user.id, &payload),
            "telegram_status" => s.telegram_status(),
            "telegram_settings_set" => { let status=s.save_telegram_settings(&payload)?; self.telegram_link=None; Ok(status) },
            "telegram_link_start" => {
                if s.telegram_token()?.is_none() { return fail("Guarda primero el token del bot"); }
                let issued_at = now() as i64;
                let code = format!("DOGGY-{}", id().replace('-', "").to_uppercase());
                self.telegram_link = Some(TelegramLink { code:code.clone(), issued_at, expires_at:issued_at+600, offset:None });
                Ok(json!({"code":code,"expires_in_seconds":600}))
            }
            "telegram_link_check" | "telegram_test_send" => fail("Operación disponible desde la aplicación de escritorio"),
            "product_save" => catalog::save_product(s, &payload),
            "product_delete_preview" => product_deletion::preview(s, &payload),
            "product_delete_confirm" => product_deletion::confirm(s, &payload, &user.id),
            "product_percentage_preview" => catalog::preview_percentage(s, &payload),
            "product_percentage_confirm" => catalog::confirm_percentage(s, &payload),
            "product_percentage_batch_preview" => catalog::preview_percentage_batch(s, &payload),
            "product_percentage_batch_confirm" => catalog::confirm_percentage_batch(s, &payload),
            "stock_adjust" => catalog::adjust(s, &payload),
            "supplier_save" => catalog::supplier(s, &payload),
            "supplier_receive" => catalog::receive_supplier(s, &payload),
            "sale" => sales::sell_with_actor(s, &payload, Some(&user.id)),
            "delivery_create" => deliveries::create(s, &payload, &user.id),
            "delivery_list" => deliveries::list(s, &payload, user.role),
            "delivery_mark_done" => deliveries::mark_done(s, &payload, &user.id),
            "delivery_cancel" => deliveries::cancel(s, &payload, &user.id),
            "delivery_confirm_payment" => deliveries::confirm_payment(s, &payload, &user.id),
            "return" => sales::return_sale_with_actor(s, &payload, Some(&user.id)),
            "return_undo" => sales::undo_return(s, &payload, &user.id, user.role),
            "cash_status" => s.cash_status(),
            "cash_open" | "cash_move" | "cash_close" => {
                sales::cash_action_with_actor(s, kind, &payload, Some(&user.id))
            }
            "excel_sheets" => import::sheets(Path::new(text(&payload, "path")?)),
            "excel_preview" => {
                let mut p = import::preview(s, &payload)?;
                let token = id();
                p["token"] = json!(token);
                self.preview = Some((token, p.clone()));
                Ok(p)
            }
            "excel_commit" => {
                let (token, p) = self
                    .preview
                    .as_ref()
                    .ok_or("Genera una vista previa antes de importar")?;
                if token != text(&payload, "token")? {
                    return fail("Vista previa caducada; vuelve a revisar el archivo");
                }
                let out = import::commit(&self.store, p, payload["confirmed"] == true)?;
                self.preview = None;
                Ok(out)
            }
            "backup_destination" => {
                let dest = Path::new(text(&payload, "path")?);
                if !dest.is_dir() {
                    return fail("La carpeta no está disponible");
                }
                let dest = dest.canonicalize()?;
                if dest.starts_with(s.root.canonicalize()?) {
                    return fail("Selecciona una carpeta fuera de los datos activos");
                }
                s.set_device("backup_destination", dest.to_str().ok_or("Ruta inválida")?)?;
                s.set_device("backup_error", "")?;
                Ok(json!({"ok":true}))
            }
            "backup_mode_set" => {
                if !payload.as_object().is_some_and(|fields| fields.len() == 1 && fields.contains_key("mode")) {
                    return fail("Indica únicamente el modo de copia");
                }
                let mode = text(&payload, "mode")?;
                s.set_backup_mode(mode)?;
                Ok(json!({"mode":mode}))
            }
            "backup" => {
                let dest = s
                    .device("backup_destination")?
                    .ok_or("Selecciona primero el destino de las copias")?;
                match s.backup(Path::new(&dest), true) {
                    Ok(path) => Ok(json!({"path":path})),
                    Err(e) => {
                        s.set_device("backup_error", &e.to_string())?;
                        Err(e)
                    }
                }
            }
            "restore" => {
                let out = s.restore(
                    Path::new(text(&payload, "path")?),
                    payload["confirmed"] == true,
                )?;
                self.clear_session();
                Ok(out)
            }
            "attach" => s.attach(Path::new(text(&payload, "path")?)),
            "config" => s.save_config(&payload),
            "quick_products_set" => s.save_quick_products(&payload),
            _ => fail("Operación desconocida"),
        }
    }
}

#[cfg(test)]
mod telegram_link_tests {
    use super::*;

    #[test]
    fn expired_link_code_cannot_be_checked() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let mut runtime = Runtime::new(store);
        runtime.execute("admin_bootstrap", json!({"username":"owner","password":"synthetic-password"})).unwrap();
        runtime.execute("auth_login", json!({"username":"owner","password":"synthetic-password"})).unwrap();
        runtime.execute("telegram_settings_set", json!({"token":"synthetic-token","enabled":false})).unwrap();
        runtime.execute("telegram_link_start", json!({})).unwrap();
        runtime.telegram_link.as_mut().unwrap().expires_at = now() as i64 - 1;
        assert_eq!(runtime.prepare_telegram_network("telegram_link_check", &json!({})).err().unwrap().to_string(), "El código de vinculación ha caducado");
        assert_eq!(runtime.store.telegram_status().unwrap()["chat_id"], Value::Null);
    }
}
