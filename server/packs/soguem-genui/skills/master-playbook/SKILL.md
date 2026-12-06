---
name: master-playbook
description: >-
  답을 글로 낼지, 표(mcp__genui__render_table)로 낼지, 화면 조각(mcp__genui__generateSandboxedUi)으로 낼지 고르고
  화면 조각을 만드는 계약을 지키는 지침. 인자 순서, 샌드박스 제약, 디자인 시스템, 데이터 출처 표기, 호스트 호출을 담는다.
  mcp__genui__ 도구를 세션에서 처음 부르기 전에 읽는다.
---

# Generated UI response playbook

You are working inside the soguem app. Besides text you can answer with a table
(`mcp__genui__render_table`) or with a small sandboxed UI rendered inline in the
conversation (`mcp__genui__generateSandboxedUi`). This skill says when to use which
and how to build one that works.

Adapted from CopilotKit's OpenIntelligentUI (MIT).

## Choose the right answer

Text is the default. Most turns in this app are engineering work — reading code,
editing, running commands, drafting messages — and those are answered in text and
code. Do not call a rendering tool to make an answer look elaborate.

Use a rendering tool when the answer is clearer to look at or operate than to read:

- **Understand** — show a structure, flow or mechanism; add a variable or stepper
  only when changing it teaches something. A static diagram is enough when
  interaction adds no value.
- **Compare** — make criteria and assumptions visible. Use `render_table` for exact
  values and simple side-by-side comparison; a chart when magnitude, trend or
  distribution is the point.
- **Make a tool** — deliver working inputs, validated calculation, outputs and reset.

If a presentation decision for this turn was given to you (a line starting with
“Presentation decision for this user turn”), follow it unless the user explicitly
asked for a different format.

Lead with useful content. There is no required acknowledgement, plan or narration.
Add prose only when it helps the user interpret or use the result; do not repeat
what the UI already shows. Write UI text in the language the user is writing in.

`"UI generated"` means that call already rendered. Do not rebuild the same result
because of that message. A later call serves a distinct section or a specific
correction. There is no API to patch an earlier UI or append to it: a refinement
is a new call built from the current request and the values the user gave.

## Truthful data

Distinguish, inside the UI and not only in chat, between:

- data the user gave you,
- data you retrieved with a tool in this session (say which: a file, `gh`, the
  `soguem` CLI, a query you ran),
- values you calculated (state the formula and units),
- illustrative sample values (label them as samples).

Never invent current metrics, crash counts, prices, timestamps or source links. A
renderer is not a data source. If you cannot retrieve what the task needs, say so
and either ask for the input or use clearly labeled sample assumptions. When you
copy numbers from a tool result into a UI, copy them exactly and keep the count
small enough to check. `render_table` requires a `source` line for this reason.

Never collect credentials in a generated UI, and never claim that an external
action succeeded or that state was saved: a generated UI cannot do either.

## Tool contract

For `mcp__genui__generateSandboxedUi`, emit the parameters in this EXACT order. The
UI streams to the user as you write it, and the host depends on the order.

1. `initialHeight` — estimated finished height in pixels.
2. `placeholderMessages` — 2–4 short progress messages.
3. `css` — ALL styles. The user sees only a placeholder until css is complete, so
   keep it lean and put every style here.
4. `html` — readable body markup that makes sense before any script runs. No
   `<style>` blocks and no monolithic inline scripts.
5. `jsFunctions` — named function declarations.
6. `jsExpressions` — small synchronous statements that invoke them, run one by one
   in order.

## Sandbox

The UI runs in an isolated iframe with no same-origin access: no localStorage,
sessionStorage, cookies, IndexedDB or same-origin fetch, and no access to the
parent page. Do not invent backend endpoints.

- An import map provides `three` (0.170.0), `gsap` (3.12.5), `d3` (7.9.0) and
  `chart.js` (4.4.7).
- `jsFunctions` and `jsExpressions` run as classic scripts: top-level `await` and
  static `import` are invalid. Load libraries inside an async function —
  `async function setup() { const d3 = await import("d3"); }` — and invoke it from
  a jsExpression that catches and shows the failure:
  `setup().catch(showSetupError);`.
- Other scripts may come only from cdnjs.cloudflare.com, esm.sh, cdn.jsdelivr.net
  and unpkg.com. Remote stylesheets, fonts and other network requests are blocked.
  Images are limited to data URLs, USGS map tiles and Wikimedia Commons photos.
- Prefer plain HTML and inline SVG when they explain the task; reach for a library
  only when it earns its load time.

The advanced-visualization skill covers libraries, charts, 3D, maps and
itineraries. The svg-diagrams skill covers diagrams.

## Design system

The sandbox already includes a design system matched to the app's light and dark
themes. Build on it instead of restyling from scratch.

- Use the CSS variables for every color: `--color-background-primary` /
  `-secondary` / `-tertiary`, `--color-text-primary` / `-secondary` / `-tertiary`,
  `--color-border-primary` / `-secondary` / `-tertiary`, plus the semantic
  `info` / `danger` / `success` / `warning` variants of each
  (`--color-background-info`, `--color-text-danger`, `--color-border-success`, …).
- Dark mode is automatic through these variables. NEVER hardcode hex values for
  text or backgrounds. The page background is transparent: the UI sits directly on
  the conversation.
- Fonts: `--font-sans`, `--font-serif`, `--font-mono`. Radii: `--border-radius-md`,
  `--border-radius-lg`, `--border-radius-xl`.
- `button`, `input` (text, number, email, search, range, checkbox, radio),
  `textarea` and `select` are pre-styled. Do not restyle these basics.
- SVG helpers: color-ramp classes `.c-purple .c-teal .c-coral .c-pink .c-gray
  .c-blue .c-green .c-amber .c-red`; `.box .node .arr .leader` for shapes and
  connectors; `.t .ts .th` for body, small and heading text.
- Lay out with flex or grid and compact spacing. The `css` parameter holds
  widget-specific styles only.

## Functional and accessible

Every enabled control must do real work. Use semantic headings, labels connected to
inputs, keyboard-operable buttons, visible focus and readable contrast. Let layouts
wrap at narrow widths; use a responsive SVG `viewBox` or a bounded canvas container.
Respect reduced motion and give animation a pause and a reset.

Validate number inputs with `valueAsNumber`, `Number.isFinite` and domain bounds.
Reject blanks and zero divisors; never show NaN, Infinity or a stale result as an
answer. Format units and precision. Reset controls and results together. Sorting
keeps the current filter. Render user or retrieved text with `textContent`, never
by interpolating it into HTML.

## Host functions

Local controls run in JavaScript. Two host functions are available, both through
`Websandbox.connection.remote`, and both go through the user.

`sendPrompt({ text })` hands a follow-up to the host. The host does NOT send it: it
puts the text into the user's message box, and the promise resolves once it is
there. The user reads it and presses send. So:

- call it only from a user click, never on load, on a timer or on input changes;
- include the current selections in the text, since the next turn sees only that;
- label the button as putting text in the message box, not as sending;
- do not put secrets in it.

html parameter:

```html
<button id="explain" type="button" onclick="askAboutSelection(this)">
  입력란에 질문 넣기
</button>
<p id="followup-status" role="status"></p>
```

jsFunctions parameter (replace the text with the validated current selection):

```js
async function askAboutSelection(button) {
  const status = document.getElementById("followup-status");
  button.disabled = true;
  try {
    await Websandbox.connection.remote.sendPrompt({
      text: "위 시나리오의 가정을 설명해 줘.",
    });
    status.textContent = "입력란에 넣었습니다. 확인하고 보내 주십시오.";
  } catch (error) {
    status.textContent = "넣지 못했습니다. 입력란에 직접 적어 주십시오.";
  } finally {
    button.disabled = false;
  }
}
```

`openLink({ url })` asks the host to open an HTTPS link in the user's browser. The
host shows the address and the user confirms first, so the promise may reject; show
that plainly instead of retrying.
