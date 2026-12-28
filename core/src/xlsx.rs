//! 최소 기능의 엑셀(xlsx) 저장. 외부 라이브러리 없이 웹(WASM)에서도 동작한다.
use std::fmt::Write;

pub enum Cell {
    N(f64),
    /// 건수와 길이. 숫자로 저장하고 천 단위 콤마로 표시한다.
    Count(u64),
    T(String),
}

fn esc(s: &str) -> String {
    let mut o = String::new();
    // 엑셀 셀 한도(32,767자)를 넘지 않게 자르고 XML에 쓸 수 없는 문자는 뺀다
    for c in s.chars().take(16_000) {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            c if (c < ' ' && !matches!(c, '\t' | '\n' | '\r')) || matches!(c, '\u{fffe}' | '\u{ffff}') => {}
            c => o.push(c),
        }
    }
    o
}

fn col_name(mut i: usize) -> String {
    let mut s = String::new();
    loop {
        s.insert(0, (b'A' + (i % 26) as u8) as char);
        if i < 26 { return s }
        i = i / 26 - 1;
    }
}

fn sheet(rows: &[Vec<Cell>]) -> String {
    let n = rows[0].len();
    let mut x = String::from(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetViews><sheetView workbookViewId="0"><pane ySplit="1" topLeftCell="A2" activePane="bottomLeft" state="frozen"/></sheetView></sheetViews><cols>"#);
    for i in 0..n {
        // 한글은 두 칸으로 계산해 열 너비를 맞춘다
        let w = rows.iter().take(200).map(|r| match &r[i] {
            Cell::T(s) => s.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum::<usize>(),
            Cell::N(v) => v.to_string().len(),
            Cell::Count(v) => crate::num(*v).len(),
        }).max().unwrap_or(8).clamp(8, 48) + 2;
        write!(x, r#"<col min="{0}" max="{0}" width="{w}" customWidth="1"/>"#, i + 1).unwrap();
    }
    x.push_str("</cols><sheetData>");
    for (ri, row) in rows.iter().enumerate() {
        write!(x, r#"<row r="{}">"#, ri + 1).unwrap();
        for (ci, c) in row.iter().enumerate() {
            let at = format!("{}{}", col_name(ci), ri + 1);
            let st = usize::from(ri == 0);
            match c {
                Cell::N(v) => write!(x, r#"<c r="{at}"><v>{v}</v></c>"#).unwrap(),
                Cell::Count(v) => write!(x, r#"<c r="{at}" s="2"><v>{v}</v></c>"#).unwrap(),
                Cell::T(s) if s.is_empty() => {}
                Cell::T(s) => write!(x, r#"<c r="{at}" s="{st}" t="inlineStr"><is><t xml:space="preserve">{}</t></is></c>"#, esc(s)).unwrap(),
            }
        }
        x.push_str("</row>");
    }
    write!(x, r#"</sheetData><autoFilter ref="A1:{}{}"/></worksheet>"#, col_name(n - 1), rows.len()).unwrap();
    x
}

fn crc32(b: &[u8]) -> u32 {
    let table: Vec<u32> = (0..256u32).map(|i| (0..8).fold(i, |c, _| if c & 1 == 1 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 })).collect();
    !b.iter().fold(!0u32, |c, x| table[((c ^ *x as u32) & 0xff) as usize] ^ (c >> 8))
}

/// 압축 없는 ZIP
fn zip(files: &[(String, String)]) -> Vec<u8> {
    let (mut out, mut dir) = (vec![], vec![]);
    for (name, body) in files {
        let at = out.len() as u32;
        let mut h = vec![];
        for v in [20u16, 0, 0, 0, 0x21] { h.extend(v.to_le_bytes()) }
        for v in [crc32(body.as_bytes()), body.len() as u32, body.len() as u32] { h.extend(v.to_le_bytes()) }
        for v in [name.len() as u16, 0] { h.extend(v.to_le_bytes()) }
        out.extend(b"PK\x03\x04");
        out.extend(&h);
        out.extend(name.as_bytes());
        out.extend(body.as_bytes());
        dir.extend(b"PK\x01\x02\x14\x00");
        dir.extend(&h);
        dir.extend([0u8; 10]);
        dir.extend(at.to_le_bytes());
        dir.extend(name.as_bytes());
    }
    let at = out.len() as u32;
    out.extend(&dir);
    out.extend(b"PK\x05\x06\0\0\0\0");
    for v in [files.len() as u16; 2] { out.extend(v.to_le_bytes()) }
    out.extend((dir.len() as u32).to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend([0u8; 2]);
    out
}

/// 각 시트의 첫 행은 머리글이며 모든 행의 길이가 같아야 한다
pub fn write(sheets: &[(&str, Vec<Vec<Cell>>)]) -> Vec<u8> {
    const X: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
    const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    const P: &str = "http://schemas.openxmlformats.org/package/2006";
    const M: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    let (mut types, mut list, mut rels, mut names) = (String::new(), String::new(), String::new(), String::new());
    let mut files = vec![];
    for (i, (name, rows)) in sheets.iter().enumerate() {
        let k = i + 1;
        write!(types, r#"<Override PartName="/xl/worksheets/sheet{k}.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>"#).unwrap();
        write!(list, r#"<sheet name="{name}" sheetId="{k}" r:id="rId{k}"/>"#).unwrap();
        write!(rels, r#"<Relationship Id="rId{k}" Type="{R}/worksheet" Target="worksheets/sheet{k}.xml"/>"#).unwrap();
        write!(names, r#"<definedName name="_xlnm._FilterDatabase" localSheetId="{i}" hidden="1">'{name}'!$A$1:${}${}</definedName>"#, col_name(rows[0].len() - 1), rows.len()).unwrap();
        files.push((format!("xl/worksheets/sheet{k}.xml"), sheet(rows)));
    }
    let s = sheets.len() + 1;
    let mut all = vec![
        ("[Content_Types].xml".to_string(), format!(r#"{X}<Types xmlns="{P}/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>{types}</Types>"#)),
        ("_rels/.rels".into(), format!(r#"{X}<Relationships xmlns="{P}/relationships"><Relationship Id="rId1" Type="{R}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#)),
        ("xl/workbook.xml".into(), format!(r#"{X}<workbook xmlns="{M}" xmlns:r="{R}"><sheets>{list}</sheets><definedNames>{names}</definedNames></workbook>"#)),
        ("xl/_rels/workbook.xml.rels".into(), format!(r#"{X}<Relationships xmlns="{P}/relationships">{rels}<Relationship Id="rId{s}" Type="{R}/styles" Target="styles.xml"/></Relationships>"#)),
        ("xl/styles.xml".into(), format!(r#"{X}<styleSheet xmlns="{M}"><fonts count="2"><font><sz val="10"/><name val="맑은 고딕"/></font><font><b/><sz val="10"/><color rgb="FFFFFFFF"/><name val="맑은 고딕"/></font></fonts><fills count="3"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill><fill><patternFill patternType="solid"><fgColor rgb="FF2D4878"/></patternFill></fill></fills><borders count="1"><border/></borders><cellStyleXfs count="1"><xf/></cellStyleXfs><cellXfs count="3"><xf xfId="0"/><xf fontId="1" fillId="2" xfId="0" applyFont="1" applyFill="1"/><xf numFmtId="3" xfId="0" applyNumberFormat="1"/></cellXfs></styleSheet>"#)),
    ];
    all.append(&mut files);
    zip(&all)
}
