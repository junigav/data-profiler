//! 결과 파일 보관과 조회
use dq_core::Report;
use std::path::{Path, PathBuf};

pub struct Item {
    pub path: PathBuf,
    pub source: String,
    pub connection: String,
    pub comment: String,
    pub at: String,
    pub rows: u64,
    pub columns: usize,
    pub issues: usize,
}

/// exe 옆의 results 폴더. 쓸 수 없는 위치면 사용자 폴더를 사용한다.
pub fn results_dir() -> PathBuf {
    let near = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("results")));
    if let Some(d) = near {
        let probe = d.join(".write_test");
        if std::fs::create_dir_all(&d).is_ok() && std::fs::write(&probe, b"").is_ok() {
            let _ = std::fs::remove_file(probe);
            return d;
        }
    }
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("data-profiler").join("results")
}

/// 기존 결과를 덮어쓰지 않도록 새 이름으로 저장한다
pub fn save_auto(dir: &Path, r: &Report) -> Result<PathBuf, String> {
    use std::io::Write;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let stem = dq_core::file_stem(&r.source);
    let at: String = r.profiled_at.chars().filter(|c| c.is_ascii_digit()).collect();
    for i in 0..1000 {
        let tail = if i == 0 { String::new() } else { format!("_{i}") };
        let p = dir.join(format!("{stem}_{at}{tail}.json"));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&p) {
            Ok(mut f) => return f.write_all(r.to_json().as_bytes()).map(|_| p).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("같은 이름의 결과가 너무 많습니다.".into())
}

pub fn load(p: &Path) -> Result<Report, String> {
    Report::from_json(&std::fs::read_to_string(p).map_err(|e| format!("결과 파일을 열 수 없습니다: {e}"))?)
}

/// 최근 실행 순. 결과 형식이 아닌 파일은 건너뛴다.
pub fn list(dir: &Path) -> Vec<Item> {
    let mut v: Vec<Item> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("json")))
        .filter_map(|p| load(&p).ok().map(|r| Item {
            issues: r.issue_count(), source: r.source, connection: r.connection, comment: r.comment, at: r.profiled_at, rows: r.rows, columns: r.columns.len(), path: p,
        })).collect();
    v.sort_by(|a, b| b.at.cmp(&a.at));
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn 보관과_조회() {
        let dir = std::env::temp_dir().join(format!("dq-store-{}", std::process::id()));
        let r = dq_core::profile("a\n1\n2\n".as_bytes(), "고객.csv", "2026-01-02 03:04:05", &Default::default()).unwrap().remove(0);
        let (a, b) = (save_auto(&dir, &r).unwrap(), save_auto(&dir, &r).unwrap());
        assert_ne!(a, b);
        assert!(a.ends_with("고객_20260102030405.json"));
        std::fs::write(dir.join("other.json"), "{}").unwrap();
        let l = list(&dir);
        assert_eq!((l.len(), l[0].rows, l[0].source.as_str()), (2, 2, "고객.csv"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
