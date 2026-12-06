export const SAMPLE_GENERATED_UI = {
  initialHeight: 420,
  placeholderMessages: ["재시도 간격을 계산하는 중", "막대를 그리는 중"],
  css: `
.wrap { display: grid; gap: 14px; padding: 4px 2px 8px; }
.head { display: flex; align-items: baseline; justify-content: space-between; gap: 12px; }
.head h3 { font-size: 16px; font-weight: 600; }
.head span { color: var(--color-text-secondary); font-size: 13px; }
.controls { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 12px; }
.controls label { display: grid; gap: 6px; font-size: 13px; color: var(--color-text-secondary); }
.controls output { color: var(--color-text-primary); font-family: var(--font-family-code); }
.chart { border: 0.5px solid var(--color-border-tertiary); border-radius: var(--border-radius-lg); background: var(--color-background-primary); padding: 10px; }
.foot { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; font-size: 13px; color: var(--color-text-secondary); }
.foot .total { margin-right: auto; }
.badge { padding: 2px 8px; border-radius: 999px; background: var(--color-background-info); color: var(--color-text-info); font-size: 12px; }
`,
  html: `
<div class="wrap">
  <div class="head"><h3>지수 백오프 재시도 간격</h3><span id="lib">라이브러리 확인 중</span></div>
  <div class="controls">
    <label>처음 간격 <output id="baseOut"></output><input id="base" type="range" min="100" max="2000" step="100" value="500"></label>
    <label>배수 <output id="factorOut"></output><input id="factor" type="range" min="1.2" max="3" step="0.1" value="2"></label>
    <label>시도 횟수 <output id="triesOut"></output><input id="tries" type="range" min="2" max="8" step="1" value="5"></label>
  </div>
  <div class="chart"><svg id="bars" viewBox="0 0 640 180" width="100%" role="img" aria-label="시도별 대기 시간 막대"></svg></div>
  <div class="foot">
    <span class="total">누적 대기 <strong id="total"></strong></span>
    <span class="badge">예시 값</span>
    <button id="ask" type="button">이 값으로 코드 짜 달라고 하기</button>
    <button id="docs" type="button">지수 백오프 문서</button>
  </div>
</div>
`,
  jsFunctions: `
function delays() {
  var base = Number(document.getElementById("base").value);
  var factor = Number(document.getElementById("factor").value);
  var tries = Number(document.getElementById("tries").value);
  var out = [];
  for (var i = 0; i < tries; i += 1) out.push(Math.round(base * Math.pow(factor, i)));
  return { base: base, factor: factor, tries: tries, list: out };
}
function render() {
  var d = delays();
  document.getElementById("baseOut").textContent = d.base + "ms";
  document.getElementById("factorOut").textContent = "×" + d.factor.toFixed(1);
  document.getElementById("triesOut").textContent = d.tries + "회";
  var max = Math.max.apply(null, d.list);
  var width = 640 / d.list.length;
  var colors = ["c-blue", "c-teal", "c-green", "c-amber", "c-coral", "c-red", "c-pink", "c-purple"];
  var svg = "";
  d.list.forEach(function (value, index) {
    var height = Math.max(4, Math.round((value / max) * 130));
    var x = index * width + 8;
    svg += '<g class="' + colors[index % colors.length] + '"><rect x="' + x + '" y="' + (150 - height) + '" width="' + (width - 16) + '" height="' + height + '" rx="4"></rect>'
      + '<text class="ts" x="' + (x + (width - 16) / 2) + '" y="170" text-anchor="middle">' + (value >= 1000 ? (value / 1000).toFixed(1) + "s" : value + "ms") + '</text></g>';
  });
  document.getElementById("bars").innerHTML = svg;
  var total = d.list.reduce(function (sum, value) { return sum + value; }, 0);
  document.getElementById("total").textContent = (total / 1000).toFixed(1) + "초";
}
function wire() {
  ["base", "factor", "tries"].forEach(function (id) { document.getElementById(id).addEventListener("input", render); });
  document.getElementById("ask").addEventListener("click", function () {
    var d = delays();
    var button = document.getElementById("ask");
    button.disabled = true;
    Websandbox.connection.remote.sendPrompt({ text: "처음 간격 " + d.base + "ms, 배수 " + d.factor.toFixed(1) + ", " + d.tries + "회 재시도하는 지수 백오프 함수를 짜 줘." })
      .then(function () { button.textContent = "입력란에 넣었습니다"; }, function (error) { button.textContent = String(error.message); })
      .finally(function () { button.disabled = false; });
  });
  document.getElementById("docs").addEventListener("click", function () {
    Websandbox.connection.remote.openLink({ url: "https://en.wikipedia.org/wiki/Exponential_backoff" });
  });
}
async function checkLibrary() {
  var label = document.getElementById("lib");
  try {
    var d3 = await import("d3");
    label.textContent = typeof d3.scaleLinear === "function" ? "d3 불러옴" : "d3 가 비어 있습니다";
  } catch (error) {
    label.textContent = "d3 를 불러오지 못했습니다";
  }
}
`,
  jsExpressions: ["wire()", "render()", "checkLibrary()"],
};

export const SAMPLE_TABLE = {
  title: "재시도 정책 비교",
  columns: ["정책", "처음 간격", "배수", "5회 누적"],
  rows: [["고정 간격", "500ms", 1, "2.5초"], ["선형 증가", "500ms", "+500ms", "7.5초"], ["지수 백오프", "500ms", 2, "15.5초"]],
  source: "예시 값 — 위 계산기의 기본값으로 계산했습니다.",
};
