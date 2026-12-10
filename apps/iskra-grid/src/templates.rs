//! Templates (T5.9): household budget, invoice, timesheet and grade book. Our own design: plain
//! tables on paper, every total a formula, labels in the user's language.

use crate::i18n::tr;
use crate::model::{Border, Cell, Formula, HAlign, Pos, Style, Value, Workbook};

/// (id, title) of every template, in the order a gallery shows them.
pub fn all() -> [(&'static str, &'static str); 4] {
    [("budget", tr("Household budget")), ("invoice", tr("Invoice")), ("timesheet", tr("Timesheet")), ("gradebook", tr("Grade book"))]
}

/// A new workbook from a template id.
pub fn build(id: &str) -> Option<Workbook> {
    let mut b = B::new(all().iter().find(|t| t.0 == id)?.1);
    match id {
        "budget" => budget(&mut b),
        "invoice" => invoice(&mut b),
        "timesheet" => timesheet(&mut b),
        _ => gradebook(&mut b),
    }
    b.wb.recalc_all();
    Some(b.wb)
}

struct B {
    wb: Workbook,
    title: u32,
    head: u32,
    label: u32,
    bold: u32,
    money: u32,
    total: u32,
    pct: u32,
    num: u32,
    time: u32,
}

fn edge(top: bool) -> [Border; 4] {
    let line = Border { style: 1, color: 0x2A2622 };
    if top { [Border::default(), line, Border::default(), Border::default()] } else { [Border::default(), Border::default(), Border::default(), line] }
}

impl B {
    fn new(name: &str) -> B {
        let mut wb = Workbook::new();
        wb.sheets[0].name = name.to_string();
        wb.sheets[0].rows.set(0, Some(38.0));
        let mut st = |s: Style| wb.styles.intern(s);
        let title = st(Style { bold: true, size: 200, ..Style::default() });
        let head = st(Style { bold: true, fill: Some(0xE9E2D6), halign: HAlign::Center, borders: edge(false), ..Style::default() });
        let label = st(Style::default());
        let bold = st(Style { bold: true, ..Style::default() });
        let money = st(Style { numfmt: "#,##0.00".into(), ..Style::default() });
        let total = st(Style { bold: true, numfmt: "#,##0.00".into(), borders: edge(true), ..Style::default() });
        let pct = st(Style { numfmt: "0%".into(), ..Style::default() });
        let num = st(Style { numfmt: "0.00".into(), ..Style::default() });
        let time = st(Style { numfmt: "h:mm".into(), ..Style::default() });
        B { wb, title, head, label, bold, money, total, pct, num, time }
    }
    fn s(&mut self) -> &mut crate::model::Sheet {
        &mut self.wb.sheets[0]
    }
    fn put(&mut self, r: u32, c: u32, v: Value, style: u32) {
        self.s().load([(Pos::new(r, c), Cell { value: v, style })]);
    }
    fn text(&mut self, r: u32, c: u32, t: &str, style: u32) {
        self.put(r, c, Value::text(t), style);
    }
    fn num(&mut self, r: u32, c: u32, n: f64, style: u32) {
        self.put(r, c, Value::Num(n), style);
    }
    fn f(&mut self, r: u32, c: u32, src: &str, style: u32) {
        self.put(r, c, Value::Empty, style);
        self.s().load_formula(Pos::new(r, c), Formula::new(src.to_string()));
    }
    fn widths(&mut self, w: &[f64]) {
        for (i, w) in w.iter().enumerate() {
            self.s().cols.set(i as u32, Some(*w));
        }
    }
    fn heads(&mut self, row: u32, names: &[&str]) {
        for (i, n) in names.iter().enumerate() {
            self.text(row, i as u32, n, self.head);
        }
    }
}

fn budget(b: &mut B) {
    b.widths(&[220.0, 110.0, 110.0, 110.0]);
    b.text(0, 0, tr("Household budget"), b.title);
    b.heads(2, &[tr("Category"), tr("Planned"), tr("Actual"), tr("Difference")]);
    let (m, t, l) = (b.money, b.total, b.label);
    // Income, then expenses; a difference is actual minus planned.
    let mut block = |b: &mut B, head: &str, first: u32, rows: &[(&str, f64, f64)], total: &str| -> u32 {
        b.text(first, 0, head, b.bold);
        for (i, (n, p, a)) in rows.iter().enumerate() {
            let r = first + 1 + i as u32;
            b.text(r, 0, n, l);
            b.num(r, 1, *p, m);
            b.num(r, 2, *a, m);
            b.f(r, 3, &format!("C{0}-B{0}", r + 1), m);
        }
        let end = first + rows.len() as u32 + 1;
        b.text(end, 0, total, t);
        for c in 1..3u32 {
            let col = (b'A' + c as u8) as char;
            b.f(end, c, &format!("SUM({col}{}:{col}{})", first + 2, end), t);
        }
        b.f(end, 3, &format!("C{0}-B{0}", end + 1), t);
        end
    };
    let income = block(b, tr("Income"), 3, &[(tr("Salary"), 6500.0, 6500.0), (tr("Other income"), 400.0, 250.0)], tr("Total income"));
    let spend = block(
        b,
        tr("Expenses"),
        income + 2,
        &[(tr("Rent"), 2200.0, 2200.0), (tr("Utilities"), 480.0, 512.40), (tr("Food"), 1400.0, 1523.75), (tr("Transport"), 350.0, 298.20), (tr("Insurance"), 260.0, 260.0), (tr("Leisure"), 300.0, 340.15)],
        tr("Total expenses"),
    );
    let r = spend + 2;
    b.text(r, 0, tr("Balance"), t);
    b.f(r, 1, &format!("B{}-B{}", income + 1, spend + 1), t);
    b.f(r, 2, &format!("C{}-C{}", income + 1, spend + 1), t);
    b.f(r, 3, &format!("C{0}-B{0}", r + 1), t);
}

fn invoice(b: &mut B) {
    b.widths(&[250.0, 70.0, 110.0, 120.0]);
    b.text(0, 0, tr("Invoice"), b.title);
    b.text(2, 0, tr("Invoice number"), b.bold);
    b.text(2, 1, "INV-0001", b.label);
    b.text(3, 0, tr("Date"), b.bold);
    b.text(4, 0, tr("Bill to"), b.bold);
    b.heads(6, &[tr("Description"), tr("Quantity"), tr("Unit price"), tr("Amount")]);
    let (m, l) = (b.money, b.label);
    let items = [(tr("Consulting"), 12.0, 150.0), (tr("Design work"), 8.0, 120.0), (tr("Hosting"), 1.0, 49.0)];
    for r in 7..13u32 {
        match items.get(r as usize - 7) {
            Some((n, q, p)) => {
                b.text(r, 0, n, l);
                b.num(r, 1, *q, l);
                b.num(r, 2, *p, m);
            }
            None => {}
        }
        // Empty lines stay empty until they are filled in.
        b.f(r, 3, &format!("IF(B{0}=\"\",\"\",B{0}*C{0})", r + 1), m);
    }
    let t = b.total;
    b.text(14, 2, tr("Subtotal"), b.bold);
    b.f(14, 3, "SUM(D8:D13)", m);
    b.text(15, 2, tr("VAT rate"), b.bold);
    b.num(15, 3, 0.23, b.pct);
    b.text(16, 2, tr("VAT"), b.bold);
    b.f(16, 3, "D15*D16", m);
    b.text(17, 2, tr("Total due"), t);
    b.f(17, 3, "D15+D17", t);
}

fn timesheet(b: &mut B) {
    b.widths(&[150.0, 90.0, 90.0, 90.0, 90.0]);
    b.text(0, 0, tr("Timesheet"), b.title);
    b.text(2, 0, tr("Employee"), b.bold);
    b.text(3, 0, tr("Week"), b.bold);
    b.heads(5, &[tr("Day"), tr("From"), tr("To"), tr("Break (h)"), tr("Hours")]);
    let (n, t, l, tm) = (b.num, b.total, b.label, b.time);
    let days = [(tr("Monday"), Some((8.0, 16.5, 0.5))), (tr("Tuesday"), Some((8.0, 17.0, 1.0))), (tr("Wednesday"), Some((9.0, 17.5, 0.5))), (tr("Thursday"), Some((8.0, 16.0, 0.5))), (tr("Friday"), Some((8.0, 15.0, 0.5))), (tr("Saturday"), None), (tr("Sunday"), None)];
    for (i, (d, h)) in days.iter().enumerate() {
        let r = 6 + i as u32;
        b.text(r, 0, d, l);
        if let Some((from, to, brk)) = h {
            b.num(r, 1, from / 24.0, tm);
            b.num(r, 2, to / 24.0, tm);
            b.num(r, 3, *brk, n);
        }
        b.f(r, 4, &format!("IF(B{0}=\"\",\"\",(C{0}-B{0})*24-D{0})", r + 1), n);
    }
    b.text(14, 3, tr("Total hours"), t);
    b.f(14, 4, "SUM(E7:E13)", t);
    b.text(15, 3, tr("Rate per hour"), b.bold);
    b.num(15, 4, 40.0, b.money);
    b.text(16, 3, tr("Pay"), t);
    b.f(16, 4, "E15*E16", b.total);
}

fn gradebook(b: &mut B) {
    b.widths(&[150.0, 100.0, 100.0, 100.0, 90.0, 70.0]);
    b.text(0, 0, tr("Grade book"), b.title);
    b.heads(2, &[tr("Student"), tr("Homework"), tr("Midterm"), tr("Final exam"), tr("Total"), tr("Grade")]);
    b.text(3, 0, tr("Weight"), b.bold);
    for (c, w) in [(1, 0.3), (2, 0.3), (3, 0.4)] {
        b.num(3, c, w, b.pct);
    }
    let (n, l) = (b.num, b.label);
    let students = [("Anna", [92.0, 88.0, 95.0]), ("Bartek", [75.0, 80.0, 70.0]), ("Celina", [88.0, 92.0, 90.0]), ("Dawid", [60.0, 55.0, 65.0]), ("Ewa", [95.0, 100.0, 98.0]), ("Filip", [70.0, 65.0, 80.0])];
    for (i, (name, sc)) in students.iter().enumerate() {
        let r = 4 + i as u32;
        b.text(r, 0, name, l);
        for (c, v) in sc.iter().enumerate() {
            b.num(r, c as u32 + 1, *v, l);
        }
        let q = r + 1;
        b.f(r, 4, &format!("ROUND(B{q}*B$4+C{q}*C$4+D{q}*D$4,1)"), n);
        b.f(r, 5, &format!("IF(E{q}>=90,\"A\",IF(E{q}>=80,\"B\",IF(E{q}>=70,\"C\",IF(E{q}>=60,\"D\",\"F\"))))"), l);
    }
    b.text(11, 3, tr("Class average"), b.total);
    b.f(11, 4, "AVERAGE(E5:E10)", b.total);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::Locale;

    /// What each template's totals show in the PDF, in the English locale.
    const TOTALS: [(&str, &[&str]); 4] = [
        ("budget", &["6,900.00", "6,750.00", "4,990.00", "5,134.50", "1,910.00", "1,615.50"]),
        ("invoice", &["2,809.00", "646.07", "3,455.07"]),
        ("timesheet", &["38.00", "1,520.00"]),
        ("gradebook", &["81.20"]),
    ];

    #[test]
    fn every_template_prints_its_totals() {
        let mut fs = cosmic_text::FontSystem::new();
        for (id, totals) in TOTALS {
            let wb = build(id).unwrap();
            let bytes = crate::print::pdf(&wb, &Locale::EN, &mut fs).unwrap();
            let doc = crate::pdfread::Doc::from_bytes(bytes).unwrap();
            let text: String = (0..doc.len()).map(|p| doc.text(p)).collect::<Vec<_>>().join("\n");
            for t in totals {
                assert!(text.contains(t), "{id}: {t} is not in the PDF text:\n{text}");
            }
        }
    }

    #[test]
    fn templates_survive_a_save() {
        for (id, _) in all() {
            let wb = build(id).unwrap();
            let back = crate::io::xlsx::read(&crate::io::xlsx::write(&wb).unwrap()).unwrap();
            assert_eq!(back.sheets[0].used(), wb.sheets[0].used(), "{id}");
        }
    }

    /// `cargo test -- --ignored template_pages`: writes each template's PDF pages as PNGs to
    /// $SHOTS (default /var/tmp/tpl-shots) for a look by eye.
    #[test]
    #[ignore]
    fn template_pages() {
        let dir = std::path::PathBuf::from(std::env::var("SHOTS").unwrap_or("/var/tmp/tpl-shots".into()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut fs = cosmic_text::FontSystem::new();
        for (id, _) in all() {
            let bytes = crate::print::pdf(&build(id).unwrap(), &Locale::EN, &mut fs).unwrap();
            std::fs::write(dir.join(format!("{id}.pdf")), &bytes).unwrap();
            let doc = crate::pdfread::Doc::from_bytes(bytes).unwrap();
            for p in 0..doc.len() {
                let (w, h, rgba) = doc.render(p, 1.5, false).unwrap();
                tiny_skia::Pixmap::from_vec(rgba, tiny_skia::IntSize::from_wh(w, h).unwrap()).unwrap().save_png(dir.join(format!("{id}-{}.png", p + 1))).unwrap();
            }
        }
    }
}
