use crate::model::{Doc, ErrKind, Pos, Value, parse_input};

fn n(x: f64) -> Value {
    Value::Num(x)
}
fn t(x: &str) -> Value {
    Value::text(x)
}
fn e(k: ErrKind) -> Value {
    Value::Err(k)
}

/// A sheet with data in A:E, the clock fixed at 2024-06-15 10:30.
fn fixture() -> Doc {
    let mut d = Doc::new();
    d.wb.now = Some(45458.4375);
    let data = [
        ("A1", "1"), ("A2", "2"), ("A3", "3"), ("A4", "4"), ("A5", "5"),
        ("B1", "a"), ("B2", "b"), ("B3", "c"), ("B4", "a"), ("B5", "d"),
        ("C1", "10"), ("C2", "20"), ("C3", "30"), ("C4", "40"), ("C5", "50"),
        ("D1", "Hello World"), ("D2", "  too   many  spaces "), ("D3", "text"), ("D4", "12"), ("D5", "TRUE"),
        ("E1", "45322"), ("E2", "45658"),
    ];
    for (a, v) in data {
        let op = d.set_input(0, Pos::parse(a).unwrap(), parse_input(v, '.')).unwrap();
        d.exec(vec![op]);
    }
    // D4 is the text "12", not a number, and D5 the text "TRUE".
    let op = d.set_input(0, Pos::parse("D4").unwrap(), crate::model::Input::Value(t("12"), None)).unwrap();
    d.exec(vec![op]);
    let op = d.set_input(0, Pos::parse("D5").unwrap(), crate::model::Input::Value(t("TRUE"), None)).unwrap();
    d.exec(vec![op]);
    d
}

fn set(d: &mut Doc, cell: &str, text: &str) {
    if let Some(op) = d.set_input(0, Pos::parse(cell).unwrap(), parse_input(text, '.')) {
        d.exec(vec![op]);
    }
}

fn get(d: &Doc, cell: &str) -> Value {
    d.wb.sheets[0].value(Pos::parse(cell).unwrap()).clone()
}

fn check(cases: &[(&str, Value)]) {
    let mut d = fixture();
    for (f, want) in cases {
        set(&mut d, "H1", &format!("={f}"));
        let got = get(&d, "H1");
        let ok = match (&got, want) {
            (Value::Num(a), Value::Num(b)) => (a - b).abs() <= 1e-9 * b.abs().max(1.0),
            _ => got == *want,
        };
        assert!(ok, "={f}: got {got:?}, want {want:?}");
    }
}

#[test]
fn operators_and_precedence() {
    check(&[
        ("1+2*3", n(7.0)),
        ("(1+2)*3", n(9.0)),
        ("-2^2", n(4.0)),
        ("2^3^2", n(64.0)),
        ("2^-1", n(0.5)),
        ("50%", n(0.5)),
        ("10/4", n(2.5)),
        ("1/0", e(ErrKind::Div0)),
        ("0^0", e(ErrKind::Num)),
        ("\"a\"&\"b\"&1", t("ab1")),
        ("1/3&\"\"", t("0.333333333333333")),
        ("1=1", Value::Bool(true)),
        ("\"a\"=\"A\"", Value::Bool(true)),
        ("\"a\"<\"b\"", Value::Bool(true)),
        ("1<\"a\"", Value::Bool(true)),
        ("TRUE>5", Value::Bool(true)),
        ("1<>2", Value::Bool(true)),
        ("\"3\"+4", n(7.0)),
        ("\"x\"+1", e(ErrKind::Value)),
        ("A1+A2", n(3.0)),
        ("0.1+0.2-0.3", n(0.0)),
        ("#N/A", e(ErrKind::Na)),
        ("NOSUCH(1)", e(ErrKind::Name)),
        ("nosuchname", e(ErrKind::Name)),
        ("Sheet9!A1", e(ErrKind::Ref)),
        ("Sheet1!A1+1", n(2.0)),
        ("'Sheet1'!A1", n(1.0)),
        ("H9", n(0.0)),
    ]);
}

#[test]
fn math_and_counting() {
    check(&[
        ("SUM(A1:A5)", n(15.0)),
        ("SUM(A1:A5, 10, \"5\", TRUE)", n(31.0)),
        ("SUM(B1:B5)", n(0.0)),
        ("SUM(A:A)", n(15.0)),
        ("SUM(A1:A2, C1)", n(13.0)),
        ("SUM(\"x\")", e(ErrKind::Value)),
        ("AVERAGE(A1:A5)", n(3.0)),
        ("AVERAGE(B1:B5)", e(ErrKind::Div0)),
        ("MIN(A1:A5, 0)", n(0.0)),
        ("MAX(A1:A5)", n(5.0)),
        ("MAX(B1:B5)", n(0.0)),
        ("COUNT(A1:E5)", n(12.0)),
        ("COUNTA(A1:E5)", n(22.0)),
        ("COUNTBLANK(A1:E5)", n(3.0)),
        ("PRODUCT(A1:A5)", n(120.0)),
        ("SUMPRODUCT(A1:A5, C1:C5)", n(550.0)),
        ("SUMPRODUCT((A1:A5>2)*C1:C5)", n(120.0)),
        ("SUMPRODUCT(--(B1:B5=\"a\"), A1:A5)", n(5.0)),
        ("ROUND(2.5,0)", n(3.0)),
        ("ROUND(-2.5,0)", n(-3.0)),
        ("ROUND(1.005,2)", n(1.01)),
        ("ROUND(1234.567,-2)", n(1200.0)),
        ("ROUNDUP(1.21,1)", n(1.3)),
        ("ROUNDDOWN(-1.29,1)", n(-1.2)),
        ("INT(-1.5)", n(-2.0)),
        ("MOD(10,3)", n(1.0)),
        ("MOD(-3,2)", n(1.0)),
        ("MOD(3,-2)", n(-1.0)),
        ("MOD(1,0)", e(ErrKind::Div0)),
        ("ABS(-3)", n(3.0)),
        ("POWER(2,10)", n(1024.0)),
        ("SQRT(16)", n(4.0)),
        ("SQRT(-1)", e(ErrKind::Num)),
        ("MEDIAN(A1:A5, 100)", n(3.5)),
        ("MODE(1,2,2,3,3,3)", n(3.0)),
        ("MODE(1,2,3)", e(ErrKind::Na)),
        ("STDEV(2,4,4,4,5,5,7,9)", n(2.138089935299395)),
        ("VAR(2,4,4,4,5,5,7,9)", n(4.571428571428571)),
        ("LARGE(A1:A5,2)", n(4.0)),
        ("SMALL(A1:A5,2)", n(2.0)),
        ("LARGE(A1:A5,9)", e(ErrKind::Num)),
        ("RANK(3,A1:A5)", n(3.0)),
        ("RANK(3,A1:A5,1)", n(3.0)),
    ]);
}

#[test]
fn conditional_sums_and_counts() {
    check(&[
        ("SUMIF(A1:A5,\">2\")", n(12.0)),
        ("SUMIF(B1:B5,\"a\",C1:C5)", n(50.0)),
        ("SUMIF(B1:B5,\"<>a\",C1:C5)", n(100.0)),
        ("SUMIF(B1:B5,\"?\",A1:A5)", n(15.0)),
        ("COUNTIF(B1:B5,\"a\")", n(2.0)),
        ("COUNTIF(B1:B5,\"A\")", n(2.0)),
        ("COUNTIF(A1:A5,\">=3\")", n(3.0)),
        ("COUNTIF(A1:A5,3)", n(1.0)),
        ("COUNTIF(D1:D5,\"*o*\")", n(2.0)),
        ("COUNTIFS(A1:A5,\">1\",C1:C5,\"<50\")", n(3.0)),
        ("SUMIFS(C1:C5,A1:A5,\">1\",B1:B5,\"a\")", n(40.0)),
        ("AVERAGEIF(A1:A5,\">2\")", n(4.0)),
        ("AVERAGEIFS(C1:C5,B1:B5,\"a\")", n(25.0)),
        ("AVERAGEIF(A1:A5,\">9\")", e(ErrKind::Div0)),
        ("SUMIF(A1:A5,\">2\",C1)", n(120.0)),
    ]);
}

#[test]
fn logic() {
    check(&[
        ("IF(A1=1,\"y\",\"n\")", t("y")),
        ("IF(A1=2,\"y\")", Value::Bool(false)),
        ("IF(TRUE,1,1/0)", n(1.0)),
        ("IF(\"x\",1,2)", e(ErrKind::Value)),
        ("IFS(A1>5,\"big\",A1>0,\"small\")", t("small")),
        ("IFS(A1>5,\"big\")", e(ErrKind::Na)),
        ("IFERROR(1/0,\"oops\")", t("oops")),
        ("IFERROR(5,\"oops\")", n(5.0)),
        ("IFNA(NA(),\"none\")", t("none")),
        ("IFNA(1/0,\"none\")", e(ErrKind::Div0)),
        ("AND(TRUE,A1=1,3>2)", Value::Bool(true)),
        ("AND(A1:A5>0)", Value::Bool(true)),
        ("OR(FALSE,A1=2)", Value::Bool(false)),
        ("NOT(A1=1)", Value::Bool(false)),
        ("XOR(TRUE,TRUE,TRUE)", Value::Bool(true)),
        ("SWITCH(A2,1,\"one\",2,\"two\",\"other\")", t("two")),
        ("SWITCH(9,1,\"one\",\"other\")", t("other")),
        ("SWITCH(9,1,\"one\")", e(ErrKind::Na)),
        ("CHOOSE(2,\"a\",\"b\",\"c\")", t("b")),
        ("CHOOSE(4,\"a\",\"b\")", e(ErrKind::Value)),
        ("ISBLANK(H9)", Value::Bool(true)),
        ("ISNUMBER(A1)", Value::Bool(true)),
        ("ISNUMBER(D4)", Value::Bool(false)),
        ("ISTEXT(B1)", Value::Bool(true)),
        ("ISERROR(1/0)", Value::Bool(true)),
        ("ISERROR(1)", Value::Bool(false)),
    ]);
}

#[test]
fn lookup() {
    check(&[
        ("VLOOKUP(\"c\",B1:C5,2,FALSE)", n(30.0)),
        ("VLOOKUP(\"a\",B1:C5,2,FALSE)", n(10.0)),
        ("VLOOKUP(\"z\",B1:C5,2,FALSE)", e(ErrKind::Na)),
        ("VLOOKUP(3.5,A1:C5,3)", n(30.0)),
        ("VLOOKUP(0,A1:C5,3)", e(ErrKind::Na)),
        ("VLOOKUP(2,A1:C5,9,FALSE)", e(ErrKind::Ref)),
        ("VLOOKUP(\"d*\",B1:C5,2,0)", n(50.0)),
        ("HLOOKUP(3,A1:C5,2,FALSE)", e(ErrKind::Na)),
        ("MATCH(3,A1:A5,0)", n(3.0)),
        ("MATCH(3.5,A1:A5,1)", n(3.0)),
        ("MATCH(\"d\",B1:B5,0)", n(5.0)),
        ("MATCH(9,A1:A5,0)", e(ErrKind::Na)),
        ("INDEX(C1:C5,2)", n(20.0)),
        ("INDEX(A1:C5,2,3)", n(20.0)),
        ("INDEX(A1:C5,0,3)", n(10.0)), // first cell of the column: a block in a cell
        ("SUM(INDEX(A1:C5,0,3))", n(150.0)),
        ("INDEX(C1:C5,9)", e(ErrKind::Ref)),
        ("INDEX(C1:C5,MATCH(\"c\",B1:B5,0))", n(30.0)),
        ("XLOOKUP(\"c\",B1:B5,C1:C5)", n(30.0)),
        ("XLOOKUP(\"a\",B1:B5,C1:C5,,0,-1)", n(40.0)),
        ("XLOOKUP(\"z\",B1:B5,C1:C5,\"none\")", t("none")),
        ("XLOOKUP(\"z\",B1:B5,C1:C5)", e(ErrKind::Na)),
        ("XLOOKUP(3.5,A1:A5,C1:C5,,-1)", n(30.0)),
        ("XLOOKUP(3.5,A1:A5,C1:C5,,1)", n(40.0)),
        ("XMATCH(4,A1:A5)", n(4.0)),
        ("OFFSET(A1,2,2)", n(30.0)),
        ("SUM(OFFSET(A1,0,0,3,1))", n(6.0)),
        ("ROW(C3)", n(3.0)),
        ("COLUMN(C3)", n(3.0)),
        ("ROWS(A1:C5)", n(5.0)),
        ("COLUMNS(A1:C5)", n(3.0)),
        ("ROW()", n(1.0)),
    ]);
}

#[test]
fn text() {
    check(&[
        ("CONCAT(\"a\",B1,1)", t("aa1")),
        ("CONCATENATE(B1,\"-\",B2)", t("a-b")),
        ("CONCAT(B1:B3)", t("abc")),
        ("TEXTJOIN(\", \",TRUE,B1:B3,\"\")", t("a, b, c")),
        ("TEXTJOIN(\",\",FALSE,B1,\"\",B2)", t("a,,b")),
        ("LEFT(D1,5)", t("Hello")),
        ("LEFT(D1)", t("H")),
        ("RIGHT(D1,5)", t("World")),
        ("MID(D1,7,3)", t("Wor")),
        ("MID(D1,20,3)", t("")),
        ("LEN(D1)", n(11.0)),
        ("LOWER(D1)", t("hello world")),
        ("UPPER(D1)", t("HELLO WORLD")),
        ("PROPER(\"hello wORLD 2nd\")", t("Hello World 2Nd")),
        ("TRIM(D2)", t("too many spaces")),
        ("SUBSTITUTE(D1,\"o\",\"0\")", t("Hell0 W0rld")),
        ("SUBSTITUTE(D1,\"o\",\"0\",2)", t("Hello W0rld")),
        ("REPLACE(D1,1,5,\"Howdy\")", t("Howdy World")),
        ("FIND(\"o\",D1)", n(5.0)),
        ("FIND(\"o\",D1,6)", n(8.0)),
        ("FIND(\"O\",D1)", e(ErrKind::Value)),
        ("SEARCH(\"O\",D1)", n(5.0)),
        ("SEARCH(\"w*d\",D1)", n(7.0)),
        ("TEXT(1234.567,\"#,##0.00\")", t("1,234.57")),
        ("TEXT(0.256,\"0.0%\")", t("25.6%")),
        ("TEXT(E1,\"dd.mm.yyyy\")", t("31.01.2024")),
        ("TEXT(E1,\"dddd\")", t("Wednesday")),
        ("TEXT(5,\"00\")", t("05")),
        ("VALUE(\"12.5\")", n(12.5)),
        ("VALUE(\"50%\")", n(0.5)),
        ("VALUE(\"x\")", e(ErrKind::Value)),
        ("VALUE(D4)+1", n(13.0)),
        ("REPT(\"ab\",3)", t("ababab")),
        ("EXACT(\"a\",\"A\")", Value::Bool(false)),
        ("EXACT(B1,\"a\")", Value::Bool(true)),
    ]);
}

#[test]
fn dates() {
    check(&[
        ("DATE(2024,1,31)", n(45322.0)),
        ("DATE(2024,14,1)", n(45689.0)),
        ("DATE(2024,1,32)", n(45323.0)),
        ("DATE(2024,3,0)", n(45351.0)),
        ("DATE(24,1,1)", n(ymd(1924, 1, 1))),
        ("DATE(1900,2,29)", n(60.0)),
        ("YEAR(E1)", n(2024.0)),
        ("MONTH(E1)", n(1.0)),
        ("DAY(E1)", n(31.0)),
        ("DAY(\"2024-02-29\")", n(29.0)),
        ("TODAY()", n(45458.0)),
        ("NOW()", n(45458.4375)),
        ("HOUR(NOW())", n(10.0)),
        ("MINUTE(NOW())", n(30.0)),
        ("SECOND(0.75)", n(0.0)),
        ("TIME(12,30,0)", n(0.5208333333333334)),
        ("TIME(25,0,0)", n(1.0 / 24.0)),
        ("WEEKDAY(E1)", n(4.0)),
        ("WEEKDAY(E1,2)", n(3.0)),
        ("WEEKDAY(E1,3)", n(2.0)),
        ("WEEKNUM(E1)", n(5.0)),
        ("WEEKNUM(DATE(2024,1,1))", n(1.0)),
        ("WEEKNUM(DATE(2024,12,30),21)", n(1.0)),
        ("WEEKNUM(DATE(2021,1,3),21)", n(53.0)),
        ("EDATE(E1,1)", n(45351.0)),
        ("EDATE(E1,-2)", n(45260.0)),
        ("EOMONTH(E1,0)", n(45322.0)),
        ("EOMONTH(E1,1)", n(45351.0)),
        ("DATEDIF(DATE(2020,1,15),DATE(2024,3,10),\"Y\")", n(4.0)),
        ("DATEDIF(DATE(2020,1,15),DATE(2024,3,10),\"M\")", n(49.0)),
        ("DATEDIF(DATE(2020,1,15),DATE(2024,3,10),\"YM\")", n(1.0)),
        ("DATEDIF(DATE(2020,1,15),DATE(2024,3,10),\"MD\")", n(24.0)),
        ("DATEDIF(DATE(2020,1,15),DATE(2024,3,10),\"D\")", n(1516.0)),
        ("DATEDIF(DATE(2024,3,10),DATE(2020,1,15),\"D\")", e(ErrKind::Num)),
        ("NETWORKDAYS(DATE(2024,1,1),DATE(2024,1,31))", n(23.0)),
        ("NETWORKDAYS(DATE(2024,1,1),DATE(2024,1,31),DATE(2024,1,1))", n(22.0)),
        ("WORKDAY(DATE(2024,1,26),1)", n(45320.0)),
        ("WORKDAY(DATE(2024,1,31),-3)", n(45317.0)),
    ]);
}

fn ymd(y: i64, m: i64, d: i64) -> f64 {
    crate::numfmt::ymd_to_serial(y, m, d)
}

#[test]
fn edits_recalculate_only_what_depends_on_them() {
    let mut d = fixture();
    set(&mut d, "G1", "=A1*2");
    set(&mut d, "G2", "=G1+1");
    set(&mut d, "G3", "=SUM(A1:A5)");
    set(&mut d, "G4", "=C1+C2");
    assert_eq!((get(&d, "G2"), get(&d, "G3"), get(&d, "G4")), (n(3.0), n(15.0), n(30.0)));
    // A1 feeds G1 (and through it G2) and the sum G3; G4 does not read it.
    set(&mut d, "A1", "100");
    assert_eq!((get(&d, "G1"), get(&d, "G2"), get(&d, "G3"), get(&d, "G4")), (n(200.0), n(201.0), n(114.0), n(30.0)));
    assert_eq!(d.wb.calc.last, 3, "G1, G2 and G3 only");
    // Undo recalculates the same cells back.
    d.undo();
    assert_eq!((get(&d, "G2"), get(&d, "G3")), (n(3.0), n(15.0)));
    d.redo();
    assert_eq!(get(&d, "G3"), n(114.0));
    // Clearing a formula cell leaves its readers with an empty cell.
    set(&mut d, "G1", "");
    assert_eq!(get(&d, "G2"), n(1.0));
    // An empty cell filled later reaches the formulas that read it.
    set(&mut d, "Z1", "=Y1+1");
    set(&mut d, "Y1", "41");
    assert_eq!(get(&d, "Z1"), n(42.0));
}

#[test]
fn cycles_and_errors_spread() {
    let mut d = fixture();
    set(&mut d, "G1", "=G2+1");
    set(&mut d, "G2", "=G1+1");
    assert_eq!((get(&d, "G1"), get(&d, "G2")), (e(ErrKind::Circ), e(ErrKind::Circ)));
    set(&mut d, "G3", "=G3");
    assert_eq!(get(&d, "G3"), e(ErrKind::Circ));
    set(&mut d, "G4", "=G1*2");
    assert_eq!(get(&d, "G4"), e(ErrKind::Circ));
    // Breaking the loop heals everything.
    set(&mut d, "G2", "5");
    assert_eq!((get(&d, "G1"), get(&d, "G4")), (n(6.0), n(12.0)));
    set(&mut d, "H2", "=1/0");
    set(&mut d, "H3", "=H2+1");
    assert_eq!(get(&d, "H3"), e(ErrKind::Div0));
}

#[test]
fn a_long_chain_does_not_overflow_the_stack() {
    let mut d = Doc::new();
    d.wb.sheets[0].load((0..20_000u32).map(|r| (Pos::new(r, 0), crate::model::Cell { value: Value::Empty, style: 0 })));
    for r in 1..20_000u32 {
        d.wb.sheets[0].load_formula(Pos::new(r, 0), crate::model::Formula::new(format!("A{}+1", r)));
    }
    d.wb.sheets[0].load([(Pos::new(0, 0), crate::model::Cell { value: n(1.0), style: 0 })]);
    d.wb.recalc_all();
    assert_eq!(d.wb.sheets[0].value(Pos::new(19_999, 0)), &n(20_000.0));
    // Editing the head recalculates the whole chain.
    set(&mut d, "A1", "5");
    assert_eq!(d.wb.sheets[0].value(Pos::new(19_999, 0)), &n(20_004.0));
}

#[test]
fn volatile_functions_are_recalculated_every_time() {
    let mut d = fixture();
    set(&mut d, "G1", "=TODAY()");
    assert_eq!(get(&d, "G1"), n(45458.0));
    d.wb.now = Some(45459.5);
    set(&mut d, "G9", "1");
    assert_eq!(get(&d, "G1"), n(45459.0));
}

#[test]
fn defined_names_and_other_sheets() {
    let mut d = fixture();
    d.exec(vec![crate::model::Op::AddSheet { at: 1, sheet: Box::new(crate::model::Sheet::new("Rates")) }]);
    let op = d.set_input(1, Pos::new(0, 0), parse_input("0.23", '.')).unwrap();
    d.exec(vec![op]);
    d.wb.names.insert("VAT".into(), "Rates!$A$1".into());
    set(&mut d, "G1", "=C1*(1+Rates!A1)");
    set(&mut d, "G2", "=C1*(1+VAT)");
    assert_eq!((get(&d, "G1"), get(&d, "G2")), (n(12.3), n(12.3)));
    let op = d.set_input(1, Pos::new(0, 0), parse_input("0.5", '.')).unwrap();
    d.exec(vec![op]);
    assert_eq!(get(&d, "G1"), n(15.0));
}
