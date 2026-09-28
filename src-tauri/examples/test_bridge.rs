// Test-only JSON-lines bridge. Not included in the packaged desktop application.
use doggyapp_lib::{app::Runtime, db::Store};
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};
fn main() {
    let path = std::env::args()
        .nth(1)
        .expect("Pass an isolated test directory");
    let mut app = Runtime::new(Store::open(std::path::Path::new(&path)).unwrap());
    for line in io::stdin().lock().lines() {
        let response = (|| -> Result<Value, String> {
            let v: Value = serde_json::from_str(&line.map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
            app.execute(
                v["kind"].as_str().ok_or("Missing kind")?,
                v["payload"].clone(),
            )
            .map_err(|e| e.to_string())
        })();
        println!(
            "{}",
            match response {
                Ok(v) => json!({"result":v}),
                Err(e) => json!({"error":e}),
            }
        );
        io::stdout().flush().unwrap();
    }
}
