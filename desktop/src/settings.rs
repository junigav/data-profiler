//! 환경설정 화면: DB 접속과 JDBC 파일 관리
use crate::{button, combo, db, panel, App, Msg, BLUE, GRAY, GREEN, NAVY, RED};
use dq_core::Options;
use eframe::egui::{self, RichText};

/// 편집 중인 접속. index가 없으면 신규이다.
pub struct Form {
    index: Option<usize>,
    conn: db::Conn,
    password: String,
    keep_password: bool,
    confirm_delete: bool,
}

impl Form {
    pub fn new() -> Form {
        let (kind, url) = db::KINDS[0];
        Form { index: None, conn: db::Conn { kind: kind.into(), url: url.into(), ..Default::default() }, password: String::new(), keep_password: false, confirm_delete: false }
    }
    pub fn open(cfg: &db::Config, i: usize) -> Form {
        match cfg.connections.get(i) {
            Some(c) => Form { index: Some(i), keep_password: !c.password.is_empty(), conn: c.clone(), password: String::new(), confirm_delete: false },
            None => Form::new(),
        }
    }
}

const ENCODINGS: [(&str, &str); 3] = [("auto", "자동"), ("utf-8", "UTF-8"), ("cp949", "CP949(EUC-KR)")];
const DELIMITERS: [(&str, &str); 9] = [("auto", "자동"), (",", "콤마 ,"), ("\t", "탭"), ("|", "파이프 |"), (";", "세미콜론 ;"), ("^", "캐럿 ^"), ("~", "물결 ~"), ("custom", "직접 입력"), ("fixed", "고정 길이(자릿수)")];

/// 실행 화면에 보여 줄 읽기 설정 요약
pub fn summary(o: &Options) -> String {
    let name = |l: &[(&'static str, &'static str)], v: &str| l.iter().find(|x| x.0 == v).map_or("직접 지정", |x| x.1);
    let header = if o.has_header { "첫 행 컬럼명" } else { "컬럼명 없음" };
    let split = match o.delimiter.as_str() {
        "fixed" => format!("고정 길이 {}개 컬럼", o.width_total().map_or(0, |w| w.0)),
        "custom" => format!("구분자 {} · {header}", o.custom_delimiter),
        d => format!("구분자 {} · {header}", name(&DELIMITERS, d)),
    };
    let mut s = format!("인코딩 {} · {split}", name(&ENCODINGS, &o.encoding));
    if o.skip_rows > 0 { s += &format!(" · 앞 {}행 건너뜀", o.skip_rows) }
    s
}

impl App {
    pub fn settings(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.db_tab, false, RichText::new("파일 읽기").size(14.0));
            ui.selectable_value(&mut self.db_tab, true, RichText::new("DB 접속").size(14.0));
        });
        ui.add_space(4.0);
        if self.db_tab { self.db_settings(ui) } else { self.file_settings(ui) }
    }

    fn file_settings(&mut self, ui: &mut egui::Ui) {
        panel(ui, |ui| ui.label("CSV, Excel(xlsx, xls, xlsm, xlsb), 텍스트 파일을 읽는 방법입니다. 저장하면 다음 실행부터 적용됩니다."));
        ui.add_space(8.0);
        let f = &mut self.file_form;
        egui::Grid::new("file_form").num_columns(2).spacing([16.0, 12.0]).show(ui, |ui| {
            ui.label(RichText::new("공통").strong().color(NAVY));
            ui.end_row();
            ui.label("컬럼명");
            ui.checkbox(&mut f.has_header, "첫 행은 컬럼명");
            ui.end_row();
            ui.label("건너뛸 행");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut f.skip_rows).range(0..=1000).suffix("행"));
                ui.label(RichText::new("컬럼명 위에 있는 제목 등의 행 수(빈 행은 세지 않음)").color(GRAY));
            });
            ui.end_row();
            ui.label("빈값으로 볼 글자");
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut f.null_text).desired_width(260.0));
                ui.label(RichText::new("콤마로 구분, 예: NULL, \\N, -, 없음").color(GRAY));
            });
            ui.end_row();
            ui.label(RichText::new("CSV · 텍스트").strong().color(NAVY));
            ui.end_row();
            ui.label("");
            ui.horizontal(|ui| {
                combo(ui, "인코딩", &mut f.encoding, &ENCODINGS);
                combo(ui, "구분자", &mut f.delimiter, &DELIMITERS);
                if f.delimiter == "custom" {
                    ui.add(egui::TextEdit::singleline(&mut f.custom_delimiter).desired_width(80.0));
                    ui.label(RichText::new("여러 글자 가능, 예: || 또는 @@ (탭은 \\t)").color(GRAY));
                }
            });
            ui.end_row();
            if f.delimiter == "fixed" {
                ui.label("컬럼별 자릿수");
                ui.vertical(|ui| {
                    ui.add(egui::TextEdit::multiline(&mut f.widths).desired_width(620.0).desired_rows(3).hint_text("고객번호:6, 이름:12, 주소:20"));
                    ui.label(RichText::new("컬럼명:자릿수를 콤마나 줄바꿈으로 구분합니다. 첫 행부터 데이터로 읽으며, 제목이나 컬럼명 행이 있으면 건너뛸 행에 적으세요.").color(GRAY));
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut f.width_by_char, false, "바이트 기준(CP949 한글 2, UTF-8 한글 3)");
                        ui.radio_value(&mut f.width_by_char, true, "글자 수 기준");
                    });
                    match f.width_total() {
                        Ok((n, sum)) => ui.label(RichText::new(format!("컬럼 {n}개, 자릿수 합계 {sum}")).strong()),
                        Err(e) => ui.label(RichText::new(e).color(RED)),
                    };
                });
                ui.end_row();
            }
            ui.label(RichText::new("Excel").strong().color(NAVY));
            ui.end_row();
            ui.label("시트");
            ui.horizontal(|ui| {
                ui.radio_value(&mut f.first_sheet_only, false, "모든 시트를 각각 측정");
                ui.radio_value(&mut f.first_sheet_only, true, "첫 시트만");
                ui.checkbox(&mut f.hidden_sheets, "숨긴 시트 포함");
            });
            ui.end_row();
            ui.label("제목 행");
            ui.checkbox(&mut f.skip_title, "시트 맨 위의 제목 행 자동으로 건너뛰기").on_hover_text("한 칸만 채워진 행을 제목으로 봅니다. 건너뛸 행을 지정하면 그 값을 따릅니다.");
            ui.end_row();
        });
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if button(ui, self.file_form != self.config.file, "저장", GREEN) { self.save_file_form() }
            if button(ui, true, "기본값", GRAY) { self.file_form = Options::default() }
        });
    }

    fn save_file_form(&mut self) {
        if let Some(e) = self.config_err.clone() { return self.fail(format!("{e} 파일을 고치거나 지운 뒤 프로그램을 다시 시작하세요.")) }
        if let Err(e) = self.file_form.check() { return self.fail(e) }
        let cfg = db::Config { file: self.file_form.clone(), ..self.config.clone() };
        match cfg.save(&db::config_path()) {
            Ok(()) => { self.config = cfg; self.say("파일 읽기 설정을 저장했습니다.") }
            Err(e) => self.fail(e),
        }
    }

    fn db_settings(&mut self, ui: &mut egui::Ui) {
        panel(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("설정 파일");
                ui.label(RichText::new(db::config_path().display().to_string()).strong());
                if button(ui, true, "폴더 열기", GRAY) { self.open_dir(db::home().join("config")) }
            });
            ui.horizontal(|ui| {
                ui.label("JDBC 폴더");
                ui.label(RichText::new(db::drivers_dir().display().to_string()).strong());
                if button(ui, true, "JDBC 폴더 열기", GRAY) { self.open_dir(db::drivers_dir()) }
                ui.label(RichText::new("드라이버(.jar)를 이 폴더에 넣으면 아래 목록에 나타납니다.").color(GRAY));
            });
            let java = db::java();
            ui.horizontal(|ui| {
                ui.label("Java");
                match &java {
                    Some(p) => ui.label(RichText::new(p.display().to_string()).strong()),
                    None => ui.label(RichText::new("찾을 수 없음. DB 접속을 사용할 수 없습니다.").color(RED)),
                };
            });
        });
        ui.add_space(8.0);
        egui::Panel::left("conns").resizable(false).exact_size(240.0).frame(egui::Frame::new().inner_margin(egui::Margin { right: 10, ..Default::default() })).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("DB 접속").size(15.0).strong().color(NAVY));
                if button(ui, true, "신규", GRAY) { self.form = Form::new() }
            });
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| for i in 0..self.config.connections.len() {
                let c = &self.config.connections[i];
                if ui.selectable_label(self.form.index == Some(i), format!("{}  [{}]", c.name, c.kind)).clicked() { self.form = Form::open(&self.config, i) }
            });
        });
        egui::CentralPanel::default().frame(egui::Frame::new().inner_margin(egui::Margin { left: 10, ..Default::default() })).show(ui, |ui| self.form(ui));
    }

    fn form(&mut self, ui: &mut egui::Ui) {
        let busy = self.job.is_some();
        let jars = db::jars();
        let f = &mut self.form;
        let line = |ui: &mut egui::Ui, v: &mut String, hint: &str| { ui.add(egui::TextEdit::singleline(v).hint_text(hint).desired_width(560.0)); ui.end_row() };
        egui::Grid::new("form").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
            ui.label("접속 이름 *");
            line(ui, &mut f.conn.name, "예: 고객사 운영DB");
            ui.label("DB 종류");
            let before = f.conn.kind.clone();
            egui::ComboBox::from_id_salt("kind").width(200.0).selected_text(&f.conn.kind).show_ui(ui, |ui| {
                for (k, _) in db::KINDS { ui.selectable_value(&mut f.conn.kind, k.to_string(), k); }
            });
            ui.end_row();
            // 사용자가 고친 URL은 건드리지 않고, 예시 그대로일 때만 바꾼다
            if before != f.conn.kind && (f.conn.url.is_empty() || db::KINDS.iter().any(|k| k.1 == f.conn.url)) {
                f.conn.url = db::KINDS.iter().find(|k| k.0 == f.conn.kind).map_or("", |k| k.1).into();
            }
            ui.label("접속 URL *");
            line(ui, &mut f.conn.url, "jdbc:");
            ui.label("계정");
            line(ui, &mut f.conn.user, "조회 전용 계정을 권장합니다");
            ui.label("비밀번호");
            ui.horizontal(|ui| {
                let hint = if f.conn.password.is_empty() { "비워 두면 실행할 때 입력합니다" } else { "저장된 비밀번호 있음(바꿀 때만 입력)" };
                ui.add(egui::TextEdit::singleline(&mut f.password).password(true).hint_text(hint).desired_width(260.0));
                ui.checkbox(&mut f.keep_password, "암호화하여 저장").on_hover_text("이 PC의 현재 윈도우 계정에서만 풀 수 있습니다. ${환경변수이름} 형식도 사용할 수 있습니다.");
            });
            ui.end_row();
            ui.label("스키마");
            line(ui, &mut f.conn.schema, "비우면 자동(Oracle·Tibero는 접속 계정의 스키마)");
            ui.label("JDBC 파일");
            egui::ComboBox::from_id_salt("jar").width(320.0).selected_text(if f.conn.driver_jar.is_empty() { "자동 선택" } else { &f.conn.driver_jar }).show_ui(ui, |ui| {
                ui.selectable_value(&mut f.conn.driver_jar, String::new(), "자동 선택");
                for j in &jars { ui.selectable_value(&mut f.conn.driver_jar, j.clone(), j); }
            });
            ui.end_row();
            ui.label("드라이버 클래스");
            line(ui, &mut f.conn.driver_class, "보통 비워 둡니다. 자동으로 찾지 못할 때만 입력하세요");
            ui.label("한글 보정");
            ui.checkbox(&mut f.conn.fix_korean, "한글이 깨질 때 사용(US7ASCII로 만든 Oracle·Tibero)");
            ui.end_row();
        });
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if button(ui, !busy, "접속 시험", BLUE) { self.test_form(ui.ctx()) }
            if button(ui, !busy, "저장", GREEN) { self.save_form() }
            if self.form.index.is_some() {
                let label = if self.form.confirm_delete { "정말 삭제" } else { "삭제" };
                if button(ui, !busy, label, if self.form.confirm_delete { RED } else { GRAY }) {
                    if self.form.confirm_delete { self.delete_form() } else { self.form.confirm_delete = true }
                }
            }
            if let Some(j) = &self.job {
                if button(ui, !j.cancel.stopped(), "중지", GRAY) { j.cancel.stop() }
                ui.spinner();
            }
        });
    }

    pub fn test_form(&mut self, ctx: &egui::Context) {
        let c = self.form.conn.clone();
        let pw = if !self.form.password.is_empty() { self.form.password.clone() }
            else { self.passwords.get(&c.name).filter(|p| !p.is_empty()).cloned().or_else(|| db::unseal(&c.password)).unwrap_or_default() };
        self.spawn(ctx, "접속을 시험하고 있습니다…", move |send, cancel| send(Msg::Tested(db::test(&c, &pw, cancel))));
    }

    fn save_form(&mut self) {
        if let Some(e) = self.config_err.clone() { return self.fail(format!("{e} 파일을 고치거나 지운 뒤 프로그램을 다시 시작하세요.")) }
        let f = &mut self.form;
        f.conn.name = f.conn.name.trim().into();
        f.conn.url = f.conn.url.trim().into();
        if f.conn.name.is_empty() { return self.fail("접속 이름은 필수 입력 항목입니다.") }
        if !f.conn.url.starts_with("jdbc:") || f.conn.url == "jdbc:" { return self.fail("접속 URL은 jdbc:로 시작해야 합니다.") }
        if self.config.connections.iter().enumerate().any(|(i, c)| Some(i) != f.index && c.name == f.conn.name) { return self.fail("같은 이름의 접속이 이미 있습니다.") }
        let mut conn = f.conn.clone();
        if !f.keep_password {
            conn.password.clear();
        } else if !f.password.is_empty() {
            match db::seal(&f.password) { Ok(p) => conn.password = p, Err(e) => return self.fail(e) }
        }
        let typed = std::mem::take(&mut f.password);
        let mut cfg = self.config.clone();
        let i = match f.index { Some(i) => { cfg.connections[i] = conn.clone(); i } None => { cfg.connections.push(conn.clone()); cfg.connections.len() - 1 } };
        if self.commit(cfg) {
            // 저장하지 않기로 한 비밀번호는 이번 실행 동안만 기억한다
            if conn.password.is_empty() && !typed.is_empty() { self.passwords.insert(conn.name.clone(), typed); } else { self.passwords.remove(&conn.name); }
            self.form = Form::open(&self.config, i);
            self.conn = i;
            self.say("접속 설정을 저장했습니다.");
        }
    }

    fn delete_form(&mut self) {
        let Some(i) = self.form.index else { return };
        let mut cfg = self.config.clone();
        cfg.connections.remove(i);
        if self.commit(cfg) {
            self.form = Form::open(&self.config, 0);
            self.conn = 0;
            self.say("접속 설정을 삭제했습니다.");
        }
    }

    fn commit(&mut self, cfg: db::Config) -> bool {
        match cfg.save(&db::config_path()) {
            Ok(()) => { self.config = cfg; self.tables.clear(); self.picked.clear(); true }
            Err(e) => { self.fail(e); false }
        }
    }

    fn open_dir(&mut self, d: std::path::PathBuf) {
        if let Err(e) = std::fs::create_dir_all(&d).and_then(|_| std::process::Command::new("explorer").arg(&d).spawn().map(|_| ())) {
            self.fail(format!("폴더를 열지 못했습니다: {e}"));
        }
    }
}
