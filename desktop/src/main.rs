//! 데이터품질 프로파일링 PC 버전. 서버 없이 측정하고 결과를 파일로 보관한다.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod db;
mod settings;
mod store;

use dq_core::{file_stem, num, preview, profile, to_csv, to_xlsx, Column as Col, Freq, Options, Preview, Report};
use eframe::egui::{self, Color32, RichText};
use egui_extras::{Column, TableBuilder};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

const NAVY: Color32 = Color32::from_rgb(0x2d, 0x48, 0x78);
const DARK: Color32 = Color32::from_rgb(0x1e, 0x2d, 0x4a);
const TITLE_BG: Color32 = Color32::from_rgb(0xf5, 0xf7, 0xfc);
const SEARCH_BG: Color32 = Color32::from_rgb(0xea, 0xf0, 0xfb);
const SEARCH_LINE: Color32 = Color32::from_rgb(0xb8, 0xcc, 0xe8);
const BLUE: Color32 = Color32::from_rgb(0x1a, 0x6b, 0xc4);
const GREEN: Color32 = Color32::from_rgb(0x2e, 0x7d, 0x32);
const GRAY: Color32 = Color32::from_rgb(0x75, 0x75, 0x75);
const RED: Color32 = Color32::from_rgb(0xc6, 0x28, 0x28);

#[derive(PartialEq, Clone, Copy)]
enum Page { Run, History, Settings }

/// 작업 스레드가 화면에 보내는 알림
enum Msg {
    Tables(Result<(Vec<db::Table>, Vec<String>), String>),
    Tested(Result<String, String>),
    Progress(String),
    Done(Box<Report>, Result<PathBuf, String>),
    Failed(String),
    Raw(Preview),
}

struct Job { rx: Receiver<Msg>, cancel: db::Cancel, ok: usize, errors: Vec<String> }

struct App {
    page: Page,
    use_db: bool,
    file: Option<PathBuf>,
    /// 환경설정에서 DB 접속 탭을 보고 있는지 여부
    db_tab: bool,
    file_form: Options,
    include_values: bool,
    config: db::Config,
    /// 설정 파일이 깨졌으면 덮어쓰지 않도록 저장을 막는다
    config_err: Option<String>,
    form: settings::Form,
    conn: usize,
    /// 이번 실행 동안만 기억하는 비밀번호(접속 이름별)
    passwords: HashMap<String, String>,
    tables: Vec<db::Table>,
    picked: BTreeSet<usize>,
    filter: String,
    /// 표마다 따로 기억하는 정렬: 테이블 목록, 결과 대상, 컬럼 표, 결과 조회
    sort_tables: Sort,
    sort_targets: Sort,
    sort_grid: Sort,
    sort_history: Sort,
    job: Option<Job>,
    reports: Vec<Report>,
    /// 텍스트 파일 원문(화면 표시용)
    raw: Option<Preview>,
    show_raw: bool,
    current: usize,
    selected: usize,
    history: Vec<store::Item>,
    dir: PathBuf,
    msg: String,
    is_err: bool,
    sized: bool,
    folded: bool,
    /// 왼쪽 메뉴를 접었는지 여부
    menu_folded: bool,
    #[cfg(feature = "shot")]
    frames: u32,
}

/// FHD(1920x1080) 화면에서 작업 표시줄과 창 제목을 뺀 크기
const FHD: [f32; 2] = [1920.0, 1001.0];

fn main() -> eframe::Result {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size(FHD).with_min_inner_size([1000.0, 620.0]),
        centered: true,
        ..Default::default()
    };
    eframe::run_native("데이터품질 프로파일링", opts, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}

fn setup(ctx: &egui::Context) {
    // 한글 표시는 윈도우 기본 글꼴(맑은 고딕)을 사용한다
    let root = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    if let Ok(b) = std::fs::read(Path::new(&root).join("Fonts\\malgun.ttf")) {
        let mut f = egui::FontDefinitions::default();
        f.font_data.insert("malgun".into(), std::sync::Arc::new(egui::FontData::from_owned(b)));
        for fam in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            f.families.entry(fam).or_default().insert(0, "malgun".into());
        }
        // 고정 길이 파일의 줄이 맞도록 원문은 굴림체(글자 폭이 일정)로 표시한다
        if let Ok(b) = std::fs::read(Path::new(&root).join("Fonts\\gulim.ttc")) {
            let mut d = egui::FontData::from_owned(b);
            d.index = 1;
            f.font_data.insert("gulimche".into(), std::sync::Arc::new(d));
            f.families.entry(egui::FontFamily::Monospace).or_default().insert(0, "gulimche".into());
        }
        ctx.set_fonts(f);
    }
    ctx.set_theme(egui::Theme::Light);
    ctx.all_styles_mut(|s| {
        for (k, f) in s.text_styles.iter_mut() {
            f.size = match k { egui::TextStyle::Heading => 16.0, egui::TextStyle::Small => 11.0, _ => 13.0 };
        }
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        // 스크롤 막대를 겹치지 않게 따로 두고 항상 알아볼 수 있게 한다
        s.spacing.scroll = egui::style::ScrollStyle { bar_width: 10.0, foreground_color: true, ..egui::style::ScrollStyle::solid() };
        s.spacing.scroll.fade.strength = 0.0;
        s.visuals.extreme_bg_color = Color32::from_rgb(0xe3, 0xe8, 0xf1);
        s.visuals.text_edit_bg_color = Some(Color32::WHITE);
        s.spacing.button_padding = egui::vec2(10.0, 4.0);
        s.visuals.selection.bg_fill = Color32::from_rgb(0xd3, 0xe1, 0xf7);
        s.visuals.selection.stroke.color = DARK;
        // 체크박스와 선택 상자가 배경에 묻히지 않도록 테두리를 준다
        s.visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, Color32::from_rgb(0x8a, 0x9b, 0xba));
        s.visuals.widgets.inactive.bg_fill = Color32::WHITE;
        s.visuals.widgets.inactive.weak_bg_fill = Color32::WHITE;
    });
}

fn button(ui: &mut egui::Ui, on: bool, text: &str, color: Color32) -> bool {
    ui.add_enabled(on, egui::Button::new(RichText::new(text).color(Color32::WHITE)).fill(color)).clicked()
}

/// 접기·펼치기 버튼. 실행·선택 버튼과 구분되도록 하늘색 바탕의 둥근 모양으로 그린다.
fn fold_button(ui: &mut egui::Ui, text: &str, hint: &str) -> bool {
    ui.add(egui::Button::new(RichText::new(text).strong().color(DARK)).fill(SEARCH_LINE).stroke(egui::Stroke::NONE).corner_radius(12)).on_hover_text(hint).clicked()
}

fn distinct(c: &Col) -> String {
    format!("{}{}", num(c.distinct), if c.distinct_capped { " 이상" } else { "" })
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        setup(&cc.egui_ctx);
        let (config, config_err) = match db::Config::load(&db::config_path()) { Ok(c) => (c, None), Err(e) => (Default::default(), Some(e)) };
        let mut a = App {
            page: Page::Run, use_db: false, file: None, include_values: false, db_tab: false, file_form: config.file.clone(),
            form: settings::Form::open(&config, 0), config, config_err, conn: 0, passwords: HashMap::new(), tables: vec![], picked: BTreeSet::new(),
            filter: String::new(), sort_tables: None, sort_targets: None, sort_grid: None, sort_history: None, job: None, reports: vec![], raw: None, show_raw: false, current: 0, selected: 0, history: vec![], dir: store::results_dir(),
            msg: "CSV, Excel, 텍스트 파일을 선택하거나 이 창으로 끌어다 놓으세요.".into(), is_err: false, sized: false, folded: false, menu_folded: false,
            #[cfg(feature = "shot")]
            frames: 0,
        };
        if let Some(e) = a.config_err.clone() { a.fail(e) }
        // 파일을 exe 아이콘 위로 끌어다 놓으면 바로 실행한다
        if let Some(p) = std::env::args_os().nth(1).map(PathBuf::from).filter(|p| p.is_file()) {
            a.file = Some(p);
            a.start(&cc.egui_ctx);
        }
        a
    }

    fn say(&mut self, m: impl Into<String>) { self.msg = m.into(); self.is_err = false }
    fn fail(&mut self, m: impl Into<String>) { self.msg = m.into(); self.is_err = true }

    /// 화면이 멈추지 않도록 작업을 별도 스레드에서 실행한다
    fn spawn(&mut self, ctx: &egui::Context, msg: &str, work: impl FnOnce(&dyn Fn(Msg), &db::Cancel) + Send + 'static) {
        let (tx, rx) = channel();
        let cancel = db::Cancel::default();
        self.job = Some(Job { rx, cancel: cancel.clone(), ok: 0, errors: vec![] });
        self.say(msg);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            work(&|m| { let _ = tx.send(m); ctx.request_repaint() }, &cancel);
            drop(tx);
            ctx.request_repaint();
        });
    }

    fn start(&mut self, ctx: &egui::Context) {
        (self.raw, self.show_raw) = (None, false);
        let (dir, inc) = (self.dir.clone(), self.include_values);
        let finish = move |r: Report| { let s = store::save_auto(&dir, &r.for_save(inc)); Msg::Done(Box::new(r), s) };
        if self.use_db {
            let Some((c, pw)) = self.connection() else { return };
            let list: Vec<_> = self.picked.iter().filter_map(|i| self.tables.get(*i).cloned()).collect();
            if list.is_empty() { return self.fail("왼쪽 목록에서 테이블을 하나 이상 선택하세요.") }
            let max = self.config.max_rows;
            self.reports.clear();
            self.spawn(ctx, "DB에 접속하고 있습니다…", move |send, cancel| {
                let n = list.len();
                for (i, t) in list.iter().enumerate() {
                    if cancel.stopped() { break }
                    let name = t.full();
                    send(Msg::Progress(format!("[{}/{n}] {name} 읽기를 시작합니다…", i + 1)));
                    match db::profile(&c, &pw, t, max, &now(), cancel, &mut |k| send(Msg::Progress(format!("[{}/{n}] {name}: {}건 읽음", i + 1, num(k))))) {
                        Ok(r) => send(finish(r)),
                        Err(e) => send(Msg::Failed(format!("{name}: {e}"))),
                    }
                }
            });
        } else {
            let Some(path) = self.file.clone() else { return self.fail("대상 파일을 먼저 선택하세요.") };
            let opt = self.config.file.clone();
            self.reports.clear();
            self.spawn(ctx, "프로파일링을 실행하고 있습니다…", move |send, _| {
                let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let r = std::fs::read(&path).map_err(|e| format!("파일을 열 수 없습니다: {e}")).and_then(|b| {
                    if let Some(p) = preview(&b, false, &opt) { send(Msg::Raw(p)) }
                    profile(&b, &name, &now(), &opt)
                });
                match r { Ok(list) => for r in list { send(finish(r)) }, Err(e) => send(Msg::Failed(e)) }
            });
        }
    }

    /// 선택한 접속 설정과 비밀번호. 비밀번호가 필요하면 안내하고 None을 돌려준다.
    fn connection(&mut self) -> Option<(db::Conn, String)> {
        let Some(c) = self.config.connections.get(self.conn).cloned() else {
            self.fail("환경설정에서 DB 접속을 먼저 등록하세요.");
            return None;
        };
        let typed = self.passwords.get(&c.name).filter(|p| !p.is_empty()).cloned();
        match typed.or_else(|| db::unseal(&c.password)) {
            Some(p) => Some((c, p)),
            // 비밀번호 없이 접속하는 DB도 있으므로 빈 값으로 시도한다
            None if c.password.is_empty() => Some((c, String::new())),
            None => { self.fail("저장된 비밀번호를 이 PC에서 풀 수 없습니다. 비밀번호를 다시 입력하세요."); None }
        }
    }

    fn load_tables(&mut self, ctx: &egui::Context) {
        let Some((c, pw)) = self.connection() else { return };
        self.tables.clear();
        self.picked.clear();
        self.spawn(ctx, "테이블 목록을 조회하고 있습니다…", move |send, cancel| send(Msg::Tables(db::tables(&c, &pw, cancel))));
    }

    fn poll(&mut self) {
        let Some(mut job) = self.job.take() else { return };
        loop {
            match job.rx.try_recv() {
                Ok(Msg::Tables(Ok((t, notes)))) => {
                    self.say(format!("테이블 {}개를 찾았습니다. 선택한 뒤 실행을 누르세요. {}", num(t.len() as u64), notes.join(" | ")).trim_end().to_string());
                    self.tables = t;
                    return;
                }
                Ok(Msg::Tested(Ok(m))) => return self.say(format!("접속에 성공했습니다: {m}")),
                Ok(Msg::Tables(Err(e)) | Msg::Tested(Err(e))) => return self.fail(e),
                Ok(Msg::Progress(m)) => self.say(m),
                Ok(Msg::Failed(e)) => { job.errors.push(e); self.show_raw = self.raw.is_some() }
                Ok(Msg::Raw(p)) => { self.show_raw = p.problem.is_some(); self.raw = Some(p) }
                Ok(Msg::Done(r, saved)) => {
                    job.ok += 1;
                    if let Err(e) = saved { job.errors.push(format!("{} 결과 보관 실패: {e}", r.source)) }
                    if self.reports.is_empty() { (self.current, self.selected) = (0, 0) }
                    self.reports.push(*r);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(_) => {
                    let stopped = job.cancel.stopped();
                    if job.ok == 0 && job.errors.is_empty() && !stopped { job.errors.push("분석이 비정상 종료되었습니다. 파일 크기와 메모리를 확인하세요.".into()) }
                    let head = if stopped { format!("중지했습니다. 완료 {}개.", job.ok) } else { format!("완료 {}개.", job.ok) };
                    return if stopped || job.errors.is_empty() { self.say(format!("{head} 결과 보관 폴더: {}", self.dir.display())) }
                        else { self.fail(format!("{head} 실패 {}개 - {}", job.errors.len(), job.errors.join(" | "))) };
                }
            }
        }
        self.job = Some(job);
    }

    fn open_report(&mut self, p: &Path) {
        match store::load(p) {
            Ok(r) => {
                self.say(format!("결과를 열었습니다: {}", p.display()));
                (self.current, self.selected) = (0, 0);
                self.reports = vec![r];
                (self.raw, self.show_raw) = (None, false);
                self.page = Page::Run;
            }
            Err(e) => self.fail(e),
        }
    }

    /// Excel과 CSV는 이번에 실행한 대상 전체를, JSON은 보고 있는 대상 하나를 저장한다
    fn export(&mut self, ext: &str) {
        let Some(r) = self.reports.get(self.current) else { return };
        let many = self.reports.len() > 1 && ext != "json";
        let group = if r.connection.is_empty() { r.source.split(" [").next().unwrap_or_default() } else { &r.connection };
        let stem = if many { format!("{}_{}개", file_stem(group), self.reports.len()) } else { file_stem(&r.source) };
        let Some(p) = rfd::FileDialog::new().add_filter(ext.to_uppercase(), &[ext])
            .set_file_name(format!("{stem}_프로파일링.{ext}")).save_file() else { return };
        let all: Vec<Report> = self.reports.iter().map(|r| r.for_save(self.include_values)).collect();
        let body = match ext { "xlsx" => to_xlsx(&all), "csv" => to_csv(&all).into_bytes(), _ => all[self.current].to_json().into_bytes() };
        match std::fs::write(&p, body) {
            Ok(_) => self.say(format!("저장했습니다: {}", p.display())),
            Err(e) => self.fail(format!("저장하지 못했습니다. 엑셀에서 열려 있는지 확인하세요: {e}")),
        }
    }

    /// 실행 화면의 조건과 결과를 처음 상태로 비운다. 보관된 결과와 접속 설정, 고른 접속은 그대로 둔다.
    fn reset(&mut self) {
        self.file = None;
        self.include_values = false;
        self.passwords.clear();
        self.tables.clear();
        self.picked.clear();
        self.filter.clear();
        (self.sort_tables, self.sort_targets, self.sort_grid) = (None, None, None);
        self.folded = false;
        self.reports.clear();
        (self.raw, self.show_raw) = (None, false);
        (self.current, self.selected) = (0, 0);
        if let Ok(c) = db::Config::load(&db::config_path()) { self.config.max_rows = c.max_rows }
        self.say("화면을 초기화했습니다. 보관된 결과는 결과 조회에서 볼 수 있습니다.");
    }

    fn search(&mut self, ui: &mut egui::Ui) {
        let busy = self.job.is_some();
        panel(ui, |ui| ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(!busy, |ui| {
                ui.radio_value(&mut self.use_db, false, "파일");
                ui.radio_value(&mut self.use_db, true, "DB");
            });
            ui.separator();
            if self.use_db { self.search_db(ui, busy) } else { self.search_file(ui, busy) }
            ui.checkbox(&mut self.include_values, "저장 시 실제 값 포함")
                .on_hover_text("끄면 상위 값과 최소·최대값을 빼고 저장합니다. 개인정보가 있는 자료는 끈 상태로 두세요.");
            if button(ui, !busy, "실행", BLUE) { self.start(ui.ctx()) }
            if button(ui, !busy, "초기화", GRAY) { self.reset() }
            if let Some(j) = &self.job {
                if self.use_db && button(ui, !j.cancel.stopped(), "중지", GRAY) { j.cancel.stop() }
                ui.spinner();
            }
        }));
    }

    fn search_file(&mut self, ui: &mut egui::Ui, busy: bool) {
        let mut name = self.file.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
        ui.add_enabled(false, egui::TextEdit::singleline(&mut name).hint_text("선택된 파일 없음").desired_width(330.0));
        if button(ui, !busy, "파일 선택", GRAY) {
            if let Some(p) = rfd::FileDialog::new().add_filter("CSV, Excel, 텍스트", &["csv", "tsv", "txt", "dat", "xlsx", "xls", "xlsm", "xlsb", "ods"])
                .add_filter("모든 파일", &["*"]).pick_file() {
                self.file = Some(p);
                self.say("실행을 누르면 프로파일링을 시작합니다.");
            }
        }
        if button(ui, !busy, "읽기 설정", GRAY) { self.page = Page::Settings; self.db_tab = false }
        ui.label(RichText::new(settings::summary(&self.config.file)).color(GRAY));
    }

    fn search_db(&mut self, ui: &mut egui::Ui, busy: bool) {
        ui.label("접속");
        let before = self.conn;
        let shown = self.config.connections.get(self.conn).map_or("등록된 접속 없음", |c| c.name.as_str());
        ui.add_enabled_ui(!busy, |ui| egui::ComboBox::from_id_salt("conn").width(170.0).selected_text(shown).show_ui(ui, |ui| {
            for (i, c) in self.config.connections.iter().enumerate() { ui.selectable_value(&mut self.conn, i, &c.name); }
        }));
        if before != self.conn { self.tables.clear(); self.picked.clear() }
        if let Some(c) = self.config.connections.get(self.conn) {
            let hint = if c.password.is_empty() { "입력" } else { "저장된 값 사용" };
            ui.label("비밀번호");
            ui.add(egui::TextEdit::singleline(self.passwords.entry(c.name.clone()).or_default()).password(true).hint_text(hint).desired_width(110.0));
        }
        if button(ui, !busy, "테이블 조회", GRAY) { self.load_tables(ui.ctx()) }
        ui.label("최대 건수");
        ui.add_enabled(!busy, egui::DragValue::new(&mut self.config.max_rows).speed(1000).range(0..=2_000_000_000u64)
            .custom_formatter(|n, _| if n == 0.0 { "전체".into() } else { num(n as u64) }))
            .on_hover_text("테이블별로 읽을 최대 건수입니다. 0이면 전체를 읽습니다. 운영 DB는 건수를 제한해 부하를 줄이세요.");
    }

    fn table_list(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if fold_button(ui, "접기◀", "테이블 목록을 접어 결과를 넓게 봅니다.") { self.folded = true }
            ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("테이블 검색").desired_width(f32::INFINITY));
        });
        let want = self.filter.trim().to_lowercase();
        let shown: Vec<usize> = (0..self.tables.len()).filter(|i| {
            let t = &self.tables[*i];
            want.is_empty() || t.full().to_lowercase().contains(&want) || t.remark.to_lowercase().contains(&want)
        }).collect();
        let shown = arrange(shown, self.sort_tables, |i, title| {
            let t = &self.tables[i];
            match title { "스키마" => Key::text(&t.schema), "테이블" => Key::text(&t.name), "테이블 커멘트" => Key::text(&t.remark), _ => t.rows.map_or(Key::Blank, |n| Key::Num(n as f64)) }
        });
        ui.horizontal(|ui| {
            if ui.button("모두 선택").clicked() { self.picked.extend(&shown) }
            if ui.button("해제").clicked() { self.picked.clear() }
            ui.label(RichText::new(format!("{}/{}", self.picked.len(), self.tables.len())).color(GRAY));
        });
        ui.add_space(4.0);
        bar_color(ui);
        TableBuilder::new(ui).id_salt("tables").scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible).striped(true).resizable(true).sense(egui::Sense::click()).auto_shrink(false)
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::exact(24.0)).column(Column::initial(50.0).at_least(40.0).clip(true)).column(Column::initial(116.0).at_least(60.0).clip(true))
            .column(Column::remainder().at_least(60.0).clip(true)).column(Column::initial(74.0).at_least(60.0).clip(true))
            .header(26.0, |mut h| {
                h.col(|ui| head(ui, ""));
                for s in ["스키마", "테이블", "테이블 커멘트"] { sort_head(&mut h, s, &mut self.sort_tables); }
                sort_head(&mut h, "통계건수", &mut self.sort_tables).on_hover_text("DB에 저장된 통계의 건수입니다. 현재 건수와 다를 수 있습니다.\n통계가 없거나 뷰이면 -로 표시합니다.");
            })
            .body(|b| b.rows(24.0, shown.len(), |mut row| {
                let i = shown[row.index()];
                let t = &self.tables[i];
                let mut on = self.picked.contains(&i);
                let mut toggled = false;
                row.set_selected(on);
                row.col(|ui| toggled = ui.checkbox(&mut on, "").changed());
                for s in [&t.schema, &t.name, &t.remark] { row.col(|ui| cell(ui, "", RichText::new(one_line(s)))); }
                let (_, r) = row.col(|ui| cell(ui, "통계건수", RichText::new(t.rows.map_or("-".into(), num))));
                r.on_hover_text(match (t.rows, t.rows_at.as_str()) {
                    (None, _) => "저장된 통계가 없습니다.".into(),
                    (_, "") => "통계 기준일을 알 수 없습니다.".into(),
                    (_, at) => format!("통계 기준일 {at}"),
                });
                // 체크박스뿐 아니라 행을 눌러도 선택된다
                if (toggled || row.response().clicked()) && !self.picked.remove(&i) { self.picked.insert(i); }
            }));
    }

    /// 표로 나누지 못한 파일은 이유와 함께 원문을 보여 준다
    fn raw_view(&self, ui: &mut egui::Ui) {
        let Some(p) = &self.raw else { return };
        if let Some(m) = &p.problem {
            ui.label(RichText::new(format!("{m} 아래 원문을 확인하세요.")).color(RED));
        }
        let part = if p.partial { format!("앞부분 {}줄만 표시", num(p.lines.len() as u64)) } else { format!("전체 {}줄", num(p.lines.len() as u64)) };
        ui.label(RichText::new(format!("인코딩 {} · {part} · 원문은 저장되지 않습니다", p.encoding)).color(GRAY));
        let font = egui::FontId::monospace(13.0);
        egui::Frame::new().stroke(egui::Stroke::new(1.0, SEARCH_LINE)).inner_margin(6).show(ui, |ui| {
            egui::ScrollArea::both().id_salt("raw").auto_shrink(false).show_rows(ui, 18.0, p.lines.len(), |ui, range| for i in range {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{:>5}", i + 1)).font(font.clone()).color(GRAY));
                    ui.add(egui::Label::new(RichText::new(p.lines[i].replace('\t', "→")).font(font.clone())).extend());
                });
            });
        });
    }

    fn result(&mut self, ui: &mut egui::Ui) {
        if self.raw.is_some() {
            ui.horizontal(|ui| {
                ui.add_enabled_ui(!self.reports.is_empty(), |ui| ui.selectable_value(&mut self.show_raw, false, "측정 결과"));
                ui.selectable_value(&mut self.show_raw, true, "원문");
            });
            if self.show_raw { return self.raw_view(ui) }
        }
        // 결과가 없어도 결과 대상, 컬럼 표, 상세의 제목은 항상 보여 준다
        self.targets(ui);
        let r = self.reports.get(self.current).cloned();
        let is_db = r.as_ref().map_or(self.use_db, |r| !r.connection.is_empty());
        if let Some(r) = &r { ui.horizontal_wrapped(|ui| {
            // 줄 끝의 간격이 화면 폭을 넘으면 아래 버튼이 잘리므로 여유를 둔다
            ui.set_max_width(ui.available_width() - 16.0);
            for (k, v) in [("대상", r.source.clone()), ("접속", r.connection.clone()), ("실행일시", r.profiled_at.clone()), ("전체 건수", num(r.rows)),
                ("컬럼 수", r.columns.len().to_string()), ("진단 항목", r.issue_count().to_string()),
                ("컬럼 수 불일치 행", if r.ragged_rows > 0 { num(r.ragged_rows) } else { String::new() }),
                ("형식", if r.connection.is_empty() { r.encoding.clone() } else { String::new() }), ("구분자", r.delimiter.clone())] {
                if v.is_empty() { continue }
                ui.add(egui::Label::new(RichText::new(k).color(GRAY)).extend());
                ui.label(RichText::new(v).strong());
                ui.add_space(6.0);
                // 커멘트가 없는 테이블도 항목은 보여 주고 값만 비운다. 줄바꿈 배치에서 빈 글자를 그리면 다음 항목이 줄 처음부터 겹쳐 그려진다.
                if k == "대상" && is_db {
                    ui.label(RichText::new("테이블 커멘트").color(GRAY));
                    if !r.comment.is_empty() { ui.label(RichText::new(one_line(&r.comment)).strong()); }
                    ui.add_space(6.0);
                }
            }
        }); }
        for n in r.iter().flat_map(|r| &r.notes) { ui.label(RichText::new(format!("참고: {n}")).color(BLUE)); }
        let cols = r.as_ref().map_or(&[][..], |r| &r.columns);
        let mut save = None;
        egui::Panel::bottom("detail").resizable(true).default_size((ui.available_height() * 0.4).clamp(200.0, 320.0)).min_size(160.0)
            .frame(egui::Frame::new().inner_margin(egui::Margin { top: 8, ..Default::default() })).show(ui, |ui| {
            ui.horizontal(|ui| ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if button(ui, r.is_some(), "JSON 저장", GRAY) { save = Some("json") }
                if button(ui, r.is_some(), "CSV 다운로드", GREEN) { save = Some("csv") }
                if button(ui, r.is_some(), "Excel 다운로드", GREEN) { save = Some("xlsx") }
            }));
            detail(ui, cols.get(self.selected), r.as_ref().is_none_or(|r| r.values_included));
        });
        let room = ui.available_width();
        // 칸의 최소 너비를 합친 것보다 좁을 때만 가로로 스크롤한다
        let wide = room < if is_db { 1268.0 } else { 1139.0 };
        egui::ScrollArea::new([wide, false]).id_salt("grid_x").auto_shrink(false).show(ui, |ui| self.grid(ui, cols, is_db, room));
        if let Some(ext) = save { self.export(ext) }
    }

    /// 결과 대상 목록. 행을 누르면 아래에 그 대상의 결과를 보여 준다.
    fn targets(&mut self, ui: &mut egui::Ui) {
        // 제목을 빼고 3행이 보이는 높이
        egui::Panel::top("targets").resizable(true).default_size(122.0).min_size(66.0)
            .frame(egui::Frame::new().inner_margin(egui::Margin { bottom: 6, ..Default::default() })).show(ui, |ui| {
            // 커멘트는 DB 결과에만 있다
            let is_db = if self.reports.is_empty() { self.use_db } else { self.reports.iter().any(|r| !r.connection.is_empty()) };
            let show = |n: &usize| is_db || *n != 2;
            let room = ui.available_width();
            let heads = ["번호", "결과 대상", "테이블 커멘트", "전체 건수", "컬럼 수", "진단 항목"];
            let widths: Vec<(f32, f32)> = [(36.0, 0.0), (200.0, 2.0), (160.0, 2.0), (90.0, 0.3), (60.0, 0.3), (70.0, 0.3)].into_iter().enumerate().filter(|x| show(&x.0)).map(|x| x.1).collect();
            let widths = share(room, &widths);
            let order = arrange((0..self.reports.len()).collect(), self.sort_targets, |i, title| {
                let r = &self.reports[i];
                match title {
                    "결과 대상" => Key::text(&r.source), "테이블 커멘트" => Key::text(&r.comment), "전체 건수" => Key::Num(r.rows as f64),
                    "컬럼 수" => Key::Num(r.columns.len() as f64), "진단 항목" => Key::Num(r.issue_count() as f64), _ => Key::Num(i as f64),
                }
            });
            bar_color(ui);
            let mut t = TableBuilder::new(ui).id_salt(("targets", is_db, room as i32)).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible).min_scrolled_height(0.0).striped(true).resizable(true).sense(egui::Sense::click()).auto_shrink(false)
                .cell_layout(egui::Layout::left_to_right(egui::Align::Center));
            for w in &widths[..widths.len() - 1] { t = t.column(Column::initial(*w).clip(true)) }
            t.column(Column::remainder().at_least(60.0).clip(true))
                .header(26.0, |mut h| for (_, s) in heads.into_iter().enumerate().filter(|x| show(&x.0)) { sort_head(&mut h, s, &mut self.sort_targets); })
                .body(|b| b.rows(24.0, self.reports.len(), |mut row| {
                    let i = order[row.index()];
                    let r = &self.reports[i];
                    row.set_selected(i == self.current);
                    let cells = [num(i as u64 + 1), one_line(&r.source), one_line(&r.comment), num(r.rows), num(r.columns.len() as u64), num(r.issue_count() as u64)];
                    for (n, s) in cells.into_iter().enumerate().filter(|x| show(&x.0)) { row.col(|ui| cell(ui, heads[n], RichText::new(s))); }
                    if row.response().clicked() && i != self.current { self.current = i; self.selected = 0 }
                }));
        });
        ui.add_space(4.0);
    }

    fn grid(&mut self, ui: &mut egui::Ui, cols: &[Col], is_db: bool, room: f32) {
        // 커멘트는 DB 결과에만 있다
        let show = |n: &usize| is_db || *n != 2;
        let heads = ["번호", "컬럼명", "컬럼 커멘트", "DB유형", "추정유형", "진단", "빈값건수", "빈값률", "고유값수", "유형불일치", "최소길이", "최대길이", "키후보", "대표패턴"];
        let widths: Vec<(f32, f32)> = [(36.0, 0.0), (120.0, 2.0), (120.0, 2.0), (90.0, 0.5), (64.0, 0.2), (130.0, 3.0), (76.0, 0.2), (54.0, 0.0), (102.0, 0.0), (72.0, 0.2),
            (62.0, 0.0), (62.0, 0.0), (48.0, 0.0), (90.0, 2.0)].into_iter().enumerate().filter(|x| show(&x.0)).map(|x| x.1).collect();
        let widths = share(room, &widths);
        let order = arrange((0..cols.len()).collect(), self.sort_grid, |i, title| {
            let c = &cols[i];
            match title {
                "컬럼명" => Key::text(&c.name), "컬럼 커멘트" => Key::text(&c.comment), "DB유형" => Key::text(&c.db_type), "추정유형" => Key::text(&c.kind),
                "진단" => Key::text(&c.issues.join(" / ")), "빈값건수" => Key::Num(c.nulls as f64), "빈값률" => Key::Num(c.null_rate()), "고유값수" => Key::Num(c.distinct as f64),
                "유형불일치" => Key::Num(c.type_mismatch as f64), "최소길이" => Key::Num(c.min_len as f64), "최대길이" => Key::Num(c.max_len as f64),
                "키후보" => Key::text(if c.key_candidate { "Y" } else { "" }), "대표패턴" => Key::text(c.patterns.first().map_or("", |p| &p.value)), _ => Key::Num(i as f64),
            }
        });
        // 폭이 달라지면 칸 너비를 다시 맞추도록 폭을 표 이름에 넣는다
        bar_color(ui);
        let mut t = TableBuilder::new(ui).id_salt(("grid", is_db, room as i32)).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible).min_scrolled_height(0.0).striped(true).resizable(true).sense(egui::Sense::click()).auto_shrink(false)
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center));
        for w in &widths[..widths.len() - 1] { t = t.column(Column::initial(*w).clip(true)) }
        t.column(Column::remainder().at_least(90.0).clip(true)).header(26.0, |mut h| for (_, s) in heads.into_iter().enumerate().filter(|x| show(&x.0)) { sort_head(&mut h, s, &mut self.sort_grid); })
            .body(|b| b.rows(24.0, cols.len(), |mut row| {
                let i = order[row.index()];
                let c = &cols[i];
                row.set_selected(i == self.selected);
                let cells = [(i + 1).to_string(), c.name.clone(), c.comment.clone(), c.db_type.clone(), c.kind.clone(), num(c.nulls), format!("{:.1}%", c.null_rate()), distinct(c),
                    num(c.type_mismatch), num(c.min_len), num(c.max_len), if c.key_candidate { "Y" } else { "" }.into(),
                    c.patterns.first().map(|p| p.value.clone()).unwrap_or_default()];
                for (n, s) in cells.into_iter().enumerate().filter(|x| show(&x.0)) {
                    if n == 5 { row.col(|ui| cell(ui, "진단", RichText::new(c.issues.join(" / ")).color(RED))); }
                    row.col(|ui| cell(ui, heads[if n < 5 { n } else { n + 1 }], RichText::new(one_line(&s))));
                }
                if row.response().clicked() { self.selected = i }
            }));
    }

    fn history(&mut self, ui: &mut egui::Ui) {
        let mut open = None;
        panel(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("보관 폴더");
                ui.label(RichText::new(self.dir.display().to_string()).strong());
                if button(ui, true, "새로고침", GRAY) { self.history = store::list(&self.dir) }
                if button(ui, true, "다른 결과 파일 열기", BLUE) {
                    open = rfd::FileDialog::new().add_filter("프로파일링 결과", &["json"]).pick_file();
                }
            });
        });
        if self.history.is_empty() {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| ui.label(RichText::new("보관된 결과가 없습니다.").color(GRAY)));
        } else {
            let room = ui.available_width();
            let heads = ["실행일시", "접속", "대상", "테이블 커멘트", "전체 건수", "컬럼 수", "진단 항목", "파일명", "열기"];
            let widths = share(room, &[(130.0, 0.0), (110.0, 1.0), (150.0, 2.0), (110.0, 2.0), (80.0, 0.2), (56.0, 0.2), (64.0, 0.2), (180.0, 3.0), (64.0, 0.0)]);
            let order = arrange((0..self.history.len()).collect(), self.sort_history, |i, title| {
                let it = &self.history[i];
                match title {
                    "실행일시" => Key::text(&it.at), "접속" => Key::text(&it.connection), "대상" => Key::text(&it.source), "테이블 커멘트" => Key::text(&it.comment),
                    "전체 건수" => Key::Num(it.rows as f64), "컬럼 수" => Key::Num(it.columns as f64), "진단 항목" => Key::Num(it.issues as f64),
                    _ => Key::text(&it.path.file_name().unwrap_or_default().to_string_lossy()),
                }
            });
            let mut t = TableBuilder::new(ui).id_salt(("history", room as i32)).striped(true).resizable(true).sense(egui::Sense::click()).auto_shrink(false)
                .cell_layout(egui::Layout::left_to_right(egui::Align::Center));
            for w in &widths[..8] { t = t.column(Column::initial(*w).clip(true)) }
            t.column(Column::remainder()).header(26.0, |mut h| {
                for s in &heads[..8] { sort_head(&mut h, s, &mut self.sort_history); }
                h.col(|ui| head(ui, heads[8]));
            })
                .body(|b| b.rows(28.0, self.history.len(), |mut row| {
                    let it = &self.history[order[row.index()]];
                    for (s, h) in [it.at.clone(), it.connection.clone(), it.source.clone(), one_line(&it.comment), num(it.rows), it.columns.to_string(), it.issues.to_string(),
                        it.path.file_name().unwrap_or_default().to_string_lossy().into_owned()].into_iter().zip(heads) { row.col(|ui| cell(ui, h, RichText::new(s))); }
                    row.col(|ui| {
                        // 버튼 너비(약 46)를 빼고 남는 폭의 절반을 띄워 가운데에 둔다
                        ui.add_space(((ui.available_width() - 46.0) / 2.0).max(0.0));
                        if button(ui, true, "열기", GRAY) { open = Some(it.path.clone()) }
                    });
                }));
        }
        if let Some(p) = open { self.open_report(&p) }
    }
}

/// 변경이력.txt의 맨 위 버전과 일자. 예: 0.2.0 (2026-12-29)
fn version() -> &'static str {
    include_str!("../../변경이력.txt").lines().find(|l| l.starts_with(|c: char| c.is_ascii_digit())).unwrap_or(env!("CARGO_PKG_VERSION"))
}

fn now() -> String { chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string() }

/// 검색조건 영역
fn panel<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) {
    egui::Frame::new().fill(SEARCH_BG).stroke(egui::Stroke::new(1.0, SEARCH_LINE)).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
}

fn combo(ui: &mut egui::Ui, label: &str, cur: &mut String, items: &[(&str, &str)]) {
    ui.label(label);
    let shown = items.iter().find(|i| i.0 == cur.as_str()).map_or("", |i| i.1);
    egui::ComboBox::from_id_salt(label).selected_text(shown).show_ui(ui, |ui| {
        for (v, t) in items { ui.selectable_value(cur, v.to_string(), *t); }
    });
}

/// 줄바꿈이 있는 값도 한 줄로 보여 준다
fn one_line(s: &str) -> String { s.replace("\r\n", "¶").replace(['\n', '\r'], "¶") }

/// 표의 칸 너비. (최소 너비, 남는 폭을 나눠 갖는 비율)을 받아 화면 폭에 맞춘다.
fn share(room: f32, cols: &[(f32, f32)]) -> Vec<f32> {
    // 칸 사이 간격(구분선 포함 약 9)과 세로 스크롤 막대 자리를 뺀다
    let left = room - cols.iter().map(|c| c.0 + 9.0).sum::<f32>() - 16.0;
    let parts: f32 = cols.iter().map(|c| c.1).sum();
    cols.iter().map(|c| (c.0 + left.max(0.0) * c.1 / parts).floor()).collect()
}

/// 표의 스크롤 막대 색. 부르는 화면 영역 안에만 적용된다.
fn bar_color(ui: &mut egui::Ui) { ui.visuals_mut().widgets.inactive.fg_stroke.color = Color32::from_rgb(0x6b, 0x7f, 0xa3) }

/// 표의 정렬 상태. (제목, 내림차순 여부)이며 None이면 원래 순서이다.
type Sort = Option<(&'static str, bool)>;

/// 정렬에 쓰는 값. 화면에 보이는 글자가 아니라 원래 값으로 비교한다.
#[derive(PartialEq, PartialOrd)]
enum Key { Num(f64), Text(String), Blank }
impl Key {
    fn text(s: &str) -> Key { if s.trim().is_empty() { Key::Blank } else { Key::Text(s.to_lowercase()) } }
}

/// 숫자를 담는 제목인지 여부. 정렬 방향과 값의 맞춤에 함께 쓴다.
fn is_number(title: &str) -> bool {
    matches!(title, "번호" | "통계건수" | "전체 건수" | "컬럼 수" | "진단 항목" | "빈값건수" | "빈값률" | "고유값수" | "유형불일치" | "최소길이" | "최대길이")
}

/// 제목을 누를 때마다 바뀌는 정렬. 숫자는 큰 값부터, 번호와 문자는 앞 순서부터 시작하고 세 번째에 원래 순서로 돌아온다. 웹의 nextSort와 같아야 한다.
fn next_sort(now: Sort, title: &'static str) -> Sort {
    let first = is_number(title) && title != "번호";
    match now {
        Some((t, desc)) if t == title => (desc == first).then_some((title, !desc)),
        _ => Some((title, first)),
    }
}

/// 정렬한 행 순서. 빈값은 어느 방향이든 맨 뒤에 두고, 값이 같으면 원래 순서를 지킨다.
fn arrange(rows: Vec<usize>, sort: Sort, key: impl Fn(usize, &str) -> Key) -> Vec<usize> {
    use std::cmp::Ordering::Equal;
    let Some((title, desc)) = sort else { return rows };
    let mut v: Vec<_> = rows.into_iter().map(|i| (key(i, title), i)).collect();
    v.sort_by(|(a, _), (b, _)| {
        let o = a.partial_cmp(b).unwrap_or(Equal);
        if desc && *a != Key::Blank && *b != Key::Blank { o.reverse() } else { o }
    });
    v.into_iter().map(|x| x.1).collect()
}

/// 누르면 정렬되는 제목
fn sort_head(h: &mut egui_extras::TableRow<'_, '_>, title: &'static str, sort: &mut Sort) -> egui::Response {
    let mark = match *sort { Some((t, desc)) if t == title => if desc { "▼" } else { "▲" }, _ => "" };
    let (_, r) = h.col(|ui| head(ui, &format!("{title}{mark}")));
    if r.clicked() { *sort = next_sort(*sort, title) }
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn head(ui: &mut egui::Ui, s: &str) {
    ui.painter().rect_filled(ui.max_rect().expand2(egui::vec2(4.0, 0.0)), 0.0, NAVY);
    // 제목은 값의 정렬과 관계없이 항상 가운데에 둔다
    ui.with_layout(egui::Layout::centered_and_justified(egui::Direction::LeftToRight), |ui|
        ui.add(egui::Label::new(RichText::new(s).size(12.0).color(Color32::WHITE)).selectable(false).truncate()));
}

/// 표의 값. 제목에 따라 숫자는 오른쪽, 일시와 코드는 가운데, 나머지와 구분이 애매한 값은 왼쪽으로 맞춘다. 웹의 ALIGN과 같아야 한다.
fn cell(ui: &mut egui::Ui, title: &str, t: RichText) {
    use egui::{Align::Center, Direction::LeftToRight, Layout};
    let layout = match title {
        t if is_number(t) => Layout::right_to_left(Center),
        "실행일시" | "키후보" => Layout::centered_and_justified(LeftToRight),
        _ => Layout::left_to_right(Center),
    };
    ui.with_layout(layout, |ui| {
        if !layout.main_justify { ui.add_space(4.0) }
        ui.add(egui::Label::new(t.size(12.0)).selectable(false).truncate());
    });
}

fn detail(ui: &mut egui::Ui, c: Option<&Col>, values: bool) {
    // 선택한 컬럼이 없으면 항목 이름만 보여 준다
    let v = |f: &dyn Fn(&Col) -> String| c.map(f).unwrap_or_default();
    let dash = |v: &Option<String>| v.clone().unwrap_or_else(|| "-".into());
    ui.columns(3, |u| {
        let name = c.map_or("컬럼 상세".into(), |c| if c.comment.is_empty() { c.name.clone() } else { format!("{} ({})", c.name, one_line(&c.comment)) });
        u[0].label(RichText::new(name).size(15.0).strong().color(NAVY));
        // 긴 값이 옆의 상위 값 칸을 넘지 않도록 항목 이름과 간격을 뺀 폭을 둘로 나눈다
        let room = ((u[0].available_width() - 190.0) / 2.0).max(50.0);
        egui::Grid::new("d").num_columns(4).spacing([14.0, 5.0]).show(&mut u[0], |ui| {
            let rows = [
                [("추정유형", v(&|c| c.kind.clone())), ("키 후보", v(&|c| if c.key_candidate { "예" } else { "아니오" }.into()))],
                [("전체 건수", v(&|c| num(c.rows))), ("빈값", v(&|c| format!("{} ({:.1}%)", num(c.nulls), c.null_rate())))],
                [("고유값 수", v(&|c| distinct(c))), ("유형 불일치", v(&|c| num(c.type_mismatch)))],
                [("앞뒤 공백", v(&|c| num(c.untrimmed))), ("깨진 문자", v(&|c| num(c.broken)))],
                [("최소값", v(&|c| dash(&c.min))), ("최대값", v(&|c| dash(&c.max)))],
                [("평균", v(&|c| c.avg.map_or("-".into(), |v| format!("{v:.4}")))), ("길이", v(&|c| format!("{} ~ {}", num(c.min_len), num(c.max_len))))],
            ];
            for r in rows {
                for (k, v) in r {
                    ui.label(RichText::new(k).color(GRAY));
                    let v = one_line(&v);
                    let short = if matches!(k, "최소값" | "최대값") { fit(&v, room) } else { v.clone() };
                    ui.label(short).on_hover_text(v);
                }
                ui.end_row();
            }
        });
        let base = c.map_or(0, |c| c.rows - c.nulls);
        let (top, patterns) = c.map_or((&[][..], &[][..]), |c| (&c.top_values, &c.patterns));
        let none = |s: &'static str| if c.is_some() { s } else { "" };
        bars(&mut u[1], "상위 값", top, base, none(if values { "값이 없습니다." } else { "실제 값을 제외하고 저장한 결과입니다." }));
        bars(&mut u[2], "패턴 (9=숫자, A/a=영문, 가=한글)", patterns, base, none("패턴이 없습니다."));
    });
}

/// 폭에 맞게 뒤를 줄인다(한글 13, 영문과 숫자 8로 계산)
fn fit(s: &str, room: f32) -> String {
    let mut used = 0.0;
    for (i, c) in s.char_indices() {
        used += if c.is_ascii() { 8.0 } else { 13.0 };
        if used > room && i > 0 { return format!("{}…", &s[..i]) }
    }
    s.to_string()
}

fn bars(ui: &mut egui::Ui, title: &str, items: &[Freq], base: u64, empty: &str) {
    ui.label(RichText::new(title).strong());
    if items.is_empty() { ui.label(RichText::new(empty).color(GRAY)); return }
    egui::ScrollArea::vertical().id_salt(title).auto_shrink(false).show(ui, |ui| for f in items {
        let rate = if base == 0 { 0.0 } else { f.count as f32 / base as f32 };
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width() - 12.0, 19.0), egui::Sense::hover());
        let mut bar = rect;
        bar.set_width(rect.width() * rate);
        ui.painter().rect_filled(bar, 2.0, Color32::from_rgb(0xd3, 0xe1, 0xf7));
        let font = egui::FontId::proportional(12.0);
        let shown: String = one_line(&f.value).chars().take(28).collect();
        ui.painter().text(rect.left_center() + egui::vec2(4.0, 0.0), egui::Align2::LEFT_CENTER, shown, font.clone(), Color32::BLACK);
        ui.painter().text(rect.right_center(), egui::Align2::RIGHT_CENTER, format!("{} ({:.1}%)", num(f.count), rate * 100.0), font, DARK);
        resp.on_hover_text(&f.value);
    });
}

impl eframe::App for App {
    /// 화면 시험: 통계건수 제목, 접기 버튼, 결과 대상 3행, 초기화 버튼을 차례로 누른다
    #[cfg(feature = "shot")]
    fn raw_input_hook(&mut self, _: &egui::Context, raw: &mut egui::RawInput) {
        if self.file.is_none() && self.page == Page::Settings { return }
        let (pos, down) = if self.file.is_some() { match self.frames {
            // 파일 화면에서는 메뉴를 접고, 결과 조회의 툴팁을 띄우고, 환경설정을 누르고, 다시 펼친다
            22 => ([150.0, 71.0], true), 23 => ([150.0, 71.0], false), 26 => return raw.events.push(egui::Event::PointerMoved([22.0, 150.0].into())),
            92 => ([22.0, 190.0], true), 93 => ([22.0, 190.0], false), 102 => ([22.0, 71.0], true), 103 => ([22.0, 71.0], false),
            _ => return,
        } } else { match self.frames {
            36 | 42 | 47 => ([560.0, 236.0], true), 37 | 43 | 48 => ([560.0, 236.0], false),
            56 => ([242.0, 167.0], true), 57 => ([242.0, 167.0], false),
            70 => ([400.0, 281.0], true), 72 => ([400.0, 281.0], false),
            // 컬럼 표의 고유값수, 결과 대상의 전체 건수, 결과 조회의 대상 제목
            78 => ([1338.0, 346.0], true), 79 => ([1338.0, 346.0], false), 81 => ([1530.0, 194.0], true), 82 => ([1530.0, 194.0], false),
            94 => ([650.0, 160.0], true), 95 => ([650.0, 160.0], false),
            112 => ([1160.0, 118.0], true), 114 => ([1160.0, 118.0], false),
            _ => return,
        } };
        raw.events.push(egui::Event::PointerMoved(pos.into()));
        raw.events.push(egui::Event::PointerButton { pos: pos.into(), button: egui::PointerButton::Primary, pressed: down, modifiers: Default::default() });
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.poll();
        // FHD 이하 화면에서는 최대화하고, 더 큰 화면에서는 FHD 크기의 창으로 연다
        if !self.sized {
            if let Some(m) = ui.ctx().input(|i| i.viewport().monitor_size) {
                self.sized = true;
                if m.x <= 1920.0 || m.y <= 1080.0 { ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(true)) }
            }
        }
        if self.job.is_none() {
            if let Some(p) = ui.ctx().input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf())) {
                self.file = Some(p);
                self.use_db = false;
                self.page = Page::Run;
                self.start(ui.ctx());
            }
        }
        let bar = |c: Color32, x: i8| egui::Frame::new().fill(c).inner_margin(egui::Margin::symmetric(x, 0));
        egui::Panel::top("top").exact_size(50.0).frame(bar(DARK, 16)).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.label(RichText::new("데이터품질 프로파일링").size(17.0).strong().color(Color32::WHITE));
                ui.label(RichText::new(format!("PC 버전 {}", version())).color(SEARCH_LINE));
            });
        });
        egui::Panel::left("left").exact_size(if self.menu_folded { 44.0 } else { 200.0 }).resizable(false).frame(bar(DARK, 8)).show(ui, |ui| {
            ui.add_space(8.0);
            let folded = self.menu_folded;
            let (text, hint) = if folded { ("▶", "메뉴를 펼칩니다.") } else { ("메뉴 접기◀", "메뉴를 접어 화면을 넓게 봅니다.") };
            ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| if fold_button(ui, text, hint) { self.menu_folded = !folded });
            ui.add_space(4.0);
            for (p, t) in [(Page::Run, "프로파일링 실행"), (Page::History, "결과 조회"), (Page::Settings, "환경설정")] {
                // 접으면 첫 글자만 보이고, 마우스를 올리면 전체 이름이 나온다
                let short = t.chars().next().unwrap_or_default().to_string();
                let b = egui::Button::new(RichText::new(if folded { &short } else { t }).color(Color32::WHITE)).fill(if self.page == p { NAVY } else { DARK }).stroke(egui::Stroke::NONE);
                let mut r = ui.add_sized([ui.available_width(), 34.0], b);
                if folded { r = r.on_hover_text(t) }
                if r.clicked() {
                    self.page = p;
                    if p == Page::History { self.history = store::list(&self.dir) }
                }
            }
        });
        egui::Panel::top("title").exact_size(36.0).frame(bar(TITLE_BG, 12)).show(ui, |ui| {
            ui.horizontal_centered(|ui| ui.label(RichText::new(match self.page { Page::Run => "프로파일링 실행", Page::History => "결과 조회", Page::Settings => "환경설정" }).size(16.0).strong().color(DARK)));
        });
        egui::Panel::bottom("msg").exact_size(28.0).frame(bar(TITLE_BG, 12)).show(ui, |ui| {
            ui.horizontal_centered(|ui| ui.add(egui::Label::new(RichText::new(&self.msg).size(12.0).color(if self.is_err { RED } else { DARK })).truncate()).on_hover_text(&self.msg));
        });
        egui::CentralPanel::default().frame(egui::Frame::new().fill(Color32::WHITE).inner_margin(10)).show(ui, |ui| match self.page {
            Page::Run => {
                self.search(ui);
                ui.add_space(4.0);
                if self.use_db {
                    if self.folded {
                        ui.horizontal(|ui| {
                            if fold_button(ui, "펼치기▶", "테이블 목록을 다시 보여 줍니다.") { self.folded = false }
                            ui.label(RichText::new(format!("테이블 목록 · 선택 {}/{}", self.picked.len(), self.tables.len())).color(GRAY));
                        });
                        return self.result(ui);
                    }
                    egui::Panel::left("tables").resizable(true).default_size(422.0).min_size(260.0)
                        .frame(egui::Frame::new().inner_margin(egui::Margin { right: 8, top: 4, ..Default::default() })).show(ui, |ui| self.table_list(ui));
                    egui::CentralPanel::default().frame(egui::Frame::new().inner_margin(egui::Margin { left: 8, ..Default::default() })).show(ui, |ui| self.result(ui));
                } else {
                    self.result(ui)
                }
            }
            Page::Settings => self.settings(ui),
            Page::History => self.history(ui),
        });
        #[cfg(feature = "shot")]
        self.shot(ui.ctx());
    }
}

impl Drop for App {
    /// 화면을 닫으면 DB 조회도 함께 끝낸다
    fn drop(&mut self) { if let Some(j) = &self.job { j.cancel.stop() } }
}

#[cfg(feature = "shot")]
impl App {
    /// 첫 번째 접속으로 전체 테이블을 측정하고 화면을 차례로 저장한 뒤 종료한다
    fn shot(&mut self, ctx: &egui::Context) {
        ctx.request_repaint();
        if self.job.is_some() { return }
        self.frames += 1;
        let snap = |name: &'static str| ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img: std::sync::Arc<egui::ColorImage>| {
            let [w, h] = img.resolution();
            let mut b = format!("P6 {w} {h} 255\n").into_bytes();
            for p in img.pixels().iter() { b.extend_from_slice(&[p.r(), p.g(), p.b()]) }
            std::fs::write(name, b).unwrap();
        })));
        // 파일을 지정해 실행했으면 파일 화면만 저장한다
        if self.file.is_some() {
            match self.frames {
                1 => { std::fs::write("shot_msg.txt", &self.msg).unwrap(); self.selected = 1 }
                20 => snap("shot_run.ppm"),
                90 => { std::fs::write("shot_menu.txt", format!("{} settings {}", self.menu_folded, self.page == Page::Settings)).unwrap(); snap("shot_menu.ppm") }
                100 => { std::fs::write("shot_menu.txt", format!("{} settings {}", self.menu_folded, self.page == Page::Settings)).unwrap(); self.db_tab = false }
                115 => { let s = std::fs::read_to_string("shot_menu.txt").unwrap(); std::fs::write("shot_menu.txt", format!("{s} {}", self.menu_folded)).unwrap(); snap("shot_file_settings.ppm") }
                125 => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                _ => {}
            }
            return;
        }
        match self.frames {
            // DQ_SIZE=1536x801처럼 창 크기를 바꿔 시험할 수 있다
            1 => { if let Some((w, h)) = std::env::var("DQ_SIZE").ok().and_then(|v| v.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))) { ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(w, h))) }
                self.db_tab = true; self.page = Page::Settings; self.form = settings::Form::open(&self.config, 0); self.test_form(ctx) }
            20 => snap("shot_settings.ppm"),
            22 => { self.page = Page::Run; self.use_db = true }
            28 => snap("shot_empty.ppm"),
            30 => self.load_tables(ctx),
            32 => { self.picked = (0..self.tables.len()).collect(); self.start(ctx) }
            35 => {
                // 실제 DB로 시험해도 화면 파일에 실제 값이 남지 않게 한다
                self.reports = self.reports.iter().map(|r| r.for_save(false)).collect();
                std::fs::write("shot.xlsx", to_xlsx(&self.reports)).unwrap();
                std::fs::write("shot_msg.txt", &self.msg).unwrap();
                self.current = self.reports.iter().position(|r| r.columns.len() > 6).unwrap_or(0);
                self.selected = 2;
            }
            // 통계건수 제목을 세 번 눌러 큰 순서, 작은 순서, 이름 순서로 돌아오는지 본다
            40 => { std::fs::write("shot_sort.txt", format!("{:?}", self.sort_tables)).unwrap(); snap("shot_sort.ppm") }
            46 | 51 => { let s = std::fs::read_to_string("shot_sort.txt").unwrap(); std::fs::write("shot_sort.txt", format!("{s} {:?}", self.sort_tables)).unwrap() }
            55 => snap("shot_db.ppm"),
            75 => std::fs::write("shot_click.txt", format!("folded {} current {} selected {}", self.folded, self.current, self.selected)).unwrap(),
            76 => snap("shot_fold.ppm"),
            77 => self.current = self.reports.iter().position(|r| r.columns.len() > 6).unwrap_or(0),
            86 => snap("shot_grid.ppm"),
            90 => { self.page = Page::History; self.history = store::list(&self.dir) }
            104 => { std::fs::write("shot_sorts.txt", format!("{:?} {:?} {:?}", self.sort_targets, self.sort_grid, self.sort_history)).unwrap(); snap("shot_history.ppm") }
            108 => self.page = Page::Run,
            118 => { std::fs::write("shot_reset.txt", format!("reports {} tables {} picked {} folded {}", self.reports.len(), self.tables.len(), self.picked.len(), self.folded)).unwrap(); snap("shot_reset.ppm") }
            128 => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn 버전과_변경이력() {
        let day = version().strip_prefix(concat!(env!("CARGO_PKG_VERSION"), " (")).and_then(|s| s.strip_suffix(')'));
        assert!(day.is_some_and(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").is_ok()), "Cargo.toml과 변경이력.txt의 버전이 다르다: {}", version());
    }
    #[test]
    fn 제목_정렬() {
        // 숫자는 큰 값부터, 문자와 번호는 앞 순서부터 시작해 세 번째에 원래 순서로 돌아온다
        for (title, first) in [("전체 건수", true), ("번호", false), ("대상", false)] {
            let a = next_sort(Some(("다른 제목", true)), title);
            let b = next_sort(a, title);
            assert_eq!((a, b, next_sort(b, title)), (Some((title, first)), Some((title, !first)), None));
        }
        let nums = [Some(9.0), None, Some(10.0), Some(9.0)];
        let by = |desc| arrange((0..4).collect(), Some(("통계건수", desc)), |i, _| nums[i].map_or(Key::Blank, Key::Num));
        assert_eq!((by(true), by(false)), (vec![2, 0, 3, 1], vec![0, 3, 2, 1]));
        let texts = ["b", "", "A", "가"];
        let by = |desc| arrange((0..4).collect(), Some(("대상", desc)), |i, _| Key::text(texts[i]));
        assert_eq!((by(false), by(true)), (vec![2, 0, 3, 1], vec![3, 0, 2, 1]));
        assert_eq!(arrange(vec![3, 1], None, |_, _| Key::Blank), [3, 1]);
    }
}
