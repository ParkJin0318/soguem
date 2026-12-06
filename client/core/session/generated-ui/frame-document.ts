import { t } from "../../../../shared/i18n.ts";
import { IDIOMORPH_JS } from "./vendor/idiomorph.ts";
import { TRIP_ANIMATOR_SCRIPT } from "./vendor/trip-animator.ts";

const SCRIPT_HOSTS = ["https://cdnjs.cloudflare.com", "https://esm.sh", "https://cdn.jsdelivr.net", "https://unpkg.com"];
const IMAGE_HOSTS = ["https://basemap.nationalmap.gov", "https://upload.wikimedia.org", "https://thumb.wikimedia.org"];

export const FRAME_CSP = [
  "default-src 'none'",
  `script-src 'unsafe-inline' 'unsafe-eval' ${SCRIPT_HOSTS.join(" ")}`,
  "style-src 'unsafe-inline'",
  `img-src data: blob: ${IMAGE_HOSTS.join(" ")}`,
  "font-src data:",
  `connect-src ${SCRIPT_HOSTS.join(" ")}`,
].join("; ");

export const FRAME_IMPORTS: Readonly<Record<string, string>> = {
  "three": "https://esm.sh/three@0.170.0",
  "three/": "https://esm.sh/three@0.170.0/",
  "gsap": "https://esm.sh/gsap@3.12.5",
  "gsap/": "https://esm.sh/gsap@3.12.5/",
  "d3": "https://esm.sh/d3@7.9.0",
  "d3/": "https://esm.sh/d3@7.9.0/",
  "chart.js": "https://esm.sh/chart.js@4.4.7",
  "chart.js/": "https://esm.sh/chart.js@4.4.7/",
};

export const FRAME_MESSAGE = {
  loader: "genui:loader",
  ready: "genui:ready",
  resize: "genui:resize",
  call: "genui:call",
  error: "genui:error",
  document: "genui:document",
  preview: "genui:preview",
  run: "genui:run",
  reply: "genui:reply",
  theme: "genui:theme",
} as const;

function inlineScript(code: string): string {
  return `<script>${code.replace(/<\/(script)/gi, "<\\/$1")}</script>`;
}

function inlineStyle(css: string, id?: string): string {
  return `<style${id === undefined ? "" : ` id="${id}"`}>${css.replace(/<\/(style)/gi, "<\\/$1")}</style>`;
}

function runtimeSource(kind: "preview" | "final"): string {
  return `(function () {
  var M = ${JSON.stringify(FRAME_MESSAGE)};
  var KIND = ${JSON.stringify(kind)};
  var previous = window.__genui;
  if (previous) {
    for (var i = 0; i < previous.timers.length; i += 1) clearInterval(previous.timers[i]);
    if (previous.observer) previous.observer.disconnect();
  }
  var state = { generation: (previous ? previous.generation : 0) + 1, timers: [], observer: null, calls: {}, seq: 0 };
  window.__genui = state;
  function post(message) { parent.postMessage(message, "*"); }

  // 호스트 호출 — 스킬이 가르치는 꼴(Websandbox.connection.remote.<이름>(args))을 그대로 받는다
  var remote = new Proxy({}, {
    get: function (_target, name) {
      if (typeof name !== "string" || name === "then") return undefined;
      return function (args) {
        return new Promise(function (resolve, reject) {
          state.seq += 1;
          var id = state.generation + ":" + state.seq;
          state.calls[id] = { resolve: resolve, reject: reject };
          post({ type: M.call, id: id, name: name, args: args });
        });
      };
    }
  });
  window.Websandbox = { connection: { remote: remote } };

  function reportHeight() {
    if (!document.body) return;
    var height = document.body.scrollHeight;
    var style = getComputedStyle(document.body);
    height += parseFloat(style.marginTop) || 0;
    height += parseFloat(style.marginBottom) || 0;
    post({ type: M.resize, height: Math.ceil(height) });
  }

  // 오류는 창의 error 리스너가 호스트에 알린다 — 문법 오류는 appendChild 가 던지지 않고 그리로 간다
  function run(code) {
    try {
      var script = document.createElement("script");
      script.textContent = code;
      document.head.appendChild(script);
    } catch (error) {
      post({ type: M.error, message: String(error && error.message ? error.message : error) });
    }
  }

  function morph(html) {
    if (!document.body) return;
    if (typeof Idiomorph !== "undefined" && Idiomorph && Idiomorph.morph) {
      try {
        Idiomorph.morph(document.body, html, {
          morphStyle: "innerHTML",
          callbacks: {
            beforeNodeAdded: function (node) {
              if (node.nodeType === 1) {
                node.classList.add("morph-enter");
                node.addEventListener("animationend", function () { node.classList.remove("morph-enter"); }, { once: true });
              }
            }
          }
        });
        return;
      } catch (error) { /* 아래로 떨어진다 */ }
    }
    document.body.innerHTML = html;
  }

  window.addEventListener("message", function (event) {
    if (event.source !== window.parent) return;
    var data = event.data;
    if (!data || typeof data.type !== "string") return;
    if (data.type === M.document && typeof data.html === "string") {
      document.open();
      document.write(data.html);
      document.close();
    } else if (data.type === M.preview && KIND === "preview") {
      var css = document.getElementById("genui-css");
      if (css && typeof data.css === "string" && css.textContent !== data.css) css.textContent = data.css;
      if (typeof data.body === "string") morph(data.body);
      reportHeight();
    } else if (data.type === M.run && typeof data.code === "string") {
      run(data.code);
    } else if (data.type === M.theme && typeof data.css === "string") {
      var theme = document.getElementById("genui-theme");
      if (theme) theme.textContent = data.css;
    } else if (data.type === M.reply) {
      var call = state.calls[data.id];
      if (!call) return;
      delete state.calls[data.id];
      if (data.ok) call.resolve(data.value);
      else call.reject(new Error(typeof data.error === "string" ? data.error : "host call failed"));
    }
  });
  window.addEventListener("error", function (event) {
    post({ type: M.error, message: String(event.message || "script error") });
  });
  window.addEventListener("unhandledrejection", function (event) {
    var reason = event.reason;
    post({ type: M.error, message: String(reason && reason.message ? reason.message : reason) });
  });

  function settle() {
    var fit = document.createElement("style");
    fit.textContent = "html, body { overflow: hidden !important; height: auto !important; min-height: 0 !important; }";
    document.head.appendChild(fit);
    if (typeof ResizeObserver !== "undefined" && document.body) {
      state.observer = new ResizeObserver(reportHeight);
      state.observer.observe(document.body);
    }
    window.addEventListener("resize", reportHeight);
    window.addEventListener("load", reportHeight);
    var ticks = 0;
    var timer = setInterval(function () {
      ticks += 1;
      reportHeight();
      if (ticks >= 15) clearInterval(timer);
    }, 200);
    state.timers.push(timer);
    reportHeight();
    post({ type: M.ready, kind: KIND, generation: state.generation });
  }
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", settle, { once: true });
  else settle();
})();`;
}

export function previewDocument(themeCSS: string): string {
  return `<!doctype html><html><head><meta charset="UTF-8">${
    inlineScript(runtimeSource("preview"))}${inlineScript(IDIOMORPH_JS)}${
    inlineStyle(themeCSS, "genui-theme")}${inlineStyle("", "genui-css")}</head><body></body></html>`;
}

const IMPORT_MAP = `<script type="importmap">${JSON.stringify({ imports: FRAME_IMPORTS })}</script>`;

function withHead(html: string, head: string): string {
  const page = /<head[\s>]/i.test(html) ? html : `<head></head>${html}`;
  const open = /<head[^>]*>/i.exec(page);
  if (open === null) return `<head><meta charset="UTF-8">${head}</head>${page}`;
  const at = open.index + open[0].length;
  return `${page.slice(0, at)}<meta charset="UTF-8">${head}${page.slice(at)}`;
}

export function finalDocument(input: { html: string; css: string; themeCSS: string }): string {
  const head = inlineScript(runtimeSource("final"))
    + IMPORT_MAP
    + TRIP_ANIMATOR_SCRIPT
    + inlineStyle(input.themeCSS, "genui-theme")
    + (input.css === "" ? "" : inlineStyle(input.css, "genui-css"));
  return `<!doctype html>${withHead(input.html, head)}`;
}

export function previewCSS(css: string, styleBlocks: string): string {
  const extracted = [...styleBlocks.matchAll(/<style\b[^>]*>([\s\S]*?)<\/style>/gi)].map((match) => match[1] ?? "").join("\n");
  return extracted === "" ? css : `${css}\n${extracted}`;
}

export function exportDocument(input: { html: string; css: string; themeCSS: string; jsFunctions: string; jsExpressions: readonly string[] }): string {
  const stub = `window.Websandbox = { connection: { remote: {
  sendPrompt: function () { return Promise.reject(new Error(${JSON.stringify(t("An exported document has no conversation."))})); },
  openLink: function (args) { window.open(args && args.url, "_blank", "noopener,noreferrer"); return Promise.resolve({ ok: true }); }
} } };`;
  const head = `<meta name="viewport" content="width=device-width, initial-scale=1">`
    + inlineScript(stub)
    + IMPORT_MAP
    + TRIP_ANIMATOR_SCRIPT
    + inlineStyle(input.themeCSS)
    + (input.css === "" ? "" : inlineStyle(input.css));
  const scripts = (input.jsFunctions === "" ? "" : inlineScript(input.jsFunctions))
    + input.jsExpressions.map((expression) => inlineScript(expression)).join("");
  return `<!doctype html>${withHead(input.html, head)}${scripts}`;
}
