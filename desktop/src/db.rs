//! DB 접속 설정과 JDBC 모듈(Java) 실행
use dq_core::{profile_rows, Options, Report};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// DB 종류별 접속 URL 예시
pub const KINDS: [(&str, &str); 8] = [
    ("PostgreSQL", "jdbc:postgresql://호스트:5432/DB이름"),
    ("Oracle", "jdbc:oracle:thin:@//호스트:1521/서비스명"),
    ("Tibero", "jdbc:tibero:thin:@호스트:8629:DB이름"),
    ("MySQL", "jdbc:mysql://호스트:3306/DB이름"),
    ("MariaDB", "jdbc:mariadb://호스트:3306/DB이름"),
    ("CUBRID", "jdbc:cubrid:호스트:33000:DB이름:::"),
    ("SQL Server", "jdbc:sqlserver://호스트:1433;databaseName=DB이름;encrypt=true"),
    ("기타", "jdbc:"),
];

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Conn {
    pub name: String,
    pub kind: String,
    pub url: String,
    pub user: String,
    /// 비어 있음(실행할 때 입력) | ${환경변수} | dpapi:암호문
    pub password: String,
    pub schema: String,
    /// drivers 폴더의 파일 이름. 비우면 자동으로 찾는다.
    pub driver_jar: String,
    pub driver_class: String,
    /// US7ASCII 등으로 저장된 한글을 MS949로 다시 해석한다
    pub fix_korean: bool,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// 테이블별 최대 읽기 건수(0은 전체)
    pub max_rows: u64,
    /// 파일 읽기 설정
    pub file: Options,
    pub connections: Vec<Conn>,
}

/// 프로그램 폴더. DQ_HOME 환경변수로 바꿀 수 있다.
pub fn home() -> PathBuf {
    if let Some(h) = std::env::var_os("DQ_HOME") { return h.into() }
    std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default()
}
pub fn config_path() -> PathBuf { home().join("config").join("connections.json") }
pub fn drivers_dir() -> PathBuf { home().join("drivers") }

impl Config {
    pub fn load(p: &Path) -> Result<Config, String> {
        match std::fs::read_to_string(p) {
            Ok(s) => serde_json::from_str(s.trim_start_matches('\u{feff}')).map_err(|e| format!("설정 파일 형식이 올바르지 않습니다: {} ({e})", p.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(format!("설정 파일을 열 수 없습니다: {e}")),
        }
    }
    /// 쓰다가 중단되어도 기존 설정이 남도록 임시 파일에 쓴 뒤 바꾼다
    pub fn save(&self, p: &Path) -> Result<(), String> {
        let run = || -> std::io::Result<()> {
            std::fs::create_dir_all(p.parent().unwrap())?;
            let tmp = p.with_extension("tmp");
            std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
            std::fs::rename(tmp, p)
        };
        run().map_err(|e| format!("설정을 저장하지 못했습니다: {e}"))
    }
}

pub fn jars() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(drivers_dir()).into_iter().flatten().flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.to_ascii_lowercase().ends_with(".jar")).collect();
    v.sort();
    v
}

/// 함께 배포한 Java를 우선 쓰고, 없으면 PC에 설치된 Java를 찾는다
pub fn java() -> Option<PathBuf> {
    let own = home().join("runtime/bin/java.exe");
    let env = std::env::var_os("JAVA_HOME").map(|h| Path::new(&h).join("bin/java.exe"));
    let path = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).map(|d| d.join("java.exe")).collect::<Vec<_>>()).unwrap_or_default();
    [Some(own), env].into_iter().flatten().chain(path).find(|p| p.is_file())
}

/// 실행 중인 Java 프로세스를 중지하기 위한 손잡이
#[derive(Clone, Default)]
pub struct Cancel {
    flag: Arc<AtomicBool>,
    /// 표준입력을 닫으면 모듈이 DB 쿼리를 취소하고 끝난다
    run: Arc<Mutex<Option<(Child, Option<ChildStdin>)>>>,
}
impl Cancel {
    pub fn stop(&self) {
        self.flag.store(true, Ordering::SeqCst);
        let id = match self.run.lock().unwrap().as_mut() { Some((c, stdin)) => { drop(stdin.take()); c.id() } None => return };
        // 모듈이 응답하지 않을 때만 강제로 끝낸다
        let run = self.run.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(6));
            if let Some((c, _)) = run.lock().unwrap().as_mut().filter(|r| r.0.id() == id) { let _ = c.kill(); }
        });
    }
    pub fn stopped(&self) -> bool { self.flag.load(Ordering::SeqCst) }
}

/// JDBC 모듈을 실행하고 표준출력을 read로 처리한다. 모듈이 실패하면 읽은 내용은 버린다.
fn call<T>(c: &Conn, password: &str, extra: &[(&str, &str)], cancel: &Cancel, read: impl FnOnce(&mut dyn Read) -> Result<T, String>) -> Result<(T, Vec<String>), String> {
    let java = java().ok_or("Java 실행 환경을 찾을 수 없습니다. 프로그램 폴더의 runtime 폴더를 확인하세요.")?;
    let jar = home().join("lib").join("dq-jdbc.jar");
    if !jar.is_file() { return Err(format!("JDBC 연결 모듈이 없습니다: {}", jar.display())) }
    let drivers = drivers_dir().display().to_string();
    let fix = c.fix_korean.to_string();
    let mut req = String::new();
    for (k, v) in [("drivers", drivers.as_str()), ("url", &c.url), ("user", &c.user), ("password", password), ("jar", &c.driver_jar),
        ("class", &c.driver_class), ("fix_korean", &fix)].iter().chain(extra) {
        if v.contains(['\n', '\r']) { return Err("접속 설정에 줄바꿈을 넣을 수 없습니다.".into()) }
        req += &format!("{k}={v}\n");
    }
    let mut cmd = Command::new(java);
    cmd.args(["-Xmx512m", "-Dfile.encoding=UTF-8", "-cp"]).arg(jar).arg("dq.jdbc.Bridge")
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000); // 콘솔 창을 띄우지 않는다
    let mut child = cmd.spawn().map_err(|e| format!("Java를 실행하지 못했습니다: {e}"))?;
    let (mut stdin, mut out, err) = (child.stdin.take().unwrap(), child.stdout.take().unwrap(), child.stderr.take().unwrap());
    let log = std::thread::spawn(move || BufReader::new(err).lines().map_while(Result::ok).collect::<Vec<_>>());
    let sent = stdin.write_all((req + ".\n").as_bytes());
    *cancel.run.lock().unwrap() = Some((child, Some(stdin)));
    // 프로세스를 등록하기 직전에 중지를 눌렀을 수도 있다
    if cancel.stopped() { cancel.stop() }
    let got = read(&mut out);
    drop(out);
    let log = log.join().unwrap_or_default();
    let (mut child, _stdin) = cancel.run.lock().unwrap().take().unwrap();
    let status = child.wait();
    if cancel.stopped() { return Err("중지했습니다.".into()) }
    if let Some(e) = log.iter().find_map(|l| l.strip_prefix("ERROR:")) { return Err(e.to_string()) }
    if !status.is_ok_and(|s| s.success()) || sent.is_err() {
        return Err(format!("JDBC 연결 모듈이 비정상 종료되었습니다. {}", log.last().map_or("", String::as_str)));
    }
    Ok((got?, log.iter().filter_map(|l| l.strip_prefix("NOTE:")).map(str::to_string).collect()))
}

/// 모듈의 CSV 출력을 행 목록으로 읽는다
fn records(r: &mut dyn Read) -> Result<Vec<Vec<String>>, String> {
    let mut rd = csv::ReaderBuilder::new().has_headers(false).flexible(true).from_reader(r);
    rd.records().map(|x| x.map(|x| x.iter().map(str::to_string).collect()).map_err(|e| e.to_string())).collect()
}

/// 접속 시험. DB와 드라이버 버전을 돌려준다.
pub fn test(c: &Conn, pw: &str, cancel: &Cancel) -> Result<String, String> {
    let (v, _) = call(c, pw, &[("cmd", "test")], cancel, records)?;
    Ok(v.first().map(|r| r.join(" / ")).unwrap_or_default())
}

#[derive(Clone, PartialEq)]
pub struct Table {
    pub schema: String,
    pub name: String,
    pub remark: String,
    /// DB 딕셔너리에 저장된 건수. 통계가 없거나 뷰이면 None이다.
    pub rows: Option<u64>,
    /// 통계 기준 시각. DB가 알려 주지 않으면 빈 값이다.
    pub rows_at: String,
}
impl Table {
    pub fn full(&self) -> String {
        if self.schema.is_empty() { self.name.clone() } else { format!("{}.{}", self.schema, self.name) }
    }
}

pub fn tables(c: &Conn, pw: &str, cancel: &Cancel) -> Result<(Vec<Table>, Vec<String>), String> {
    let (v, notes) = call(c, pw, &[("cmd", "tables"), ("schema", &c.schema)], cancel, records)?;
    let at = |r: &Vec<String>, i: usize| r.get(i).cloned().unwrap_or_default();
    Ok((v.iter().map(|r| Table { schema: at(r, 0), name: at(r, 1), remark: at(r, 3), rows: at(r, 4).parse().ok(), rows_at: at(r, 5) }).collect(), notes))
}

pub fn profile(c: &Conn, pw: &str, t: &Table, max: u64, at: &str, cancel: &Cancel, progress: &mut dyn FnMut(u64)) -> Result<Report, String> {
    let max = max.to_string();
    let extra = [("cmd", "rows"), ("schema", t.schema.as_str()), ("table", t.name.as_str()), ("max", max.as_str())];
    let (mut r, notes) = call(c, pw, &extra, cancel, |out| profile_rows(out, &t.full(), at, progress))?;
    r.connection = c.name.clone();
    r.comment = t.remark.clone();
    r.notes = notes;
    Ok(r)
}

/// 윈도우 사용자 계정으로 암호화한다. 다른 PC나 다른 계정에서는 풀 수 없다.
fn dpapi(data: &[u8], encrypt: bool) -> Option<Vec<u8>> {
    use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::*};
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    use std::ptr::{null, null_mut};
    // SAFETY: 입력은 호출 동안 유효하고, 성공 시 받은 버퍼는 복사한 뒤 LocalFree로 해제한다
    unsafe {
        let ok = if encrypt { CryptProtectData(&input, null(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out) }
            else { CryptUnprotectData(&input, null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out) };
        if ok == 0 { return None }
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData as _);
        Some(v)
    }
}

pub fn seal(pw: &str) -> Result<String, String> {
    if pw.is_empty() || (pw.starts_with("${") && pw.ends_with('}')) { return Ok(pw.into()) }
    let b = dpapi(pw.as_bytes(), true).ok_or("비밀번호를 암호화하지 못했습니다.")?;
    Ok("dpapi:".to_string() + &b.iter().map(|x| format!("{x:02x}")).collect::<String>())
}

/// 저장된 비밀번호를 푼다. 실행할 때 입력해야 하면 None이다.
pub fn unseal(saved: &str) -> Option<String> {
    let Some(h) = saved.strip_prefix("dpapi:") else { return (!saved.is_empty()).then(|| saved.to_string()) };
    let b: Option<Vec<u8>> = (0..h.len() / 2).map(|i| h.get(i * 2..i * 2 + 2).and_then(|x| u8::from_str_radix(x, 16).ok())).collect();
    String::from_utf8(dpapi(&b?, false)?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn 비밀번호_암호화() {
        let s = seal("비밀 pw=1").unwrap();
        assert!(s.starts_with("dpapi:") && !s.contains("pw"));
        assert_eq!(unseal(&s).as_deref(), Some("비밀 pw=1"));
        assert_eq!(seal("${DB_PW}").unwrap(), "${DB_PW}");
        assert_eq!((unseal(""), unseal("dpapi:00zz"), unseal("dpapi:0011")), (None, None, None));
    }
    #[test]
    fn 설정_저장과_오류() {
        let d = std::env::temp_dir().join(format!("dq-cfg-{}", std::process::id()));
        let p = d.join("config/connections.json");
        assert!(Config::load(&p).unwrap().connections.is_empty());
        let c = Config { max_rows: 10, file: Options::default(), connections: vec![Conn { name: "운영".into(), ..Default::default() }] };
        c.save(&p).unwrap();
        c.save(&p).unwrap();
        assert_eq!(Config::load(&p).unwrap().connections[0].name, "운영");
        std::fs::write(&p, "{broken").unwrap();
        assert!(Config::load(&p).is_err());
        std::fs::remove_dir_all(d).unwrap();
    }
    /// 실제 DB가 필요한 시험: DQ_HOME과 DQ_TEST_URL을 지정하고 --ignored로 실행한다
    #[test]
    #[ignore]
    fn 큰_조회_중지() {
        let c = Conn { url: std::env::var("DQ_TEST_URL").unwrap(), user: "poc".into(), ..Default::default() };
        let cancel = Cancel::default();
        let stopper = cancel.clone();
        std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_secs(3)); stopper.stop() });
        let (t0, mut n) = (std::time::Instant::now(), 0);
        let t = Table { schema: "public".into(), name: std::env::var("DQ_TEST_TABLE").unwrap(), remark: String::new(), rows: None, rows_at: String::new() };
        let r = profile(&c, "", &t, 0, "now", &cancel, &mut |k| n = k);
        assert_eq!(r.err().as_deref(), Some("중지했습니다."));
        assert!(t0.elapsed().as_secs() < 6, "{n} {:?}", t0.elapsed());
    }
}
