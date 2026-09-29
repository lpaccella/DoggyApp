use doggyapp_lib::{app::Runtime, backup, catalog, db::*, deliveries, import, notifications::{self, HttpResponse, HttpTransport, TransportError}, sales, statistics};
use serde_json::{json, Value};
use std::{fs, path::Path, sync::Mutex, time::{Duration, Instant}};
fn store() -> (tempfile::TempDir, Store) {
    let d = tempfile::tempdir().unwrap();
    let s = Store::open(&d.path().join("app")).unwrap();
    s.save_config(&json!({"shop_name":"Tienda de prueba","currency":"EUR","quantity_decimals":3}))
        .unwrap();
    (d, s)
}

#[test]
fn product_delete_preview_eligible_unused_and_single_import_balance() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":"preview-password"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"preview-password"})).unwrap();
    let unused = product(&runtime.store, "PREVIEW-UNUSED", "unidad", "1,00", "0");
    let imported = product(&runtime.store, "PREVIEW-IMPORTED", "unidad", "1,00", "0");
    let c = runtime.store.conn().unwrap();
    c.execute("INSERT INTO imports(id,fingerprint,filename,sheet,report) VALUES('preview-import','preview-fingerprint','test.xlsx','Sheet1','{}')", []).unwrap();
    c.execute("INSERT INTO stock_movements(id,product_id,quantity,kind,reason,reference) VALUES('preview-initial',?1,0,'saldo inicial Nextar','Importación de saldo inicial','preview-import')", [&imported]).unwrap();
    drop(c);
    let before = fs::read(runtime.store.active().unwrap().join("data.sqlite")).unwrap();
    let result = runtime.execute("product_delete_preview", json!({"product_ids":[imported,unused]})).unwrap();
    assert_eq!(result, json!({"items":[
        {"product_id":imported,"name":"Producto PREVIEW-IMPORTED","code":"PREVIEW-IMPORTED","eligible":true,"block_reason":null},
        {"product_id":unused,"name":"Producto PREVIEW-UNUSED","code":"PREVIEW-UNUSED","eligible":true,"block_reason":null}
    ]}));
    assert_eq!(fs::read(runtime.store.active().unwrap().join("data.sqlite")).unwrap(), before);
}

#[test]
fn product_delete_preview_blocks_frequent_sales_deliveries_receipts_and_other_movements() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":"preview-password"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"preview-password"})).unwrap();
    let ids: Vec<String> = (0..6).map(|n| product(&runtime.store, &format!("PREVIEW-{n}"), "unidad", "1,00", "0")).collect();
    runtime.execute("quick_products_set", json!({"quick_product_ids":[ids[0]]})).unwrap();
    let c = runtime.store.conn().unwrap();
    c.execute("INSERT INTO cash_sessions(id,opening) VALUES('preview-session',0)", []).unwrap();
    c.execute("INSERT INTO sales(id,request_key,total,payment,session_id) VALUES('preview-sale','preview-sale-key',100,'efectivo','preview-session')", []).unwrap();
    c.execute("INSERT INTO sale_lines(id,sale_id,product_id,description,code,price,quantity,total) VALUES('preview-sale-line','preview-sale',?1,'Producto','SALE',100,1000,100)", [&ids[1]]).unwrap();
    let user_id: String = c.query_row("SELECT id FROM users WHERE username='owner'", [], |r| r.get(0)).unwrap();
    c.execute("INSERT INTO deliveries(id,request_key,customer_name,customer_surname,customer_address,customer_phone,delivery_date,delivery_slot,payment_method,delivery_status,payment_status,total,created_by_user_id) VALUES('preview-delivery','preview-delivery-key','A','B','C','D','2026-09-29','mañana','efectivo','pendiente','pendiente',100,?1)", [&user_id]).unwrap();
    c.execute("INSERT INTO delivery_lines(id,delivery_id,product_id,description,code,unit,price_mode,price,cost,quantity,total) VALUES('preview-delivery-line','preview-delivery',?1,'Producto','DEL','unidad','venta',100,0,1000,100)", [&ids[2]]).unwrap();
    c.execute("INSERT INTO suppliers(id,name,phone,email,notes) VALUES('preview-supplier','Proveedor','','','')", []).unwrap();
    c.execute("INSERT INTO supplier_receipts(id,request_key,supplier_id) VALUES('preview-receipt','preview-receipt-key','preview-supplier')", []).unwrap();
    c.execute("INSERT INTO supplier_receipt_lines(id,receipt_id,product_id,quantity) VALUES('preview-receipt-line','preview-receipt',?1,1000)", [&ids[3]]).unwrap();
    c.execute("INSERT INTO stock_movements(id,product_id,quantity,kind,reason,reference) VALUES('preview-movement',?1,0,'ajuste','Prueba','')", [&ids[4]]).unwrap();
    c.execute("INSERT INTO stock_movements(id,product_id,quantity,kind,reason,reference) VALUES('preview-fake-import',?1,0,'saldo inicial Nextar','Importación de saldo inicial','missing-import')", [&ids[5]]).unwrap();
    drop(c);
    let result = runtime.execute("product_delete_preview", json!({"product_ids":ids})).unwrap();
    let reasons: Vec<&str> = result["items"].as_array().unwrap().iter().map(|item| item["block_reason"].as_str().unwrap()).collect();
    assert_eq!(reasons, ["frequent", "sale", "delivery", "receipt", "movement", "movement"]);
    assert!(result["items"].as_array().unwrap().iter().all(|item| item["eligible"] == false));
}

#[test]
fn product_delete_preview_rejects_invalid_ids_and_payloads() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":"preview-password"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"preview-password"})).unwrap();
    let existing = product(&runtime.store, "PREVIEW-VALID", "unidad", "1,00", "0");
    for payload in [json!({}), json!([]), json!({"product_ids":[]}), json!({"product_ids":[existing,existing]}),
        json!({"product_ids":["missing"]}), json!({"product_ids":[existing,"missing"]}),
        json!({"product_ids":[null]}), json!({"product_ids":[""]}), json!({"product_ids":[" "]}),
        json!({"product_ids":[existing],"role":"Admin"}),
        json!({"product_ids":(0..10_001).map(|n| format!("id-{n}")).collect::<Vec<_>>()})] {
        assert!(runtime.execute("product_delete_preview", payload).is_err());
    }
    assert_eq!(count(&runtime.store, "products"), 1);
}

#[test]
fn product_delete_preview_employee_forged_admin_role_is_denied_without_mutation() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":"preview-password"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"preview-password"})).unwrap();
    let id = product(&runtime.store, "PREVIEW-DENIED", "unidad", "1,00", "0");
    runtime.execute("user_create_employee", json!({"username":"worker","password":"preview-password"})).unwrap();
    runtime.execute("auth_login", json!({"username":"worker","password":"preview-password"})).unwrap();
    let before = fs::read(runtime.store.active().unwrap().join("data.sqlite")).unwrap();
    assert_eq!(runtime.execute("product_delete_preview", json!({"product_ids":[id],"role":"Admin"})).unwrap_err().to_string(), "Operación no permitida");
    assert_eq!(fs::read(runtime.store.active().unwrap().join("data.sqlite")).unwrap(), before);
}

#[test]
fn product_delete_migration_upgrades_v19_and_allows_only_import_balance() {
    let (_dir, store) = store();
    let imported = product(&store, "MIGRATION-IMPORT", "unidad", "1,00", "0");
    let mut c = store.conn().unwrap();
    c.execute_batch("DROP TRIGGER stock_no_delete;
        CREATE TRIGGER stock_no_delete BEFORE DELETE ON stock_movements BEGIN SELECT RAISE(ABORT,'El historial de inventario no se puede borrar'); END;
        PRAGMA user_version=19;").unwrap();
    c.execute("INSERT INTO imports(id,fingerprint,filename,sheet,report) VALUES('migration-import','migration-fingerprint','test.xlsx','Sheet1','{}')", []).unwrap();
    c.execute("UPDATE products SET stock=1000 WHERE id=?1", [&imported]).unwrap();
    c.execute("INSERT INTO stock_movements(id,product_id,quantity,kind,reason,reference) VALUES('migration-initial',?1,1000,'saldo inicial Nextar','Importación de saldo inicial','migration-import')", [&imported]).unwrap();
    assert!(c.execute("DELETE FROM stock_movements WHERE id='migration-initial'", []).is_err());
    migrate(&mut c).unwrap();
    assert_eq!(c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 20);
    assert_eq!(c.execute("DELETE FROM stock_movements WHERE id='migration-initial'", []).unwrap(), 1);
    let schema_version: i64 = c.query_row("PRAGMA schema_version", [], |r| r.get(0)).unwrap();
    migrate(&mut c).unwrap();
    assert_eq!(c.query_row("PRAGMA schema_version", [], |r| r.get::<_, i64>(0)).unwrap(), schema_version);
}

#[test]
fn product_delete_migration_new_database_keeps_history_protected() {
    let (_dir, store) = store();
    let mut c = store.conn().unwrap();
    assert_eq!(c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 20);
    migrate(&mut c).unwrap();
    let normal = product(&store, "MIGRATION-NORMAL", "unidad", "1,00", "0");
    c.execute("INSERT INTO stock_movements(id,product_id,quantity,kind,reason,reference) VALUES('migration-normal',?1,0,'ajuste','Prueba','')", [&normal]).unwrap();
    assert!(c.execute("DELETE FROM stock_movements WHERE id='migration-normal'", []).is_err());
    assert!(c.execute("UPDATE stock_movements SET reason='Otro' WHERE id='migration-normal'", []).is_err());
    let imported = product(&store, "MIGRATION-NEW-IMPORT", "unidad", "1,00", "0");
    c.execute("INSERT INTO imports(id,fingerprint,filename,sheet,report) VALUES('migration-new-import','migration-new-fingerprint','test.xlsx','Sheet1','{}')", []).unwrap();
    c.execute("INSERT INTO stock_movements(id,product_id,quantity,kind,reason,reference) VALUES('migration-new-initial',?1,0,'saldo inicial Nextar','Importación de saldo inicial','migration-new-import')", [&imported]).unwrap();
    assert_eq!(c.execute("DELETE FROM stock_movements WHERE id='migration-new-initial'", []).unwrap(), 1);
}

#[test]
fn product_delete_migration_rejects_fake_import_and_later_activity() {
    let (_dir, store) = store();
    let c = store.conn().unwrap();
    c.execute("INSERT INTO imports(id,fingerprint,filename,sheet,report) VALUES('migration-guard-import','migration-guard-fingerprint','test.xlsx','Sheet1','{}')", []).unwrap();
    let fake = product(&store, "MIGRATION-FAKE", "unidad", "1,00", "0");
    c.execute("INSERT INTO stock_movements(id,product_id,quantity,kind,reason,reference) VALUES('migration-fake',?1,0,'saldo inicial Nextar','Importación de saldo inicial','missing')", [&fake]).unwrap();
    assert!(c.execute("DELETE FROM stock_movements WHERE id='migration-fake'", []).is_err());
    let changed = product(&store, "MIGRATION-CHANGED", "unidad", "1,00", "0");
    c.execute("INSERT INTO stock_movements(id,product_id,quantity,kind,reason,reference) VALUES('migration-changed',?1,0,'saldo inicial Nextar','Otro motivo','migration-guard-import')", [&changed]).unwrap();
    assert!(c.execute("DELETE FROM stock_movements WHERE id='migration-changed'", []).is_err());
    let active = product(&store, "MIGRATION-ACTIVE", "unidad", "1,00", "0");
    c.execute("INSERT INTO stock_movements(id,product_id,quantity,kind,reason,reference) VALUES('migration-active-initial',?1,0,'saldo inicial Nextar','Importación de saldo inicial','migration-guard-import')", [&active]).unwrap();
    c.execute("INSERT INTO stock_movements(id,product_id,quantity,kind,reason,reference) VALUES('migration-active-later',?1,0,'ajuste','Prueba','')", [&active]).unwrap();
    assert!(c.execute("DELETE FROM stock_movements WHERE id='migration-active-initial'", []).is_err());
    let sold = product(&store, "MIGRATION-SOLD", "unidad", "1,00", "0");
    c.execute("INSERT INTO stock_movements(id,product_id,quantity,kind,reason,reference) VALUES('migration-sold-initial',?1,0,'saldo inicial Nextar','Importación de saldo inicial','migration-guard-import')", [&sold]).unwrap();
    c.execute("INSERT INTO cash_sessions(id,opening) VALUES('migration-session',0)", []).unwrap();
    c.execute("INSERT INTO sales(id,request_key,total,payment,session_id) VALUES('migration-sale','migration-sale-key',100,'efectivo','migration-session')", []).unwrap();
    c.execute("INSERT INTO sale_lines(id,sale_id,product_id,description,code,price,quantity,total) VALUES('migration-line','migration-sale',?1,'Producto','SOLD',100,1000,100)", [&sold]).unwrap();
    assert!(c.execute("DELETE FROM stock_movements WHERE id='migration-sold-initial'", []).is_err());
    let delivered = product(&store, "MIGRATION-DELIVERED", "unidad", "1,00", "0");
    c.execute("INSERT INTO stock_movements(id,product_id,quantity,kind,reason,reference) VALUES('migration-delivered-initial',?1,0,'saldo inicial Nextar','Importación de saldo inicial','migration-guard-import')", [&delivered]).unwrap();
    c.execute("INSERT INTO users(id,username,role,password_hash) VALUES('migration-user','owner','Admin','synthetic-hash')", []).unwrap();
    c.execute("INSERT INTO deliveries(id,request_key,customer_name,customer_surname,customer_address,customer_phone,delivery_date,delivery_slot,payment_method,delivery_status,payment_status,total,created_by_user_id) VALUES('migration-delivery','migration-delivery-key','A','B','C','D','2026-09-29','mañana','efectivo','pendiente','pendiente',100,'migration-user')", []).unwrap();
    c.execute("INSERT INTO delivery_lines(id,delivery_id,product_id,description,code,unit,price_mode,price,cost,quantity,total) VALUES('migration-delivery-line','migration-delivery',?1,'Producto','DEL','unidad','venta',100,0,1000,100)", [&delivered]).unwrap();
    assert!(c.execute("DELETE FROM stock_movements WHERE id='migration-delivered-initial'", []).is_err());
    let received = product(&store, "MIGRATION-RECEIVED", "unidad", "1,00", "0");
    c.execute("INSERT INTO stock_movements(id,product_id,quantity,kind,reason,reference) VALUES('migration-received-initial',?1,0,'saldo inicial Nextar','Importación de saldo inicial','migration-guard-import')", [&received]).unwrap();
    c.execute("INSERT INTO suppliers(id,name,phone,email,notes) VALUES('migration-supplier','Proveedor','','','')", []).unwrap();
    c.execute("INSERT INTO supplier_receipts(id,request_key,supplier_id) VALUES('migration-receipt','migration-receipt-key','migration-supplier')", []).unwrap();
    c.execute("INSERT INTO supplier_receipt_lines(id,receipt_id,product_id,quantity) VALUES('migration-receipt-line','migration-receipt',?1,1000)", [&received]).unwrap();
    assert!(c.execute("DELETE FROM stock_movements WHERE id='migration-received-initial'", []).is_err());
    let remaining: i64 = c.query_row("SELECT COUNT(*) FROM stock_movements", [], |r| r.get(0)).unwrap();
    assert_eq!(remaining, 7);
}

#[test]
fn product_delete_backup_v20_round_trip_keeps_import_balance_and_trigger() {
    let (source_dir, source) = store();
    let product_id = product(&source, "DELETE-BACKUP-V20", "unidad", "1,00", "0");
    let c = source.conn().unwrap();
    c.execute("INSERT INTO imports(id,fingerprint,filename,sheet,report) VALUES('delete-backup-import','delete-backup-fingerprint','test.xlsx','Sheet1','{}')", []).unwrap();
    c.execute("INSERT INTO stock_movements(id,product_id,quantity,kind,reason,reference) VALUES('delete-backup-initial',?1,0,'saldo inicial Nextar','Importación de saldo inicial','delete-backup-import')", [&product_id]).unwrap();
    drop(c);
    let archive = source.backup(source_dir.path(), false).unwrap();
    let manifest: Value = {
        let mut zip = zip::ZipArchive::new(fs::File::open(&archive).unwrap()).unwrap();
        serde_json::from_reader(zip.by_name("manifest.json").unwrap()).unwrap()
    };
    assert_eq!(manifest["schema"], 17);
    let extracted = source_dir.path().join("delete-backup-v20");
    backup::unpack(&archive, &extracted).unwrap();
    assert_eq!(connect(&extracted.join("data.sqlite")).unwrap().query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 20);
    let (_target_dir, target) = store();
    target.restore(&archive, true).unwrap();
    let c = target.conn().unwrap();
    assert_eq!(c.query_row("SELECT COUNT(*) FROM stock_movements WHERE id='delete-backup-initial' AND product_id=?1", [&product_id], |r| r.get::<_, i64>(0)).unwrap(), 1);
    assert_eq!(c.execute("DELETE FROM stock_movements WHERE id='delete-backup-initial'", []).unwrap(), 1);
    assert_eq!(c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 20);
}

#[test]
fn product_delete_backup_v19_restores_and_migrates_to_v20() {
    let (source_dir, source) = store();
    let product_id = product(&source, "DELETE-BACKUP-V19", "unidad", "2,00", "0");
    let current = source.backup(source_dir.path(), false).unwrap();
    let extracted = source_dir.path().join("delete-backup-v19-source");
    backup::unpack(&current, &extracted).unwrap();
    let db_path = extracted.join("data.sqlite");
    let c = connect(&db_path).unwrap();
    c.execute_batch("DROP TRIGGER stock_no_delete;
        CREATE TRIGGER stock_no_delete BEFORE DELETE ON stock_movements BEGIN SELECT RAISE(ABORT,'El historial de inventario no se puede borrar'); END;
        PRAGMA user_version=19;").unwrap();
    drop(c);
    let legacy = source_dir.path().join("delete-backup-v19.petbackup");
    rewrite_backup_db(&current, &legacy, fs::read(&db_path).unwrap(), 16);
    let (_target_dir, target) = store();
    target.restore(&legacy, true).unwrap();
    let c = target.conn().unwrap();
    assert_eq!(c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 20);
    assert_eq!(c.query_row("SELECT code FROM products WHERE id=?1", [&product_id], |r| r.get::<_, String>(0)).unwrap(), "DELETE-BACKUP-V19");
    c.execute("INSERT INTO imports(id,fingerprint,filename,sheet,report) VALUES('delete-backup-legacy-import','delete-backup-legacy-fingerprint','test.xlsx','Sheet1','{}')", []).unwrap();
    c.execute("INSERT INTO stock_movements(id,product_id,quantity,kind,reason,reference) VALUES('delete-backup-legacy-initial',?1,0,'saldo inicial Nextar','Importación de saldo inicial','delete-backup-legacy-import')", [&product_id]).unwrap();
    assert_eq!(c.execute("DELETE FROM stock_movements WHERE id='delete-backup-legacy-initial'", []).unwrap(), 1);
}

#[test]
fn product_delete_backup_rejects_incompatible_archive_without_switching_active_data() {
    let (dir, store) = store();
    let product_id = product(&store, "DELETE-BACKUP-KEEP", "unidad", "1,00", "2");
    let active = store.active().unwrap();
    let before = fs::read(active.join("data.sqlite")).unwrap();
    let current = store.backup(dir.path(), false).unwrap();
    let extracted = dir.path().join("delete-backup-invalid-source");
    backup::unpack(&current, &extracted).unwrap();
    let db_path = extracted.join("data.sqlite");
    let c = connect(&db_path).unwrap();
    c.execute_batch("PRAGMA user_version=21").unwrap();
    drop(c);
    let future = dir.path().join("delete-backup-future.petbackup");
    rewrite_backup_db(&current, &future, fs::read(&db_path).unwrap(), 17);
    assert!(store.restore(&future, true).is_err());
    assert_eq!(store.active().unwrap(), active);
    assert_eq!(stock(&store, &product_id), 2000);
    assert_eq!(fs::read(active.join("data.sqlite")).unwrap(), before);
    let c = connect(&db_path).unwrap();
    c.execute_batch("PRAGMA user_version=19").unwrap();
    drop(c);
    let mismatched = dir.path().join("delete-backup-mismatched.petbackup");
    rewrite_backup_db(&current, &mismatched, fs::read(&db_path).unwrap(), 17);
    assert!(store.restore(&mismatched, true).is_err());
    assert_eq!(store.active().unwrap(), active);
    assert_eq!(fs::read(active.join("data.sqlite")).unwrap(), before);
}

fn delete_test_runtime() -> (tempfile::TempDir, Runtime) {
    let (dir, store) = store();
    let mut runtime = Runtime::new(store);
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":"delete-confirm-password"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"delete-confirm-password"})).unwrap();
    (dir, runtime)
}

#[test]
fn product_delete_confirm_deletes_unused_and_import_only_atomically() {
    let (_dir, mut runtime) = delete_test_runtime();
    let unused = product(&runtime.store, "DELETE-UNUSED", "unidad", "1,00", "0");
    let imported = product(&runtime.store, "DELETE-IMPORTED", "unidad", "1,00", "0");
    let c = runtime.store.conn().unwrap();
    c.execute("INSERT INTO imports(id,fingerprint,filename,sheet,report) VALUES('delete-import','delete-fingerprint','test.xlsx','Sheet1','{}')", []).unwrap();
    c.execute("UPDATE products SET stock=1000 WHERE id=?1", [&imported]).unwrap();
    c.execute("INSERT INTO stock_movements(id,product_id,quantity,kind,reason,reference) VALUES('delete-initial',?1,1000,'saldo inicial Nextar','Importación de saldo inicial','delete-import')", [&imported]).unwrap();
    drop(c);
    let result = runtime.execute("product_delete_confirm", json!({"product_ids":[unused,imported],"request_key":"delete-success"})).unwrap();
    assert_eq!(result, json!({"kind":"product_delete_confirm","product_ids":[unused,imported],"deleted":2}));
    assert_eq!(count(&runtime.store, "products"), 0);
    assert_eq!(count(&runtime.store, "stock_movements"), 0);
    assert_eq!(count(&runtime.store, "imports"), 0);
    assert_eq!(count(&runtime.store, "operations"), 3); // two product saves and confirmation
}

fn imported_product_ids(store: &Store, import_id: &str) -> Vec<String> {
    let c = store.conn().unwrap();
    let mut query = c.prepare("SELECT product_id FROM stock_movements WHERE reference=?1 AND kind='saldo inicial Nextar' AND reason='Importación de saldo inicial' ORDER BY product_id").unwrap();
    query.query_map([import_id], |row| row.get(0)).unwrap().map(|row| row.unwrap()).collect()
}

#[test]
fn product_delete_import_total_allows_same_file_again() {
    let (_dir, mut runtime) = delete_test_runtime();
    let preview = import::preview(&runtime.store, &import_request()).unwrap();
    let imported = import::commit(&runtime.store, &preview, true).unwrap();
    let ids = imported_product_ids(&runtime.store, imported["id"].as_str().unwrap());
    assert_eq!(ids.len(), 2);
    assert!(import::preview(&runtime.store, &import_request()).is_err());

    runtime.execute("product_delete_confirm", json!({"product_ids":ids,"request_key":"delete-import-total"})).unwrap();
    assert_eq!(count(&runtime.store, "products"), 0);
    assert_eq!(count(&runtime.store, "stock_movements"), 0);
    assert_eq!(count(&runtime.store, "imports"), 0);

    let repeated = import::preview(&runtime.store, &import_request()).unwrap();
    assert_eq!(repeated["fingerprint"], preview["fingerprint"]);
    assert_eq!(import::commit(&runtime.store, &repeated, true).unwrap()["imported"], 2);
    assert_eq!(count(&runtime.store, "products"), 2);
    assert_eq!(count(&runtime.store, "imports"), 1);
    assert!(import::preview(&runtime.store, &import_request()).is_err());
}

#[test]
fn product_delete_import_partial_keeps_fingerprint() {
    let (_dir, mut runtime) = delete_test_runtime();
    let preview = import::preview(&runtime.store, &import_request()).unwrap();
    let imported = import::commit(&runtime.store, &preview, true).unwrap();
    let import_id = imported["id"].as_str().unwrap();
    let ids = imported_product_ids(&runtime.store, import_id);
    assert_eq!(ids.len(), 2);

    runtime.execute("product_delete_confirm", json!({"product_ids":[ids[0]],"request_key":"delete-import-partial"})).unwrap();
    assert_eq!(count(&runtime.store, "products"), 1);
    assert_eq!(imported_product_ids(&runtime.store, import_id), vec![ids[1].clone()]);
    assert_eq!(count(&runtime.store, "imports"), 1);
    assert!(import::preview(&runtime.store, &import_request()).is_err());
    assert!(import::commit(&runtime.store, &preview, true).is_err());

    runtime.execute("product_delete_confirm", json!({"product_ids":[ids[1]],"request_key":"delete-import-last"})).unwrap();
    assert_eq!(count(&runtime.store, "imports"), 0);
    assert!(import::preview(&runtime.store, &import_request()).is_ok());
}

#[test]
fn product_delete_import_later_activity_blocks_without_mutation() {
    let (_dir, mut runtime) = delete_test_runtime();
    let preview = import::preview(&runtime.store, &import_request()).unwrap();
    let imported = import::commit(&runtime.store, &preview, true).unwrap();
    let ids = imported_product_ids(&runtime.store, imported["id"].as_str().unwrap());
    runtime.store.conn().unwrap().execute(
        "INSERT INTO stock_movements(id,product_id,quantity,kind,reason,reference) VALUES('delete-import-later',?1,0,'ajuste','Actividad posterior','')",
        [&ids[1]],
    ).unwrap();
    let before = (count(&runtime.store, "products"), count(&runtime.store, "stock_movements"), count(&runtime.store, "imports"), count(&runtime.store, "operations"));

    assert!(runtime.execute("product_delete_confirm", json!({"product_ids":ids,"request_key":"delete-import-active"})).is_err());
    assert_eq!((count(&runtime.store, "products"), count(&runtime.store, "stock_movements"), count(&runtime.store, "imports"), count(&runtime.store, "operations")), before);
    assert!(import::preview(&runtime.store, &import_request()).is_err());
}

#[test]
fn product_delete_import_cleanup_failure_rolls_back_products_and_movements() {
    let (_dir, mut runtime) = delete_test_runtime();
    let preview = import::preview(&runtime.store, &import_request()).unwrap();
    let imported = import::commit(&runtime.store, &preview, true).unwrap();
    let ids = imported_product_ids(&runtime.store, imported["id"].as_str().unwrap());
    runtime.store.conn().unwrap().execute_batch(
        "CREATE TRIGGER reject_import_cleanup BEFORE DELETE ON imports BEGIN SELECT RAISE(ABORT, 'test import cleanup failure'); END;",
    ).unwrap();
    let before = (count(&runtime.store, "products"), count(&runtime.store, "stock_movements"), count(&runtime.store, "imports"), count(&runtime.store, "operations"));

    assert!(runtime.execute("product_delete_confirm", json!({"product_ids":ids,"request_key":"delete-import-rollback"})).is_err());
    assert_eq!((count(&runtime.store, "products"), count(&runtime.store, "stock_movements"), count(&runtime.store, "imports"), count(&runtime.store, "operations")), before);
    assert!(import::preview(&runtime.store, &import_request()).is_err());
}

#[test]
fn product_delete_confirm_replays_same_selection_and_rejects_key_reuse() {
    let (_dir, mut runtime) = delete_test_runtime();
    let first = product(&runtime.store, "DELETE-REPLAY-A", "unidad", "1,00", "0");
    let second = product(&runtime.store, "DELETE-REPLAY-B", "unidad", "1,00", "0");
    let request = json!({"product_ids":[first],"request_key":"delete-replay"});
    let result = runtime.execute("product_delete_confirm", request.clone()).unwrap();
    let before = count(&runtime.store, "operations");
    assert_eq!(runtime.execute("product_delete_confirm", request).unwrap(), result);
    assert_eq!(count(&runtime.store, "operations"), before);
    assert!(runtime.execute("product_delete_confirm", json!({"product_ids":[second],"request_key":"delete-replay"})).is_err());
    assert_eq!(count(&runtime.store, "products"), 1);
}

#[test]
fn product_delete_confirm_mixed_selection_leaves_all_rows_untouched() {
    let (_dir, mut runtime) = delete_test_runtime();
    let eligible = product(&runtime.store, "DELETE-MIXED-A", "unidad", "1,00", "0");
    let blocked = product(&runtime.store, "DELETE-MIXED-B", "unidad", "1,00", "1");
    let before = fs::read(runtime.store.active().unwrap().join("data.sqlite")).unwrap();
    assert!(runtime.execute("product_delete_confirm", json!({"product_ids":[eligible,blocked],"request_key":"delete-mixed"})).is_err());
    assert_eq!(fs::read(runtime.store.active().unwrap().join("data.sqlite")).unwrap(), before);
}

#[test]
fn product_delete_confirm_rechecks_changes_after_preview_and_frequent_products() {
    let (_dir, mut runtime) = delete_test_runtime();
    let changed = product(&runtime.store, "DELETE-CHANGED", "unidad", "1,00", "0");
    let frequent = product(&runtime.store, "DELETE-FREQUENT", "unidad", "1,00", "0");
    assert_eq!(runtime.execute("product_delete_preview", json!({"product_ids":[changed,frequent]})).unwrap()["items"][0]["eligible"], true);
    runtime.store.conn().unwrap().execute("INSERT INTO stock_movements(id,product_id,quantity,kind,reason,reference) VALUES('delete-later',?1,0,'ajuste','Posterior','')", [&changed]).unwrap();
    runtime.execute("quick_products_set", json!({"quick_product_ids":[frequent]})).unwrap();
    assert!(runtime.execute("product_delete_confirm", json!({"product_ids":[changed],"request_key":"delete-stale"})).is_err());
    assert!(runtime.execute("product_delete_confirm", json!({"product_ids":[frequent],"request_key":"delete-frequent"})).is_err());
    assert_eq!(count(&runtime.store, "products"), 2);
    runtime.execute("quick_products_set", json!({"quick_product_ids":[]})).unwrap();
    assert_eq!(runtime.execute("product_delete_confirm", json!({"product_ids":[frequent],"request_key":"delete-frequent"})).unwrap()["deleted"], 1);
}

#[test]
fn product_delete_confirm_rejects_forged_and_invalid_payloads() {
    let (_dir, mut runtime) = delete_test_runtime();
    let existing = product(&runtime.store, "DELETE-PAYLOAD", "unidad", "1,00", "0");
    let before = fs::read(runtime.store.active().unwrap().join("data.sqlite")).unwrap();
    for payload in [json!({}), json!([]), json!({"product_ids":[existing]}),
        json!({"product_ids":[],"request_key":"empty"}),
        json!({"product_ids":[existing,existing],"request_key":"repeat"}),
        json!({"product_ids":[existing,"missing"],"request_key":"missing"}),
        json!({"product_ids":[null],"request_key":"null"}),
        json!({"product_ids":[existing],"request_key":" "}),
        json!({"product_ids":[existing],"request_key":"forged","role":"Admin"}),
        json!({"product_ids":[existing],"request_key":"preview","items":[{"eligible":true}]}),
        json!({"product_ids":(0..10_001).map(|n| format!("id-{n}")).collect::<Vec<_>>(),"request_key":"large"})] {
        assert!(runtime.execute("product_delete_confirm", payload).is_err());
    }
    assert_eq!(fs::read(runtime.store.active().unwrap().join("data.sqlite")).unwrap(), before);
}

#[test]
fn product_delete_confirm_employee_forged_admin_denied_without_mutation() {
    let (_dir, mut runtime) = delete_test_runtime();
    let existing = product(&runtime.store, "DELETE-EMPLOYEE", "unidad", "1,00", "0");
    runtime.execute("user_create_employee", json!({"username":"worker","password":"delete-confirm-password"})).unwrap();
    runtime.execute("auth_login", json!({"username":"worker","password":"delete-confirm-password"})).unwrap();
    let before = fs::read(runtime.store.active().unwrap().join("data.sqlite")).unwrap();
    assert_eq!(runtime.execute("product_delete_confirm", json!({"product_ids":[existing],"request_key":"delete-forged","role":"Admin"})).unwrap_err().to_string(), "Operación no permitida");
    assert_eq!(fs::read(runtime.store.active().unwrap().join("data.sqlite")).unwrap(), before);
}

#[test]
fn backup_mode_defaults_to_previous_behavior_and_persists_for_this_device() {
    let (dir, store) = store();
    let mut runtime = Runtime::new(store);
    let password = "synthetic-backup-mode-password";
    assert_eq!(runtime.store.device("backup_mode").unwrap(), None);
    assert!(runtime.execute("backup_mode_set", json!({"mode":"disabled"})).is_err());
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":password})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":password})).unwrap();
    assert_eq!(runtime.execute("snapshot", json!({})).unwrap()["backup_mode"], "every_24_hours");
    assert_eq!(runtime.store.device("backup_mode").unwrap(), None);

    for mode in ["disabled", "after_evening_shift", "every_24_hours"] {
        assert_eq!(runtime.execute("backup_mode_set", json!({"mode":mode})).unwrap(), json!({"mode":mode}));
        assert_eq!(runtime.execute("snapshot", json!({})).unwrap()["backup_mode"], mode);
        assert_eq!(runtime.store.device("backup_mode").unwrap().as_deref(), Some(mode));
    }
    runtime.execute("backup_mode_set", json!({"mode":"after_evening_shift"})).unwrap();
    drop(runtime);
    let reopened = Store::open(&dir.path().join("app")).unwrap();
    assert_eq!(reopened.backup_mode().unwrap(), "after_evening_shift");
    assert_eq!(reopened.snapshot().unwrap()["backup_mode"], "after_evening_shift");
}

#[test]
fn backup_mode_rejects_invalid_payload_without_changing_previous_value() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let password = "synthetic-backup-mode-password";
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":password})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":password})).unwrap();
    runtime.execute("backup_mode_set", json!({"mode":"disabled"})).unwrap();
    for payload in [json!({}), json!({"mode":"daily"}), json!({"mode":null}), json!({"mode":24}), json!({"mode":"every_24_hours","role":"Admin"}), json!(["disabled"])] {
        assert!(runtime.execute("backup_mode_set", payload).is_err());
        assert_eq!(runtime.store.device("backup_mode").unwrap().as_deref(), Some("disabled"));
        assert_eq!(runtime.execute("snapshot", json!({})).unwrap()["backup_mode"], "disabled");
    }
}

#[test]
fn backup_mode_denies_employee_forged_role_without_mutation() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let password = "synthetic-backup-mode-password";
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":password})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":password})).unwrap();
    runtime.execute("backup_mode_set", json!({"mode":"disabled"})).unwrap();
    runtime.execute("user_create_employee", json!({"username":"worker","password":password})).unwrap();
    runtime.execute("auth_login", json!({"username":"worker","password":password})).unwrap();
    let control_before = fs::read(runtime.store.root.join("control.sqlite")).unwrap();
    assert_eq!(runtime.execute("backup_mode_set", json!({"mode":"after_evening_shift","role":"Admin"})).unwrap_err().to_string(), "Operación no permitida");
    assert_eq!(fs::read(runtime.store.root.join("control.sqlite")).unwrap(), control_before);
    assert_eq!(runtime.store.device("backup_mode").unwrap().as_deref(), Some("disabled"));
    assert!(runtime.execute("snapshot", json!({"role":"Admin"})).unwrap().get("backup_mode").is_none());
}

#[test]
fn afternoon_backup_detects_only_confirmed_afternoon_close_after_reopening_store() {
    let (dir, store) = store();
    store.set_backup_mode("after_evening_shift").unwrap();
    let morning = sales::cash_action(&store, "cash_open", &json!({"request_key":"afternoon-backup-morning-open","amount":"0","business_date":"2026-09-28","shift":"manana"})).unwrap();
    assert!(store.pending_afternoon_backup().unwrap().is_none());
    sales::cash_action(&store, "cash_close", &json!({"request_key":"afternoon-backup-morning-close","amount":"0","business_date":"2026-09-28","shift":"manana"})).unwrap();
    assert!(store.pending_afternoon_backup().unwrap().is_none());
    assert_eq!(store.snapshot().unwrap()["afternoon_backup"], Value::Null);
    let afternoon = sales::cash_action(&store, "cash_open", &json!({"request_key":"afternoon-backup-open","amount":"0","business_date":"2026-09-28","shift":"tarde"})).unwrap();
    assert_ne!(morning["id"], afternoon["id"]);
    assert!(store.pending_afternoon_backup().unwrap().is_none());
    assert!(sales::cash_action(&store, "cash_close", &json!({"request_key":"afternoon-backup-failed","amount":"incorrecto","business_date":"2026-09-28","shift":"tarde"})).is_err());
    assert!(store.pending_afternoon_backup().unwrap().is_none());
    let close = json!({"request_key":"afternoon-backup-close","amount":"0","business_date":"2026-09-28","shift":"tarde"});
    let confirmed = sales::cash_action(&store, "cash_close", &close).unwrap();
    assert_eq!(store.pending_afternoon_backup().unwrap().as_deref(), afternoon["id"].as_str());
    assert_eq!(store.snapshot().unwrap()["afternoon_backup"], json!({"session_id":afternoon["id"],"business_date":"2026-09-28","backed_up":false}));
    assert_eq!(sales::cash_action(&store, "cash_close", &close).unwrap(), confirmed);
    assert_eq!(store.pending_afternoon_backup().unwrap().as_deref(), afternoon["id"].as_str());
    assert_eq!(store.device("last_afternoon_backup_session_id").unwrap(), None);
    drop(store);
    let reopened = Store::open(&dir.path().join("app")).unwrap();
    assert_eq!(reopened.pending_afternoon_backup().unwrap().as_deref(), afternoon["id"].as_str());
    assert_eq!(reopened.snapshot().unwrap()["afternoon_backup"]["backed_up"], false);
}

#[test]
fn afternoon_backup_marker_advances_once_per_confirmed_close() {
    let (_dir, store) = store();
    let first = sales::cash_action(&store, "cash_open", &json!({"request_key":"afternoon-backup-first-open","amount":"0","business_date":"2026-09-28","shift":"tarde"})).unwrap();
    sales::cash_action(&store, "cash_close", &json!({"request_key":"afternoon-backup-first-close","amount":"0","business_date":"2026-09-28","shift":"tarde"})).unwrap();
    assert!(store.pending_afternoon_backup().unwrap().is_none());
    store.set_backup_mode("after_evening_shift").unwrap();
    let first_id = first["id"].as_str().unwrap();
    assert_eq!(store.pending_afternoon_backup().unwrap().as_deref(), Some(first_id));
    assert!(store.mark_afternoon_backup_complete("forged-session").is_err());
    assert_eq!(store.device("last_afternoon_backup_session_id").unwrap(), None);
    store.mark_afternoon_backup_complete(first_id).unwrap();
    assert_eq!(store.device("last_afternoon_backup_session_id").unwrap().as_deref(), Some(first_id));
    assert_eq!(store.snapshot().unwrap()["afternoon_backup"]["backed_up"], true);
    assert!(store.pending_afternoon_backup().unwrap().is_none());
    assert!(store.mark_afternoon_backup_complete(first_id).is_err());
    let second = sales::cash_action(&store, "cash_open", &json!({"request_key":"afternoon-backup-second-open","amount":"0","business_date":"2026-09-29","shift":"tarde"})).unwrap();
    sales::cash_action(&store, "cash_close", &json!({"request_key":"afternoon-backup-second-close","amount":"0","business_date":"2026-09-29","shift":"tarde"})).unwrap();
    assert_eq!(store.pending_afternoon_backup().unwrap().as_deref(), second["id"].as_str());
    assert_eq!(store.device("last_afternoon_backup_session_id").unwrap().as_deref(), Some(first_id));
}

fn backup_files(destination: &Path) -> Vec<std::path::PathBuf> {
    let mut files: Vec<_> = fs::read_dir(destination).unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "petbackup"))
        .collect();
    files.sort();
    files
}

#[test]
fn backup_worker_creates_one_verified_archive_for_each_afternoon_close() {
    let (dir, store) = store();
    let destination = dir.path().join("automatic");
    fs::create_dir(&destination).unwrap();
    store.set_device("backup_destination", destination.to_str().unwrap()).unwrap();
    store.set_backup_mode("after_evening_shift").unwrap();
    let mut closed_ids = Vec::new();
    for (index, day) in ["2026-09-28", "2026-09-29"].iter().enumerate() {
        let opened = sales::cash_action(&store, "cash_open", &json!({"request_key":format!("backup-worker-open-{index}"),"amount":"0","business_date":day,"shift":"tarde"})).unwrap();
        sales::cash_action(&store, "cash_close", &json!({"request_key":format!("backup-worker-close-{index}"),"amount":"0","business_date":day,"shift":"tarde"})).unwrap();
        closed_ids.push(opened["id"].as_str().unwrap().to_owned());
    }
    store.automatic_backup().unwrap();
    let archives = backup_files(&destination);
    assert_eq!(archives.len(), 2);
    assert_eq!(store.device("last_afternoon_backup_session_id").unwrap().as_deref(), Some(closed_ids[1].as_str()));
    assert!(store.pending_afternoon_backup().unwrap().is_none());
    let mut archived_closed_counts = Vec::new();
    for (index, archive) in archives.iter().enumerate() {
        let extracted = dir.path().join(format!("verified-{index}"));
        backup::unpack(archive, &extracted).unwrap();
        let archived = connect(&extracted.join("data.sqlite")).unwrap();
        archived_closed_counts.push(archived.query_row("SELECT COUNT(*) FROM cash_sessions WHERE shift='tarde' AND closed_at IS NOT NULL", [], |row| row.get::<_, i64>(0)).unwrap());
    }
    assert_eq!(archived_closed_counts, [2, 2]);
    store.automatic_backup().unwrap();
    assert_eq!(backup_files(&destination).len(), 2);
    // Simulate termination after verified files were published but before the device marker survived.
    store.control().unwrap().execute("DELETE FROM device WHERE key='last_afternoon_backup_session_id'", []).unwrap();
    assert_eq!(store.pending_afternoon_backup().unwrap().as_deref(), Some(closed_ids[0].as_str()));
    store.automatic_backup().unwrap();
    assert_eq!(backup_files(&destination).len(), 2);
    assert_eq!(store.device("last_afternoon_backup_session_id").unwrap().as_deref(), Some(closed_ids[1].as_str()));
}

#[test]
fn backup_worker_retries_failed_afternoon_copy_after_store_restart() {
    let (dir, store) = store();
    let destination = dir.path().join("disconnected-destination");
    store.set_device("backup_destination", destination.to_str().unwrap()).unwrap();
    store.set_backup_mode("after_evening_shift").unwrap();
    let opened = sales::cash_action(&store, "cash_open", &json!({"request_key":"backup-retry-open","amount":"0","business_date":"2026-09-28","shift":"tarde"})).unwrap();
    let close = json!({"request_key":"backup-retry-close","amount":"0","business_date":"2026-09-28","shift":"tarde"});
    let confirmed = sales::cash_action(&store, "cash_close", &close).unwrap();
    store.automatic_backup().unwrap();
    assert!(store.snapshot().unwrap()["backup_error"].as_str().unwrap().contains("destino"));
    assert_eq!(store.pending_afternoon_backup().unwrap().as_deref(), opened["id"].as_str());
    assert_eq!(store.device("last_afternoon_backup_session_id").unwrap(), None);
    assert_eq!(sales::cash_action(&store, "cash_close", &close).unwrap(), confirmed);
    let closed_before: String = store.conn().unwrap().query_row("SELECT closed_at FROM cash_sessions WHERE id=?1", [opened["id"].as_str().unwrap()], |row| row.get(0)).unwrap();
    drop(store);

    fs::create_dir(&destination).unwrap();
    let reopened = Store::open(&dir.path().join("app")).unwrap();
    assert_eq!(reopened.pending_afternoon_backup().unwrap().as_deref(), opened["id"].as_str());
    reopened.automatic_backup().unwrap();
    assert_eq!(backup_files(&destination).len(), 1);
    assert_eq!(reopened.device("last_afternoon_backup_session_id").unwrap().as_deref(), opened["id"].as_str());
    assert_eq!(reopened.snapshot().unwrap()["backup_error"], "");
    assert_eq!(reopened.conn().unwrap().query_row("SELECT closed_at FROM cash_sessions WHERE id=?1", [opened["id"].as_str().unwrap()], |row| row.get::<_, String>(0)).unwrap(), closed_before);
    reopened.automatic_backup().unwrap();
    assert_eq!(backup_files(&destination).len(), 1);
}

#[test]
fn backup_worker_disabled_mode_skips_automatic_copies_but_allows_manual_backup() {
    let (dir, store) = store();
    let destination = dir.path().join("disabled-destination");
    fs::create_dir(&destination).unwrap();
    store.set_device("backup_destination", destination.to_str().unwrap()).unwrap();
    store.set_backup_mode("disabled").unwrap();
    sales::cash_action(&store, "cash_open", &json!({"request_key":"backup-disabled-open","amount":"0","business_date":"2026-09-28","shift":"tarde"})).unwrap();
    sales::cash_action(&store, "cash_close", &json!({"request_key":"backup-disabled-close","amount":"0","business_date":"2026-09-28","shift":"tarde"})).unwrap();
    store.automatic_backup().unwrap();
    assert!(backup_files(&destination).is_empty());
    assert!(store.device("last_backup").unwrap().is_none());
    let manual = store.backup(&destination, true).unwrap();
    assert!(manual.is_file());
    store.automatic_backup().unwrap();
    assert_eq!(backup_files(&destination).len(), 1);
}

#[test]
fn backup_worker_default_24_hour_mode_keeps_interval_and_does_not_duplicate() {
    let (dir, store) = store();
    let destination = dir.path().join("daily-destination");
    fs::create_dir(&destination).unwrap();
    store.set_device("backup_destination", destination.to_str().unwrap()).unwrap();
    assert!(store.device("backup_mode").unwrap().is_none());
    store.automatic_backup().unwrap();
    assert_eq!(backup_files(&destination).len(), 1);
    store.automatic_backup().unwrap();
    assert_eq!(backup_files(&destination).len(), 1);
    sales::cash_action(&store, "cash_open", &json!({"request_key":"backup-daily-open","amount":"0","business_date":"2026-09-28","shift":"tarde"})).unwrap();
    sales::cash_action(&store, "cash_close", &json!({"request_key":"backup-daily-close","amount":"0","business_date":"2026-09-28","shift":"tarde"})).unwrap();
    store.automatic_backup().unwrap();
    assert_eq!(backup_files(&destination).len(), 1);
    assert!(store.device("last_afternoon_backup_session_id").unwrap().is_none());
    store.set_device("last_backup", "{\"time\":0}").unwrap();
    store.automatic_backup().unwrap();
    assert_eq!(backup_files(&destination).len(), 2);
}

#[test]
fn native_print_request_requires_an_active_admin_session() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let password = "synthetic-print-password";
    assert!(runtime.execute("print_report", json!({})).is_err());
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":password})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":password})).unwrap();
    runtime.execute("user_create_employee", json!({"username":"worker","password":password})).unwrap();
    assert_eq!(runtime.execute("print_report", json!({})).unwrap(), json!({"ok":true}));
    runtime.execute("auth_login", json!({"username":"worker","password":password})).unwrap();
    assert_eq!(runtime.execute("print_report", json!({"role":"Admin"})).unwrap_err().to_string(), "Operación no permitida");
    runtime.execute("auth_logout", json!({})).unwrap();
    assert!(runtime.execute("print_report", json!({})).is_err());
    assert_eq!(count(&runtime.store, "sales"), 0);
    assert_eq!(count(&runtime.store, "products"), 0);
}

#[test]
fn stock_history_report_returns_all_records_over_snapshot_limit_and_includes_date_edges() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let password = "stock-history-password";
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":password})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":password})).unwrap();
    let product_id = product(&runtime.store, "STOCK-REPORT", "unidad", "1,00", "0");
    {
        let mut c = runtime.store.conn().unwrap();
        let tx = c.transaction().unwrap();
        {
            let mut insert = tx.prepare("INSERT INTO stock_movements(id,product_id,quantity,kind,reason,reference,created_at) VALUES(?1,?2,1000,'entrada','Reporte',?1,?3)").unwrap();
            for (index, date) in std::iter::once("2026-09-24 23:59:59")
                .chain((0..501).map(|i| if i == 0 { "2026-09-25 00:00:00" } else { "2026-09-25 12:00:00" }))
                .chain((0..1499).map(|i| if i == 1498 { "2026-09-26 23:59:59" } else { "2026-09-26 12:00:00" }))
                .chain(["2026-09-27 00:00:00", "2026-09-28 00:00:00"])
                .enumerate()
            {
                insert.execute(rusqlite::params![format!("history-{index}"), product_id, date]).unwrap();
            }
        }
        tx.commit().unwrap();
    }
    assert_eq!(runtime.execute("snapshot", json!({})).unwrap()["movements"].as_array().unwrap().len(), 500);
    let report = runtime.execute("stock_history_report", json!({"from_date":"2026-09-25","to_date":"2026-09-26"})).unwrap();
    assert_eq!(report["total"], 2_000);
    let movements = report["movements"].as_array().unwrap();
    assert_eq!(movements.len(), 2_000);
    assert!(movements.iter().any(|row| row["created_at"] == "2026-09-25 00:00:00"));
    assert!(movements.iter().any(|row| row["created_at"] == "2026-09-26 23:59:59"));
    assert!(!movements.iter().any(|row| row["created_at"] == "2026-09-24 23:59:59" || row["created_at"] == "2026-09-27 00:00:00"));
    assert_eq!(movements[0]["name"], "Producto STOCK-REPORT");
    assert_eq!(runtime.execute("stock_history_report", json!({"from_date":"2026-09-25","to_date":"2026-09-25"})).unwrap()["total"], 501);
    let error = runtime.execute("stock_history_report", json!({"from_date":"2026-09-25","to_date":"2026-09-27"})).unwrap_err().to_string();
    assert!(error.contains("2001") && error.contains("2000") && error.contains("Reduce el rango"), "{error}");
    assert_eq!(runtime.execute("stock_history_report", json!({"from_date":"2026-09-23","to_date":"2026-09-23"})).unwrap()["total"], 0);
    for payload in [json!({}),json!({"from_date":"2026-09-26","to_date":"2026-09-25"}),json!({"from_date":"2026-02-30","to_date":"2026-03-01"})] {
        assert!(runtime.execute("stock_history_report", payload).is_err());
    }
}

#[test]
fn stock_history_report_denies_employee_even_with_forged_admin_role() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let password = "stock-history-password";
    assert!(runtime.execute("stock_history_report", json!({"from_date":"2026-09-25","to_date":"2026-09-26"})).is_err());
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":password})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":password})).unwrap();
    runtime.execute("user_create_employee", json!({"username":"worker","password":password})).unwrap();
    runtime.execute("auth_login", json!({"username":"worker","password":password})).unwrap();
    assert_eq!(runtime.execute("stock_history_report", json!({"from_date":"2026-09-25","to_date":"2026-09-26","role":"Admin"})).unwrap_err().to_string(), "Operación no permitida");
}

#[test]
fn sales_print_report_includes_all_sales_lines_and_associated_returns_over_snapshot_limit() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let password = "sales-print-password";
    let admin = runtime.execute("admin_bootstrap", json!({"username":"owner","password":password})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":password})).unwrap();
    let admin_id = admin["id"].as_str().unwrap();
    {
        let mut c = runtime.store.conn().unwrap();
        let tx = c.transaction().unwrap();
        tx.execute("INSERT INTO products(id,code,name,category,price,cost,unit,stock) VALUES('report-product','REPORT','Producto','Prueba',100,50,'unidad',0)", []).unwrap();
        tx.execute("INSERT INTO cash_sessions(id,opening) VALUES('report-cash',0)", []).unwrap();
        for (sale_id, date) in [("before","2026-04-30 23:59:59"),("first","2026-05-01 00:00:00"),("last","2026-05-31 23:59:59"),("after","2026-06-01 00:00:00")] {
            tx.execute("INSERT INTO sales(id,request_key,created_at,total,payment,session_id) VALUES(?1,?1,?2,200,'efectivo','report-cash')", rusqlite::params![sale_id,date]).unwrap();
            for line in 0..2 {
                tx.execute("INSERT INTO sale_lines(id,sale_id,product_id,description,code,price,quantity,total,returned) VALUES(?1,?2,'report-product','Producto','REPORT',100,1000,100,?3)", rusqlite::params![format!("{sale_id}-line-{line}"),sale_id,if sale_id=="first" && line==0 { 500 } else { 0 }]).unwrap();
            }
        }
        for index in 0..203 {
            let sale_id = format!("middle-{index}");
            tx.execute("INSERT INTO sales(id,request_key,created_at,total,payment,session_id) VALUES(?1,?1,'2026-05-15 12:00:00',200,'tarjeta_debito','report-cash')", [&sale_id]).unwrap();
            for line in 0..2 {
                tx.execute("INSERT INTO sale_lines(id,sale_id,product_id,description,code,price,quantity,total) VALUES(?1,?2,'report-product','Producto','REPORT',100,1000,100)", rusqlite::params![format!("{sale_id}-line-{line}"),sale_id]).unwrap();
            }
        }
        for (return_id,sale_id,date,line_id) in [("outside-return","before","2026-05-02 12:00:00","before-line-0"),("late-return","first","2026-06-02 12:00:00","first-line-0"),("reversed-return","last","2026-05-31 23:59:59","last-line-0")] {
            tx.execute("INSERT INTO returns(id,request_key,sale_id,created_at,reason,total,actor_user_id) VALUES(?1,?1,?2,?3,'Prueba',50,?4)", rusqlite::params![return_id,sale_id,date,admin_id]).unwrap();
            tx.execute("INSERT INTO return_lines(id,return_id,sale_line_id,quantity,total) VALUES(?1,?2,?3,500,50)", rusqlite::params![format!("{return_id}-line"),return_id,line_id]).unwrap();
        }
        tx.execute("INSERT INTO return_reversals(id,request_key,return_id,actor_user_id,reason) VALUES('reversal','reversal-key','reversed-return',?1,'Prueba')", [admin_id]).unwrap();
        tx.commit().unwrap();
    }
    assert_eq!(runtime.execute("snapshot", json!({})).unwrap()["sales"].as_array().unwrap().len(), 200);
    let report = runtime.execute("sales_print_report", json!({"from_date":"2026-05-01","to_date":"2026-05-31"})).unwrap();
    assert_eq!(report["from_date"], "2026-05-01");
    assert_eq!(report["to_date"], "2026-05-31");
    assert_eq!(report["total"], 205);
    assert_eq!(report["total_lines"], 410);
    assert_eq!(report["total_returns"], 2);
    assert_eq!(report["total_return_lines"], 2);
    let sales = report["sales"].as_array().unwrap();
    let lines = report["sale_lines"].as_array().unwrap();
    let returns = report["returns"].as_array().unwrap();
    let return_lines = report["return_lines"].as_array().unwrap();
    assert_eq!((sales.len(),lines.len(),returns.len(),return_lines.len()), (205,410,2,2));
    let sale_ids: std::collections::HashSet<_> = sales.iter().map(|row| row["id"].as_str().unwrap()).collect();
    assert!(sale_ids.contains("first") && sale_ids.contains("last"));
    assert!(!sale_ids.contains("before") && !sale_ids.contains("after"));
    assert!(lines.iter().all(|row| sale_ids.contains(row["sale_id"].as_str().unwrap())));
    assert_eq!(lines.iter().filter(|row| row["sale_id"]=="first").count(),2);
    assert_eq!(lines.iter().map(|row| row["total"].as_i64().unwrap()).sum::<i64>(),41_000);
    assert!(returns.iter().any(|row| row["id"]=="late-return" && row["status"]=="active" && row["created_at"]=="2026-06-02 12:00:00"));
    assert!(returns.iter().any(|row| row["id"]=="reversed-return" && row["status"]=="reversed" && !row["reversed_at"].is_null()));
    assert!(!returns.iter().any(|row| row["id"]=="outside-return"));
    assert!(return_lines.iter().all(|row| returns.iter().any(|item| item["id"]==row["return_id"])));
    assert!(!report.to_string().contains("request_key"));
    for payload in [json!({}),json!({"from_date":"2026-05-31","to_date":"2026-05-01"}),json!({"from_date":"2026-02-30","to_date":"2026-03-01"})] {
        assert!(runtime.execute("sales_print_report",payload).is_err());
    }
}

#[test]
fn sales_print_report_rejects_excessive_range_and_employee_role_forgery() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let password = "sales-print-password";
    assert!(runtime.execute("sales_print_report", json!({"from_date":"2026-05-01","to_date":"2026-05-31"})).is_err());
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":password})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":password})).unwrap();
    runtime.execute("user_create_employee", json!({"username":"worker","password":password})).unwrap();
    {
        let mut c = runtime.store.conn().unwrap();
        let tx = c.transaction().unwrap();
        tx.execute("INSERT INTO cash_sessions(id,opening) VALUES('report-limit-cash',0)", []).unwrap();
        for index in 0..2001 {
            let sale_id = format!("report-limit-{index}");
            tx.execute("INSERT INTO sales(id,request_key,created_at,total,payment,session_id) VALUES(?1,?1,'2026-05-15 12:00:00',0,'efectivo','report-limit-cash')", [&sale_id]).unwrap();
        }
        tx.commit().unwrap();
    }
    let error = runtime.execute("sales_print_report", json!({"from_date":"2026-05-01","to_date":"2026-05-31"})).unwrap_err().to_string();
    assert!(error.contains("2001") && error.contains("2000") && error.contains("Reduce el rango"), "{error}");
    assert_eq!(runtime.execute("sales_print_report", json!({"from_date":"2026-05-16","to_date":"2026-05-16"})).unwrap()["total"], 0);
    runtime.execute("auth_login", json!({"username":"worker","password":password})).unwrap();
    assert_eq!(runtime.execute("sales_print_report", json!({"from_date":"2026-05-16","to_date":"2026-05-16","role":"Admin"})).unwrap_err().to_string(), "Operación no permitida");
}

#[test]
fn sales_print_report_enforces_combined_record_limit_without_truncating_lines() {
    let (_dir, store) = store();
    {
        let mut c = store.conn().unwrap();
        let tx = c.transaction().unwrap();
        tx.execute("INSERT INTO products(id,code,name,category,price,cost,unit,stock) VALUES('limit-product','LIMIT','Producto','Prueba',1,0,'unidad',0)", []).unwrap();
        tx.execute("INSERT INTO cash_sessions(id,opening) VALUES('limit-cash',0)", []).unwrap();
        tx.execute("INSERT INTO sales(id,request_key,created_at,total,payment,session_id) VALUES('limit-sale','limit-sale','2026-05-15 12:00:00',9999,'efectivo','limit-cash')", []).unwrap();
        {
            let mut insert = tx.prepare("INSERT INTO sale_lines(id,sale_id,product_id,description,code,price,quantity,total) VALUES(?1,'limit-sale','limit-product','Producto','LIMIT',1,1000,1)").unwrap();
            for index in 0..9999 {
                insert.execute([format!("limit-line-{index}")]).unwrap();
            }
        }
        tx.commit().unwrap();
    }
    let query = json!({"from_date":"2026-05-15","to_date":"2026-05-15"});
    let within_limit = store.sales_print_report(&query).unwrap();
    assert_eq!(within_limit["total"], 1);
    assert_eq!(within_limit["total_lines"], 9999);
    assert_eq!(within_limit["sale_lines"].as_array().unwrap().len(), 9999);
    store.conn().unwrap().execute("INSERT INTO sale_lines(id,sale_id,product_id,description,code,price,quantity,total) VALUES('limit-line-9999','limit-sale','limit-product','Producto','LIMIT',1,1000,1)", []).unwrap();
    let error = store.sales_print_report(&query).unwrap_err().to_string();
    assert!(error.contains("10001") && error.contains("10000") && error.contains("Reduce el rango"), "{error}");
}

#[test]
fn percentage_adjustment_previews_and_confirms_only_the_selected_field() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":"percentage-test-password"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"percentage-test-password"})).unwrap();
    let saved = runtime.execute("product_save", json!({"request_key":"percentage-product","name":"Producto prueba","code":"PERCENT-1","barcode":"","category":"Prueba","price":"10,00","cost":"4,00","cash_price":"9,00","special_price":"8,00","unit":"unidad"})).unwrap();
    let product_id = saved["id"].as_str().unwrap();
    let amounts = |runtime: &Runtime| -> (i64, i64, Option<i64>, Option<i64>, i64) {
        runtime.store.conn().unwrap().query_row(
            "SELECT cost,price,cash_price,special_price,stock FROM products WHERE id=?1",
            [product_id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
        ).unwrap()
    };
    for (field, direction, original, expected) in [
        ("cost", "increase", 400, 440),
        ("price", "decrease", 1000, 900),
        ("cash_price", "increase", 900, 990),
        ("special_price", "decrease", 800, 720),
    ] {
        let before = amounts(&runtime);
        let operations_before = count(&runtime.store, "operations");
        let preview = runtime.execute("product_percentage_preview", json!({"product_id":product_id,"field":field,"percentage":"10","direction":direction})).unwrap();
        assert_eq!(preview["original_cents"], original);
        assert_eq!(preview["new_cents"], expected);
        assert_eq!(preview["currency"], "EUR");
        assert_eq!(amounts(&runtime), before, "preview mutated {field}");
        assert_eq!(count(&runtime.store, "operations"), operations_before);
        let request = json!({"product_id":product_id,"field":field,"percentage":"10","direction":direction,"original_cents":preview["original_cents"],"currency":preview["currency"],"request_key":format!("percentage-{field}")});
        let result = runtime.execute("product_percentage_confirm", request.clone()).unwrap();
        assert_eq!(result["new_cents"], expected);
        assert_eq!(runtime.execute("product_percentage_confirm", request).unwrap(), result);
        assert_eq!(count(&runtime.store, "operations"), operations_before + 1);
        let after = amounts(&runtime);
        match field {
            "cost" => assert_eq!(after, (expected, before.1, before.2, before.3, before.4)),
            "price" => assert_eq!(after, (before.0, expected, before.2, before.3, before.4)),
            "cash_price" => assert_eq!(after, (before.0, before.1, Some(expected), before.3, before.4)),
            "special_price" => assert_eq!(after, (before.0, before.1, before.2, Some(expected), before.4)),
            _ => unreachable!(),
        }
    }
    assert_eq!(count(&runtime.store, "sales"), 0);
    assert_eq!(count(&runtime.store, "sale_lines"), 0);
    assert_eq!(count(&runtime.store, "stock_movements"), 0);
}

#[test]
fn percentage_batch_updates_only_selected_products_and_field_once() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":"batch-percentage-password"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"batch-percentage-password"})).unwrap();
    let first = runtime.execute("product_save", json!({"request_key":"batch-first","name":"Alimento","code":"BATCH-A","barcode":"","category":"Prueba","price":"10,00","cost":"4,00","cash_price":"9,00","unit":"unidad"})).unwrap();
    let second = runtime.execute("product_save", json!({"request_key":"batch-second","name":"Arena","code":"BATCH-B","barcode":"","category":"Prueba","price":"20,00","cost":"8,00","cash_price":"18,00","unit":"unidad"})).unwrap();
    let third = runtime.execute("product_save", json!({"request_key":"batch-third","name":"Correa","code":"BATCH-C","barcode":"","category":"Prueba","price":"30,00","cost":"12,00","unit":"unidad"})).unwrap();
    let ids = json!([first["id"],second["id"]]);
    let before = runtime.store.snapshot().unwrap()["products"].clone();
    let operations_before = count(&runtime.store, "operations");
    let preview = runtime.execute("product_percentage_batch_preview", json!({"product_ids":ids,"field":"price","percentage":"10,5"})).unwrap();
    assert_eq!(preview["currency"], "EUR");
    assert_eq!(preview["direction"], "increase");
    assert_eq!(preview["items"].as_array().unwrap().len(), 2);
    assert_eq!((preview["items"][0]["original_cents"].as_i64(),preview["items"][0]["new_cents"].as_i64()), (Some(1000),Some(1105)));
    assert_eq!((preview["items"][1]["original_cents"].as_i64(),preview["items"][1]["new_cents"].as_i64()), (Some(2000),Some(2210)));
    assert_eq!(runtime.store.snapshot().unwrap()["products"], before);
    assert_eq!(count(&runtime.store, "operations"), operations_before);
    let request = json!({"product_ids":ids,"field":"price","percentage":"10,5","currency":preview["currency"],"items":preview["items"].as_array().unwrap().iter().map(|item| json!({"product_id":item["product_id"],"original_cents":item["original_cents"]})).collect::<Vec<_>>(),"request_key":"batch-confirm-once"});
    let result = runtime.execute("product_percentage_batch_confirm", request.clone()).unwrap();
    assert_eq!(result["direction"], "increase");
    assert_eq!(result["items"][0]["new_cents"], 1105);
    assert_eq!(result["items"][1]["new_cents"], 2210);
    assert_eq!(runtime.execute("product_percentage_batch_confirm", request).unwrap(), result);
    assert_eq!(count(&runtime.store, "operations"), operations_before+1);
    let amounts = |store: &Store, id: &str| store.conn().unwrap().query_row("SELECT cost,price,cash_price FROM products WHERE id=?1", [id], |r| Ok((r.get::<_, i64>(0)?,r.get::<_, i64>(1)?,r.get::<_, Option<i64>>(2)?))).unwrap();
    assert_eq!(amounts(&runtime.store, first["id"].as_str().unwrap()), (400,1105,Some(900)));
    assert_eq!(amounts(&runtime.store, second["id"].as_str().unwrap()), (800,2210,Some(1800)));
    assert_eq!(amounts(&runtime.store, third["id"].as_str().unwrap()), (1200,3000,None));
    assert_eq!(count(&runtime.store, "sales"), 0);
    assert_eq!(count(&runtime.store, "stock_movements"), 0);

    let cost_preview = runtime.execute("product_percentage_batch_preview", json!({"product_ids":[first["id"],second["id"]],"field":"cost","direction":"increase","percentage":"25"})).unwrap();
    let cost_request = json!({"product_ids":[first["id"],second["id"]],"field":"cost","direction":"increase","percentage":"25","currency":cost_preview["currency"],"items":cost_preview["items"].as_array().unwrap().iter().map(|item| json!({"product_id":item["product_id"],"original_cents":item["original_cents"]})).collect::<Vec<_>>(),"request_key":"batch-cost-once"});
    runtime.execute("product_percentage_batch_confirm", cost_request).unwrap();
    assert_eq!(amounts(&runtime.store, first["id"].as_str().unwrap()), (500,1105,Some(900)));
    assert_eq!(amounts(&runtime.store, second["id"].as_str().unwrap()), (1000,2210,Some(1800)));
    let cash_preview = runtime.execute("product_percentage_batch_preview", json!({"product_ids":[first["id"],second["id"]],"field":"cash_price","percentage":"10"})).unwrap();
    let cash_request = json!({"product_ids":[first["id"],second["id"]],"field":"cash_price","percentage":"10","currency":cash_preview["currency"],"items":cash_preview["items"].as_array().unwrap().iter().map(|item| json!({"product_id":item["product_id"],"original_cents":item["original_cents"]})).collect::<Vec<_>>(),"request_key":"batch-cash-once"});
    runtime.execute("product_percentage_batch_confirm", cash_request).unwrap();
    assert_eq!(amounts(&runtime.store, first["id"].as_str().unwrap()), (500,1105,Some(990)));
    assert_eq!(amounts(&runtime.store, second["id"].as_str().unwrap()), (1000,2210,Some(1980)));
}

// Run explicitly with --ignored --nocapture. The Store lives in a TempDir, never
// in the desktop application's data directory. Timings are diagnostic, not gates.
#[test]
#[ignore]
fn measure_large_synthetic_product_snapshot() {
    const PRODUCT_COUNT: usize = 3_000;
    let (_dir, store) = store();
    {
        let mut c = store.conn().unwrap();
        let tx = c.transaction().unwrap();
        {
            let mut insert = tx.prepare("INSERT INTO products(id,code,name,category,price,cost,unit,stock) VALUES(?1,?2,?3,'Medición',1000,400,'unidad',1000)").unwrap();
            for index in 0..PRODUCT_COUNT {
                let key = format!("perf-{index:05}");
                insert.execute(rusqlite::params![key, key, format!("Producto {index:05}")]).unwrap();
            }
        }
        tx.commit().unwrap();
    }
    for sample in 1..=3 {
        let started = Instant::now();
        let queried = rows(&store.conn().unwrap(), "SELECT * FROM products ORDER BY name").unwrap();
        let query_ms = started.elapsed().as_secs_f64() * 1_000.0;
        assert_eq!(queried.len(), PRODUCT_COUNT);

        let started = Instant::now();
        let snapshot = store.snapshot().unwrap();
        let snapshot_ms = started.elapsed().as_secs_f64() * 1_000.0;
        assert_eq!(snapshot["products"].as_array().unwrap().len(), PRODUCT_COUNT);

        let started = Instant::now();
        let encoded = serde_json::to_vec(&snapshot).unwrap();
        let encode_ms = started.elapsed().as_secs_f64() * 1_000.0;
        let started = Instant::now();
        let decoded: Value = serde_json::from_slice(&encoded).unwrap();
        let decode_ms = started.elapsed().as_secs_f64() * 1_000.0;
        assert_eq!(decoded["products"].as_array().unwrap().len(), PRODUCT_COUNT);
        eprintln!("synthetic_snapshot sample={sample} products={PRODUCT_COUNT} bytes={} query_ms={query_ms:.2} snapshot_ms={snapshot_ms:.2} encode_ms={encode_ms:.2} decode_ms={decode_ms:.2}", encoded.len());
    }
}

#[test]
fn percentage_batch_decreases_each_allowed_field_and_replays_once() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":"batch-decrease-password"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"batch-decrease-password"})).unwrap();
    let first = runtime.execute("product_save", json!({"request_key":"batch-decrease-first","name":"Alimento","code":"BATCH-DOWN-A","barcode":"","category":"Prueba","price":"10,00","cost":"4,00","cash_price":"9,00","unit":"unidad"})).unwrap();
    let second = runtime.execute("product_save", json!({"request_key":"batch-decrease-second","name":"Arena","code":"BATCH-DOWN-B","barcode":"","category":"Prueba","price":"20,00","cost":"8,00","cash_price":"18,00","unit":"unidad"})).unwrap();
    let ids = json!([first["id"],second["id"]]);
    let amounts = |store: &Store, id: &str| store.conn().unwrap().query_row("SELECT cost,price,cash_price FROM products WHERE id=?1", [id], |r| Ok((r.get::<_, i64>(0)?,r.get::<_, i64>(1)?,r.get::<_, Option<i64>>(2)?))).unwrap();
    for (field, percentage, expected_first, expected_second) in [
        ("price", "10", (400,900,Some(900)), (800,1800,Some(1800))),
        ("cost", "25", (300,900,Some(900)), (600,1800,Some(1800))),
        ("cash_price", "100", (300,900,Some(0)), (600,1800,Some(0))),
    ] {
        let preview = runtime.execute("product_percentage_batch_preview", json!({"product_ids":ids,"field":field,"direction":"decrease","percentage":percentage})).unwrap();
        assert_eq!(preview["direction"], "decrease");
        assert_eq!(preview["currency"], "EUR");
        let request = json!({"product_ids":ids,"field":field,"direction":"decrease","percentage":percentage,"currency":preview["currency"],"items":preview["items"].as_array().unwrap().iter().map(|item| json!({"product_id":item["product_id"],"original_cents":item["original_cents"]})).collect::<Vec<_>>(),"request_key":format!("batch-decrease-{field}")});
        let result = runtime.execute("product_percentage_batch_confirm", request.clone()).unwrap();
        assert_eq!(result["direction"], "decrease");
        assert_eq!(result["items"].as_array().unwrap().iter().map(|item| item["new_cents"].clone()).collect::<Vec<_>>(), preview["items"].as_array().unwrap().iter().map(|item| item["new_cents"].clone()).collect::<Vec<_>>());
        assert_eq!(runtime.execute("product_percentage_batch_confirm", request).unwrap(), result);
        assert_eq!(amounts(&runtime.store, first["id"].as_str().unwrap()), expected_first);
        assert_eq!(amounts(&runtime.store, second["id"].as_str().unwrap()), expected_second);
    }
    assert_eq!(count(&runtime.store, "sales"), 0);
    assert_eq!(count(&runtime.store, "stock_movements"), 0);
}

#[test]
fn percentage_batch_rejects_invalid_stale_and_partial_updates() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":"batch-atomic-password"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"batch-atomic-password"})).unwrap();
    let first = runtime.execute("product_save", json!({"request_key":"batch-atomic-first","name":"Alimento","code":"BATCH-ATOMIC-A","barcode":"","category":"Prueba","price":"10,00","cost":"4,00","unit":"unidad"})).unwrap();
    let second = runtime.execute("product_save", json!({"request_key":"batch-atomic-second","name":"Arena","code":"BATCH-ATOMIC-B","barcode":"","category":"Prueba","price":"20,00","cost":"8,00","unit":"unidad"})).unwrap();
    let ids = json!([first["id"],second["id"]]);
    for invalid in [json!({"product_ids":[],"field":"price","percentage":"10"}),json!({"product_ids":[first["id"],first["id"]],"field":"price","percentage":"10"}),json!({"product_ids":ids,"field":"special_price","percentage":"10"}),json!({"product_ids":ids,"field":"price","percentage":"0"}),json!({"product_ids":ids,"field":"price","direction":"decrease","percentage":"-1"}),json!({"product_ids":ids,"field":"price","direction":"decrease","percentage":"100,000001"}),json!({"product_ids":ids,"field":"price","direction":"sideways","percentage":"10"}),json!({"product_ids":ids,"field":"price","direction":null,"percentage":"10"})] {
        assert!(runtime.execute("product_percentage_batch_preview", invalid).is_err());
    }
    assert!(runtime.execute("product_percentage_batch_preview", json!({"product_ids":ids,"field":"cash_price","percentage":"10"})).is_err());
    assert!(runtime.execute("product_percentage_batch_preview", json!({"product_ids":ids,"field":"cash_price","direction":"decrease","percentage":"10"})).is_err());
    let preview = runtime.execute("product_percentage_batch_preview", json!({"product_ids":ids,"field":"price","direction":"decrease","percentage":"10"})).unwrap();
    let request = |key: &str| json!({"product_ids":ids,"field":"price","direction":"decrease","percentage":"10","currency":preview["currency"],"items":preview["items"].as_array().unwrap().iter().map(|item| json!({"product_id":item["product_id"],"original_cents":item["original_cents"]})).collect::<Vec<_>>(),"request_key":key});
    let mut invalid_direction = request("batch-invalid-direction");
    invalid_direction["direction"] = json!("sideways");
    assert!(runtime.execute("product_percentage_batch_confirm", invalid_direction).is_err());
    for invalid_percentage in ["-1", "100,000001"] {
        let mut invalid = request("batch-invalid-percentage");
        invalid["percentage"] = json!(invalid_percentage);
        assert!(runtime.execute("product_percentage_batch_confirm", invalid).is_err());
    }
    runtime.store.conn().unwrap().execute("UPDATE products SET price=2100 WHERE id=?1", [second["id"].as_str().unwrap()]).unwrap();
    assert!(runtime.execute("product_percentage_batch_confirm", request("batch-stale")).unwrap_err().to_string().contains("caducado"));
    let amount = |store: &Store, id: &str| store.conn().unwrap().query_row("SELECT price FROM products WHERE id=?1", [id], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(amount(&runtime.store, first["id"].as_str().unwrap()), 1000);
    assert_eq!(amount(&runtime.store, second["id"].as_str().unwrap()), 2100);
    let fresh = runtime.execute("product_percentage_batch_preview", json!({"product_ids":ids,"field":"price","direction":"decrease","percentage":"10"})).unwrap();
    let atomic_request = json!({"product_ids":ids,"field":"price","direction":"decrease","percentage":"10","currency":fresh["currency"],"items":fresh["items"].as_array().unwrap().iter().map(|item| json!({"product_id":item["product_id"],"original_cents":item["original_cents"]})).collect::<Vec<_>>(),"request_key":"batch-trigger-failure"});
    runtime.store.conn().unwrap().execute_batch(&format!("CREATE TRIGGER reject_batch_second BEFORE UPDATE OF price ON products WHEN NEW.id='{}' BEGIN SELECT RAISE(ABORT,'test failure'); END;", second["id"].as_str().unwrap())).unwrap();
    assert!(runtime.execute("product_percentage_batch_confirm", atomic_request).is_err());
    assert_eq!(amount(&runtime.store, first["id"].as_str().unwrap()), 1000);
    assert_eq!(amount(&runtime.store, second["id"].as_str().unwrap()), 2100);
    runtime.store.conn().unwrap().execute_batch("DROP TRIGGER reject_batch_second").unwrap();
    runtime.execute("config", json!({"shop_name":"Tienda de prueba","currency":"ARS","quantity_decimals":3})).unwrap();
    assert!(runtime.execute("product_percentage_batch_confirm", request("batch-currency-stale")).unwrap_err().to_string().contains("caducado"));
    runtime.execute("user_create_employee", json!({"username":"worker","password":"batch-atomic-password"})).unwrap();
    runtime.execute("auth_login", json!({"username":"worker","password":"batch-atomic-password"})).unwrap();
    for (kind, payload) in [("product_percentage_batch_preview",json!({"product_ids":ids,"field":"price","direction":"decrease","percentage":"10","role":"Admin"})),("product_percentage_batch_confirm",json!({"product_ids":ids,"field":"price","direction":"decrease","percentage":"10","currency":"ARS","items":[],"request_key":"batch-forged","role":"Admin"}))] {
        assert_eq!(runtime.execute(kind, payload).unwrap_err().to_string(), "Operación no permitida");
    }
    assert_eq!(amount(&runtime.store, first["id"].as_str().unwrap()), 1000);
    assert_eq!(amount(&runtime.store, second["id"].as_str().unwrap()), 2100);
}

#[test]
fn percentage_adjustment_rejects_stale_amount_currency_null_and_forged_role() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":"percentage-test-password"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"percentage-test-password"})).unwrap();
    let saved = runtime.execute("product_save", json!({"request_key":"percentage-null-product","name":"Producto prueba","code":"PERCENT-NULL","barcode":"","category":"Prueba","price":"10,00","cost":"4,00","unit":"unidad"})).unwrap();
    let product_id = saved["id"].as_str().unwrap();
    let preview_request = json!({"product_id":product_id,"field":"price","percentage":"10","direction":"increase"});
    let preview = runtime.execute("product_percentage_preview", preview_request.clone()).unwrap();
    let confirm = |preview: &Value, key: &str| json!({"product_id":product_id,"field":"price","percentage":"10","direction":"increase","original_cents":preview["original_cents"],"currency":preview["currency"],"request_key":key});
    runtime.store.conn().unwrap().execute("UPDATE products SET price=1100 WHERE id=?1", [product_id]).unwrap();
    assert!(runtime.execute("product_percentage_confirm", confirm(&preview, "stale-amount")).unwrap_err().to_string().contains("caducado"));
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT price FROM products WHERE id=?1", [product_id], |row| row.get::<_, i64>(0)).unwrap(), 1100);
    let current = runtime.execute("product_percentage_preview", preview_request).unwrap();
    runtime.execute("config", json!({"shop_name":"Tienda de prueba","currency":"ARS","quantity_decimals":3})).unwrap();
    assert!(runtime.execute("product_percentage_confirm", confirm(&current, "stale-currency")).unwrap_err().to_string().contains("caducado"));
    for field in ["cash_price", "special_price"] {
        let request = json!({"product_id":product_id,"field":field,"percentage":"10","direction":"increase"});
        assert!(runtime.execute("product_percentage_preview", request.clone()).unwrap_err().to_string().contains("no tiene un importe"));
        let mut confirmation = request;
        confirmation["original_cents"] = json!(0);
        confirmation["currency"] = json!("ARS");
        confirmation["request_key"] = json!(format!("null-{field}"));
        assert!(runtime.execute("product_percentage_confirm", confirmation).unwrap_err().to_string().contains("no tiene un importe"));
    }
    runtime.execute("user_create_employee", json!({"username":"worker","password":"percentage-test-password"})).unwrap();
    runtime.execute("auth_login", json!({"username":"worker","password":"percentage-test-password"})).unwrap();
    let before: (i64, Option<i64>, Option<i64>) = runtime.store.conn().unwrap().query_row("SELECT price,cash_price,special_price FROM products WHERE id=?1", [product_id], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?))).unwrap();
    let attempts = count(&runtime.store, "operations");
    let forged_preview = json!({"product_id":product_id,"field":"price","percentage":"10","direction":"increase","role":"Admin"});
    let mut forged_confirm = confirm(&current, "forged-confirm");
    forged_confirm["role"] = json!("Admin");
    for (kind, request) in [("product_percentage_preview", forged_preview), ("product_percentage_confirm", forged_confirm)] {
        assert_eq!(runtime.execute(kind, request).unwrap_err().to_string(), "Operación no permitida");
    }
    let after: (i64, Option<i64>, Option<i64>) = runtime.store.conn().unwrap().query_row("SELECT price,cash_price,special_price FROM products WHERE id=?1", [product_id], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?))).unwrap();
    assert_eq!(after, before);
    assert_eq!(count(&runtime.store, "operations"), attempts);
}

#[test]
fn percentage_adjustment_preserves_old_sale_and_updates_new_sale_and_inventory_capital() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":"percentage-history-password"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"percentage-history-password"})).unwrap();
    let product = runtime.execute("product_save", json!({"request_key":"percentage-history-product","name":"Alimento","code":"PERCENT-HISTORY","barcode":"","category":"Prueba","price":"10,00","cost":"4,00","cash_price":"9,00","special_price":"8,00","unit":"unidad"})).unwrap();
    let product_id = product["id"].as_str().unwrap();
    runtime.execute("stock_adjust", json!({"request_key":"percentage-history-stock","product_id":product_id,"quantity":"3","kind":"entrada","reason":"Recepción"})).unwrap();
    runtime.execute("cash_open", json!({"request_key":"percentage-history-open","amount":"0,00","business_date":"2026-09-26","shift":"manana"})).unwrap();
    let sell = |runtime: &mut Runtime, key: &str| runtime.execute("sale", json!({"request_key":key,"payment":"transferencia","lines":[{"product_id":product_id,"quantity":"1","price_mode":"venta"}]})).unwrap();
    let previous_sale = sell(&mut runtime, "percentage-sale-before");
    let previous_line: (i64, i64, i64, i64) = runtime.store.conn().unwrap().query_row(
        "SELECT price,cost,quantity,total FROM sale_lines WHERE sale_id=?1",
        [previous_sale["id"].as_str().unwrap()], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?)),
    ).unwrap();
    assert_eq!(previous_sale["total"], 1000);
    assert_eq!(previous_line, (1000, 400, 1000, 1000));
    assert_eq!(runtime.store.snapshot().unwrap()["inventory_capital"], "800");

    let price_preview = runtime.execute("product_percentage_preview", json!({"product_id":product_id,"field":"price","percentage":"10","direction":"increase"})).unwrap();
    assert_eq!(price_preview["new_cents"], 1100);
    runtime.execute("product_percentage_confirm", json!({"product_id":product_id,"field":"price","percentage":"10","direction":"increase","original_cents":price_preview["original_cents"],"currency":price_preview["currency"],"request_key":"percentage-history-price"})).unwrap();
    let after_price = runtime.store.snapshot().unwrap();
    let row = after_price["products"].as_array().unwrap().iter().find(|row| row["id"] == product_id).unwrap();
    assert_eq!((row["price"].as_i64(),row["cost"].as_i64(),row["cash_price"].as_i64(),row["special_price"].as_i64(),row["stock"].as_i64()), (Some(1100),Some(400),Some(900),Some(800),Some(2000)));
    assert_eq!(after_price["inventory_capital"], "800");
    assert_eq!(after_price["sales"].as_array().unwrap().iter().find(|sale| sale["id"] == previous_sale["id"]).unwrap()["total"], 1000);
    assert_eq!(after_price["sale_lines"].as_array().unwrap().iter().find(|line| line["sale_id"] == previous_sale["id"]).unwrap()["price"], 1000);

    let new_sale = sell(&mut runtime, "percentage-sale-after");
    let new_line: (i64, i64, i64, i64) = runtime.store.conn().unwrap().query_row(
        "SELECT price,cost,quantity,total FROM sale_lines WHERE sale_id=?1",
        [new_sale["id"].as_str().unwrap()], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?)),
    ).unwrap();
    assert_eq!(new_sale["total"], 1100);
    assert_eq!(new_line, (1100, 400, 1000, 1100));
    assert_eq!(runtime.store.snapshot().unwrap()["inventory_capital"], "400");

    let cost_preview = runtime.execute("product_percentage_preview", json!({"product_id":product_id,"field":"cost","percentage":"25","direction":"increase"})).unwrap();
    assert_eq!(cost_preview["new_cents"], 500);
    runtime.execute("product_percentage_confirm", json!({"product_id":product_id,"field":"cost","percentage":"25","direction":"increase","original_cents":cost_preview["original_cents"],"currency":cost_preview["currency"],"request_key":"percentage-history-cost"})).unwrap();
    let after_cost = runtime.store.snapshot().unwrap();
    let row = after_cost["products"].as_array().unwrap().iter().find(|row| row["id"] == product_id).unwrap();
    assert_eq!((row["price"].as_i64(),row["cost"].as_i64(),row["cash_price"].as_i64(),row["special_price"].as_i64(),row["stock"].as_i64()), (Some(1100),Some(500),Some(900),Some(800),Some(1000)));
    assert_eq!(after_cost["inventory_capital"], "500");
    for (sale, price) in [(&previous_sale, 1000), (&new_sale, 1100)] {
        let line = after_cost["sale_lines"].as_array().unwrap().iter().find(|line| line["sale_id"] == sale["id"]).unwrap();
        assert_eq!((line["price"].as_i64(),line["cost"].as_i64(),line["total"].as_i64()), (Some(price),Some(400),Some(price)));
        assert_eq!(after_cost["sales"].as_array().unwrap().iter().find(|row| row["id"] == sale["id"]).unwrap()["total"], price);
    }
    assert_eq!(count(&runtime.store, "sales"), 2);
    assert_eq!(count(&runtime.store, "sale_lines"), 2);
}

#[test]
fn percentage_adjustment_uses_configured_currency_for_ars_and_other_rounding() {
    for (currency, expected) in [("ARS", 10_100), ("EUR", 10_000)] {
        let (_dir, store) = store();
        store.save_config(&json!({"shop_name":"Tienda de prueba","currency":currency,"quantity_decimals":3})).unwrap();
        let mut runtime = Runtime::new(store);
        runtime.execute("admin_bootstrap", json!({"username":"owner","password":"percentage-rounding-password"})).unwrap();
        runtime.execute("auth_login", json!({"username":"owner","password":"percentage-rounding-password"})).unwrap();
        let saved = runtime.execute("product_save", json!({"request_key":"rounding-product","name":"Producto","code":"ROUND-1","barcode":"","category":"Prueba","price":"100,00","cost":"1,00","unit":"unidad"})).unwrap();
        let product_id = saved["id"].as_str().unwrap();
        let preview = runtime.execute("product_percentage_preview", json!({"product_id":product_id,"field":"price","percentage":"0,000001","direction":"increase"})).unwrap();
        assert_eq!(preview["currency"], currency);
        assert_eq!(preview["original_cents"], 10_000);
        assert_eq!(preview["new_cents"], expected);
        runtime.execute("product_percentage_confirm", json!({"product_id":product_id,"field":"price","percentage":"0,000001","direction":"increase","original_cents":preview["original_cents"],"currency":preview["currency"],"request_key":"rounding-confirm"})).unwrap();
        let row = runtime.store.snapshot().unwrap()["products"][0].clone();
        assert_eq!((row["price"].as_i64(),row["cost"].as_i64()), (Some(expected),Some(100)));
    }
}

struct ConnectionState(bool);

impl HttpTransport for ConnectionState {
    fn post_json(&self, _url: &str, _body: &Value, _timeout: Duration) -> std::result::Result<HttpResponse, TransportError> {
        if self.0 {
            Ok(HttpResponse { status: 200, body: r#"{"ok":true,"result":{"message_id":7}}"#.into() })
        } else {
            Err(TransportError::Connection)
        }
    }
}

struct RecordedOnline(Mutex<Vec<Value>>);

impl HttpTransport for RecordedOnline {
    fn post_json(&self, _url: &str, body: &Value, _timeout: Duration) -> std::result::Result<HttpResponse, TransportError> {
        self.0.lock().unwrap().push(body.clone());
        Ok(HttpResponse { status: 200, body: r#"{"ok":true,"result":{"message_id":7}}"#.into() })
    }
}

struct TelegramReply {
    suffix: &'static str,
    response: HttpResponse,
    expected_chat: Option<&'static str>,
}

impl HttpTransport for TelegramReply {
    fn post_json(&self, url: &str, body: &Value, timeout: Duration) -> std::result::Result<HttpResponse, TransportError> {
        assert!(url.ends_with(self.suffix));
        assert_eq!(timeout, notifications::SEND_TIMEOUT);
        if let Some(chat) = self.expected_chat { assert_eq!(body["chat_id"], chat); }
        Ok(self.response.clone())
    }
}

#[test]
fn telegram_link_requires_current_code_and_admin_then_sends_test_to_verified_chat() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let password = "clave-admin-vinculacion";
    let token = "synthetic-private-token";
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":password})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":password})).unwrap();
    runtime.execute("telegram_settings_set", json!({"token":token,"enabled":false})).unwrap();
    let started = runtime.execute("telegram_link_start", json!({})).unwrap();
    let code = started["code"].as_str().unwrap();
    assert!(code.starts_with("DOGGY-"));
    assert_eq!(started["expires_in_seconds"], 600);
    assert!(!started.to_string().contains(token));
    let fake_updates = |updates: Value| TelegramReply { suffix:"/getUpdates", response:HttpResponse { status:200, body:json!({"ok":true,"result":updates}).to_string() }, expected_chat:None };
    let first = runtime.prepare_telegram_network("telegram_link_check", &json!({"role":"Admin"})).unwrap();
    let wrong = first.perform(&fake_updates(json!([
        {"update_id":1,"message":{"date":now(),"text":"DOGGY-wrong","chat":{"id":111,"type":"private"}}}
    ]))).unwrap();
    assert_eq!(runtime.complete_telegram_network(first, wrong).unwrap(), json!({"linked":false}));
    assert_eq!(runtime.execute("telegram_status",json!({})).unwrap()["chat_id"], Value::Null);
    let second = runtime.prepare_telegram_network("telegram_link_check", &json!({})).unwrap();
    let found = second.perform(&fake_updates(json!([
        {"update_id":2,"message":{"date":0,"text":code,"chat":{"id":222,"type":"private"}}},
        {"update_id":3,"message":{"date":now(),"text":code,"chat":{"id":333,"type":"group"}}},
        {"update_id":4,"message":{"date":now(),"text":code,"chat":{"id":444,"type":"private"}}}
    ]))).unwrap();
    let linked = runtime.complete_telegram_network(second, found).unwrap();
    assert_eq!(linked["linked"], true);
    assert_eq!(linked["status"]["chat_id"], "444");
    assert!(!linked.to_string().contains(token));
    assert!(runtime.prepare_telegram_network("telegram_link_check", &json!({})).is_err());
    runtime.execute("telegram_settings_set",json!({"enabled":true})).unwrap();
    let test = runtime.prepare_telegram_network("telegram_test_send", &json!({})).unwrap();
    let sent = test.perform(&TelegramReply { suffix:"/sendMessage", response:HttpResponse { status:200, body:r#"{"ok":true,"result":{"message_id":9}}"#.into() }, expected_chat:Some("444") }).unwrap();
    assert_eq!(runtime.complete_telegram_network(test, sent).unwrap(), json!({"sent":true}));
    assert_eq!(runtime.execute("telegram_status",json!({})).unwrap()["chat_id"], "444");

    runtime.execute("user_create_employee", json!({"username":"worker","password":password})).unwrap();
    runtime.execute("auth_login", json!({"username":"worker","password":password})).unwrap();
    for kind in ["telegram_link_start","telegram_link_check","telegram_test_send"] {
        assert_eq!(runtime.execute(kind,json!({"role":"Admin"})).unwrap_err().to_string(), "Operación no permitida");
        if kind != "telegram_link_start" {
            assert_eq!(runtime.prepare_telegram_network(kind,&json!({"role":"Admin"})).err().unwrap().to_string(), "Operación no permitida");
        }
    }
    assert_eq!(runtime.store.telegram_status().unwrap()["chat_id"], "444");
}

#[test]
fn offline_notifications_do_not_block_delivery_or_cash_close_and_recover_later() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let password = "clave-admin-reintentos";
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":password})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":password})).unwrap();
    runtime.execute("telegram_settings_set", json!({"enabled":true,"token":"synthetic-token-only","chat_id":"-100123456789"})).unwrap();
    let product_id = product(&runtime.store, "RETRY-FLOW", "unidad", "10,00", "2");
    let delivery = runtime.execute("delivery_create", json!({
        "request_key":"retry-flow-delivery", "customer_name":"Ejemplo", "customer_surname":"Prueba",
        "customer_address":"Calle de prueba", "customer_phone":"600000000",
        "delivery_date":"2026-09-26", "delivery_slot":"tarde", "payment_method":"transferencia",
        "lines":[{"product_id":product_id,"quantity":"1","price_mode":"venta"}]
    })).unwrap();
    assert_eq!(delivery["total"], 1000);
    assert_eq!(stock(&runtime.store, &product_id), 1000);
    assert_eq!(count(&runtime.store, "sales"), 0);
    runtime.execute("cash_open", json!({"request_key":"retry-flow-open","amount":"20,00","business_date":"2026-09-26","shift":"tarde"})).unwrap();
    let closed = runtime.execute("cash_close", json!({"request_key":"retry-flow-close","amount":"19,00","business_date":"2026-09-26","shift":"tarde"})).unwrap();
    assert_eq!(closed, json!({"expected":2000,"counted":1900,"difference":-100}));
    assert_eq!(count(&runtime.store, "notification_outbox"), 2);

    assert_eq!(notifications::process_due_at(&runtime.store, &ConnectionState(false), 10_000).unwrap(), 2);
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT COUNT(*) FROM notification_outbox WHERE status='pending' AND attempts=1 AND next_attempt_at=10060", [], |r| r.get::<_, i64>(0)).unwrap(), 2);
    assert_eq!(notifications::process_due_at(&runtime.store, &ConnectionState(true), 10_059).unwrap(), 0);
    runtime.execute("telegram_settings_set", json!({"enabled":false})).unwrap();
    assert_eq!(notifications::process_due_at(&runtime.store, &ConnectionState(true), 10_060).unwrap(), 0);
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT COUNT(*) FROM notification_outbox WHERE status='pending' AND attempts=1", [], |r| r.get::<_, i64>(0)).unwrap(), 2);
    assert_eq!(count(&runtime.store, "sales"), 0);
    assert_eq!(stock(&runtime.store, &product_id), 1000);
    runtime.execute("telegram_settings_set", json!({"enabled":true})).unwrap();
    let online = RecordedOnline(Mutex::new(Vec::new()));
    assert_eq!(notifications::process_due_at(&runtime.store, &online, 10_060).unwrap(), 2);
    let sent = online.0.lock().unwrap();
    assert_eq!(sent.len(), 2);
    assert!(sent.iter().all(|body| body["chat_id"] == "-100123456789"));
    let messages: Vec<&str> = sent.iter().map(|body| body["text"].as_str().unwrap()).collect();
    assert!(messages.iter().any(|message| message.contains("Envío pendiente de entrega y cobro") && message.contains("Total: 10,00 EUR")));
    assert!(messages.iter().any(|message| message.contains("Resumen de fecha comercial: 2026-09-26") && message.contains("Ventas netas: 0,00 EUR") && message.contains("Efectivo esperado: 20,00 EUR")));
    assert!(messages.iter().any(|message| message.contains("Cliente: Ejemplo Prueba") && message.contains("Dirección: Calle de prueba") && message.contains("Teléfono: 600000000")));
    assert!(messages.iter().all(|message| !message.contains("synthetic-token-only")));
    drop(sent);
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT COUNT(*) FROM notification_outbox WHERE status='sent' AND attempts=2", [], |r| r.get::<_, i64>(0)).unwrap(), 2);
    assert_eq!(notifications::process_due_at(&runtime.store, &ConnectionState(true), 10_060).unwrap(), 0);
    assert_eq!(count(&runtime.store, "notification_outbox"), 2);
    assert_eq!(count(&runtime.store, "sales"), 0);
    assert_eq!(stock(&runtime.store, &product_id), 1000);
}

#[test]
fn telegram_settings_are_admin_only_local_and_never_return_the_token() {
    let (dir, source_store) = store();
    let mut runtime = Runtime::new(source_store);
    let password = "clave-admin-configuracion-local";
    let token = "synthetic-token-for-test-only";
    let chat_id = "-100123456789";
    let empty = json!({"enabled":false,"chat_id":null,"token_configured":false});
    assert_eq!(runtime.execute("telegram_status", json!({})).unwrap_err().to_string(), "Inicia sesión para continuar");
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":password})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":password})).unwrap();
    assert_eq!(runtime.execute("telegram_status", json!({})).unwrap(), empty);
    assert!(runtime.execute("telegram_settings_set", json!({"enabled":true})).is_err());
    assert_eq!(runtime.store.device("telegram_settings").unwrap(), None);

    let configured = runtime.execute("telegram_settings_set", json!({"token":token,"chat_id":chat_id,"enabled":true})).unwrap();
    assert_eq!(configured, json!({"enabled":true,"chat_id":chat_id,"token_configured":true}));
    assert!(!configured.to_string().contains(token));
    assert_eq!(runtime.execute("telegram_status", json!({})).unwrap(), configured);
    let disabled = runtime.execute("telegram_settings_set", json!({"enabled":false})).unwrap();
    assert_eq!(disabled, json!({"enabled":false,"chat_id":chat_id,"token_configured":true}));
    assert!(!disabled.to_string().contains(token));
    let enabled = runtime.execute("telegram_settings_set", json!({"enabled":true})).unwrap();
    assert_eq!(enabled, configured);
    let stored = runtime.store.device("telegram_settings").unwrap().unwrap();
    assert!(stored.contains(token));
    assert_eq!(runtime.store.control().unwrap().query_row("SELECT value FROM device WHERE key='telegram_settings'", [], |row| row.get::<_, String>(0)).unwrap(), stored);
    assert!(!runtime.store.snapshot().unwrap().to_string().contains(token));

    let archive = runtime.store.backup(dir.path(), false).unwrap();
    let extracted = dir.path().join("telegram-backup");
    backup::unpack(&archive, &extracted).unwrap();
    for name in ["data.sqlite", "config.json"] {
        assert!(!fs::read(extracted.join(name)).unwrap().windows(token.len()).any(|part| part == token.as_bytes()));
    }

    runtime.execute("user_create_employee", json!({"username":"worker","password":password})).unwrap();
    runtime.execute("auth_login", json!({"username":"worker","password":password})).unwrap();
    let forged = json!({"role":"Admin","token":"forged-token","chat_id":"999","enabled":false});
    assert_eq!(runtime.execute("telegram_status", json!({"role":"Admin"})).unwrap_err().to_string(), "Operación no permitida");
    assert_eq!(runtime.execute("telegram_settings_set", forged).unwrap_err().to_string(), "Operación no permitida");
    assert_eq!(runtime.store.device("telegram_settings").unwrap().unwrap(), stored);
    assert!(!runtime.execute("snapshot", json!({"role":"Admin"})).unwrap().to_string().contains(token));

    drop(runtime);
    let reopened = Store::open(&dir.path().join("app")).unwrap();
    assert_eq!(reopened.telegram_status().unwrap(), configured);
    assert_eq!(reopened.device("telegram_settings").unwrap().unwrap(), stored);

    let (_target_dir, target) = store();
    assert_eq!(target.telegram_status().unwrap(), empty);
    target.restore(&archive, true).unwrap();
    assert_eq!(target.telegram_status().unwrap(), empty);
    assert_eq!(reopened.device("telegram_settings").unwrap().unwrap(), stored);
}

#[test]
fn notification_outbox_migrates_v16_without_losing_business_rows() {
    let (_dir, s) = store();
    let product_id = product(&s, "OUTBOX-MIGRATION", "unidad", "3,00", "1");
    let mut c = s.conn().unwrap();
    c.execute_batch("DROP TABLE notification_outbox; ALTER TABLE products DROP COLUMN supplier_id; PRAGMA user_version=16;").unwrap();
    assert_eq!(c.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0)).unwrap(), 16);

    migrate(&mut c).unwrap();
    assert_eq!(c.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0)).unwrap(), 20);
    assert_eq!(c.query_row("SELECT stock FROM products WHERE id=?1", [&product_id], |row| row.get::<_, i64>(0)).unwrap(), 1000);
    c.prepare("SELECT cancel_reason FROM deliveries LIMIT 0").unwrap();
    assert_eq!(c.query_row("SELECT COUNT(*) FROM notification_outbox", [], |row| row.get::<_, i64>(0)).unwrap(), 0);
    migrate(&mut c).unwrap();
    assert_eq!(c.query_row("SELECT COUNT(*) FROM products", [], |row| row.get::<_, i64>(0)).unwrap(), 1);
}

#[test]
fn notification_outbox_persists_pending_event_and_rejects_duplicate_key() {
    let (dir, s) = store();
    let mut c = s.conn().unwrap();
    let notification_id = enqueue_notification(&c, "delivery_created", "delivery:123", "Nuevo envío 123").unwrap();
    assert!(enqueue_notification(&c, "delivery_created", "delivery:123", "Nuevo envío 123").is_err());
    assert!(enqueue_notification(&c, "other_event", "delivery:123", "Contenido distinto").is_err());
    assert_eq!(c.query_row("SELECT COUNT(*) FROM notification_outbox WHERE status='pending'", [], |row| row.get::<_, i64>(0)).unwrap(), 1);

    let tx = c.transaction().unwrap();
    enqueue_notification(&tx, "delivery_created", "delivery:rolled-back", "No persistir").unwrap();
    tx.rollback().unwrap();
    drop(c);
    drop(s);

    let reopened = Store::open(&dir.path().join("app")).unwrap();
    assert_eq!(reopened.conn().unwrap().query_row("SELECT id,event_type,request_key,content,status,attempts FROM notification_outbox", [], |row| Ok((row.get::<_, String>(0)?,row.get::<_, String>(1)?,row.get::<_, String>(2)?,row.get::<_, String>(3)?,row.get::<_, String>(4)?,row.get::<_, i64>(5)?))).unwrap(), (notification_id,"delivery_created".into(),"delivery:123".into(),"Nuevo envío 123".into(),"pending".into(),0));
    assert_eq!(count(&reopened, "notification_outbox"), 1);
}

#[test]
fn notification_retry_migrates_v17_and_restores_an_old_backup() {
    let (dir, source) = store();
    let product_id = product(&source, "RETRY-V17", "unidad", "2,00", "1");
    let notification_id = enqueue_notification(&source.conn().unwrap(), "delivery_created", "retry:v17", "Aviso anterior").unwrap();
    let current = source.backup(dir.path(), false).unwrap();
    let extracted = dir.path().join("v17-retry-source");
    backup::unpack(&current, &extracted).unwrap();
    let path = extracted.join("data.sqlite");
    let mut old_db = connect(&path).unwrap();
    old_db.execute_batch("DROP INDEX notification_outbox_due; ALTER TABLE notification_outbox DROP COLUMN lease_until; ALTER TABLE notification_outbox DROP COLUMN lease_token; ALTER TABLE notification_outbox DROP COLUMN next_attempt_at; ALTER TABLE products DROP COLUMN supplier_id; PRAGMA user_version=17;").unwrap();
    assert_eq!(old_db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 17);
    migrate(&mut old_db).unwrap();
    assert_eq!(old_db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 20);
    assert_eq!(old_db.query_row("SELECT status,attempts,next_attempt_at,lease_token FROM notification_outbox WHERE id=?1", [&notification_id], |r| Ok((r.get::<_, String>(0)?,r.get::<_, i64>(1)?,r.get::<_, i64>(2)?,r.get::<_, Option<String>>(3)?))).unwrap(), ("pending".into(),0,0,None));
    old_db.execute_batch("DROP INDEX notification_outbox_due; ALTER TABLE notification_outbox DROP COLUMN lease_until; ALTER TABLE notification_outbox DROP COLUMN lease_token; ALTER TABLE notification_outbox DROP COLUMN next_attempt_at; ALTER TABLE products DROP COLUMN supplier_id; PRAGMA user_version=17;").unwrap();
    drop(old_db);
    let old_backup = dir.path().join("retry-v17.petbackup");
    rewrite_backup_db(&current, &old_backup, fs::read(path).unwrap(), 14);
    let (_target_dir, target) = store();
    let result = target.restore(&old_backup, true).unwrap();
    assert_eq!(result["suppressed_notifications"], 1);
    assert_eq!(target.conn().unwrap().query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 20);
    assert_eq!(stock(&target, &product_id), 1000);
    assert_eq!(target.conn().unwrap().query_row("SELECT status,attempts,next_attempt_at,lease_token,lease_until,content FROM notification_outbox WHERE id=?1", [&notification_id], |r| Ok((r.get::<_, String>(0)?,r.get::<_, i64>(1)?,r.get::<_, i64>(2)?,r.get::<_, Option<String>>(3)?,r.get::<_, Option<i64>>(4)?,r.get::<_, String>(5)?))).unwrap(), ("failed".into(),0,0,None,None,"Aviso anterior".into()));
}

#[test]
fn v18_backup_restores_business_data_and_suppresses_historical_pending_notifications() {
    let (source_dir, source) = store();
    let product_id = product(&source, "BACKUP-V17", "unidad", "4,00", "2");
    source.set_device("telegram_bot_token", "TOKEN-ONLY-IN-DEVICE-STORE").unwrap();
    let pending_id = enqueue_notification(&source.conn().unwrap(), "delivery_created", "notify:backup-v17", "Nuevo envío").unwrap();
    source.conn().unwrap().execute("UPDATE notification_outbox SET lease_token='synthetic-lease',lease_until=9999999999 WHERE id=?1", [&pending_id]).unwrap();
    let failed_id = enqueue_notification(&source.conn().unwrap(), "delivery_created", "notify:already-failed", "Aviso fallido").unwrap();
    source.conn().unwrap().execute("UPDATE notification_outbox SET status='failed',attempts=2 WHERE id=?1", [&failed_id]).unwrap();

    let archive = source.backup(source_dir.path(), false).unwrap();
    let manifest: Value = {
        let mut zip = zip::ZipArchive::new(fs::File::open(&archive).unwrap()).unwrap();
        serde_json::from_reader(zip.by_name("manifest.json").unwrap()).unwrap()
    };
    assert_eq!(manifest["schema"], 17);
    assert_eq!(manifest["version"], 1);
    let extracted = source_dir.path().join("v17-unpacked");
    backup::unpack(&archive, &extracted).unwrap();
    assert_eq!(connect(&extracted.join("data.sqlite")).unwrap().query_row("SELECT status FROM notification_outbox WHERE id=?1", [&pending_id], |r| r.get::<_, String>(0)).unwrap(), "pending");
    assert!(!fs::read(extracted.join("config.json")).unwrap().windows(b"TOKEN-ONLY-IN-DEVICE-STORE".len()).any(|part| part == b"TOKEN-ONLY-IN-DEVICE-STORE"));
    assert!(!fs::read(extracted.join("data.sqlite")).unwrap().windows(b"TOKEN-ONLY-IN-DEVICE-STORE".len()).any(|part| part == b"TOKEN-ONLY-IN-DEVICE-STORE"));

    let (target_dir, target) = store();
    target.save_telegram_settings(&json!({"enabled":true,"token":"synthetic-target-token","chat_id":"-100123456789"})).unwrap();
    let previous_product = product(&target, "BEFORE-V17", "unidad", "1,00", "1");
    let result = target.restore(&archive, true).unwrap();
    assert_eq!(result["suppressed_notifications"], 1);
    assert_eq!(target.conn().unwrap().query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 20);
    assert_eq!(stock(&target, &product_id), 2000);
    assert_eq!(target.conn().unwrap().query_row("SELECT status,attempts,lease_token,lease_until,content FROM notification_outbox WHERE id=?1", [&pending_id], |r| Ok((r.get::<_, String>(0)?,r.get::<_, i64>(1)?,r.get::<_, Option<String>>(2)?,r.get::<_, Option<i64>>(3)?,r.get::<_, String>(4)?))).unwrap(), ("failed".into(),0,None,None,"Nuevo envío".into()));
    assert_eq!(target.conn().unwrap().query_row("SELECT status,attempts FROM notification_outbox WHERE id=?1", [&failed_id], |r| Ok((r.get::<_, String>(0)?,r.get::<_, i64>(1)?))).unwrap(), ("failed".into(),2));
    assert_eq!(target.conn().unwrap().query_row("SELECT COUNT(*) FROM notification_outbox WHERE status='pending'", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    assert_eq!(target.telegram_status().unwrap()["enabled"], true);
    assert_eq!(notifications::process_due_at(&target, &ConnectionState(true), i64::MAX - 1).unwrap(), 0);
    assert_eq!(target.conn().unwrap().query_row("SELECT status,attempts FROM notification_outbox WHERE id=?1", [&pending_id], |r| Ok((r.get::<_, String>(0)?,r.get::<_, i64>(1)?))).unwrap(), ("failed".into(),0));
    assert_eq!(source.conn().unwrap().query_row("SELECT status FROM notification_outbox WHERE id=?1", [&pending_id], |r| r.get::<_, String>(0)).unwrap(), "pending");
    assert!(archive.is_file());
    let safety = Path::new(result["safety_backup"].as_str().unwrap());
    assert!(safety.is_file());
    let safety_extracted = target_dir.path().join("safety-v17");
    backup::unpack(safety, &safety_extracted).unwrap();
    assert_eq!(connect(&safety_extracted.join("data.sqlite")).unwrap().query_row("SELECT stock FROM products WHERE id=?1", [&previous_product], |r| r.get::<_, i64>(0)).unwrap(), 1000);
}

#[test]
fn v16_backup_restores_into_v18_with_an_empty_outbox() {
    let (source_dir, source) = store();
    let product_id = product(&source, "BACKUP-V16", "unidad", "2,00", "3");
    let current = source.backup(source_dir.path(), false).unwrap();
    let extracted = source_dir.path().join("v16-source");
    backup::unpack(&current, &extracted).unwrap();
    let db_path = extracted.join("data.sqlite");
    let db = connect(&db_path).unwrap();
    db.execute_batch("DROP TABLE notification_outbox; ALTER TABLE products DROP COLUMN supplier_id; PRAGMA user_version=16").unwrap();
    drop(db);
    let old = source_dir.path().join("v16.petbackup");
    rewrite_backup_db(&current, &old, fs::read(db_path).unwrap(), 13);

    let (_target_dir, target) = store();
    let result = target.restore(&old, true).unwrap();
    assert_eq!(result["suppressed_notifications"], 0);
    assert_eq!(target.conn().unwrap().query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 20);
    assert_eq!(stock(&target, &product_id), 3000);
    assert_eq!(count(&target, "notification_outbox"), 0);
    assert!(old.is_file());
}

#[test]
fn future_or_invalid_v18_backup_does_not_replace_active_data() {
    let (dir, store) = store();
    let product_id = product(&store, "BACKUP-KEEP", "unidad", "1,00", "2");
    let original = store.active().unwrap();
    let good = store.backup(dir.path(), false).unwrap();
    let extracted = dir.path().join("future-source");
    backup::unpack(&good, &extracted).unwrap();
    let db_path = extracted.join("data.sqlite");
    let db = connect(&db_path).unwrap();
    db.execute_batch("PRAGMA user_version=21").unwrap();
    drop(db);
    let future = dir.path().join("future-v20.petbackup");
    rewrite_backup_db(&good, &future, fs::read(&db_path).unwrap(), 17);
    assert!(store.restore(&future, true).is_err());
    assert_eq!(store.active().unwrap(), original);
    assert_eq!(stock(&store, &product_id), 2000);

    let invalid_source = dir.path().join("invalid-outbox-source");
    backup::unpack(&good, &invalid_source).unwrap();
    let invalid_db_path = invalid_source.join("data.sqlite");
    let invalid_db = connect(&invalid_db_path).unwrap();
    invalid_db.execute_batch("PRAGMA ignore_check_constraints=ON; INSERT INTO notification_outbox(id,event_type,request_key,content,status,attempts) VALUES('bad','test','bad','Aviso','unknown',0)").unwrap();
    drop(invalid_db);
    let invalid = dir.path().join("invalid-outbox.petbackup");
    rewrite_backup_db(&good, &invalid, fs::read(invalid_db_path).unwrap(), 17);
    assert!(store.restore(&invalid, true).is_err());
    assert_eq!(store.active().unwrap(), original);
    assert_eq!(stock(&store, &product_id), 2000);
}

#[test]
fn product_supplier_migrates_v18_without_assigning_existing_products() {
    let (_dir, store) = store();
    let supplier = catalog::supplier(&store, &json!({"request_key":"supplier-v18","name":"Proveedor","phone":"","email":"","notes":""})).unwrap();
    let product_id = product(&store, "SUPPLIER-V18", "unidad", "2,00", "3");
    let mut db = store.conn().unwrap();
    db.execute_batch("ALTER TABLE products DROP COLUMN supplier_id; PRAGMA user_version=18").unwrap();

    migrate(&mut db).unwrap();
    assert_eq!(db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 20);
    assert_eq!(db.query_row("SELECT stock,supplier_id FROM products WHERE id=?1", [&product_id], |r| Ok((r.get::<_, i64>(0)?,r.get::<_, Option<String>>(1)?))).unwrap(), (3000,None));
    assert!(db.execute("UPDATE products SET supplier_id='missing' WHERE id=?1", [&product_id]).is_err());
    db.execute("UPDATE products SET supplier_id=?1 WHERE id=?2", rusqlite::params![supplier["id"].as_str().unwrap(),product_id]).unwrap();
    assert!(db.execute("DELETE FROM suppliers WHERE id=?1", [supplier["id"].as_str().unwrap()]).is_err());
    assert_eq!(db.query_row("SELECT supplier_id FROM products WHERE id=?1", [&product_id], |r| r.get::<_, String>(0)).unwrap(), supplier["id"]);
    let schema_version: i64 = db.query_row("PRAGMA schema_version", [], |r| r.get(0)).unwrap();
    migrate(&mut db).unwrap();
    assert_eq!(db.query_row("PRAGMA schema_version", [], |r| r.get::<_, i64>(0)).unwrap(), schema_version);
}

#[test]
fn v19_backup_keeps_product_supplier_and_v18_backup_restores_unassigned() {
    let (source_dir, source) = store();
    let supplier = catalog::supplier(&source, &json!({"request_key":"supplier-backup","name":"Proveedor","phone":"","email":"","notes":""})).unwrap();
    let product_id = product(&source, "SUPPLIER-BACKUP", "unidad", "4,00", "2");
    source.conn().unwrap().execute("UPDATE products SET supplier_id=?1 WHERE id=?2", rusqlite::params![supplier["id"].as_str().unwrap(),product_id]).unwrap();
    let current = source.backup(source_dir.path(), false).unwrap();
    let manifest: Value = {
        let mut archive = zip::ZipArchive::new(fs::File::open(&current).unwrap()).unwrap();
        serde_json::from_reader(archive.by_name("manifest.json").unwrap()).unwrap()
    };
    assert_eq!(manifest["schema"], 17);
    let (_new_dir, restored_new) = store();
    restored_new.restore(&current, true).unwrap();
    assert_eq!(restored_new.conn().unwrap().query_row("SELECT supplier_id FROM products WHERE id=?1", [&product_id], |r| r.get::<_, String>(0)).unwrap(), supplier["id"]);
    assert_eq!(stock(&restored_new, &product_id), 2000);

    let extracted = source_dir.path().join("supplier-v18-source");
    backup::unpack(&current, &extracted).unwrap();
    let old_db_path = extracted.join("data.sqlite");
    let old_db = connect(&old_db_path).unwrap();
    old_db.execute_batch("ALTER TABLE products DROP COLUMN supplier_id; PRAGMA user_version=18").unwrap();
    drop(old_db);
    let old_archive = source_dir.path().join("supplier-v18.petbackup");
    rewrite_backup_db(&current, &old_archive, fs::read(old_db_path).unwrap(), 15);
    let (_old_dir, restored_old) = store();
    restored_old.restore(&old_archive, true).unwrap();
    assert_eq!(restored_old.conn().unwrap().query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 20);
    assert_eq!(restored_old.conn().unwrap().query_row("SELECT supplier_id FROM products WHERE id=?1", [&product_id], |r| r.get::<_, Option<String>>(0)).unwrap(), None);
    assert_eq!(stock(&restored_old, &product_id), 2000);
    assert_eq!(restored_old.conn().unwrap().query_row("SELECT name FROM suppliers WHERE id=?1", [supplier["id"].as_str().unwrap()], |r| r.get::<_, String>(0)).unwrap(), "Proveedor");
}

#[test]
fn v19_backup_rejects_missing_product_supplier_without_switching_active_data() {
    let (dir, store) = store();
    let product_id = product(&store, "SUPPLIER-KEEP", "unidad", "1,00", "2");
    let active = store.active().unwrap();
    let good = store.backup(dir.path(), false).unwrap();
    let extracted = dir.path().join("supplier-invalid-source");
    backup::unpack(&good, &extracted).unwrap();
    let db_path = extracted.join("data.sqlite");
    let db = connect(&db_path).unwrap();
    db.execute_batch("PRAGMA foreign_keys=OFF; UPDATE products SET supplier_id='missing' WHERE code='SUPPLIER-KEEP'").unwrap();
    drop(db);
    let invalid = dir.path().join("supplier-invalid.petbackup");
    rewrite_backup_db(&good, &invalid, fs::read(db_path).unwrap(), 17);

    assert!(store.restore(&invalid, true).is_err());
    assert_eq!(store.active().unwrap(), active);
    assert_eq!(stock(&store, &product_id), 2000);
    assert_eq!(store.conn().unwrap().query_row("SELECT supplier_id FROM products WHERE id=?1", [&product_id], |r| r.get::<_, Option<String>>(0)).unwrap(), None);
}

#[test]
fn csv_export_access_admin_saves_complete_files_and_employee_cannot_write() {
    let (dir, store) = store();
    let mut runtime = Runtime::new(store);
    let password = "clave-elegida-por-propietario";
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":password})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":password})).unwrap();
    runtime.store.conn().unwrap().execute("INSERT INTO products(id,code,barcode,name,category,unit,price,cost,stock) VALUES('p','0007','00123','Café; \"sol\"','Comida','kg',12345,99,1500)", []).unwrap();
    let catalog = dir.path().join("catalogo.csv");
    let inventory = dir.path().join("inventario.csv");
    for invalid in ["relative.csv".to_string(), dir.path().join("missing").join("file.csv").display().to_string()] {
        assert!(runtime.execute("csv_export_save", json!({"kind":"catalogo","path":invalid})).is_err());
    }
    assert!(!catalog.exists());
    runtime.execute("csv_export_save", json!({"kind":"catalogo","path":catalog})).unwrap();
    let complete = fs::read_to_string(&catalog).unwrap();
    assert!(complete.starts_with("\"fecha_generacion_utc\";\""));
    assert!(complete.contains("\"0007\";\"00123\";\"Café; \"\"sol\"\"\""));
    assert!(complete.ends_with("\"123,45\";\"\";\"\";\"0,99\";\"si\";\"\";\"\"\r\n"));
    assert!(runtime.execute("csv_export_save", json!({"kind":"catalogo","path":catalog})).is_err());
    assert_eq!(fs::read_to_string(&catalog).unwrap(), complete);
    runtime.execute("csv_export_save", json!({"kind":"inventario","path":inventory})).unwrap();
    assert!(fs::read_to_string(&inventory).unwrap().contains("\"1,500\";\"\";\"si\""));
    runtime.execute("user_create_employee", json!({"username":"worker","password":password})).unwrap();
    runtime.execute("auth_login", json!({"username":"worker","password":password})).unwrap();
    let denied = dir.path().join("denied.csv");
    assert_eq!(runtime.execute("csv_export_save", json!({"kind":"catalogo","path":denied,"role":"Admin"})).unwrap_err().to_string(), "Operación no permitida");
    assert!(!denied.exists());
    assert_eq!(fs::read_to_string(&catalog).unwrap(), complete);
}

#[test]
fn catalog_csv_exports_optional_supplier_id_and_name_without_changing_other_fields() {
    let (_dir, store) = store();
    let supplier = catalog::supplier(&store, &json!({"request_key":"csv-reference-supplier","name":"=Norte; \"Central\"","phone":"","email":"","notes":""})).unwrap();
    catalog::save_product(&store, &json!({"request_key":"csv-reference-linked","name":"Alimento","code":"A-001","barcode":"0007","category":"Comida","price":"12,34","cash_price":"11,00","special_price":"10,00","cost":"5,00","unit":"unidad","supplier_id":supplier["id"]})).unwrap();
    catalog::save_product(&store, &json!({"request_key":"csv-reference-empty","name":"Arena","code":"B-001","barcode":"","category":"Higiene","price":"7,00","cost":"2,00","unit":"kg"})).unwrap();

    let csv = doggyapp_lib::export::render(&store, doggyapp_lib::export::CsvKind::Catalogo, "2026-09-28T12:00:00Z").unwrap();
    let rows: Vec<_> = csv.split("\r\n").collect();
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[1], "\"codigo\";\"codigo_barras\";\"nombre\";\"categoria\";\"unidad\";\"precio\";\"precio_efectivo\";\"precio_especial\";\"coste\";\"activo\";\"proveedor_referencia_id\";\"proveedor_referencia\"");
    assert_eq!(rows[2], format!("\"A-001\";\"0007\";\"Alimento\";\"Comida\";\"unidad\";\"12,34\";\"11,00\";\"10,00\";\"5,00\";\"si\";\"{}\";\"'=Norte; \"\"Central\"\"\"", supplier["id"].as_str().unwrap()));
    assert_eq!(rows[3], "\"B-001\";\"\";\"Arena\";\"Higiene\";\"kg\";\"7,00\";\"\";\"\";\"2,00\";\"si\";\"\";\"\"");
}

#[test]
fn product_statistics_dates_sales_returns_empty_and_employee_denial() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let password = "clave-elegida-por-propietario";
    let admin = runtime.execute("admin_bootstrap", json!({"username":"owner","password":password})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":password})).unwrap();
    let c = runtime.store.conn().unwrap();
    c.execute_batch("INSERT INTO products(id,code,name,category,price,cost,unit,stock,active) VALUES('p1','P1','Pienso','',100,50,'unidad',0,1),('p2','P2','Arena','',100,50,'kg',0,1),('p3','P3','Inactivo','',100,50,'unidad',0,0); INSERT INTO cash_sessions(id,opening,business_date,shift) VALUES('session-a',0,'2026-05-01','manana'); INSERT INTO cash_sessions(id,opening,business_date,shift,closed_at) VALUES('session-b',0,'2026-05-31','manana','2026-05-31 12:00:00'),('session-c',0,'2026-06-01','manana','2026-06-01 12:00:00');").unwrap();
    for (sale, session, quantity) in [("sale-a", "session-a", 2000), ("sale-b", "session-b", 1000), ("sale-c", "session-c", 4000)] {
        c.execute("INSERT INTO sales(id,request_key,created_at,total,payment,session_id) VALUES(?1,?1,'2026-05-15 12:00:00',100,'efectivo',?2)", rusqlite::params![sale,session]).unwrap();
        c.execute("INSERT INTO sale_lines(id,sale_id,product_id,description,code,price,quantity,total) VALUES(?1,?2,'p1','Pienso','P1',100,?3,100)", rusqlite::params![format!("line-{sale}"),sale,quantity]).unwrap();
    }
    c.execute_batch("INSERT INTO returns(id,request_key,sale_id,created_at,reason,total) VALUES('return-a','return-a','sale-c','2026-05-31 12:00:00','Prueba',10),('return-b','return-b','sale-a','2026-06-01 12:00:00','Prueba',10),('return-reversed','return-reversed','sale-a','2026-05-15 12:00:00','Prueba',10); INSERT INTO return_lines(id,return_id,sale_line_id,quantity,total) VALUES('rl-a','return-a','line-sale-c',1000,10),('rl-b','return-b','line-sale-a',1000,10),('rl-reversed','return-reversed','line-sale-a',1000,10);").unwrap();
    c.execute("INSERT INTO return_reversals(id,request_key,return_id,actor_user_id,reason) VALUES('reversal','reversal','return-reversed',?1,'Prueba')", [admin["id"].as_str().unwrap()]).unwrap();
    drop(c);
    let report = runtime.execute("product_statistics", json!({"from_date":"2026-05-01","to_date":"2026-05-31"})).unwrap();
    assert_eq!(report["sold"].as_array().unwrap().len(),1);
    assert_eq!(report["sold"][0]["product_id"],"p1");
    assert_eq!(report["sold"][0]["sold_quantity"],"3000");
    assert_eq!(report["sold"][0]["returned_quantity"],"1000");
    assert_eq!(report["without_sales"].as_array().unwrap().len(),1);
    assert_eq!(report["without_sales"][0]["product_id"],"p2");
    assert_eq!(report["without_sales"][0]["sold_quantity"],"0");
    assert_eq!(report["without_sales"][0]["returned_quantity"],"0");
    let june = runtime.execute("product_statistics", json!({"from_date":"2026-06-01","to_date":"2026-06-01"})).unwrap();
    assert_eq!(june["sold"][0]["sold_quantity"],"4000");
    assert_eq!(june["sold"][0]["returned_quantity"],"1000");
    for (from, to) in [("2026-02-30","2026-03-01"),("2026-06-01","2026-05-01"),("","2026-05-01")] {
        assert!(runtime.execute("product_statistics", json!({"from_date":from,"to_date":to})).is_err());
    }
    let empty = runtime.execute("product_statistics", json!({"from_date":"2026-04-01","to_date":"2026-04-30"})).unwrap();
    assert!(empty["sold"].as_array().unwrap().is_empty());
    assert_eq!(empty["without_sales"].as_array().unwrap().len(),2);
    runtime.execute("user_create_employee", json!({"username":"worker","password":password})).unwrap();
    runtime.execute("auth_login", json!({"username":"worker","password":password})).unwrap();
    let before = fs::read(runtime.store.active().unwrap().join("data.sqlite")).unwrap();
    assert_eq!(runtime.execute("product_statistics", json!({"from_date":"2026-05-01","to_date":"2026-05-31","role":"Admin"})).unwrap_err().to_string(),"Operación no permitida");
    assert_eq!(fs::read(runtime.store.active().unwrap().join("data.sqlite")).unwrap(),before);
}
#[test]
fn quick_products_permissions_validation_settings_restart_and_restore() {
    let (dir, store) = store();
    let mut runtime = Runtime::new(store);
    let password = "clave-elegida-por-propietario";
    let admin = runtime.execute("admin_bootstrap", json!({"username":"owner","password":password})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":password})).unwrap();
    let c = runtime.store.conn().unwrap();
    for n in 0..9 {
        c.execute("INSERT INTO products(id,code,name,category,price,cost,unit,stock,active) VALUES(?1,?2,?3,'',100,50,'unidad',0,?4)", rusqlite::params![format!("quick-{n}"),format!("Q-{n}"),format!("Producto {n}"), if n == 8 {0} else {1}]).unwrap();
    }
    drop(c);
    let invalid = [
        json!({"quick_product_ids": ["missing"]}),
        json!({"quick_product_ids": ["quick-8"]}),
        json!({"quick_product_ids": ["quick-0", "quick-0"]}),
        json!({"quick_product_ids": (0..9).map(|n| format!("quick-{n}")).collect::<Vec<_>>() }),
        json!({"quick_product_ids": [{"id":"quick-0","price":100}]}),
    ];
    let before = fs::read(runtime.store.active().unwrap().join("config.json")).unwrap();
    for payload in invalid {
        assert!(runtime.execute("quick_products_set", payload).is_err());
        assert_eq!(fs::read(runtime.store.active().unwrap().join("config.json")).unwrap(), before);
    }
    assert_eq!(runtime.execute("quick_products_set", json!({"quick_product_ids":["quick-1","quick-0"]})).unwrap()["quick_product_ids"], json!(["quick-1","quick-0"]));
    assert_eq!(runtime.execute("snapshot", json!({})).unwrap()["config"]["quick_product_ids"], json!(["quick-1","quick-0"]));
    runtime.execute("config", json!({"shop_name":"Otra tienda","currency":"EUR","quantity_decimals":3})).unwrap();
    assert_eq!(runtime.execute("snapshot", json!({})).unwrap()["config"]["quick_product_ids"], json!(["quick-1","quick-0"]));
    let hash: String = runtime.store.conn().unwrap().query_row("SELECT password_hash FROM users WHERE id=?1", [admin["id"].as_str().unwrap()], |r| r.get(0)).unwrap();
    runtime.store.conn().unwrap().execute("INSERT INTO users(id,username,role,password_hash) VALUES(?1,'employee','Empleado',?2)", rusqlite::params![id(),hash]).unwrap();
    runtime.execute("auth_logout", json!({})).unwrap();
    runtime.execute("auth_login", json!({"username":"employee","password":password})).unwrap();
    let employee = runtime.execute("snapshot", json!({"role":"Admin"})).unwrap();
    assert_eq!(employee["quick_product_ids"], json!(["quick-1","quick-0"]));
    assert!(employee["config"].get("quick_product_ids").is_none());
    let before = fs::read(runtime.store.active().unwrap().join("config.json")).unwrap();
    assert_eq!(runtime.execute("quick_products_set", json!({"quick_product_ids":[],"role":"Admin"})).unwrap_err().to_string(), "Operación no permitida");
    assert_eq!(fs::read(runtime.store.active().unwrap().join("config.json")).unwrap(), before);
    drop(runtime);
    let root = dir.path().join("app");
    let mut runtime = Runtime::new(Store::open(&root).unwrap());
    runtime.execute("auth_login", json!({"username":"owner","password":password})).unwrap();
    assert_eq!(runtime.execute("snapshot", json!({})).unwrap()["config"]["quick_product_ids"], json!(["quick-1","quick-0"]));
    let archive = runtime.store.backup(dir.path(), false).unwrap();
    runtime.execute("quick_products_set", json!({"quick_product_ids":[]})).unwrap();
    runtime.execute("restore", json!({"path":archive,"confirmed":true})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":password})).unwrap();
    assert_eq!(runtime.execute("snapshot", json!({})).unwrap()["config"]["quick_product_ids"], json!(["quick-1","quick-0"]));
}
#[test]
fn migration_v2_preserves_existing_data_and_snapshots_new_line_costs() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("v2.sqlite");
    let c = connect(&path).unwrap();
    c.execute_batch(include_str!("../migrations/001_initial.sql"))
        .unwrap();
    c.execute_batch(include_str!("../migrations/002_history_guards.sql"))
        .unwrap();
    c.execute("INSERT INTO products(id,code,name,category,price,cost,unit,stock) VALUES('p','P-1','Producto','Prueba',1250,725,'unidad',4)", []).unwrap();
    c.execute("INSERT INTO cash_sessions(id,opening) VALUES('cash',0)", [])
        .unwrap();
    c.execute("INSERT INTO cash_movements(id,session_id,amount,kind,reason,reference) VALUES('cash-move','cash',250,'entrada','Fondo','legacy')", []).unwrap();
    c.execute("INSERT INTO sales(id,request_key,total,payment,session_id) VALUES('s','request',1250,'efectivo','cash')", []).unwrap();
    c.execute("INSERT INTO sale_lines(id,sale_id,product_id,description,code,price,quantity,total) VALUES('old-line','s','p','Producto','P-1',1250,1000,1250)", []).unwrap();
    drop(c);

    let mut c = connect(&path).unwrap();
    migrate(&mut c).unwrap();
    assert_eq!(
        c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        20
    );
    assert_eq!(
        c.query_row("SELECT price FROM products WHERE id='p'", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        1250
    );
    assert_eq!(
        c.query_row("SELECT cost FROM products WHERE id='p'", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        725
    );
    assert_eq!(
        c.query_row("SELECT cash_price FROM products WHERE id='p'", [], |r| {
            r.get::<_, Option<i64>>(0)
        })
        .unwrap(),
        None
    );
    assert_eq!(
        c.query_row("SELECT special_price FROM products WHERE id='p'", [], |r| r
            .get::<_, Option<i64>>(0))
            .unwrap(),
        None
    );
    assert_eq!(
        c.query_row("SELECT count(*) FROM sales", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        c.query_row(
            "SELECT business_date,shift FROM cash_sessions WHERE id='cash'",
            [],
            |r| Ok((
                r.get::<_, Option<String>>(0)?,
                r.get::<_, Option<String>>(1)?
            ))
        )
        .unwrap(),
        (None, None)
    );
    assert_eq!(
        c.query_row(
            "SELECT amount FROM cash_movements WHERE id='cash-move'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        250
    );
    assert_eq!(
        c.query_row(
            "SELECT total FROM sale_lines WHERE id='old-line'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        1250
    );
    assert_eq!(
        c.query_row("SELECT cost FROM sale_lines WHERE id='old-line'", [], |r| r
            .get::<_, Option<i64>>(0))
            .unwrap(),
        None
    );
    assert_eq!(
        c.query_row(
            "SELECT price_mode FROM sale_lines WHERE id='old-line'",
            [],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        "historico"
    );
    c.execute("INSERT INTO sale_lines(id,sale_id,product_id,description,code,price,quantity,total) VALUES('new-line','s','p','Producto','P-1',1250,1000,1250)", []).unwrap();
    assert_eq!(
        c.query_row("SELECT cost FROM sale_lines WHERE id='new-line'", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        725
    );
}
fn product(s: &Store, code: &str, unit: &str, price: &str, stock: &str) -> String {
    let p=catalog::save_product(s,&json!({"request_key":id(),"name":format!("Producto {code}"),"code":code,"barcode":"","category":"Prueba","price":price,"cost":"0","unit":unit})).unwrap();
    let pid = p["id"].as_str().unwrap().to_string();
    if stock != "0" {
        catalog::adjust(s,&json!({"request_key":id(),"product_id":pid,"quantity":stock,"kind":"entrada","reason":"Recepción"})).unwrap();
    }
    pid
}
#[test]
fn snapshot_inventory_capital_uses_current_cost_and_positive_fractional_stock() {
    let (_d, s) = store();
    let create = |code: &str, cost: &str, stock: &str| {
        let saved = catalog::save_product(
            &s,
            &json!({
                "request_key": id(),
                "name": format!("Producto {code}"),
                "code": code,
                "barcode": "",
                "category": "Prueba",
                "price": "0",
                "cost": cost,
                "unit": "kg"
            }),
        )
        .unwrap();
        let pid = saved["id"].as_str().unwrap().to_string();
        if stock != "0" {
            catalog::adjust(
                &s,
                &json!({
                    "request_key": id(),
                    "product_id": pid,
                    "quantity": stock,
                    "kind": "entrada",
                    "reason": "Recepción"
                }),
            )
            .unwrap();
        }
        pid
    };
    create("CAP-1", "2,50", "3");
    create("CAP-2", "1,23", "1,5");
    create("CAP-0", "9,99", "0");
    let inactive = create("CAP-I", "1,00", "1,5");
    s.conn()
        .unwrap()
        .execute("UPDATE products SET active=0 WHERE id=?1", [&inactive])
        .unwrap();

    let snapshot = s.snapshot().unwrap();
    assert_eq!(snapshot["inventory_capital"], "1085");
}
fn cash(s: &Store) {
    sales::cash_action(
        s,
        "cash_open",
        &json!({"request_key":id(),"amount":"100","business_date":"2026-09-23","shift":"manana"}),
    )
    .unwrap();
}
fn count(s: &Store, table: &str) -> i64 {
    s.conn()
        .unwrap()
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

fn product_prices(s: &Store, pid: &str) -> (i64, Option<i64>, Option<i64>, i64) {
    s.conn()
        .unwrap()
        .query_row(
            "SELECT price,cash_price,special_price,cost FROM products WHERE id=?1",
            [pid],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap()
}

#[test]
fn product_create_edit_prices_and_preserve_omitted_values() {
    let (d, s) = store();
    let saved = catalog::save_product(
        &s,
        &json!({"request_key":"prices-create","name":"Producto precios","code":"PR-1","barcode":"","category":"Prueba","price":"12,34","cash_price":"11,00","special_price":"9,50","cost":"4,25","unit":"unidad"}),
    )
    .unwrap();
    let pid = saved["id"].as_str().unwrap().to_owned();
    assert_eq!(product_prices(&s, &pid), (1234, Some(1100), Some(950), 425));

    catalog::save_product(
        &s,
        &json!({"request_key":"prices-edit","id":pid,"name":"Producto editado","code":"PR-1","barcode":"","category":"Prueba","price":"13,00","cash_price":"","cost":"5,00","unit":"unidad"}),
    )
    .unwrap();
    assert_eq!(product_prices(&s, &pid), (1300, None, Some(950), 500));

    drop(s);
    let reopened = Store::open(&d.path().join("app")).unwrap();
    assert_eq!(
        product_prices(&reopened, &pid),
        (1300, None, Some(950), 500)
    );
}

#[test]
fn product_save_assigns_changes_and_clears_supplier_without_invalid_mutation() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":"synthetic-supplier-password"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"synthetic-supplier-password"})).unwrap();
    let first = runtime.execute("supplier_save", json!({"request_key":"product-supplier-first","name":"Primero","phone":"","email":"","notes":""})).unwrap();
    let second = runtime.execute("supplier_save", json!({"request_key":"product-supplier-second","name":"Segundo","phone":"","email":"","notes":""})).unwrap();
    let mut request = json!({"request_key":"product-supplier-create","name":"Producto","code":"SUP-TEST","barcode":"","category":"Prueba","price":"10,00","cost":"4,00","unit":"unidad"});
    let created = runtime.execute("product_save", request.clone()).unwrap();
    let product_id = created["id"].as_str().unwrap();
    let supplier_for = |runtime: &Runtime| -> Option<String> {
        runtime.store.conn().unwrap().query_row("SELECT supplier_id FROM products WHERE id=?1", [product_id], |r| r.get(0)).unwrap()
    };
    assert_eq!(supplier_for(&runtime), None);

    request["id"] = json!(product_id);
    request["request_key"] = json!("product-supplier-assign");
    request["supplier_id"] = first["id"].clone();
    runtime.execute("product_save", request.clone()).unwrap();
    assert_eq!(supplier_for(&runtime).as_deref(), first["id"].as_str());
    request["request_key"] = json!("product-supplier-change");
    request["supplier_id"] = second["id"].clone();
    runtime.execute("product_save", request.clone()).unwrap();
    assert_eq!(supplier_for(&runtime).as_deref(), second["id"].as_str());

    request["request_key"] = json!("product-supplier-omitted");
    request.as_object_mut().unwrap().remove("supplier_id");
    runtime.execute("product_save", request.clone()).unwrap();
    assert_eq!(supplier_for(&runtime).as_deref(), second["id"].as_str());
    request["request_key"] = json!("product-supplier-clear-null");
    request["supplier_id"] = Value::Null;
    runtime.execute("product_save", request.clone()).unwrap();
    assert_eq!(supplier_for(&runtime), None);
    request["request_key"] = json!("product-supplier-reassign");
    request["supplier_id"] = first["id"].clone();
    runtime.execute("product_save", request.clone()).unwrap();
    request["request_key"] = json!("product-supplier-clear-empty");
    request["supplier_id"] = json!("");
    runtime.execute("product_save", request.clone()).unwrap();
    assert_eq!(supplier_for(&runtime), None);

    let before = runtime.execute("snapshot", json!({})).unwrap()["products"][0].clone();
    let operations_before = count(&runtime.store, "operations");
    request["request_key"] = json!("product-supplier-invalid-edit");
    request["supplier_id"] = json!("missing-supplier");
    request["name"] = json!("No guardar");
    assert!(runtime.execute("product_save", request.clone()).is_err());
    assert_eq!(runtime.execute("snapshot", json!({})).unwrap()["products"][0], before);
    assert_eq!(count(&runtime.store, "operations"), operations_before);
    request.as_object_mut().unwrap().remove("id");
    request["request_key"] = json!("product-supplier-invalid-create");
    request["code"] = json!("SUP-BAD");
    assert!(runtime.execute("product_save", request).is_err());
    assert_eq!(count(&runtime.store, "products"), 1);
    assert_eq!(count(&runtime.store, "operations"), operations_before);
}

#[test]
fn employee_product_snapshot_includes_only_supplier_reference_and_safe_fields() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":"synthetic-supplier-password"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"synthetic-supplier-password"})).unwrap();
    let supplier = runtime.execute("supplier_save", json!({"request_key":"projection-supplier","name":"Proveedor","phone":"private phone","email":"private@example.test","notes":"private notes"})).unwrap();
    let saved = runtime.execute("product_save", json!({"request_key":"projection-product","name":"Producto","code":"SUP-PROJECTION","barcode":"","category":"Prueba","price":"10,00","cash_price":"9,00","special_price":"8,00","cost":"4,00","unit":"unidad","supplier_id":supplier["id"]})).unwrap();
    let admin = runtime.execute("snapshot", json!({})).unwrap();
    assert_eq!(admin["products"][0]["id"], saved["id"]);
    assert_eq!(admin["products"][0]["supplier_id"], supplier["id"]);
    runtime.execute("user_create_employee", json!({"username":"worker","password":"synthetic-supplier-password"})).unwrap();
    runtime.execute("auth_login", json!({"username":"worker","password":"synthetic-supplier-password"})).unwrap();
    let employee = runtime.execute("snapshot", json!({"role":"Admin"})).unwrap();
    let product = &employee["products"][0];
    assert_eq!(product["supplier_id"], supplier["id"]);
    assert_eq!(employee["suppliers"], json!([{"id":supplier["id"],"name":"Proveedor"}]));
    assert_eq!(product.as_object().unwrap().keys().cloned().collect::<Vec<_>>(), ["active","barcode","cash_price","category","code","id","name","price","stock","supplier_id","unit"]);
    assert!(employee.get("inventory_capital").is_none());
}

#[test]
fn invalid_product_prices_fail_without_changing_saved_data() {
    let (_d, s) = store();
    assert!(catalog::save_product(
        &s,
        &json!({"request_key":"invalid-prices-new","name":"Producto inválido","code":"PR-BAD","barcode":"","category":"Prueba","price":"-0,01","cash_price":"11,00","special_price":"9,50","cost":"4,25","unit":"unidad"}),
    )
    .is_err());
    assert_eq!(count(&s, "products"), 0);

    let saved = catalog::save_product(
        &s,
        &json!({"request_key":"invalid-prices-create","name":"Producto precios","code":"PR-2","barcode":"","category":"Prueba","price":"12,34","cash_price":"11,00","special_price":"9,50","cost":"4,25","unit":"unidad"}),
    )
    .unwrap();
    let pid = saved["id"].as_str().unwrap().to_owned();
    let original = product_prices(&s, &pid);

    for (field, value) in [
        ("price", "-1,00"),
        ("cash_price", "-0,01"),
        ("special_price", "1,001"),
        ("cost", "texto"),
    ] {
        let mut request = json!({"request_key":format!("invalid-{field}"),"id":pid,"name":"Producto precios","code":"PR-2","barcode":"","category":"Prueba","price":"12,34","cash_price":"11,00","special_price":"9,50","cost":"4,25","unit":"unidad"});
        request[field] = json!(value);
        assert!(
            catalog::save_product(&s, &request).is_err(),
            "{field}={value}"
        );
        assert_eq!(product_prices(&s, &pid), original, "{field} altered data");
    }
}

#[test]
fn stock_minimum_save_creates_edits_clears_and_replays_idempotently() {
    let (d, s) = store();
    let create = json!({
        "request_key":"minimum-create",
        "name":"Alimento kg",
        "code":"MIN-KG",
        "barcode":"",
        "category":"Prueba",
        "price":"12,34",
        "cost":"4,25",
        "unit":"kg",
        "stock_minimum":"0,250"
    });
    let saved = catalog::save_product(&s, &create).unwrap();
    let pid = saved["id"].as_str().unwrap().to_owned();
    assert_eq!(catalog::save_product(&s, &create).unwrap(), saved);
    assert_eq!(count(&s, "products"), 1);
    assert_eq!(s.conn().unwrap().query_row(
        "SELECT COUNT(*) FROM operations WHERE request_key='minimum-create'", [], |r| r.get::<_, i64>(0),
    ).unwrap(), 1);
    assert_eq!(s.conn().unwrap().query_row(
        "SELECT stock,stock_minimum FROM products WHERE id=?1", [&pid],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?)),
    ).unwrap(), (0, Some(250)));
    assert_eq!(count(&s, "stock_movements"), 0);

    catalog::adjust(&s, &json!({"request_key":"minimum-initial-stock","product_id":pid,"quantity":"2,000","kind":"entrada","reason":"Inicio"})).unwrap();
    let stock_before_edit = stock(&s, &pid);
    let movements_before_edit = count(&s, "stock_movements");
    catalog::save_product(&s, &json!({
        "request_key":"minimum-edit",
        "id":pid,
        "name":"Alimento kg editado",
        "code":"MIN-KG",
        "barcode":"",
        "category":"Prueba",
        "price":"12,34",
        "cost":"4,25",
        "unit":"kg",
        "stock_minimum":"1,500"
    })).unwrap();
    assert_eq!(s.conn().unwrap().query_row(
        "SELECT stock_minimum FROM products WHERE id=?1", [&pid], |r| r.get::<_, Option<i64>>(0),
    ).unwrap(), Some(1500));
    assert_eq!(stock(&s, &pid), stock_before_edit);
    assert_eq!(count(&s, "stock_movements"), movements_before_edit);

    catalog::save_product(&s, &json!({
        "request_key":"minimum-preserve-omitted",
        "id":pid,
        "name":"Alimento kg editado de nuevo",
        "code":"MIN-KG",
        "barcode":"",
        "category":"Prueba",
        "price":"12,34",
        "cost":"4,25",
        "unit":"kg"
    })).unwrap();
    assert_eq!(s.conn().unwrap().query_row(
        "SELECT stock_minimum FROM products WHERE id=?1", [&pid], |r| r.get::<_, Option<i64>>(0),
    ).unwrap(), Some(1500));

    catalog::save_product(&s, &json!({
        "request_key":"minimum-clear",
        "id":pid,
        "name":"Alimento kg editado de nuevo",
        "code":"MIN-KG",
        "barcode":"",
        "category":"Prueba",
        "price":"12,34",
        "cost":"4,25",
        "unit":"kg",
        "stock_minimum":""
    })).unwrap();
    assert_eq!(s.conn().unwrap().query_row(
        "SELECT stock_minimum FROM products WHERE id=?1", [&pid], |r| r.get::<_, Option<i64>>(0),
    ).unwrap(), None);
    assert_eq!(stock(&s, &pid), stock_before_edit);
    assert_eq!(count(&s, "stock_movements"), movements_before_edit);

    drop(s);
    let reopened = Store::open(&d.path().join("app")).unwrap();
    assert_eq!(reopened.conn().unwrap().query_row(
        "SELECT stock_minimum FROM products WHERE id=?1", [&pid], |r| r.get::<_, Option<i64>>(0),
    ).unwrap(), None);
}

#[test]
fn stock_minimum_save_rejects_invalid_values_without_changing_data() {
    let (_d, s) = store();
    let saved = catalog::save_product(&s, &json!({
        "request_key":"minimum-invalid-create",
        "name":"Producto unidad",
        "code":"MIN-UNIT",
        "barcode":"",
        "category":"Prueba",
        "price":"12,34",
        "cost":"4,25",
        "unit":"unidad",
        "stock_minimum":"2"
    })).unwrap();
    let pid = saved["id"].as_str().unwrap().to_owned();
    let original = s.conn().unwrap().query_row(
        "SELECT code,name,price,stock,stock_minimum FROM products WHERE id=?1", [&pid],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?, r.get::<_, Option<i64>>(4)?)),
    ).unwrap();
    let operations_before = count(&s, "operations");
    for (key, value) in [
        ("minimum-fraction-unit", "0,001"),
        ("minimum-negative", "-1"),
        ("minimum-too-precise", "1,0001"),
    ] {
        let request = json!({
            "request_key":key,
            "id":pid,
            "name":"Producto no debe guardarse",
            "code":"MIN-UNIT-CHANGED",
            "barcode":"",
            "category":"Prueba",
            "price":"99,00",
            "cost":"4,25",
            "unit":"unidad",
            "stock_minimum":value
        });
        assert!(catalog::save_product(&s, &request).is_err(), "{key}");
        assert_eq!(s.conn().unwrap().query_row(
            "SELECT code,name,price,stock,stock_minimum FROM products WHERE id=?1", [&pid],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?, r.get::<_, Option<i64>>(4)?)),
        ).unwrap(), original, "{key} changed product data");
        assert_eq!(count(&s, "operations"), operations_before, "{key} was recorded");
    }
    assert_eq!(count(&s, "stock_movements"), 0);
}

fn stock(s: &Store, pid: &str) -> i64 {
    s.conn()
        .unwrap()
        .query_row("SELECT stock FROM products WHERE id=?1", [pid], |r| {
            r.get(0)
        })
        .unwrap()
}

fn stat_row<'a>(summary: &'a Value, group: &str, start: &str, shift: Option<&str>) -> &'a Value {
    summary[group]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["start"] == start && shift.map_or(true, |shift| row["shift"] == shift))
        .unwrap_or_else(|| panic!("missing {group} row for {start} / {shift:?}"))
}

#[test]
fn statistics_net_sales_and_profit_cover_all_calendar_periods_and_shifts() {
    let (_d, s) = store();
    let product = catalog::save_product(
        &s,
        &json!({"request_key":id(),"name":"Alimento","code":"STAT-1","barcode":"","category":"Prueba","price":"10,00","cash_price":"9,00","special_price":"8,00","cost":"2,00","unit":"kg"}),
    )
    .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    catalog::adjust(
        &s,
        &json!({"request_key":id(),"product_id":product,"quantity":"10","kind":"entrada","reason":"Inicio"}),
    )
    .unwrap();

    sales::cash_action(
        &s,
        "cash_open",
        &json!({"request_key":id(),"amount":"0","business_date":"2026-01-05","shift":"manana"}),
    )
    .unwrap();
    let cash_sale = sales::sell(
        &s,
        &json!({"request_key":id(),"payment":"efectivo","lines":[{"product_id":product,"quantity":"1","price_mode":"efectivo"}]}),
    )
    .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    s.conn()
        .unwrap()
        .execute(
            "UPDATE sales SET created_at='2026-01-05 10:00:00' WHERE id=?1",
            [&cash_sale],
        )
        .unwrap();
    let cash_line: String = s
        .conn()
        .unwrap()
        .query_row(
            "SELECT id FROM sale_lines WHERE sale_id=?1",
            [&cash_sale],
            |row| row.get(0),
        )
        .unwrap();
    sales::cash_action(
        &s,
        "cash_close",
        &json!({"request_key":id(),"amount":"9","business_date":"2026-01-05","shift":"manana"}),
    )
    .unwrap();

    sales::cash_action(
        &s,
        "cash_open",
        &json!({"request_key":id(),"amount":"0","business_date":"2026-01-05","shift":"tarde"}),
    )
    .unwrap();
    let special_sale = sales::sell(
        &s,
        &json!({"request_key":id(),"payment":"transferencia","lines":[{"product_id":product,"quantity":"1","price_mode":"especial"}]}),
    )
    .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    s.conn()
        .unwrap()
        .execute(
            "UPDATE sales SET created_at='2026-01-05 15:00:00' WHERE id=?1",
            [&special_sale],
        )
        .unwrap();
    sales::cash_action(
        &s,
        "cash_close",
        &json!({"request_key":id(),"amount":"0","business_date":"2026-01-05","shift":"tarde"}),
    )
    .unwrap();

    sales::cash_action(
        &s,
        "cash_open",
        &json!({"request_key":id(),"amount":"3","business_date":"2026-01-06","shift":"manana"}),
    )
    .unwrap();
    let first_return = sales::return_sale(
        &s,
        &json!({"request_key":id(),"sale_id":cash_sale,"reason":"Devolución parcial","lines":[{"line_id":cash_line,"quantity":"0,333"}]}),
    )
    .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    s.conn()
        .unwrap()
        .execute(
            "UPDATE returns SET created_at='2026-01-06 12:00:00' WHERE id=?1",
            [&first_return],
        )
        .unwrap();
    sales::cash_action(
        &s,
        "cash_close",
        &json!({"request_key":id(),"amount":"0","business_date":"2026-01-06","shift":"manana"}),
    )
    .unwrap();

    sales::cash_action(
        &s,
        "cash_open",
        &json!({"request_key":id(),"amount":"0","business_date":"2026-02-02","shift":"manana"}),
    )
    .unwrap();
    let credit_sale = sales::sell(
        &s,
        &json!({"request_key":id(),"payment":"tarjeta_credito","lines":[{"product_id":product,"quantity":"1","price_mode":"venta"}]}),
    )
    .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    s.conn()
        .unwrap()
        .execute(
            "UPDATE sales SET created_at='2026-02-02 12:00:00' WHERE id=?1",
            [&credit_sale],
        )
        .unwrap();
    sales::cash_action(
        &s,
        "cash_close",
        &json!({"request_key":id(),"amount":"0","business_date":"2026-02-02","shift":"manana"}),
    )
    .unwrap();

    sales::cash_action(
        &s,
        "cash_open",
        &json!({"request_key":id(),"amount":"6","business_date":"2026-07-01","shift":"tarde"}),
    )
    .unwrap();
    let final_return = sales::return_sale(
        &s,
        &json!({"request_key":id(),"sale_id":cash_sale,"reason":"Devolución final","lines":[{"line_id":cash_line,"quantity":"0,667"}]}),
    )
    .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    s.conn()
        .unwrap()
        .execute(
            "UPDATE returns SET created_at='2026-07-01 10:00:00' WHERE id=?1",
            [&final_return],
        )
        .unwrap();
    let debit_sale = sales::sell(
        &s,
        &json!({"request_key":id(),"payment":"tarjeta_debito","lines":[{"product_id":product,"quantity":"1","price_mode":"venta"}]}),
    )
    .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    s.conn()
        .unwrap()
        .execute(
            "UPDATE sales SET created_at='2026-07-01 11:00:00' WHERE id=?1",
            [&debit_sale],
        )
        .unwrap();
    sales::cash_action(
        &s,
        "cash_close",
        &json!({"request_key":id(),"amount":"0","business_date":"2026-07-01","shift":"tarde"}),
    )
    .unwrap();

    catalog::save_product(
        &s,
        &json!({"request_key":id(),"id":product,"name":"Alimento","code":"STAT-1","barcode":"","category":"Prueba","price":"10,00","cash_price":"9,00","special_price":"8,00","cost":"99,00","unit":"kg"}),
    )
    .unwrap();

    let report = statistics::calculate(&s).unwrap();
    assert_eq!(
        stat_row(&report, "daily", "2026-01-05", Some("manana"))["net_sales_cents"],
        "900"
    );
    assert_eq!(
        stat_row(&report, "daily", "2026-01-05", Some("tarde"))["net_sales_cents"],
        "800"
    );
    assert_eq!(
        stat_row(&report, "daily", "2026-01-06", Some("manana"))["net_profit_cents"],
        "-233"
    );
    assert_eq!(
        stat_row(&report, "weekly", "2026-01-05", None)["net_sales_cents"],
        "1400"
    );
    assert_eq!(
        stat_row(&report, "weekly", "2026-01-05", None)["net_profit_cents"],
        "1067"
    );
    assert_eq!(
        stat_row(&report, "monthly", "2026-01-01", None)["net_sales_cents"],
        "1400"
    );
    assert_eq!(
        stat_row(&report, "monthly", "2026-02-01", None)["net_profit_cents"],
        "800"
    );
    assert_eq!(
        stat_row(&report, "semesters", "2026-01-01", None)["net_profit_cents"],
        "1867"
    );
    assert_eq!(
        stat_row(&report, "semesters", "2026-07-01", None)["net_sales_cents"],
        "400"
    );
    assert_eq!(
        stat_row(&report, "yearly", "2026-01-01", None)["net_sales_cents"],
        "2800"
    );
    assert_eq!(
        stat_row(&report, "yearly", "2026-01-01", None)["net_profit_cents"],
        "2200"
    );
}

#[test]
fn statistics_do_not_guess_missing_historical_line_costs() {
    let (_d, s) = store();
    let pid = product(&s, "STAT-UNKNOWN", "unidad", "10", "2");
    cash(&s);
    let sale = sales::sell(
        &s,
        &json!({"request_key":id(),"payment":"efectivo","lines":[{"product_id":pid,"quantity":"1","price_mode":"efectivo"}]}),
    )
    .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let c = s.conn().unwrap();
    c.execute("UPDATE sale_lines SET cost=NULL WHERE sale_id=?1", [&sale])
        .unwrap();
    c.execute("UPDATE products SET cost=999999 WHERE id=?1", [&pid])
        .unwrap();

    let report = statistics::calculate(&s).unwrap();
    let day = &report["daily"].as_array().unwrap()[0];
    assert_eq!(day["net_profit_cents"], Value::Null);
    assert_eq!(day["profit_complete"], false);
    assert_eq!(day["unknown_cost_lines"], 1);
}

#[test]
fn business_day_summary_separates_shift_sales_from_closed_cash() {
    let (_dir, s) = store();
    let cash_product = catalog::save_product(&s, &json!({"request_key":id(),"name":"Efectivo","code":"DAY-CASH","barcode":"","category":"Prueba","price":"5,00","cost":"1,50","unit":"unidad"})).unwrap()["id"].as_str().unwrap().to_string();
    let card_product = catalog::save_product(&s, &json!({"request_key":id(),"name":"Tarjeta","code":"DAY-CARD","barcode":"","category":"Prueba","price":"20,00","cost":"8,00","unit":"unidad"})).unwrap()["id"].as_str().unwrap().to_string();
    for pid in [&cash_product, &card_product] {
        catalog::adjust(&s, &json!({"request_key":id(),"product_id":pid,"quantity":"2","kind":"entrada","reason":"Recepción"})).unwrap();
    }

    sales::cash_action(&s,"cash_open",&json!({"request_key":id(),"amount":"100,00","business_date":"2026-06-14","shift":"manana"})).unwrap();
    let cash_sale = sales::sell(&s,&json!({"request_key":id(),"payment":"efectivo","lines":[{"product_id":cash_product,"quantity":"2","price_mode":"efectivo"}]})).unwrap();
    sales::cash_action(&s,"cash_move",&json!({"request_key":id(),"kind":"salida","amount":"2,00","reason":"Gasto"})).unwrap();
    let morning_close = sales::cash_action(&s,"cash_close",&json!({"request_key":id(),"amount":"107,00","business_date":"2026-06-14","shift":"manana"})).unwrap();
    assert_eq!(morning_close, json!({"expected":10800,"counted":10700,"difference":-100}));

    sales::cash_action(&s,"cash_open",&json!({"request_key":id(),"amount":"50,00","business_date":"2026-06-14","shift":"tarde"})).unwrap();
    let card_sale = sales::sell(&s,&json!({"request_key":id(),"payment":"tarjeta_debito","lines":[{"product_id":card_product,"quantity":"1","price_mode":"venta"}]})).unwrap();
    let line_id: String = s.conn().unwrap().query_row("SELECT id FROM sale_lines WHERE sale_id=?1",[cash_sale["id"].as_str().unwrap()],|row|row.get(0)).unwrap();
    let returned = sales::return_sale(&s,&json!({"request_key":id(),"sale_id":cash_sale["id"],"reason":"Cambio","lines":[{"line_id":line_id,"quantity":"1"}]})).unwrap();
    s.conn().unwrap().execute("UPDATE returns SET created_at='2026-06-14 17:00:00' WHERE id=?1",[returned["id"].as_str().unwrap()]).unwrap();
    let afternoon_close = sales::cash_action(&s,"cash_close",&json!({"request_key":id(),"amount":"45,00","business_date":"2026-06-14","shift":"tarde"})).unwrap();
    assert_eq!(afternoon_close, json!({"expected":4500,"counted":4500,"difference":0}));
    assert_eq!(card_sale["total"], 2000);

    let summary = statistics::business_day_summary(&s,"2026-06-14").unwrap();
    assert_eq!(summary["business_date"], "2026-06-14");
    assert_eq!(summary["manana"],json!({"shift":"manana","session_status":"closed","net_sales_cents":"500","net_profit_cents":"350","profit_complete":true,"unknown_cost_lines":0,"cash":{"expected_cents":"10800","counted_cents":"10700","difference_cents":"-100"}}));
    assert_eq!(summary["tarde"],json!({"shift":"tarde","session_status":"closed","net_sales_cents":"2000","net_profit_cents":"1200","profit_complete":true,"unknown_cost_lines":0,"cash":{"expected_cents":"4500","counted_cents":"4500","difference_cents":"0"}}));
    assert_eq!(summary["total"],json!({"net_sales_cents":"2500","net_profit_cents":"1550","profit_complete":true,"unknown_cost_lines":0}));
}

#[test]
fn business_day_summary_marks_absent_shift_and_unknown_profit() {
    let (_dir, s) = store();
    let pid = catalog::save_product(&s, &json!({"request_key":id(),"name":"Sin coste histórico","code":"DAY-UNKNOWN","barcode":"","category":"Prueba","price":"7,00","cost":"2,00","unit":"unidad"})).unwrap()["id"].as_str().unwrap().to_string();
    catalog::adjust(&s,&json!({"request_key":id(),"product_id":pid,"quantity":"1","kind":"entrada","reason":"Recepción"})).unwrap();
    sales::cash_action(&s,"cash_open",&json!({"request_key":id(),"amount":"0","business_date":"2026-06-15","shift":"manana"})).unwrap();
    let sale = sales::sell(&s,&json!({"request_key":id(),"payment":"tarjeta_debito","lines":[{"product_id":pid,"quantity":"1","price_mode":"venta"}]})).unwrap();
    s.conn().unwrap().execute("UPDATE sale_lines SET cost=NULL WHERE sale_id=?1",[sale["id"].as_str().unwrap()]).unwrap();
    s.conn().unwrap().execute("UPDATE products SET cost=99999 WHERE id=?1",[pid]).unwrap();
    sales::cash_action(&s,"cash_close",&json!({"request_key":id(),"amount":"0","business_date":"2026-06-15","shift":"manana"})).unwrap();

    let summary = statistics::business_day_summary(&s,"2026-06-15").unwrap();
    assert_eq!(summary["manana"],json!({"shift":"manana","session_status":"closed","net_sales_cents":"700","net_profit_cents":null,"profit_complete":false,"unknown_cost_lines":1,"cash":{"expected_cents":"0","counted_cents":"0","difference_cents":"0"}}));
    assert_eq!(summary["tarde"],json!({"shift":"tarde","session_status":"absent","net_sales_cents":"0","net_profit_cents":"0","profit_complete":true,"unknown_cost_lines":0,"cash":null}));
    assert_eq!(summary["total"],json!({"net_sales_cents":"700","net_profit_cents":null,"profit_complete":false,"unknown_cost_lines":1}));
    assert!(statistics::business_day_summary(&s,"2026-02-30").is_err());
}

#[test]
fn afternoon_close_queues_one_snapshot_after_morning_and_replay_keeps_it() {
    let (_dir, s) = store();
    s.save_telegram_settings(&json!({"enabled":true,"token":"synthetic-day-token","chat_id":"-100123456789"})).unwrap();
    let cash_product = product(&s, "DAY-NOTIFY-CASH", "unidad", "5,00", "1");
    let card_product = product(&s, "DAY-NOTIFY-CARD", "unidad", "20,00", "1");
    s.conn().unwrap().execute("UPDATE products SET cost=150 WHERE id=?1", [&cash_product]).unwrap();
    s.conn().unwrap().execute("UPDATE products SET cost=800 WHERE id=?1", [&card_product]).unwrap();
    sales::cash_action(&s,"cash_open",&json!({"request_key":"day-morning-open","amount":"100,00","business_date":"2026-06-14","shift":"manana"})).unwrap();
    let cash_sale = sales::sell(&s,&json!({"request_key":"day-morning-sale","payment":"efectivo","lines":[{"product_id":cash_product,"quantity":"1","price_mode":"efectivo"}]})).unwrap();
    let morning = sales::cash_action(&s,"cash_close",&json!({"request_key":"day-morning-close","amount":"104,00","business_date":"2026-06-14","shift":"manana"})).unwrap();
    assert_eq!(morning, json!({"expected":10500,"counted":10400,"difference":-100}));
    assert_eq!(count(&s, "notification_outbox"), 0);

    sales::cash_action(&s,"cash_open",&json!({"request_key":"day-afternoon-open","amount":"50,00","business_date":"2026-06-14","shift":"tarde"})).unwrap();
    sales::sell(&s,&json!({"request_key":"day-afternoon-sale","payment":"tarjeta_debito","lines":[{"product_id":card_product,"quantity":"1","price_mode":"venta"}]})).unwrap();
    let close_request = json!({"request_key":"day-afternoon-close","amount":"51,00","business_date":"2026-06-14","shift":"tarde"});
    let afternoon = sales::cash_action(&s,"cash_close",&close_request).unwrap();
    assert_eq!(afternoon, json!({"expected":5000,"counted":5100,"difference":100}));
    let (event_type, event_key, content, status, attempts): (String,String,String,String,i64) = s.conn().unwrap().query_row(
        "SELECT event_type,request_key,content,status,attempts FROM notification_outbox", [],
        |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)),
    ).unwrap();
    assert_eq!((event_type,event_key,status,attempts), ("cash_day_summary".into(),"cash_day_summary:2026-06-14".into(),"pending".into(),0));
    assert_eq!(content, "Resumen de fecha comercial: 2026-06-14\n\nMañana (cerrado)\nVentas netas: 5,00 EUR\nGanancia neta: 3,50 EUR\nEfectivo esperado: 105,00 EUR\nEfectivo contado: 104,00 EUR\nDiferencia: -1,00 EUR\n\nTarde (cerrado)\nVentas netas: 20,00 EUR\nGanancia neta: 12,00 EUR\nEfectivo esperado: 50,00 EUR\nEfectivo contado: 51,00 EUR\nDiferencia: 1,00 EUR\n\nTotal del día\nVentas netas: 25,00 EUR\nGanancia neta: 15,50 EUR");
    assert!(!content.contains("synthetic-day-token"));
    assert_eq!(sales::cash_action(&s,"cash_close",&close_request).unwrap(), afternoon);
    assert_eq!(count(&s, "notification_outbox"), 1);
    assert!(sales::cash_action(&s,"cash_close",&json!({"request_key":"day-afternoon-again","amount":"51,00","business_date":"2026-06-14","shift":"tarde"})).is_err());
    assert_eq!(count(&s, "notification_outbox"), 1);

    s.conn().unwrap().execute("UPDATE sale_lines SET cost=NULL WHERE sale_id=?1", [cash_sale["id"].as_str().unwrap()]).unwrap();
    assert_eq!(statistics::business_day_summary(&s,"2026-06-14").unwrap()["total"]["net_profit_cents"], Value::Null);
    let saved_content: String = s.conn().unwrap().query_row("SELECT content FROM notification_outbox", [], |r| r.get(0)).unwrap();
    assert_eq!(saved_content, content);
}

#[test]
fn afternoon_close_without_morning_marks_unknown_profit_and_matches_disabled_result() {
    let mut results = Vec::new();
    for enabled in [true, false] {
        let (_dir, s) = store();
        s.save_telegram_settings(&json!({"enabled":enabled,"token":"synthetic-day-token","chat_id":"-100123456789"})).unwrap();
        let product_id = product(&s, "DAY-UNKNOWN-NOTIFY", "unidad", "7,00", "1");
        sales::cash_action(&s,"cash_open",&json!({"request_key":"only-afternoon-open","amount":"0","business_date":"2026-06-15","shift":"tarde"})).unwrap();
        let sale = sales::sell(&s,&json!({"request_key":"only-afternoon-sale","payment":"tarjeta_debito","lines":[{"product_id":product_id,"quantity":"1","price_mode":"venta"}]})).unwrap();
        s.conn().unwrap().execute("UPDATE sale_lines SET cost=NULL WHERE sale_id=?1", [sale["id"].as_str().unwrap()]).unwrap();
        let close = sales::cash_action(&s,"cash_close",&json!({"request_key":"only-afternoon-close","amount":"0","business_date":"2026-06-15","shift":"tarde"})).unwrap();
        assert_eq!(count(&s,"notification_outbox"), if enabled { 1 } else { 0 });
        if enabled {
            let content: String = s.conn().unwrap().query_row("SELECT content FROM notification_outbox", [], |r| r.get(0)).unwrap();
            assert_eq!(content, "Resumen de fecha comercial: 2026-06-15\n\nMañana (sin turno)\nVentas netas: 0,00 EUR\nGanancia neta: 0,00 EUR\n\nTarde (cerrado)\nVentas netas: 7,00 EUR\nGanancia neta: no disponible\nEfectivo esperado: 0,00 EUR\nEfectivo contado: 0,00 EUR\nDiferencia: 0,00 EUR\n\nTotal del día\nVentas netas: 7,00 EUR\nGanancia neta: no disponible");
        }
        results.push(close);
    }
    assert_eq!(results[0], results[1]);
    assert_eq!(results[0], json!({"expected":0,"counted":0,"difference":0}));
}

#[test]
fn failed_day_notification_does_not_change_the_afternoon_close() {
    let (_dir, s) = store();
    s.save_telegram_settings(&json!({"enabled":true,"token":"synthetic-day-token","chat_id":"-100123456789"})).unwrap();
    s.conn().unwrap().execute_batch("CREATE TRIGGER reject_day_notification BEFORE INSERT ON notification_outbox BEGIN SELECT RAISE(ABORT, 'test outbox failure'); END;").unwrap();
    sales::cash_action(&s,"cash_open",&json!({"request_key":"failed-day-open","amount":"10,00","business_date":"2026-06-16","shift":"tarde"})).unwrap();
    let closed = sales::cash_action(&s,"cash_close",&json!({"request_key":"failed-day-close","amount":"9,00","business_date":"2026-06-16","shift":"tarde"})).unwrap();
    assert_eq!(closed, json!({"expected":1000,"counted":900,"difference":-100}));
    assert_eq!(count(&s,"notification_outbox"), 0);
    assert_eq!(s.conn().unwrap().query_row("SELECT expected,counted FROM cash_sessions WHERE business_date='2026-06-16' AND shift='tarde'", [], |r| Ok((r.get::<_, i64>(0)?,r.get::<_, i64>(1)?))).unwrap(), (1000,900));
    assert_eq!(sales::cash_action(&s,"cash_close",&json!({"request_key":"failed-day-close","amount":"9,00","business_date":"2026-06-16","shift":"tarde"})).unwrap(), closed);
}
fn sold(s: &Store, pid: &str, q: &str) -> Value {
    sales::sell(
        s,
        &json!({"request_key":id(),"payment":"efectivo","lines":[{"product_id":pid,"quantity":q,"price_mode":"efectivo"}]}),
    )
    .unwrap()
}
#[test]
fn decimals_are_exact_and_bounded() {
    assert_eq!(decimal("123,45", 2, ',').unwrap(), 12345);
    assert_eq!(decimal("0,001", 3, ',').unwrap(), 1);
    for s in [
        "1.23",
        "1,001",
        "NaN",
        "1e3",
        "1,2,3",
        "99999999999999999999999",
    ] {
        assert!(decimal(s, 2, ',').is_err(), "{s}");
    }
    assert_eq!(line_total(199, 333).unwrap(), 66);
    assert_eq!(line_total(100, 5).unwrap(), 1);
    assert!(line_total(i64::MAX, 1000).is_err());
}
#[test]
fn products_survive_reopen_and_single_instance_is_enforced() {
    let (d, s) = store();
    let pid = product(&s, "A", "unidad", "2,50", "7");
    assert!(Store::open(&d.path().join("app")).is_err());
    drop(s);
    let s = Store::open(&d.path().join("app")).unwrap();
    assert_eq!(stock(&s, &pid), 7000);
    assert_eq!(count(&s, "products"), 1);
}
#[test]
fn duplicate_sale_changes_stock_and_cash_once() {
    let (_d, s) = store();
    let pid = product(&s, "A", "unidad", "2,50", "7");
    cash(&s);
    let v = json!({"request_key":"same-click","payment":"efectivo","lines":[{"product_id":pid,"quantity":"2","price_mode":"efectivo"}]});
    let first = sales::sell(&s, &v).unwrap();
    assert_eq!(first, sales::sell(&s, &v).unwrap());
    assert_eq!(stock(&s, &pid), 5000);
    assert_eq!(count(&s, "sales"), 1);
    assert_eq!(count(&s, "cash_movements"), 1);
    assert_eq!(count(&s, "stock_movements"), 2);
}
#[test]
fn sale_payment_and_price_modes_are_validated_per_line_atomically() {
    let (_d, s) = store();
    let saved = catalog::save_product(&s, &json!({"request_key":"mode-product","name":"Precios","code":"MODE-1","barcode":"","category":"Prueba","price":"12,00","cash_price":"10,00","special_price":"8,00","cost":"3,00","unit":"unidad"})).unwrap();
    let p = saved["id"].as_str().unwrap();
    let second = product(&s, "MODE-2", "unidad", "20,00", "5");
    catalog::adjust(&s, &json!({"request_key":"mode-stock","product_id":p,"quantity":"5","kind":"entrada","reason":"Inicio"})).unwrap();
    cash(&s);

    for (payment, mode, expected) in [
        ("efectivo", "efectivo", 1000),
        ("transferencia", "venta", 1200),
        ("tarjeta_debito", "especial", 800),
        ("tarjeta_credito", "venta", 1200),
    ] {
        let result = sales::sell(&s, &json!({"request_key":format!("valid-{payment}"),"payment":payment,"lines":[{"product_id":p,"quantity":"1","price_mode":mode}]})).unwrap();
        assert_eq!(result["total"], expected);
        let sale_id = result["id"].as_str().unwrap();
        let (stored_price, stored_mode, stored_cost): (i64, String, i64) = s
            .conn()
            .unwrap()
            .query_row(
                "SELECT price,price_mode,cost FROM sale_lines WHERE sale_id=?1",
                [sale_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(
            (stored_price, stored_mode.as_str(), stored_cost),
            (expected, mode, 300)
        );
    }

    let before_sales = count(&s, "sales");
    let before_lines = count(&s, "sale_lines");
    let before_stock = stock(&s, p);
    for (key, payment, mode) in [
        ("invalid-cash-sale-price", "efectivo", "venta"),
        ("invalid-cash-special-price", "efectivo", "especial"),
        ("invalid-bank-cash-price", "transferencia", "efectivo"),
        ("invalid-debit-unknown-mode", "tarjeta_debito", "otro"),
        ("invalid-payment", "cheque", "venta"),
    ] {
        assert!(sales::sell(&s, &json!({"request_key":key,"payment":payment,"lines":[{"product_id":p,"quantity":"1","price_mode":mode}]})).is_err(), "{key}");
        assert_eq!(count(&s, "sales"), before_sales);
        assert_eq!(count(&s, "sale_lines"), before_lines);
        assert_eq!(stock(&s, p), before_stock);
    }

    // A later invalid line rolls back an earlier valid line in the same sale.
    assert!(sales::sell(&s, &json!({"request_key":"invalid-second-line","payment":"transferencia","lines":[{"product_id":p,"quantity":"1","price_mode":"venta"},{"product_id":second,"quantity":"1","price_mode":"efectivo"}]})).is_err());
    assert_eq!(count(&s, "sales"), before_sales);
    assert_eq!(count(&s, "sale_lines"), before_lines);
    assert_eq!(stock(&s, p), before_stock);
}
#[test]
fn failure_on_second_line_rolls_back_entire_sale() {
    let (_d, s) = store();
    let a = product(&s, "A", "unidad", "1", "3");
    let b = product(&s, "B", "unidad", "2", "0");
    cash(&s);
    let v = json!({"request_key":"retry","payment":"efectivo","lines":[{"product_id":a,"quantity":"1","price_mode":"efectivo"},{"product_id":b,"quantity":"1","price_mode":"efectivo"}]});
    assert!(sales::sell(&s, &v).is_err());
    assert_eq!(stock(&s, &a), 3000);
    assert_eq!(count(&s, "sales"), 0);
    assert_eq!(count(&s, "sale_lines"), 0);
    assert_eq!(count(&s, "cash_movements"), 0);
    assert_eq!(count(&s, "stock_movements"), 1);
    catalog::adjust(&s,&json!({"request_key":id(),"product_id":b,"quantity":"1","kind":"entrada","reason":"Reposición"})).unwrap();
    assert!(sales::sell(&s, &v).is_ok());
}
#[test]
fn partial_returns_preserve_cents_and_reject_overreturn() {
    let (_d, s) = store();
    let p = product(&s, "KG", "kg", "0,01", "1");
    cash(&s);
    let sale = sold(&s, &p, "1");
    let lid: String = s
        .conn()
        .unwrap()
        .query_row("SELECT id FROM sale_lines", [], |r| r.get(0))
        .unwrap();
    let mut refunded = 0;
    for q in ["0,333", "0,333", "0,334"] {
        let req = json!({"request_key":id(),"sale_id":sale["id"],"reason":"Devolución parcial","lines":[{"line_id":lid,"quantity":q}]});
        let result = sales::return_sale(&s, &req).unwrap();
        assert_eq!(result, sales::return_sale(&s, &req).unwrap());
        refunded += result["total"].as_i64().unwrap();
    }
    assert_eq!(refunded, 1);
    assert_eq!(stock(&s, &p), 1000);
    assert_eq!(count(&s, "returns"), 3);
    assert!(sales::return_sale(&s,&json!({"request_key":id(),"sale_id":sale["id"],"reason":"Exceso","lines":[{"line_id":lid,"quantity":"0,001"}]})).is_err());
    assert_eq!(count(&s, "returns"), 3);
}
#[test]
fn employee_returns_restore_stock_record_actor_and_only_refund_cash_sales() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let admin_password = "clave-admin-devolucion-2026";
    let employee_password = "clave-empleado-devolucion-2026";
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":admin_password})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":admin_password})).unwrap();
    let employee = runtime.execute("user_create_employee", json!({"username":"worker","password":employee_password})).unwrap();
    let actor = employee["id"].as_str().unwrap();
    let first = product(&runtime.store, "RETURN-EMP-1", "unidad", "2,00", "5");
    let second = product(&runtime.store, "RETURN-EMP-2", "unidad", "3,00", "2");
    runtime.execute("cash_open", json!({"request_key":"return-employee-open","amount":"0,00","business_date":"2026-09-24","shift":"manana"})).unwrap();
    let cash_sale = runtime.execute("sale", json!({"request_key":"return-employee-cash-sale","payment":"efectivo","lines":[{"product_id":first,"quantity":"2","price_mode":"efectivo"},{"product_id":second,"quantity":"1","price_mode":"efectivo"}]})).unwrap();
    let noncash_sale = runtime.execute("sale", json!({"request_key":"return-employee-transfer-sale","payment":"transferencia","lines":[{"product_id":first,"quantity":"1","price_mode":"venta"}]})).unwrap();
    let c = runtime.store.conn().unwrap();
    let cash_first_line: String = c.query_row("SELECT id FROM sale_lines WHERE sale_id=?1 AND product_id=?2", rusqlite::params![cash_sale["id"].as_str().unwrap(),first], |r| r.get(0)).unwrap();
    let cash_second_line: String = c.query_row("SELECT id FROM sale_lines WHERE sale_id=?1 AND product_id=?2", rusqlite::params![cash_sale["id"].as_str().unwrap(),second], |r| r.get(0)).unwrap();
    let transfer_line: String = c.query_row("SELECT id FROM sale_lines WHERE sale_id=?1", [noncash_sale["id"].as_str().unwrap()], |r| r.get(0)).unwrap();
    drop(c);
    assert_eq!((stock(&runtime.store,&first),stock(&runtime.store,&second)), (2000,1000));
    assert_eq!(count(&runtime.store,"cash_movements"), 1);
    runtime.execute("auth_logout", json!({})).unwrap();
    runtime.execute("auth_login", json!({"username":"worker","password":employee_password})).unwrap();

    let partial_request = json!({"request_key":"return-employee-partial","sale_id":cash_sale["id"],"reason":"Una unidad devuelta","lines":[{"line_id":cash_first_line,"quantity":"1"}],"role":"Admin"});
    let partial = runtime.execute("return", partial_request.clone()).unwrap();
    assert_eq!(partial["total"], 200);
    assert_eq!(runtime.execute("return", partial_request).unwrap(), partial);
    assert_eq!(stock(&runtime.store,&first), 3000);
    assert_eq!(count(&runtime.store,"returns"), 1);
    assert_eq!(count(&runtime.store,"cash_movements"), 2);
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT actor_user_id FROM returns WHERE id=?1", [partial["id"].as_str().unwrap()], |r| r.get::<_, String>(0)).unwrap(), actor);
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT amount,actor_user_id FROM cash_movements WHERE reference=?1", [partial["id"].as_str().unwrap()], |r| Ok((r.get::<_, i64>(0)?,r.get::<_, String>(1)?))).unwrap(), (-200,actor.into()));

    let db_path = runtime.store.active().unwrap().join("data.sqlite");
    for request in [
        json!({"request_key":"return-bad-sale","sale_id":"missing-sale","reason":"Inválida","lines":[{"line_id":cash_first_line,"quantity":"1"}]}),
        json!({"request_key":"return-bad-line","sale_id":cash_sale["id"],"reason":"Inválida","lines":[{"line_id":"missing-line","quantity":"1"}]}),
        json!({"request_key":"return-wrong-sale-line","sale_id":cash_sale["id"],"reason":"Inválida","lines":[{"line_id":transfer_line,"quantity":"1"}]}),
        json!({"request_key":"return-too-many","sale_id":cash_sale["id"],"reason":"Inválida","lines":[{"line_id":cash_first_line,"quantity":"2"}]}),
        json!({"request_key":"return-rollback","sale_id":cash_sale["id"],"reason":"Inválida","lines":[{"line_id":cash_first_line,"quantity":"1"},{"line_id":"missing-line","quantity":"1"}]}),
    ] {
        let before = fs::read(&db_path).unwrap();
        assert!(runtime.execute("return", request).is_err());
        assert_eq!(fs::read(&db_path).unwrap(), before);
    }
    assert_eq!(stock(&runtime.store,&first), 3000);
    assert_eq!(count(&runtime.store,"returns"), 1);

    let complete = runtime.execute("return", json!({"request_key":"return-employee-complete","sale_id":cash_sale["id"],"reason":"Resto devuelto","lines":[{"line_id":cash_first_line,"quantity":"1"},{"line_id":cash_second_line,"quantity":"1"}]})).unwrap();
    assert_eq!(complete["total"], 500);
    assert_eq!((stock(&runtime.store,&first),stock(&runtime.store,&second)), (4000,2000));
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT returned FROM sale_lines WHERE id=?1", [&cash_first_line], |r| r.get::<_, i64>(0)).unwrap(), 2000);
    assert_eq!(count(&runtime.store,"cash_movements"), 3);
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT amount FROM cash_movements WHERE reference=?1", [complete["id"].as_str().unwrap()], |r| r.get::<_, i64>(0)).unwrap(), -500);

    let noncash = runtime.execute("return", json!({"request_key":"return-employee-transfer","sale_id":noncash_sale["id"],"reason":"Transferencia devuelta","lines":[{"line_id":transfer_line,"quantity":"1"}]})).unwrap();
    assert_eq!(noncash["total"], 200);
    assert_eq!(stock(&runtime.store,&first), 5000);
    assert_eq!(count(&runtime.store,"cash_movements"), 3);
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT actor_user_id FROM returns WHERE id=?1", [noncash["id"].as_str().unwrap()], |r| r.get::<_, String>(0)).unwrap(), actor);
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT COUNT(*) FROM stock_movements WHERE reference IN (?1,?2,?3) AND kind='devolución'", rusqlite::params![partial["id"].as_str().unwrap(),complete["id"].as_str().unwrap(),noncash["id"].as_str().unwrap()], |r| r.get::<_, i64>(0)).unwrap(), 4);
}
#[test]
fn return_undo_allows_only_author_or_admin_and_compensates_open_cash() {
    let (_dir, source_store) = store();
    let mut runtime = Runtime::new(source_store);
    let admin_password = "clave-admin-undo-2026";
    let author_password = "clave-autor-undo-2026";
    let other_password = "clave-otro-undo-2026";
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":admin_password})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":admin_password})).unwrap();
    let author = runtime.execute("user_create_employee", json!({"username":"author","password":author_password})).unwrap();
    runtime.execute("user_create_employee", json!({"username":"other","password":other_password})).unwrap();
    let product_id = product(&runtime.store,"UNDO-OPEN","unidad","2,00","3");
    runtime.execute("cash_open",json!({"request_key":"undo-open","amount":"0,00","business_date":"2026-09-24","shift":"manana"})).unwrap();
    let sale = runtime.execute("sale",json!({"request_key":"undo-open-sale","payment":"efectivo","lines":[{"product_id":product_id,"quantity":"2","price_mode":"efectivo"}]})).unwrap();
    let line_id: String = runtime.store.conn().unwrap().query_row("SELECT id FROM sale_lines WHERE sale_id=?1",[sale["id"].as_str().unwrap()],|r|r.get(0)).unwrap();
    runtime.execute("auth_logout",json!({})).unwrap();
    runtime.execute("auth_login",json!({"username":"author","password":author_password})).unwrap();
    let returned = runtime.execute("return",json!({"request_key":"undo-open-return","sale_id":sale["id"],"reason":"Una unidad","lines":[{"line_id":line_id,"quantity":"1"}]})).unwrap();
    assert_eq!(stock(&runtime.store,&product_id),2000);
    runtime.execute("auth_logout",json!({})).unwrap();
    runtime.execute("auth_login",json!({"username":"other","password":other_password})).unwrap();
    let db_path = runtime.store.active().unwrap().join("data.sqlite");
    let before = fs::read(&db_path).unwrap();
    assert!(runtime.execute("return_undo",json!({"request_key":"undo-forged","return_id":returned["id"],"reason":"Otro usuario","role":"Admin"})).is_err());
    assert_eq!(fs::read(&db_path).unwrap(),before);
    runtime.execute("auth_logout",json!({})).unwrap();
    runtime.execute("auth_login",json!({"username":"author","password":author_password})).unwrap();
    let request=json!({"request_key":"undo-by-author","return_id":returned["id"],"reason":"Corrección","role":"Admin"});
    let undone=runtime.execute("return_undo",request.clone()).unwrap();
    assert_eq!(undone["cash"],"movement");
    assert_eq!(runtime.execute("return_undo",request).unwrap(),undone);
    assert_eq!(stock(&runtime.store,&product_id),1000);
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT returned FROM sale_lines WHERE id=?1",[&line_id],|r|r.get::<_,i64>(0)).unwrap(),0);
    assert_eq!(count(&runtime.store,"returns"),1);
    assert_eq!(count(&runtime.store,"return_lines"),1);
    assert_eq!(count(&runtime.store,"return_reversals"),1);
    assert_eq!(count(&runtime.store,"cash_movements"),3);
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT amount,actor_user_id FROM cash_movements WHERE reference=?1",[undone["id"].as_str().unwrap()],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?))).unwrap(),(200,author["id"].as_str().unwrap().into()));
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT quantity FROM stock_movements WHERE reference=?1",[undone["id"].as_str().unwrap()],|r|r.get::<_,i64>(0)).unwrap(),-1000);
    let report = statistics::calculate(&runtime.store).unwrap();
    let net_sales: i64 = report["yearly"].as_array().unwrap().iter().map(|year| year["net_sales_cents"].as_str().unwrap().parse::<i64>().unwrap()).sum();
    assert_eq!(net_sales, 400);
    let before = fs::read(&db_path).unwrap();
    assert!(runtime.execute("return_undo",json!({"request_key":"undo-duplicate","return_id":returned["id"],"reason":"Otra vez"})).is_err());
    assert_eq!(fs::read(&db_path).unwrap(),before);
}

#[test]
fn return_undo_admin_non_cash_timeout_and_insufficient_stock_are_atomic() {
    let (_dir, source_store) = store();
    let mut runtime = Runtime::new(source_store);
    let admin_password="clave-admin-undo-no-cash";
    let employee_password="clave-empleado-undo-no-cash";
    runtime.execute("admin_bootstrap",json!({"username":"owner","password":admin_password})).unwrap();
    runtime.execute("auth_login",json!({"username":"owner","password":admin_password})).unwrap();
    runtime.execute("user_create_employee",json!({"username":"worker","password":employee_password})).unwrap();
    let product_id=product(&runtime.store,"UNDO-NONCASH","unidad","2,00","2");
    runtime.execute("cash_open",json!({"request_key":"undo-no-cash-open","amount":"0,00","business_date":"2026-09-24","shift":"manana"})).unwrap();
    let first_sale=runtime.execute("sale",json!({"request_key":"undo-transfer-sale-1","payment":"transferencia","lines":[{"product_id":product_id,"quantity":"1","price_mode":"venta"}]})).unwrap();
    let first_line: String=runtime.store.conn().unwrap().query_row("SELECT id FROM sale_lines WHERE sale_id=?1",[first_sale["id"].as_str().unwrap()],|r|r.get(0)).unwrap();
    runtime.execute("auth_logout",json!({})).unwrap();
    runtime.execute("auth_login",json!({"username":"worker","password":employee_password})).unwrap();
    let first_return=runtime.execute("return",json!({"request_key":"undo-transfer-return-1","sale_id":first_sale["id"],"reason":"Devolución","lines":[{"line_id":first_line,"quantity":"1"}]})).unwrap();
    runtime.execute("auth_logout",json!({})).unwrap();
    runtime.execute("auth_login",json!({"username":"owner","password":admin_password})).unwrap();
    let undone=runtime.execute("return_undo",json!({"request_key":"undo-transfer-admin","return_id":first_return["id"],"reason":"Admin corrige"})).unwrap();
    assert_eq!(undone["cash"],"none");
    assert_eq!(stock(&runtime.store,&product_id),1000);
    assert_eq!(count(&runtime.store,"cash_movements"),0);
    assert_eq!(count(&runtime.store,"cash_compensations"),0);

    let second_sale=runtime.execute("sale",json!({"request_key":"undo-transfer-sale-2","payment":"transferencia","lines":[{"product_id":product_id,"quantity":"1","price_mode":"venta"}]})).unwrap();
    let second_line: String=runtime.store.conn().unwrap().query_row("SELECT id FROM sale_lines WHERE sale_id=?1",[second_sale["id"].as_str().unwrap()],|r|r.get(0)).unwrap();
    let second_return=runtime.execute("return",json!({"request_key":"undo-transfer-return-2","sale_id":second_sale["id"],"reason":"Devolución","lines":[{"line_id":second_line,"quantity":"1"}]})).unwrap();
    runtime.store.conn().unwrap().execute("UPDATE returns SET created_at=datetime('now','-25 hours') WHERE id=?1",[second_return["id"].as_str().unwrap()]).unwrap();
    let db_path=runtime.store.active().unwrap().join("data.sqlite");
    let before=fs::read(&db_path).unwrap();
    assert!(runtime.execute("return_undo",json!({"request_key":"undo-expired","return_id":second_return["id"],"reason":"Fuera de plazo","now":"2000-01-01"})).is_err());
    assert_eq!(fs::read(&db_path).unwrap(),before);
    runtime.store.conn().unwrap().execute("UPDATE returns SET created_at=CURRENT_TIMESTAMP WHERE id=?1",[second_return["id"].as_str().unwrap()]).unwrap();
    runtime.execute("sale",json!({"request_key":"undo-use-returned-stock","payment":"transferencia","lines":[{"product_id":product_id,"quantity":"1","price_mode":"venta"}]})).unwrap();
    assert_eq!(stock(&runtime.store,&product_id),0);
    let before=fs::read(&db_path).unwrap();
    assert!(runtime.execute("return_undo",json!({"request_key":"undo-no-stock","return_id":second_return["id"],"reason":"Sin existencias"})).is_err());
    assert_eq!(fs::read(&db_path).unwrap(),before);
    assert_eq!(count(&runtime.store,"return_reversals"),1);
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT returned FROM sale_lines WHERE id=?1",[&second_line],|r|r.get::<_,i64>(0)).unwrap(),1000);
}

#[test]
fn return_undo_after_refund_shift_closes_keeps_both_closures_unchanged() {
    let (dir, source_store)=store();
    let mut runtime=Runtime::new(source_store);
    let password="clave-admin-undo-cerrada";
    runtime.execute("admin_bootstrap",json!({"username":"owner","password":password})).unwrap();
    runtime.execute("auth_login",json!({"username":"owner","password":password})).unwrap();
    let product_id=product(&runtime.store,"UNDO-CLOSED","unidad","2,00","1");
    let sale_shift=runtime.execute("cash_open",json!({"request_key":"undo-closed-open-sale","amount":"0,00","business_date":"2026-09-24","shift":"manana"})).unwrap();
    let sale=runtime.execute("sale",json!({"request_key":"undo-closed-sale","payment":"efectivo","lines":[{"product_id":product_id,"quantity":"1","price_mode":"efectivo"}]})).unwrap();
    let line_id: String=runtime.store.conn().unwrap().query_row("SELECT id FROM sale_lines WHERE sale_id=?1",[sale["id"].as_str().unwrap()],|r|r.get(0)).unwrap();
    runtime.execute("cash_close",json!({"request_key":"undo-closed-close-sale","business_date":"2026-09-24","shift":"manana","amount":"2,00"})).unwrap();
    let refund_shift=runtime.execute("cash_open",json!({"request_key":"undo-closed-open-refund","amount":"5,00","business_date":"2026-09-24","shift":"tarde"})).unwrap();
    let returned=runtime.execute("return",json!({"request_key":"undo-closed-return","sale_id":sale["id"],"reason":"Cambio","lines":[{"line_id":line_id,"quantity":"1"}]})).unwrap();
    runtime.execute("cash_close",json!({"request_key":"undo-closed-close-refund","business_date":"2026-09-24","shift":"tarde","amount":"3,00"})).unwrap();
    let closed_before=rows(&runtime.store.conn().unwrap(),"SELECT id,expected,counted FROM cash_sessions ORDER BY rowid").unwrap();
    let cash_count=count(&runtime.store,"cash_movements");
    let undone=runtime.execute("return_undo",json!({"request_key":"undo-closed-action","return_id":returned["id"],"reason":"Corrección"})).unwrap();
    assert_eq!(undone["cash"],"compensation");
    assert_eq!(stock(&runtime.store,&product_id),0);
    assert_eq!(count(&runtime.store,"cash_movements"),cash_count);
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT session_id,amount FROM cash_compensations WHERE reversal_id=?1",[undone["id"].as_str().unwrap()],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?))).unwrap(),(refund_shift["id"].as_str().unwrap().into(),200));
    assert_ne!(sale_shift["id"],refund_shift["id"]);
    let closed_after=rows(&runtime.store.conn().unwrap(),"SELECT id,expected,counted FROM cash_sessions ORDER BY rowid").unwrap();
    assert_eq!(closed_after,closed_before);
    let archive=runtime.store.backup(dir.path(),false).unwrap();
    let (_target_dir,target)=store();
    target.restore(&archive,true).unwrap();
    assert_eq!(rows(&target.conn().unwrap(),"SELECT id,expected,counted FROM cash_sessions ORDER BY rowid").unwrap(),closed_before);
    assert_eq!(target.conn().unwrap().query_row("SELECT session_id,amount FROM cash_compensations WHERE reversal_id=?1",[undone["id"].as_str().unwrap()],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?))).unwrap(),(refund_shift["id"].as_str().unwrap().into(),200));
}

#[test]
fn employee_end_to_end_cash_receipt_return_and_undo_preserves_denials() {
    let (_dir, source_store) = store();
    let mut runtime = Runtime::new(source_store);
    let admin_password = "clave-admin-recorrido-completo";
    let employee_password = "clave-empleado-recorrido-completo";
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":admin_password})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":admin_password})).unwrap();
    let employee = runtime.execute("user_create_employee", json!({"username":"worker","password":employee_password})).unwrap();
    let supplier = runtime.execute("supplier_save", json!({"request_key":"walk-supplier","name":"Proveedor","phone":"","email":"","notes":""})).unwrap();
    let product_id = product(&runtime.store, "WALK-FLOW", "unidad", "2,00", "0");
    runtime.execute("auth_logout", json!({})).unwrap();
    runtime.execute("auth_login", json!({"username":"worker","password":employee_password})).unwrap();

    let db_path = runtime.store.active().unwrap().join("data.sqlite");
    let before = fs::read(&db_path).unwrap();
    for (kind, payload) in [
        ("stock_adjust", json!({"request_key":"walk-denied-stock","product_id":product_id,"quantity":"1","kind":"entrada","reason":"No autorizado","role":"Admin"})),
        ("supplier_save", json!({"request_key":"walk-denied-supplier","name":"Otro","phone":"","email":"","notes":"","role":"Admin"})),
        ("statistics", json!({"role":"Admin"})),
    ] {
        assert_eq!(runtime.execute(kind,payload).unwrap_err().to_string(),"Operación no permitida");
        assert_eq!(fs::read(&db_path).unwrap(),before);
    }

    let shift = runtime.execute("cash_open",json!({"request_key":"walk-open","amount":"20,00","business_date":"2026-09-24","shift":"manana"})).unwrap();
    runtime.execute("cash_move",json!({"request_key":"walk-in","kind":"entrada","amount":"5,00","reason":"Cambio"})).unwrap();
    runtime.execute("cash_move",json!({"request_key":"walk-out","kind":"salida","amount":"3,00","reason":"Transporte"})).unwrap();
    assert_eq!(runtime.execute("cash_status",json!({})).unwrap()["expected"],2200);
    let receipt = runtime.execute("supplier_receive",json!({"request_key":"walk-receipt","supplier_id":supplier["id"],"reference":"Albarán","lines":[{"product_id":product_id,"quantity":"2"}]})).unwrap();
    assert_eq!(receipt["lines"],1);
    assert_eq!(stock(&runtime.store,&product_id),2000);
    let sold = runtime.execute("sale",json!({"request_key":"walk-sale","payment":"efectivo","lines":[{"product_id":product_id,"quantity":"1","price_mode":"efectivo"}]})).unwrap();
    let sale_line_id: String = runtime.store.conn().unwrap().query_row("SELECT id FROM sale_lines WHERE sale_id=?1",[sold["id"].as_str().unwrap()],|row|row.get(0)).unwrap();
    let returned = runtime.execute("return",json!({"request_key":"walk-return","sale_id":sold["id"],"reason":"Cambio","lines":[{"line_id":sale_line_id,"quantity":"1"}]})).unwrap();
    assert_eq!(stock(&runtime.store,&product_id),2000);
    assert_eq!(runtime.execute("cash_status",json!({})).unwrap()["expected"],2200);
    let history = runtime.execute("sales_history",json!({"page":0,"page_size":50})).unwrap();
    assert_eq!(history["returns"][0]["can_undo"],true);
    let reversed = runtime.execute("return_undo",json!({"request_key":"walk-undo","return_id":returned["id"],"reason":"Corrección"})).unwrap();
    assert_eq!(reversed["cash"],"movement");
    assert_eq!(stock(&runtime.store,&product_id),1000);
    assert_eq!(runtime.execute("cash_status",json!({})).unwrap()["expected"],2400);
    assert_eq!(runtime.execute("sales_history",json!({"page":0,"page_size":50})).unwrap()["returns"][0]["status"],"reversed");
    let closed = runtime.execute("cash_close",json!({"request_key":"walk-close","business_date":"2026-09-24","shift":"manana","amount":"24,00"})).unwrap();
    assert_eq!(closed["difference"],0);
    assert_eq!(runtime.execute("cash_status",json!({})).unwrap(),Value::Null);
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT opened_by_user_id,closed_by_user_id FROM cash_sessions WHERE id=?1",[shift["id"].as_str().unwrap()],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?))).unwrap(),(employee["id"].as_str().unwrap().into(),employee["id"].as_str().unwrap().into()));
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT actor_user_id FROM return_reversals WHERE id=?1",[reversed["id"].as_str().unwrap()],|row|row.get::<_,String>(0)).unwrap(),employee["id"]);
}
#[test]
fn history_preserves_name_price_and_adjustments() {
    let (_d, s) = store();
    let p = product(&s, "A", "unidad", "9,99", "3");
    cash(&s);
    sold(&s, &p, "1");
    catalog::save_product(&s,&json!({"request_key":id(),"id":p,"name":"Nombre nuevo","code":"B","barcode":"","category":"","price":"20","cost":"1","unit":"unidad"})).unwrap();
    let snap = s.snapshot().unwrap();
    assert_eq!(snap["sale_lines"][0]["description"], "Producto A");
    assert_eq!(snap["sale_lines"][0]["price"], 999);
    assert!(s
        .conn()
        .unwrap()
        .execute("DELETE FROM stock_movements", [])
        .is_err());
    assert!(catalog::adjust(&s,&json!({"request_key":id(),"product_id":p,"quantity":"-3","kind":"ajuste","reason":"Exceso"})).is_err());
    assert_eq!(stock(&s, &p), 2000);
}
#[test]
fn sales_history_filters_inclusive_dates_and_pages_without_gaps() {
    let (_d, s) = store();
    let c = s.conn().unwrap();
    c.execute(
        "INSERT INTO cash_sessions(id,opening) VALUES('history-cash',0)",
        [],
    )
    .unwrap();
    c.execute("INSERT INTO sales(id,request_key,created_at,total,payment,session_id) VALUES('before','before','2026-04-30 23:59:59',10,'efectivo','history-cash')", []).unwrap();
    c.execute("INSERT INTO sales(id,request_key,created_at,total,payment,session_id) VALUES('first-day','first','2026-05-01 00:00:00',11,'transferencia','history-cash')", []).unwrap();
    for i in 0..203 {
        c.execute(
            "INSERT INTO sales(id,request_key,created_at,total,payment,session_id) VALUES(?1,?2,?3,12,'tarjeta_debito','history-cash')",
            rusqlite::params![format!("middle-{i}"), format!("request-{i}"), format!("2026-05-15 {:02}:00:00", i % 24)],
        ).unwrap();
    }
    c.execute("INSERT INTO sales(id,request_key,created_at,total,payment,session_id) VALUES('last-day','last','2026-05-31 23:59:59',13,'tarjeta_credito','history-cash')", []).unwrap();
    c.execute("INSERT INTO sales(id,request_key,created_at,total,payment,session_id) VALUES('after','after','2026-06-01 00:00:00',14,'efectivo','history-cash')", []).unwrap();
    drop(c);

    let mut found = Vec::new();
    let mut page = 0;
    loop {
        let result = s
            .sales_history(&json!({
                "from_date":"2026-05-01", "to_date":"2026-05-31",
                "start_utc":"2026-05-01 00:00:00", "end_utc":"2026-06-01 00:00:00",
                "page":page, "page_size":50
            }))
            .unwrap();
        assert_eq!(result["total"], 205);
        found.extend(
            result["sales"]
                .as_array()
                .unwrap()
                .iter()
                .map(|sale| sale["id"].as_str().unwrap().to_string()),
        );
        if found.len() as i64 >= result["total"].as_i64().unwrap() {
            break;
        }
        page += 1;
    }
    assert_eq!(found.len(), 205);
    assert_eq!(
        found.iter().collect::<std::collections::HashSet<_>>().len(),
        205
    );
    assert!(found.contains(&"first-day".to_string()));
    assert!(found.contains(&"last-day".to_string()));
    assert!(!found.contains(&"before".to_string()));
    assert!(!found.contains(&"after".to_string()));
}

#[test]
fn sales_history_rejects_invalid_dates_ranges_and_pages() {
    let (_d, s) = store();
    for payload in [
        json!({"from_date":"2026-02-30","to_date":"2026-03-01","start_utc":"2026-02-30 00:00:00","end_utc":"2026-03-02 00:00:00","page":0,"page_size":50}),
        json!({"from_date":"2026-03-02","to_date":"2026-03-01","start_utc":"2026-03-02 00:00:00","end_utc":"2026-03-02 12:00:00","page":0,"page_size":50}),
        json!({"page":-1,"page_size":50}),
        json!({"page":0,"page_size":101}),
    ] {
        assert!(s.sales_history(&payload).is_err());
    }
}

#[test]
fn employee_reads_history_without_sensitive_fields_and_cannot_read_statistics() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let password = "clave-elegida-por-propietario";
    let admin = runtime.execute("admin_bootstrap", json!({"username":"owner","password":password})).unwrap();
    let c = runtime.store.conn().unwrap();
    c.execute("INSERT INTO cash_sessions(id,opening) VALUES('employee-history-cash',0)", []).unwrap();
    c.execute("INSERT INTO products(id,code,name,category,price,cost,unit,stock) VALUES('employee-history-product','H-1','Producto','Prueba',1000,777,'unidad',10)", []).unwrap();
    for (sale_id, date) in [
        ("old", "2025-01-01 10:00:00"),
        ("first", "2026-05-01 10:00:00"),
        ("second", "2026-05-31 10:00:00"),
        ("later", "2026-06-01 10:00:00"),
    ] {
        c.execute("INSERT INTO sales(id,request_key,created_at,total,payment,session_id) VALUES(?1,?2,?3,1000,'efectivo','employee-history-cash')", rusqlite::params![sale_id, format!("secret-{sale_id}"), date]).unwrap();
        c.execute("INSERT INTO sale_lines(id,sale_id,product_id,description,code,price,quantity,total,returned,cost,price_mode) VALUES(?1,?2,'employee-history-product','Producto','H-1',1000,1000,1000,0,777,'venta')", rusqlite::params![format!("line-{sale_id}"), sale_id]).unwrap();
    }
    let hash: String = c.query_row("SELECT password_hash FROM users WHERE id=?1", [admin["id"].as_str().unwrap()], |row| row.get(0)).unwrap();
    c.execute("INSERT INTO users(id,username,role,password_hash) VALUES(?1,'employee','Empleado',?2)", rusqlite::params![id(),hash]).unwrap();
    drop(c);

    runtime.execute("auth_login", json!({"username":"employee","password":password})).unwrap();
    assert_eq!(runtime.execute("statistics", json!({"role":"Admin"})).unwrap_err().to_string(), "Operación no permitida");
    let unfiltered = runtime.execute("sales_history", json!({"page":0,"page_size":100,"role":"Admin"})).unwrap();
    assert_eq!(unfiltered["total"], 4);
    assert!(unfiltered["sales"].as_array().unwrap().iter().any(|sale| sale["id"] == "old"));

    let mut seen = Vec::new();
    for page in 0..3 {
        let history = runtime.execute("sales_history", json!({
            "from_date":"2026-05-01", "to_date":"2026-05-31",
            "start_utc":"2026-05-01 00:00:00", "end_utc":"2026-06-01 00:00:00",
            "page":page, "page_size":1, "role":"Admin"
        })).unwrap();
        assert_eq!(history["total"], 2);
        assert_eq!(history["page"], page);
        assert_eq!(history["page_size"], 1);
        let sales = history["sales"].as_array().unwrap();
        let lines = history["sale_lines"].as_array().unwrap();
        if page == 2 {
            assert!(sales.is_empty());
            assert!(lines.is_empty());
            continue;
        }
        assert_eq!(sales.len(), 1);
        assert_eq!(lines.len(), 1);
        let sale = sales[0].as_object().unwrap();
        let line = lines[0].as_object().unwrap();
        assert_eq!(sale.keys().map(String::as_str).collect::<Vec<_>>(), ["created_at","delivery_id","id","payment","total"]);
        assert_eq!(sale["delivery_id"], Value::Null);
        assert_eq!(line.keys().map(String::as_str).collect::<Vec<_>>(), ["code","description","id","price","product_id","quantity","returned","sale_id","total"]);
        assert_eq!(line["sale_id"], sale["id"]);
        seen.push(sale["id"].as_str().unwrap().to_owned());
        assert!(!history.to_string().contains("secret-"));
        assert!(!history.to_string().contains("cost"));
        assert!(!history.to_string().contains("profit"));
    }
    assert_eq!(seen, ["second", "first"]);
    assert!(runtime.execute("sales_history", json!({"page":0,"page_size":101})).is_err());

    runtime.execute("auth_logout", json!({})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":password})).unwrap();
    let admin_history = runtime.execute("sales_history", json!({"page":0,"page_size":1})).unwrap();
    assert_eq!(admin_history["total"], 4);
    assert_eq!(admin_history["sales"][0]["request_key"], "secret-later");
    assert_eq!(admin_history["sale_lines"][0]["cost"], 777);
    assert!(runtime.execute("statistics", json!({})).is_ok());
}

#[test]
fn sales_history_projects_returns_and_reversal_eligibility_per_authenticated_user() {
    let (_dir, source_store) = store();
    let mut runtime = Runtime::new(source_store);
    let admin_password = "clave-admin-historial-devolucion";
    let author_password = "clave-autor-historial-devolucion";
    let other_password = "clave-otro-historial-devolucion";
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":admin_password})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":admin_password})).unwrap();
    runtime.execute("user_create_employee", json!({"username":"author","password":author_password})).unwrap();
    runtime.execute("user_create_employee", json!({"username":"other","password":other_password})).unwrap();
    let product_id = product(&runtime.store,"HISTORY-RETURN","unidad","2,00","1");
    runtime.execute("cash_open",json!({"request_key":"history-return-open","amount":"0,00","business_date":"2026-09-24","shift":"manana"})).unwrap();
    let sale = runtime.execute("sale",json!({"request_key":"history-return-sale","payment":"efectivo","lines":[{"product_id":product_id,"quantity":"1","price_mode":"efectivo"}]})).unwrap();
    let line_id: String = runtime.store.conn().unwrap().query_row("SELECT id FROM sale_lines WHERE sale_id=?1",[sale["id"].as_str().unwrap()],|r|r.get(0)).unwrap();
    let query = json!({"page":0,"page_size":10,"role":"Admin","now":"2000-01-01"});
    let before = runtime.execute("sales_history",query.clone()).unwrap();
    assert!(before["returns"].as_array().unwrap().is_empty());
    assert!(before["return_lines"].as_array().unwrap().is_empty());

    runtime.execute("auth_logout",json!({})).unwrap();
    runtime.execute("auth_login",json!({"username":"author","password":author_password})).unwrap();
    let returned = runtime.execute("return",json!({"request_key":"history-return-action","sale_id":sale["id"],"reason":"Cambio de talla","lines":[{"line_id":line_id,"quantity":"1"}]})).unwrap();
    let author_history = runtime.execute("sales_history",query.clone()).unwrap();
    let item = &author_history["returns"][0];
    assert_eq!(item["id"],returned["id"]);
    assert_eq!(item["status"],"active");
    assert_eq!(item["author_username"],"author");
    assert_eq!(item["within_undo_window"],true);
    assert_eq!(item["undo_authority"],"author");
    assert_eq!(item["can_undo"],true);
    assert_eq!(author_history["return_lines"][0]["sale_line_id"],line_id);
    assert_eq!(author_history["return_lines"][0]["quantity"],1000);
    assert_eq!(author_history["return_lines"][0].as_object().unwrap().keys().map(String::as_str).collect::<Vec<_>>(),["quantity","return_id","sale_line_id"]);
    assert_eq!(item.as_object().unwrap().keys().map(String::as_str).collect::<Vec<_>>(),["author_username","can_undo","created_at","id","reason","reversed_at","reversed_by_username","sale_id","status","total","undo_authority","within_undo_window"]);
    for forbidden in ["password_hash","cost","profit","cash_sessions","cash_movements","actor_user_id","request_key"] {
        assert!(!author_history.to_string().contains(forbidden),"Campo sensible: {forbidden}");
    }

    runtime.execute("auth_logout",json!({})).unwrap();
    runtime.execute("auth_login",json!({"username":"other","password":other_password})).unwrap();
    let other_history = runtime.execute("sales_history",query.clone()).unwrap();
    assert_eq!(other_history["returns"][0]["within_undo_window"],true);
    assert_eq!(other_history["returns"][0]["undo_authority"],Value::Null);
    assert_eq!(other_history["returns"][0]["can_undo"],false);
    runtime.execute("auth_logout",json!({})).unwrap();
    runtime.execute("auth_login",json!({"username":"owner","password":admin_password})).unwrap();
    let admin_history = runtime.execute("sales_history",query.clone()).unwrap();
    assert_eq!(admin_history["returns"][0]["undo_authority"],"admin");
    assert_eq!(admin_history["returns"][0]["can_undo"],true);
    runtime.execute("return_undo",json!({"request_key":"history-return-undo","return_id":returned["id"],"reason":"Corrección"})).unwrap();
    let reversed = runtime.execute("sales_history",query.clone()).unwrap();
    assert_eq!(reversed["returns"][0]["status"],"reversed");
    assert_eq!(reversed["returns"][0]["reversed_by_username"],"owner");
    assert!(reversed["returns"][0]["reversed_at"].is_string());
    assert_eq!(reversed["returns"][0]["can_undo"],false);
    assert_eq!(reversed["returns"][0]["undo_authority"],Value::Null);

    let expired = runtime.execute("return",json!({"request_key":"history-return-expired","sale_id":sale["id"],"reason":"Segunda devolución","lines":[{"line_id":line_id,"quantity":"1"}]})).unwrap();
    runtime.store.conn().unwrap().execute("UPDATE returns SET created_at=datetime('now','-25 hours') WHERE id=?1",[expired["id"].as_str().unwrap()]).unwrap();
    let expired_history = runtime.execute("sales_history",query).unwrap();
    let expired_item = expired_history["returns"].as_array().unwrap().iter().find(|item| item["id"]==expired["id"]).unwrap();
    assert_eq!(expired_item["within_undo_window"],false);
    assert_eq!(expired_item["can_undo"],false);
}

#[test]
fn unit_products_reject_fractions() {
    let (_d, s) = store();
    let p = product(&s, "A", "unidad", "1", "2");
    cash(&s);
    assert!(sales::sell(&s,&json!({"request_key":id(),"payment":"efectivo","lines":[{"product_id":p,"quantity":"0,5","price_mode":"efectivo"}]})).is_err());
    assert_eq!(stock(&s, &p), 2000);
}
#[test]
fn cash_closure_is_exact_and_currency_is_locked() {
    let (_d, s) = store();
    let p = product(&s, "A", "unidad", "1,50", "2");
    cash(&s);
    sold(&s, &p, "1");
    sales::cash_action(
        &s,
        "cash_move",
        &json!({"request_key":id(),"amount":"0,50","kind":"salida","reason":"Transporte"}),
    )
    .unwrap();
    let closed = sales::cash_action(
        &s,
        "cash_close",
        &json!({"request_key":id(),"amount":"100,90","business_date":"2026-09-23","shift":"manana"}),
    )
    .unwrap();
    assert_eq!(closed["expected"], 10100);
    assert_eq!(closed["difference"], -10);
    assert!(sales::sell(
        &s,
        &json!({"request_key":id(),"payment":"efectivo","lines":[{"product_id":p,"quantity":"1","price_mode":"efectivo"}]})
    )
    .is_err());
    assert!(s
        .save_config(&json!({"shop_name":"Tienda","currency":"USD","quantity_decimals":3}))
        .is_err());
}

#[test]
fn cash_sessions_are_identified_by_business_date_and_shift() {
    let (_d, s) = store();
    let opened = sales::cash_action(
        &s,
        "cash_open",
        &json!({"request_key":"morning-open","amount":"100","business_date":"2026-09-23","shift":"manana"}),
    )
    .unwrap();
    let sid = opened["id"].as_str().unwrap();
    assert_eq!(opened["business_date"], "2026-09-23");
    assert_eq!(opened["shift"], "manana");
    assert_eq!(
        s.conn()
            .unwrap()
            .query_row(
                "SELECT business_date,shift FROM cash_sessions WHERE id=?1",
                [sid],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            )
            .unwrap(),
        ("2026-09-23".to_string(), "manana".to_string())
    );

    assert!(sales::cash_action(
        &s,
        "cash_open",
        &json!({"request_key":"same-shift-while-open","amount":"100","business_date":"2026-09-23","shift":"manana"}),
    )
    .is_err());
    assert!(sales::cash_action(
        &s,
        "cash_open",
        &json!({"request_key":"overlapping-shift","amount":"100","business_date":"2026-09-23","shift":"tarde"}),
    )
    .is_err());
    assert!(sales::cash_action(
        &s,
        "cash_close",
        &json!({"request_key":"wrong-close","amount":"100","business_date":"2026-09-23","shift":"tarde"}),
    )
    .is_err());

    sales::cash_action(
        &s,
        "cash_close",
        &json!({"request_key":"morning-close","amount":"100","business_date":"2026-09-23","shift":"manana"}),
    )
    .unwrap();
    assert!(sales::cash_action(
        &s,
        "cash_open",
        &json!({"request_key":"reopen-morning","amount":"100","business_date":"2026-09-23","shift":"manana"}),
    )
    .is_err());

    let afternoon = sales::cash_action(
        &s,
        "cash_open",
        &json!({"request_key":"afternoon-open","amount":"100","business_date":"2026-09-23","shift":"tarde"}),
    )
    .unwrap();
    assert_eq!(afternoon["shift"], "tarde");
    sales::cash_action(
        &s,
        "cash_close",
        &json!({"request_key":"afternoon-close","amount":"100","business_date":"2026-09-23","shift":"tarde"}),
    )
    .unwrap();
}

#[test]
fn cash_session_rejects_invalid_business_dates_and_shifts() {
    let (_d, s) = store();
    for (date, shift) in [
        ("2026-02-29", "manana"),
        ("2026-9-23", "manana"),
        ("2026-09-23", "noche"),
    ] {
        assert!(sales::cash_action(
            &s,
            "cash_open",
            &json!({"request_key":id(),"amount":"100","business_date":date,"shift":shift}),
        )
        .is_err());
    }
}
fn import_request() -> Value {
    json!({"path":Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/catalogo-sintetico.xlsx"),"sheet":"Productos","decimal_separator":",","barcode_width":0,"mapping":{"name":0,"code":1,"barcode":2,"category":3,"price":4,"cost":5,"unit":6,"stock":7}})
}
#[test]
fn synthetic_excel_preview_leading_zero_errors_and_reimport() {
    let (_d, s) = store();
    let p = import::preview(&s, &import_request()).unwrap();
    assert_eq!(p["valid"], 2);
    assert_eq!(p["invalid"], 4);
    assert_eq!(p["rows"][0]["product"]["barcode"], "0012345678901");
    assert_eq!(p["rows"][1]["product"]["price"], 123456);
    assert_eq!(p["rows"][1]["product"]["stock"], 2375);
    assert!(import::commit(&s, &p, false).is_err());
    assert_eq!(count(&s, "products"), 0);
    import::commit(&s, &p, true).unwrap();
    assert_eq!(count(&s, "products"), 2);
    assert_eq!(count(&s, "stock_movements"), 2);
    assert!(import::commit(&s, &p, true).is_err());
    assert!(import::preview(&s, &import_request()).is_err());
    let mut another = import_request();
    another["sheet"] = json!("OtraHoja");
    let p = import::preview(&s, &another).unwrap();
    assert_eq!(p["valid"], 1);
}
#[test]
fn existing_excel_import_keeps_supplier_unassigned_even_with_matching_supplier_names() {
    let (_dir, store) = store();
    let preview = import::preview(&store, &import_request()).unwrap();
    assert_eq!(preview["valid"], 2);
    let first = preview["rows"].as_array().unwrap().iter().find(|row| row["error"].is_null()).unwrap();
    for (index, name) in [first["product"]["name"].as_str().unwrap(), first["product"]["category"].as_str().unwrap(), preview["filename"].as_str().unwrap()].into_iter().enumerate() {
        catalog::supplier(&store, &json!({"request_key":format!("import-matching-supplier-{index}"),"name":name,"phone":"","email":"","notes":""})).unwrap();
    }
    assert!(first["product"].get("supplier_id").is_none());
    let result = import::commit(&store, &preview, true).unwrap();
    assert_eq!(result["imported"], 2);
    assert_eq!(count(&store, "products"), 2);
    assert_eq!(count(&store, "stock_movements"), 2);
    assert_eq!(store.conn().unwrap().query_row("SELECT COUNT(*) FROM products WHERE supplier_id IS NOT NULL", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    let code = first["product"]["code"].as_str().unwrap();
    let actual: (i64, i64, Option<String>) = store.conn().unwrap().query_row("SELECT price,stock,supplier_id FROM products WHERE code=?1", [code], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
    assert_eq!(actual, (first["product"]["price"].as_i64().unwrap(), first["product"]["stock"].as_i64().unwrap(), None));
}
#[test]
fn synthetic_excel_imports_optional_price_columns_and_preserves_empty_values() {
    let (_d, s) = store();
    let mut request = import_request();
    request["path"] = json!(Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tests/fixtures/catalogo-sintetico-precios.xlsx"));
    request["mapping"]["cash_price"] = json!(8);
    request["mapping"]["special_price"] = json!(9);
    let preview = import::preview(&s, &request).unwrap();
    assert_eq!(preview["rows"][0]["product"]["price"], 1250);
    assert_eq!(preview["rows"][0]["product"]["cash_price"], 1175);
    assert_eq!(preview["rows"][0]["product"]["special_price"], 1050);
    assert!(preview["rows"][1]["product"]["cash_price"].is_null());
    assert!(preview["rows"][1]["product"]["special_price"].is_null());
    import::commit(&s, &preview, true).unwrap();
    let prices: (i64, Option<i64>, Option<i64>, i64) = s
        .conn()
        .unwrap()
        .query_row(
            "SELECT price,cash_price,special_price,cost FROM products WHERE code='ALI-001'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(prices, (1250, Some(1175), Some(1050), 825));
    let empty_prices: (Option<i64>, Option<i64>) = s
        .conn()
        .unwrap()
        .query_row(
            "SELECT cash_price,special_price FROM products WHERE code='PES-001'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(empty_prices, (None, None));
}
#[test]
fn numeric_barcodes_require_explicit_width() {
    let (_d, s) = store();
    let mut v = import_request();
    v["barcode_width"] = json!(13);
    let p = import::preview(&s, &v).unwrap();
    assert_eq!(p["valid"], 3);
    assert_eq!(p["rows"][4]["product"]["barcode"], "0000000123456");
}
#[test]
fn import_conflict_after_preview_rolls_back_all() {
    let (_d, s) = store();
    let p = import::preview(&s, &import_request()).unwrap();
    product(&s, "PES-001", "kg", "1", "0");
    assert!(import::commit(&s, &p, true).is_err());
    assert_eq!(count(&s, "products"), 1);
    assert_eq!(count(&s, "imports"), 0);
    assert_eq!(count(&s, "stock_movements"), 0);
}
#[test]
fn backup_restores_everything_into_clean_installation() {
    let (d, s) = store();
    let p = product(&s, "A", "unidad", "2,50", "4");
    cash(&s);
    sold(&s, &p, "1");
    catalog::supplier(&s,&json!({"request_key":id(),"name":"Proveedor","phone":"123","email":"a@example.test","notes":"Prueba"})).unwrap();
    fs::write(d.path().join("document.txt"), "Adjunto sintético").unwrap();
    let a = s.attach(&d.path().join("document.txt")).unwrap();
    let archive = s.backup(d.path(), true).unwrap();
    let (_clean, t) = store();
    assert!(t.restore(&archive, false).is_err());
    let result = t.restore(&archive, true).unwrap();
    assert_eq!(stock(&t, &p), 3000);
    assert_eq!(count(&t, "sales"), 1);
    assert_eq!(count(&t, "suppliers"), 1);
    assert_eq!(
        fs::read_to_string(
            t.active()
                .unwrap()
                .join("attachments")
                .join(a["name"].as_str().unwrap())
        )
        .unwrap(),
        "Adjunto sintético"
    );
    assert_eq!(
        t.snapshot().unwrap()["config"]["shop_name"],
        "Tienda de prueba"
    );
    assert!(Path::new(result["safety_backup"].as_str().unwrap()).is_file());
    assert!(s.device("last_backup").unwrap().is_some());
}
#[test]
fn stock_minimum_backup_round_trip_and_v6_restore() {
    let (source_dir, source) = store();
    let product_id = product(&source, "MIN-STOCK", "kg", "2,50", "1,250");
    source.conn().unwrap().execute(
        "UPDATE products SET stock_minimum=500 WHERE id=?1",
        [&product_id],
    ).unwrap();
    let archive = source.backup(source_dir.path(), false).unwrap();
    let extracted = source_dir.path().join("current");
    backup::unpack(&archive, &extracted).unwrap();
    let manifest: Value = {
        let mut zip = zip::ZipArchive::new(fs::File::open(&archive).unwrap()).unwrap();
        serde_json::from_reader(zip.by_name("manifest.json").unwrap()).unwrap()
    };
    assert_eq!(manifest["schema"], 17);
    assert_eq!(connect(&extracted.join("data.sqlite")).unwrap().query_row(
        "SELECT stock_minimum FROM products WHERE id=?1", [&product_id], |r| r.get::<_, Option<i64>>(0),
    ).unwrap(), Some(500));

    let v6_archive = source_dir.path().join("v6.petbackup");
    let v6_db = extracted.join("data.sqlite");
    let db = connect(&v6_db).unwrap();
    remove_delivery_schema(&db);
    remove_return_reversal_schema(&db);
    remove_receipt_schema(&db);
    db.execute_batch("ALTER TABLE cash_sessions DROP COLUMN opened_by_user_id; ALTER TABLE cash_sessions DROP COLUMN closed_by_user_id; ALTER TABLE cash_movements DROP COLUMN actor_user_id; ALTER TABLE products DROP COLUMN stock_minimum; ALTER TABLE users DROP COLUMN recovery_code_hash; ALTER TABLE users DROP COLUMN deleted_at; ALTER TABLE products DROP COLUMN supplier_id; PRAGMA user_version=6").unwrap();
    drop(db);
    rewrite_backup_db(&archive, &v6_archive, fs::read(&v6_db).unwrap(), 3);

    let (_target_dir, target) = store();
    target.restore(&v6_archive, true).unwrap();
    let restored = target.conn().unwrap();
    assert_eq!(restored.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 20);
    assert_eq!(restored.query_row(
        "SELECT stock,stock_minimum FROM products WHERE id=?1", [&product_id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?)),
    ).unwrap(), (1250, None));
}
#[test]
fn v8_backup_restores_supplier_and_stock_history_then_adds_receipt_schema() {
    let (source_dir, source) = store();
    let supplier = catalog::supplier(&source, &json!({"request_key":"old-supplier","name":"Proveedor anterior","phone":"","email":"","notes":""})).unwrap();
    let product_id = product(&source, "OLD-RECEIPT", "unidad", "2,00", "1");
    let current_archive = source.backup(source_dir.path(), false).unwrap();
    let extracted = source_dir.path().join("v8-source");
    backup::unpack(&current_archive, &extracted).unwrap();
    let db_path = extracted.join("data.sqlite");
    let db = connect(&db_path).unwrap();
    remove_delivery_schema(&db);
    remove_return_reversal_schema(&db);
    remove_receipt_schema(&db);
    db.execute_batch("ALTER TABLE users DROP COLUMN recovery_code_hash; ALTER TABLE users DROP COLUMN deleted_at; ALTER TABLE products DROP COLUMN supplier_id; PRAGMA user_version=8").unwrap();
    drop(db);
    let v8_archive = source_dir.path().join("v8.petbackup");
    rewrite_backup_db(&current_archive, &v8_archive, fs::read(db_path).unwrap(), 5);

    let (_target_dir, target) = store();
    target.restore(&v8_archive, true).unwrap();
    assert_eq!(target.conn().unwrap().query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 20);
    assert_eq!(target.conn().unwrap().query_row("SELECT name FROM suppliers WHERE id=?1", [supplier["id"].as_str().unwrap()], |r| r.get::<_, String>(0)).unwrap(), "Proveedor anterior");
    assert_eq!(stock(&target, &product_id), 1000);
    assert_eq!(count(&target, "stock_movements"), 1);
    assert_eq!(target.conn().unwrap().query_row("SELECT receipt_id,receipt_line_id FROM stock_movements LIMIT 1", [], |r| Ok((r.get::<_, Option<String>>(0)?,r.get::<_, Option<String>>(1)?))).unwrap(), (None,None));
    assert_eq!(count(&target, "supplier_receipts"), 0);
}
fn rewrite_archive(src: &Path, dst: &Path, mut mutate: impl FnMut(&str, Vec<u8>) -> Vec<u8>) {
    use std::io::{Read, Write};
    let mut z = zip::ZipArchive::new(fs::File::open(src).unwrap()).unwrap();
    let mut out = zip::ZipWriter::new(fs::File::create(dst).unwrap());
    for i in 0..z.len() {
        let mut entry = z.by_index(i).unwrap();
        let name = entry.name().to_string();
        let mut bytes = vec![];
        entry.read_to_end(&mut bytes).unwrap();
        out.start_file(&name, zip::write::SimpleFileOptions::default())
            .unwrap();
        out.write_all(&mutate(&name, bytes)).unwrap();
    }
    out.finish().unwrap();
}
fn rewrite_backup_db(src: &Path, dst: &Path, db: Vec<u8>, schema: u32) {
    let digest = backup::hash(&db);
    rewrite_archive(src, dst, |name, bytes| match name {
        "manifest.json" => {
            let mut manifest: Value = serde_json::from_slice(&bytes).unwrap();
            manifest["schema"] = json!(schema);
            manifest["files"]["data.sqlite"] = json!(digest);
            serde_json::to_vec(&manifest).unwrap()
        }
        "data.sqlite" => db.clone(),
        _ => bytes,
    });
}
fn remove_delivery_schema(c: &rusqlite::Connection) {
    restore_legacy_stock_guard(c);
    c.execute_batch("DROP TABLE notification_outbox; DROP TABLE delivery_lines; DROP TABLE deliveries;").unwrap();
}
fn restore_legacy_stock_guard(c: &rusqlite::Connection) {
    c.execute_batch("DROP TRIGGER stock_no_delete;
        CREATE TRIGGER stock_no_delete BEFORE DELETE ON stock_movements BEGIN SELECT RAISE(ABORT,'El historial de inventario no se puede borrar'); END;").unwrap();
}
#[test]
fn deliveries_migration_from_v14_preserves_existing_data_and_runs_once() {
    let (_dir, store) = store();
    let product_id = product(&store, "DELIVERY-MIGRATION", "unidad", "3,50", "2");
    let mut c = store.conn().unwrap();
    remove_delivery_schema(&c);
    c.execute_batch("ALTER TABLE products DROP COLUMN supplier_id; PRAGMA user_version=14").unwrap();

    migrate(&mut c).unwrap();
    assert_eq!(c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 20);
    assert_eq!(c.query_row("SELECT stock FROM products WHERE id=?1", [&product_id], |r| r.get::<_, i64>(0)).unwrap(), 2000);
    assert_eq!(c.query_row("SELECT COUNT(*) FROM deliveries", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    assert_eq!(c.query_row("SELECT COUNT(*) FROM delivery_lines", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    let schema_version: i64 = c.query_row("PRAGMA schema_version", [], |r| r.get(0)).unwrap();
    migrate(&mut c).unwrap();
    assert_eq!(c.query_row("PRAGMA schema_version", [], |r| r.get::<_, i64>(0)).unwrap(), schema_version);
}

#[test]
fn deliveries_backup_round_trip_and_v14_restore() {
    let (source_dir, source) = store();
    let mut runtime = Runtime::new(source);
    let admin = runtime.execute("admin_bootstrap", json!({"username":"owner","password":"clave-admin-envios-2026"})).unwrap();
    let admin_id = admin["id"].as_str().unwrap();
    let product_id = product(&runtime.store, "DELIVERY-BACKUP", "unidad", "8,25", "3");
    let delivery_id = id();
    let line_id = id();
    let c = runtime.store.conn().unwrap();
    c.execute("INSERT INTO deliveries(id,request_key,customer_name,customer_surname,customer_address,customer_phone,delivery_date,delivery_slot,payment_method,delivery_status,payment_status,total,created_by_user_id,delivered_at,delivered_by_user_id) VALUES(?1,'delivery-backup','Ada','Prueba','Calle Ejemplo 1','600000000','2026-09-26','mañana','transferencia','entregado','pendiente',825,?2,'2026-09-26 09:00:00',?2)", rusqlite::params![delivery_id, admin_id]).unwrap();
    c.execute("INSERT INTO delivery_lines(id,delivery_id,product_id,description,code,unit,price_mode,price,cost,quantity,total) VALUES(?1,?2,?3,'Artículo de prueba','DELIVERY-BACKUP','unidad','venta',825,300,1000,825)", rusqlite::params![line_id, delivery_id, product_id]).unwrap();
    drop(c);

    let archive = runtime.store.backup(source_dir.path(), false).unwrap();
    let manifest: Value = { let mut zip = zip::ZipArchive::new(fs::File::open(&archive).unwrap()).unwrap(); serde_json::from_reader(zip.by_name("manifest.json").unwrap()).unwrap() };
    assert_eq!(manifest["schema"], 17);
    let (_target_dir, target) = store();
    target.restore(&archive, true).unwrap();
    let restored = target.conn().unwrap();
    assert_eq!(restored.query_row("SELECT customer_name,delivery_status,payment_status,created_by_user_id,delivered_by_user_id FROM deliveries WHERE id=?1", [&delivery_id], |r| Ok((r.get::<_, String>(0)?,r.get::<_, String>(1)?,r.get::<_, String>(2)?,r.get::<_, String>(3)?,r.get::<_, String>(4)?))).unwrap(), ("Ada".into(),"entregado".into(),"pendiente".into(),admin_id.into(),admin_id.into()));
    assert_eq!(restored.query_row("SELECT price,cost,quantity,total FROM delivery_lines WHERE id=?1", [&line_id], |r| Ok((r.get::<_, i64>(0)?,r.get::<_, i64>(1)?,r.get::<_, i64>(2)?,r.get::<_, i64>(3)?))).unwrap(), (825,300,1000,825));
    assert_eq!(restored.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    drop(restored);

    let extracted = source_dir.path().join("delivery-v14-source");
    backup::unpack(&archive, &extracted).unwrap();
    let db_path = extracted.join("data.sqlite");
    let old = connect(&db_path).unwrap();
    old.execute("DELETE FROM delivery_lines", []).unwrap();
    old.execute("DELETE FROM deliveries", []).unwrap();
    remove_delivery_schema(&old);
    old.execute_batch("ALTER TABLE products DROP COLUMN supplier_id; PRAGMA user_version=14").unwrap();
    drop(old);
    let legacy_archive = source_dir.path().join("delivery-v14.petbackup");
    rewrite_backup_db(&archive, &legacy_archive, fs::read(db_path).unwrap(), 11);
    let (_legacy_dir, legacy) = store();
    legacy.restore(&legacy_archive, true).unwrap();
    assert_eq!(legacy.conn().unwrap().query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 20);
    assert_eq!(legacy.conn().unwrap().query_row("SELECT COUNT(*) FROM deliveries", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    assert_eq!(stock(&legacy, &product_id), 3000);
}

#[test]
fn delivery_restore_preserves_all_states_and_enforces_employee_projection() {
    let (dir, store) = store();
    let mut runtime = Runtime::new(store);
    let admin_password = "clave-admin-restauracion-envios-2026";
    let employee_password = "clave-empleado-restauracion-envios-2026";
    let admin = runtime.execute("admin_bootstrap", json!({"username":"owner","password":admin_password})).unwrap();
    let admin_id = admin["id"].as_str().unwrap().to_owned();
    runtime.execute("auth_login", json!({"username":"owner","password":admin_password})).unwrap();
    let employee = runtime.execute("user_create_employee", json!({"username":"worker","password":employee_password})).unwrap();
    let employee_id = employee["id"].as_str().unwrap().to_owned();

    let (pending, pending_product) = payment_test_delivery(&mut runtime, "RESTORE-PENDING", "transferencia", "restore-pending-create");
    runtime.store.conn().unwrap().execute("UPDATE products SET cost=321 WHERE id=?1", [&pending_product]).unwrap();
    let extra_product = product(&runtime.store, "RESTORE-SECOND-LINE", "unidad", "3,00", "2");
    let multi = runtime.execute("delivery_create", json!({
        "request_key":"restore-multiline-create","customer_name":"Lina","customer_surname":"Ficticia",
        "customer_address":"Calle Sintética 12","customer_phone":"600111222",
        "delivery_date":"2026-10-05","delivery_slot":"mañana","payment_method":"transferencia",
        "lines":[{"product_id":pending_product,"quantity":"1","price_mode":"venta"},{"product_id":extra_product,"quantity":"1","price_mode":"venta"}]
    })).unwrap();
    let multi_id = multi["id"].as_str().unwrap().to_owned();
    let (delivered, _) = payment_test_delivery(&mut runtime, "RESTORE-DELIVERED", "transferencia", "restore-delivered-create");
    let delivered_result = runtime.execute("delivery_mark_done", json!({"delivery_id":delivered,"request_key":"restore-delivered-done"})).unwrap();
    let (paid, _) = payment_test_delivery(&mut runtime, "RESTORE-PAID", "transferencia", "restore-paid-create");
    let (done_paid, _) = payment_test_delivery(&mut runtime, "RESTORE-DONE-PAID", "transferencia", "restore-done-paid-create");
    let (cancelled, cancelled_product) = payment_test_delivery(&mut runtime, "RESTORE-CANCELLED", "transferencia", "restore-cancelled-create");
    runtime.execute("cash_open", json!({"request_key":"restore-cash-open","amount":"0","business_date":"2026-10-05","shift":"manana"})).unwrap();
    let paid_result = runtime.execute("delivery_confirm_payment", json!({"delivery_id":paid,"request_key":"restore-paid-confirm"})).unwrap();
    let done_paid_result = runtime.execute("delivery_confirm_payment", json!({"delivery_id":done_paid,"request_key":"restore-done-paid-confirm"})).unwrap();
    let done_paid_delivery = runtime.execute("delivery_mark_done", json!({"delivery_id":done_paid,"request_key":"restore-done-paid-done"})).unwrap();
    runtime.execute("auth_logout", json!({})).unwrap();
    runtime.execute("auth_login", json!({"username":"worker","password":employee_password})).unwrap();
    let cancelled_result = runtime.execute("delivery_cancel", json!({"delivery_id":cancelled,"request_key":"restore-cancelled-action","reason":"Pedido ficticio anulado","role":"Admin","cancelled_by_user_id":admin_id})).unwrap();
    assert_eq!(cancelled_result["cancelled_by_user_id"], employee_id);
    runtime.execute("auth_logout", json!({})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":admin_password})).unwrap();

    let before = runtime.execute("delivery_list", json!({"page":0,"page_size":20})).unwrap();
    assert_eq!(before["total"], 6);
    let archive = runtime.store.backup(dir.path(), false).unwrap();
    runtime.execute("restore", json!({"path":archive,"confirmed":true})).unwrap();
    assert_eq!(runtime.execute("delivery_list", json!({"page":0,"page_size":20})).unwrap_err().to_string(), "Inicia sesión para continuar");
    runtime.execute("auth_login", json!({"username":"owner","password":admin_password})).unwrap();
    let after = runtime.execute("delivery_list", json!({"page":0,"page_size":20})).unwrap();
    assert_eq!(after, before);
    let restored = after["deliveries"].as_array().unwrap();
    let find = |id: &str| restored.iter().find(|row| row["id"] == id).unwrap();
    assert_eq!((find(&pending)["delivery_status"].as_str(),find(&pending)["payment_status"].as_str()), (Some("pendiente"),Some("pendiente")));
    assert_eq!((find(&delivered)["delivery_status"].as_str(),find(&delivered)["payment_status"].as_str()), (Some("entregado"),Some("pendiente")));
    assert_eq!(find(&delivered)["delivered_at"], delivered_result["delivered_at"]);
    assert_eq!(find(&delivered)["delivered_by"], "owner");
    assert_eq!((find(&paid)["delivery_status"].as_str(),find(&paid)["payment_status"].as_str()), (Some("pendiente"),Some("cobrado")));
    assert_eq!(find(&paid)["sale_id"], paid_result["sale_id"]);
    assert!(find(&paid)["paid_at"].as_str().is_some_and(|s| !s.is_empty()));
    assert_eq!(find(&paid)["paid_by"], "owner");
    assert_eq!((find(&done_paid)["delivery_status"].as_str(),find(&done_paid)["payment_status"].as_str()), (Some("entregado"),Some("cobrado")));
    assert_eq!(find(&done_paid)["sale_id"], done_paid_result["sale_id"]);
    assert_eq!(find(&done_paid)["delivered_at"], done_paid_delivery["delivered_at"]);
    assert_eq!((find(&cancelled)["delivery_status"].as_str(),find(&cancelled)["payment_status"].as_str()), (Some("cancelado"),Some("pendiente")));
    assert_eq!(find(&cancelled)["cancel_reason"], "Pedido ficticio anulado");
    assert_eq!(find(&cancelled)["cancelled_at"], cancelled_result["cancelled_at"]);
    assert_eq!(find(&cancelled)["cancelled_by"], "worker");
    assert_eq!(find(&multi_id)["customer_name"], "Lina");
    assert_eq!(find(&multi_id)["customer_surname"], "Ficticia");
    assert_eq!(find(&multi_id)["customer_address"], "Calle Sintética 12");
    assert_eq!(find(&multi_id)["customer_phone"], "600111222");
    assert_eq!(find(&multi_id)["lines"].as_array().unwrap().len(), 2);
    assert_eq!(find(&multi_id)["lines"].as_array().unwrap().iter().map(|line| line["total"].as_i64().unwrap()).sum::<i64>(), 800);
    assert_eq!(find(&multi_id)["lines"][0]["cost"], 321);
    let audit: (String, String, String, String, String) = runtime.store.conn().unwrap().query_row(
        "SELECT created_by_user_id,delivered_by_user_id,paid_by_user_id,delivered_at,paid_at FROM deliveries WHERE id=?1",
        [&done_paid],
        |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)),
    ).unwrap();
    assert_eq!(audit.0, admin_id);
    assert_eq!(audit.1, admin_id);
    assert_eq!(audit.2, admin_id);
    assert_eq!(audit.3, done_paid_delivery["delivered_at"]);
    assert!(!audit.4.is_empty());
    let cancellation_audit: (String, String) = runtime.store.conn().unwrap().query_row(
        "SELECT cancelled_by_user_id,cancelled_at FROM deliveries WHERE id=?1",
        [&cancelled],
        |r| Ok((r.get(0)?,r.get(1)?)),
    ).unwrap();
    assert_eq!(cancellation_audit.0, employee_id);
    assert_eq!(cancellation_audit.1, cancelled_result["cancelled_at"]);
    let history = runtime.execute("sales_history", json!({"page":0,"page_size":20})).unwrap();
    assert_eq!(history["total"], 2);
    assert!(history["sales"].as_array().unwrap().iter().any(|sale| sale["id"] == paid_result["sale_id"] && sale["delivery_id"] == paid));
    assert!(history["sales"].as_array().unwrap().iter().any(|sale| sale["id"] == done_paid_result["sale_id"] && sale["delivery_id"] == done_paid));
    assert_eq!(stock(&runtime.store, &cancelled_product), 2000);
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT COUNT(*) FROM stock_movements WHERE kind='cancelacion_envio' AND reference=?1", [&cancelled], |r| r.get::<_, i64>(0)).unwrap(), 1);

    runtime.execute("auth_logout", json!({})).unwrap();
    runtime.execute("auth_login", json!({"username":"worker","password":employee_password})).unwrap();
    let forged = json!({"page":0,"page_size":20,"role":"Admin"});
    let employee_view = runtime.execute("delivery_list", forged).unwrap();
    assert_eq!(employee_view["total"], 6);
    for delivery in employee_view["deliveries"].as_array().unwrap() {
        assert_eq!(delivery["lines"].as_array().unwrap().len(), find(delivery["id"].as_str().unwrap())["lines"].as_array().unwrap().len());
        assert!(delivery.get("request_key").is_none());
        for line in delivery["lines"].as_array().unwrap() {
            assert!(line.get("cost").is_none());
            assert!(line.get("price_mode").is_none());
        }
    }
    assert!(!employee_view.to_string().contains("\"cost\""));
    let employee_history = runtime.execute("sales_history", json!({"page":0,"page_size":20,"role":"Admin"})).unwrap();
    assert_eq!(employee_history["total"], 2);
    for sale in employee_history["sales"].as_array().unwrap() {
        assert!(sale["delivery_id"] == paid || sale["delivery_id"] == done_paid);
    }
    for line in employee_history["sale_lines"].as_array().unwrap() {
        assert!(line.get("cost").is_none());
        assert!(line.get("price_mode").is_none());
    }
    assert_eq!(runtime.execute("backup", json!({"role":"Admin"})).unwrap_err().to_string(), "Operación no permitida");
    assert_eq!(runtime.execute("restore", json!({"path":archive,"confirmed":true,"role":"Admin"})).unwrap_err().to_string(), "Operación no permitida");
    assert_eq!(runtime.execute("statistics", json!({"role":"Admin"})).unwrap_err().to_string(), "Operación no permitida");
}

#[test]
fn delivery_create_by_employee_without_cash_snapshots_and_replays_once() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":"clave-admin-envio-2026"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"clave-admin-envio-2026"})).unwrap();
    let employee = runtime.execute("user_create_employee", json!({"username":"worker","password":"clave-empleado-envio-2026"})).unwrap();
    let product = runtime.execute("product_save", json!({"request_key":"delivery-product","name":"Comida original","code":"ENV-1","barcode":"","category":"Prueba","price":"12,34","cash_price":"11,00","special_price":"9,50","cost":"4,25","unit":"unidad"})).unwrap();
    let product_id = product["id"].as_str().unwrap();
    runtime.execute("stock_adjust", json!({"request_key":"delivery-stock","product_id":product_id,"quantity":"3","kind":"entrada","reason":"Recepción"})).unwrap();
    runtime.execute("auth_logout", json!({})).unwrap();
    runtime.execute("auth_login", json!({"username":"worker","password":"clave-empleado-envio-2026"})).unwrap();
    assert_eq!(runtime.execute("delivery_create", json!({"request_key":"delivery-special-denied","customer_name":"Ada","customer_surname":"Ejemplo","customer_address":"Calle Uno","customer_phone":"600000000","delivery_date":"2026-09-26","delivery_slot":"tarde","payment_method":"transferencia","lines":[{"product_id":product_id,"quantity":"1","price_mode":"especial"}],"role":"Admin"})).unwrap_err().to_string(), "El precio especial requiere autorización de Admin");
    assert_eq!(stock(&runtime.store, product_id), 3000);
    assert_eq!(count(&runtime.store, "deliveries"), 0);
    let request = json!({"request_key":"delivery-create-1","customer_name":" Ada ","customer_surname":" Ejemplo ","customer_address":" Calle Uno ","customer_phone":" 600000000 ","delivery_date":"2026-09-26","delivery_slot":" tarde ","payment_method":"efectivo","lines":[{"product_id":product_id,"quantity":"2","price_mode":"efectivo"}],"role":"Admin","created_by_user_id":"forged"});
    let result = runtime.execute("delivery_create", request.clone()).unwrap();
    assert_eq!(result["total"], 2200);
    assert_eq!(runtime.execute("delivery_create", request).unwrap(), result);
    let delivery_id = result["id"].as_str().unwrap();
    let c = runtime.store.conn().unwrap();
    assert_eq!(c.query_row("SELECT customer_name,customer_surname,customer_address,customer_phone,delivery_date,delivery_slot,payment_method,delivery_status,payment_status,created_by_user_id FROM deliveries WHERE id=?1", [delivery_id], |r| Ok((r.get::<_, String>(0)?,r.get::<_, String>(1)?,r.get::<_, String>(2)?,r.get::<_, String>(3)?,r.get::<_, String>(4)?,r.get::<_, String>(5)?,r.get::<_, String>(6)?,r.get::<_, String>(7)?,r.get::<_, String>(8)?,r.get::<_, String>(9)?))).unwrap(), ("Ada".into(),"Ejemplo".into(),"Calle Uno".into(),"600000000".into(),"2026-09-26".into(),"tarde".into(),"efectivo".into(),"pendiente".into(),"pendiente".into(),employee["id"].as_str().unwrap().into()));
    assert_eq!(c.query_row("SELECT description,code,unit,price_mode,price,cost,quantity,total FROM delivery_lines WHERE delivery_id=?1", [delivery_id], |r| Ok((r.get::<_, String>(0)?,r.get::<_, String>(1)?,r.get::<_, String>(2)?,r.get::<_, String>(3)?,r.get::<_, i64>(4)?,r.get::<_, i64>(5)?,r.get::<_, i64>(6)?,r.get::<_, i64>(7)?))).unwrap(), ("Comida original".into(),"ENV-1".into(),"unidad".into(),"efectivo".into(),1100,425,2000,2200));
    assert_eq!(c.query_row("SELECT kind,quantity,reference FROM stock_movements WHERE reference=?1", [delivery_id], |r| Ok((r.get::<_, String>(0)?,r.get::<_, i64>(1)?,r.get::<_, String>(2)?))).unwrap(), ("envio".into(),-2000,delivery_id.into()));
    drop(c);
    assert_eq!(stock(&runtime.store, product_id), 1000);
    assert_eq!(count(&runtime.store, "deliveries"), 1);
    assert_eq!(count(&runtime.store, "delivery_lines"), 1);
    assert_eq!(count(&runtime.store, "sales"), 0);
    assert_eq!(count(&runtime.store, "cash_movements"), 0);
    assert_eq!(count(&runtime.store, "cash_sessions"), 0);
    catalog::save_product(&runtime.store, &json!({"request_key":"delivery-product-edit","id":product_id,"name":"Comida nueva","code":"ENV-1","barcode":"","category":"Prueba","price":"20,00","cash_price":"19,00","cost":"9,00","unit":"unidad"})).unwrap();
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT description,price,cost FROM delivery_lines WHERE delivery_id=?1", [delivery_id], |r| Ok((r.get::<_, String>(0)?,r.get::<_, i64>(1)?,r.get::<_, i64>(2)?))).unwrap(), ("Comida original".into(),1100,425));
}

#[test]
fn delivery_create_queues_one_notification_with_customer_details_and_replay_does_not_repeat_it() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":"clave-admin-aviso-2026"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"clave-admin-aviso-2026"})).unwrap();
    runtime.execute("telegram_settings_set", json!({"enabled":true,"token":"synthetic-token-only","chat_id":"-100123456789"})).unwrap();
    let unit = product(&runtime.store, "NOTIFY-UNIT", "unidad", "10,00", "3");
    let weight = product(&runtime.store, "NOTIFY-KG", "kg", "4,00", "2");
    let request = json!({
        "request_key":"notify-delivery-once","customer_name":"Nombre privado","customer_surname":"Apellido privado",
        "customer_address":"Dirección privada\nPiso 2","customer_phone":"600000000",
        "delivery_date":"2026-09-26","delivery_slot":"tarde","payment_method":"transferencia",
        "lines":[
            {"product_id":unit,"quantity":"2","price_mode":"venta"},
            {"product_id":weight,"quantity":"1,250","price_mode":"venta"}
        ]
    });
    let created = runtime.execute("delivery_create", request.clone()).unwrap();
    let delivery_id = created["id"].as_str().unwrap();
    assert_eq!(created["total"], 2500);
    let outbox = runtime.store.conn().unwrap().query_row(
        "SELECT event_type,request_key,content,status,attempts FROM notification_outbox",
        [],
        |row| Ok((row.get::<_, String>(0)?,row.get::<_, String>(1)?,row.get::<_, String>(2)?,row.get::<_, String>(3)?,row.get::<_, i64>(4)?)),
    ).unwrap();
    assert_eq!(outbox, (
        "delivery_created".into(), format!("delivery_created:{delivery_id}"),
        format!("Envío pendiente de entrega y cobro\nCliente: Nombre privado Apellido privado\nDirección: Dirección privada Piso 2\nTeléfono: 600000000\nFecha: 2026-09-26\nFranja: tarde\nProductos:\n- 2 unidades · Producto NOTIFY-UNIT\n- 1,25 kg · Producto NOTIFY-KG\nTotal: 25,00 EUR\nRef. interna: {delivery_id}"),
        "pending".into(), 0,
    ));
    assert!(!outbox.2.contains("synthetic-token-only"));
    assert!(!outbox.2.contains("Dirección privada\nPiso 2"));
    runtime.execute("telegram_settings_set", json!({"enabled":false})).unwrap();
    assert_eq!(runtime.execute("delivery_create", request).unwrap(), created);
    assert_eq!(count(&runtime.store, "notification_outbox"), 1);
    assert_eq!(count(&runtime.store, "deliveries"), 1);
    assert_eq!(count(&runtime.store, "delivery_lines"), 2);
    assert_eq!(stock(&runtime.store, &unit), 1000);
    assert_eq!(stock(&runtime.store, &weight), 750);
    assert_eq!(count(&runtime.store, "sales"), 0);
    assert_eq!(count(&runtime.store, "cash_movements"), 0);
    assert_eq!(count(&runtime.store, "cash_sessions"), 0);
}

#[test]
fn delivery_create_without_telegram_keeps_the_same_commercial_result_and_no_pending_event() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":"clave-admin-sin-aviso-2026"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"clave-admin-sin-aviso-2026"})).unwrap();
    runtime.execute("telegram_settings_set", json!({"enabled":false,"token":"synthetic-disabled-token","chat_id":"-100123456789"})).unwrap();
    let product_id = product(&runtime.store, "NO-NOTIFY", "unidad", "7,50", "2");
    let request = json!({
        "request_key":"delivery-without-notify","customer_name":"Ada","customer_surname":"Ejemplo",
        "customer_address":"Calle Uno","customer_phone":"600000000",
        "delivery_date":"2026-09-26","delivery_slot":"mañana","payment_method":"transferencia",
        "lines":[{"product_id":product_id,"quantity":"1","price_mode":"venta"}]
    });
    let created = runtime.execute("delivery_create", request.clone()).unwrap();
    assert_eq!(created["total"], 750);
    assert_eq!(runtime.execute("delivery_create", request).unwrap(), created);
    assert_eq!(count(&runtime.store, "notification_outbox"), 0);
    assert_eq!(count(&runtime.store, "deliveries"), 1);
    assert_eq!(count(&runtime.store, "delivery_lines"), 1);
    assert_eq!(stock(&runtime.store, &product_id), 1000);
    assert_eq!(count(&runtime.store, "sales"), 0);
    assert_eq!(count(&runtime.store, "cash_movements"), 0);
    assert_eq!(count(&runtime.store, "cash_sessions"), 0);
}

#[test]
fn notification_outbox_failure_does_not_undo_a_new_delivery() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":"clave-admin-aviso-fallo-2026"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"clave-admin-aviso-fallo-2026"})).unwrap();
    runtime.execute("telegram_settings_set", json!({"enabled":true,"token":"synthetic-token-only","chat_id":"-100123456789"})).unwrap();
    let product_id = product(&runtime.store, "OUTBOX-FAIL", "unidad", "3,00", "2");
    runtime.store.conn().unwrap().execute_batch("CREATE TRIGGER reject_pending_event BEFORE INSERT ON notification_outbox BEGIN SELECT RAISE(ABORT, 'test outbox failure'); END;").unwrap();
    let created = runtime.execute("delivery_create", json!({
        "request_key":"delivery-outbox-failure","customer_name":"Ada","customer_surname":"Ejemplo",
        "customer_address":"Calle Uno","customer_phone":"600000000",
        "delivery_date":"2026-09-26","delivery_slot":"tarde","payment_method":"transferencia",
        "lines":[{"product_id":product_id,"quantity":"1","price_mode":"venta"}]
    })).unwrap();
    assert_eq!(created["total"], 300);
    assert_eq!(count(&runtime.store, "notification_outbox"), 0);
    assert_eq!(count(&runtime.store, "deliveries"), 1);
    assert_eq!(stock(&runtime.store, &product_id), 1000);
    assert_eq!(count(&runtime.store, "sales"), 0);
    assert_eq!(count(&runtime.store, "cash_movements"), 0);
}

#[test]
fn delivery_create_dispatch_uses_real_session_and_denials_do_not_mutate_data() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let admin = runtime.execute("admin_bootstrap", json!({"username":"owner","password":"clave-admin-despacho-2026"})).unwrap();
    let product_id = product(&runtime.store, "DELIVERY-AUTH", "unidad", "4,00", "3");
    let request = |key: &str, role: &str, forged_actor: &str| json!({
        "request_key":key,"customer_name":"Ada","customer_surname":"Ejemplo",
        "customer_address":"Calle Uno","customer_phone":"600000000",
        "delivery_date":"2026-09-26","delivery_slot":"tarde",
        "payment_method":"transferencia","lines":[{"product_id":product_id,"quantity":"1","price_mode":"venta"}],
        "role":role,"created_by_user_id":forged_actor,
    });
    let initial_operations = count(&runtime.store, "operations");
    assert_eq!(runtime.execute("delivery_create", request("delivery-no-session", "Admin", admin["id"].as_str().unwrap())).unwrap_err().to_string(), "Inicia sesión para continuar");
    assert_eq!(count(&runtime.store, "deliveries"), 0);
    assert_eq!(count(&runtime.store, "operations"), initial_operations);
    assert_eq!(stock(&runtime.store, &product_id), 3000);

    runtime.execute("auth_login", json!({"username":"owner","password":"clave-admin-despacho-2026"})).unwrap();
    let employee = runtime.execute("user_create_employee", json!({"username":"worker","password":"clave-empleado-despacho-2026"})).unwrap();
    let admin_delivery = runtime.execute("delivery_create", request("delivery-admin", "Empleado", employee["id"].as_str().unwrap())).unwrap();
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT created_by_user_id FROM deliveries WHERE id=?1", [admin_delivery["id"].as_str().unwrap()], |r| r.get::<_, String>(0)).unwrap(), admin["id"].as_str().unwrap());

    runtime.execute("auth_logout", json!({})).unwrap();
    runtime.execute("auth_login", json!({"username":"worker","password":"clave-empleado-despacho-2026"})).unwrap();
    let employee_delivery = runtime.execute("delivery_create", request("delivery-employee", "Admin", admin["id"].as_str().unwrap())).unwrap();
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT created_by_user_id FROM deliveries WHERE id=?1", [employee_delivery["id"].as_str().unwrap()], |r| r.get::<_, String>(0)).unwrap(), employee["id"].as_str().unwrap());
    assert_eq!(count(&runtime.store, "deliveries"), 2);
    assert_eq!(stock(&runtime.store, &product_id), 1000);

    runtime.store.conn().unwrap().execute("UPDATE users SET active=0 WHERE id=?1", [employee["id"].as_str().unwrap()]).unwrap();
    let before_operations = count(&runtime.store, "operations");
    let before_movements = count(&runtime.store, "stock_movements");
    assert_eq!(runtime.execute("delivery_create", request("delivery-inactive", "Admin", admin["id"].as_str().unwrap())).unwrap_err().to_string(), "Inicia sesión para continuar");
    assert_eq!(count(&runtime.store, "deliveries"), 2);
    assert_eq!(count(&runtime.store, "operations"), before_operations);
    assert_eq!(count(&runtime.store, "stock_movements"), before_movements);
    assert_eq!(stock(&runtime.store, &product_id), 1000);
    assert_eq!(runtime.execute("auth_status", json!({})).unwrap()["authenticated"], false);
}

#[test]
fn delivery_create_rejects_invalid_data_and_rolls_back_stock_and_rows() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":"clave-admin-validacion-2026"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"clave-admin-validacion-2026"})).unwrap();
    let first = product(&runtime.store, "DELIVERY-VALID", "unidad", "2,00", "2");
    let second = product(&runtime.store, "DELIVERY-EMPTY", "unidad", "3,00", "0");
    let base = json!({"request_key":"delivery-valid","customer_name":"Ada","customer_surname":"Ejemplo","customer_address":"Calle Uno","customer_phone":"600000000","delivery_date":"2026-09-26","delivery_slot":"mañana","payment_method":"transferencia","lines":[{"product_id":first,"quantity":"1","price_mode":"venta"}]});
    let starting_movements = count(&runtime.store, "stock_movements");
    let starting_operations = count(&runtime.store, "operations");
    for (index, change) in [
        json!({"customer_name":" "}), json!({"customer_surname":""}), json!({"customer_address":" "}),
        json!({"customer_phone":""}), json!({"delivery_date":"2026-02-30"}),
        json!({"delivery_date":"2026-09-26","delivery_slot":" "}),
        json!({"payment_method":"vale"}), json!({"lines":[]}),
        json!({"lines":[{"product_id":"missing","quantity":"1","price_mode":"venta"}]}),
        json!({"lines":[{"product_id":first,"quantity":"0","price_mode":"venta"}]}),
        json!({"lines":[{"product_id":first,"quantity":"0,5","price_mode":"venta"}]}),
        json!({"lines":[{"product_id":first,"quantity":"1","price_mode":"efectivo"}]}),
        json!({"lines":[{"product_id":first,"quantity":"1","price_mode":"venta"},{"product_id":first,"quantity":"1","price_mode":"venta"}]}),
    ].into_iter().enumerate() {
        let mut request = base.clone();
        request["request_key"] = json!(format!("delivery-invalid-{index}"));
        for (key, value) in change.as_object().unwrap() { request[key] = value.clone(); }
        assert!(runtime.execute("delivery_create", request).is_err(), "invalid case {index}");
    }
    let mut insufficient = base.clone();
    insufficient["request_key"] = json!("delivery-insufficient");
    insufficient["lines"] = json!([{"product_id":first,"quantity":"1","price_mode":"venta"},{"product_id":second,"quantity":"1","price_mode":"venta"}]);
    assert!(runtime.execute("delivery_create", insufficient).is_err());
    assert_eq!(stock(&runtime.store, &first), 2000);
    assert_eq!(stock(&runtime.store, &second), 0);
    assert_eq!(count(&runtime.store, "deliveries"), 0);
    assert_eq!(count(&runtime.store, "delivery_lines"), 0);
    assert_eq!(count(&runtime.store, "stock_movements"), starting_movements);
    assert_eq!(count(&runtime.store, "operations"), starting_operations);
    assert_eq!(count(&runtime.store, "sales"), 0);
    assert_eq!(count(&runtime.store, "cash_movements"), 0);

    runtime.store.conn().unwrap().execute_batch("CREATE TRIGGER reject_delivery_line BEFORE INSERT ON delivery_lines BEGIN SELECT RAISE(ABORT, 'test failure'); END;").unwrap();
    assert!(runtime.execute("delivery_create", base).is_err());
    assert_eq!(stock(&runtime.store, &first), 2000);
    assert_eq!(count(&runtime.store, "deliveries"), 0);
    assert_eq!(count(&runtime.store, "delivery_lines"), 0);
    assert_eq!(count(&runtime.store, "stock_movements"), starting_movements);
    assert_eq!(count(&runtime.store, "operations"), starting_operations);
}

#[test]
fn delivery_list_paginates_and_filters_delivery_date_and_independent_statuses() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let admin = runtime.execute("admin_bootstrap", json!({"username":"owner","password":"clave-admin-lista-2026"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"clave-admin-lista-2026"})).unwrap();
    let product_id = product(&runtime.store, "DELIVERY-LIST", "unidad", "5,00", "4");
    let mut ids = Vec::new();
    for (n, date) in ["2026-09-26", "2026-09-27", "2026-09-28"].into_iter().enumerate() {
        let result = runtime.execute("delivery_create", json!({
            "request_key":format!("delivery-list-{n}"),"customer_name":format!("Cliente {n}"),
            "customer_surname":"Ejemplo","customer_address":"Calle Uno","customer_phone":"600000000",
            "delivery_date":date,"delivery_slot":"tarde","payment_method":"transferencia",
            "lines":[{"product_id":product_id,"quantity":"1","price_mode":"venta"}]
        })).unwrap();
        ids.push(result["id"].as_str().unwrap().to_string());
    }
    runtime.store.conn().unwrap().execute(
        "UPDATE deliveries SET delivery_status='entregado',delivered_at='2026-09-27 18:00:00',delivered_by_user_id=?1 WHERE id=?2",
        rusqlite::params![admin["id"].as_str().unwrap(), ids[1]],
    ).unwrap();
    let first = runtime.execute("delivery_list", json!({"page":0,"page_size":1})).unwrap();
    assert_eq!(first["total"], 3);
    assert_eq!(first["page"], 0);
    assert_eq!(first["page_size"], 1);
    assert_eq!(first["deliveries"].as_array().unwrap().len(), 1);
    assert_eq!(first["deliveries"][0]["id"], ids[2]);
    assert_eq!(first["deliveries"][0]["lines"].as_array().unwrap().len(), 1);
    assert_eq!(first["deliveries"][0]["lines"][0]["cost"], 0);
    assert_eq!(first["deliveries"][0]["lines"][0]["price_mode"], "venta");
    let second = runtime.execute("delivery_list", json!({"page":1,"page_size":1})).unwrap();
    assert_eq!(second["deliveries"][0]["id"], ids[1]);
    assert_eq!(second["deliveries"][0]["delivered_by"], "owner");
    assert_eq!(second["deliveries"][0]["delivered_at"], "2026-09-27 18:00:00");
    assert_eq!(runtime.execute("delivery_list", json!({"page":3,"page_size":1})).unwrap()["deliveries"], json!([]));

    let filtered = runtime.execute("delivery_list", json!({
        "page":0,"page_size":10,"delivery_status":"entregado","payment_status":"pendiente",
        "from_date":"2026-09-27","to_date":"2026-09-27"
    })).unwrap();
    assert_eq!(filtered["total"], 1);
    assert_eq!(filtered["deliveries"][0]["id"], ids[1]);
    assert_eq!(filtered["deliveries"][0]["payment_status"], "pendiente");
    assert_eq!(runtime.execute("delivery_list", json!({"page":0,"page_size":10,"payment_status":"cobrado"})).unwrap()["total"], 0);
    assert_eq!(runtime.execute("delivery_list", json!({"page":0,"page_size":10,"to_date":"2026-09-26"})).unwrap()["deliveries"][0]["id"], ids[0]);
    for invalid in [
        json!({"page":-1,"page_size":10}),json!({"page":0,"page_size":101}),
        json!({"page":0,"page_size":10,"delivery_status":"cobrado"}),
        json!({"page":0,"page_size":10,"payment_status":"entregado"}),
        json!({"page":0,"page_size":10,"from_date":"2026-02-30"}),
        json!({"page":0,"page_size":10,"from_date":"2026-09-28","to_date":"2026-09-26"}),
    ] {
        assert!(runtime.execute("delivery_list", invalid).is_err());
    }
}

#[test]
fn delivery_list_uses_real_session_and_employee_projection_excludes_reserved_fields() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":"clave-admin-proyeccion-2026"})).unwrap();
    let request = json!({"page":0,"page_size":10,"role":"Admin"});
    assert_eq!(runtime.execute("delivery_list", request.clone()).unwrap_err().to_string(), "Inicia sesión para continuar");
    runtime.execute("auth_login", json!({"username":"owner","password":"clave-admin-proyeccion-2026"})).unwrap();
    runtime.execute("user_create_employee", json!({"username":"worker","password":"clave-empleado-proyeccion-2026"})).unwrap();
    let product_id = product(&runtime.store, "DELIVERY-PRIVATE", "unidad", "8,00", "1");
    let created = runtime.execute("delivery_create", json!({
        "request_key":"private-delivery-key","customer_name":"Ada","customer_surname":"Ejemplo",
        "customer_address":"Calle Uno","customer_phone":"600000000","delivery_date":"2026-09-26",
        "delivery_slot":"mañana","payment_method":"transferencia",
        "lines":[{"product_id":product_id,"quantity":"1","price_mode":"venta"}]
    })).unwrap();
    let admin_view = runtime.execute("delivery_list", request.clone()).unwrap();
    assert_eq!(admin_view["deliveries"][0]["id"], created["id"]);
    assert_eq!(admin_view["deliveries"][0]["lines"][0]["cost"], 0);
    assert!(admin_view["deliveries"][0].get("request_key").is_none());
    runtime.execute("auth_logout", json!({})).unwrap();
    runtime.execute("auth_login", json!({"username":"worker","password":"clave-empleado-proyeccion-2026"})).unwrap();
    let employee_view = runtime.execute("delivery_list", request).unwrap();
    assert_eq!(employee_view["total"], 1);
    let delivery = &employee_view["deliveries"][0];
    assert_eq!(delivery["id"], created["id"]);
    assert_eq!(delivery["customer_name"], "Ada");
    assert_eq!(delivery["customer_address"], "Calle Uno");
    assert_eq!(delivery["payment_method"], "transferencia");
    assert_eq!(delivery["created_by"], "owner");
    assert_eq!(delivery["lines"][0]["price"], 800);
    assert_eq!(delivery["lines"][0]["quantity"], 1000);
    assert!(delivery.get("request_key").is_none());
    assert!(delivery["lines"][0].get("cost").is_none());
    assert!(delivery["lines"][0].get("price_mode").is_none());
    assert!(!employee_view.to_string().contains("private-delivery-key"));
    let employee_id: String = runtime.store.conn().unwrap().query_row("SELECT id FROM users WHERE username='worker'", [], |r| r.get(0)).unwrap();
    runtime.store.conn().unwrap().execute("UPDATE users SET active=0 WHERE id=?1", [&employee_id]).unwrap();
    assert_eq!(runtime.execute("delivery_list", json!({"page":0,"page_size":10,"role":"Admin"})).unwrap_err().to_string(), "Inicia sesión para continuar");
}

#[test]
fn delivery_mark_done_pending_by_admin_replays_without_commercial_mutations() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let admin = runtime.execute("admin_bootstrap", json!({"username":"owner","password":"clave-admin-realizado-2026"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"clave-admin-realizado-2026"})).unwrap();
    let product_id = product(&runtime.store, "DONE-PENDING", "unidad", "5,00", "2");
    let created = runtime.execute("delivery_create", json!({
        "request_key":"done-create-pending","customer_name":"Ada","customer_surname":"Ejemplo",
        "customer_address":"Calle Uno","customer_phone":"600000000","delivery_date":"2026-09-26",
        "delivery_slot":"tarde","payment_method":"transferencia",
        "lines":[{"product_id":product_id,"quantity":"1","price_mode":"venta"}]
    })).unwrap();
    let delivery_id = created["id"].as_str().unwrap();
    let request = json!({"delivery_id":delivery_id,"request_key":"done-pending-1","role":"Empleado","delivered_by_user_id":"forged"});
    let before_stock = stock(&runtime.store, &product_id);
    let before_movements = count(&runtime.store, "stock_movements");
    let result = runtime.execute("delivery_mark_done", request.clone()).unwrap();
    assert_eq!(result["id"], delivery_id);
    assert_eq!(result["delivery_status"], "entregado");
    assert!(result["delivered_at"].as_str().is_some_and(|value| !value.is_empty()));
    assert_eq!(result["delivered_by_user_id"], admin["id"]);
    assert_eq!(runtime.execute("delivery_mark_done", request).unwrap(), result);
    assert_eq!(runtime.execute("delivery_mark_done", json!({"delivery_id":delivery_id,"request_key":"done-pending-2"})).unwrap_err().to_string(), "El envío ya está realizado");
    assert_eq!(runtime.execute("delivery_mark_done", json!({"delivery_id":"another-delivery","request_key":"done-pending-1"})).unwrap_err().to_string(), "La clave de solicitud ya se utilizó en otra operación");
    let c = runtime.store.conn().unwrap();
    assert_eq!(c.query_row("SELECT delivery_status,payment_status,delivered_at,delivered_by_user_id,paid_at,sale_id FROM deliveries WHERE id=?1", [delivery_id], |r| Ok((r.get::<_, String>(0)?,r.get::<_, String>(1)?,r.get::<_, String>(2)?,r.get::<_, String>(3)?,r.get::<_, Option<String>>(4)?,r.get::<_, Option<String>>(5)?))).unwrap(), ("entregado".into(),"pendiente".into(),result["delivered_at"].as_str().unwrap().into(),admin["id"].as_str().unwrap().into(),None,None));
    assert_eq!(stock(&runtime.store, &product_id), before_stock);
    assert_eq!(count(&runtime.store, "stock_movements"), before_movements);
    assert_eq!(count(&runtime.store, "sales"), 0);
    assert_eq!(count(&runtime.store, "cash_movements"), 0);
    assert_eq!(count(&runtime.store, "cash_sessions"), 0);
}

#[test]
fn delivery_mark_done_paid_by_employee_uses_session_and_keeps_payment() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let admin = runtime.execute("admin_bootstrap", json!({"username":"owner","password":"clave-admin-cobrado-2026"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"clave-admin-cobrado-2026"})).unwrap();
    let employee = runtime.execute("user_create_employee", json!({"username":"worker","password":"clave-empleado-cobrado-2026"})).unwrap();
    let product_id = product(&runtime.store, "DONE-PAID", "unidad", "5,00", "2");
    let created = runtime.execute("delivery_create", json!({
        "request_key":"done-create-paid","customer_name":"Ada","customer_surname":"Ejemplo",
        "customer_address":"Calle Uno","customer_phone":"600000000","delivery_date":"2026-09-26",
        "delivery_slot":"tarde","payment_method":"transferencia",
        "lines":[{"product_id":product_id,"quantity":"1","price_mode":"venta"}]
    })).unwrap();
    let delivery_id = created["id"].as_str().unwrap();
    // A paid, not-yet-delivered fixture: payment confirmation is a separate future operation.
    let c = runtime.store.conn().unwrap();
    c.execute("INSERT INTO cash_sessions(id,opening) VALUES('done-paid-session',0)", []).unwrap();
    c.execute("INSERT INTO sales(id,request_key,total,payment,session_id) VALUES('done-paid-sale','done-paid-sale-key',500,'transferencia','done-paid-session')", []).unwrap();
    c.execute("UPDATE deliveries SET payment_status='cobrado',paid_at='2026-09-25 10:00:00',paid_by_user_id=?1,sale_id='done-paid-sale' WHERE id=?2", rusqlite::params![admin["id"].as_str().unwrap(), delivery_id]).unwrap();
    drop(c);
    let before_stock = stock(&runtime.store, &product_id);
    let before_movements = count(&runtime.store, "stock_movements");
    runtime.execute("auth_logout", json!({})).unwrap();
    let request = json!({"delivery_id":delivery_id,"request_key":"done-paid-1","role":"Admin","delivered_by_user_id":admin["id"]});
    assert_eq!(runtime.execute("delivery_mark_done", request.clone()).unwrap_err().to_string(), "Inicia sesión para continuar");
    runtime.execute("auth_login", json!({"username":"worker","password":"clave-empleado-cobrado-2026"})).unwrap();
    let result = runtime.execute("delivery_mark_done", request.clone()).unwrap();
    assert_eq!(result["delivered_by_user_id"], employee["id"]);
    assert_eq!(runtime.execute("delivery_mark_done", request).unwrap(), result);
    let c = runtime.store.conn().unwrap();
    assert_eq!(c.query_row("SELECT delivery_status,payment_status,delivered_by_user_id,paid_at,paid_by_user_id,sale_id FROM deliveries WHERE id=?1", [delivery_id], |r| Ok((r.get::<_, String>(0)?,r.get::<_, String>(1)?,r.get::<_, String>(2)?,r.get::<_, String>(3)?,r.get::<_, String>(4)?,r.get::<_, String>(5)?))).unwrap(), ("entregado".into(),"cobrado".into(),employee["id"].as_str().unwrap().into(),"2026-09-25 10:00:00".into(),admin["id"].as_str().unwrap().into(),"done-paid-sale".into()));
    assert_eq!(stock(&runtime.store, &product_id), before_stock);
    assert_eq!(count(&runtime.store, "stock_movements"), before_movements);
    assert_eq!(count(&runtime.store, "sales"), 1);
    assert_eq!(count(&runtime.store, "cash_movements"), 0);
}

#[test]
fn delivery_mark_done_rejects_cancelled_and_inactive_session_without_mutation() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let admin = runtime.execute("admin_bootstrap", json!({"username":"owner","password":"clave-admin-cancelado-2026"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"clave-admin-cancelado-2026"})).unwrap();
    let employee = runtime.execute("user_create_employee", json!({"username":"worker","password":"clave-empleado-cancelado-2026"})).unwrap();
    let product_id = product(&runtime.store, "DONE-CANCELLED", "unidad", "5,00", "2");
    let created = runtime.execute("delivery_create", json!({
        "request_key":"done-create-cancelled","customer_name":"Ada","customer_surname":"Ejemplo",
        "customer_address":"Calle Uno","customer_phone":"600000000","delivery_date":"2026-09-26",
        "delivery_slot":"tarde","payment_method":"transferencia",
        "lines":[{"product_id":product_id,"quantity":"1","price_mode":"venta"}]
    })).unwrap();
    let delivery_id = created["id"].as_str().unwrap();
    runtime.store.conn().unwrap().execute("UPDATE deliveries SET delivery_status='cancelado',cancelled_at=CURRENT_TIMESTAMP,cancelled_by_user_id=?1 WHERE id=?2", rusqlite::params![admin["id"].as_str().unwrap(), delivery_id]).unwrap();
    let before_operations = count(&runtime.store, "operations");
    let before_movements = count(&runtime.store, "stock_movements");
    let before_stock = stock(&runtime.store, &product_id);
    let request = json!({"delivery_id":delivery_id,"request_key":"done-cancelled-1"});
    assert_eq!(runtime.execute("delivery_mark_done", request.clone()).unwrap_err().to_string(), "No se puede realizar un envío cancelado");
    runtime.execute("auth_logout", json!({})).unwrap();
    runtime.execute("auth_login", json!({"username":"worker","password":"clave-empleado-cancelado-2026"})).unwrap();
    assert_eq!(runtime.execute("delivery_mark_done", request.clone()).unwrap_err().to_string(), "No se puede realizar un envío cancelado");
    runtime.store.conn().unwrap().execute("UPDATE users SET active=0 WHERE id=?1", [employee["id"].as_str().unwrap()]).unwrap();
    assert_eq!(runtime.execute("delivery_mark_done", request).unwrap_err().to_string(), "Inicia sesión para continuar");
    let c = runtime.store.conn().unwrap();
    assert_eq!(c.query_row("SELECT delivery_status,payment_status,delivered_at,delivered_by_user_id FROM deliveries WHERE id=?1", [delivery_id], |r| Ok((r.get::<_, String>(0)?,r.get::<_, String>(1)?,r.get::<_, Option<String>>(2)?,r.get::<_, Option<String>>(3)?))).unwrap(), ("cancelado".into(),"pendiente".into(),None,None));
    assert_eq!(count(&runtime.store, "operations"), before_operations);
    assert_eq!(count(&runtime.store, "stock_movements"), before_movements);
    assert_eq!(stock(&runtime.store, &product_id), before_stock);
    assert_eq!(count(&runtime.store, "sales"), 0);
    assert_eq!(count(&runtime.store, "cash_movements"), 0);
}

#[test]
fn delivery_snapshot_converts_to_one_sale_without_second_stock_change() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let admin = runtime.execute("admin_bootstrap", json!({"username":"owner","password":"clave-conversion-envio-2026"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"clave-conversion-envio-2026"})).unwrap();
    let first = runtime.execute("product_save", json!({"request_key":"convert-first-product","name":"Alimento original","code":"CONV-A","barcode":"","category":"Prueba","price":"12,34","cost":"4,25","unit":"unidad"})).unwrap();
    let second = runtime.execute("product_save", json!({"request_key":"convert-second-product","name":"Granel original","code":"CONV-B","barcode":"","category":"Prueba","price":"8,00","cost":"2,50","unit":"kg"})).unwrap();
    let first_id = first["id"].as_str().unwrap();
    let second_id = second["id"].as_str().unwrap();
    runtime.execute("stock_adjust", json!({"request_key":"convert-first-stock","product_id":first_id,"quantity":"4","kind":"entrada","reason":"Prueba"})).unwrap();
    runtime.execute("stock_adjust", json!({"request_key":"convert-second-stock","product_id":second_id,"quantity":"3","kind":"entrada","reason":"Prueba"})).unwrap();
    let created = runtime.execute("delivery_create", json!({
        "request_key":"convert-delivery","customer_name":"Ada","customer_surname":"Ejemplo",
        "customer_address":"Calle Uno","customer_phone":"600000000","delivery_date":"2026-09-26",
        "delivery_slot":"tarde","payment_method":"transferencia","lines":[
            {"product_id":first_id,"quantity":"2","price_mode":"venta"},
            {"product_id":second_id,"quantity":"1,5","price_mode":"venta"}
        ]
    })).unwrap();
    let delivery_id = created["id"].as_str().unwrap();
    assert_eq!(created["total"], 3668);
    assert_eq!(count(&runtime.store, "sales"), 0);
    runtime.store.conn().unwrap().execute("UPDATE products SET name='Renombrado',code='CONV-NEW',price=9900,cost=8800,active=0 WHERE id=?1", [first_id]).unwrap();
    runtime.store.conn().unwrap().execute("UPDATE products SET name='Granel nuevo',price=9900,cost=8800 WHERE id=?1", [second_id]).unwrap();
    cash(&runtime.store);
    let stock_before = (stock(&runtime.store, first_id),stock(&runtime.store, second_id));
    let movements_before = count(&runtime.store, "stock_movements");
    let out = deliveries::convert_to_sale(&runtime.store, delivery_id, admin["id"].as_str().unwrap()).unwrap();
    assert_eq!(out["total"], 3668);
    assert_eq!(out["payment_status"], "cobrado");
    assert_eq!(deliveries::convert_to_sale(&runtime.store, delivery_id, admin["id"].as_str().unwrap()).unwrap(), out);
    let sale_id = out["sale_id"].as_str().unwrap();
    let c = runtime.store.conn().unwrap();
    assert_eq!(c.query_row("SELECT request_key,total,payment FROM sales WHERE id=?1", [sale_id], |r| Ok((r.get::<_, String>(0)?,r.get::<_, i64>(1)?,r.get::<_, String>(2)?))).unwrap(), (format!("delivery-sale:{delivery_id}"),3668,"transferencia".into()));
    let lines: Vec<(String,String,String,i64,i64,i64,i64,String)> = c.prepare("SELECT product_id,description,code,price,cost,quantity,total,price_mode FROM sale_lines WHERE sale_id=?1 ORDER BY rowid").unwrap().query_map([sale_id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?,r.get(7)?))).unwrap().map(|r| r.unwrap()).collect();
    assert_eq!(lines, vec![
        (first_id.into(),"Alimento original".into(),"CONV-A".into(),1234,425,2000,2468,"venta".into()),
        (second_id.into(),"Granel original".into(),"CONV-B".into(),800,250,1500,1200,"venta".into()),
    ]);
    assert_eq!(c.query_row("SELECT delivery_status,payment_status,sale_id,paid_by_user_id,paid_at FROM deliveries WHERE id=?1", [delivery_id], |r| Ok((r.get::<_, String>(0)?,r.get::<_, String>(1)?,r.get::<_, String>(2)?,r.get::<_, String>(3)?,r.get::<_, String>(4)?))).unwrap(), ("pendiente".into(),"cobrado".into(),sale_id.into(),admin["id"].as_str().unwrap().into(),c.query_row("SELECT paid_at FROM deliveries WHERE id=?1", [delivery_id], |r| r.get::<_, String>(0)).unwrap()));
    assert_eq!(count(&runtime.store, "sales"), 1);
    assert_eq!(count(&runtime.store, "sale_lines"), 2);
    assert_eq!(count(&runtime.store, "cash_movements"), 0);
    assert_eq!((stock(&runtime.store, first_id),stock(&runtime.store, second_id)), stock_before);
    assert_eq!(count(&runtime.store, "stock_movements"), movements_before);
    let report = statistics::calculate(&runtime.store).unwrap();
    assert_eq!(report["yearly"][0]["net_sales_cents"], "3668");
    assert_eq!(report["yearly"][0]["net_profit_cents"], "2443");
}

#[test]
fn delivery_snapshot_conversion_rolls_back_sale_link_and_cash_on_line_failure() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let admin = runtime.execute("admin_bootstrap", json!({"username":"owner","password":"clave-rollback-envio-2026"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"clave-rollback-envio-2026"})).unwrap();
    let first = product(&runtime.store, "CONV-OK", "unidad", "5,00", "2");
    let second = product(&runtime.store, "CONV-FAIL", "unidad", "3,00", "2");
    let created = runtime.execute("delivery_create", json!({
        "request_key":"convert-failing-delivery","customer_name":"Ada","customer_surname":"Ejemplo",
        "customer_address":"Calle Uno","customer_phone":"600000000","delivery_date":"2026-09-26",
        "delivery_slot":"tarde","payment_method":"efectivo","lines":[
            {"product_id":first,"quantity":"1","price_mode":"efectivo"},
            {"product_id":second,"quantity":"1","price_mode":"efectivo"}
        ]
    })).unwrap();
    let delivery_id = created["id"].as_str().unwrap();
    cash(&runtime.store);
    let stocks_before = (stock(&runtime.store, &first),stock(&runtime.store, &second));
    let movements_before = count(&runtime.store, "stock_movements");
    runtime.store.conn().unwrap().execute_batch("CREATE TRIGGER fail_second_delivery_sale_line BEFORE INSERT ON sale_lines WHEN NEW.code='CONV-FAIL' BEGIN SELECT RAISE(ABORT,'test failure'); END;").unwrap();
    assert!(deliveries::convert_to_sale(&runtime.store, delivery_id, admin["id"].as_str().unwrap()).is_err());
    assert_eq!(count(&runtime.store, "sales"), 0);
    assert_eq!(count(&runtime.store, "sale_lines"), 0);
    assert_eq!(count(&runtime.store, "cash_movements"), 0);
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT payment_status,sale_id,paid_at FROM deliveries WHERE id=?1", [delivery_id], |r| Ok((r.get::<_, String>(0)?,r.get::<_, Option<String>>(1)?,r.get::<_, Option<String>>(2)?))).unwrap(), ("pendiente".into(),None,None));
    assert_eq!((stock(&runtime.store, &first),stock(&runtime.store, &second)),stocks_before);
    assert_eq!(count(&runtime.store, "stock_movements"),movements_before);
    runtime.store.conn().unwrap().execute_batch("DROP TRIGGER fail_second_delivery_sale_line").unwrap();
    runtime.store.conn().unwrap().execute_batch("CREATE TRIGGER fail_delivery_payment_link BEFORE UPDATE OF payment_status ON deliveries WHEN NEW.id=OLD.id AND NEW.payment_status='cobrado' BEGIN SELECT RAISE(ABORT,'test link failure'); END;").unwrap();
    assert!(deliveries::convert_to_sale(&runtime.store, delivery_id, admin["id"].as_str().unwrap()).is_err());
    assert_eq!(count(&runtime.store, "sales"), 0);
    assert_eq!(count(&runtime.store, "sale_lines"), 0);
    assert_eq!(count(&runtime.store, "cash_movements"), 0);
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT payment_status,sale_id,paid_at FROM deliveries WHERE id=?1", [delivery_id], |r| Ok((r.get::<_, String>(0)?,r.get::<_, Option<String>>(1)?,r.get::<_, Option<String>>(2)?))).unwrap(), ("pendiente".into(),None,None));
    runtime.store.conn().unwrap().execute_batch("DROP TRIGGER fail_delivery_payment_link").unwrap();
    let out = deliveries::convert_to_sale(&runtime.store, delivery_id, admin["id"].as_str().unwrap()).unwrap();
    assert_eq!(out["total"], 800);
    assert_eq!(count(&runtime.store, "sales"), 1);
    assert_eq!(count(&runtime.store, "cash_movements"), 1);
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT amount,reference,actor_user_id FROM cash_movements", [], |r| Ok((r.get::<_, i64>(0)?,r.get::<_, String>(1)?,r.get::<_, String>(2)?))).unwrap(), (800,out["sale_id"].as_str().unwrap().into(),admin["id"].as_str().unwrap().into()));
    assert_eq!(deliveries::convert_to_sale(&runtime.store, delivery_id, admin["id"].as_str().unwrap()).unwrap(), out);
    assert_eq!(count(&runtime.store, "cash_movements"), 1);
    assert_eq!((stock(&runtime.store, &first),stock(&runtime.store, &second)),stocks_before);
}

fn payment_test_delivery(runtime: &mut Runtime, code: &str, method: &str, key: &str) -> (String, String) {
    let product_id = product(&runtime.store, code, "unidad", "5,00", "2");
    let price_mode = if method == "efectivo" { "efectivo" } else { "venta" };
    let created = runtime.execute("delivery_create", json!({
        "request_key":key,"customer_name":"Ada","customer_surname":"Ejemplo",
        "customer_address":"Calle Uno","customer_phone":"600000000",
        "delivery_date":"2026-09-26","delivery_slot":"tarde","payment_method":method,
        "lines":[{"product_id":product_id,"quantity":"1","price_mode":price_mode}]
    })).unwrap();
    (created["id"].as_str().unwrap().to_string(), product_id)
}

#[test]
fn delivery_confirm_payment_admin_cash_pending_replays_once_and_uses_original_method() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let admin = runtime.execute("admin_bootstrap", json!({"username":"owner","password":"clave-admin-cobro-2026"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"clave-admin-cobro-2026"})).unwrap();
    let (delivery_id, product_id) = payment_test_delivery(&mut runtime, "PAY-CASH", "efectivo", "pay-cash-create");
    let request = json!({"delivery_id":delivery_id,"request_key":"pay-cash-once","payment_method":"transferencia","role":"Empleado","paid_by_user_id":"forged"});
    let before_stock = stock(&runtime.store, &product_id);
    let before_movements = count(&runtime.store, "stock_movements");
    let before_operations = count(&runtime.store, "operations");
    runtime.execute("auth_logout", json!({})).unwrap();
    assert_eq!(runtime.execute("delivery_confirm_payment", request.clone()).unwrap_err().to_string(), "Inicia sesión para continuar");
    runtime.execute("auth_login", json!({"username":"owner","password":"clave-admin-cobro-2026"})).unwrap();
    assert_eq!(runtime.execute("delivery_confirm_payment", request.clone()).unwrap_err().to_string(), "Abre la caja antes de registrar esta operación");
    assert_eq!(count(&runtime.store, "sales"), 0);
    assert_eq!(count(&runtime.store, "operations"), before_operations);
    cash(&runtime.store);
    let before_payment_operations = count(&runtime.store, "operations");
    let result = runtime.execute("delivery_confirm_payment", request.clone()).unwrap();
    assert_eq!(result["delivery_id"], delivery_id);
    assert_eq!(result["total"], 500);
    assert_eq!(result["payment_status"], "cobrado");
    assert_eq!(runtime.execute("delivery_confirm_payment", request).unwrap(), result);
    assert_eq!(runtime.execute("delivery_confirm_payment", json!({"delivery_id":delivery_id,"request_key":"pay-cash-new-key"})).unwrap_err().to_string(), "El envío ya está cobrado");
    assert_eq!(runtime.execute("delivery_confirm_payment", json!({"delivery_id":"another-delivery","request_key":"pay-cash-once"})).unwrap_err().to_string(), "La clave de solicitud ya se utilizó en otra operación");
    let sale_id = result["sale_id"].as_str().unwrap();
    let c = runtime.store.conn().unwrap();
    let delivery: (String,String,String,String,String,String) = c.query_row("SELECT payment_status,delivery_status,payment_method,sale_id,paid_by_user_id,paid_at FROM deliveries WHERE id=?1", [&delivery_id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?))).unwrap();
    assert_eq!(delivery.0, "cobrado");
    assert_eq!(delivery.1, "pendiente");
    assert_eq!(delivery.2, "efectivo");
    assert_eq!(delivery.3, sale_id);
    assert_eq!(delivery.4, admin["id"].as_str().unwrap());
    assert!(!delivery.5.is_empty());
    assert_eq!(c.query_row("SELECT payment,total FROM sales WHERE id=?1", [sale_id], |r| Ok((r.get::<_, String>(0)?,r.get::<_, i64>(1)?))).unwrap(), ("efectivo".into(),500));
    assert_eq!(c.query_row("SELECT amount,kind,reference,actor_user_id FROM cash_movements", [], |r| Ok((r.get::<_, i64>(0)?,r.get::<_, String>(1)?,r.get::<_, String>(2)?,r.get::<_, String>(3)?))).unwrap(), (500,"venta".into(),sale_id.into(),admin["id"].as_str().unwrap().into()));
    assert_eq!(count(&runtime.store, "sales"), 1);
    assert_eq!(count(&runtime.store, "cash_movements"), 1);
    assert_eq!(count(&runtime.store, "operations"), before_payment_operations+1);
    assert_eq!(stock(&runtime.store, &product_id), before_stock);
    assert_eq!(count(&runtime.store, "stock_movements"), before_movements);
}

#[test]
fn delivery_confirm_payment_employee_noncash_after_delivery_uses_real_session() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let admin = runtime.execute("admin_bootstrap", json!({"username":"owner","password":"clave-admin-transfer-2026"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"clave-admin-transfer-2026"})).unwrap();
    let employee = runtime.execute("user_create_employee", json!({"username":"worker","password":"clave-empleado-transfer-2026"})).unwrap();
    let (delivery_id, product_id) = payment_test_delivery(&mut runtime, "PAY-TRANSFER", "transferencia", "pay-transfer-create");
    runtime.execute("delivery_mark_done", json!({"delivery_id":delivery_id,"request_key":"pay-transfer-done"})).unwrap();
    cash(&runtime.store);
    let before_stock = stock(&runtime.store, &product_id);
    runtime.execute("auth_logout", json!({})).unwrap();
    runtime.execute("auth_login", json!({"username":"worker","password":"clave-empleado-transfer-2026"})).unwrap();
    let result = runtime.execute("delivery_confirm_payment", json!({"delivery_id":delivery_id,"request_key":"pay-transfer-once","role":"Admin","paid_by_user_id":admin["id"],"payment_method":"efectivo"})).unwrap();
    assert_eq!(result["total"], 500);
    let c = runtime.store.conn().unwrap();
    assert_eq!(c.query_row("SELECT delivery_status,payment_status,payment_method,delivered_by_user_id,paid_by_user_id,sale_id FROM deliveries WHERE id=?1", [&delivery_id], |r| Ok((r.get::<_, String>(0)?,r.get::<_, String>(1)?,r.get::<_, String>(2)?,r.get::<_, String>(3)?,r.get::<_, String>(4)?,r.get::<_, String>(5)?))).unwrap(), ("entregado".into(),"cobrado".into(),"transferencia".into(),admin["id"].as_str().unwrap().into(),employee["id"].as_str().unwrap().into(),result["sale_id"].as_str().unwrap().into()));
    assert_eq!(c.query_row("SELECT payment,total FROM sales WHERE id=?1", [result["sale_id"].as_str().unwrap()], |r| Ok((r.get::<_, String>(0)?,r.get::<_, i64>(1)?))).unwrap(), ("transferencia".into(),500));
    assert_eq!(count(&runtime.store, "cash_movements"), 0);
    assert_eq!(stock(&runtime.store, &product_id), before_stock);
    runtime.store.conn().unwrap().execute("UPDATE users SET active=0 WHERE id=?1", [employee["id"].as_str().unwrap()]).unwrap();
    assert_eq!(runtime.execute("delivery_confirm_payment", json!({"delivery_id":delivery_id,"request_key":"pay-transfer-once","role":"Admin"})).unwrap_err().to_string(), "Inicia sesión para continuar");
    assert_eq!(count(&runtime.store, "sales"), 1);
}

#[test]
fn delivery_confirm_payment_closed_cash_and_cancelled_delivery_do_not_mutate() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":"clave-admin-caja-2026"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"clave-admin-caja-2026"})).unwrap();
    let (delivery_id, product_id) = payment_test_delivery(&mut runtime, "PAY-CLOSED", "tarjeta_debito", "pay-closed-create");
    let (cancelled_id, _) = payment_test_delivery(&mut runtime, "PAY-CANCEL", "transferencia", "pay-cancel-create");
    cash(&runtime.store);
    runtime.store.conn().unwrap().execute("UPDATE cash_sessions SET closed_at=CURRENT_TIMESTAMP WHERE closed_at IS NULL", []).unwrap();
    let before_operations = count(&runtime.store, "operations");
    let before_stock = stock(&runtime.store, &product_id);
    assert_eq!(runtime.execute("delivery_confirm_payment", json!({"delivery_id":delivery_id,"request_key":"pay-closed-once"})).unwrap_err().to_string(), "Abre la caja antes de registrar esta operación");
    assert_eq!(count(&runtime.store, "sales"), 0);
    runtime.store.conn().unwrap().execute("UPDATE deliveries SET delivery_status='cancelado',cancelled_at=CURRENT_TIMESTAMP,cancelled_by_user_id=created_by_user_id WHERE id=?1", [&cancelled_id]).unwrap();
    assert_eq!(runtime.execute("delivery_confirm_payment", json!({"delivery_id":cancelled_id,"request_key":"pay-cancel-once"})).unwrap_err().to_string(), "No se puede cobrar un envío cancelado");
    assert_eq!(count(&runtime.store, "sales"), 0);
    assert_eq!(count(&runtime.store, "cash_movements"), 0);
    assert_eq!(count(&runtime.store, "operations"), before_operations);
    assert_eq!(stock(&runtime.store, &product_id), before_stock);
}

#[test]
fn delivery_confirm_payment_rolls_back_after_cash_insert_and_can_retry_same_key() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let admin = runtime.execute("admin_bootstrap", json!({"username":"owner","password":"clave-admin-reintento-2026"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"clave-admin-reintento-2026"})).unwrap();
    let (delivery_id, product_id) = payment_test_delivery(&mut runtime, "PAY-ROLLBACK", "efectivo", "pay-rollback-create");
    cash(&runtime.store);
    let before_operations = count(&runtime.store, "operations");
    let before_movements = count(&runtime.store, "stock_movements");
    let before_stock = stock(&runtime.store, &product_id);
    runtime.store.conn().unwrap().execute_batch("CREATE TRIGGER fail_confirm_link BEFORE UPDATE OF payment_status ON deliveries WHEN NEW.payment_status='cobrado' BEGIN SELECT RAISE(ABORT,'test failure'); END;").unwrap();
    let request = json!({"delivery_id":delivery_id,"request_key":"pay-rollback-once"});
    assert!(runtime.execute("delivery_confirm_payment", request.clone()).is_err());
    assert_eq!(count(&runtime.store, "sales"), 0);
    assert_eq!(count(&runtime.store, "sale_lines"), 0);
    assert_eq!(count(&runtime.store, "cash_movements"), 0);
    assert_eq!(count(&runtime.store, "operations"), before_operations);
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT payment_status,sale_id,paid_at FROM deliveries WHERE id=?1", [&delivery_id], |r| Ok((r.get::<_, String>(0)?,r.get::<_, Option<String>>(1)?,r.get::<_, Option<String>>(2)?))).unwrap(), ("pendiente".into(),None,None));
    runtime.store.conn().unwrap().execute_batch("DROP TRIGGER fail_confirm_link").unwrap();
    let result = runtime.execute("delivery_confirm_payment", request.clone()).unwrap();
    assert_eq!(result["delivery_id"], delivery_id);
    assert_eq!(runtime.execute("delivery_confirm_payment", request).unwrap(), result);
    assert_eq!(count(&runtime.store, "sales"), 1);
    assert_eq!(count(&runtime.store, "cash_movements"), 1);
    assert_eq!(count(&runtime.store, "operations"), before_operations+1);
    assert_eq!(stock(&runtime.store, &product_id), before_stock);
    assert_eq!(count(&runtime.store, "stock_movements"), before_movements);
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT paid_by_user_id FROM deliveries WHERE id=?1", [&delivery_id], |r| r.get::<_, String>(0)).unwrap(), admin["id"].as_str().unwrap());
}
#[test]
fn delivery_sales_enter_history_and_statistics_only_after_payment() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":"clave-admin-delivery-history-2026"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"clave-admin-delivery-history-2026"})).unwrap();
    let (pending_id, _) = payment_test_delivery(&mut runtime, "HISTORY-PENDING", "transferencia", "history-pending-create");
    let (cancelled_id, _) = payment_test_delivery(&mut runtime, "HISTORY-CANCELLED", "transferencia", "history-cancel-create");
    runtime.execute("delivery_cancel", json!({"delivery_id":cancelled_id,"request_key":"history-cancel-once","reason":"Cliente desistió"})).unwrap();
    assert_eq!(count(&runtime.store, "sales"), 0);
    assert_eq!(runtime.execute("sales_history", json!({"page":0,"page_size":50})).unwrap()["total"], 0);
    let empty_stats = runtime.execute("statistics", json!({})).unwrap();
    for period in ["daily","weekly","monthly","semesters","yearly"] { assert_eq!(empty_stats[period], json!([])); }

    runtime.execute("cash_open", json!({"request_key":"history-cash","amount":"0","business_date":"2026-10-02","shift":"manana"})).unwrap();
    let paid = runtime.execute("delivery_confirm_payment", json!({"delivery_id":pending_id,"request_key":"history-pay-once"})).unwrap();
    let sale_id = paid["sale_id"].as_str().unwrap();
    assert_eq!(paid["total"], 500);
    let stats = runtime.execute("statistics", json!({})).unwrap();
    for (period, start) in [("daily","2026-10-02"),("weekly","2026-09-28"),("monthly","2026-10-01"),("semesters","2026-07-01"),("yearly","2026-01-01")] {
        let row = stat_row(&stats, period, start, (period == "daily").then_some("manana"));
        assert_eq!(row["net_sales_cents"], "500", "{period}");
        assert_eq!(row["net_profit_cents"], "500", "{period}");
    }
    assert_eq!(stats["daily"].as_array().unwrap().len(), 1);

    let normal_product = product(&runtime.store, "HISTORY-NORMAL", "unidad", "7,00", "1");
    let normal = runtime.execute("sale", json!({"request_key":"history-normal-sale","payment":"transferencia","lines":[{"product_id":normal_product,"quantity":"1","price_mode":"venta"}]})).unwrap();
    let admin_history = runtime.execute("sales_history", json!({"page":0,"page_size":50})).unwrap();
    assert_eq!(admin_history["total"], 2);
    let delivery_sale = admin_history["sales"].as_array().unwrap().iter().find(|row| row["id"] == sale_id).unwrap();
    assert_eq!(delivery_sale["delivery_id"], pending_id);
    assert_eq!(delivery_sale["total"], 500);
    assert_eq!(delivery_sale["payment"], "transferencia");
    let normal_sale = admin_history["sales"].as_array().unwrap().iter().find(|row| row["id"] == normal["id"]).unwrap();
    assert_eq!(normal_sale["delivery_id"], Value::Null);
    assert_eq!(admin_history["sale_lines"].as_array().unwrap().iter().filter(|line| line["sale_id"] == sale_id).count(), 1);

    runtime.execute("user_create_employee", json!({"username":"worker","password":"clave-employee-delivery-history-2026"})).unwrap();
    runtime.execute("auth_logout", json!({})).unwrap();
    runtime.execute("auth_login", json!({"username":"worker","password":"clave-employee-delivery-history-2026"})).unwrap();
    let employee_history = runtime.execute("sales_history", json!({"page":0,"page_size":50})).unwrap();
    assert_eq!(employee_history["total"], 2);
    let delivery_sale = employee_history["sales"].as_array().unwrap().iter().find(|row| row["id"] == sale_id).unwrap();
    assert_eq!(delivery_sale["delivery_id"], pending_id);
    assert!(delivery_sale.get("session_id").is_none());
    assert!(delivery_sale.get("request_key").is_none());
    assert!(delivery_sale.get("cost").is_none());
}

#[test]
fn delivery_sale_return_restores_stock_once_and_offsets_statistics() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":"clave-admin-delivery-return-2026"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"clave-admin-delivery-return-2026"})).unwrap();
    let (delivery_id, product_id) = payment_test_delivery(&mut runtime, "RETURN-DELIVERY", "transferencia", "return-delivery-create");
    runtime.execute("delivery_mark_done", json!({"delivery_id":delivery_id,"request_key":"return-delivery-done"})).unwrap();
    assert_eq!(stock(&runtime.store, &product_id), 1000);
    runtime.execute("cash_open", json!({"request_key":"return-delivery-cash","amount":"0","business_date":"2026-10-02","shift":"manana"})).unwrap();
    let paid = runtime.execute("delivery_confirm_payment", json!({"delivery_id":delivery_id,"request_key":"return-delivery-pay"})).unwrap();
    let sale_id = paid["sale_id"].as_str().unwrap();
    assert_eq!(stock(&runtime.store, &product_id), 1000);
    let history = runtime.execute("sales_history", json!({"page":0,"page_size":50})).unwrap();
    assert_eq!(history["sales"][0]["delivery_id"], delivery_id);
    let line_id = history["sale_lines"][0]["id"].as_str().unwrap();
    let request = json!({"request_key":"return-delivery-once","sale_id":sale_id,"reason":"Producto devuelto","lines":[{"line_id":line_id,"quantity":"1"}]});
    let returned = runtime.execute("return", request.clone()).unwrap();
    assert_eq!(returned["total"], 500);
    assert_eq!(stock(&runtime.store, &product_id), 2000);
    assert_eq!(runtime.execute("return", request).unwrap(), returned);
    assert!(runtime.execute("return", json!({"request_key":"return-delivery-again","sale_id":sale_id,"reason":"Duplicada","lines":[{"line_id":line_id,"quantity":"1"}]})).is_err());
    assert_eq!(runtime.execute("delivery_cancel", json!({"delivery_id":delivery_id,"request_key":"return-delivery-cancel","reason":"Duplicada"})).unwrap_err().to_string(), "No se puede cancelar un envío cobrado");
    assert_eq!(stock(&runtime.store, &product_id), 2000);
    let c = runtime.store.conn().unwrap();
    assert_eq!(c.query_row("SELECT returned FROM sale_lines WHERE id=?1", [line_id], |r| r.get::<_, i64>(0)).unwrap(), 1000);
    let movements: Vec<(String,i64)> = c.prepare("SELECT kind,quantity FROM stock_movements WHERE product_id=?1 AND kind IN ('envio','venta','devolución','cancelacion_envio') ORDER BY rowid").unwrap()
        .query_map([&product_id], |r| Ok((r.get(0)?,r.get(1)?))).unwrap().map(|r| r.unwrap()).collect();
    assert_eq!(movements, [("envio".into(),-1000),("devolución".into(),1000)]);
    assert_eq!(count(&runtime.store, "returns"), 1);
    assert_eq!(count(&runtime.store, "sales"), 1);
    c.execute("UPDATE returns SET created_at='2026-10-03 10:00:00' WHERE id=?1", [returned["id"].as_str().unwrap()]).unwrap();
    let stats = runtime.execute("statistics", json!({})).unwrap();
    assert_eq!(stat_row(&stats, "daily", "2026-10-02", Some("manana"))["net_sales_cents"], "500");
    assert_eq!(stat_row(&stats, "daily", "2026-10-03", Some("manana"))["net_sales_cents"], "-500");
    assert_eq!(stat_row(&stats, "monthly", "2026-10-01", None)["net_sales_cents"], "0");
    assert_eq!(stat_row(&stats, "monthly", "2026-10-01", None)["net_profit_cents"], "0");
}

#[test]
fn delivery_cancel_admin_restores_exact_lines_audits_reason_and_replays_once() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let admin = runtime.execute("admin_bootstrap", json!({"username":"owner","password":"clave-admin-cancel-2026"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"clave-admin-cancel-2026"})).unwrap();
    let unit = product(&runtime.store, "CANCEL-UNIT", "unidad", "5,00", "3");
    let weight = product(&runtime.store, "CANCEL-KG", "kg", "8,00", "2,500");
    let created = runtime.execute("delivery_create", json!({
        "request_key":"cancel-create","customer_name":"Ada","customer_surname":"Ejemplo",
        "customer_address":"Calle Uno","customer_phone":"600000000","delivery_date":"2026-09-26",
        "delivery_slot":"tarde","payment_method":"transferencia","lines":[
            {"product_id":unit,"quantity":"2","price_mode":"venta"},
            {"product_id":weight,"quantity":"0,375","price_mode":"venta"}
        ]
    })).unwrap();
    let delivery_id = created["id"].as_str().unwrap();
    assert_eq!(stock(&runtime.store, &unit), 1000);
    assert_eq!(stock(&runtime.store, &weight), 2125);
    let movements_before = count(&runtime.store, "stock_movements");
    let operations_before = count(&runtime.store, "operations");
    let request = json!({"delivery_id":delivery_id,"request_key":"cancel-once","reason":"  Cliente desistió  ","role":"Empleado","cancelled_by_user_id":"forged"});
    let result = runtime.execute("delivery_cancel", request.clone()).unwrap();
    assert_eq!(result["id"], delivery_id);
    assert_eq!(result["delivery_status"], "cancelado");
    assert_eq!(result["cancel_reason"], "Cliente desistió");
    assert_eq!(result["cancelled_by_user_id"], admin["id"]);
    assert!(!result["cancelled_at"].as_str().unwrap().is_empty());
    assert_eq!(runtime.execute("delivery_cancel", request).unwrap(), result);
    assert_eq!(runtime.execute("delivery_cancel", json!({"delivery_id":delivery_id,"request_key":"cancel-again","reason":"Otro motivo"})).unwrap_err().to_string(), "El envío ya está cancelado");
    assert_eq!(stock(&runtime.store, &unit), 3000);
    assert_eq!(stock(&runtime.store, &weight), 2500);
    assert_eq!(count(&runtime.store, "stock_movements"), movements_before + 2);
    assert_eq!(count(&runtime.store, "operations"), operations_before + 1);
    let c = runtime.store.conn().unwrap();
    let restored: Vec<(String, i64, String, String, String)> = c.prepare("SELECT product_id,quantity,kind,reason,reference FROM stock_movements WHERE kind='cancelacion_envio' ORDER BY rowid").unwrap()
        .query_map([], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).unwrap().map(|r| r.unwrap()).collect();
    assert_eq!(restored, vec![(unit.clone(),2000,"cancelacion_envio".into(),"Cliente desistió".into(),delivery_id.into()),(weight.clone(),375,"cancelacion_envio".into(),"Cliente desistió".into(),delivery_id.into())]);
    assert_eq!(c.query_row("SELECT delivery_status,payment_status,cancel_reason,cancelled_at,cancelled_by_user_id FROM deliveries WHERE id=?1", [delivery_id], |r| Ok((r.get::<_, String>(0)?,r.get::<_, String>(1)?,r.get::<_, String>(2)?,r.get::<_, String>(3)?,r.get::<_, String>(4)?))).unwrap(), ("cancelado".into(),"pendiente".into(),"Cliente desistió".into(),result["cancelled_at"].as_str().unwrap().into(),admin["id"].as_str().unwrap().into()));
    assert_eq!(count(&runtime.store, "delivery_lines"), 2);
    assert_eq!(count(&runtime.store, "sales"), 0);
    assert_eq!(count(&runtime.store, "returns"), 0);
    assert_eq!(count(&runtime.store, "cash_movements"), 0);
    let listed = runtime.execute("delivery_list", json!({"page":0,"page_size":10,"delivery_status":"cancelado"})).unwrap();
    assert_eq!(listed["deliveries"][0]["cancel_reason"], "Cliente desistió");
}

#[test]
fn delivery_cancel_requires_reason_and_rejects_paid_or_delivered_without_mutation() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":"clave-admin-cancel-invalid-2026"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"clave-admin-cancel-invalid-2026"})).unwrap();
    let (pending, pending_product) = payment_test_delivery(&mut runtime, "CANCEL-INVALID", "transferencia", "cancel-invalid-create");
    let before_stock = stock(&runtime.store, &pending_product);
    let before_movements = count(&runtime.store, "stock_movements");
    let before_operations = count(&runtime.store, "operations");
    for reason in ["", "   "] {
        assert!(runtime.execute("delivery_cancel", json!({"delivery_id":pending,"request_key":id(),"reason":reason})).is_err());
    }
    assert!(runtime.execute("delivery_cancel", json!({"delivery_id":pending,"request_key":id()})).is_err());
    assert_eq!(stock(&runtime.store, &pending_product), before_stock);
    assert_eq!(count(&runtime.store, "stock_movements"), before_movements);
    assert_eq!(count(&runtime.store, "operations"), before_operations);
    runtime.execute("delivery_mark_done", json!({"delivery_id":pending,"request_key":"cancel-invalid-done"})).unwrap();
    assert_eq!(runtime.execute("delivery_cancel", json!({"delivery_id":pending,"request_key":"cancel-done","reason":"No entregar"})).unwrap_err().to_string(), "No se puede cancelar un envío realizado");
    let (paid, paid_product) = payment_test_delivery(&mut runtime, "CANCEL-PAID", "transferencia", "cancel-paid-create");
    cash(&runtime.store);
    runtime.execute("delivery_confirm_payment", json!({"delivery_id":paid,"request_key":"cancel-paid-payment"})).unwrap();
    let paid_stock = stock(&runtime.store, &paid_product);
    let before = count(&runtime.store, "stock_movements");
    let sales_before = count(&runtime.store, "sales");
    assert_eq!(runtime.execute("delivery_cancel", json!({"delivery_id":paid,"request_key":"cancel-paid","reason":"Cobrado"})).unwrap_err().to_string(), "No se puede cancelar un envío cobrado");
    assert_eq!(stock(&runtime.store, &pending_product), before_stock);
    assert_eq!(stock(&runtime.store, &paid_product), paid_stock);
    assert_eq!(count(&runtime.store, "stock_movements"), before);
    assert_eq!(count(&runtime.store, "sales"), sales_before);
    assert_eq!(count(&runtime.store, "returns"), 0);
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT cancel_reason,cancelled_at,cancelled_by_user_id FROM deliveries WHERE id=?1", [&pending], |r| Ok((r.get::<_, Option<String>>(0)?,r.get::<_, Option<String>>(1)?,r.get::<_, Option<String>>(2)?))).unwrap(), (None,None,None));
}

#[test]
fn delivery_cancel_rolls_back_all_stock_when_second_reversal_fails() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":"clave-admin-cancel-rollback-2026"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"clave-admin-cancel-rollback-2026"})).unwrap();
    let first = product(&runtime.store, "CANCEL-FIRST", "unidad", "2,00", "2");
    let second = product(&runtime.store, "CANCEL-SECOND", "unidad", "3,00", "2");
    let created = runtime.execute("delivery_create", json!({
        "request_key":"cancel-rollback-create","customer_name":"Ada","customer_surname":"Ejemplo",
        "customer_address":"Calle Uno","customer_phone":"600000000","delivery_date":"2026-09-26",
        "delivery_slot":"tarde","payment_method":"transferencia","lines":[
            {"product_id":first,"quantity":"1","price_mode":"venta"},
            {"product_id":second,"quantity":"1","price_mode":"venta"}
        ]
    })).unwrap();
    let delivery_id = created["id"].as_str().unwrap();
    let before_movements = count(&runtime.store, "stock_movements");
    let before_operations = count(&runtime.store, "operations");
    runtime.store.conn().unwrap().execute_batch("CREATE TRIGGER fail_cancel_second BEFORE INSERT ON stock_movements WHEN NEW.kind='cancelacion_envio' AND NEW.product_id IN (SELECT id FROM products WHERE code='CANCEL-SECOND') BEGIN SELECT RAISE(ABORT,'test failure'); END;").unwrap();
    let request = json!({"delivery_id":delivery_id,"request_key":"cancel-rollback-once","reason":"Cliente desistió"});
    assert!(runtime.execute("delivery_cancel", request.clone()).is_err());
    assert_eq!(stock(&runtime.store, &first), 1000);
    assert_eq!(stock(&runtime.store, &second), 1000);
    assert_eq!(count(&runtime.store, "stock_movements"), before_movements);
    assert_eq!(count(&runtime.store, "operations"), before_operations);
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT delivery_status,cancel_reason,cancelled_at,cancelled_by_user_id FROM deliveries WHERE id=?1", [delivery_id], |r| Ok((r.get::<_, String>(0)?,r.get::<_, Option<String>>(1)?,r.get::<_, Option<String>>(2)?,r.get::<_, Option<String>>(3)?))).unwrap(), ("pendiente".into(),None,None,None));
    runtime.store.conn().unwrap().execute_batch("DROP TRIGGER fail_cancel_second").unwrap();
    runtime.execute("delivery_cancel", request).unwrap();
    assert_eq!(stock(&runtime.store, &first), 2000);
    assert_eq!(stock(&runtime.store, &second), 2000);
    assert_eq!(count(&runtime.store, "stock_movements"), before_movements + 2);
}

#[test]
fn delivery_cancel_employee_uses_session_and_rejects_inactive_or_missing_session() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let admin = runtime.execute("admin_bootstrap", json!({"username":"owner","password":"clave-admin-cancel-auth-2026"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"clave-admin-cancel-auth-2026"})).unwrap();
    let employee = runtime.execute("user_create_employee", json!({"username":"worker","password":"clave-employee-cancel-auth-2026"})).unwrap();
    let (delivery_id, product_id) = payment_test_delivery(&mut runtime, "CANCEL-AUTH", "transferencia", "cancel-auth-create");
    let before_stock = stock(&runtime.store, &product_id);
    runtime.execute("auth_logout", json!({})).unwrap();
    let request = json!({"delivery_id":delivery_id,"request_key":"cancel-auth-once","reason":"Sin pedido","role":"Admin","cancelled_by_user_id":admin["id"]});
    assert_eq!(runtime.execute("delivery_cancel", request.clone()).unwrap_err().to_string(), "Inicia sesión para continuar");
    assert_eq!(stock(&runtime.store, &product_id), before_stock);
    runtime.execute("auth_login", json!({"username":"worker","password":"clave-employee-cancel-auth-2026"})).unwrap();
    let result = runtime.execute("delivery_cancel", request).unwrap();
    assert_eq!(result["cancelled_by_user_id"], employee["id"]);
    assert_eq!(stock(&runtime.store, &product_id), 2000);
    let (second, second_product) = payment_test_delivery(&mut runtime, "CANCEL-INACTIVE", "transferencia", "cancel-inactive-create");
    let movements_before = count(&runtime.store, "stock_movements");
    runtime.store.conn().unwrap().execute("UPDATE users SET active=0 WHERE id=?1", [employee["id"].as_str().unwrap()]).unwrap();
    assert_eq!(runtime.execute("delivery_cancel", json!({"delivery_id":second,"request_key":"cancel-inactive","reason":"Sin pedido"})).unwrap_err().to_string(), "Inicia sesión para continuar");
    assert_eq!(stock(&runtime.store, &second_product), 1000);
    assert_eq!(count(&runtime.store, "stock_movements"), movements_before);
}

#[test]
fn delivery_cancel_migrates_v15_and_preserves_reason_through_backup() {
    let (dir, source_store) = store();
    let mut runtime = Runtime::new(source_store);
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":"clave-admin-cancel-migrate-2026"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"clave-admin-cancel-migrate-2026"})).unwrap();
    let (delivery_id, product_id) = payment_test_delivery(&mut runtime, "CANCEL-V15", "transferencia", "cancel-v15-create");
    let mut db = runtime.store.conn().unwrap();
    db.execute_batch("DROP TABLE notification_outbox; ALTER TABLE deliveries DROP COLUMN cancel_reason; ALTER TABLE products DROP COLUMN supplier_id; PRAGMA user_version=15").unwrap();
    migrate(&mut db).unwrap();
    assert_eq!(db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 20);
    assert_eq!(db.query_row("SELECT cancel_reason FROM deliveries WHERE id=?1", [&delivery_id], |r| r.get::<_, Option<String>>(0)).unwrap(), None);
    let schema_version: i64 = db.query_row("PRAGMA schema_version", [], |r| r.get(0)).unwrap();
    migrate(&mut db).unwrap();
    assert_eq!(db.query_row("PRAGMA schema_version", [], |r| r.get::<_, i64>(0)).unwrap(), schema_version);
    drop(db);
    runtime.execute("delivery_cancel", json!({"delivery_id":delivery_id,"request_key":"cancel-v15-once","reason":"Cliente desistió"})).unwrap();
    let archive = runtime.store.backup(dir.path(), false).unwrap();
    let (_target_dir, target) = store();
    target.restore(&archive, true).unwrap();
    assert_eq!(target.conn().unwrap().query_row("SELECT cancel_reason FROM deliveries WHERE id=?1", [&delivery_id], |r| r.get::<_, String>(0)).unwrap(), "Cliente desistió");
    assert_eq!(stock(&target, &product_id), 2000);
    assert_eq!(target.conn().unwrap().query_row("SELECT COUNT(*) FROM stock_movements WHERE kind='cancelacion_envio' AND reference=?1", [&delivery_id], |r| r.get::<_, i64>(0)).unwrap(), 1);
}

fn remove_receipt_schema(c: &rusqlite::Connection) {
    restore_legacy_stock_guard(c);
    c.execute_batch("DROP TRIGGER supplier_receipt_movement_insert; DROP INDEX stock_movement_receipt_line; ALTER TABLE stock_movements DROP COLUMN receipt_line_id; ALTER TABLE stock_movements DROP COLUMN receipt_id; DROP TABLE supplier_receipt_lines; DROP TABLE supplier_receipts;").unwrap();
}
fn remove_return_reversal_schema(c: &rusqlite::Connection) {
    c.execute_batch("DROP TABLE cash_compensations; DROP TABLE return_reversals; DROP TRIGGER return_no_delete; DROP TRIGGER return_line_no_delete; ALTER TABLE returns DROP COLUMN actor_user_id;").unwrap();
}

#[test]
fn admin_recovery_migration_from_v13_preserves_users_and_business_data() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let admin = runtime.execute("admin_bootstrap", json!({"username":"owner","password":"clave-admin-migracion-2026"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"clave-admin-migracion-2026"})).unwrap();
    let employee = runtime.execute("user_create_employee", json!({"username":"worker","password":"clave-empleado-migracion-2026"})).unwrap();
    let product_id = product(&runtime.store, "RECOVERY-V13", "unidad", "2,50", "3");
    let mut db = runtime.store.conn().unwrap();
    let before: Vec<(String, String, String, i64, Option<String>)> = db.prepare("SELECT id,username,password_hash,active,deleted_at FROM users ORDER BY username").unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).unwrap()
        .map(|r| r.unwrap()).collect();
    remove_delivery_schema(&db);
    db.execute_batch("ALTER TABLE users DROP COLUMN recovery_code_hash; ALTER TABLE products DROP COLUMN supplier_id; PRAGMA user_version=13").unwrap();

    migrate(&mut db).unwrap();
    assert_eq!(db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 20);
    let after: Vec<(String, String, String, i64, Option<String>, Option<String>)> = db.prepare("SELECT id,username,password_hash,active,deleted_at,recovery_code_hash FROM users ORDER BY username").unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))).unwrap()
        .map(|r| r.unwrap()).collect();
    assert_eq!(after.iter().map(|(id, username, hash, active, deleted, _)| (id.clone(), username.clone(), hash.clone(), *active, deleted.clone())).collect::<Vec<_>>(), before);
    assert!(after.iter().all(|(_, _, _, _, _, recovery_hash)| recovery_hash.is_none()));
    assert_eq!(stock(&runtime.store, &product_id), 3000);
    assert_eq!(db.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    assert!(after.iter().any(|(id, _, _, _, _, _)| id == admin["id"].as_str().unwrap()));
    assert!(after.iter().any(|(id, _, _, _, _, _)| id == employee["id"].as_str().unwrap()));
    let schema_version: i64 = db.query_row("PRAGMA schema_version", [], |r| r.get(0)).unwrap();
    migrate(&mut db).unwrap();
    assert_eq!(db.query_row("PRAGMA schema_version", [], |r| r.get::<_, i64>(0)).unwrap(), schema_version);
}

#[test]
fn admin_recovery_migration_backup_round_trip_preserves_hash() {
    let (source_dir, source) = store();
    let mut runtime = Runtime::new(source);
    let admin = runtime.execute("admin_bootstrap", json!({"username":"owner","password":"clave-admin-respaldo-2026"})).unwrap();
    let admin_id = admin["id"].as_str().unwrap();
    let hash = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    runtime.store.conn().unwrap().execute("UPDATE users SET recovery_code_hash=?1 WHERE id=?2", [hash, admin_id]).unwrap();
    let product_id = product(&runtime.store, "RECOVERY-BACKUP", "unidad", "3,00", "2");

    let archive = runtime.store.backup(source_dir.path(), false).unwrap();
    let manifest: Value = { let mut zip = zip::ZipArchive::new(fs::File::open(&archive).unwrap()).unwrap(); serde_json::from_reader(zip.by_name("manifest.json").unwrap()).unwrap() };
    assert_eq!(manifest["schema"], 17);
    let extracted = source_dir.path().join("recovery-unpacked");
    backup::unpack(&archive, &extracted).unwrap();
    assert_eq!(connect(&extracted.join("data.sqlite")).unwrap().query_row("SELECT recovery_code_hash FROM users WHERE id=?1", [admin_id], |r| r.get::<_, Option<String>>(0)).unwrap().as_deref(), Some(hash));

    let (_target_dir, target) = store();
    target.restore(&archive, true).unwrap();
    assert_eq!(target.conn().unwrap().query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 20);
    assert_eq!(target.conn().unwrap().query_row("SELECT recovery_code_hash FROM users WHERE id=?1", [admin_id], |r| r.get::<_, Option<String>>(0)).unwrap().as_deref(), Some(hash));
    assert_eq!(stock(&target, &product_id), 2000);
}

#[test]
fn admin_recovery_migration_restores_v13_backup_without_hash() {
    let (source_dir, source) = store();
    let mut runtime = Runtime::new(source);
    let admin = runtime.execute("admin_bootstrap", json!({"username":"owner","password":"clave-admin-anterior-2026"})).unwrap();
    let admin_id = admin["id"].as_str().unwrap();
    let product_id = product(&runtime.store, "RECOVERY-OLD", "unidad", "4,00", "1");
    let current_archive = runtime.store.backup(source_dir.path(), false).unwrap();
    let extracted = source_dir.path().join("v13-source");
    backup::unpack(&current_archive, &extracted).unwrap();
    let db_path = extracted.join("data.sqlite");
    let db = connect(&db_path).unwrap();
    remove_delivery_schema(&db);
    db.execute_batch("ALTER TABLE users DROP COLUMN recovery_code_hash; ALTER TABLE products DROP COLUMN supplier_id; PRAGMA user_version=13").unwrap();
    drop(db);
    let old_archive = source_dir.path().join("v13.petbackup");
    rewrite_backup_db(&current_archive, &old_archive, fs::read(db_path).unwrap(), 10);

    let (_target_dir, target) = store();
    target.restore(&old_archive, true).unwrap();
    let restored = target.conn().unwrap();
    assert_eq!(restored.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 20);
    assert_eq!(restored.query_row("SELECT recovery_code_hash FROM users WHERE id=?1", [admin_id], |r| r.get::<_, Option<String>>(0)).unwrap(), None);
    assert_eq!(stock(&target, &product_id), 1000);
}

#[test]
fn deleted_user_migration_from_v12_preserves_accounts_and_history() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":"clave-admin-migracion-2026"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"clave-admin-migracion-2026"})).unwrap();
    let employee = runtime.execute("user_create_employee", json!({"username":"worker","password":"clave-empleado-migracion-2026"})).unwrap();
    let employee_id = employee["id"].as_str().unwrap();
    let mut c = runtime.store.conn().unwrap();
    c.execute("UPDATE users SET active=0 WHERE id=?1", [employee_id]).unwrap();
    c.execute("INSERT INTO cash_sessions(id,opening,closed_at,opened_by_user_id) VALUES('historical-shift',0,CURRENT_TIMESTAMP,?1)", [employee_id]).unwrap();
    remove_delivery_schema(&c);
    c.execute_batch("ALTER TABLE users DROP COLUMN recovery_code_hash; ALTER TABLE users DROP COLUMN deleted_at; ALTER TABLE products DROP COLUMN supplier_id; PRAGMA user_version=12").unwrap();

    migrate(&mut c).unwrap();
    assert_eq!(c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 20);
    assert_eq!(c.query_row("SELECT username,active,deleted_at FROM users WHERE id=?1", [employee_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, Option<String>>(2)?))).unwrap(), ("worker".into(), 0, None));
    assert_eq!(c.query_row("SELECT opened_by_user_id FROM cash_sessions WHERE id='historical-shift'", [], |r| r.get::<_, String>(0)).unwrap(), employee_id);
    assert_eq!(c.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    let schema_version: i64 = c.query_row("PRAGMA schema_version", [], |r| r.get(0)).unwrap();
    migrate(&mut c).unwrap();
    assert_eq!(c.query_row("PRAGMA schema_version", [], |r| r.get::<_, i64>(0)).unwrap(), schema_version);
}

#[test]
fn deleted_user_migration_backup_round_trip_and_v12_restore() {
    let (source_dir, source_store) = store();
    let mut runtime = Runtime::new(source_store);
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":"clave-admin-respaldo-2026"})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":"clave-admin-respaldo-2026"})).unwrap();
    let employee = runtime.execute("user_create_employee", json!({"username":"worker","password":"clave-empleado-respaldo-2026"})).unwrap();
    let employee_id = employee["id"].as_str().unwrap();
    runtime.store.conn().unwrap().execute("UPDATE users SET active=0,deleted_at='2026-09-24 10:00:00' WHERE id=?1", [employee_id]).unwrap();

    let archive = runtime.store.backup(source_dir.path(), false).unwrap();
    let manifest: Value = { let mut zip = zip::ZipArchive::new(fs::File::open(&archive).unwrap()).unwrap(); serde_json::from_reader(zip.by_name("manifest.json").unwrap()).unwrap() };
    assert_eq!(manifest["schema"], 17);
    let extracted = source_dir.path().join("v13-unpacked");
    backup::unpack(&archive, &extracted).unwrap();
    let (_target_dir, target) = store();
    target.restore(&archive, true).unwrap();
    let restored = target.conn().unwrap();
    assert_eq!(restored.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 20);
    assert_eq!(restored.query_row("SELECT active,deleted_at FROM users WHERE id=?1", [employee_id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?))).unwrap(), (0, Some("2026-09-24 10:00:00".into())));
    assert_eq!(restored.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get::<_, i64>(0)).unwrap(), 0);

    let v12_db_path = extracted.join("data.sqlite");
    let v12_db = connect(&v12_db_path).unwrap();
    remove_delivery_schema(&v12_db);
    v12_db.execute_batch("ALTER TABLE users DROP COLUMN recovery_code_hash; ALTER TABLE users DROP COLUMN deleted_at; ALTER TABLE products DROP COLUMN supplier_id; PRAGMA user_version=12").unwrap();
    drop(v12_db);
    let v12_archive = source_dir.path().join("v12.petbackup");
    rewrite_backup_db(&archive, &v12_archive, fs::read(v12_db_path).unwrap(), 9);
    let (_legacy_dir, legacy_target) = store();
    legacy_target.restore(&v12_archive, true).unwrap();
    let legacy = legacy_target.conn().unwrap();
    assert_eq!(legacy.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 20);
    assert_eq!(legacy.query_row("SELECT active,deleted_at FROM users WHERE id=?1", [employee_id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?))).unwrap(), (0, None));
    assert_eq!(legacy.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
}
#[test]
fn auth_backup_new_format_preserves_accounts_and_closes_previous_session() {
    let (source_dir, source_store) = store();
    let mut source = Runtime::new(source_store);
    let source_password = "clave-admin-origen-2026";
    let employee_password = "clave-empleado-origen-2026";
    source.execute("admin_bootstrap", json!({"username":"source_admin","password":source_password})).unwrap();
    source.execute("auth_login", json!({"username":"source_admin","password":source_password})).unwrap();
    source.execute("user_create_employee", json!({"username":"source_worker","password":employee_password})).unwrap();
    let source_product = product(&source.store, "SOURCE", "unidad", "2,50", "4");
    let original_hashes: Vec<(String, String)> = {
        let c = source.store.conn().unwrap();
        let mut q = c.prepare("SELECT username,password_hash FROM users ORDER BY username").unwrap();
        q.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(|row| row.unwrap()).collect()
    };
    let archive = source.store.backup(source_dir.path(), false).unwrap();
    let mut zip = zip::ZipArchive::new(fs::File::open(&archive).unwrap()).unwrap();
    let manifest: Value = serde_json::from_reader(zip.by_name("manifest.json").unwrap()).unwrap();
    assert_eq!(manifest["schema"], 17);
    let prior_format = source_dir.path().join("prior-with-users.petbackup");
    rewrite_archive(&archive, &prior_format, |name, bytes| {
        if name == "manifest.json" {
            let mut manifest: Value = serde_json::from_slice(&bytes).unwrap();
            manifest["schema"] = json!(2);
            serde_json::to_vec(&manifest).unwrap()
        } else {
            bytes
        }
    });
    let prior_extract = source_dir.path().join("prior-with-users");
    backup::unpack(&prior_format, &prior_extract).unwrap();
    assert_eq!(connect(&prior_extract.join("data.sqlite")).unwrap().query_row("SELECT COUNT(*) FROM users", [], |r| r.get::<_, i64>(0)).unwrap(), 2);

    let (target_dir, target_store) = store();
    let mut target = Runtime::new(target_store);
    let target_password = "clave-admin-destino-2026";
    target.execute("admin_bootstrap", json!({"username":"target_admin","password":target_password})).unwrap();
    assert!(target.execute("restore", json!({"path":archive,"confirmed":true})).is_err());
    target.execute("auth_login", json!({"username":"target_admin","password":target_password})).unwrap();
    let target_product = product(&target.store, "TARGET", "unidad", "1,00", "2");
    let result = target.execute("restore", json!({"path":archive,"confirmed":true})).unwrap();
    assert!(target.execute("snapshot", json!({})).is_err());
    assert_eq!(target.execute("auth_status", json!({})).unwrap()["authenticated"], false);
    assert_eq!(target.execute("auth_status", json!({})).unwrap()["needs_bootstrap"], false);
    assert_eq!(stock(&target.store, &source_product), 4000);
    assert_eq!(count(&target.store, "products"), 1);
    let restored_hashes: Vec<(String, String)> = {
        let c = target.store.conn().unwrap();
        let mut q = c.prepare("SELECT username,password_hash FROM users ORDER BY username").unwrap();
        q.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(|row| row.unwrap()).collect()
    };
    assert_eq!(restored_hashes, original_hashes);
    assert!(target.execute("auth_login", json!({"username":"target_admin","password":target_password})).is_err());
    assert_eq!(target.execute("auth_login", json!({"username":"source_admin","password":source_password})).unwrap()["user"]["role"], "Admin");
    target.execute("auth_logout", json!({})).unwrap();
    assert_eq!(target.execute("auth_login", json!({"username":"source_worker","password":employee_password})).unwrap()["user"]["role"], "Empleado");
    assert!(target.execute("restore", json!({"path":result["safety_backup"],"confirmed":true})).is_err());

    let safety = Path::new(result["safety_backup"].as_str().unwrap());
    assert!(safety.is_file());
    let safety_extract = target_dir.path().join("safety-extract");
    backup::unpack(safety, &safety_extract).unwrap();
    let safety_db = connect(&safety_extract.join("data.sqlite")).unwrap();
    assert_eq!(safety_db.query_row("SELECT username FROM users", [], |r| r.get::<_, String>(0)).unwrap(), "target_admin");
    assert_eq!(safety_db.query_row("SELECT stock FROM products WHERE id=?1", [&target_product], |r| r.get::<_, i64>(0)).unwrap(), 2000);
}
#[test]
fn auth_backup_legacy_without_users_migrates_data_and_requires_bootstrap() {
    let (dir, store) = store();
    let mut runtime = Runtime::new(store);
    let former_password = "clave-admin-anterior-2026";
    runtime.execute("admin_bootstrap", json!({"username":"former_admin","password":former_password})).unwrap();
    runtime.execute("auth_login", json!({"username":"former_admin","password":former_password})).unwrap();
    let product_id = product(&runtime.store, "LEGACY", "unidad", "3,00", "3");
    cash(&runtime.store);
    sold(&runtime.store, &product_id, "1");
    let current_archive = runtime.store.backup(dir.path(), false).unwrap();
    let extracted = dir.path().join("legacy-source");
    backup::unpack(&current_archive, &extracted).unwrap();
    let legacy_db_path = extracted.join("data.sqlite");
    let db = connect(&legacy_db_path).unwrap();
    remove_return_reversal_schema(&db);
    remove_receipt_schema(&db);
    remove_delivery_schema(&db);
    db.execute_batch("ALTER TABLE cash_sessions DROP COLUMN opened_by_user_id; ALTER TABLE cash_sessions DROP COLUMN closed_by_user_id; ALTER TABLE cash_movements DROP COLUMN actor_user_id; DROP TABLE users; ALTER TABLE products DROP COLUMN stock_minimum; ALTER TABLE products DROP COLUMN supplier_id; PRAGMA user_version=5").unwrap();
    drop(db);
    let legacy_archive = dir.path().join("legacy.petbackup");
    rewrite_backup_db(&current_archive, &legacy_archive, fs::read(&legacy_db_path).unwrap(), 2);

    let result = runtime.execute("restore", json!({"path":legacy_archive,"confirmed":true})).unwrap();
    assert!(runtime.execute("snapshot", json!({})).is_err());
    let status = runtime.execute("auth_status", json!({})).unwrap();
    assert_eq!(status["authenticated"], false);
    assert_eq!(status["needs_bootstrap"], true);
    assert_eq!(runtime.store.conn().unwrap().query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 20);
    assert_eq!(count(&runtime.store, "users"), 0);
    assert_eq!(stock(&runtime.store, &product_id), 2000);
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT stock_minimum FROM products WHERE id=?1", [&product_id], |r| r.get::<_, Option<i64>>(0)).unwrap(), None);
    assert_eq!(count(&runtime.store, "sales"), 1);
    assert!(runtime.execute("auth_login", json!({"username":"former_admin","password":former_password})).is_err());

    let safety_extract = dir.path().join("legacy-safety");
    backup::unpack(Path::new(result["safety_backup"].as_str().unwrap()), &safety_extract).unwrap();
    assert_eq!(connect(&safety_extract.join("data.sqlite")).unwrap().query_row("SELECT username FROM users", [], |r| r.get::<_, String>(0)).unwrap(), "former_admin");

    let new_password = "clave-admin-nuevo-2026";
    runtime.execute("admin_bootstrap", json!({"username":"new_admin","password":new_password})).unwrap();
    assert_eq!(runtime.execute("auth_login", json!({"username":"new_admin","password":new_password})).unwrap()["user"]["role"], "Admin");
    assert_eq!(count(&runtime.store, "users"), 1);
    assert_eq!(count(&runtime.store, "sales"), 1);
}
#[test]
fn auth_backup_rejects_missing_users_in_new_format_without_switching_data() {
    let (dir, store) = store();
    let mut runtime = Runtime::new(store);
    let password = "clave-admin-actual-2026";
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":password})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":password})).unwrap();
    let good = runtime.store.backup(dir.path(), false).unwrap();
    let extracted = dir.path().join("bad-source");
    backup::unpack(&good, &extracted).unwrap();
    let db_path = extracted.join("data.sqlite");
    let db = connect(&db_path).unwrap();
    db.execute_batch("DROP TABLE users").unwrap();
    drop(db);
    let bad = dir.path().join("bad-users.petbackup");
    rewrite_backup_db(&good, &bad, fs::read(db_path).unwrap(), 3);
    let active = runtime.store.active().unwrap();
    assert!(runtime.execute("restore", json!({"path":bad,"confirmed":true})).is_err());
    assert_eq!(runtime.store.active().unwrap(), active);
    assert_eq!(runtime.execute("auth_status", json!({})).unwrap()["authenticated"], true);
}
#[test]
fn audit_restore_rejects_accounts_without_an_active_admin() {
    let (dir, store) = store();
    let mut runtime = Runtime::new(store);
    let password = "clave-admin-actual-2026";
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":password})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":password})).unwrap();
    runtime.execute("user_create_employee", json!({"username":"worker","password":"clave-empleado-actual-2026"})).unwrap();
    let good = runtime.store.backup(dir.path(), false).unwrap();
    let extracted = dir.path().join("no-admin-source");
    backup::unpack(&good, &extracted).unwrap();
    let db_path = extracted.join("data.sqlite");
    let db = connect(&db_path).unwrap();
    db.execute("UPDATE users SET role='Empleado' WHERE role='Admin'", []).unwrap();
    drop(db);
    let bad = dir.path().join("no-admin.petbackup");
    rewrite_backup_db(&good, &bad, fs::read(db_path).unwrap(), 3);
    let original = runtime.store.active().unwrap();

    assert!(runtime.execute("restore", json!({"path":bad,"confirmed":true})).is_err());
    assert_eq!(runtime.store.active().unwrap(), original);
    assert_eq!(runtime.execute("auth_status", json!({})).unwrap()["authenticated"], true);
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT COUNT(*) FROM users WHERE role='Admin' AND active=1", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
}
#[test]
fn corrupt_and_future_backups_leave_active_data_unchanged() {
    let (d, s) = store();
    let p = product(&s, "A", "unidad", "1", "5");
    let original = s.active().unwrap();
    let good = s.backup(d.path(), false).unwrap();
    let corrupt = d.path().join("corrupt.petbackup");
    rewrite_archive(&good, &corrupt, |n, b| {
        if n == "config.json" {
            b"{}".to_vec()
        } else {
            b
        }
    });
    assert!(s.restore(&corrupt, true).is_err());
    assert_eq!(s.active().unwrap(), original);
    assert_eq!(stock(&s, &p), 5000);
    let future = d.path().join("future.petbackup");
    rewrite_archive(&good, &future, |n, b| {
        if n == "manifest.json" {
            let mut v: Value = serde_json::from_slice(&b).unwrap();
            v["version"] = json!(999);
            serde_json::to_vec(&v).unwrap()
        } else {
            b
        }
    });
    assert!(s.restore(&future, true).is_err());
    assert_eq!(s.active().unwrap(), original);
    fs::write(&corrupt, b"not zip").unwrap();
    assert!(s.restore(&corrupt, true).is_err());
    assert_eq!(stock(&s, &p), 5000);
}
#[test]
fn automatic_backup_reports_unavailable_destination_and_retries() {
    let (d, s) = store();
    let dest = d.path().join("external");
    s.set_device("backup_destination", dest.to_str().unwrap())
        .unwrap();
    s.automatic_backup().unwrap();
    assert!(!s.device("backup_error").unwrap().unwrap().is_empty());
    assert!(s.device("last_backup").unwrap().is_none());
    fs::create_dir(&dest).unwrap();
    s.automatic_backup().unwrap();
    assert!(s.device("last_backup").unwrap().is_some());
    assert_eq!(s.device("backup_error").unwrap().unwrap(), "");
    s.automatic_backup().unwrap();
    assert_eq!(fs::read_dir(dest).unwrap().count(), 1);
}
#[test]
fn migration_from_v1_preserves_existing_rows() {
    let d = tempfile::tempdir().unwrap();
    let mut c = connect(&d.path().join("old.sqlite")).unwrap();
    c.execute_batch(include_str!("../migrations/001_initial.sql"))
        .unwrap();
    c.execute("INSERT INTO products(id,code,name,category,price,cost,unit) VALUES('old','OLD','Anterior','',123,10,'unidad')",[]).unwrap();
    migrate(&mut c).unwrap();
    assert_eq!(
        c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        20
    );
    assert_eq!(
        c.query_row("SELECT price FROM products", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        123
    );
    migrate(&mut c).unwrap();
    c.execute_batch("PRAGMA user_version=999").unwrap();
    assert!(migrate(&mut c).is_err());
}

#[test]
fn users_migration_from_v5_preserves_data_and_runs_once() {
    let d = tempfile::tempdir().unwrap();
    let mut c = connect(&d.path().join("v5.sqlite")).unwrap();
    c.execute_batch(include_str!("../migrations/001_initial.sql"))
        .unwrap();
    c.execute_batch(include_str!("../migrations/002_history_guards.sql"))
        .unwrap();
    c.execute_batch(include_str!("../migrations/003_product_prices.sql"))
        .unwrap();
    c.execute_batch("PRAGMA foreign_keys=OFF").unwrap();
    c.execute_batch(include_str!("../migrations/004_sale_payment_price_modes.sql"))
        .unwrap();
    c.execute_batch("PRAGMA foreign_keys=ON").unwrap();
    c.execute_batch(include_str!("../migrations/005_cash_business_shifts.sql"))
        .unwrap();
    c.execute("INSERT INTO products(id,code,name,category,price,cost,unit,stock) VALUES('legacy-product','OLD','Anterior','Prueba',1250,725,'unidad',0)", []).unwrap();
    c.execute("INSERT INTO cash_sessions(id,opening) VALUES('legacy-cash',0)", [])
        .unwrap();
    c.execute("INSERT INTO sales(id,request_key,total,payment,session_id) VALUES('legacy-sale','legacy-request',1250,'efectivo','legacy-cash')", []).unwrap();

    migrate(&mut c).unwrap();
    assert_eq!(c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 20);
    assert_eq!(c.query_row("SELECT COUNT(*) FROM users", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    assert_eq!(c.query_row("SELECT price FROM products WHERE id='legacy-product'", [], |r| r.get::<_, i64>(0)).unwrap(), 1250);
    assert_eq!(c.query_row("SELECT total FROM sales WHERE id='legacy-sale'", [], |r| r.get::<_, i64>(0)).unwrap(), 1250);

    let user_id = id();
    c.execute("INSERT INTO users(id,username,role,password_hash) VALUES(?1,?2,?3,?4)", [user_id.as_str(), "empleado", "Empleado", "$argon2id$fixture-no-credential"]).unwrap();
    assert_eq!(c.query_row("SELECT role,active FROM users WHERE id=?1", [&user_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))).unwrap(), ("Empleado".to_string(), 1));
    assert!(c.execute("INSERT INTO users(id,username,role,password_hash) VALUES(?1,?2,?3,?4)", [id().as_str(), "EMPLEADO", "Empleado", "$argon2id$fixture-no-credential"]).is_err());
    assert!(c.execute("INSERT INTO users(id,username,role,password_hash) VALUES(?1,?2,?3,?4)", [id().as_str(), "otro", "Supervisor", "$argon2id$fixture-no-credential"]).is_err());
    assert!(c.execute("INSERT INTO users(id,username,role,password_hash,active) VALUES(?1,?2,?3,?4,?5)", rusqlite::params![id(), "otro", "Admin", "$argon2id$fixture-no-credential", 2]).is_err());
    let schema_version: i64 = c.query_row("PRAGMA schema_version", [], |r| r.get(0)).unwrap();

    migrate(&mut c).unwrap();
    assert_eq!(c.query_row("PRAGMA schema_version", [], |r| r.get::<_, i64>(0)).unwrap(), schema_version);
    assert_eq!(c.query_row("SELECT COUNT(*) FROM users", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    assert_eq!(c.query_row("SELECT COUNT(*) FROM products", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    assert_eq!(c.query_row("SELECT COUNT(*) FROM sales", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
}
#[test]
fn stock_minimum_migration_from_v6_preserves_existing_products() {
    let d = tempfile::tempdir().unwrap();
    let mut c = connect(&d.path().join("v6.sqlite")).unwrap();
    c.execute_batch(include_str!("../migrations/001_initial.sql")).unwrap();
    c.execute_batch(include_str!("../migrations/002_history_guards.sql")).unwrap();
    c.execute_batch(include_str!("../migrations/003_product_prices.sql")).unwrap();
    c.execute_batch(include_str!("../migrations/004_sale_payment_price_modes.sql")).unwrap();
    c.execute_batch(include_str!("../migrations/005_cash_business_shifts.sql")).unwrap();
    c.execute_batch(include_str!("../migrations/006_users.sql")).unwrap();
    c.execute("INSERT INTO products(id,code,name,category,price,cost,unit,stock) VALUES('legacy-stock','LEGACY','Anterior','Prueba',1250,725,'kg',1250)", []).unwrap();
    migrate(&mut c).unwrap();
    assert_eq!(c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 20);
    assert_eq!(c.query_row("SELECT code,name,stock,stock_minimum FROM products WHERE id='legacy-stock'", [], |r| Ok((r.get::<_, String>(0)?,r.get::<_, String>(1)?,r.get::<_, i64>(2)?,r.get::<_, Option<i64>>(3)?))).unwrap(), ("LEGACY".into(),"Anterior".into(),1250,None));
    assert!(c.execute("UPDATE products SET stock_minimum=-1 WHERE id='legacy-stock'", []).is_err());
    c.execute("UPDATE products SET stock_minimum=750 WHERE id='legacy-stock'", []).unwrap();
    assert_eq!(c.query_row("SELECT stock_minimum FROM products WHERE id='legacy-stock'", [], |r| r.get::<_, Option<i64>>(0)).unwrap(), Some(750));
    let schema_version: i64 = c.query_row("PRAGMA schema_version", [], |r| r.get(0)).unwrap();
    migrate(&mut c).unwrap();
    assert_eq!(c.query_row("PRAGMA schema_version", [], |r| r.get::<_, i64>(0)).unwrap(), schema_version);
}

#[test]
fn cash_actor_migration_preserves_v7_history_and_fresh_install() {
    let fresh = store();
    assert_eq!(fresh.1.conn().unwrap().query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 20);

    let dir = tempfile::tempdir().unwrap();
    let mut c = connect(&dir.path().join("v7.sqlite")).unwrap();
    for migration in [
        include_str!("../migrations/001_initial.sql"),
        include_str!("../migrations/002_history_guards.sql"),
        include_str!("../migrations/003_product_prices.sql"),
        include_str!("../migrations/004_sale_payment_price_modes.sql"),
        include_str!("../migrations/005_cash_business_shifts.sql"),
        include_str!("../migrations/006_users.sql"),
        include_str!("../migrations/007_product_stock_minimum.sql"),
    ] {
        c.execute_batch(migration).unwrap();
    }
    c.execute("INSERT INTO cash_sessions(id,opening,closed_at,expected,counted) VALUES('old-session',100,'2026-09-23 10:00:00',125,125)", []).unwrap();
    c.execute("INSERT INTO cash_movements(id,session_id,amount,kind,reason,reference) VALUES('old-movement','old-session',25,'entrada','Histórico','old')", []).unwrap();
    migrate(&mut c).unwrap();
    assert_eq!(c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 20);
    assert_eq!(c.query_row("SELECT opening,expected,counted,opened_by_user_id,closed_by_user_id FROM cash_sessions WHERE id='old-session'", [], |r| Ok((r.get::<_, i64>(0)?,r.get::<_, i64>(1)?,r.get::<_, i64>(2)?,r.get::<_, Option<String>>(3)?,r.get::<_, Option<String>>(4)?))).unwrap(), (100,125,125,None,None));
    assert_eq!(c.query_row("SELECT amount,actor_user_id FROM cash_movements WHERE id='old-movement'", [], |r| Ok((r.get::<_, i64>(0)?,r.get::<_, Option<String>>(1)?))).unwrap(), (25,None));
    let schema_version: i64 = c.query_row("PRAGMA schema_version", [], |r| r.get(0)).unwrap();
    migrate(&mut c).unwrap();
    assert_eq!(c.query_row("PRAGMA schema_version", [], |r| r.get::<_, i64>(0)).unwrap(), schema_version);
}

#[test]
fn supplier_receipt_migration_preserves_v8_suppliers_and_stock_history() {
    let (_fresh_dir, fresh) = store();
    assert_eq!(fresh.conn().unwrap().query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 20);

    let dir = tempfile::tempdir().unwrap();
    let mut c = connect(&dir.path().join("v8.sqlite")).unwrap();
    for migration in [
        include_str!("../migrations/001_initial.sql"),
        include_str!("../migrations/002_history_guards.sql"),
        include_str!("../migrations/003_product_prices.sql"),
        include_str!("../migrations/004_sale_payment_price_modes.sql"),
        include_str!("../migrations/005_cash_business_shifts.sql"),
        include_str!("../migrations/006_users.sql"),
        include_str!("../migrations/007_product_stock_minimum.sql"),
        include_str!("../migrations/008_cash_actors.sql"),
    ] {
        c.execute_batch(migration).unwrap();
    }
    c.execute("INSERT INTO suppliers(id,name,phone,email,notes) VALUES('supplier-old','Proveedor anterior','','','')", []).unwrap();
    c.execute("INSERT INTO products(id,code,name,category,price,cost,unit,stock) VALUES('product-old','OLD','Producto anterior','',100,50,'unidad',1000)", []).unwrap();
    c.execute("INSERT INTO stock_movements(id,product_id,quantity,kind,reason,reference) VALUES('movement-old','product-old',1000,'entrada','Histórico','old')", []).unwrap();
    migrate(&mut c).unwrap();
    assert_eq!(c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 20);
    assert_eq!(c.query_row("SELECT name FROM suppliers WHERE id='supplier-old'", [], |r| r.get::<_, String>(0)).unwrap(), "Proveedor anterior");
    assert_eq!(c.query_row("SELECT quantity,receipt_id,receipt_line_id FROM stock_movements WHERE id='movement-old'", [], |r| Ok((r.get::<_, i64>(0)?,r.get::<_, Option<String>>(1)?,r.get::<_, Option<String>>(2)?))).unwrap(), (1000,None,None));
    assert_eq!(c.query_row("SELECT stock FROM products WHERE id='product-old'", [], |r| r.get::<_, i64>(0)).unwrap(), 1000);
    assert_eq!(c.query_row("SELECT COUNT(*) FROM supplier_receipts", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    let schema_version: i64 = c.query_row("PRAGMA schema_version", [], |r| r.get(0)).unwrap();
    migrate(&mut c).unwrap();
    assert_eq!(c.query_row("PRAGMA schema_version", [], |r| r.get::<_, i64>(0)).unwrap(), schema_version);
}

#[test]
fn supplier_reference_migration_preserves_v9_receipts() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = connect(&dir.path().join("v9.sqlite")).unwrap();
    for migration in [
        include_str!("../migrations/001_initial.sql"),
        include_str!("../migrations/002_history_guards.sql"),
        include_str!("../migrations/003_product_prices.sql"),
        include_str!("../migrations/004_sale_payment_price_modes.sql"),
        include_str!("../migrations/005_cash_business_shifts.sql"),
        include_str!("../migrations/006_users.sql"),
        include_str!("../migrations/007_product_stock_minimum.sql"),
        include_str!("../migrations/008_cash_actors.sql"),
        include_str!("../migrations/009_supplier_receipts.sql"),
    ] {
        c.execute_batch(migration).unwrap();
    }
    c.execute("INSERT INTO suppliers(id,name,phone,email,notes) VALUES('old-supplier','Anterior','','','')", []).unwrap();
    c.execute("INSERT INTO supplier_receipts(id,request_key,supplier_id) VALUES('old-receipt','old-key','old-supplier')", []).unwrap();
    migrate(&mut c).unwrap();
    assert_eq!(c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 20);
    assert_eq!(c.query_row("SELECT supplier_id,reference FROM supplier_receipts WHERE id='old-receipt'", [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))).unwrap(), ("old-supplier".into(), None));
    let schema_version: i64 = c.query_row("PRAGMA schema_version", [], |r| r.get(0)).unwrap();
    migrate(&mut c).unwrap();
    assert_eq!(c.query_row("PRAGMA schema_version", [], |r| r.get::<_, i64>(0)).unwrap(), schema_version);
}

#[test]
fn return_reversal_migration_preserves_v10_history_and_fresh_schema() {
    let (_fresh_dir, fresh) = store();
    assert_eq!(fresh.conn().unwrap().query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 20);
    assert_eq!(count(&fresh, "return_reversals"), 0);
    assert_eq!(count(&fresh, "cash_compensations"), 0);

    let dir = tempfile::tempdir().unwrap();
    let mut c = connect(&dir.path().join("v10.sqlite")).unwrap();
    for migration in [
        include_str!("../migrations/001_initial.sql"),
        include_str!("../migrations/002_history_guards.sql"),
        include_str!("../migrations/003_product_prices.sql"),
        include_str!("../migrations/004_sale_payment_price_modes.sql"),
        include_str!("../migrations/005_cash_business_shifts.sql"),
        include_str!("../migrations/006_users.sql"),
        include_str!("../migrations/007_product_stock_minimum.sql"),
        include_str!("../migrations/008_cash_actors.sql"),
        include_str!("../migrations/009_supplier_receipts.sql"),
        include_str!("../migrations/010_supplier_receipt_reference.sql"),
    ] { c.execute_batch(migration).unwrap(); }
    c.execute_batch("INSERT INTO products(id,code,name,category,price,cost,unit,stock) VALUES('old-product','OLD','Anterior','',100,50,'unidad',0); INSERT INTO cash_sessions(id,opening,closed_at,expected,counted) VALUES('old-cash',0,'2026-09-23 12:00:00',0,0); INSERT INTO sales(id,request_key,total,payment,session_id) VALUES('old-sale','old-sale-key',100,'efectivo','old-cash'); INSERT INTO sale_lines(id,sale_id,product_id,description,code,price,quantity,total) VALUES('old-sale-line','old-sale','old-product','Anterior','OLD',100,1000,100); INSERT INTO returns(id,request_key,sale_id,reason,total) VALUES('old-return','old-return-key','old-sale','Histórica',100); INSERT INTO return_lines(id,return_id,sale_line_id,quantity,total) VALUES('old-return-line','old-return','old-sale-line',1000,100);").unwrap();
    migrate(&mut c).unwrap();
    assert_eq!(c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 20);
    assert_eq!(c.query_row("SELECT sale_id,reason,total,actor_user_id FROM returns WHERE id='old-return'", [], |r| Ok((r.get::<_, String>(0)?,r.get::<_, String>(1)?,r.get::<_, i64>(2)?,r.get::<_, Option<String>>(3)?))).unwrap(), ("old-sale".into(),"Histórica".into(),100,None));
    assert_eq!(c.query_row("SELECT COUNT(*) FROM return_lines WHERE id='old-return-line'", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    assert_eq!(c.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    let schema_version: i64 = c.query_row("PRAGMA schema_version", [], |r| r.get(0)).unwrap();
    migrate(&mut c).unwrap();
    assert_eq!(c.query_row("PRAGMA schema_version", [], |r| r.get::<_, i64>(0)).unwrap(), schema_version);
}

#[test]
fn return_actor_reversal_and_post_close_compensations_survive_backup() {
    let (dir, source_store) = store();
    let mut runtime = Runtime::new(source_store);
    let password = "clave-admin-devoluciones-2026";
    let admin = runtime.execute("admin_bootstrap", json!({"username":"owner","password":password})).unwrap();
    let actor = admin["id"].as_str().unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":password})).unwrap();
    let product_id = product(&runtime.store, "RETURN-COMP", "unidad", "2,00", "2");
    let session = runtime.execute("cash_open", json!({"request_key":"comp-open","amount":"10,00","business_date":"2026-09-24","shift":"manana"})).unwrap();
    let session_id = session["id"].as_str().unwrap();
    let sale = runtime.execute("sale", json!({"request_key":"comp-sale","payment":"efectivo","lines":[{"product_id":product_id,"quantity":"1","price_mode":"efectivo"}]})).unwrap();
    let sale_line_id: String = runtime.store.conn().unwrap().query_row("SELECT id FROM sale_lines WHERE sale_id=?1", [sale["id"].as_str().unwrap()], |r| r.get(0)).unwrap();
    let returned = runtime.execute("return", json!({"request_key":"comp-return","sale_id":sale["id"],"reason":"Producto devuelto","lines":[{"line_id":sale_line_id,"quantity":"1"}]})).unwrap();
    let return_id = returned["id"].as_str().unwrap();
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT actor_user_id FROM returns WHERE id=?1", [return_id], |r| r.get::<_, String>(0)).unwrap(), actor);
    runtime.execute("cash_close", json!({"request_key":"comp-close","business_date":"2026-09-24","shift":"manana","amount":"10,00"})).unwrap();
    let before: (i64,i64,i64) = runtime.store.conn().unwrap().query_row("SELECT opening,expected,counted FROM cash_sessions WHERE id=?1", [session_id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
    let reversal_id = id();
    let c = runtime.store.conn().unwrap();
    c.execute("INSERT INTO return_reversals(id,request_key,return_id,actor_user_id,reason) VALUES(?1,'comp-reversal',?2,?3,'Corrección')", rusqlite::params![reversal_id,return_id,actor]).unwrap();
    let refund = returned["total"].as_i64().unwrap();
    c.execute("INSERT INTO cash_compensations(id,session_id,return_id,actor_user_id,amount,reason) VALUES(?1,?2,?3,?4,?5,'Ajuste posterior')", rusqlite::params![id(),session_id,return_id,actor,-refund]).unwrap();
    c.execute("INSERT INTO cash_compensations(id,session_id,reversal_id,actor_user_id,amount,reason) VALUES(?1,?2,?3,?4,?5,'Reversión posterior')", rusqlite::params![id(),session_id,reversal_id,actor,refund]).unwrap();
    assert!(c.execute("INSERT INTO return_reversals(id,request_key,return_id,actor_user_id,reason) VALUES(?1,'bad-return','missing-return',?2,'Inválida')", rusqlite::params![id(),actor]).is_err());
    assert!(c.execute("INSERT INTO cash_compensations(id,session_id,return_id,actor_user_id,amount,reason) VALUES(?1,'missing-session',?2,?3,?4,'Caja inexistente')", rusqlite::params![id(),return_id,actor,-refund]).is_err());
    assert!(c.execute("INSERT INTO cash_compensations(id,session_id,return_id,actor_user_id,amount,reason) VALUES(?1,?2,?3,?4,?5,'Duplicada')", rusqlite::params![id(),session_id,return_id,actor,-refund]).is_err());
    assert!(c.execute("INSERT INTO cash_compensations(id,session_id,reversal_id,actor_user_id,amount,reason) VALUES(?1,?2,?3,?4,?5,'Signo inválido')", rusqlite::params![id(),session_id,reversal_id,actor,-refund]).is_err());
    assert!(c.execute("DELETE FROM returns WHERE id=?1", [return_id]).is_err());
    assert!(c.execute("DELETE FROM return_reversals WHERE id=?1", [&reversal_id]).is_err());
    assert_eq!(c.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    assert_eq!(c.query_row("SELECT opening,expected,counted FROM cash_sessions WHERE id=?1", [session_id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap(), before);
    drop(c);

    let archive = runtime.store.backup(dir.path(), false).unwrap();
    let manifest: Value = { let mut zip = zip::ZipArchive::new(fs::File::open(&archive).unwrap()).unwrap(); serde_json::from_reader(zip.by_name("manifest.json").unwrap()).unwrap() };
    assert_eq!(manifest["schema"], 17);
    let (_target_dir, target) = store();
    target.restore(&archive, true).unwrap();
    let restored = target.conn().unwrap();
    assert_eq!(restored.query_row("SELECT actor_user_id FROM returns WHERE id=?1", [return_id], |r| r.get::<_, String>(0)).unwrap(), actor);
    assert_eq!(restored.query_row("SELECT return_id,actor_user_id FROM return_reversals WHERE id=?1", [&reversal_id], |r| Ok((r.get::<_, String>(0)?,r.get::<_, String>(1)?))).unwrap(), (return_id.into(),actor.into()));
    assert_eq!(restored.query_row("SELECT COUNT(*),SUM(amount) FROM cash_compensations WHERE session_id=?1", [session_id], |r| Ok((r.get::<_, i64>(0)?,r.get::<_, i64>(1)?))).unwrap(), (2,0));
    assert_eq!(restored.query_row("SELECT opening,expected,counted FROM cash_sessions WHERE id=?1", [session_id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap(), before);
    assert_eq!(restored.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
}

#[test]
fn supplier_receipt_links_are_atomic_role_checked_and_restored() {
    let (dir, source_store) = store();
    let mut runtime = Runtime::new(source_store);
    let admin_password = "clave-admin-recepcion-2026";
    let employee_password = "clave-empleado-recepcion-2026";
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":admin_password})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":admin_password})).unwrap();
    let supplier = runtime.execute("supplier_save", json!({"request_key":"receipt-supplier","name":"Proveedor de prueba","phone":"","email":"","notes":""})).unwrap();
    let supplier_id = supplier["id"].as_str().unwrap();
    let unit_product = product(&runtime.store, "RECEIPT-UNIT", "unidad", "2,00", "0");
    let kg_product = product(&runtime.store, "RECEIPT-KG", "kg", "3,00", "0");
    let request = json!({"request_key":"receipt-1","supplier_id":supplier_id,"reference":" Factura 123 ","lines":[{"product_id":unit_product,"quantity":"2"},{"product_id":kg_product,"quantity":"1,250"}]});
    let receipt = runtime.execute("supplier_receive", request.clone()).unwrap();
    let receipt_id = receipt["id"].as_str().unwrap();
    assert_eq!(receipt["lines"], 2);
    assert_eq!(stock(&runtime.store, &unit_product), 2000);
    assert_eq!(stock(&runtime.store, &kg_product), 1250);
    let check_links = |s: &Store| {
        let c = s.conn().unwrap();
        assert_eq!(c.query_row("SELECT supplier_id,reference FROM supplier_receipts WHERE id=?1", [receipt_id], |r| Ok((r.get::<_, String>(0)?,r.get::<_, Option<String>>(1)?))).unwrap(), (supplier_id.to_owned(),Some("Factura 123".into())));
        let links: Vec<(String,i64,String,i64,String)> = c.prepare("SELECT l.product_id,l.quantity,m.product_id,m.quantity,m.receipt_id FROM supplier_receipt_lines l JOIN stock_movements m ON m.receipt_line_id=l.id WHERE l.receipt_id=?1 ORDER BY l.rowid").unwrap().query_map([receipt_id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).unwrap().map(|r| r.unwrap()).collect();
        assert_eq!(links, [(unit_product.clone(),2000,unit_product.clone(),2000,receipt_id.to_owned()),(kg_product.clone(),1250,kg_product.clone(),1250,receipt_id.to_owned())]);
        assert_eq!(c.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    };
    check_links(&runtime.store);
    let first_line_id: String = runtime.store.conn().unwrap().query_row("SELECT id FROM supplier_receipt_lines WHERE receipt_id=?1 AND product_id=?2", rusqlite::params![receipt_id, unit_product], |r| r.get(0)).unwrap();
    assert!(runtime.store.conn().unwrap().execute("INSERT INTO stock_movements(id,product_id,quantity,kind,reason,reference,receipt_id,receipt_line_id) VALUES(?1,?2,?3,'recepcion_proveedor','Inválido',?4,?4,?5)", rusqlite::params![id(), unit_product, 1000, receipt_id, first_line_id]).is_err());
    assert_eq!(runtime.execute("supplier_receive", request).unwrap(), receipt);
    assert_eq!(count(&runtime.store, "supplier_receipts"), 1);
    assert_eq!(count(&runtime.store, "stock_movements"), 2);
    assert!(runtime.execute("supplier_receive", json!({"request_key":"receipt-invalid","supplier_id":supplier_id,"lines":[{"product_id":unit_product,"quantity":"1"},{"product_id":"missing-product","quantity":"1"}]})).is_err());
    assert_eq!(count(&runtime.store, "supplier_receipts"), 1);
    assert_eq!(stock(&runtime.store, &unit_product), 2000);
    for (key, supplier, product_id, quantity) in [
        ("bad-supplier", "missing-supplier", unit_product.as_str(), "1"),
        ("bad-product", supplier_id, "missing-product", "1"),
        ("zero-quantity", supplier_id, unit_product.as_str(), "0"),
        ("negative-quantity", supplier_id, unit_product.as_str(), "-1"),
    ] {
        assert!(runtime.execute("supplier_receive", json!({"request_key":key,"supplier_id":supplier,"lines":[{"product_id":product_id,"quantity":quantity}]})).is_err(), "{key}");
    }
    assert!(runtime.execute("supplier_receive", json!({"request_key":"cost-root","supplier_id":supplier_id,"cost":"1,00","lines":[{"product_id":unit_product,"quantity":"1"}]})).is_err());
    assert!(runtime.execute("supplier_receive", json!({"request_key":"cost-line","supplier_id":supplier_id,"lines":[{"product_id":unit_product,"quantity":"1","purchase_cost":"1,00"}]})).is_err());
    assert_eq!(count(&runtime.store, "supplier_receipts"), 1);
    assert_eq!(count(&runtime.store, "stock_movements"), 2);
    assert_eq!(stock(&runtime.store, &unit_product), 2000);

    runtime.execute("user_create_employee", json!({"username":"worker","password":employee_password})).unwrap();
    runtime.execute("auth_logout", json!({})).unwrap();
    runtime.execute("auth_login", json!({"username":"worker","password":employee_password})).unwrap();
    let db_path = runtime.store.active().unwrap().join("data.sqlite");
    let before = fs::read(&db_path).unwrap();
    assert_eq!(runtime.execute("stock_adjust", json!({"request_key":"employee-direct-adjust","product_id":unit_product,"quantity":"-1","kind":"ajuste","reason":"Forged","role":"Admin"})).unwrap_err().to_string(), "Operación no permitida");
    assert_eq!(runtime.execute("product_save", json!({"request_key":"employee-cost-change","id":unit_product,"cost":"0,01","role":"Admin"})).unwrap_err().to_string(), "Operación no permitida");
    assert_eq!(fs::read(&db_path).unwrap(), before);
    let employee = runtime.execute("snapshot", json!({})).unwrap();
    assert_eq!(employee["suppliers"], json!([{"id":supplier_id,"name":"Proveedor de prueba"}]));
    assert!(employee.get("supplier_receipts").is_none());
    assert!(employee.get("supplier_receipt_lines").is_none());
    assert!(employee["products"][0].get("cost").is_none());
    assert!(runtime.execute("supplier_receive", json!({"request_key":"employee-negative-receipt","supplier_id":supplier_id,"lines":[{"product_id":unit_product,"quantity":"-1"}]})).is_err());
    assert_eq!(fs::read(&db_path).unwrap(), before);
    let employee_request = json!({"request_key":"employee-receipt","supplier_id":supplier_id,"reference":"Albarán empleado","lines":[{"product_id":unit_product,"quantity":"1"}],"role":"Admin"});
    let employee_receipt = runtime.execute("supplier_receive", employee_request.clone()).unwrap();
    assert_eq!(runtime.execute("supplier_receive", employee_request).unwrap(), employee_receipt);
    assert_eq!(stock(&runtime.store, &unit_product), 3000);
    assert_eq!(count(&runtime.store, "supplier_receipts"), 2);
    assert_eq!(count(&runtime.store, "stock_movements"), 3);
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT reference FROM supplier_receipts WHERE id=?1", [employee_receipt["id"].as_str().unwrap()], |r| r.get::<_, String>(0)).unwrap(), "Albarán empleado");

    let archive = runtime.store.backup(dir.path(), false).unwrap();
    let manifest: Value = {
        let mut zip = zip::ZipArchive::new(fs::File::open(&archive).unwrap()).unwrap();
        serde_json::from_reader(zip.by_name("manifest.json").unwrap()).unwrap()
    };
    assert_eq!(manifest["schema"], 17);
    let (_target_dir, target) = store();
    target.restore(&archive, true).unwrap();
    check_links(&target);
    assert_eq!(stock(&target, &unit_product), 3000);
    assert_eq!(stock(&target, &kg_product), 1250);
    let restored_receipts = target.snapshot().unwrap()["supplier_receipts"].as_array().unwrap().clone();
    assert!(restored_receipts.iter().any(|row| row["id"] == receipt_id && row["reference"] == "Factura 123"));
    assert!(restored_receipts.iter().any(|row| row["id"] == employee_receipt["id"] && row["reference"] == "Albarán empleado"));
}

#[test]
fn authenticated_cash_actors_survive_backup_restore() {
    let (dir, source_store) = store();
    let mut runtime = Runtime::new(source_store);
    let admin_password = "clave-admin-actores-2026";
    let employee_password = "clave-empleado-actores-2026";
    let admin = runtime.execute("admin_bootstrap", json!({"username":"owner","password":admin_password})).unwrap();
    let admin_id = admin["id"].as_str().unwrap().to_owned();
    runtime.execute("auth_login", json!({"username":"owner","password":admin_password})).unwrap();
    let employee = runtime.execute("user_create_employee", json!({"username":"worker","password":employee_password})).unwrap();
    let employee_id = employee["id"].as_str().unwrap().to_owned();
    let product_id = product(&runtime.store, "ACTOR", "unidad", "10,00", "2");
    let opened = runtime.execute("cash_open", json!({"request_key":"actor-open","amount":"10,00","business_date":"2026-09-24","shift":"manana","opened_by_user_id":employee_id})).unwrap();
    let session_id = opened["id"].as_str().unwrap().to_owned();
    runtime.execute("auth_logout", json!({})).unwrap();
    runtime.execute("auth_login", json!({"username":"worker","password":employee_password})).unwrap();
    let sale = runtime.execute("sale", json!({"request_key":"actor-sale","payment":"efectivo","lines":[{"product_id":product_id,"quantity":"1","price_mode":"efectivo"}],"actor_user_id":admin_id})).unwrap();
    runtime.execute("auth_logout", json!({})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":admin_password})).unwrap();
    runtime.execute("cash_move", json!({"request_key":"actor-move","kind":"entrada","amount":"2,00","reason":"Cambio","actor_user_id":employee_id})).unwrap();
    let sale_id = sale["id"].as_str().unwrap();
    let line_id: String = runtime.store.conn().unwrap().query_row("SELECT id FROM sale_lines WHERE sale_id=?1", [sale_id], |r| r.get(0)).unwrap();
    runtime.execute("return", json!({"request_key":"actor-return","sale_id":sale_id,"reason":"Prueba","lines":[{"line_id":line_id,"quantity":"1"}]})).unwrap();
    runtime.execute("cash_close", json!({"request_key":"actor-close","amount":"12,00","business_date":"2026-09-24","shift":"manana","closed_by_user_id":employee_id})).unwrap();

    let check = |s: &Store| {
        let c = s.conn().unwrap();
        assert_eq!(c.query_row("SELECT opened_by_user_id,closed_by_user_id FROM cash_sessions WHERE id=?1", [&session_id], |r| Ok((r.get::<_, String>(0)?,r.get::<_, String>(1)?))).unwrap(), (admin_id.clone(),admin_id.clone()));
        let actors: Vec<(String, String)> = c.prepare("SELECT kind,actor_user_id FROM cash_movements WHERE session_id=?1 ORDER BY rowid").unwrap().query_map([&session_id], |r| Ok((r.get(0)?,r.get(1)?))).unwrap().map(|r| r.unwrap()).collect();
        assert_eq!(actors, [("venta".into(),employee_id.clone()),("entrada".into(),admin_id.clone()),("devolución".into(),admin_id.clone())]);
        assert_eq!(c.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    };
    check(&runtime.store);
    let archive = runtime.store.backup(dir.path(), false).unwrap();
    let manifest: Value = {
        let mut zip = zip::ZipArchive::new(fs::File::open(&archive).unwrap()).unwrap();
        serde_json::from_reader(zip.by_name("manifest.json").unwrap()).unwrap()
    };
    assert_eq!(manifest["schema"], 17);
    let (_target_dir, target) = store();
    target.restore(&archive, true).unwrap();
    check(&target);
}

#[test]
fn admin_bootstrap_creates_one_salted_admin_without_leaking_secrets() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let password = "propietario-clave-unica-2026";
    let result = runtime.execute("admin_bootstrap", json!({"username":"owner_1","password":password})).unwrap();
    let user_id = result["id"].as_str().unwrap();
    uuid::Uuid::parse_str(user_id).unwrap();
    assert_eq!(result, json!({"id":user_id,"username":"owner_1","role":"Admin"}));
    assert!(!result.to_string().contains(password));

    let connection = runtime.store.conn().unwrap();
    let (name, role, hash, active): (String, String, String, i64) = connection
        .query_row("SELECT username,role,password_hash,active FROM users WHERE id=?1", [user_id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        }).unwrap();
    assert_eq!((name.as_str(), role.as_str(), active), ("owner_1", "Admin", 1));
    assert!(!hash.contains(password));
    let parts: Vec<&str> = hash.split('$').collect();
    assert_eq!(parts.len(), 4);
    assert_eq!(parts[0], "pbkdf2-sha256");
    assert_eq!(parts[1], "600000");
    let decode = |hex: &str| -> Vec<u8> {
        hex.as_bytes().chunks_exact(2).map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap()).collect()
    };
    let salt = decode(parts[2]);
    let derived = decode(parts[3]);
    assert_eq!(salt.len(), 16);
    assert_eq!(derived.len(), 32);
    ring::pbkdf2::verify(ring::pbkdf2::PBKDF2_HMAC_SHA256, std::num::NonZeroU32::new(600_000).unwrap(), &salt, password.as_bytes(), &derived).unwrap();
    assert!(ring::pbkdf2::verify(ring::pbkdf2::PBKDF2_HMAC_SHA256, std::num::NonZeroU32::new(600_000).unwrap(), &salt, b"otra-contrasena", &derived).is_err());
}

#[test]
fn admin_bootstrap_rejects_second_registration_and_existing_employee() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":"primera-clave-segura"})).unwrap();
    let second_password = "segunda-clave-segura";
    let error = runtime.execute("admin_bootstrap", json!({"username":"other","password":second_password})).unwrap_err().to_string();
    assert!(!error.contains(second_password));
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT COUNT(*) FROM users", [], |row| row.get::<_, i64>(0)).unwrap(), 1);

    let (_employee_dir, employee_store) = crate::store();
    employee_store.conn().unwrap().execute("INSERT INTO users(id,username,role,password_hash) VALUES(?1,'employee','Empleado','pbkdf2-sha256$fixture')", [id()]).unwrap();
    let mut runtime = Runtime::new(employee_store);
    assert!(runtime.execute("admin_bootstrap", json!({"username":"owner","password":"una-clave-diferente"})).is_err());
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT COUNT(*) FROM users", [], |row| row.get::<_, i64>(0)).unwrap(), 1);
}

#[test]
fn auth_session_blocks_direct_business_calls_until_login_and_after_logout() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let status = runtime.execute("auth_status", json!({})).unwrap();
    assert_eq!(status, json!({"needs_bootstrap":true,"authenticated":false,"user":null}));
    for kind in ["snapshot", "statistics", "product_save", "sale", "backup", "unknown_kind"] {
        assert!(runtime.execute(kind, json!({"role":"Admin"})).is_err(), "{kind}");
    }

    let password = "clave-elegida-por-propietario";
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":password})).unwrap();
    assert_eq!(runtime.execute("auth_status", json!({})).unwrap()["needs_bootstrap"], false);
    assert!(runtime.execute("snapshot", json!({})).is_err());
    let wrong = runtime.execute("auth_login", json!({"username":"owner","password":"clave-incorrecta"})).unwrap_err().to_string();
    assert!(!wrong.contains("clave-incorrecta"));
    assert_eq!(runtime.execute("auth_status", json!({})).unwrap()["authenticated"], false);

    let logged_in = runtime.execute("auth_login", json!({"username":"OWNER","password":password,"role":"Empleado"})).unwrap();
    assert_eq!(logged_in["authenticated"], true);
    assert_eq!(logged_in["user"]["role"], "Admin");
    assert!(!logged_in.to_string().contains(password));
    assert!(runtime.execute("snapshot", json!({})).is_ok());
    assert!(runtime.execute("unknown_kind", json!({})).is_err());
    assert_eq!(runtime.execute("auth_logout", json!({})).unwrap(), json!({"authenticated":false}));
    assert!(runtime.execute("snapshot", json!({})).is_err());
    assert_eq!(runtime.execute("auth_status", json!({})).unwrap()["authenticated"], false);
}

#[test]
fn employee_account_lifecycle_deactivate_reactivate_and_invalidate_session() {
    let (_dir, local_store) = store();
    let mut runtime = Runtime::new(local_store);
    let admin_password = "clave-admin-ciclo-empleados-2026";
    let employee_password = "clave-empleado-ciclo-2026";
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":admin_password})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":admin_password})).unwrap();
    let employee = runtime.execute("user_create_employee", json!({"username":"worker","password":employee_password})).unwrap();
    let employee_id = employee["id"].as_str().unwrap();

    assert_eq!(runtime.execute("user_deactivate_employee", json!({"user_id":employee_id})).unwrap(), json!({"id":employee_id,"active":false}));
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT active,deleted_at FROM users WHERE id=?1", [employee_id], |r| Ok((r.get::<_, i64>(0)?,r.get::<_, Option<String>>(1)?))).unwrap(), (0,None));
    runtime.execute("auth_logout", json!({})).unwrap();
    assert!(runtime.execute("auth_login", json!({"username":"worker","password":employee_password})).is_err());
    runtime.execute("auth_login", json!({"username":"owner","password":admin_password})).unwrap();
    assert_eq!(runtime.execute("user_reactivate_employee", json!({"user_id":employee_id})).unwrap(), json!({"id":employee_id,"active":true}));
    assert!(runtime.execute("user_reactivate_employee", json!({"user_id":employee_id})).is_err());
    runtime.execute("auth_logout", json!({})).unwrap();
    assert_eq!(runtime.execute("auth_login", json!({"username":"worker","password":employee_password})).unwrap()["user"]["role"], "Empleado");

    // Simulate an Admin changing the account while the employee session is open.
    runtime.store.conn().unwrap().execute("UPDATE users SET active=0 WHERE id=?1", [employee_id]).unwrap();
    assert_eq!(runtime.execute("auth_status", json!({})).unwrap()["authenticated"], false);
    assert!(runtime.execute("snapshot", json!({})).is_err());
    runtime.execute("auth_login", json!({"username":"owner","password":admin_password})).unwrap();
    assert_eq!(runtime.execute("user_reactivate_employee", json!({"user_id":employee_id})).unwrap()["active"], true);
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT active,deleted_at FROM users WHERE id=?1", [employee_id], |r| Ok((r.get::<_, i64>(0)?,r.get::<_, Option<String>>(1)?))).unwrap(), (1,None));
    runtime.execute("user_deactivate_employee", json!({"user_id":employee_id})).unwrap();
    assert_eq!(runtime.execute("user_delete_employee", json!({"user_id":employee_id})).unwrap()["active"], false);
    assert!(runtime.execute("user_reactivate_employee", json!({"user_id":employee_id})).is_err());
}

#[test]
fn employee_account_lifecycle_delete_is_irreversible_and_preserves_author() {
    let (_dir, local_store) = store();
    let mut runtime = Runtime::new(local_store);
    let admin_password = "clave-admin-eliminacion-2026";
    let employee_password = "clave-empleado-eliminacion-2026";
    let admin = runtime.execute("admin_bootstrap", json!({"username":"owner","password":admin_password})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":admin_password})).unwrap();
    let employee = runtime.execute("user_create_employee", json!({"username":"worker","password":employee_password})).unwrap();
    let employee_id = employee["id"].as_str().unwrap();
    for kind in ["user_reactivate_employee", "user_delete_employee"] {
        assert!(runtime.execute(kind, json!({"user_id":admin["id"]})).is_err());
        for extra in [json!({"role":"Admin"}), json!({"active":true}), json!({"actor_user_id":admin["id"]})] {
            let mut payload = json!({"user_id":employee_id});
            payload.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            assert!(runtime.execute(kind, payload).is_err(), "forged payload: {kind}");
        }
    }
    runtime.execute("auth_logout", json!({})).unwrap();
    runtime.execute("auth_login", json!({"username":"worker","password":employee_password})).unwrap();
    let account_before: (i64,Option<String>,String) = runtime.store.conn().unwrap().query_row("SELECT active,deleted_at,password_hash FROM users WHERE id=?1", [employee_id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
    for kind in ["user_reactivate_employee", "user_delete_employee", "unknown_employee_kind"] {
        assert_eq!(runtime.execute(kind, json!({"user_id":employee_id,"role":"Admin","actor_user_id":admin["id"]})).unwrap_err().to_string(), "Operación no permitida");
    }
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT active,deleted_at,password_hash FROM users WHERE id=?1", [employee_id], |r| Ok((r.get::<_, i64>(0)?,r.get::<_, Option<String>>(1)?,r.get::<_, String>(2)?))).unwrap(), account_before);
    let shift = runtime.execute("cash_open", json!({"request_key":"deleted-author-shift","amount":"0,00","business_date":"2026-09-24","shift":"manana"})).unwrap();
    runtime.execute("auth_logout", json!({})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":admin_password})).unwrap();

    let deleted = runtime.execute("user_delete_employee", json!({"user_id":employee_id})).unwrap();
    assert_eq!(deleted["id"], employee_id);
    assert_eq!(deleted["active"], false);
    assert!(deleted["deleted_at"].as_str().is_some_and(|value| !value.is_empty()));
    let c = runtime.store.conn().unwrap();
    let (username, active, deleted_at, hash): (String,i64,Option<String>,String) = c.query_row("SELECT username,active,deleted_at,password_hash FROM users WHERE id=?1", [employee_id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).unwrap();
    assert_eq!((username,active,deleted_at), ("worker".into(),0,Some(deleted["deleted_at"].as_str().unwrap().into())));
    assert!(hash.starts_with("deleted$") && !hash.contains(employee_password));
    assert_eq!(c.query_row("SELECT opened_by_user_id FROM cash_sessions WHERE id=?1", [shift["id"].as_str().unwrap()], |r| r.get::<_, String>(0)).unwrap(), employee_id);
    assert_eq!(c.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    drop(c);
    let listed = runtime.execute("user_list", json!({})).unwrap();
    let worker = listed["users"].as_array().unwrap().iter().find(|user| user["id"] == employee_id).unwrap();
    assert_eq!(worker["active"], false);
    assert_eq!(worker["deleted_at"], deleted["deleted_at"]);
    for kind in ["user_reactivate_employee", "user_delete_employee", "user_deactivate_employee"] {
        assert!(runtime.execute(kind, json!({"user_id":employee_id})).is_err(), "{kind} after deletion");
    }
    assert!(runtime.execute("user_set_employee_password", json!({"user_id":employee_id,"password":"clave-nueva-eliminado-2026"})).is_err());
    assert!(runtime.execute("user_create_employee", json!({"username":"WORKER","password":employee_password})).is_err());
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT password_hash FROM users WHERE id=?1", [employee_id], |r| r.get::<_, String>(0)).unwrap(), hash);
    runtime.execute("auth_logout", json!({})).unwrap();
    assert!(runtime.execute("auth_login", json!({"username":"worker","password":employee_password})).is_err());
    assert_eq!(runtime.execute("auth_status", json!({})).unwrap()["authenticated"], false);
}

#[test]
fn admin_change_own_password_requires_current_password_and_closes_session() {
    let (_dir, local_store) = store();
    let mut runtime = Runtime::new(local_store);
    let old_password = "clave-admin-original-2026";
    let employee_password = "clave-empleado-original-2026";
    let new_password = "😀".repeat(8);
    let admin = runtime.execute("admin_bootstrap", json!({"username":"owner","password":old_password})).unwrap();
    assert!(runtime.execute("admin_change_own_password", json!({"current_password":old_password,"new_password":new_password})).is_err());
    runtime.execute("auth_login", json!({"username":"owner","password":old_password})).unwrap();
    let employee = runtime.execute("user_create_employee", json!({"username":"worker","password":employee_password})).unwrap();
    let c = runtime.store.conn().unwrap();
    let admin_hash: String = c.query_row("SELECT password_hash FROM users WHERE id=?1", [admin["id"].as_str().unwrap()], |r| r.get(0)).unwrap();
    let employee_hash: String = c.query_row("SELECT password_hash FROM users WHERE id=?1", [employee["id"].as_str().unwrap()], |r| r.get(0)).unwrap();
    drop(c);

    runtime.execute("auth_logout", json!({})).unwrap();
    runtime.execute("auth_login", json!({"username":"worker","password":employee_password})).unwrap();
    assert_eq!(runtime.execute("admin_change_own_password", json!({"current_password":employee_password,"new_password":new_password,"role":"Admin","user_id":admin["id"]})).unwrap_err().to_string(), "Operación no permitida");
    runtime.execute("auth_logout", json!({})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":old_password})).unwrap();
    let db_path = runtime.store.active().unwrap().join("data.sqlite");
    let before = fs::read(&db_path).unwrap();
    let wrong = runtime.execute("admin_change_own_password", json!({"current_password":"clave-equivocada-2026","new_password":new_password})).unwrap_err().to_string();
    assert!(!wrong.contains("clave-equivocada-2026") && !wrong.contains(&new_password));
    assert_eq!(runtime.execute("auth_status", json!({})).unwrap()["authenticated"], true);
    assert!(runtime.execute("admin_change_own_password", json!({"current_password":old_password,"new_password":"1234567"})).is_err());
    for extra in [json!({"role":"Admin"}), json!({"user_id":employee["id"]}), json!({"actor_user_id":employee["id"]})] {
        let mut payload = json!({"current_password":old_password,"new_password":new_password});
        payload.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        assert!(runtime.execute("admin_change_own_password", payload).is_err());
    }
    assert_eq!(fs::read(&db_path).unwrap(), before);
    let c = runtime.store.conn().unwrap();
    assert_eq!(c.query_row("SELECT password_hash FROM users WHERE id=?1", [admin["id"].as_str().unwrap()], |r| r.get::<_, String>(0)).unwrap(), admin_hash);
    assert_eq!(c.query_row("SELECT password_hash FROM users WHERE id=?1", [employee["id"].as_str().unwrap()], |r| r.get::<_, String>(0)).unwrap(), employee_hash);
    drop(c);

    let result = runtime.execute("admin_change_own_password", json!({"current_password":old_password,"new_password":new_password})).unwrap();
    assert_eq!(result, json!({"ok":true}));
    let c = runtime.store.conn().unwrap();
    let changed_hash: String = c.query_row("SELECT password_hash FROM users WHERE id=?1", [admin["id"].as_str().unwrap()], |r| r.get(0)).unwrap();
    assert_ne!(changed_hash, admin_hash);
    assert!(changed_hash.starts_with("pbkdf2-sha256$600000$") && !changed_hash.contains(&new_password));
    assert_eq!(c.query_row("SELECT password_hash FROM users WHERE id=?1", [employee["id"].as_str().unwrap()], |r| r.get::<_, String>(0)).unwrap(), employee_hash);
    drop(c);
    assert_eq!(runtime.execute("auth_status", json!({})).unwrap()["authenticated"], false);
    assert!(runtime.execute("snapshot", json!({})).is_err());
    assert!(runtime.execute("auth_login", json!({"username":"owner","password":old_password})).is_err());
    assert_eq!(runtime.execute("auth_login", json!({"username":"owner","password":new_password})).unwrap()["user"]["id"], admin["id"]);
}

#[test]
fn admin_recovery_enrollment_requires_session_admin_and_current_password() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let admin_password = "clave-admin-recuperacion-2026";
    let employee_password = "clave-empleado-recuperacion-2026";
    let admin = runtime.execute("admin_bootstrap", json!({"username":"owner","password":admin_password})).unwrap();
    let admin_id = admin["id"].as_str().unwrap();
    assert!(runtime.execute("admin_recovery_status", json!({})).is_err());
    assert!(runtime.execute("admin_recovery_enroll", json!({"current_password":admin_password})).is_err());

    runtime.execute("auth_login", json!({"username":"owner","password":admin_password})).unwrap();
    assert_eq!(runtime.execute("admin_recovery_status", json!({})).unwrap(), json!({"configured":false}));
    let employee = runtime.execute("user_create_employee", json!({"username":"worker","password":employee_password})).unwrap();
    let before = fs::read(runtime.store.active().unwrap().join("data.sqlite")).unwrap();
    let wrong = runtime.execute("admin_recovery_enroll", json!({"current_password":"contraseña-equivocada"})).unwrap_err().to_string();
    assert!(!wrong.contains("contraseña-equivocada"));
    for payload in [
        json!({"current_password":admin_password,"role":"Admin"}),
        json!({"current_password":admin_password,"user_id":employee["id"]}),
        json!({"current_password":admin_password,"actor_user_id":employee["id"]}),
    ] {
        assert!(runtime.execute("admin_recovery_enroll", payload).is_err());
    }
    assert!(runtime.execute("admin_recovery_status", json!({"user_id":employee["id"]})).is_err());
    assert_eq!(fs::read(runtime.store.active().unwrap().join("data.sqlite")).unwrap(), before);
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT recovery_code_hash FROM users WHERE id=?1", [admin_id], |r| r.get::<_, Option<String>>(0)).unwrap(), None);

    runtime.execute("auth_logout", json!({})).unwrap();
    runtime.execute("auth_login", json!({"username":"worker","password":employee_password})).unwrap();
    assert_eq!(runtime.execute("admin_recovery_status", json!({"role":"Admin"})).unwrap_err().to_string(), "Operación no permitida");
    assert_eq!(runtime.execute("admin_recovery_enroll", json!({"current_password":employee_password,"role":"Admin","user_id":admin_id})).unwrap_err().to_string(), "Operación no permitida");
    assert_eq!(runtime.execute("admin_recovery_enroll", json!({"current_password":employee_password})).unwrap_err().to_string(), "Operación no permitida");
    assert_eq!(fs::read(runtime.store.active().unwrap().join("data.sqlite")).unwrap(), before);
}

#[test]
fn admin_recovery_enrollment_rotates_random_code_and_stores_only_current_hash() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let password = "clave-admin-rotacion-2026";
    let admin = runtime.execute("admin_bootstrap", json!({"username":"owner","password":password})).unwrap();
    let admin_id = admin["id"].as_str().unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":password})).unwrap();
    let digest_hex = |code: &str| -> String {
        ring::digest::digest(&ring::digest::SHA256, code.as_bytes()).as_ref().iter()
            .map(|byte| format!("{byte:02x}")).collect()
    };

    let first = runtime.execute("admin_recovery_enroll", json!({"current_password":password})).unwrap();
    let first_code = first["recovery_code"].as_str().unwrap();
    assert_eq!(first.as_object().unwrap().len(), 1);
    assert_eq!(first_code.len(), 64);
    assert!(first_code.bytes().all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase()));
    let first_hash: String = runtime.store.conn().unwrap().query_row("SELECT recovery_code_hash FROM users WHERE id=?1", [admin_id], |r| r.get(0)).unwrap();
    assert_eq!(first_hash, digest_hex(first_code));
    assert_ne!(first_hash, first_code);
    assert_eq!(runtime.execute("admin_recovery_status", json!({})).unwrap(), json!({"configured":true}));
    assert!(!runtime.execute("auth_status", json!({})).unwrap().to_string().contains(first_code));
    assert!(!runtime.execute("user_list", json!({})).unwrap().to_string().contains(first_code));
    assert!(!runtime.execute("snapshot", json!({})).unwrap().to_string().contains(first_code));
    assert!(!fs::read(runtime.store.active().unwrap().join("data.sqlite")).unwrap().windows(first_code.len()).any(|bytes| bytes == first_code.as_bytes()));

    assert!(runtime.execute("admin_recovery_enroll", json!({"current_password":"clave-incorrecta"})).is_err());
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT recovery_code_hash FROM users WHERE id=?1", [admin_id], |r| r.get::<_, String>(0)).unwrap(), first_hash);
    let second = runtime.execute("admin_recovery_enroll", json!({"current_password":password})).unwrap();
    let second_code = second["recovery_code"].as_str().unwrap();
    assert_eq!(second_code.len(), 64);
    assert_ne!(second_code, first_code);
    let second_hash: String = runtime.store.conn().unwrap().query_row("SELECT recovery_code_hash FROM users WHERE id=?1", [admin_id], |r| r.get(0)).unwrap();
    assert_eq!(second_hash, digest_hex(second_code));
    assert_ne!(second_hash, first_hash);
    assert_ne!(second_hash, digest_hex(first_code));
    assert!(!fs::read(runtime.store.active().unwrap().join("data.sqlite")).unwrap().windows(first_code.len()).any(|bytes| bytes == first_code.as_bytes()));
    assert!(!fs::read(runtime.store.active().unwrap().join("data.sqlite")).unwrap().windows(second_code.len()).any(|bytes| bytes == second_code.as_bytes()));
    assert_eq!(runtime.execute("admin_recovery_status", json!({})).unwrap(), json!({"configured":true}));
    runtime.execute("auth_logout", json!({})).unwrap();
    assert!(runtime.execute("admin_recovery_status", json!({})).is_err());
}

#[test]
fn admin_recovery_reset_rejects_invalid_requests_without_changing_account() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let old_password = "clave-admin-anterior-2026";
    let new_password = "clave-admin-nueva-2026";
    let admin = runtime.execute("admin_bootstrap", json!({"username":"owner","password":old_password})).unwrap();
    let admin_id = admin["id"].as_str().unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":old_password})).unwrap();
    let employee = runtime.execute("user_create_employee", json!({"username":"worker","password":"clave-empleado-2026"})).unwrap();
    let code = runtime.execute("admin_recovery_enroll", json!({"current_password":old_password})).unwrap()["recovery_code"].as_str().unwrap().to_owned();
    let account_before: (String, String) = runtime.store.conn().unwrap().query_row(
        "SELECT password_hash,recovery_code_hash FROM users WHERE id=?1", [admin_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    ).unwrap();
    let employee_hash: String = runtime.store.conn().unwrap().query_row("SELECT password_hash FROM users WHERE id=?1", [employee["id"].as_str().unwrap()], |row| row.get(0)).unwrap();

    let invalid_cases = [
        json!({"username":"missing","recovery_code":code,"new_password":new_password}),
        json!({"username":"owner","recovery_code":"0".repeat(64),"new_password":new_password}),
        json!({"username":"owner","recovery_code":"bad","new_password":new_password}),
        json!({"username":"worker","recovery_code":code,"new_password":new_password}),
    ];
    for payload in invalid_cases {
        let error = runtime.execute("auth_recovery_reset", payload).unwrap_err().to_string();
        assert_eq!(error, "Credenciales inválidas");
    }
    for extra in [json!({"role":"Admin"}), json!({"user_id":admin_id}), json!({"actor_user_id":admin_id})] {
        let mut payload = json!({"username":"owner","recovery_code":code,"new_password":new_password});
        payload.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        assert_eq!(runtime.execute("auth_recovery_reset", payload).unwrap_err().to_string(), "Credenciales inválidas");
    }
    let short_password = runtime.execute("auth_recovery_reset", json!({"username":"owner","recovery_code":code,"new_password":"1234567"})).unwrap_err().to_string();
    assert!(short_password.contains("al menos 8 caracteres"));
    assert_eq!(runtime.execute("auth_status", json!({})).unwrap()["authenticated"], true);
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT password_hash,recovery_code_hash FROM users WHERE id=?1", [admin_id], |row| Ok((row.get::<_, String>(0)?,row.get::<_, String>(1)?))).unwrap(), account_before);
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT password_hash FROM users WHERE id=?1", [employee["id"].as_str().unwrap()], |row| row.get::<_, String>(0)).unwrap(), employee_hash);
}

#[test]
fn admin_recovery_reset_consumes_code_once_changes_password_and_closes_session() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let old_password = "clave-admin-anterior-2026";
    let new_password = "clave-admin-nueva-2026";
    let admin = runtime.execute("admin_bootstrap", json!({"username":"owner","password":old_password})).unwrap();
    let admin_id = admin["id"].as_str().unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":old_password})).unwrap();
    let code = runtime.execute("admin_recovery_enroll", json!({"current_password":old_password})).unwrap()["recovery_code"].as_str().unwrap().to_owned();
    let old_hash: String = runtime.store.conn().unwrap().query_row("SELECT password_hash FROM users WHERE id=?1", [admin_id], |row| row.get(0)).unwrap();
    let request = json!({"username":"owner","recovery_code":code,"new_password":new_password});

    assert_eq!(runtime.execute("auth_recovery_reset", request.clone()).unwrap(), json!({"ok":true}));
    assert_eq!(runtime.execute("auth_status", json!({})).unwrap()["authenticated"], false);
    assert!(runtime.execute("snapshot", json!({})).is_err());
    let (new_hash, consumed): (String, Option<String>) = runtime.store.conn().unwrap().query_row(
        "SELECT password_hash,recovery_code_hash FROM users WHERE id=?1", [admin_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    ).unwrap();
    assert_ne!(new_hash, old_hash);
    assert!(new_hash.starts_with("pbkdf2-sha256$600000$"));
    assert_eq!(consumed, None);
    assert_eq!(runtime.execute("auth_recovery_reset", request).unwrap_err().to_string(), "Credenciales inválidas");
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT password_hash,recovery_code_hash FROM users WHERE id=?1", [admin_id], |row| Ok((row.get::<_, String>(0)?,row.get::<_, Option<String>>(1)?))).unwrap(), (new_hash, None));
    assert!(runtime.execute("auth_login", json!({"username":"owner","password":old_password})).is_err());
    assert_eq!(runtime.execute("auth_login", json!({"username":"owner","password":new_password})).unwrap()["user"]["id"], admin["id"]);
    assert_eq!(runtime.execute("admin_recovery_status", json!({})).unwrap(), json!({"configured":false}));
}

#[test]
fn account_recovery_restore_integrated_lifecycle() {
    let (dir, store) = store();
    let mut runtime = Runtime::new(store);
    let first_password = "clave-admin-primera-2026";
    let changed_password = "clave-admin-cambiada-2026";
    let recovered_password = "clave-admin-recuperada-2026";
    let restored_password = "clave-admin-restaurada-2026";
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":first_password})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":first_password})).unwrap();
    let employee = runtime.execute("user_create_employee", json!({"username":"worker","password":"clave-empleado-2026"})).unwrap();
    let employee_id = employee["id"].as_str().unwrap();
    runtime.execute("user_deactivate_employee", json!({"user_id":employee_id})).unwrap();
    runtime.execute("user_reactivate_employee", json!({"user_id":employee_id})).unwrap();
    let code = runtime.execute("admin_recovery_enroll", json!({"current_password":first_password})).unwrap()["recovery_code"].as_str().unwrap().to_owned();
    let archive = runtime.store.backup(dir.path(), false).unwrap();

    runtime.execute("admin_change_own_password", json!({"current_password":first_password,"new_password":changed_password})).unwrap();
    assert_eq!(runtime.execute("auth_status", json!({})).unwrap()["authenticated"], false);
    runtime.execute("auth_login", json!({"username":"owner","password":changed_password})).unwrap();
    runtime.execute("user_delete_employee", json!({"user_id":employee_id})).unwrap();
    assert!(runtime.execute("user_create_employee", json!({"username":"worker","password":"otra-clave-empleado-2026"})).is_err());
    runtime.execute("auth_recovery_reset", json!({"username":"owner","recovery_code":code,"new_password":recovered_password})).unwrap();
    assert_eq!(runtime.execute("auth_status", json!({})).unwrap()["authenticated"], false);
    assert!(runtime.execute("auth_login", json!({"username":"owner","password":changed_password})).is_err());
    runtime.execute("auth_login", json!({"username":"owner","password":recovered_password})).unwrap();
    assert_eq!(runtime.execute("admin_recovery_status", json!({})).unwrap()["configured"], false);

    let result = runtime.execute("restore", json!({"path":archive,"confirmed":true})).unwrap();
    assert_eq!(runtime.execute("auth_status", json!({})).unwrap()["authenticated"], false);
    let restored = runtime.store.conn().unwrap();
    assert_eq!(restored.query_row("SELECT active,deleted_at FROM users WHERE id=?1", [employee_id], |row| Ok((row.get::<_, i64>(0)?,row.get::<_, Option<String>>(1)?))).unwrap(), (1,None));
    drop(restored);
    let safety_dir = dir.path().join("pre-restore-safety");
    backup::unpack(Path::new(result["safety_backup"].as_str().unwrap()), &safety_dir).unwrap();
    let safety_db = connect(&safety_dir.join("data.sqlite")).unwrap();
    assert_eq!(safety_db.query_row("SELECT recovery_code_hash FROM users WHERE username='owner'", [], |row| row.get::<_, Option<String>>(0)).unwrap(), None);
    assert!(safety_db.query_row("SELECT deleted_at FROM users WHERE id=?1", [employee_id], |row| row.get::<_, Option<String>>(0)).unwrap().is_some());
    assert!(runtime.execute("auth_login", json!({"username":"owner","password":recovered_password})).is_err());
    runtime.execute("auth_login", json!({"username":"owner","password":first_password})).unwrap();
    assert_eq!(runtime.execute("admin_recovery_status", json!({})).unwrap()["configured"], true);
    runtime.execute("auth_recovery_reset", json!({"username":"owner","recovery_code":code,"new_password":restored_password})).unwrap();
    assert!(runtime.execute("auth_login", json!({"username":"owner","password":first_password})).is_err());
    runtime.execute("auth_login", json!({"username":"owner","password":restored_password})).unwrap();
    assert_eq!(runtime.execute("admin_recovery_status", json!({})).unwrap()["configured"], false);
}

#[test]
fn password_length_bootstrap_counts_unicode_code_points() {
    let (_dir, local_store) = store();
    let mut runtime = Runtime::new(local_store);
    for password in ["1234567".to_owned(), "😀".repeat(7), "\u{2003}".repeat(8)] {
        assert!(runtime.execute("admin_bootstrap", json!({"username":"owner","password":password})).is_err());
        assert_eq!(count(&runtime.store, "users"), 0);
    }
    let eight_unicode = "😀".repeat(8);
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":eight_unicode})).unwrap();
    assert_eq!(runtime.execute("auth_login", json!({"username":"owner","password":eight_unicode})).unwrap()["user"]["role"], "Admin");
    let hash: String = runtime.store.conn().unwrap().query_row("SELECT password_hash FROM users WHERE username='owner'", [], |r| r.get(0)).unwrap();
    assert!(hash.starts_with("pbkdf2-sha256$600000$"));
}

#[test]
fn password_length_employee_creation_reset_and_existing_login() {
    let (_dir, local_store) = store();
    let mut runtime = Runtime::new(local_store);
    let existing_password = "clave-admin-actual-2026";
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":existing_password})).unwrap();
    let original_hash: String = runtime.store.conn().unwrap().query_row("SELECT password_hash FROM users WHERE username='owner'", [], |r| r.get(0)).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":existing_password})).unwrap();
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT password_hash FROM users WHERE username='owner'", [], |r| r.get::<_, String>(0)).unwrap(), original_hash);

    for password in ["abcdefg".to_owned(), "😀".repeat(7), "😀".repeat(257)] {
        assert!(runtime.execute("user_create_employee", json!({"username":"worker","password":password})).is_err());
        assert_eq!(count(&runtime.store, "users"), 1);
    }
    let maximum = "😀".repeat(256);
    let employee = runtime.execute("user_create_employee", json!({"username":"worker","password":maximum})).unwrap();
    let employee_id = employee["id"].as_str().unwrap();
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT COUNT(*) FROM users WHERE id=?1", [employee_id], |r| r.get::<_, i64>(0)).unwrap(), 1);
    for password in ["abcdefg".to_owned(), "😀".repeat(7), "😀".repeat(257)] {
        assert!(runtime.execute("user_set_employee_password", json!({"user_id":employee_id,"password":password})).is_err());
    }
    runtime.execute("auth_logout", json!({})).unwrap();
    assert_eq!(runtime.execute("auth_login", json!({"username":"worker","password":maximum})).unwrap()["user"]["role"], "Empleado");
    runtime.execute("auth_logout", json!({})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":existing_password})).unwrap();
    let eight_unicode = "猫".repeat(8);
    runtime.execute("user_set_employee_password", json!({"user_id":employee_id,"password":eight_unicode})).unwrap();
    runtime.execute("auth_logout", json!({})).unwrap();
    assert!(runtime.execute("auth_login", json!({"username":"worker","password":maximum})).is_err());
    assert_eq!(runtime.execute("auth_login", json!({"username":"worker","password":eight_unicode})).unwrap()["user"]["role"], "Empleado");
}

#[test]
fn user_management_admin_controls_employees_without_hashes_or_admin_lockout() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let admin_password = "clave-del-administrador-2026";
    let employee_password = "clave-del-empleado-2026";
    let new_password = "clave-renovada-2026";
    let admin = runtime.execute("admin_bootstrap", json!({"username":"owner","password":admin_password})).unwrap();

    for kind in ["user_list", "user_create_employee", "user_deactivate_employee", "user_set_employee_password"] {
        assert!(runtime.execute(kind, json!({"role":"Admin"})).is_err(), "{kind} without login");
    }
    runtime.execute("auth_login", json!({"username":"owner","password":admin_password})).unwrap();
    assert_eq!(runtime.execute("user_list", json!({})).unwrap()["users"].as_array().unwrap().len(), 1);
    let employee = runtime.execute("user_create_employee", json!({"username":"worker","password":employee_password})).unwrap();
    let employee_id = employee["id"].as_str().unwrap().to_owned();
    assert_eq!(employee, json!({"id":employee_id,"username":"worker","role":"Empleado","active":true}));
    let second = runtime.execute("user_create_employee", json!({"username":"worker2","password":employee_password})).unwrap();
    let users = runtime.execute("user_list", json!({})).unwrap();
    assert_eq!(users["users"].as_array().unwrap().len(), 3);
    for user in users["users"].as_array().unwrap() {
        let keys = user.as_object().unwrap().keys().map(String::as_str).collect::<Vec<_>>();
        assert_eq!(keys, ["active", "deleted_at", "id", "role", "username"]);
    }
    assert!(!users.to_string().contains("password"));
    assert!(!employee.to_string().contains(employee_password));
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT COUNT(*) FROM users WHERE role='Admin' AND active=1", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    assert!(runtime.execute("user_create_employee", json!({"username":"WORKER","password":employee_password})).is_err());
    assert!(runtime.execute("user_create_employee", json!({"username":"weak","password":"short"})).is_err());
    for extra in [json!({"role":"Admin"}), json!({"role":"Empleado"}), json!({"active":false})] {
        let mut payload = json!({"username":"forged","password":employee_password});
        payload.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        assert!(runtime.execute("user_create_employee", payload).is_err());
    }
    let c = runtime.store.conn().unwrap();
    let first_hash: String = c.query_row("SELECT password_hash FROM users WHERE id=?1", [&employee_id], |r| r.get(0)).unwrap();
    let second_hash: String = c.query_row("SELECT password_hash FROM users WHERE id=?1", [second["id"].as_str().unwrap()], |r| r.get(0)).unwrap();
    assert_ne!(first_hash, second_hash);
    assert!(!first_hash.contains(employee_password));
    drop(c);

    for kind in ["user_deactivate_employee", "user_set_employee_password"] {
        assert!(runtime.execute(kind, json!({"user_id":admin["id"],"password":new_password})).is_err(), "{kind} must protect Admin");
    }
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT COUNT(*) FROM users WHERE role='Admin' AND active=1", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    assert_eq!(runtime.execute("user_set_employee_password", json!({"user_id":employee_id,"password":new_password})).unwrap(), json!({"id":employee_id,"ok":true}));
    assert_ne!(runtime.store.conn().unwrap().query_row("SELECT password_hash FROM users WHERE id=?1", [&employee_id], |r| r.get::<_, String>(0)).unwrap(), first_hash);
    runtime.execute("auth_logout", json!({})).unwrap();
    assert!(runtime.execute("auth_login", json!({"username":"worker","password":employee_password})).is_err());
    runtime.execute("auth_login", json!({"username":"worker","password":new_password})).unwrap();
    for (kind, payload) in [
        ("user_list", json!({"role":"Admin"})),
        ("user_create_employee", json!({"username":"escalated","password":employee_password,"role":"Admin"})),
        ("user_deactivate_employee", json!({"user_id":admin["id"],"role":"Admin"})),
        ("user_set_employee_password", json!({"user_id":admin["id"],"password":new_password,"role":"Admin"})),
    ] {
        assert_eq!(runtime.execute(kind, payload).unwrap_err().to_string(), "Operación no permitida", "{kind}");
    }
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT COUNT(*) FROM users", [], |r| r.get::<_, i64>(0)).unwrap(), 3);
    runtime.execute("auth_logout", json!({})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":admin_password})).unwrap();
    assert_eq!(runtime.execute("user_deactivate_employee", json!({"user_id":employee_id})).unwrap(), json!({"id":employee_id,"active":false}));
    assert!(runtime.execute("user_deactivate_employee", json!({"user_id":employee_id})).is_err());
    assert!(runtime.execute("user_set_employee_password", json!({"user_id":employee_id,"password":"otra-clave-larga-2026"})).is_err());
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT active FROM users WHERE id=?1", [&employee_id], |r| r.get::<_, i64>(0)).unwrap(), 0);
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT COUNT(*) FROM users WHERE role='Admin' AND active=1", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    runtime.execute("auth_logout", json!({})).unwrap();
    assert!(runtime.execute("auth_login", json!({"username":"worker","password":new_password})).is_err());
}

#[test]
fn auth_session_rechecks_active_flag_and_database_role_on_each_call() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let password = "clave-elegida-por-propietario";
    let admin = runtime.execute("admin_bootstrap", json!({"username":"owner","password":password})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":password})).unwrap();
    let product_id = product(&runtime.store, "AUTH-1", "unidad", "10,00", "2");
    runtime.store.conn().unwrap().execute("INSERT INTO cash_sessions(id,opening) VALUES(?1,0)", [id()]).unwrap();

    runtime.store.conn().unwrap().execute("UPDATE users SET role='Empleado' WHERE id=?1", [admin["id"].as_str().unwrap()]).unwrap();
    assert_eq!(runtime.execute("auth_status", json!({})).unwrap()["user"]["role"], "Empleado");
    let employee_view = runtime.execute("snapshot", json!({"role":"Admin"})).unwrap();
    assert_eq!(employee_view["products"].as_array().unwrap().len(), 1);
    assert!(employee_view["products"][0].get("cost").is_none());
    assert!(employee_view.get("inventory_capital").is_none());
    assert!(runtime.execute("product_save", json!({"role":"Admin"})).is_err());
    assert!(runtime.execute("sale", json!({"role":"Admin","request_key":"special-denied","payment":"transferencia","lines":[{"product_id":product_id,"quantity":"1","price_mode":"especial"}]})).is_err());
    let sold = runtime.execute("sale", json!({"request_key":"employee-sale","payment":"transferencia","lines":[{"product_id":product_id,"quantity":"1","price_mode":"venta"}]})).unwrap();
    assert_eq!(sold["total"], 1000);

    runtime.store.conn().unwrap().execute("UPDATE users SET active=0 WHERE id=?1", [admin["id"].as_str().unwrap()]).unwrap();
    assert!(runtime.execute("sale", json!({"request_key":"inactive-sale"})).is_err());
    assert_eq!(runtime.execute("auth_status", json!({})).unwrap()["authenticated"], false);
    assert!(runtime.execute("auth_login", json!({"username":"owner","password":password})).is_err());
    assert!(runtime.execute("snapshot", json!({})).is_err());
}

#[test]
fn auth_session_restore_closes_the_previous_session() {
    let (dir, store) = store();
    let mut runtime = Runtime::new(store);
    let password = "clave-elegida-por-propietario";
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":password})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":password})).unwrap();
    let archive = runtime.store.backup(dir.path(), false).unwrap();
    runtime.execute("restore", json!({"path":archive,"confirmed":true})).unwrap();
    assert!(runtime.execute("snapshot", json!({})).is_err());
    assert_eq!(runtime.execute("auth_status", json!({})).unwrap()["authenticated"], false);
}

#[test]
fn role_mutations_admin_can_execute_every_business_write() {
    let (dir, store) = store();
    let mut runtime = Runtime::new(store);
    let password = "clave-elegida-por-propietario";
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":password})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":password})).unwrap();

    assert_eq!(runtime.execute("config", json!({"shop_name":"Tienda Admin","currency":"EUR","quantity_decimals":3})).unwrap()["ok"], true);
    let product = runtime.execute("product_save", json!({"request_key":"admin-product","name":"Producto Admin","code":"ADMIN-1","barcode":"","category":"Prueba","price":"10,00","cash_price":"9,00","special_price":"8,00","cost":"4,00","unit":"unidad"})).unwrap();
    let product_id = product["id"].as_str().unwrap();
    assert_eq!(runtime.execute("stock_adjust", json!({"request_key":"admin-stock","product_id":product_id,"quantity":"3","kind":"entrada","reason":"Recepción"})).unwrap()["ok"], true);
    let supplier = runtime.execute("supplier_save", json!({"request_key":"admin-supplier","name":"Proveedor","phone":"","email":"","notes":""})).unwrap();
    assert!(supplier["id"].is_string());
    assert_eq!(runtime.execute("supplier_receive", json!({"request_key":"admin-receipt","supplier_id":supplier["id"],"lines":[{"product_id":product_id,"quantity":"1"}]})).unwrap()["lines"], 1);
    assert!(runtime.execute("cash_open", json!({"request_key":"admin-open","amount":"0,00","business_date":"2026-09-23","shift":"manana"})).unwrap()["id"].is_string());
    assert_eq!(runtime.execute("cash_move", json!({"request_key":"admin-move","amount":"1,00","kind":"entrada","reason":"Fondo"})).unwrap()["ok"], true);

    let sale = runtime.execute("sale", json!({"request_key":"admin-sale","payment":"transferencia","lines":[{"product_id":product_id,"quantity":"1","price_mode":"venta"}]})).unwrap();
    assert_eq!(sale["total"], 1000);
    let special = runtime.execute("sale", json!({"request_key":"admin-special","payment":"transferencia","lines":[{"product_id":product_id,"quantity":"1","price_mode":"especial"}]})).unwrap();
    assert_eq!(special["total"], 800);
    let line_id: String = runtime.store.conn().unwrap().query_row("SELECT id FROM sale_lines WHERE sale_id=?1", [sale["id"].as_str().unwrap()], |row| row.get(0)).unwrap();
    assert_eq!(runtime.execute("return", json!({"request_key":"admin-return","sale_id":sale["id"],"reason":"Devolución","lines":[{"line_id":line_id,"quantity":"1"}]})).unwrap()["total"], 1000);
    assert_eq!(runtime.execute("cash_close", json!({"request_key":"admin-close","business_date":"2026-09-23","shift":"manana","amount":"1,00"})).unwrap()["difference"], 0);

    let excel = import_request();
    assert!(runtime.execute("excel_sheets", json!({"path":excel["path"]})).unwrap()["sheets"].is_array());
    let preview = runtime.execute("excel_preview", excel).unwrap();
    assert_eq!(preview["valid"], 2);
    assert_eq!(runtime.execute("excel_commit", json!({"token":preview["token"],"confirmed":true})).unwrap()["imported"], 2);

    let source = dir.path().join("ticket.txt");
    fs::write(&source, b"adjunto de prueba").unwrap();
    let attached = runtime.execute("attach", json!({"path":source})).unwrap();
    assert!(runtime.store.active().unwrap().join("attachments").join(attached["name"].as_str().unwrap()).exists());
    let destination = dir.path().join("external");
    fs::create_dir(&destination).unwrap();
    assert_eq!(runtime.execute("backup_destination", json!({"path":destination})).unwrap()["ok"], true);
    let archive = runtime.execute("backup", json!({})).unwrap()["path"].as_str().unwrap().to_string();
    assert!(Path::new(&archive).exists());
    assert_eq!(runtime.execute("restore", json!({"path":archive,"confirmed":true})).unwrap()["ok"], true);
    assert_eq!(count(&runtime.store, "products"), 3);
    assert_eq!(count(&runtime.store, "sales"), 2);
    assert_eq!(count(&runtime.store, "returns"), 1);
    assert!(runtime.execute("snapshot", json!({})).is_err());
}

#[test]
fn role_mutations_employee_denials_leave_sqlite_and_files_unchanged() {
    let (dir, store) = store();
    let mut runtime = Runtime::new(store);
    let password = "clave-elegida-por-propietario";
    let admin = runtime.execute("admin_bootstrap", json!({"username":"owner","password":password})).unwrap();
    let hash: String = runtime.store.conn().unwrap().query_row("SELECT password_hash FROM users WHERE id=?1", [admin["id"].as_str().unwrap()], |row| row.get(0)).unwrap();
    runtime.store.conn().unwrap().execute("INSERT INTO users(id,username,role,password_hash) VALUES(?1,'employee','Empleado',?2)", rusqlite::params![id(),hash]).unwrap();
    runtime.execute("auth_login", json!({"username":"employee","password":password})).unwrap();
    let source = dir.path().join("ticket.txt");
    fs::write(&source, b"adjunto de prueba").unwrap();
    let destination = dir.path().join("external");
    fs::create_dir(&destination).unwrap();

    let active = runtime.store.active().unwrap();
    let data_before = fs::read(active.join("data.sqlite")).unwrap();
    let control_before = fs::read(runtime.store.root.join("control.sqlite")).unwrap();
    let config_before = fs::read(active.join("config.json")).unwrap();
    let attachments_before = fs::read_dir(active.join("attachments")).unwrap().count();
    let external_before = fs::read_dir(&destination).unwrap().count();
    let forbidden = [
        ("product_save", json!({"request_key":"deny-product","name":"Prohibido","code":"DENY-1","barcode":"","category":"Prueba","price":"1,00","cost":"0,00","unit":"unidad"})),
        ("stock_adjust", json!({"request_key":"deny-stock","product_id":"unused","quantity":"1","kind":"entrada","reason":"Prueba"})),
        ("supplier_save", json!({"request_key":"deny-supplier","name":"Prohibido","phone":"","email":"","notes":""})),
        ("excel_sheets", json!({"path":import_request()["path"]})),
        ("excel_preview", import_request()),
        ("excel_commit", json!({"token":"forged","confirmed":true})),
        ("backup_destination", json!({"path":destination})),
        ("backup", json!({})),
        ("restore", json!({"path":source,"confirmed":true})),
        ("attach", json!({"path":source})),
        ("config", json!({"shop_name":"Prohibido","currency":"EUR","quantity_decimals":3})),
    ];
    for (kind, mut payload) in forbidden {
        payload["role"] = json!("Admin");
        assert_eq!(runtime.execute(kind, payload).unwrap_err().to_string(), "Operación no permitida", "{kind}");
        assert_eq!(runtime.store.active().unwrap(), active, "{kind}");
        assert_eq!(fs::read(active.join("data.sqlite")).unwrap(), data_before, "{kind}");
        assert_eq!(fs::read(runtime.store.root.join("control.sqlite")).unwrap(), control_before, "{kind}");
        assert_eq!(fs::read(active.join("config.json")).unwrap(), config_before, "{kind}");
        assert_eq!(fs::read_dir(active.join("attachments")).unwrap().count(), attachments_before, "{kind}");
        assert_eq!(fs::read_dir(&destination).unwrap().count(), external_before, "{kind}");
    }
}

#[test]
fn employee_cash_operations_record_actor_and_status_exposes_only_open_shift() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    assert!(runtime.execute("cash_status", json!({})).is_err());
    let admin_password = "clave-admin-caja-2026";
    let employee_password = "clave-empleado-caja-2026";
    let admin = runtime.execute("admin_bootstrap", json!({"username":"owner","password":admin_password})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":admin_password})).unwrap();
    let employee = runtime.execute("user_create_employee", json!({"username":"worker","password":employee_password})).unwrap();
    let employee_id = employee["id"].as_str().unwrap();
    let admin_id = admin["id"].as_str().unwrap();
    runtime.execute("auth_logout", json!({})).unwrap();
    runtime.execute("auth_login", json!({"username":"worker","password":employee_password})).unwrap();

    assert_eq!(runtime.execute("cash_status", json!({"role":"Admin"})).unwrap(), Value::Null);
    let opened = runtime.execute("cash_open", json!({"request_key":"employee-open","amount":"20,00","business_date":"2026-09-24","shift":"manana","role":"Admin","opened_by_user_id":admin_id})).unwrap();
    let session_id = opened["id"].as_str().unwrap();
    assert_eq!(runtime.execute("cash_status", json!({})).unwrap(), json!({"business_date":"2026-09-24","shift":"manana","opening":2000,"expected":2000}));
    runtime.execute("cash_move", json!({"request_key":"employee-in","kind":"entrada","amount":"5,00","reason":"Cambio","actor_user_id":admin_id})).unwrap();
    runtime.execute("cash_move", json!({"request_key":"employee-out","kind":"salida","amount":"3,00","reason":"Transporte","actor_user_id":admin_id})).unwrap();
    let status = runtime.execute("cash_status", json!({"role":"Admin"})).unwrap();
    assert_eq!(status, json!({"business_date":"2026-09-24","shift":"manana","opening":2000,"expected":2200}));
    assert_eq!(status.as_object().unwrap().len(), 4);
    let closed = runtime.execute("cash_close", json!({"request_key":"employee-close","amount":"22,00","business_date":"2026-09-24","shift":"manana","closed_by_user_id":admin_id})).unwrap();
    assert_eq!(closed, json!({"expected":2200,"counted":2200,"difference":0}));
    assert_eq!(runtime.execute("cash_status", json!({})).unwrap(), Value::Null);

    let c = runtime.store.conn().unwrap();
    let actors: (String, String) = c.query_row("SELECT opened_by_user_id,closed_by_user_id FROM cash_sessions WHERE id=?1", [session_id], |r| Ok((r.get(0)?,r.get(1)?))).unwrap();
    assert_eq!(actors, (employee_id.to_owned(),employee_id.to_owned()));
    let movements: Vec<(i64, String)> = c.prepare("SELECT amount,actor_user_id FROM cash_movements WHERE session_id=?1 ORDER BY rowid").unwrap().query_map([session_id], |r| Ok((r.get(0)?,r.get(1)?))).unwrap().map(|r| r.unwrap()).collect();
    assert_eq!(movements, [(500,employee_id.to_owned()),(-300,employee_id.to_owned())]);
    assert_eq!(c.query_row("SELECT COUNT(*) FROM cash_sessions", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    c.execute("UPDATE users SET active=0 WHERE id=?1", [employee_id]).unwrap();
    drop(c);
    let database = runtime.store.active().unwrap().join("data.sqlite");
    let before = fs::read(&database).unwrap();
    assert!(runtime.execute("cash_open", json!({"request_key":"inactive-open","amount":"0,00","business_date":"2026-09-24","shift":"tarde","role":"Admin"})).is_err());
    assert_eq!(fs::read(database).unwrap(), before);
}

#[test]
fn role_mutations_employee_can_sell_normally_without_special_price() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let password = "clave-elegida-por-propietario";
    let admin = runtime.execute("admin_bootstrap", json!({"username":"owner","password":password})).unwrap();
    let hash: String = runtime.store.conn().unwrap().query_row("SELECT password_hash FROM users WHERE id=?1", [admin["id"].as_str().unwrap()], |row| row.get(0)).unwrap();
    runtime.store.conn().unwrap().execute("INSERT INTO users(id,username,role,password_hash) VALUES(?1,'employee','Empleado',?2)", rusqlite::params![id(),hash]).unwrap();
    let product = catalog::save_product(&runtime.store, &json!({"request_key":"employee-product","name":"Producto Empleado","code":"EMP-1","barcode":"","category":"Prueba","price":"10,00","special_price":"8,00","cost":"4,00","unit":"unidad"})).unwrap();
    let product_id = product["id"].as_str().unwrap();
    catalog::adjust(&runtime.store, &json!({"request_key":"employee-stock","product_id":product_id,"quantity":"2","kind":"entrada","reason":"Recepción"})).unwrap();
    runtime.store.conn().unwrap().execute("INSERT INTO cash_sessions(id,opening) VALUES(?1,0)", [id()]).unwrap();
    runtime.execute("auth_login", json!({"username":"employee","password":password})).unwrap();

    let before = fs::read(runtime.store.active().unwrap().join("data.sqlite")).unwrap();
    let special = runtime.execute("sale", json!({"request_key":"employee-special","payment":"transferencia","lines":[{"product_id":product_id,"quantity":"1","price_mode":"especial"}],"role":"Admin"}));
    assert_eq!(special.unwrap_err().to_string(), "El precio especial requiere autorización de Admin");
    assert_eq!(fs::read(runtime.store.active().unwrap().join("data.sqlite")).unwrap(), before);
    let sold = runtime.execute("sale", json!({"request_key":"employee-standard","payment":"transferencia","lines":[{"product_id":product_id,"quantity":"1","price_mode":"venta"}],"role":"Admin"})).unwrap();
    assert_eq!(sold["total"], 1000);
    assert_eq!(stock(&runtime.store, product_id), 1000);
    assert_eq!(count(&runtime.store, "sales"), 1);
}

#[test]
fn employee_workflow_sells_with_authorized_snapshot_and_read_only_history() {
    let (_dir, store) = store();
    let mut runtime = Runtime::new(store);
    let admin_password = "clave-del-administrador-2026";
    let employee_password = "clave-del-empleado-2026";
    runtime.execute("admin_bootstrap", json!({"username":"owner","password":admin_password})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":admin_password})).unwrap();
    runtime.execute("user_create_employee", json!({"username":"worker","password":employee_password})).unwrap();
    let product = runtime.execute("product_save", json!({"request_key":"workflow-product","name":"Alimento","code":"WF-1","barcode":"","category":"Prueba","price":"10,00","cash_price":"9,00","special_price":"8,00","cost":"4,00","unit":"unidad"})).unwrap();
    let product_id = product["id"].as_str().unwrap().to_owned();
    runtime.execute("stock_adjust", json!({"request_key":"workflow-stock","product_id":product_id,"quantity":"3","kind":"entrada","reason":"Recepción"})).unwrap();
    runtime.execute("cash_open", json!({"request_key":"workflow-open","amount":"0,00","business_date":"2026-09-24","shift":"manana"})).unwrap();
    runtime.execute("auth_logout", json!({})).unwrap();
    runtime.execute("auth_login", json!({"username":"worker","password":employee_password})).unwrap();

    let snapshot = runtime.execute("snapshot", json!({})).unwrap();
    assert_eq!(snapshot.as_object().unwrap().keys().map(String::as_str).collect::<Vec<_>>(), ["active_shift","config","products","quick_product_ids","suppliers"]);
    assert_eq!(snapshot["active_shift"]["shift"], "manana");
    assert_eq!(snapshot["products"][0]["price"], 1000);
    assert_eq!(snapshot["products"][0]["cash_price"], 900);
    for key in ["cost","special_price","inventory_capital","sales","cash_sessions","expected"] {
        assert!(snapshot.get(key).is_none() && snapshot["products"][0].get(key).is_none(), "{key}");
    }

    let sold = runtime.execute("sale", json!({"request_key":"workflow-sale","payment":"efectivo","lines":[{"product_id":product_id,"quantity":"1","price_mode":"efectivo"}]})).unwrap();
    assert_eq!(sold["total"], 900);
    assert_eq!(stock(&runtime.store, &product_id), 2000);
    let after = runtime.execute("snapshot", json!({})).unwrap();
    assert_eq!(after["products"][0]["stock"], 2000);
    let history = runtime.execute("sales_history", json!({"page":0,"page_size":50})).unwrap();
    assert_eq!(history["total"], 1);
    assert_eq!(history["sales"][0]["id"], sold["id"]);
    assert_eq!(history["sale_lines"][0]["price"], 900);
    assert!(history["sale_lines"][0].get("cost").is_none());

    let line_id = history["sale_lines"][0]["id"].as_str().unwrap();
    let returned = runtime.execute("return", json!({"request_key":"workflow-return","sale_id":sold["id"],"reason":"Prueba","lines":[{"line_id":line_id,"quantity":"1"}]})).unwrap();
    assert_eq!(returned["total"], 900);
    assert_eq!(stock(&runtime.store, &product_id), 3000);
    assert_eq!(runtime.execute("statistics", json!({})).unwrap_err().to_string(), "Operación no permitida");
    assert_eq!(count(&runtime.store, "sales"), 1);
    assert_eq!(count(&runtime.store, "returns"), 1);
    assert_eq!(runtime.store.conn().unwrap().query_row("SELECT COUNT(*) FROM cash_sessions WHERE closed_at IS NULL", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
}

#[test]
fn employee_snapshot_exposes_daily_catalog_without_sensitive_fields() {
    let (dir, store) = store();
    let mut runtime = Runtime::new(store);
    let password = "clave-elegida-por-propietario";
    let admin_user = runtime.execute("admin_bootstrap", json!({"username":"owner","password":password})).unwrap();
    runtime.execute("auth_login", json!({"username":"owner","password":password})).unwrap();
    let product = runtime.execute("product_save", json!({"request_key":"snapshot-product","name":"Alimento","code":"FOOD-1","barcode":"00123","category":"Comida","price":"10,00","cash_price":"9,00","special_price":"8,00","cost":"4,00","unit":"unidad"})).unwrap();
    let supplier = runtime.execute("supplier_save", json!({"request_key":"snapshot-supplier","name":"Proveedor diario","phone":"123 secreto","email":"privado@example.test","notes":"nota privada"})).unwrap();
    let product_id = product["id"].as_str().unwrap();
    runtime.execute("stock_adjust", json!({"request_key":"snapshot-stock","product_id":product_id,"quantity":"3","kind":"entrada","reason":"Recepción"})).unwrap();
    runtime.execute("cash_open", json!({"request_key":"snapshot-open","amount":"20,00","business_date":"2026-09-23","shift":"manana"})).unwrap();
    runtime.execute("cash_move", json!({"request_key":"snapshot-cash","amount":"1,00","kind":"entrada","reason":"Prueba"})).unwrap();
    runtime.execute("sale", json!({"request_key":"snapshot-sale","payment":"transferencia","lines":[{"product_id":product_id,"quantity":"1","price_mode":"venta"}]})).unwrap();
    runtime.store.conn().unwrap().execute("INSERT INTO imports(id,fingerprint,filename,sheet,report) VALUES(?1,'snapshot-import','privado.xlsx','Hoja','INFORME_PRIVADO')", [id()]).unwrap();
    let private_destination = dir.path().join("ruta-privada-copias");
    runtime.store.set_device("backup_destination", private_destination.to_str().unwrap()).unwrap();

    let admin = runtime.execute("snapshot", json!({"role":"Empleado"})).unwrap();
    assert_eq!(admin, runtime.store.snapshot().unwrap());
    assert_eq!(admin["products"][0]["cost"], 400);
    assert_eq!(admin["products"][0]["special_price"], 800);
    assert_eq!(admin["inventory_capital"], "800");
    assert_eq!(admin["cash_sessions"][0]["live_expected"], 2100);
    assert_eq!(admin["imports"][0]["report"], "INFORME_PRIVADO");
    assert_eq!(admin["backup_destination"], private_destination.to_str().unwrap());
    assert!(admin["data_path"].is_string());

    let hash: String = runtime.store.conn().unwrap().query_row("SELECT password_hash FROM users WHERE id=?1", [admin_user["id"].as_str().unwrap()], |row| row.get(0)).unwrap();
    runtime.store.conn().unwrap().execute("INSERT INTO users(id,username,role,password_hash) VALUES(?1,'employee','Empleado',?2)", rusqlite::params![id(),hash]).unwrap();
    runtime.execute("auth_logout", json!({})).unwrap();
    runtime.execute("auth_login", json!({"username":"employee","password":password})).unwrap();
    let employee = runtime.execute("snapshot", json!({"role":"Admin"})).unwrap();
    let top = employee.as_object().unwrap();
    assert_eq!(top.len(), 5);
    assert!(top.contains_key("products") && top.contains_key("suppliers") && top.contains_key("config") && top.contains_key("active_shift") && top.contains_key("quick_product_ids"));
    assert_eq!(employee["quick_product_ids"], json!([]));
    assert_eq!(employee["suppliers"], json!([{"id":supplier["id"],"name":"Proveedor diario"}]));
    let product = employee["products"][0].as_object().unwrap();
    assert_eq!(product.len(), 11);
    for key in ["id","code","barcode","name","category","price","cash_price","unit","stock","active","supplier_id"] {
        assert!(product.contains_key(key), "missing {key}");
    }
    assert_eq!(employee["products"][0]["supplier_id"], Value::Null);
    assert_eq!(employee["products"][0]["price"], 1000);
    assert_eq!(employee["products"][0]["cash_price"], 900);
    assert_eq!(employee["products"][0]["stock"], 2000);
    assert_eq!(employee["config"], json!({"shop_name":"Tienda de prueba","currency":"EUR","quantity_decimals":3}));
    let shift = employee["active_shift"].as_object().unwrap();
    assert_eq!(shift.len(), 3);
    assert_eq!(shift["business_date"], "2026-09-23");
    assert_eq!(shift["shift"], "manana");
    assert!(shift["opened_at"].is_string());

    fn assert_safe(value: &Value) {
        match value {
            Value::Object(object) => for (key, child) in object {
                assert!(!["cost","special_price","inventory_capital","net_profit_cents","statistics","sales","sale_lines","returns","movements","cash_sessions","cash_movements","imports","report","backup_destination","last_backup","backup_error","data_path","attachments","opening","expected","live_expected","counted","password_hash","phone","email","notes"].contains(&key.as_str()), "sensitive field: {key}");
                assert_safe(child);
            },
            Value::Array(items) => for item in items { assert_safe(item); },
            _ => {}
        }
    }
    assert_safe(&employee);
    let serialized = employee.to_string();
    assert!(!serialized.contains("INFORME_PRIVADO"));
    assert!(!serialized.contains(private_destination.to_str().unwrap()));
    assert!(!serialized.contains(runtime.store.active().unwrap().to_str().unwrap()));
}
#[test]
fn manifest_rejects_traversal() {
    let (d, s) = store();
    let good = s.backup(d.path(), false).unwrap();
    let bad = d.path().join("evil.petbackup");
    use std::io::{Read, Write};
    let mut z = zip::ZipArchive::new(fs::File::open(&good).unwrap()).unwrap();
    let mut out = zip::ZipWriter::new(fs::File::create(&bad).unwrap());
    for i in 0..z.len() {
        let mut e = z.by_index(i).unwrap();
        let n = e.name().to_string();
        let mut b = vec![];
        e.read_to_end(&mut b).unwrap();
        if n == "manifest.json" {
            let mut v: Value = serde_json::from_slice(&b).unwrap();
            v["files"]["../escaped"] = json!(backup::hash(b"bad"));
            b = serde_json::to_vec(&v).unwrap();
        }
        out.start_file(n, zip::write::SimpleFileOptions::default())
            .unwrap();
        out.write_all(&b).unwrap();
    }
    out.start_file("../escaped", zip::write::SimpleFileOptions::default())
        .unwrap();
    out.write_all(b"bad").unwrap();
    out.finish().unwrap();
    assert!(s.restore(&bad, true).is_err());
    assert!(!s.root.join("generations/escaped").exists());
}
