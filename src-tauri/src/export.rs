//! Read-only CSV exports. The generation timestamp is supplied by the caller.
use crate::db::{fail, Result, Store};
use rusqlite::Connection;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::Path,
};

#[derive(Clone, Copy, Debug)]
pub enum CsvKind {
    Catalogo,
    Inventario,
}

impl CsvKind {
    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "catalogo" => Ok(Self::Catalogo),
            "inventario" => Ok(Self::Inventario),
            _ => fail("Tipo de CSV desconocido"),
        }
    }
}

fn decimal(value: i64, scale: u32) -> String {
    let factor = 10_i128.pow(scale);
    let absolute = i128::from(value).abs();
    format!(
        "{}{},{:0width$}",
        if value < 0 { "-" } else { "" },
        absolute / factor,
        absolute % factor,
        width = scale as usize
    )
}

// A quoted CSV value alone does not stop spreadsheet formula interpretation.
fn cell(value: &str) -> String {
    let trimmed = value.trim_start_matches(|c: char| c.is_whitespace() || c.is_control());
    let suspect = trimmed.len() != value.len() || trimmed.starts_with(['=', '+', '-', '@']);
    let safe = if suspect {
        format!("'{value}")
    } else {
        value.to_owned()
    };
    format!("\"{}\"", safe.replace('"', "\"\""))
}

fn line(out: &mut String, values: &[&str]) {
    out.push_str(
        &values
            .iter()
            .map(|value| cell(value))
            .collect::<Vec<_>>()
            .join(";"),
    );
    out.push_str("\r\n");
}

pub fn render(store: &Store, kind: CsvKind, generated_at_utc: &str) -> Result<String> {
    let c: Connection = store.conn()?;
    let mut out = String::new();
    line(&mut out, &["fecha_generacion_utc", generated_at_utc]);
    match kind {
        CsvKind::Catalogo => {
            line(
                &mut out,
                &[
                    "codigo",
                    "codigo_barras",
                    "nombre",
                    "categoria",
                    "unidad",
                    "precio",
                    "precio_efectivo",
                    "precio_especial",
                    "coste",
                    "activo",
                    "proveedor_referencia_id",
                    "proveedor_referencia",
                ],
            );
            let mut query = c.prepare("SELECT p.code,p.barcode,p.name,p.category,p.unit,p.price,p.cash_price,p.special_price,p.cost,p.active,p.supplier_id,s.name FROM products p LEFT JOIN suppliers s ON s.id=p.supplier_id ORDER BY p.code COLLATE BINARY,p.id")?;
            let rows = query.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, Option<i64>>(6)?,
                    r.get::<_, Option<i64>>(7)?,
                    r.get::<_, i64>(8)?,
                    r.get::<_, i64>(9)?,
                    r.get::<_, Option<String>>(10)?,
                    r.get::<_, Option<String>>(11)?,
                ))
            })?;
            for row in rows {
                let (
                    code,
                    barcode,
                    name,
                    category,
                    unit,
                    price,
                    cash_price,
                    special_price,
                    cost,
                    active,
                    supplier_id,
                    supplier_name,
                ) = row?;
                line(
                    &mut out,
                    &[
                        &code,
                        barcode.as_deref().unwrap_or(""),
                        &name,
                        &category,
                        &unit,
                        &decimal(price, 2),
                        &cash_price.map(|n| decimal(n, 2)).unwrap_or_default(),
                        &special_price.map(|n| decimal(n, 2)).unwrap_or_default(),
                        &decimal(cost, 2),
                        if active == 1 { "si" } else { "no" },
                        supplier_id.as_deref().unwrap_or(""),
                        supplier_name.as_deref().unwrap_or(""),
                    ],
                );
            }
        }
        CsvKind::Inventario => {
            line(
                &mut out,
                &[
                    "codigo",
                    "codigo_barras",
                    "nombre",
                    "unidad",
                    "existencias",
                    "minimo",
                    "activo",
                ],
            );
            let mut query = c.prepare("SELECT code,barcode,name,unit,stock,stock_minimum,active FROM products ORDER BY code COLLATE BINARY,id")?;
            let rows = query.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, Option<i64>>(5)?,
                    r.get::<_, i64>(6)?,
                ))
            })?;
            for row in rows {
                let (code, barcode, name, unit, stock, minimum, active) = row?;
                line(
                    &mut out,
                    &[
                        &code,
                        barcode.as_deref().unwrap_or(""),
                        &name,
                        &unit,
                        &decimal(stock, 3),
                        &minimum.map(|n| decimal(n, 3)).unwrap_or_default(),
                        if active == 1 { "si" } else { "no" },
                    ],
                );
            }
        }
    }
    Ok(out)
}

struct RemoveOnDrop<'a>(&'a Path);
impl Drop for RemoveOnDrop<'_> {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.0);
    }
}

fn write_atomically_with(
    path: &Path,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> Result<()> {
    if !path.is_absolute() || path.file_name().is_none() {
        return fail("Elige una ruta absoluta para el CSV");
    }
    let parent = path.parent().ok_or("Ruta de CSV inválida")?;
    if !parent.is_dir() {
        return fail("La carpeta de destino no existe");
    }
    // The temporary file is a sibling, so publication cannot cross filesystems.
    let temporary = parent.join(format!(".doggyapp-csv-{}.tmp", crate::db::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let _cleanup = RemoveOnDrop(&temporary);
    write(&mut file)?;
    file.sync_all()?;
    drop(file);
    // hard_link creates the complete final name atomically and refuses an existing name.
    fs::hard_link(&temporary, path).map_err(|e| {
        if e.kind() == io::ErrorKind::AlreadyExists {
            "El archivo ya existe. Elige otro nombre para el CSV".to_string()
        } else {
            format!("No se pudo guardar el CSV: {e}")
        }
    })?;
    Ok(())
}

pub fn save(store: &Store, kind: CsvKind, path: &Path) -> Result<()> {
    let generated_at: String =
        store
            .conn()?
            .query_row("SELECT strftime('%Y-%m-%dT%H:%M:%SZ','now')", [], |r| {
                r.get(0)
            })?;
    let content = render(store, kind, &generated_at)?;
    write_atomically_with(path, |file| file.write_all(content.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_csv(source: &str) -> Vec<Vec<String>> {
        let mut records = Vec::new();
        let mut record = Vec::new();
        let mut field = String::new();
        let mut chars = source.chars().peekable();
        let mut quoted = false;
        while let Some(ch) = chars.next() {
            match ch {
                '"' if quoted && chars.peek() == Some(&'"') => {
                    field.push('"');
                    chars.next();
                }
                '"' => quoted = !quoted,
                ';' if !quoted => record.push(std::mem::take(&mut field)),
                '\r' if !quoted && chars.peek() == Some(&'\n') => {
                    chars.next();
                    record.push(std::mem::take(&mut field));
                    records.push(std::mem::take(&mut record));
                }
                _ => field.push(ch),
            }
        }
        assert!(!quoted);
        assert!(field.is_empty() && record.is_empty());
        records
    }

    #[test]
    fn csv_export_escapes_and_scales_without_floats() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        store.conn().unwrap().execute("INSERT INTO products(id,code,barcode,name,category,unit,price,cash_price,special_price,cost,stock,stock_minimum) VALUES('p','0007','+123','Café; \"sol\"\n=SUM(1)','@rubro','kg',12345,0,NULL,99,1500,250)", []).unwrap();
        let at = "2026-09-25T12:00:00Z";
        let catalog = render(&store, CsvKind::Catalogo, at).unwrap();
        assert_eq!(catalog, render(&store, CsvKind::Catalogo, at).unwrap());
        assert!(catalog.starts_with("\"fecha_generacion_utc\";\"2026-09-25T12:00:00Z\"\r\n"));
        assert!(catalog.contains("\"0007\";\"'+123\";\"Café; \"\"sol\"\"\n=SUM(1)\";\"'@rubro\";\"kg\";\"123,45\";\"0,00\";\"\";\"0,99\";\"si\";\"\";\"\""));
        let records = parse_csv(&catalog);
        assert_eq!(records.len(), 3);
        assert_eq!(records[1].len(), 12);
        assert_eq!(records[2].len(), 12);
        assert_eq!(&records[1][10..], &["proveedor_referencia_id", "proveedor_referencia"]);
        assert_eq!(&records[2][10..], &["", ""]);
        assert_eq!(records[2][2], "Café; \"sol\"\n=SUM(1)");
        let inventory = render(&store, CsvKind::Inventario, at).unwrap();
        assert!(inventory.contains("\"1,500\";\"0,250\";\"si\""));
        assert!(inventory.contains("\"0007\";\"'+123\""));
        assert!(parse_csv(&inventory)
            .iter()
            .skip(1)
            .all(|row| row.len() == 7));
    }
    #[test]
    fn csv_export_formula_prefixes_and_empty_catalog() {
        for value in [
            "=1+1", "+cmd", "-cmd", "@name", "  =1", "\t1", "\r=2", "\n=3",
        ] {
            assert!(cell(value).starts_with("\"'"), "{value:?}");
        }
        assert_eq!(cell("c;\"d\"\ne"), "\"c;\"\"d\"\"\ne\"");
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        assert_eq!(
            render(&store, CsvKind::Inventario, "2026-09-25T12:00:00Z")
                .unwrap()
                .lines()
                .count(),
            2
        );
    }
    #[test]
    fn csv_export_access_partial_write_error_removes_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("catalogo.csv");
        let error = write_atomically_with(&target, |file| {
            file.write_all(b"incomplete")?;
            Err(io::Error::other("simulated write failure"))
        })
        .unwrap_err();
        assert!(error.to_string().contains("simulated write failure"));
        assert!(!target.exists());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
