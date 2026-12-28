//! 엑셀 파일 읽기(xlsx, xlsm, xlsb, xls, ods)
use calamine::{open_workbook_auto_from_rs, Data, Reader, SheetType, SheetVisible};
use std::io::Cursor;

pub struct Sheet {
    pub name: String,
    pub rows: Vec<Vec<String>>,
}

pub fn is_excel(data: &[u8]) -> bool {
    data.starts_with(b"PK\x03\x04") || data.starts_with(&[0xD0, 0xCF, 0x11, 0xE0])
}

/// 시트를 하나씩 읽어 use_sheet에 넘긴다. first면 데이터가 있는 첫 시트만 읽는다.
pub fn each_sheet(data: &[u8], hidden: bool, first: bool, mut use_sheet: impl FnMut(Sheet) -> Result<(), String>) -> Result<usize, String> {
    let mut book = open_workbook_auto_from_rs(Cursor::new(data))
        .map_err(|_| "엑셀 파일을 열 수 없습니다. 암호가 걸려 있거나 손상된 파일인지 확인하세요.".to_string())?;
    let list: Vec<String> = book.sheets_metadata().iter()
        .filter(|s| s.typ == SheetType::WorkSheet && (hidden || s.visible == SheetVisible::Visible)).map(|s| s.name.clone()).collect();
    let mut n = 0;
    for name in list {
        let range = book.worksheet_range(&name).map_err(|e| format!("[{name}] 시트를 읽지 못했습니다: {e}"))?;
        // 서식만 있는 빈 행은 데이터로 세지 않는다
        let rows: Vec<Vec<String>> = range.rows().filter(|r| r.iter().any(|c| !matches!(c, Data::Empty)))
            .map(|r| r.iter().map(text).collect()).collect();
        if rows.is_empty() { continue }
        use_sheet(Sheet { name, rows })?;
        n += 1;
        if first { break }
    }
    Ok(n)
}

/// 맨 위에서 한 칸만 채워진 행의 수. 그 아래에 두 칸 이상 채워진 행이 없으면 0이다(컬럼이 하나인 표).
pub fn title_rows(rows: &[Vec<String>]) -> usize {
    rows.iter().position(|r| r.iter().filter(|c| !c.trim().is_empty()).count() > 1).unwrap_or(0)
}

/// 셀 값을 화면에 보이는 형태에 가까운 글자로 바꾼다
fn text(c: &Data) -> String {
    match c {
        Data::Empty => String::new(),
        Data::String(s) | Data::DateTimeIso(s) | Data::DurationIso(s) => s.clone(),
        Data::Int(v) => v.to_string(),
        Data::Float(v) => number(*v),
        Data::Bool(b) => if *b { "TRUE" } else { "FALSE" }.into(),
        Data::Error(e) => e.to_string(),
        Data::DateTime(d) => {
            let v = d.as_f64();
            if d.is_duration() {
                let s = (v * 86400.0).round() as i64;
                return format!("{}{:02}:{:02}:{:02}", if s < 0 { "-" } else { "" }, s.abs() / 3600, s.abs() / 60 % 60, s.abs() % 60);
            }
            let (y, mo, da, h, mi, s, _) = d.to_ymd_hms_milli();
            if (0.0..1.0).contains(&v) { format!("{h:02}:{mi:02}:{s:02}") }
            else if (h, mi, s) == (0, 0, 0) { format!("{y:04}-{mo:02}-{da:02}") }
            else { format!("{y:04}-{mo:02}-{da:02} {h:02}:{mi:02}:{s:02}") }
        }
    }
}

/// 엑셀과 같은 유효숫자 15자리로 맞춰 0.30000000000000004 같은 오차를 없앤다
fn number(v: f64) -> String {
    format!("{v:.14e}").parse::<f64>().unwrap_or(v).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use calamine::{ExcelDateTime, ExcelDateTimeType as T};
    #[test]
    fn 제목_행() {
        let r = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(title_rows(&[r(&["제목", ""]), r(&["", "작성일"]), r(&["a", "b"])]), 2);
        assert_eq!(title_rows(&[r(&["a"]), r(&["1"])]), 0);
        assert_eq!(title_rows(&[r(&["a", "b"]), r(&["1", ""])]), 0);
    }
    #[test]
    fn 셀_값_변환() {
        let dt = |v, t| text(&Data::DateTime(ExcelDateTime::new(v, t, false)));
        assert_eq!(dt(45292.0, T::DateTime), "2024-01-01");
        assert_eq!(dt(45292.5, T::DateTime), "2024-01-01 12:00:00");
        assert_eq!(dt(0.25, T::DateTime), "06:00:00");
        assert_eq!(dt(1.5, T::TimeDelta), "36:00:00");
        assert_eq!((number(0.1 + 0.2), number(10.0), number(1e16)), ("0.3".into(), "10".into(), "10000000000000000".into()));
    }
}
