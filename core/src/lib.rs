//! 데이터품질 프로파일링 공통 엔진. 웹(WASM)과 윈도우 화면이 함께 사용한다.
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::HashMap;
use std::io::Read;

mod excel;
mod layout;
use layout::Layout;
mod preview;
pub use preview::{preview, Preview};
mod xlsx;

pub const FORMAT: &str = "dq-profile-v1";
/// 컬럼별로 기억하는 고유값의 상한. 넘으면 고유값 수는 "이상"으로만 표시한다.
const DISTINCT_CAP: usize = 1_000_000;
const PATTERN_CAP: usize = 50_000;
const PATTERN_LEN: usize = 30;
const VALUE_LEN: usize = 200;

/// 파일 읽기 설정
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// auto | utf-8 | cp949
    pub encoding: String,
    /// auto, 구분자 한 글자, custom(직접 입력) 또는 fixed(고정 길이)
    pub delimiter: String,
    /// 직접 입력한 구분자(여러 글자 가능)
    pub custom_delimiter: String,
    /// 고정 길이 파일의 컬럼별 자릿수. 예: 고객번호:6, 이름:12
    pub widths: String,
    /// 자릿수를 바이트가 아닌 글자 수로 센다
    pub width_by_char: bool,
    pub has_header: bool,
    /// 컬럼명 앞의 제목 등 건너뛸 행 수(빈 행은 세지 않음)
    pub skip_rows: u64,
    /// 빈값으로 볼 글자(콤마로 구분, 대소문자 무시)
    pub null_text: String,
    /// 엑셀에서 데이터가 있는 첫 시트만 읽는다
    pub first_sheet_only: bool,
    /// 엑셀의 숨긴 시트도 읽는다
    pub hidden_sheets: bool,
    /// 엑셀 시트 맨 위의 제목 행(한 칸만 채워진 행)을 자동으로 건너뛴다
    pub skip_title: bool,
}
impl Options {
    fn null_words(&self) -> Vec<String> {
        self.null_text.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect()
    }
}
impl Default for Options {
    fn default() -> Self {
        Self { encoding: "auto".into(), delimiter: "auto".into(), custom_delimiter: String::new(), widths: String::new(), width_by_char: false, has_header: true, skip_rows: 0, null_text: "NULL, \\N".into(), first_sheet_only: false, hidden_sheets: false, skip_title: true }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Freq {
    pub value: String,
    pub count: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Column {
    pub name: String,
    /// DB에 정의된 유형(파일이면 빈 문자열)
    #[serde(default)]
    pub db_type: String,
    /// DB에 등록된 컬럼 커멘트(없으면 빈 문자열)
    #[serde(default)]
    pub comment: String,
    /// 추정 유형: 정수, 실수, 숫자코드, 날짜, 문자, 빈값
    pub kind: String,
    pub rows: u64,
    pub nulls: u64,
    pub distinct: u64,
    /// 고유값 상한을 넘었는지 여부(참이면 distinct는 최소값)
    pub distinct_capped: bool,
    pub type_mismatch: u64,
    pub untrimmed: u64,
    pub broken: u64,
    pub min_len: u64,
    pub max_len: u64,
    pub min: Option<String>,
    pub max: Option<String>,
    pub avg: Option<f64>,
    pub key_candidate: bool,
    pub top_values: Vec<Freq>,
    pub patterns: Vec<Freq>,
    pub issues: Vec<String>,
}
impl Column {
    pub fn null_rate(&self) -> f64 {
        if self.rows == 0 { 0.0 } else { self.nulls as f64 * 100.0 / self.rows as f64 }
    }
    pub fn distinct_text(&self) -> String {
        format!("{}{}", self.distinct, if self.distinct_capped { " 이상" } else { "" })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Report {
    pub format: String,
    pub source: String,
    pub profiled_at: String,
    pub encoding: String,
    pub delimiter: String,
    pub rows: u64,
    /// 컬럼 수가 머리글과 다른 행의 수
    pub ragged_rows: u64,
    pub values_included: bool,
    /// DB 접속 이름(파일이면 빈 문자열)
    #[serde(default)]
    pub connection: String,
    /// DB에 등록된 테이블 커멘트(없으면 빈 문자열)
    #[serde(default)]
    pub comment: String,
    /// 결과 해석에 필요한 참고 사항(건수 제한, 제외 컬럼 등)
    #[serde(default)]
    pub notes: Vec<String>,
    pub columns: Vec<Column>,
}

impl Report {
    /// 저장용 복사본. 실제 값을 제외하면 개인정보가 결과 파일에 남지 않는다.
    pub fn for_save(&self, include_values: bool) -> Report {
        let mut r = self.clone();
        if !include_values {
            r.values_included = false;
            for c in &mut r.columns {
                c.top_values.clear();
                c.min = None;
                c.max = None;
            }
        }
        r
    }
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("결과 직렬화")
    }
    pub fn from_json(s: &str) -> Result<Report, String> {
        let r: Report = serde_json::from_str(s.trim_start_matches('\u{feff}'))
            .map_err(|e| format!("프로파일링 결과 파일이 아니거나 손상되었습니다. ({e})"))?;
        if r.format != FORMAT {
            return Err(format!("지원하지 않는 결과 형식입니다: {}", r.format));
        }
        Ok(r)
    }
    pub fn issue_count(&self) -> usize {
        self.columns.iter().map(|c| c.issues.len()).sum()
    }
}

const HEAD: [&str; 21] = ["대상", "테이블 커멘트", "컬럼명", "컬럼 커멘트", "DB유형", "추정유형", "전체건수", "빈값건수", "빈값률(%)", "고유값수", "유형불일치",
    "앞뒤공백", "깨진문자", "최소길이", "최대길이", "최소값", "최대값", "평균", "키후보", "대표패턴", "진단"];

/// 엑셀에서 바로 열 수 있도록 BOM을 붙인 CSV. 여러 대상의 컬럼 현황을 한 파일에 담는다.
pub fn to_csv(reports: &[Report]) -> String {
    let mut w = csv::Writer::from_writer(vec![]);
    w.write_record(HEAD).unwrap();
    for r in reports {
        for c in &r.columns {
            w.write_record([
                cell(&r.source), cell(&r.comment), cell(&c.name), cell(&c.comment), c.db_type.clone(), c.kind.clone(), c.rows.to_string(), c.nulls.to_string(),
                format!("{:.2}", c.null_rate()), c.distinct_text(), c.type_mismatch.to_string(),
                c.untrimmed.to_string(), c.broken.to_string(), c.min_len.to_string(), c.max_len.to_string(),
                cell(c.min.as_deref().unwrap_or("")), cell(c.max.as_deref().unwrap_or("")),
                c.avg.map(|v| format!("{v:.4}")).unwrap_or_default(),
                if c.key_candidate { "Y" } else { "N" }.into(),
                cell(c.patterns.first().map(|p| p.value.as_str()).unwrap_or("")),
                c.issues.join(" / "),
            ]).unwrap();
        }
    }
    format!("\u{feff}{}", String::from_utf8(w.into_inner().unwrap()).unwrap())
}

/// 엑셀 통합문서(요약, 컬럼현황, 패턴, 상위값 시트)
pub fn to_xlsx(reports: &[Report]) -> Vec<u8> {
    use xlsx::Cell::{self, Count, N, T};
    let t = |s: &str| T(s.to_string());
    let n = |v: u64| Count(v);
    let opt = |v: &Option<String>| T(v.clone().unwrap_or_default());
    let head = |h: &[&str]| -> Vec<Cell> { h.iter().map(|s| T(s.to_string())).collect() };
    let mut sum = vec![head(&["대상", "테이블 커멘트", "접속", "실행일시", "전체건수", "컬럼수", "진단항목", "컬럼수불일치행", "인코딩", "참고"])];
    let mut cols = vec![head(&HEAD)];
    let mut pats = vec![head(&["대상", "컬럼명", "패턴", "건수", "비율(%)"])];
    let mut tops = vec![head(&["대상", "컬럼명", "값", "건수", "비율(%)"])];
    for r in reports {
        sum.push(vec![t(&r.source), t(&r.comment), t(&r.connection), t(&r.profiled_at), n(r.rows), n(r.columns.len() as u64),
            n(r.issue_count() as u64), n(r.ragged_rows), t(&r.encoding), T(r.notes.join(" / "))]);
        for c in &r.columns {
            cols.push(vec![t(&r.source), t(&r.comment), t(&c.name), t(&c.comment), t(&c.db_type), t(&c.kind), n(c.rows), n(c.nulls),
                N((c.null_rate() * 100.0).round() / 100.0), if c.distinct_capped { T(format!("{} 이상", num(c.distinct))) } else { n(c.distinct) },
                n(c.type_mismatch), n(c.untrimmed), n(c.broken), n(c.min_len), n(c.max_len), opt(&c.min), opt(&c.max),
                c.avg.filter(|v| v.is_finite()).map_or(t(""), N), t(if c.key_candidate { "Y" } else { "N" }),
                t(c.patterns.first().map_or("", |p| p.value.as_str())), T(c.issues.join(" / "))]);
            let base = (c.rows - c.nulls).max(1) as f64;
            for (out, list) in [(&mut pats, &c.patterns), (&mut tops, &c.top_values)] {
                for f in list {
                    out.push(vec![t(&r.source), t(&c.name), t(&f.value), n(f.count), N((f.count as f64 * 10000.0 / base).round() / 100.0)]);
                }
            }
        }
    }
    let mut sheets = vec![("요약", sum), ("컬럼현황", cols), ("패턴", pats)];
    if tops.len() > 1 { sheets.push(("상위값", tops)) }
    xlsx::write(&sheets)
}

/// 천 단위 콤마를 넣는다
pub fn num(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 { out.push(',') }
        out.push(c);
    }
    out
}

/// 대상 이름을 파일 이름으로 쓸 수 있게 바꾼다
pub fn file_stem(source: &str) -> String {
    let low = source.to_ascii_lowercase();
    let cut = if [".csv", ".txt", ".tsv"].iter().any(|e| low.ends_with(e)) { source.len() - 4 } else { source.len() };
    let s: String = source[..cut].chars().map(|c| if c.is_control() || "\\/:*?\"<>|".contains(c) { '_' } else { c }).take(100).collect();
    if s.trim_matches(['.', ' ']).is_empty() { "결과".into() } else { s }
}

/// 엑셀이 값을 수식으로 실행하지 않도록 막는다. 일반 숫자는 그대로 둔다.
fn cell(s: &str) -> String {
    if s.starts_with(['=', '+', '-', '@', '\t', '\r']) && s.parse::<f64>().is_err() {
        format!("'{s}")
    } else {
        s.to_string()
    }
}

fn decode<'a>(data: &'a [u8], enc: &str) -> Result<(Cow<'a, str>, &'static str), String> {
    if let Some((e, n)) = encoding_rs::Encoding::for_bom(data) {
        let (t, _) = e.decode_without_bom_handling(&data[n..]);
        return Ok((t, e.name()));
    }
    match enc {
        "auto" => Ok(match std::str::from_utf8(data) {
            Ok(s) => (Cow::Borrowed(s), "UTF-8"),
            Err(_) => (encoding_rs::EUC_KR.decode_without_bom_handling(data).0, "CP949"),
        }),
        "utf-8" => Ok((String::from_utf8_lossy(data), "UTF-8")),
        "cp949" => Ok((encoding_rs::EUC_KR.decode_without_bom_handling(data).0, "CP949")),
        other => Err(format!("지원하지 않는 인코딩입니다: {other}")),
    }
}

fn detect_delimiter(text: &str) -> u8 {
    let mut n = [0usize; 6];
    let cands = [b',', b'\t', b'|', b';', b'^', b'~'];
    let mut quoted = false;
    for b in text.bytes() {
        match b {
            b'"' => quoted = !quoted,
            b'\n' if !quoted => break,
            _ if !quoted => {
                if let Some(i) = cands.iter().position(|c| *c == b) { n[i] += 1 }
            }
            _ => {}
        }
    }
    let best = (0..6).rev().max_by_key(|&i| n[i]).unwrap();
    if n[best] == 0 { b',' } else { cands[best] }
}

fn valid_ymd(y: u32, m: u32, d: u32) -> bool {
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let last = match m { 1 | 3 | 5 | 7 | 8 | 10 | 12 => 31, 4 | 6 | 9 | 11 => 30, 2 => if leap { 29 } else { 28 }, _ => return false };
    (1800..=9999).contains(&y) && (1..=last).contains(&d)
}

/// YYYY-MM-DD, YYYY/MM/DD, YYYY.MM.DD (뒤에 시각이 붙어도 됨)
fn is_sep_date(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() < 10 || !matches!(b[4], b'-' | b'/' | b'.') || b[7] != b[4] { return false }
    let num = |r: std::ops::Range<usize>| -> Option<u32> {
        b[r].iter().try_fold(0u32, |a, c| c.is_ascii_digit().then(|| a * 10 + (c - b'0') as u32))
    };
    let (Some(y), Some(m), Some(d)) = (num(0..4), num(5..7), num(8..10)) else { return false };
    if !valid_ymd(y, m, d) { return false }
    if b.len() == 10 { return true }
    if !matches!(b[10], b' ' | b'T') || b.len() < 16 { return false }
    let (Some(h), Some(mi)) = (num(11..13), num(14..16)) else { return false };
    b[13] == b':' && h < 24 && mi < 60
        && b[16..].iter().all(|c| c.is_ascii_digit() || matches!(c, b':' | b'.' | b'+' | b'-' | b'Z'))
}

fn pattern(s: &str) -> String {
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i == PATTERN_LEN { out.push('…'); break }
        out.push(match c {
            '0'..='9' => '9',
            'A'..='Z' => 'A',
            'a'..='z' => 'a',
            '가'..='힣' | 'ㄱ'..='ㅣ' => '가',
            c if c.is_alphabetic() => '文',
            c if c.is_numeric() => '9',
            c => c,
        });
    }
    out
}

fn is_null(t: &str, words: &[String]) -> bool {
    t.is_empty() || words.iter().any(|w| t.eq_ignore_ascii_case(w))
}

#[derive(Default)]
struct Acc {
    nulls: u64, untrimmed: u64, broken: u64,
    int: u64, dec: u64, lead0: u64, date8: u64, date_sep: u64,
    min_len: u64, max_len: u64,
    values: HashMap<String, u64>, capped: bool,
    patterns: HashMap<String, u64>,
    num_min: Option<(f64, String)>, num_max: Option<(f64, String)>, num_sum: f64, num_n: u64,
    str_min: Option<String>, str_max: Option<String>,
}

/// 긴 값은 결과에 앞부분만 남긴다
fn brief(s: &str) -> String {
    if s.chars().count() <= VALUE_LEN { s.into() } else { s.chars().take(VALUE_LEN).chain(['…']).collect() }
}

fn bump(map: &mut HashMap<String, u64>, key: &str, cap: usize) -> bool {
    if let Some(n) = map.get_mut(key) { *n += 1; return true }
    if map.len() >= cap { return false }
    map.insert(key.to_string(), 1);
    true
}

fn top(map: &HashMap<String, u64>, n: usize) -> Vec<Freq> {
    let mut v: Vec<_> = map.iter().collect();
    v.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    v.into_iter().take(n).map(|(k, c)| Freq { value: brief(k), count: *c }).collect()
}

impl Acc {
    fn add(&mut self, raw: &str, null_words: &[String]) {
        let t = raw.trim();
        if is_null(t, null_words) { self.nulls += 1; return }
        if t.len() != raw.len() { self.untrimmed += 1 }
        if t.contains('\u{fffd}') { self.broken += 1 }
        let len = t.chars().count() as u64;
        self.min_len = if self.min_len == 0 { len } else { self.min_len.min(len) };
        self.max_len = self.max_len.max(len);

        let body = t.strip_prefix(['-', '+']).unwrap_or(t);
        let digits = !body.is_empty() && body.bytes().all(|c| c.is_ascii_digit());
        let mut numeric = digits;
        if digits {
            let b = body.as_bytes();
            let ymd = t.len() == 8 && body.len() == 8
                && valid_ymd(t[..4].parse().unwrap(), t[4..6].parse().unwrap(), t[6..].parse().unwrap());
            if ymd { self.date8 += 1 }
            else if b.len() > 1 && b[0] == b'0' { self.lead0 += 1 }
            else { self.int += 1 }
        } else if body.bytes().any(|c| c == b'.')
            && body.bytes().any(|c| c.is_ascii_digit())
            && body.bytes().all(|c| c.is_ascii_digit() || c == b'.')
            && body.parse::<f64>().is_ok() {
            self.dec += 1;
            numeric = true;
        } else if is_sep_date(t) {
            self.date_sep += 1;
        }
        if numeric {
            if let Ok(v) = t.parse::<f64>() {
                self.num_n += 1;
                self.num_sum += v;
                if self.num_min.as_ref().map_or(true, |m| v < m.0) { self.num_min = Some((v, t.into())) }
                if self.num_max.as_ref().map_or(true, |m| v > m.0) { self.num_max = Some((v, t.into())) }
            }
        }
        if self.str_min.as_deref().map_or(true, |m| t < m) { self.str_min = Some(t.into()) }
        if self.str_max.as_deref().map_or(true, |m| t > m) { self.str_max = Some(t.into()) }
        if !bump(&mut self.values, t, DISTINCT_CAP) { self.capped = true }
        bump(&mut self.patterns, &pattern(t), PATTERN_CAP);
    }

    fn finish(self, name: String, rows: u64) -> Column {
        let n = rows - self.nulls;
        let dates = self.date8 + self.date_sep;
        let digits = self.int + self.lead0 + self.date8;
        // 값의 90% 이상이 맞으면 그 유형으로 보고, 나머지는 불일치로 센다
        let most = |k: u64| n > 0 && k as f64 >= n as f64 * 0.9;
        let (kind, fit) = if n == 0 { ("빈값", 0) }
            else if most(dates) { ("날짜", dates) }
            else if most(digits + self.dec) {
                if self.lead0 > 0 && self.dec == 0 { ("숫자코드", digits) }
                else if self.dec > 0 { ("실수", digits + self.dec) }
                else { ("정수", digits) }
            } else { ("문자", n) };
        let is_num = matches!(kind, "정수" | "실수");
        let distinct = self.values.len() as u64;
        let (min, max) = if is_num { (self.num_min.map(|v| v.1), self.num_max.map(|v| v.1)) }
            else { (self.str_min, self.str_max) };
        let mismatch = n - fit;
        let mut issues = vec![];
        let null_rate = if rows == 0 { 0.0 } else { self.nulls as f64 / rows as f64 };
        if rows > 0 && n == 0 { issues.push("전체 빈값".to_string()) }
        else if null_rate >= 0.5 { issues.push(format!("빈값 많음 {:.1}%", null_rate * 100.0)) }
        if n > 1 && distinct == 1 { issues.push("단일값만 존재".into()) }
        if mismatch > 0 { issues.push(format!("유형 불일치 {}건", num(mismatch))) }
        if self.untrimmed > 0 { issues.push(format!("앞뒤 공백 {}건", num(self.untrimmed))) }
        if self.broken > 0 { issues.push(format!("깨진 문자 {}건", num(self.broken))) }
        if !self.capped && distinct < n && distinct as f64 >= n as f64 * 0.99 {
            issues.push(format!("키 중복 의심 {}건", num(n - distinct)));
        }
        Column {
            name, db_type: String::new(), comment: String::new(), kind: kind.into(), rows, nulls: self.nulls, distinct, distinct_capped: self.capped,
            type_mismatch: mismatch, untrimmed: self.untrimmed, broken: self.broken,
            min_len: self.min_len, max_len: self.max_len, min: min.map(|s| brief(&s)), max: max.map(|s| brief(&s)),
            avg: (is_num && self.num_n > 0).then(|| self.num_sum / self.num_n as f64),
            key_candidate: rows > 1 && self.nulls == 0 && !self.capped && distinct == rows,
            top_values: top(&self.values, 10), patterns: top(&self.patterns, 10), issues,
        }
    }
}

/// 파일 내용(바이트)을 받아 프로파일링한다. 엑셀은 시트마다 결과가 하나씩 나온다.
pub fn profile(data: &[u8], source: &str, at: &str, opt: &Options) -> Result<Vec<Report>, String> {
    let words = opt.null_words();
    let mut src = Source { has_header: opt.has_header, typed: false, null_words: &words, skip: opt.skip_rows, drop_blank: false };
    if excel::is_excel(data) {
        src.drop_blank = true;
        let mut out = vec![];
        excel::each_sheet(data, opt.hidden_sheets, opt.first_sheet_only, |sheet| {
            // 건너뛸 행을 직접 지정했으면 그 설정을 따른다
            let title = if opt.skip_title && opt.skip_rows == 0 { excel::title_rows(&sheet.rows) } else { 0 };
            let mut s = Scan::new(&src);
            for r in &sheet.rows[title..] { s.row(r.len(), |i| r[i].as_str()) }
            // 건너뛴 행이 전부인 시트는 분석할 것이 없다
            if s.names.is_empty() { return Ok(()) }
            let mut r = s.finish();
            (r.source, r.profiled_at, r.encoding) = (format!("{source} [{}]", sheet.name), at.into(), "Excel".into());
            if title > 0 { r.notes.push(format!("제목으로 보이는 맨 위 {title}개 행을 건너뛰었습니다: {}", brief(sheet.rows[0].iter().find(|s| !s.is_empty()).map_or("", String::as_str)))) }
            out.push(r);
            Ok(())
        })?;
        if out.is_empty() { return Err("엑셀 파일에 분석할 데이터가 없습니다. 숨긴 시트와 건너뛸 행 설정을 확인하세요.".into()) }
        return Ok(out);
    }
    if preview::is_binary(data) { return Err("텍스트 파일이 아니어서 읽을 수 없습니다. CSV, Excel, 텍스트 파일을 선택하세요.".into()) }
    let (text, encoding) = decode(data, &opt.encoding)?;
    if text.trim().is_empty() { return Err("파일에 데이터가 없습니다.".into()) }
    let (how, _) = layout::plan(after_rows(&text, opt.skip_rows), encoding, opt)?;
    let mut r = match &how {
        Layout::Csv(d) => scan(text.as_bytes(), *d, &src, &mut |_| {})?,
        Layout::Text(d) => {
            let mut s = Scan::new(&src);
            for l in text.lines().filter(|l| !l.is_empty()) {
                let v: Vec<&str> = l.split(d.as_str()).collect();
                s.row(v.len(), |i| v[i]);
            }
            s.finish()
        }
        Layout::Fixed(f) => {
            src.has_header = false;
            let mut s = Scan::new(&src);
            s.set_names(f.iter().map(|x| x.name.clone()).collect());
            let raw = &data[encoding_rs::Encoding::for_bom(data).map_or(0, |b| b.1)..];
            for (l, b) in text.lines().zip(raw.split(|b| *b == b'\n')) {
                if l.is_empty() { continue }
                let v = layout::cut(l, b.strip_suffix(b"\r").unwrap_or(b), encoding, opt.width_by_char, f);
                // 자릿수를 채우는 공백은 값이 아니다
                s.row(v.len(), |i| v[i].trim());
            }
            s.finish()
        }
    };
    let fixed_empty = matches!(how, Layout::Fixed(_)) && r.rows == 0;
    if r.columns.is_empty() || fixed_empty { return Err("건너뛸 행을 빼면 데이터가 없습니다. 환경설정을 확인하세요.".into()) }
    (r.source, r.profiled_at, r.encoding, r.delimiter) = (source.into(), at.into(), encoding.into(), how.label());
    Ok(vec![r])
}

/// 빈 줄을 빼고 n줄을 지난 나머지
fn after_rows(text: &str, n: u64) -> &str {
    let (mut pos, mut left) = (0, n);
    for l in text.split_inclusive('\n') {
        if !l.trim_end_matches(['\r', '\n']).is_empty() {
            if left == 0 { break }
            left -= 1;
        }
        pos += l.len();
    }
    &text[pos..]
}

/// DB에서 읽은 행을 받아 프로파일링한다. 첫 행은 컬럼명, 둘째 행은 DB 유형, 셋째 행은 컬럼 커멘트이다.
/// 전체를 메모리에 올리지 않으며, progress에는 읽은 건수를 알려 준다.
pub fn profile_rows(rows: impl Read, source: &str, at: &str, progress: &mut dyn FnMut(u64)) -> Result<Report, String> {
    // DB에서는 NULL이라는 글자를 빈값으로 보지 않는다
    let src = Source { has_header: true, typed: true, null_words: &[], skip: 0, drop_blank: false };
    let mut r = scan(rows, b',', &src, progress)?;
    (r.source, r.profiled_at, r.encoding) = (source.into(), at.into(), "DB".into());
    Ok(r)
}

#[derive(Clone, Copy)]
struct Source<'a> {
    has_header: bool,
    /// 둘째 행이 DB 유형, 셋째 행이 컬럼 커멘트인지 여부
    typed: bool,
    /// 빈값으로 볼 글자
    null_words: &'a [String],
    /// 컬럼명 앞에서 건너뛸 행 수
    skip: u64,
    /// 이름도 값도 없는 컬럼을 뺄지 여부(엑셀은 서식만 있는 열이 섞인다)
    drop_blank: bool,
}

/// 한 행씩 받아 누적한다
struct Scan<'a> {
    src: Source<'a>,
    names: Vec<String>,
    unnamed: Vec<bool>,
    types: Vec<String>,
    comments: Vec<String>,
    accs: Vec<Acc>,
    line: u64,
    rows: u64,
    ragged: u64,
}

impl<'a> Scan<'a> {
    fn new(src: &Source<'a>) -> Self {
        Scan { src: *src, names: vec![], unnamed: vec![], types: vec![], comments: vec![], accs: vec![], line: 0, rows: 0, ragged: 0 }
    }

    /// 컬럼명을 미리 정한다(첫 행부터 데이터)
    fn set_names(&mut self, names: Vec<String>) {
        self.accs.resize_with(names.len(), Acc::default);
        self.unnamed = vec![false; names.len()];
        self.names = names;
    }

    fn row<'r>(&mut self, len: usize, get: impl Fn(usize) -> &'r str) {
        self.line += 1;
        if self.line <= self.src.skip { return }
        let at = self.line - self.src.skip;
        if at == 1 && self.names.is_empty() {
            for i in 0..len {
                let s = get(i).trim();
                let named = self.src.has_header && !s.is_empty();
                self.names.push(if named { s.to_string() } else { format!("컬럼{}", i + 1) });
                self.unnamed.push(!named);
            }
            self.accs.resize_with(len, Acc::default);
            if self.src.has_header { return }
        } else if at == 2 && self.src.typed {
            self.types = (0..len).map(|i| get(i).to_string()).collect();
            return;
        } else if at == 3 && self.src.typed {
            self.comments = (0..len).map(|i| get(i).to_string()).collect();
            return;
        }
        self.rows += 1;
        if len != self.names.len() { self.ragged += 1 }
        for (i, a) in self.accs.iter_mut().enumerate() { a.add(if i < len { get(i) } else { "" }, self.src.null_words) }
    }

    fn finish(self) -> Report {
        let rows = self.rows;
        let mut columns: Vec<Column> = self.names.into_iter().zip(self.accs).map(|(n, a)| a.finish(n, rows)).collect();
        for (c, t) in columns.iter_mut().zip(self.types) { c.db_type = t }
        for (c, t) in columns.iter_mut().zip(self.comments) { c.comment = t }
        if self.src.drop_blank {
            let mut blank = self.unnamed.into_iter();
            columns.retain(|c| !(blank.next().unwrap() && c.nulls == rows));
        }
        Report {
            format: FORMAT.into(), source: String::new(), profiled_at: String::new(), encoding: String::new(), delimiter: String::new(),
            rows, ragged_rows: self.ragged, values_included: true, connection: String::new(), comment: String::new(), notes: vec![], columns,
        }
    }
}

fn scan(input: impl Read, delim: u8, src: &Source, progress: &mut dyn FnMut(u64)) -> Result<Report, String> {
    let mut rd = csv::ReaderBuilder::new().delimiter(delim).has_headers(false).flexible(true).from_reader(input);
    let mut rec = csv::StringRecord::new();
    let mut s = Scan::new(src);
    while rd.read_record(&mut rec).map_err(|e| format!("데이터를 읽는 중 오류가 발생했습니다: {e}"))? {
        s.row(rec.len(), |i| &rec[i]);
        if s.rows % 10_000 == 0 { progress(s.rows) }
    }
    progress(s.rows);
    Ok(s.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(s: &str) -> Report { with(s.as_bytes(), Options::default()) }
    fn with(b: &[u8], o: Options) -> Report { profile(b, "t.csv", "now", &o).unwrap().remove(0) }

    #[test]
    fn 기본_통계() {
        let r = run("id,name,amt\n1,홍길동,10\n2,김철수,30\n3,,20\n");
        assert_eq!((r.rows, r.columns.len(), r.ragged_rows), (3, 3, 0));
        let (id, name, amt) = (&r.columns[0], &r.columns[1], &r.columns[2]);
        assert!(id.key_candidate);
        assert_eq!((name.nulls, name.distinct, name.kind.as_str()), (1, 2, "문자"));
        assert!(!name.key_candidate);
        assert_eq!((amt.kind.as_str(), amt.avg), ("정수", Some(20.0)));
        assert_eq!((amt.min.as_deref(), amt.max.as_deref()), (Some("10"), Some("30")));
        assert_eq!(name.patterns[0], Freq { value: "가가가".into(), count: 2 });
    }
    #[test]
    fn 숫자는_크기로_비교() {
        let r = run("a\n9\n10\n-2\n");
        assert_eq!((r.columns[0].min.as_deref(), r.columns[0].max.as_deref()), (Some("-2"), Some("10")));
    }
    #[test]
    fn 빈값_표기와_공백() {
        let r = run("a,b\nNULL,1\n\\N,2\n\"  \",3\n x ,4\n");
        assert_eq!((r.columns[0].nulls, r.columns[0].untrimmed), (3, 1));
    }
    #[test]
    fn 유형_추정과_불일치() {
        let mut s = String::from("d,code,n\n");
        for i in 1..=19 { s += &format!("2024-01-{i:02},{i:03},1.5\n") }
        s += "2024-02-30,abc,1.5\n";
        let r = run(&s);
        assert_eq!((r.columns[0].kind.as_str(), r.columns[0].type_mismatch), ("날짜", 1));
        assert_eq!((r.columns[1].kind.as_str(), r.columns[1].type_mismatch), ("숫자코드", 1));
        assert_eq!(r.columns[2].kind, "실수");
        assert!(r.columns[2].issues.iter().any(|i| i.contains("단일값")));
    }
    #[test]
    fn 날짜_검증() {
        for ok in ["2024-02-29", "2024/12/31", "2024.01.01", "2024-01-01 23:59:59", "2024-01-01T10:00"] { assert!(is_sep_date(ok), "{ok}") }
        for no in ["2023-02-29", "2024-13-01", "2024-01/01", "2024-01-01 25:00", "가나다라마바사", "2024-1-1"] { assert!(!is_sep_date(no), "{no}") }
    }
    #[test]
    fn cp949_자동_인식() {
        let (b, _, _) = encoding_rs::EUC_KR.encode("이름,지역\n홍길동,서울\n");
        let r = with(&b, Options::default());
        assert_eq!((r.encoding.as_str(), r.columns[0].name.as_str(), r.columns[1].broken), ("CP949", "이름", 0));
        let bad = with(&b, Options { encoding: "utf-8".into(), ..Default::default() });
        assert_eq!(bad.columns[0].broken, 1);
    }
    #[test]
    fn 구분자_머리글_컬럼수() {
        assert_eq!(run("a|b\n1|2,3\n").delimiter, "|");
        assert_eq!(run("a\tb\n1\t2\n").delimiter, "탭");
        assert_eq!(run("a,b\n1\n1,2,3\n1,2\n").ragged_rows, 2);
        let o = Options { has_header: false, ..Default::default() };
        let r = with(b"1,2\n3,4\n", o);
        assert_eq!((r.rows, r.columns[0].name.as_str()), (2, "컬럼1"));
        assert_eq!(run("a,b\n\"x,\n\"\"y\"\"\",2\n").rows, 1);
    }
    #[test]
    fn 저장시_실제값_제외() {
        let r = run("주민번호\n900101-1234567\n910101-1234567\n");
        let s = r.for_save(false).to_json() + &to_csv(&[r.for_save(false)]);
        assert!(!s.contains("1234567") && s.contains("999999-9999999"));
        assert!(r.for_save(true).to_json().contains("900101-1234567"));
        assert_eq!(Report::from_json(&r.to_json()).unwrap().rows, 2);
        assert!(Report::from_json("{}").is_err());
    }
    #[test]
    fn 엑셀_수식_차단() {
        assert!(to_csv(&[run("a\n=1+1\n=2+2\n")]).contains("'=1+1"));
        assert_eq!(cell("-5"), "-5");
    }
    #[test]
    fn db_행_읽기() {
        let s = "\"ID\",\"NM\"\n\"NUMBER\",\"VARCHAR2\"\n\"\",\"이름\"\n\"1\",\"NULL\"\n\"2\",\"\"\n";
        let mut last = 0;
        let r = profile_rows(s.as_bytes(), "HR.EMP", "now", &mut |n| last = n).unwrap();
        assert_eq!((r.rows, last, r.columns[1].db_type.as_str(), r.columns[1].nulls), (2, 2, "VARCHAR2", 1));
        assert_eq!((r.columns[0].comment.as_str(), r.columns[1].comment.as_str()), ("", "이름"));
        let r = Report { comment: "=직원".into(), ..r };
        let csv = to_csv(&[r]);
        assert!(csv.lines().next().unwrap().contains("대상,테이블 커멘트,컬럼명,컬럼 커멘트,DB유형"));
        assert!(csv.contains("HR.EMP,'=직원,NM,이름,VARCHAR2"), "{csv}");
        // 컬럼이 하나이고 값이 비어도 행을 세어야 한다
        assert_eq!(profile_rows("\"A\"\n\"T\"\n\"\"\n\"\"\n\"\"\n".as_bytes(), "t", "n", &mut |_| {}).unwrap().rows, 2);
    }
    #[test]
    fn 파일_이름() {
        assert_eq!(file_stem("고객.v1.csv"), "고객.v1");
        assert_eq!(file_stem("HR.EMP"), "HR.EMP");
        assert_eq!(file_stem("a/b:c"), "a_b_c");
        assert_eq!(file_stem(".."), "결과");
    }
    #[test]
    fn 이전_결과_파일_호환() {
        let mut v: serde_json::Value = serde_json::from_str(&run("a\n1\n").to_json()).unwrap();
        for k in ["notes", "connection", "comment"] { v.as_object_mut().unwrap().remove(k); }
        v["columns"][0].as_object_mut().unwrap().retain(|k, _| k != "db_type" && k != "comment");
        assert!(Report::from_json(&v.to_string()).is_ok());
    }
    #[test]
    fn 천_단위_콤마() {
        assert_eq!([0, 999, 1000, 1234567].map(num), ["0", "999", "1,000", "1,234,567"]);
        let r = run(&format!("a,b\n{}", " x,1\n".repeat(1500)));
        assert!(r.columns[0].issues.contains(&"앞뒤 공백 1,500건".to_string()), "{:?}", r.columns[0].issues);
        // CSV의 숫자는 다른 프로그램이 읽을 수 있도록 콤마를 넣지 않는다
        assert!(to_csv(&[r]).contains(",1500,0,0.00,"));
    }
    #[test]
    fn 엑셀_시트() {
        let r = run("a\n<b>&\n=1+1\n");
        let has = |b: &[u8], s: &str| b.windows(s.len()).any(|w| w == s.as_bytes());
        let full = to_xlsx(&[r.clone()]);
        assert!(full.starts_with(b"PK") && has(&full, "상위값") && has(&full, "&lt;b&gt;&amp;"));
        assert!(!has(&to_xlsx(&[r.for_save(false)]), "&lt;b&gt;"));
        if let Ok(p) = std::env::var("DQ_XLSX_OUT") { std::fs::write(p, full).unwrap() }
    }
    #[test]
    fn 건너뛰기와_빈값_글자() {
        let o = Options { skip_rows: 2, null_text: "-, 없음".into(), ..Default::default() };
        let r = with("2024년 매출|현황\n\n작성자, 홍길동, 부서\na|b\n1|-\n2|없음\n3|NULL\n".as_bytes(), o);
        assert_eq!((r.delimiter.as_str(), r.rows, r.columns[0].name.as_str(), r.columns[1].nulls), ("|", 3, "a", 2));
        assert_eq!(run("a^b\n1^2\n").delimiter, "^");
        assert!(profile(b"a\n1\n", "t", "n", &Options { skip_rows: 9, ..Default::default() }).is_err());
    }
    #[test]
    fn 나누지_못한_파일은_측정하지_않음() {
        let run = |s: &str| profile(s.as_bytes(), "t.txt", "now", &Options::default());
        assert!(run("0001 홍길동    서울\n0002 김철수    부산\n").unwrap_err().contains("고정 길이"));
        assert_eq!(run("이름\n가\n나\n").unwrap()[0].rows, 2);
    }
    #[test]
    fn 엑셀_왕복() {
        // 저장 기능으로 만든 엑셀을 다시 읽어 시트별 결과를 확인한다
        let book = to_xlsx(&[run("a\n1\n2\n")]);
        let r = profile(&book, "결과.xlsx", "now", &Options::default()).unwrap();
        assert_eq!(r.iter().map(|r| r.source.as_str()).collect::<Vec<_>>(), ["결과.xlsx [요약]", "결과.xlsx [컬럼현황]", "결과.xlsx [패턴]", "결과.xlsx [상위값]"]);
        assert_eq!((r[3].rows, r[3].columns[3].name.as_str(), r[3].columns[3].kind.as_str()), (2, "건수", "정수"));
        assert_eq!(profile(&book, "x", "now", &Options { first_sheet_only: true, ..Default::default() }).unwrap().len(), 1);
    }
    #[test]
    fn 잘못된_입력() {
        let o = Options::default();
        assert!(profile(b"", "t", "n", &o).is_err());
        assert!(profile(b"PK\x03\x04zz", "t", "n", &o).unwrap_err().contains("엑셀"));
        assert_eq!(run("a,b\n").rows, 0);
    }
}
