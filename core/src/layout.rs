//! 텍스트 한 줄을 컬럼으로 나누는 방법: 한 글자 구분자, 여러 글자 구분자, 고정 길이
use crate::{detect_delimiter, Options};
use std::borrow::Cow;

#[derive(Debug, PartialEq)]
pub enum Layout {
    /// 한 글자 구분자(따옴표로 묶은 값 지원)
    Csv(u8),
    /// 여러 글자 구분자(따옴표를 해석하지 않음)
    Text(String),
    Fixed(Vec<Field>),
}

/// 고정 길이 컬럼. 이름이 없으면 컬럼N으로 부른다.
#[derive(Debug, PartialEq)]
pub struct Field {
    pub name: String,
    pub width: usize,
}

impl Layout {
    pub fn label(&self) -> String {
        match self {
            Layout::Csv(b'\t') => "탭".into(),
            Layout::Csv(d) => (*d as char).to_string(),
            Layout::Text(s) => s.replace('\t', "→"),
            Layout::Fixed(_) => "고정 길이".into(),
        }
    }
}

/// "고객번호:6, 이름:12" 또는 "6, 12" 형식의 컬럼별 자릿수를 읽는다
pub fn fields(spec: &str) -> Result<Vec<Field>, String> {
    let items: Vec<&str> = spec.split([',', '\n']).map(str::trim).filter(|s| !s.is_empty()).collect();
    if items.is_empty() { return Err("컬럼별 자릿수를 입력하세요. 예: 고객번호:6, 이름:12".into()) }
    items.iter().enumerate().map(|(i, s)| {
        let (name, width) = s.rsplit_once(':').unwrap_or(("", s));
        match width.trim().parse::<usize>() {
            Ok(w) if (1..=100_000).contains(&w) => Ok(Field { name: if name.trim().is_empty() { format!("컬럼{}", i + 1) } else { name.trim().into() }, width: w }),
            _ => Err(format!("컬럼별 자릿수의 {}번째 항목({s})을 읽을 수 없습니다. 예: 고객번호:6, 이름:12", i + 1)),
        }
    }).collect()
}

/// 직접 입력한 구분자. 탭은 \t로 쓸 수 있다.
fn custom(o: &Options) -> Result<String, String> {
    let s = o.custom_delimiter.replace("\\t", "\t");
    if s.is_empty() { return Err("직접 입력할 구분자를 적으세요. 예: ||".into()) }
    if s.contains(['"', '\n', '\r']) { return Err("구분자에 큰따옴표나 줄바꿈은 쓸 수 없습니다.".into()) }
    Ok(s)
}

impl Options {
    /// 저장하기 전에 구분자와 자릿수 설정을 확인한다
    pub fn check(&self) -> Result<(), String> {
        match self.delimiter.as_str() {
            "custom" => custom(self).map(|_| ()),
            "fixed" => fields(&self.widths).map(|_| ()),
            _ => Ok(()),
        }
    }
    /// 고정 길이 설정의 (컬럼 수, 자릿수 합계)
    pub fn width_total(&self) -> Result<(usize, usize), String> {
        fields(&self.widths).map(|f| (f.len(), f.iter().map(|x| x.width).sum()))
    }
}

/// 글자가 차지하는 자릿수
fn cost(c: char, encoding: &str, by_char: bool) -> usize {
    if by_char { 1 }
    else if encoding == "UTF-8" { c.len_utf8() }
    else if encoding.starts_with("UTF-16") { c.len_utf16() * 2 }
    else if c.is_ascii() { 1 } else { 2 }
}
fn length(s: &str, encoding: &str, by_char: bool) -> usize { s.chars().map(|c| cost(c, encoding, by_char)).sum() }

/// 나눌 방법을 정한다. 측정해도 의미가 없으면 Err이고, 측정은 하되 알릴 것이 있으면 둘째 값에 담는다.
pub fn plan(body: &str, encoding: &str, opt: &Options) -> Result<(Layout, Option<String>), String> {
    let rows: Vec<&str> = body.lines().filter(|l| !l.trim().is_empty()).take(50).collect();
    let first = rows.first().copied().unwrap_or("");
    let most = |f: &dyn Fn(&str) -> bool| rows.iter().filter(|l| f(l)).count() * 10 >= rows.len() * 9;
    let missing = |d: &str| format!("첫 행에 설정한 구분자({})가 없습니다. 환경설정의 구분자를 확인하세요.", d.replace('\t', "탭"));

    if opt.delimiter == "fixed" {
        let f = fields(&opt.widths)?;
        let total: usize = f.iter().map(|x| x.width).sum();
        let before_last = total - f.last().map_or(0, |x| x.width);
        // 줄 끝의 공백이 지워진 파일도 있으므로 마지막 컬럼에 걸치기만 하면 맞는 것으로 본다
        let fits = |l: &&&str| { let n = length(l.trim_end(), encoding, opt.width_by_char); n <= total && n > before_last };
        let bad = rows.iter().filter(|l| !fits(l)).copied().collect::<Vec<_>>();
        if bad.len() * 2 > rows.len() {
            return Err(format!("자릿수 합계({total})와 줄 길이({}바이트, {}글자)가 맞지 않습니다. 환경설정의 컬럼별 자릿수를 확인하세요.",
                length(bad[0], encoding, false), length(bad[0], encoding, true)));
        }
        return Ok((Layout::Fixed(f), None));
    }
    if opt.delimiter == "custom" {
        let d = custom(opt)?;
        if !rows.is_empty() && !first.contains(&d) { return Err(missing(&d)) }
        return Ok((if d.len() == 1 { Layout::Csv(d.as_bytes()[0]) } else { Layout::Text(d) }, None));
    }
    let auto = opt.delimiter == "auto";
    let d = if auto { detect_delimiter(body) } else if opt.delimiter.len() == 1 { opt.delimiter.as_bytes()[0] } else { return Err("알 수 없는 구분자 설정입니다. 환경설정에서 다시 선택하세요.".into()) };
    let c = d as char;
    if rows.is_empty() { return Ok((Layout::Csv(d), None)) }
    if c != ',' && c != '\t' {
        // ||처럼 이어 쓴 구분자. 첫 행에 한 글자짜리가 섞여 있으면 빈 컬럼으로 본다.
        let run = |n: usize| c.to_string().repeat(n);
        if let Some(t) = [3, 2].map(run).into_iter().find(|t| first.contains(t.as_str()) && !first.replace(t.as_str(), "").contains(c) && most(&|l| l.contains(t.as_str()))) {
            if auto { return Ok((Layout::Text(t), None)) }
            return Err(format!("두 글자 이상의 구분자({t})를 쓰는 파일로 보여 컬럼을 나누지 못했습니다. 환경설정에서 구분자를 자동이나 직접 입력으로 바꾸세요."));
        }
    }
    if first.contains(c) { return Ok((Layout::Csv(d), None)) }
    // 여러 칸의 공백으로 줄을 맞춘 파일은 고정 길이로 본다
    if rows.len() > 1 && most(&|l| l.trim().contains("  ")) {
        let n = length(first, encoding, false);
        let size = if rows.iter().all(|l| length(l, encoding, false) == n) { format!("(한 줄 {n}바이트)") } else { String::new() };
        return Err(format!("자릿수로 나눈 고정 길이 파일로 보여 컬럼을 나누지 못했습니다{size}. 환경설정에서 구분자를 고정 길이로 바꾸고 컬럼별 자릿수를 입력하세요."));
    }
    // 컬럼이 하나인 목록일 수 있으므로 측정은 한다
    if auto { Ok((Layout::Csv(d), Some("구분자를 찾지 못해 한 줄을 컬럼 하나로 읽었습니다.".into()))) } else { Err(missing(&c.to_string())) }
}

/// 고정 길이 한 줄을 나눈다. raw는 인코딩을 풀기 전 바이트이다.
/// 바이트 기준이면 원본을 그대로 잘라, 깨진 글자가 있어도 뒤 컬럼이 밀리지 않는다.
/// 자릿수 합계보다 긴 줄은 남은 부분을 하나 더 붙여 돌려준다.
pub fn cut<'a>(line: &'a str, raw: &'a [u8], encoding: &str, by_char: bool, f: &[Field]) -> Vec<Cow<'a, str>> {
    let mut out = Vec::with_capacity(f.len() + 1);
    if !by_char && !encoding.starts_with("UTF-16") {
        let mut rest = raw;
        for x in f {
            if rest.is_empty() { break }
            let (a, b) = rest.split_at(x.width.min(rest.len()));
            out.push(if encoding == "UTF-8" { String::from_utf8_lossy(a) } else { encoding_rs::EUC_KR.decode_without_bom_handling(a).0 });
            rest = b;
        }
        if out.len() == f.len() && !rest.trim_ascii().is_empty() { out.push(Cow::Borrowed("+")) }
        return out;
    }
    let mut rest = line;
    for x in f {
        if rest.is_empty() { break }
        let (mut used, mut end) = (0, rest.len());
        for (i, c) in rest.char_indices() {
            if used >= x.width { end = i; break }
            used += cost(c, encoding, by_char);
        }
        let (a, b) = rest.split_at(end);
        out.push(Cow::Borrowed(a));
        rest = b;
    }
    if out.len() == f.len() && !rest.trim().is_empty() { out.push(Cow::Borrowed("+")) }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile;
    fn opt(d: &str, custom: &str, widths: &str) -> Options {
        Options { delimiter: d.into(), custom_delimiter: custom.into(), widths: widths.into(), ..Default::default() }
    }
    #[test]
    fn 자릿수_입력() {
        assert_eq!(opt("fixed", "", "번호:6, 이름:12\n8").width_total(), Ok((3, 26)));
        assert_eq!(fields("번호:6,8").unwrap()[1].name, "컬럼2");
        for bad in ["", " , ", "이름:가", "0", "-3", "6;12"] { assert!(opt("fixed", "", bad).check().is_err(), "{bad}") }
        assert!(opt("custom", "", "").check().is_err() && opt("custom", "@@", "").check().is_ok());
    }
    #[test]
    fn 고정_길이() {
        let text = "0001홍길동    서울  \r\n\r\n0002남궁민수  부산\r\n0003          대구  \r\n";
        let spec = "번호:4, 이름:10, 도시:6";
        let cp949 = encoding_rs::EUC_KR.encode(text).0.into_owned();
        let r = profile(&cp949, "a.txt", "n", &opt("fixed", "", spec)).unwrap().remove(0);
        assert_eq!((r.rows, r.ragged_rows, r.delimiter.as_str(), r.encoding.as_str()), (3, 0, "고정 길이", "CP949"));
        assert_eq!(r.columns.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["번호", "이름", "도시"]);
        assert_eq!((r.columns[1].nulls, r.columns[2].distinct, r.columns[2].issues.len()), (1, 3, 0));
        assert_eq!(r.columns[1].max.as_deref().unwrap_or(""), "홍길동");
        // 글자 기준
        let o = Options { width_by_char: true, ..opt("fixed", "", "2,3,2") };
        let r = profile("01홍길동서울\n02김철수부산\n".as_bytes(), "a", "n", &o).unwrap().remove(0);
        assert_eq!((r.columns[1].min.as_deref().unwrap_or(""), r.columns[2].max.as_deref().unwrap_or("")), ("김철수", "서울"));
        // 자릿수가 틀리거나 CSV면 측정하지 않는다
        assert!(profile(&cp949, "a", "n", &opt("fixed", "", "4,4")).unwrap_err().contains("합계(8)"));
        assert!(profile(b"a,b\n1,2\n", "a", "n", &opt("fixed", "", spec)).is_err());
    }
    #[test]
    fn 깨진_글자가_있어도_밀리지_않음() {
        let mut b = b"01".to_vec();
        b.extend([0xC8, 0x20, 0x41, 0x20]); // 짝이 없는 한글 앞 바이트
        b.extend(b"999\n02AAAA888\n");
        let o = Options { encoding: "cp949".into(), ..opt("fixed", "", "2,4,3") };
        let r = profile(&b, "a", "n", &o).unwrap().remove(0);
        assert_eq!((r.columns[2].min.as_deref().unwrap_or(""), r.columns[2].max.as_deref().unwrap_or("")), ("888", "999"));
    }
    #[test]
    fn 여러_글자_구분자() {
        let s = "코드||이름||비고\n1||가||\n2||나|다||x\n3||라\n".as_bytes();
        for o in [opt("custom", "||", ""), Options::default()] {
            let r = profile(s, "a", "n", &o).unwrap().remove(0);
            assert_eq!((r.rows, r.columns.len(), r.ragged_rows, r.delimiter.as_str()), (3, 3, 1, "||"));
            assert_eq!((r.columns[1].max.as_deref().unwrap_or(""), r.columns[2].nulls), ("라", 2));
        }
        assert_eq!(profile(b"a@@b\n1@@2\n", "a", "n", &opt("custom", "@@", "")).unwrap()[0].columns.len(), 2);
        assert_eq!(profile(b"a#b\n\"1#x\"#2\n", "a", "n", &opt("custom", "#", "")).unwrap()[0].columns[0].max.as_deref(), Some("1#x"));
        assert!(profile(b"a,b\n1,2\n", "a", "n", &opt("custom", "@@", "")).is_err());
        // 끝 컬럼이 비어 있는 한 글자 구분자 파일
        assert_eq!(profile(b"a|b|c||\n1|2|3||\n", "a", "n", &Options::default()).unwrap()[0].delimiter, "|");
        // 건너뛴 행 다음부터 읽는다
        let o = Options { skip_rows: 1, ..opt("custom", "@@", "") };
        assert_eq!(profile("제목\n\na@@b\n1@@2\n".as_bytes(), "a", "n", &o).unwrap()[0].columns[0].name, "a");
    }
}
