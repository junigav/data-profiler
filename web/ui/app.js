/* 프로파일링 실행 화면과 결과 조회 화면 */
const KEY = "dq-profile:", MAX_KEEP = 50, MAX_SIZE = 500 * 1024 * 1024;
const TITLES = { run: "프로파일링 실행", history: "결과 조회", settings: "환경설정" };
let reports = [], current = 0, selected = 0;

function showPage(p) {
  for (const k of Object.keys(TITLES)) $("page-" + k).hidden = k !== p;
  document.querySelectorAll("nav button[data-page]").forEach((b) => b.classList.toggle("on", b.dataset.page === p));
  $("title-bar").textContent = TITLES[p];
  if (p === "history") renderHistory();
  if (p === "settings") fillOptions(loadOptions());
}
document.querySelectorAll("nav button[data-page]").forEach((b) => (b.onclick = () => showPage(b.dataset.page)));
$("btn-menu").onclick = () => {
  const folded = $("menu").classList.toggle("folded"), b = $("btn-menu");
  /* 접으면 첫 글자만 보이므로 툴팁으로 전체 이름을 알려 준다 */
  document.querySelectorAll("nav button[data-page]").forEach((m) => (m.title = folded ? TITLES[m.dataset.page] : ""));
  b.textContent = folded ? "▶" : "메뉴 접기◀";
  b.title = folded ? "메뉴를 펼칩니다." : "메뉴를 접어 화면을 넓게 봅니다.";
  b.setAttribute("aria-label", folded ? "메뉴 펼치기" : "메뉴 접기");
  b.setAttribute("aria-expanded", String(!folded));
};

async function runProfile(file) {
  if (!file) return say("대상 파일을 먼저 선택하세요.", true);
  if (file.size > MAX_SIZE) return say("500MB가 넘는 파일은 PC 버전을 사용하세요.", true);
  const btn = $("btn-run");
  btn.disabled = $("btn-reset").disabled = true;
  btn.textContent = "실행 중…";
  raw = null;
  show([]);
  showRaw(false);
  say("프로파일링을 실행하고 있습니다…");
  try {
    const meta = { source: file.name, at: now(), options: loadOptions() };
    const opts = loadOptions();
    raw = JSON.parse(await engine("peek", [await file.slice(0, PEEK).arrayBuffer(), bytes(JSON.stringify({ more: file.size > PEEK, options: opts }))]));
    const list = parseReport(await engine("run", [await file.arrayBuffer(), bytes(JSON.stringify(meta))]));
    show(list);
    showRaw(Boolean(raw?.problem));
    let kept = true;
    for (const r of list) kept = (await keep(r)) && kept;
    say(`완료 ${list.length}개, ${num(list.reduce((n, r) => n + r.rows, 0))}건. ` + (kept ? "결과를 이 브라우저에 보관했습니다." : "보관 공간이 부족하니 파일로 저장하세요."), !kept);
  } catch (e) {
    say(e.message, true);
    /* 측정에 실패해도 텍스트라면 원문은 보여 준다 */
    if (raw) { show([]); showRaw(true); }
  } finally {
    btn.disabled = $("btn-reset").disabled = false;
    btn.textContent = "실행";
  }
}
$("btn-run").onclick = () => runProfile($("file").files[0]);
/* 조건과 화면의 결과만 비운다. 보관된 결과와 읽기 설정은 그대로 둔다. */
$("btn-reset").onclick = () => {
  $("file").value = "";
  $("values").checked = false;
  raw = null;
  $("targets").sort = $("grid").sort = null;
  show([]);
  showRaw(false);
  say("화면을 초기화했습니다. 보관된 결과는 결과 조회에서 볼 수 있습니다.");
};

/* 결과 보관: 오래된 것부터 정리하며 최근 결과를 남긴다 */
const keys = () => Object.keys(localStorage).filter((k) => k.startsWith(KEY)).sort().reverse();
async function keep(r) {
  const json = await convert(r, 0);
  try {
    localStorage.setItem(`${KEY}${r.profiled_at}:${r.source}`, json);
    keys().slice(MAX_KEEP).forEach((k) => localStorage.removeItem(k));
    return true;
  } catch { return false; }
}
const convert = async (r, kind) => {
  const out = await engine("convert", [bytes(JSON.stringify(r))], [kind, $("values").checked ? 1 : 0]);
  if (kind === 0) parseReport(out);
  return out;
};
async function save(kind, ext, type) {
  try {
    /* Excel과 CSV는 모든 시트를, JSON은 보고 있는 결과 하나를 저장한다 */
    const r = reports[current], many = kind !== 0 && reports.length > 1;
    const stem = (many ? r.source.split(" [")[0] : r.source).replace(/\.(csv|tsv|txt|dat|xls[xmb]?|ods)(?= \[|$)/i, "").replace(/[\\/:*?"<>|]/g, "_");
    download(stem + "_프로파일링." + ext, await convert(kind === 0 ? r : reports, kind), type);
    say("결과 파일을 저장했습니다.");
  } catch (e) { say(e.message, true); }
}
$("btn-json").onclick = () => save(0, "json", "application/json");
$("btn-xlsx").onclick = () => save(2, "xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet");
$("btn-csv").onclick = () => save(1, "csv", "text/csv");

const distinct = (c) => num(c.distinct) + (c.distinct_capped ? " 이상" : "");
const rate = (c) => (c.rows ? (c.nulls * 100) / c.rows : 0).toFixed(1) + "%";
const oneLine = (s) => s.replace(/\r\n|\r|\n/g, "¶");
const issueCount = (r) => r.columns.reduce((n, c) => n + c.issues.length, 0);
/* 제목을 누르거나 Enter를 치면 정렬한다. 화살표는 aria-sort에 따라 CSS가 그린다. */
const headRow = (table, names) => table.tHead.replaceChildren(names.reduce((tr, n) => {
  const th = el("th", n);
  if (n !== "열기") {
    th.tabIndex = 0;
    th.onclick = () => { table.sort = nextSort(table.sort, n); arrange(table); };
    th.onkeydown = (e) => { if (e.key === "Enter") th.onclick(); };
  }
  tr.append(th);
  return tr;
}, el("tr")));

/* 값의 정렬: 숫자는 오른쪽, 일시와 코드는 가운데, 나머지와 구분이 애매한 값은 왼쪽. 제목은 항상 가운데이다. PC의 cell과 같아야 한다. */
const ALIGN = Object.fromEntries([["right", ["번호", "전체 건수", "컬럼 수", "진단 항목", "빈값건수", "빈값률", "고유값수", "유형불일치", "최소길이", "최대길이"]],
  ["center", ["실행일시", "키후보", "열기"]]].flatMap(([k, names]) => names.map((n) => [n, k])));
const fill = (table, rows) => {
  const to = [...table.tHead.rows[0].cells].map((h) => ALIGN[h.textContent]);
  for (const tr of rows) [...tr.cells].forEach((td, i) => to[i] && td.classList.add(to[i]));
  /* 정렬해도 원래 몇 번째 행인지 알 수 있게 한다 */
  rows.forEach((tr, i) => (tr.n = i));
  table.all = rows;
  arrange(table);
};

/* 숫자는 큰 값부터, 번호와 문자는 앞 순서부터 시작하고 세 번째에 원래 순서로 돌아온다. PC의 next_sort, arrange와 같아야 한다. */
function nextSort(now, name) {
  const first = ALIGN[name] === "right" && name !== "번호";
  if (now?.name !== name) return { name, desc: first };
  return now.desc === first ? { name, desc: !first } : null;
}
function arrange(table) {
  const heads = [...table.tHead.rows[0].cells], at = heads.findIndex((h) => h.textContent === table.sort?.name), desc = table.sort?.desc;
  heads.forEach((h, i) => (i === at ? h.setAttribute("aria-sort", desc ? "descending" : "ascending") : h.removeAttribute("aria-sort")));
  let rows = table.all;
  if (at >= 0) {
    const number = ALIGN[table.sort.name] === "right";
    /* 화면에서 반올림한 값은 td.key에 원래 값을 둔다. 빈값은 어느 방향이든 맨 뒤에 둔다. */
    const key = (td) => td.key ?? (number ? Number(td.textContent.replace(/[^0-9.]/g, "")) : td.textContent.trim().toLowerCase());
    rows = rows.map((tr) => [key(tr.cells[at]), tr])
      .sort(([a], [b]) => (a === b ? 0 : a === "" ? 1 : b === "" ? -1 : (a < b ? -1 : 1) * (desc ? -1 : 1))).map((x) => x[1]);
  }
  table.tBodies[0].replaceChildren(...rows);
}

/* 원문은 화면에만 표시하고 저장하지 않는다 */
const PEEK = 1 << 20;
let raw = null;
function showRaw(on) {
  $("views").hidden = !raw;
  $("raw").hidden = !(on && raw);
  $("measured").hidden = Boolean(on && raw);
  $("view-raw").classList.toggle("on", on);
  $("view-result").classList.toggle("on", !on);
  $("view-result").disabled = !reports.length;
  if (!on || !raw) return;
  $("raw-problem").textContent = raw.problem ? raw.problem + " 아래 원문을 확인하세요." : "";
  $("raw-info").textContent = `인코딩 ${raw.encoding} · ${raw.partial ? "앞부분 " : "전체 "}${num(raw.lines.length)}줄${raw.partial ? "만 표시" : ""} · 원문은 저장되지 않습니다`;
  $("raw-text").textContent = raw.lines.map((l, i) => String(i + 1).padStart(5) + "  " + l).join("\n");
}
$("view-raw").onclick = () => showRaw(true);
$("view-result").onclick = () => showRaw(false);

/* 결과 하나 또는 시트별 결과 목록을 보여 준다 */
function show(list) {
  reports = [].concat(list);
  const db = reports.some((r) => r.connection);
  headRow($("targets"), ["번호", "결과 대상", ...(db ? ["테이블 커멘트"] : []), "전체 건수", "컬럼 수", "진단 항목"]);
  fill($("targets"), reports.map((r, i) => {
    const tr = el("tr");
    for (const v of [num(i + 1), oneLine(r.source), ...(db ? [oneLine(r.comment ?? "")] : []), num(r.rows), num(r.columns.length), num(issueCount(r))]) tr.append(el("td", v));
    tr.tabIndex = 0;
    tr.onclick = () => showReport(i);
    tr.onkeydown = (e) => { if (e.key === "Enter") showReport(i); };
    return tr;
  }));
  showReport(0);
}

function showReport(n) {
  current = n;
  /* 결과가 없어도 결과 대상, 컬럼 표, 상세의 제목은 항상 보여 준다 */
  const r = reports[n], columns = r?.columns ?? [];
  selected = 0;
  [...$("targets").tBodies[0].rows].forEach((tr) => tr.classList.toggle("on", tr.n === n));
  showPage("run");
  $("summary").replaceChildren(...(!r ? [] : [["대상", r.source], ...(r.connection ? [["테이블 커멘트", r.comment || " "]] : []), ["실행일시", r.profiled_at], ["전체 건수", num(r.rows)], ["컬럼 수", r.columns.length],
    ["진단 항목", issueCount(r)], ["컬럼 수 불일치 행", r.ragged_rows ? num(r.ragged_rows) : ""], ["형식", r.encoding], ["구분자", r.delimiter]]).filter(([, v]) => v !== "").map(([k, v]) => {
    const d = el("div"); d.append(el("span", k + " "), el("b", v)); return d;
  }));
  $("notes").replaceChildren(...(r?.notes ?? []).map((n) => el("div", "참고: " + n)));
  headRow($("grid"), ["번호", "컬럼명", ...(r?.connection ? ["컬럼 커멘트"] : []), "추정유형", "진단", "빈값건수", "빈값률", "고유값수", "유형불일치", "최소길이", "최대길이", "키후보", "대표패턴"]);
  fill($("grid"), columns.map((c, i) => {
    const tr = el("tr");
    for (const v of [i + 1, c.name, ...(r.connection ? [oneLine(c.comment ?? "")] : []), c.kind]) tr.append(el("td", v));
    tr.append(el("td", c.issues.join(" / "), "issue"));
    for (const v of [num(c.nulls), rate(c), distinct(c), num(c.type_mismatch), num(c.min_len), num(c.max_len), c.key_candidate ? "Y" : "", oneLine(c.patterns[0]?.value ?? "")]) tr.append(el("td", v));
    [...tr.cells].at(-7).key = c.rows ? c.nulls / c.rows : 0;
    tr.tabIndex = 0;
    tr.onclick = () => select(i);
    tr.onkeydown = (e) => { if (e.key === "Enter") select(i); };
    return tr;
  }));
  for (const id of ["btn-xlsx", "btn-csv", "btn-json"]) $(id).disabled = !r;
  select(0);
}

function select(i) {
  selected = i;
  [...$("grid").tBodies[0].rows].forEach((tr) => tr.classList.toggle("on", tr.n === i));
  const report = reports[current], c = report?.columns[i], info = el("div"), t = el("table", undefined, "kv");
  /* 선택한 컬럼이 없으면 항목 이름만 보여 준다 */
  const v = (f) => (c ? f() : "");
  const kv = [["추정유형", v(() => c.kind), "키 후보", v(() => (c.key_candidate ? "예" : "아니오"))], ["전체 건수", v(() => num(c.rows)), "빈값", v(() => `${num(c.nulls)} (${rate(c)})`)],
    ["고유값 수", v(() => distinct(c)), "유형 불일치", v(() => num(c.type_mismatch))], ["앞뒤 공백", v(() => num(c.untrimmed)), "깨진 문자", v(() => num(c.broken))],
    ["최소값", v(() => oneLine(c.min ?? "-")), "최대값", v(() => oneLine(c.max ?? "-"))], ["평균", v(() => (c.avg == null ? "-" : c.avg.toFixed(4))), "길이", v(() => `${num(c.min_len)} ~ ${num(c.max_len)}`)]];
  for (const [a, b, d, e] of kv) { const tr = el("tr"); tr.append(el("th", a), el("td", b), el("th", d), el("td", e)); t.append(tr); }
  info.append(el("h3", v(() => c.name + (c.comment ? ` (${oneLine(c.comment)})` : "")) || "컬럼 상세"), t);
  const base = c ? c.rows - c.nulls : 0;
  $("detail").replaceChildren(info,
    bars("상위 값", c?.top_values ?? [], base, v(() => (report.values_included ? "값이 없습니다." : "실제 값을 제외하고 저장한 결과입니다."))),
    bars("패턴 (9=숫자, A/a=영문, 가=한글)", c?.patterns ?? [], base, v(() => "패턴이 없습니다.")));
}
function bars(title, items, base, empty) {
  const d = el("div");
  d.append(el("h3", title));
  if (!items.length) d.append(el("span", empty));
  for (const f of items) {
    const p = base ? (f.count * 100) / base : 0, b = el("div", undefined, "bar"), i = el("i");
    i.style.width = p + "%";
    b.title = f.value;
    b.append(i, el("span", oneLine(f.value)), el("span", `${num(f.count)} (${p.toFixed(1)}%)`));
    d.append(b);
  }
  return d;
}

function renderHistory() {
  headRow($("hist"), ["실행일시", "대상", "전체 건수", "컬럼 수", "진단 항목", "열기"]);
  const rows = keys().flatMap((k) => { try { return [JSON.parse(localStorage.getItem(k))]; } catch { return []; } });
  fill($("hist"), rows.map((r) => {
    const tr = el("tr"), td = el("td"), b = el("button", "열기", "btn-cont");
    for (const v of [r.profiled_at, r.source, num(r.rows), r.columns.length, issueCount(r)]) tr.append(el("td", v));
    b.onclick = () => { raw = null; show(r); showRaw(false); say("보관된 결과를 열었습니다: " + r.source); };
    td.append(b);
    tr.append(td);
    return tr;
  }));
  if (!rows.length) say("보관된 결과가 없습니다.");
}
$("open").onchange = async (e) => {
  const f = e.target.files[0];
  e.target.value = "";
  if (!f) return;
  try {
    /* 엔진으로 한 번 변환해 형식을 검사한다 */
    const opened = parseReport(await engine("convert", [await f.arrayBuffer()], [0, 1]));
    raw = null;
    show(opened);
    showRaw(false);
    say("결과 파일을 열었습니다: " + f.name);
  } catch (err) { say(err.message, true); }
};

/* 환경설정: 파일 읽기 설정은 이 브라우저에 저장한다 */
const OPT_KEY = "dq-options";
const DEFAULTS = { encoding: "auto", delimiter: "auto", custom_delimiter: "", widths: "", width_by_char: false, has_header: true, skip_rows: 0, null_text: "NULL, \\N", first_sheet_only: false, hidden_sheets: false, skip_title: true };
function loadOptions() {
  try { return { ...DEFAULTS, ...JSON.parse(localStorage.getItem(OPT_KEY)) }; } catch { return { ...DEFAULTS }; }
}
function fillOptions(o) {
  $("header").checked = o.has_header;
  $("skip").value = o.skip_rows;
  $("nulls").value = o.null_text;
  $("enc").value = o.encoding;
  $("delim").value = o.delimiter;
  $("custom").value = o.custom_delimiter;
  $("widths").value = o.widths;
  $("width-unit").value = o.width_by_char ? "char" : "byte";
  showSplit();
  $("sheets").value = o.first_sheet_only ? "first" : "all";
  $("hidden-sheets").checked = o.hidden_sheets;
  $("skip-title").checked = o.skip_title;
}
/* 선택한 구분자에 필요한 입력란만 보여 준다 */
function showSplit() {
  $("custom-box").hidden = $("delim").value !== "custom";
  $("width-box").hidden = $("delim").value !== "fixed";
}
$("delim").onchange = showSplit;
function optionText() {
  const o = loadOptions(), name = (id, v) => [...$(id).options].find((x) => x.value === v)?.textContent ?? v;
  $("opt-text").textContent = `인코딩 ${name("enc", o.encoding)} · ` + (o.delimiter === "fixed" ? `고정 길이 ${o.widths.split(/[,\n]/).filter((s) => s.trim()).length}개 컬럼`
    : `구분자 ${o.delimiter === "custom" ? o.custom_delimiter : name("delim", o.delimiter)} · ${o.has_header ? "첫 행 컬럼명" : "컬럼명 없음"}`) + (o.skip_rows ? ` · 앞 ${o.skip_rows}행 건너뜀` : "");
}
$("btn-opt").onclick = () => showPage("settings");
$("btn-opt-reset").onclick = () => fillOptions(DEFAULTS);
$("btn-opt-save").onclick = async () => {
  const o = {
    encoding: $("enc").value, delimiter: $("delim").value, custom_delimiter: $("custom").value, widths: $("widths").value, width_by_char: $("width-unit").value === "char", has_header: $("header").checked,
    skip_rows: Math.min(1000, Math.max(0, Math.trunc(Number($("skip").value)) || 0)), null_text: $("nulls").value,
    first_sheet_only: $("sheets").value === "first", hidden_sheets: $("hidden-sheets").checked, skip_title: $("skip-title").checked,
  };
  let info;
  try { info = parseReport(await engine("check", [bytes(JSON.stringify(o))])); } catch (e) { return say(e.message, true); }
  try {
    localStorage.setItem(OPT_KEY, JSON.stringify(o));
    fillOptions(o);
    optionText();
    say("파일 읽기 설정을 저장했습니다." + (info.columns ? ` 컬럼 ${info.columns}개, 자릿수 합계 ${info.total}` : ""));
  } catch { say("브라우저에 설정을 저장하지 못했습니다.", true); }
};
optionText();
show([]);
