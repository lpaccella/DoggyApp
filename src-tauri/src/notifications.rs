//! Telegram transport and the persistent notification outbox worker.

use crate::db::{self, Store};
use rusqlite::{params, OptionalExtension, TransactionBehavior};
use serde_json::{json, Value};
use std::{fmt, io, time::Duration};

pub const SEND_TIMEOUT: Duration = Duration::from_secs(8);
pub const MAX_PER_CYCLE: usize = 5;
const LEASE_SECONDS: i64 = 30;
const MAX_RETRY_SECONDS: i64 = 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportError {
    Timeout,
    Connection,
}

#[derive(Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub body: String,
}

pub trait HttpTransport {
    fn post_json(&self, url: &str, body: &Value, timeout: Duration) -> Result<HttpResponse, TransportError>;
}

/// Contains only safe categories and numeric codes. Transport URLs, server
/// descriptions and source errors may contain a bot token and are discarded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendError {
    InvalidInput,
    Timeout,
    Connection,
    HttpStatus(u16),
    TelegramRejected { http_status: u16, error_code: Option<i64> },
    InvalidResponse,
}

impl fmt::Display for SendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidInput => write!(f, "Configuración o mensaje de Telegram inválido"),
            Self::Timeout => write!(f, "Tiempo de espera de Telegram agotado"),
            Self::Connection => write!(f, "No se pudo conectar con Telegram"),
            Self::HttpStatus(status) => write!(f, "Telegram respondió con HTTP {status}"),
            Self::TelegramRejected { http_status, error_code: Some(code) } => write!(f, "Telegram rechazó el mensaje (HTTP {http_status}, código {code})"),
            Self::TelegramRejected { http_status, error_code: None } => write!(f, "Telegram rechazó el mensaje (HTTP {http_status})"),
            Self::InvalidResponse => write!(f, "Respuesta de Telegram inválida"),
        }
    }
}

impl std::error::Error for SendError {}

pub struct UreqTransport;

fn transport_error(error: ureq::Error) -> TransportError {
    match error {
        ureq::Error::Timeout(_) => TransportError::Timeout,
        ureq::Error::Io(error) if error.kind() == io::ErrorKind::TimedOut => TransportError::Timeout,
        _ => TransportError::Connection,
    }
}

impl HttpTransport for UreqTransport {
    fn post_json(&self, url: &str, body: &Value, timeout: Duration) -> Result<HttpResponse, TransportError> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(timeout))
            .max_redirects(0)
            .https_only(true)
            .http_status_as_error(false)
            .build()
            .into();
        let mut response = agent.post(url).send_json(body).map_err(transport_error)?;
        let status = response.status().as_u16();
        let body = response.body_mut().with_config().limit(64 * 1024).read_to_string().map_err(transport_error)?;
        Ok(HttpResponse { status, body })
    }
}

pub fn send_message(token: &str, chat_id: &str, message: &str) -> Result<(), SendError> {
    send_message_with(&UreqTransport, token, chat_id, message)
}

pub fn send_message_with<T: HttpTransport>(transport: &T, token: &str, chat_id: &str, message: &str) -> Result<(), SendError> {
    if token.is_empty()
        || token.len() > 1024
        || !token.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b':' | b'_' | b'-'))
        || chat_id.trim().is_empty()
        || chat_id.len() > 256
        || message.trim().is_empty()
    {
        return Err(SendError::InvalidInput);
    }
    let url = format!("https://api.telegram.org/bot{token}/sendMessage");
    let body = json!({"chat_id":chat_id,"text":message});
    let response = transport.post_json(&url, &body, SEND_TIMEOUT).map_err(|error| match error {
        TransportError::Timeout => SendError::Timeout,
        TransportError::Connection => SendError::Connection,
    })?;
    let reply: Option<Value> = serde_json::from_str(&response.body).ok();
    if reply.as_ref().and_then(|value| value["ok"].as_bool()) == Some(false) {
        return Err(SendError::TelegramRejected {
            http_status: response.status,
            error_code: reply.as_ref().and_then(|value| value["error_code"].as_i64()),
        });
    }
    if !(200..300).contains(&response.status) {
        return Err(SendError::HttpStatus(response.status));
    }
    if reply.as_ref().and_then(|value| value["ok"].as_bool()) != Some(true) {
        return Err(SendError::InvalidResponse);
    }
    Ok(())
}

pub struct LinkScan {
    pub chat_id: Option<String>,
    pub next_offset: Option<i64>,
}

/// Reads at most one page of updates. The caller retains the offset so a busy
/// bot can be checked again without accepting an unrelated chat.
pub fn scan_link_code_with<T: HttpTransport>(transport: &T, token: &str, code: &str, issued_at: i64, offset: Option<i64>) -> Result<LinkScan, SendError> {
    if token.is_empty() || token.len() > 1024 || !token.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b':' | b'_' | b'-')) {
        return Err(SendError::InvalidInput);
    }
    let url = format!("https://api.telegram.org/bot{token}/getUpdates");
    let mut body = json!({"timeout":0,"limit":100});
    if let Some(offset) = offset { body["offset"] = json!(offset); }
    let response = transport.post_json(&url, &body, SEND_TIMEOUT).map_err(|error| match error {
        TransportError::Timeout => SendError::Timeout,
        TransportError::Connection => SendError::Connection,
    })?;
    let reply: Value = serde_json::from_str(&response.body).map_err(|_| SendError::InvalidResponse)?;
    if reply["ok"] == false {
        return Err(SendError::TelegramRejected { http_status: response.status, error_code: reply["error_code"].as_i64() });
    }
    if !(200..300).contains(&response.status) { return Err(SendError::HttpStatus(response.status)); }
    if reply["ok"] != true { return Err(SendError::InvalidResponse); }
    let updates = reply["result"].as_array().ok_or(SendError::InvalidResponse)?;
    let mut next_offset = offset;
    let mut chat_id = None;
    for update in updates {
        let update_id = update["update_id"].as_i64().ok_or(SendError::InvalidResponse)?;
        next_offset = Some(next_offset.unwrap_or(0).max(update_id.saturating_add(1)));
        let message = &update["message"];
        if message["date"].as_i64().is_some_and(|date| date >= issued_at)
            && message["text"].as_str() == Some(code)
            && message["chat"]["type"] == "private"
            && message["from"]["is_bot"] != true
        {
            if let Some(id) = message["chat"]["id"].as_i64() {
                chat_id = Some(id.to_string());
                break;
            }
        }
    }
    Ok(LinkScan { chat_id, next_offset })
}

struct Claimed {
    id: String,
    content: String,
    token: String,
    attempts: i64,
}

fn claim_next(store: &Store, now: i64) -> db::Result<Option<Claimed>> {
    let mut connection = store.conn()?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let row: Option<(String, String, i64)> = transaction.query_row(
        "SELECT id,content,attempts FROM notification_outbox WHERE status='pending' AND next_attempt_at<=?1 AND (lease_until IS NULL OR lease_until<=?1) ORDER BY created_at,rowid LIMIT 1",
        [now],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    ).optional()?;
    let claimed = if let Some((id, content, attempts)) = row {
        let token = db::id();
        transaction.execute(
            "UPDATE notification_outbox SET lease_token=?1,lease_until=?2 WHERE id=?3",
            params![token, now.saturating_add(LEASE_SECONDS), id],
        )?;
        Some(Claimed { id, content, token, attempts })
    } else {
        None
    };
    transaction.commit()?;
    Ok(claimed)
}

fn retry_delay(attempts: i64) -> i64 {
    (60_i64 << attempts.clamp(0, 6)).min(MAX_RETRY_SECONDS)
}

fn finish(store: &Store, claimed: &Claimed, now: i64, sent: bool) -> db::Result<()> {
    let next_attempt_at = if sent { 0 } else { now.saturating_add(retry_delay(claimed.attempts)) };
    let updated = store.conn()?.execute(
        "UPDATE notification_outbox SET status=?1,attempts=attempts+1,next_attempt_at=?2,lease_token=NULL,lease_until=NULL WHERE id=?3 AND lease_token=?4 AND status='pending'",
        params![if sent { "sent" } else { "pending" }, next_attempt_at, claimed.id, claimed.token],
    )?;
    if updated != 1 {
        return db::fail("No se pudo finalizar el aviso reclamado");
    }
    Ok(())
}

/// Claims and finishes one row at a time. Every SQLite transaction ends before
/// the HTTP call, and each pending row has a persisted retry deadline and lease.
pub fn process_due<T: HttpTransport>(store: &Store, transport: &T) -> db::Result<usize> {
    process_due_at(store, transport, db::now() as i64)
}

/// The clock argument makes retry and restart behavior deterministic in tests.
pub fn process_due_at<T: HttpTransport>(store: &Store, transport: &T, now: i64) -> db::Result<usize> {
    let mut processed = 0;
    while processed < MAX_PER_CYCLE {
        let Some((token, chat_id)) = store.telegram_delivery_credentials()? else { break };
        let Some(claimed) = claim_next(store, now)? else { break };
        let sent = send_message_with(transport, &token, &chat_id, &claimed.content).is_ok();
        finish(store, &claimed, now, sent)?;
        processed += 1;
    }
    Ok(processed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::enqueue_notification;
    use std::{
        collections::VecDeque,
        sync::{atomic::{AtomicUsize, Ordering}, mpsc, Arc, Mutex},
        thread,
    };

    struct SimulatedTransport(Result<HttpResponse, TransportError>);

    impl HttpTransport for SimulatedTransport {
        fn post_json(&self, url: &str, body: &Value, timeout: Duration) -> Result<HttpResponse, TransportError> {
            assert!(url.starts_with("https://api.telegram.org/bot"));
            assert!(url.ends_with("/sendMessage"));
            assert_eq!(body, &json!({"chat_id":"-100123456789","text":"Aviso sintético"}));
            assert_eq!(timeout, SEND_TIMEOUT);
            self.0.clone()
        }
    }

    fn simulated(response: Result<HttpResponse, TransportError>) -> Result<(), SendError> {
        send_message_with(&SimulatedTransport(response), "123:synthetic-secret", "-100123456789", "Aviso sintético")
    }

    #[test]
    fn send_message_accepts_telegram_success_without_network() {
        assert_eq!(simulated(Ok(HttpResponse { status: 200, body: r#"{"ok":true,"result":{"message_id":7}}"#.into() })), Ok(()));
    }

    #[test]
    fn send_message_classifies_http_error_without_exposing_url() {
        let error = simulated(Ok(HttpResponse { status: 503, body: "Service unavailable".into() })).unwrap_err();
        assert_eq!(error, SendError::HttpStatus(503));
        assert!(!format!("{error:?} {error}").contains("synthetic-secret"));
    }

    #[test]
    fn send_message_classifies_telegram_rejection_without_exposing_description() {
        let response = HttpResponse { status: 400, body: r#"{"ok":false,"error_code":403,"description":"request https://api.telegram.org/bot123:synthetic-secret/sendMessage rejected"}"#.into() };
        let error = simulated(Ok(response)).unwrap_err();
        assert_eq!(error, SendError::TelegramRejected { http_status: 400, error_code: Some(403) });
        assert!(!format!("{error:?} {error}").contains("synthetic-secret"));
        assert!(!format!("{error:?} {error}").contains("api.telegram.org"));
    }

    #[test]
    fn send_message_classifies_exhausted_connection_without_exposing_token() {
        let error = simulated(Err(TransportError::Timeout)).unwrap_err();
        assert_eq!(error, SendError::Timeout);
        assert!(!format!("{error:?} {error}").contains("synthetic-secret"));
        assert_eq!(simulated(Err(TransportError::Connection)), Err(SendError::Connection));
    }

    #[test]
    fn send_message_rejects_malformed_success_and_unsafe_token() {
        assert_eq!(simulated(Ok(HttpResponse { status: 200, body: "not json".into() })), Err(SendError::InvalidResponse));
        assert_eq!(send_message_with(&SimulatedTransport(Err(TransportError::Connection)), "bad/token", "-100123456789", "Aviso sintético"), Err(SendError::InvalidInput));
    }

    struct ScriptedTransport {
        responses: Mutex<VecDeque<Result<HttpResponse, TransportError>>>,
        calls: AtomicUsize,
    }

    impl ScriptedTransport {
        fn new(responses: Vec<Result<HttpResponse, TransportError>>) -> Self {
            Self { responses: Mutex::new(responses.into()), calls: AtomicUsize::new(0) }
        }
    }

    impl HttpTransport for ScriptedTransport {
        fn post_json(&self, _url: &str, _body: &Value, _timeout: Duration) -> Result<HttpResponse, TransportError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.responses.lock().unwrap().pop_front().expect("respuesta simulada disponible")
        }
    }

    fn ready_store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        store.save_telegram_settings(&json!({"enabled":true,"token":"123:synthetic-secret","chat_id":"-100123456789"})).unwrap();
        (dir, store)
    }

    #[test]
    fn occupied_get_updates_returns_safe_error() {
        let transport = ScriptedTransport::new(vec![Ok(HttpResponse { status: 409, body: r#"{"ok":false,"error_code":409,"description":"bot123:synthetic-secret is already used by another poller"}"#.into() })]);
        let error = scan_link_code_with(&transport, "123:synthetic-secret", "DOGGY-test", 1, None).err().unwrap();
        assert_eq!(error, SendError::TelegramRejected { http_status: 409, error_code: Some(409) });
        assert!(!format!("{error:?} {error}").contains("synthetic-secret"));
    }

    fn success() -> Result<HttpResponse, TransportError> {
        Ok(HttpResponse { status: 200, body: r#"{"ok":true,"result":{"message_id":7}}"#.into() })
    }

    #[test]
    fn pending_survives_network_loss_waits_and_sends_after_recovery() {
        let (_dir, store) = ready_store();
        enqueue_notification(&store.conn().unwrap(), "delivery_created", "retry:1", "Aviso guardado").unwrap();
        let transport = ScriptedTransport::new(vec![Err(TransportError::Connection), success()]);
        assert_eq!(process_due_at(&store, &transport, 1_000).unwrap(), 1);
        let state: (String, i64, i64, Option<String>) = store.conn().unwrap().query_row("SELECT status,attempts,next_attempt_at,lease_token FROM notification_outbox", [], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).unwrap();
        assert_eq!(state, ("pending".into(), 1, 1_060, None));
        assert_eq!(process_due_at(&store, &transport, 1_059).unwrap(), 0);
        assert_eq!(transport.calls.load(Ordering::SeqCst), 1);
        assert_eq!(process_due_at(&store, &transport, 1_060).unwrap(), 1);
        assert_eq!(store.conn().unwrap().query_row("SELECT status,attempts FROM notification_outbox", [], |r| Ok((r.get::<_, String>(0)?,r.get::<_, i64>(1)?))).unwrap(), ("sent".into(), 2));
        assert_eq!(process_due_at(&store, &transport, 1_060).unwrap(), 0);
        assert_eq!(transport.calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn retry_schedule_and_pending_row_survive_restart() {
        let (dir, store) = ready_store();
        enqueue_notification(&store.conn().unwrap(), "cash_day_summary", "retry:restart", "Resumen guardado").unwrap();
        let offline = ScriptedTransport::new(vec![Err(TransportError::Timeout)]);
        assert_eq!(process_due_at(&store, &offline, 2_000).unwrap(), 1);
        drop(store);
        let reopened = Store::open(dir.path()).unwrap();
        let online = ScriptedTransport::new(vec![success()]);
        assert_eq!(process_due_at(&reopened, &online, 2_059).unwrap(), 0);
        assert_eq!(process_due_at(&reopened, &online, 2_060).unwrap(), 1);
        assert_eq!(reopened.conn().unwrap().query_row("SELECT status,attempts FROM notification_outbox", [], |r| Ok((r.get::<_, String>(0)?,r.get::<_, i64>(1)?))).unwrap(), ("sent".into(), 2));
    }

    #[test]
    fn cycle_is_bounded_and_disabled_settings_leave_pending_untouched() {
        let (_dir, store) = ready_store();
        for index in 0..MAX_PER_CYCLE + 2 {
            enqueue_notification(&store.conn().unwrap(), "delivery_created", &format!("batch:{index}"), "Aviso").unwrap();
        }
        store.save_telegram_settings(&json!({"enabled":false})).unwrap();
        let transport = ScriptedTransport::new(vec![success(); MAX_PER_CYCLE + 2]);
        assert_eq!(process_due_at(&store, &transport, 3_000).unwrap(), 0);
        assert_eq!(transport.calls.load(Ordering::SeqCst), 0);
        store.save_telegram_settings(&json!({"enabled":true})).unwrap();
        assert_eq!(process_due_at(&store, &transport, 3_000).unwrap(), MAX_PER_CYCLE);
        assert_eq!(store.conn().unwrap().query_row("SELECT COUNT(*) FROM notification_outbox WHERE status='pending'", [], |r| r.get::<_, i64>(0)).unwrap(), 2);
        assert_eq!(process_due_at(&store, &transport, 3_000).unwrap(), 2);
        assert_eq!(transport.calls.load(Ordering::SeqCst), MAX_PER_CYCLE + 2);
    }

    struct PausedTransport {
        store: Arc<Store>,
        started: mpsc::Sender<()>,
        release: Mutex<mpsc::Receiver<()>>,
        calls: AtomicUsize,
    }

    impl HttpTransport for PausedTransport {
        fn post_json(&self, _url: &str, _body: &Value, _timeout: Duration) -> Result<HttpResponse, TransportError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            // A separate SQLite write succeeds while the simulated network call is in flight.
            self.store.conn().unwrap().execute("UPDATE notification_outbox SET content=content WHERE request_key='concurrent:1'", []).unwrap();
            self.started.send(()).unwrap();
            self.release.lock().unwrap().recv().unwrap();
            success()
        }
    }

    #[test]
    fn concurrent_processors_claim_once_without_holding_sqlite_transaction() {
        let (_dir, store) = ready_store();
        enqueue_notification(&store.conn().unwrap(), "delivery_created", "concurrent:1", "Aviso único").unwrap();
        let store = Arc::new(store);
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let transport = Arc::new(PausedTransport { store: store.clone(), started: started_tx, release: Mutex::new(release_rx), calls: AtomicUsize::new(0) });
        let thread_store = store.clone();
        let thread_transport = transport.clone();
        let first = thread::spawn(move || process_due_at(&thread_store, &*thread_transport, 4_000).unwrap());
        started_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(process_due_at(&store, &*transport, 4_000).unwrap(), 0);
        release_tx.send(()).unwrap();
        assert_eq!(first.join().unwrap(), 1);
        assert_eq!(transport.calls.load(Ordering::SeqCst), 1);
        assert_eq!(store.conn().unwrap().query_row("SELECT status,attempts FROM notification_outbox", [], |r| Ok((r.get::<_, String>(0)?,r.get::<_, i64>(1)?))).unwrap(), ("sent".into(), 1));
    }
}
