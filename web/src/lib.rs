//! 브라우저용 연결부. JS가 메모리에 요청을 쓰고 결과 문자열을 읽어 간다.
use dq_core::{preview, profile, to_csv, to_xlsx, Options, Report};

/// JS가 쓸 버퍼를 확보한다. run/convert 호출이 이 버퍼를 회수한다.
#[no_mangle]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    Box::into_raw(vec![0u8; len].into_boxed_slice()) as *mut u8
}

/// # Safety
/// ptr와 len은 alloc으로 받은 값 그대로여야 하며 한 번만 넘겨야 한다.
unsafe fn take(ptr: *mut u8, len: usize) -> Vec<u8> {
    Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, len)).into_vec()
}

/// 결과 앞 4바이트에 길이를 넣어 돌려준다. JS는 읽은 뒤 release를 호출한다.
fn give(s: impl AsRef<[u8]>) -> *mut u8 {
    let s = s.as_ref();
    let mut v = (s.len() as u32).to_le_bytes().to_vec();
    v.extend_from_slice(s);
    Box::into_raw(v.into_boxed_slice()) as *mut u8
}

/// # Safety
/// give가 돌려준 포인터를 한 번만 넘겨야 한다.
#[no_mangle]
pub unsafe extern "C" fn release(ptr: *mut u8) {
    let n = u32::from_le_bytes(std::ptr::read(ptr as *const [u8; 4])) as usize;
    drop(take(ptr, n + 4));
}

fn err(e: String) -> String {
    serde_json::json!({ "error": e }).to_string()
}

/// # Safety
/// 두 버퍼 모두 alloc으로 받은 것이어야 한다. meta는 {source, at, options} JSON이다.
#[no_mangle]
pub unsafe extern "C" fn run(data: *mut u8, dlen: usize, meta: *mut u8, mlen: usize) -> *mut u8 {
    let (data, meta) = (take(data, dlen), take(meta, mlen));
    let m: serde_json::Value = serde_json::from_slice(&meta).unwrap_or_default();
    let opt: Options = serde_json::from_value(m["options"].clone()).unwrap_or_default();
    let text = |k: &str| m[k].as_str().unwrap_or("").to_string();
    give(profile(&data, &text("source"), &text("at"), &opt).map(|r| serde_json::to_string(&r).unwrap()).unwrap_or_else(err))
}

/// 원문 미리보기. meta는 {more, options} JSON이며 텍스트가 아니면 null을 돌려준다.
///
/// # Safety
/// 두 버퍼 모두 alloc으로 받은 것이어야 한다.
#[no_mangle]
pub unsafe extern "C" fn peek(data: *mut u8, dlen: usize, meta: *mut u8, mlen: usize) -> *mut u8 {
    let (data, meta) = (take(data, dlen), take(meta, mlen));
    let m: serde_json::Value = serde_json::from_slice(&meta).unwrap_or_default();
    let opt: Options = serde_json::from_value(m["options"].clone()).unwrap_or_default();
    give(serde_json::to_string(&preview(&data, m["more"] == true, &opt)).unwrap())
}

/// 읽기 설정 확인. 고정 길이면 컬럼 수와 자릿수 합계를 돌려준다.
///
/// # Safety
/// 버퍼는 alloc으로 받은 것이어야 한다.
#[no_mangle]
pub unsafe extern "C" fn check(json: *mut u8, len: usize) -> *mut u8 {
    let opt: Options = serde_json::from_slice(&take(json, len)).unwrap_or_default();
    give(match opt.check() {
        Ok(()) if opt.delimiter == "fixed" => { let (n, sum) = opt.width_total().unwrap_or_default(); serde_json::json!({ "columns": n, "total": sum }).to_string() }
        Ok(()) => "{}".into(),
        Err(e) => err(e),
    })
}

/// 저장용 변환. 결과 하나 또는 배열을 받는다. kind: 0=JSON(첫 결과), 1=CSV, 2=Excel
///
/// # Safety
/// 버퍼는 alloc으로 받은 것이어야 한다.
#[no_mangle]
pub unsafe extern "C" fn convert(json: *mut u8, len: usize, kind: u32, include_values: u32) -> *mut u8 {
    let s = String::from_utf8(take(json, len)).unwrap_or_default();
    let list = match serde_json::from_str::<Vec<Report>>(&s) { Ok(v) if !v.is_empty() => Ok(v), _ => Report::from_json(&s).map(|r| vec![r]) };
    give(match list {
        Ok(v) => {
            let v: Vec<Report> = v.iter().map(|r| r.for_save(include_values != 0)).collect();
            match kind { 2 => to_xlsx(&v), 1 => to_csv(&v).into_bytes(), _ => v[0].to_json().into_bytes() }
        }
        Err(e) => err(e).into_bytes(),
    })
}
