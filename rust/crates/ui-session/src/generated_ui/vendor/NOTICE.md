# 가져온 코드와 라이선스

이 폴더의 파일은 `runtime.js`(soguem 이 쓴 것)를 빼고 바깥 프로젝트에서 그대로 옮긴 것이다. 손으로 고치지 않는다 — 고칠 것은 이 폴더 밖(`../frame_document.rs`·`../theme.rs`)에서 덮는다.

| 파일 | 출처 | 라이선스 |
|---|---|---|
| `theme.css`·`svg_classes.css`·`form_styles.css` | CopilotKit/OpenIntelligentUI `packages/design-system/src/index.ts` (f6e4388) | MIT |
| `trip_animator.html` | CopilotKit/OpenIntelligentUI `apps/app/src/components/generative-ui/open-generative-ui/trip-animator.ts` (f6e4388) | MIT |
| `idiomorph.js` | bigskysoftware/idiomorph 0.3.0 `dist/idiomorph.min.js` (OpenIntelligentUI 가 문자열로 실은 것) | BSD 2-Clause |

`shared-session/src/generated_ui.rs` 의 `preview_body`·`preview_styles` 와 `feature-genui` 의 도구 설명문·라우팅 문구·사진 조회도 같은 두 프로젝트(OpenIntelligentUI·CopilotKit, 둘 다 MIT)에서 옮겼다.

## OpenIntelligentUI · CopilotKit

```
The MIT License

Copyright (c) Atai Barkai

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.

```

## idiomorph

```
BSD 2-Clause License

Copyright (c) 2022, Big Sky Software
All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this
   list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice,
   this list of conditions and the following disclaimer in the documentation
   and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR
SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER
CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY,
OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

```
