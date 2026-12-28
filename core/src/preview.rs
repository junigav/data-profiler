//! 텍스트 파일 원문 미리보기. 화면 표시에만 쓰고 결과 파일에는 넣지 않는다.
use crate::{after_rows, decode, excel, layout, Options};
use serde::Serialize;

const MAX_BYTES: usize = 1 << 20;
const MAX_LINES: usize = 500;
const MAX_CHARS: usize = 1000;

#[derive(Clone, Debug, Serialize)]
pub struct Preview {
    pub encoding: String,
    pub lines: Vec<String>,
    /// 파일의 앞부분만 담았는지 여부
    pub partial: bool,
    /// 표로 나누지 못한 것으로 보이는 이유. 정상이면 없다.
    pub problem: Option<String>,
}

/// 이진 파일로 보이는지 확인한다(UTF-16은 텍스트로 본다)
pub fn is_binary(data: &[u8]) -> bool {
    data.starts_with(b"%PDF") || (encoding_rs::Encoding::for_bom(data).is_none() && data[..data.len().min(8192)].contains(&0))
}

/// 엑셀이나 이진 파일이면 None이다. more는 data 뒤에 내용이 더 있는지 여부이다.
pub fn preview(data: &[u8], more: bool, opt: &Options) -> Option<Preview> {
    if data.is_empty() || excel::is_excel(data) || is_binary(data) { return None }
    let cut = more || data.len() > MAX_BYTES;
    let mut head = &data[..data.len().min(MAX_BYTES)];
    if cut {
        // 글자 중간에서 잘리면 인코딩을 잘못 판단하므로 마지막 줄바꿈까지만 쓴다
        let utf16 = encoding_rs::Encoding::for_bom(data).is_some_and(|(e, _)| e.name().starts_with("UTF-16"));
        head = if utf16 { &head[..head.len() / 2 * 2] } else { &head[..head.iter().rposition(|b| *b == b'\n').map_or(head.len(), |p| p + 1)] };
    }
    let (text, encoding) = decode(head, &opt.encoding).ok()?;
    let mut lines: Vec<String> = text.lines().take(MAX_LINES + 1)
        .map(|l| if l.chars().count() > MAX_CHARS { l.chars().take(MAX_CHARS).chain(['…']).collect() } else { l.to_string() }).collect();
    let partial = cut || lines.len() > MAX_LINES;
    lines.truncate(MAX_LINES);
    Some(Preview { encoding: encoding.into(), lines, partial, problem: layout::plan(after_rows(&text, opt.skip_rows), encoding, opt).map_or_else(Some, |p| p.1) })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn why(s: &str) -> Option<String> { preview(s.as_bytes(), false, &Options::default()).unwrap().problem }
    #[test]
    fn 읽지_못하는_형식_판별() {
        assert_eq!(why("a,b\n1,2\n"), None);
        assert_eq!(why("a|b||\n1|2|3|4\n5|6|7|8\n"), None);
        assert_eq!(why("코드||이름\n1||가\n2||나\n"), None);
        let o = Options { delimiter: "|".into(), ..Default::default() };
        assert!(preview("코드||이름\n1||가\n".as_bytes(), false, &o).unwrap().problem.unwrap().contains("두 글자"));
        assert!(why("0001 홍길동    서울\n0002 김철수    부산\n").unwrap().contains("고정 길이"));
        assert!(why("메모 한 줄\n둘째 줄\n").unwrap().contains("구분자를 찾지 못해"));
        let o = Options { delimiter: "\t".into(), ..Default::default() };
        assert!(preview(b"a,b\n1,2\n", false, &o).unwrap().problem.unwrap().contains("탭"));
    }
    #[test]
    fn 앞부분만_읽기() {
        let s = "가나다,1\n".repeat(200_000);
        let p = preview(s.as_bytes(), false, &Options::default()).unwrap();
        assert_eq!((p.encoding.as_str(), p.lines.len(), p.partial, p.lines[499].as_str()), ("UTF-8", 500, true, "가나다,1"));
        // 글자 중간에서 잘린 조각도 UTF-8로 인식해야 한다
        assert_eq!(preview(&s.as_bytes()[..100_001], true, &Options::default()).unwrap().encoding, "UTF-8");
        assert!(preview(b"PK\x03\x04", false, &Options::default()).is_none() && preview(b"a\0b", false, &Options::default()).is_none());
    }
}
