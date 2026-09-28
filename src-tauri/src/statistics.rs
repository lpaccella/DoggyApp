use crate::db::{fail, line_total, valid_date, Result, Store};
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};

/// Quantities are the stored integer count of thousandths of a unit or kg.
/// Sales use the cash session's business date, with local timestamp fallback.
/// Returns use their local registration date; reversed returns are excluded.
pub fn products(store: &Store, payload: &Value) -> Result<Value> {
    let from = payload["from_date"].as_str().ok_or("Falta la fecha inicial")?;
    let to = payload["to_date"].as_str().ok_or("Falta la fecha final")?;
    if !valid_date(from) || !valid_date(to) || from > to {
        return fail("El rango de fechas no es válido");
    }
    let c = store.conn()?;
    let mut products = BTreeMap::<String, (String, String, String, bool, i128, i128)>::new();
    {
        let mut stmt = c.prepare("SELECT id,code,name,unit,active FROM products")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, i64>(4)? == 1)))?;
        for row in rows {
            let (id, code, name, unit, active) = row?;
            products.insert(id, (code, name, unit, active, 0, 0));
        }
    }
    {
        let mut stmt = c.prepare("SELECT sl.product_id,sl.quantity FROM sale_lines sl JOIN sales s ON s.id=sl.sale_id LEFT JOIN cash_sessions cs ON cs.id=s.session_id WHERE COALESCE(cs.business_date,date(s.created_at,'localtime')) BETWEEN ?1 AND ?2")?;
        let rows = stmt.query_map(params![from, to], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
        for row in rows {
            let (id, quantity) = row?;
            if let Some(product) = products.get_mut(&id) {
                product.4 += i128::from(quantity);
            }
        }
    }
    {
        let mut stmt = c.prepare("SELECT sl.product_id,rl.quantity FROM return_lines rl JOIN returns r ON r.id=rl.return_id JOIN sale_lines sl ON sl.id=rl.sale_line_id WHERE date(r.created_at,'localtime') BETWEEN ?1 AND ?2 AND NOT EXISTS (SELECT 1 FROM return_reversals rr WHERE rr.return_id=r.id)")?;
        let rows = stmt.query_map(params![from, to], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
        for row in rows {
            let (id, quantity) = row?;
            if let Some(product) = products.get_mut(&id) {
                product.5 += i128::from(quantity);
            }
        }
    }
    let mut sold = Vec::new();
    let mut without_sales = Vec::new();
    for (id, (code, name, unit, active, sold_quantity, returned_quantity)) in products {
        let row = json!({"product_id":id,"code":code,"name":name,"unit":unit,"active":active,"sold_quantity":sold_quantity.to_string(),"returned_quantity":returned_quantity.to_string()});
        if sold_quantity > 0 {
            sold.push(row);
        } else if active {
            without_sales.push(row);
        }
    }
    sold.sort_by(|a, b| b["sold_quantity"].as_str().unwrap().parse::<i128>().unwrap().cmp(&a["sold_quantity"].as_str().unwrap().parse::<i128>().unwrap()).then_with(|| a["name"].as_str().cmp(&b["name"].as_str())));
    without_sales.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    Ok(json!({"from_date":from,"to_date":to,"sold":sold,"without_sales":without_sales}))
}

#[derive(Default, Clone)]
struct Totals {
    net_sales: i128,
    net_cost: i128,
    unknown_cost_lines: i64,
}

impl Totals {
    fn add(&mut self, revenue: i64, cost: Option<i64>, unknown_cost_lines: i64) {
        self.net_sales += i128::from(revenue);
        if let Some(cost) = cost {
            self.net_cost += i128::from(cost);
        }
        self.unknown_cost_lines += unknown_cost_lines;
    }

    fn value(&self) -> Value {
        json!({
            "net_sales_cents": self.net_sales.to_string(),
            "net_profit_cents": if self.unknown_cost_lines == 0 {
                Value::String((self.net_sales - self.net_cost).to_string())
            } else {
                Value::Null
            },
            "profit_complete": self.unknown_cost_lines == 0,
            "unknown_cost_lines": self.unknown_cost_lines.abs(),
        })
    }
}

struct Sale {
    id: String,
    total: i64,
    date: String,
    shift: Option<String>,
}

struct SaleLine {
    quantity: i64,
    cost: Option<i64>,
}

struct ReturnLine {
    id: String,
    sale_line_id: String,
    date: String,
    shift: Option<String>,
    quantity: i64,
    refund: i64,
    sold_quantity: i64,
    cost: Option<i64>,
}

pub fn calculate(store: &Store) -> Result<Value> {
    let c = store.conn()?;
    // CURRENT_TIMESTAMP is UTC; localtime matches how the UI renders those timestamps.
    // Sales use their session's business date when present; legacy sales fall back to local date.
    let sales: Vec<Sale> = {
        let mut stmt = c.prepare(
            "SELECT s.id,s.total,COALESCE(cs.business_date,date(s.created_at,'localtime')),cs.shift \
             FROM sales s LEFT JOIN cash_sessions cs ON cs.id=s.session_id \
             ORDER BY s.created_at,s.rowid",
        )?;
        let rows = stmt
            .query_map([], |row| {
                Ok(Sale {
                    id: row.get(0)?,
                    total: row.get(1)?,
                    date: row.get(2)?,
                    shift: row.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        rows
    };

    let mut daily: BTreeMap<(String, String), Totals> = BTreeMap::new();
    let mut weekly: BTreeMap<String, Totals> = BTreeMap::new();
    let mut monthly: BTreeMap<String, Totals> = BTreeMap::new();
    let mut semesters: BTreeMap<String, Totals> = BTreeMap::new();
    let mut yearly: BTreeMap<String, Totals> = BTreeMap::new();

    for sale in sales {
        let sale_lines: Vec<SaleLine> = {
            let mut stmt =
                c.prepare("SELECT quantity,cost FROM sale_lines WHERE sale_id=?1 ORDER BY rowid")?;
            let rows = stmt
                .query_map([&sale.id], |row| {
                    Ok(SaleLine {
                        quantity: row.get(0)?,
                        cost: row.get(1)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
            rows
        };
        let mut cost_total = 0_i64;
        let mut unknown_cost_lines = 0;
        let mut costs_known = true;
        for line in sale_lines {
            match line.cost {
                Some(cost) if costs_known => {
                    cost_total = cost_total
                        .checked_add(line_total(cost, line.quantity)?)
                        .ok_or("Coste de venta fuera de rango")?;
                }
                None => {
                    unknown_cost_lines += 1;
                    costs_known = false;
                }
                _ => {}
            }
        }
        add_event(
            &sale.date,
            sale.shift.as_deref(),
            sale.total,
            costs_known.then_some(cost_total),
            unknown_cost_lines,
            &mut daily,
            &mut weekly,
            &mut monthly,
            &mut semesters,
            &mut yearly,
        )?;
    }

    // Returns have no session reference, so use processing date and the original sale shift.
    let returns: Vec<ReturnLine> = {
        let mut stmt = c.prepare(
            "SELECT rl.id,rl.sale_line_id,date(r.created_at,'localtime'),cs.shift,rl.quantity,rl.total, \
                    sl.quantity,sl.cost \
             FROM return_lines rl \
             JOIN returns r ON r.id=rl.return_id \
             JOIN sale_lines sl ON sl.id=rl.sale_line_id \
             JOIN sales s ON s.id=sl.sale_id \
             LEFT JOIN cash_sessions cs ON cs.id=s.session_id \
             ORDER BY r.created_at,r.rowid,rl.rowid",
        )?;
        let rows = stmt
            .query_map([], |row| {
                Ok(ReturnLine {
                    id: row.get(0)?,
                    sale_line_id: row.get(1)?,
                    date: row.get(2)?,
                    shift: row.get(3)?,
                    quantity: row.get(4)?,
                    refund: row.get(5)?,
                    sold_quantity: row.get(6)?,
                    cost: row.get(7)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        rows
    };
    let mut returned_before = HashMap::<String, i64>::new();
    let mut return_costs = HashMap::<String, Option<i64>>::new();
    for line in returns {
        let prior = returned_before
            .get(&line.sale_line_id)
            .copied()
            .unwrap_or(0);
        let cumulative = prior
            .checked_add(line.quantity)
            .ok_or("Cantidad devuelta fuera de rango")?;
        returned_before.insert(line.sale_line_id.clone(), cumulative);
        let cost_refund = match line.cost {
            Some(cost) => {
                let original_cost = line_total(cost, line.sold_quantity)?;
                let before = allocate(original_cost, prior, line.sold_quantity);
                let after = allocate(original_cost, cumulative, line.sold_quantity);
                Some(before - after)
            }
            None => None,
        };
        return_costs.insert(line.id.clone(), cost_refund);
        add_event(
            &line.date,
            line.shift.as_deref(),
            -line.refund,
            cost_refund,
            i64::from(line.cost.is_none()),
            &mut daily,
            &mut weekly,
            &mut monthly,
            &mut semesters,
            &mut yearly,
        )?;
    }

    let reversals: Vec<(String,String,Option<String>,i64)> = {
        let mut stmt = c.prepare(
            "SELECT rl.id,date(rr.created_at,'localtime'),cs.shift,rl.total \
             FROM return_reversals rr JOIN returns r ON r.id=rr.return_id \
             JOIN return_lines rl ON rl.return_id=r.id \
             JOIN sale_lines sl ON sl.id=rl.sale_line_id \
             JOIN sales s ON s.id=sl.sale_id \
             LEFT JOIN cash_sessions cs ON cs.id=s.session_id \
             ORDER BY rr.created_at,rr.rowid,rl.rowid",
        )?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?)))?
            .collect::<rusqlite::Result<_>>()?;
        rows
    };
    for (line_id,date,shift,refund) in reversals {
        let cost_refund = *return_costs.get(&line_id).ok_or("Línea de reversión sin devolución")?;
        add_event(
            &date,
            shift.as_deref(),
            refund,
            cost_refund.map(|cost| -cost),
            if cost_refund.is_none() { -1 } else { 0 },
            &mut daily,
            &mut weekly,
            &mut monthly,
            &mut semesters,
            &mut yearly,
        )?;
    }

    Ok(json!({
        "daily": daily_rows(daily)?,
        "weekly": period_rows(weekly, Period::Week)?,
        "monthly": period_rows(monthly, Period::Month)?,
        "semesters": period_rows(semesters, Period::Semester)?,
        "yearly": period_rows(yearly, Period::Year)?,
    }))
}

/// Live sales/profit for the two named shifts of a business date, using the
/// same sale, return and reversal attribution as `calculate`. Historical
/// entries without a known shift cannot be assigned to either turn and are
/// excluded. Closed cash figures are the values saved at closing, not a
/// recalculation from later movements or return compensations.
pub fn business_day_summary(store: &Store, business_date: &str) -> Result<Value> {
    if !valid_date(business_date) {
        return fail("La fecha comercial no es válida");
    }

    let statistics = calculate(store)?;
    let daily = statistics["daily"].as_array().ok_or("Estadísticas diarias inválidas")?;
    let c = store.conn()?;
    let mut net_sales = 0_i128;
    let mut net_profit = 0_i128;
    let mut unknown_cost_lines = 0_i64;
    let mut shifts = Vec::with_capacity(2);

    for shift in ["manana", "tarde"] {
        let financial = daily.iter().find(|row| {
            row["start"] == business_date && row["shift"] == shift
        });
        let shift_sales = match financial {
            Some(row) => row["net_sales_cents"].as_str().ok_or("Ventas inválidas")?.parse::<i128>()?,
            None => 0,
        };
        let shift_profit = match financial {
            Some(row) => row["net_profit_cents"].as_str().map(str::parse::<i128>).transpose()?,
            None => Some(0),
        };
        let shift_unknown = financial
            .map(|row| row["unknown_cost_lines"].as_i64().ok_or("Costes desconocidos inválidos"))
            .transpose()?
            .unwrap_or(0);
        net_sales += shift_sales;
        unknown_cost_lines += shift_unknown;
        if let Some(profit) = shift_profit {
            net_profit += profit;
        }

        let session: Option<(Option<String>, Option<i64>, Option<i64>)> = c
            .query_row(
                "SELECT closed_at,expected,counted FROM cash_sessions WHERE business_date=?1 AND shift=?2",
                params![business_date, shift],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let (session_status, cash) = match session {
            None => ("absent", Value::Null),
            Some((None, _, _)) => ("open", Value::Null),
            Some((Some(_), expected, counted)) => {
                let difference = expected.zip(counted).map(|(expected, counted)| {
                    (i128::from(counted) - i128::from(expected)).to_string()
                });
                ("closed", json!({
                    "expected_cents": expected.map(|value| value.to_string()),
                    "counted_cents": counted.map(|value| value.to_string()),
                    "difference_cents": difference,
                }))
            }
        };
        shifts.push(json!({
            "shift": shift,
            "session_status": session_status,
            "net_sales_cents": shift_sales.to_string(),
            "net_profit_cents": shift_profit.map(|value| value.to_string()),
            "profit_complete": shift_unknown == 0,
            "unknown_cost_lines": shift_unknown,
            "cash": cash,
        }));
    }

    Ok(json!({
        "business_date": business_date,
        "manana": shifts.remove(0),
        "tarde": shifts.remove(0),
        "total": {
            "net_sales_cents": net_sales.to_string(),
            "net_profit_cents": if unknown_cost_lines == 0 { Some(net_profit.to_string()) } else { None },
            "profit_complete": unknown_cost_lines == 0,
            "unknown_cost_lines": unknown_cost_lines,
        },
    }))
}

fn allocate(total: i64, quantity: i64, sold_quantity: i64) -> i64 {
    ((i128::from(total) * i128::from(quantity) + i128::from(sold_quantity / 2))
        / i128::from(sold_quantity)) as i64
}

fn add_event(
    date: &str,
    shift: Option<&str>,
    revenue: i64,
    cost: Option<i64>,
    unknown_cost_lines: i64,
    daily: &mut BTreeMap<(String, String), Totals>,
    weekly: &mut BTreeMap<String, Totals>,
    monthly: &mut BTreeMap<String, Totals>,
    semesters: &mut BTreeMap<String, Totals>,
    yearly: &mut BTreeMap<String, Totals>,
) -> Result<()> {
    let (year, month, day) = parse_date(date)?;
    let day_key = format!("{year:04}-{month:02}-{day:02}");
    let day_shift = shift.unwrap_or("").to_string();
    let week_key =
        format_date(days_from_civil(year, month, day) - weekday_monday0(year, month, day));
    let month_key = format!("{year:04}-{month:02}-01");
    let semester_key = format!("{year:04}-{:02}-01", if month <= 6 { 1 } else { 7 });
    let year_key = format!("{year:04}-01-01");

    daily
        .entry((day_key, day_shift))
        .or_default()
        .add(revenue, cost, unknown_cost_lines);
    weekly
        .entry(week_key)
        .or_default()
        .add(revenue, cost, unknown_cost_lines);
    monthly
        .entry(month_key)
        .or_default()
        .add(revenue, cost, unknown_cost_lines);
    semesters
        .entry(semester_key)
        .or_default()
        .add(revenue, cost, unknown_cost_lines);
    yearly
        .entry(year_key)
        .or_default()
        .add(revenue, cost, unknown_cost_lines);
    Ok(())
}

fn daily_rows(periods: BTreeMap<(String, String), Totals>) -> Result<Vec<Value>> {
    periods
        .into_iter()
        .map(|((start, shift), totals)| {
            let (year, month, day) = parse_date(&start)?;
            let mut value = totals.value();
            value["start"] = json!(start);
            value["end_exclusive"] = json!(format_date(days_from_civil(year, month, day) + 1));
            value["shift"] = if shift.is_empty() {
                Value::Null
            } else {
                json!(shift)
            };
            Ok(value)
        })
        .collect()
}

#[derive(Clone, Copy)]
enum Period {
    Week,
    Month,
    Semester,
    Year,
}

fn period_rows(periods: BTreeMap<String, Totals>, period: Period) -> Result<Vec<Value>> {
    periods
        .into_iter()
        .map(|(start, totals)| {
            let (year, month, day) = parse_date(&start)?;
            let end = match period {
                Period::Week => format_date(days_from_civil(year, month, day) + 7),
                Period::Month => {
                    if month == 12 {
                        format!("{:04}-01-01", year + 1)
                    } else {
                        format!("{year:04}-{:02}-01", month + 1)
                    }
                }
                Period::Semester => {
                    if month == 1 {
                        format!("{year:04}-07-01")
                    } else {
                        format!("{:04}-01-01", year + 1)
                    }
                }
                Period::Year => format!("{:04}-01-01", year + 1),
            };
            let mut value = totals.value();
            value["start"] = json!(start);
            value["end_exclusive"] = json!(end);
            Ok(value)
        })
        .collect()
}

fn parse_date(date: &str) -> Result<(i64, i64, i64)> {
    let mut parts = date.split('-');
    let year = parts.next().ok_or("Fecha inválida")?.parse::<i64>()?;
    let month = parts.next().ok_or("Fecha inválida")?.parse::<i64>()?;
    let day = parts.next().ok_or("Fecha inválida")?.parse::<i64>()?;
    if parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return fail("Fecha inválida en las estadísticas");
    }
    Ok((year, month, day))
}

fn weekday_monday0(year: i64, month: i64, day: i64) -> i64 {
    (days_from_civil(year, month, day) + 3).rem_euclid(7)
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = year - i64::from(month <= 2);
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let adjusted_month = month + if month > 2 { -3 } else { 9 };
    let day_of_year = (153 * adjusted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146097 + day_of_era - 719468
}

fn format_date(days: i64) -> String {
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let day_of_era = z - era * 146097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36524 - day_of_era / 146096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}
