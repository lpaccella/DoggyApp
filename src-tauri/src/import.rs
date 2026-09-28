use crate::{backup::hash, catalog::movement, db::*};
use calamine::{open_workbook_auto, Data, Reader};
use rusqlite::params;
use serde_json::{json, Value};
use std::{collections::HashSet, fs, path::Path};
fn cell(c: &Data) -> String {
    match c {
        Data::String(s) => s.trim().to_string(),
        Data::Int(i) => i.to_string(),
        Data::Float(f) => f.to_string(),
        Data::Empty => String::new(),
        _ => c.to_string(),
    }
}
pub fn sheets(path: &Path) -> Result<Value> {
    if fs::metadata(path)?.len() > 50_000_000 {
        return fail("El Excel supera 50 MB");
    }
    let mut b = open_workbook_auto(path)?;
    let mut sheets = vec![];
    for name in b.sheet_names().to_owned() {
        let r = b.worksheet_range(&name)?;
        if r.height() > 50_001 || r.width() > 100 {
            return fail("Máximo 50.000 filas y 100 columnas por hoja");
        }
        sheets.push(json!({"name":name,"rows":r.height(),"headers":r.rows().next().unwrap_or(&[]).iter().map(cell).collect::<Vec<_>>()}));
    }
    Ok(json!({"sheets":sheets}))
}
fn number(raw: &str, scale: u32, sep: char) -> Result<i64> {
    let thousand = if sep == ',' { '.' } else { ',' };
    let (whole, frac) = raw
        .rsplit_once(sep)
        .map(|(a, b)| (a, Some(b)))
        .unwrap_or((raw, None));
    let groups: Vec<_> = whole.split(thousand).collect();
    if groups.len() > 1
        && (groups[0].trim_start_matches('-').is_empty()
            || groups[0].trim_start_matches('-').len() > 3
            || groups[1..].iter().any(|s| s.len() != 3))
    {
        return fail("Agrupación de miles inválida");
    }
    let joined = groups.join("");
    let normalized = match frac {
        Some(f) => format!("{joined}{sep}{f}"),
        None => joined,
    };
    decimal(&normalized, scale, sep)
}
pub fn preview(s: &Store, v: &Value) -> Result<Value> {
    let path = Path::new(text(v, "path")?);
    sheets(path)?;
    let file = fs::read(path)?;
    let sheet = text(v, "sheet")?;
    let fingerprint = hash(format!("{}:{sheet}", hash(&file)).as_bytes());
    let c = s.conn()?;
    let duplicate: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM imports WHERE fingerprint=?1)",
        [&fingerprint],
        |r| r.get(0),
    )?;
    if duplicate {
        return fail("Esta hoja de este archivo ya se importó. Consulta su informe; no se repetirá la carga.");
    }
    let mut b = open_workbook_auto(path)?;
    let r = b.worksheet_range(sheet)?;
    let formulas = b.worksheet_formula(sheet)?;
    let mut seen_codes = HashSet::new();
    let mut seen_bars = HashSet::new();
    let mut out = vec![];
    let sep = match text(v, "decimal_separator")? {
        "," => ',',
        "." => '.',
        _ => return fail("Selecciona el separador decimal"),
    };
    let map = &v["mapping"];
    for field in ["name", "code", "price", "cost"] {
        if !map[field].as_u64().is_some_and(|n| n < r.width() as u64) {
            return fail("Asigna las columnas obligatorias: nombre, código y precio");
        }
    }
    let width = v["barcode_width"].as_u64().unwrap_or(0);
    if width > 32 {
        return fail("Longitud de código de barras inválida");
    }
    for (index, row) in r.rows().enumerate().skip(1) {
        if row
            .iter()
            .all(|c| matches!(c, Data::Empty) || cell(c).is_empty())
        {
            continue;
        }
        let read = |field: &str| -> Result<Option<&Data>> {
            match map[field].as_i64() {
                Some(n) if n >= 0 => Ok(row.get(n as usize)),
                _ => Ok(None),
            }
        };
        let strval =
            |field: &str| -> Result<String> { Ok(read(field)?.map(cell).unwrap_or_default()) };
        let parse_num = |field: &str, scale: u32| -> Result<i64> {
            let c = read(field)?;
            match c {
                Some(Data::Int(_) | Data::Float(_)) => decimal(&cell(c.unwrap()), scale, '.'),
                Some(c) => number(&cell(c), scale, sep),
                None => Ok(0),
            }
        };
        let result = (|| -> Result<Value> {
            let (start_row, start_col) = r.start().unwrap_or((0, 0));
            if (0..r.width()).any(|col| {
                formulas
                    .get_value((start_row + index as u32, start_col + col as u32))
                    .is_some_and(|f| !f.is_empty())
            }) {
                return fail("La fila contiene fórmulas; exporta valores antes de importar");
            }
            let name = strval("name")?;
            let code = strval("code")?;
            if name.is_empty() || code.is_empty() {
                return fail("Nombre y código son obligatorios");
            }
            let mut barcode = strval("barcode")?;
            if matches!(read("barcode")?, Some(Data::Float(_) | Data::Int(_)))
                && !barcode.is_empty()
            {
                if width == 0 {
                    return fail("Código de barras numérico: usa texto en Excel o indica su longitud para recuperar ceros iniciales");
                }
                if !barcode.bytes().all(|x| x.is_ascii_digit())
                    || barcode.len() > width as usize
                    || barcode.len() > 15
                {
                    return fail("Código numérico ambiguo o demasiado largo; conviértelo a texto en el archivo original");
                }
                barcode = format!("{:0>width$}", barcode, width = width as usize);
            }
            let price = parse_num("price", 2)?;
            let cost = parse_num("cost", 2)?;
            let optional_price = |field: &str| -> Result<Option<i64>> {
                if strval(field)?.is_empty() {
                    Ok(None)
                } else {
                    parse_num(field, 2).map(Some)
                }
            };
            let cash_price = optional_price("cash_price")?;
            let special_price = optional_price("special_price")?;
            let stock = parse_num("stock", 3)?;
            if price < 0
                || cost < 0
                || stock < 0
                || cash_price.is_some_and(|n| n < 0)
                || special_price.is_some_and(|n| n < 0)
            {
                return fail("Los precios, el coste y el saldo inicial deben ser positivos o cero");
            }
            let unit = strval("unit")?;
            let unit = if unit.is_empty() {
                "unidad"
            } else {
                unit.as_str()
            };
            if !["unidad", "kg"].contains(&unit) {
                return fail("Unidad no reconocida: usa unidad o kg");
            }
            if unit == "unidad" && stock % 1000 != 0 {
                return fail("Existencia fraccionaria para un producto por unidad");
            }
            if seen_codes.contains(&code) || (!barcode.is_empty() && seen_bars.contains(&barcode)) {
                return fail("Código o código de barras repetido en el archivo");
            }
            let exists: bool = c.query_row(
                "SELECT EXISTS(SELECT 1 FROM products WHERE code=?1 OR (barcode=?2 AND ?2!=''))",
                params![code, barcode],
                |r| r.get(0),
            )?;
            if exists {
                return fail(
                    "Ya existe un producto con ese código o código de barras; no se sustituirá",
                );
            }
            seen_codes.insert(code.clone());
            if !barcode.is_empty() {
                seen_bars.insert(barcode.clone());
            }
            Ok(
                json!({"name":name,"code":code,"barcode":barcode,"category":strval("category")?,"unit":unit,"price":price,"cash_price":cash_price,"special_price":special_price,"cost":cost,"stock":stock}),
            )
        })();
        out.push(match result{Ok(product)=>json!({"row":r.start().unwrap_or((0,0)).0 as usize+index+1,"product":product,"error":null}),Err(e)=>json!({"row":r.start().unwrap_or((0,0)).0 as usize+index+1,"product":null,"error":e.to_string()})});
    }
    let valid = out.iter().filter(|x| x["error"].is_null()).count();
    Ok(
        json!({"fingerprint":fingerprint,"filename":path.file_name().unwrap_or_default().to_string_lossy(),"sheet":sheet,"rows":out,"valid":valid,"invalid":out.len()-valid}),
    )
}
pub fn commit(s: &Store, p: &Value, confirmed: bool) -> Result<Value> {
    if !confirmed {
        return fail("Confirma la importación de las filas válidas");
    }
    if p["valid"].as_u64().unwrap_or(0) == 0 {
        return fail("No hay filas válidas para importar");
    }
    let mut c = s.conn()?;
    let t = c.transaction()?;
    let fingerprint = text(p, "fingerprint")?;
    let exists: bool = t.query_row(
        "SELECT EXISTS(SELECT 1 FROM imports WHERE fingerprint=?1)",
        [fingerprint],
        |r| r.get(0),
    )?;
    if exists {
        return fail("El archivo ya se importó; no se ha repetido la carga");
    }
    let iid = id();
    for row in p["rows"].as_array().ok_or("Vista previa inválida")? {
        if !row["error"].is_null() {
            continue;
        }
        let p = &row["product"];
        let pid = id();
        let barcode = text(p, "barcode")?;
        t.execute("INSERT INTO products(id,code,barcode,name,category,price,cash_price,special_price,cost,unit) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",params![pid,text(p,"code")?,if barcode.is_empty(){None}else{Some(barcode)},text(p,"name")?,text(p,"category")?,integer(p,"price")?,p["cash_price"].as_i64(),p["special_price"].as_i64(),integer(p,"cost")?,text(p,"unit")?])?;
        movement(
            &t,
            &pid,
            integer(p, "stock")?,
            "saldo inicial Nextar",
            "Importación de saldo inicial",
            &iid,
        )?;
    }
    t.execute(
        "INSERT INTO imports(id,fingerprint,filename,sheet,report) VALUES(?1,?2,?3,?4,?5)",
        params![
            iid,
            fingerprint,
            text(p, "filename")?,
            text(p, "sheet")?,
            p.to_string()
        ],
    )?;
    t.commit()?;
    Ok(json!({"id":iid,"imported":p["valid"],"skipped":p["invalid"]}))
}
