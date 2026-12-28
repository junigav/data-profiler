/* 공통 도구: 화면 요소 생성, 메시지, 분석 엔진(WASM) 호출, 파일 저장 */
const WASM_B64 = "/*WASM*/";
/* wasm-bindgen이 만든 연결 코드(빌드할 때 채운다) */
const WASM_GLUE = "/*GLUE*/";
const $ = (id) => document.getElementById(id);
const num = (n) => Number(n).toLocaleString("ko-KR");

function el(tag, text, cls) {
  const e = document.createElement(tag);
  if (text !== undefined) e.textContent = text;
  if (cls) e.className = cls;
  return e;
}
function say(msg, isErr) {
  $("message-bar").textContent = msg;
  $("message-bar").title = msg;
  $("message-bar").className = isErr ? "err" : "";
}
function now() {
  const d = new Date(), p = (n) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`;
}

/* 화면이 멈추지 않도록 별도 작업자(Worker)에서 실행한다 */
function workerMain() {
  onmessage = async ({ data: { b64, fn, buffers, args } }) => {
    try {
      const bin = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
      const x = wasm_bindgen.initSync({ module: bin });
      const params = [];
      for (const b of buffers) {
        const u = new Uint8Array(b), p = x.alloc(u.length) >>> 0;
        new Uint8Array(x.memory.buffer).set(u, p);
        params.push(p, u.length);
      }
      const r = x[fn](...params, ...args) >>> 0;
      const n = new DataView(x.memory.buffer).getUint32(r, true);
      const raw = new Uint8Array(x.memory.buffer, r + 4, n);
      /* 엑셀 파일(PK로 시작)은 바이트 그대로, 나머지는 글자로 돌려준다 */
      const out = raw[0] === 80 && raw[1] === 75 ? raw.slice() : new TextDecoder("utf-8", { ignoreBOM: true }).decode(raw);
      x.release(r);
      postMessage({ out });
    } catch (e) {
      postMessage({ error: "분석 중 오류가 발생했습니다. 파일이 너무 크면 PC 버전을 사용하세요. (" + e.message + ")" });
    }
  };
}
function engine(fn, buffers, args = []) {
  return new Promise((ok, no) => {
    const url = URL.createObjectURL(new Blob([atob(WASM_GLUE), `;(${workerMain})()`], { type: "text/javascript" }));
    const w = new Worker(url);
    const end = () => { w.terminate(); URL.revokeObjectURL(url); };
    w.onmessage = ({ data }) => { end(); data.error ? no(new Error(data.error)) : ok(data.out); };
    w.onerror = (e) => { end(); no(new Error(e.message || "분석기를 시작하지 못했습니다.")); };
    w.postMessage({ b64: WASM_B64, fn, buffers, args }, buffers);
  });
}
const bytes = (s) => new TextEncoder().encode(s).buffer;

/* 엔진이 돌려준 오류 객체를 예외로 바꾼다 */
function parseReport(json) {
  const r = JSON.parse(json);
  if (r.error) throw new Error(r.error);
  return r;
}
function download(name, text, type) {
  const a = el("a");
  a.href = URL.createObjectURL(new Blob([text], { type }));
  a.download = name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
}
