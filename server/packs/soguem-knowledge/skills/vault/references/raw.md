# 원본(raw/) 규칙

원본은 들어올 때 텍스트와 작은 이미지로 바꿔 둔다. 큰 바이너리와 원래 파일은 git 에 두지 않는다. 그 대신 다시 구할 곳과 해시를 `raw/manifest.jsonl` 에 남긴다. 검사(`soguem wiki check`)가 읽는 값은 vault 루트의 `vault.json` 의 `raw` 다. 이 문서는 그 값이 무엇을 뜻하는지와 검사가 못 보는 규칙을 적고, 값 자체는 늘어놓지 않는다.

## 자리

- 원본 하나가 디렉터리 하나다: `raw/<YYYYMMDD>-<slug>/`(이름 꼴은 `raw.item`). 날짜는 넣은 날이고 slug 는 영문 소문자·숫자·하이픈이다.
- 안의 파일 이름과 형식은 변환 도구가 낸 그대로 둔다.
- 커밋한 원본은 고치지도 지우지도 않는다. 다시 뽑아야 하면 새 디렉터리를 만든다. `soguem wiki check` 가 HEAD 대비 수정·삭제를 잡는다. 사용자가 지우라고 할 때만 지우고, 그 커밋만 `soguem wiki check --no-git` 으로 불변 검사를 건너뛴다.
- 추출본의 오인식은 원본에서 고치지 않고 위키 쪽에서 바로잡는다. 추출본은 도구가 무엇을 읽었는지에 대한 기록이다.

## 들어올 때 바꾸는 법

`soguem wiki add <파일·주소>` 가 확장자로 갈래를 고르고 결과를 `.cache/ingest/` 에서 검사한 뒤 raw/ 로 옮긴다. 갈래는 soguem 의 `rust/crates/server-data/src/integrations/wiki/add.rs` 의 `convert` 다. 결과 파일 이름은 slug 를 따른다.

| 들어오는 것 | raw/ 에 남는 것 | 도구 |
|---|---|---|
| PDF (PDF 를 돌려주는 주소 포함) | `<slug>.md` + `<slug>.json` + `<slug>_imgs/` | doc-extract(`soguem wiki extract`, PaddleOCR-VL) — soguem-knowledge:extract 스킬 |
| PPTX·PPT·ODP | PDF 와 같음 | LibreOffice 로 PDF 를 먼저 만든 뒤 doc-extract. 한글 폰트를 넣은 격리 프로필을 쓴다(아래) |
| 음성·영상 | `<slug>-transcript.md` (시각이 붙은 전사) | transcribe(`soguem wiki transcribe`, TinyASR) — soguem-knowledge:transcribe 스킬 |
| 이미지 | `<slug>.webp` 긴 변 2000px 이하, 품질 90 부터 1MB 안에 들 때까지, EXIF 제거 | Pillow(HEIC 은 sips 로 먼저). 글자가 많은 그림은 `--ocr` 로 줄이기 전에 doc-extract |
| DOCX | `<slug>.html` + `<slug>_media/` | `pandoc -t html` (글자 레이어를 그대로 가져와 OCR 오류가 없다) |
| XLSX·XLS·ODS·DOC·ODT·RTF | `<slug>.html` | LibreOffice `--convert-to html` |
| 웹 글 | `<slug>.html` 본문 + `<slug>_imgs/` | trafilatura(표·링크·목록 살림, `favor_recall`). 시스템 인증서를 쓴다. 수식(MathML)은 `\(TeX\)` 글자로 바꾼다. 결과에 제목이 하나도 없으면 제목을 표시한 p 로 바꿔 한 번 더 뽑고 되돌린다(sqlite.org 처럼 본문 상자가 없는 쪽). 그런 쪽에서는 글이 같은 단락·코드 블록을 하나만 남기므로 뽑기 전에 서로 다르게 표시했다 지운다. 단락(p·figure) 안의 그림(img·picture, 그림 형식의 object)은 받아 긴 변 1600px·품질 80 의 webp 로 줄여 `<slug>_imgs/` 에 둔다(svg 파일은 그대로. 이미지 상한만 지키면 arXiv 논문 여섯 편의 그림이 22.7MB 였고 줄이니 8.5MB 였다). figure 는 그림·표 설명(figcaption)과 함께 살린다(trafilatura 는 그림 모드가 꺼지면 그림 figure 는 설명째 지우고 표 figure 도 설명은 지운다). 쪽에 박힌 svg 는 글자(text·foreignObject)가 있을 때만 `svg-N.svg` 로 떼어 두고 alt 에 그 글자를 넣는다. 그 svg 가 쪽의 CSS 변수(`style="fill:var(--bg)"`)로 칠해졌으면 쪽의 style 과 링크된 stylesheet 에서 값을 찾아 색으로 바꾼다. img 로 열면 쪽의 CSS 가 닿지 않아 칠이 검게 나오고 선이 사라진다. 라이트·다크 값이 따로 있으면 라이트 값을 쓰고, 못 찾은 변수는 「주의」 줄에 남는다. 블록 밖 그림(머리의 로고), 64px 이하 아이콘, 글자 없는 svg 는 뺀다. 받지 못한 그림은 「주의」 줄에 남는다 |
| GitHub 레포 첫 쪽 (`github.com/<owner>/<repo>`, `/tree/<가지>`) | `<slug>.md` README 원문 그대로(`.rst` 면 `.rst`). kind 는 text, slug 기본값은 레포 이름 | raw.githubusercontent.com 에서 흔한 README 이름부터, 없으면 GitHub API. README 가 없으면 웹 글로 넘긴다. 레포 쪽 HTML 에서는 trafilatura 가 제목을 하나도 못 살린다 |
| md·txt·csv·json·html·코드 | 그대로 | 복사 |
| 이미 글·그림으로 바뀐 디렉터리(다른 저장소의 추출본·전사본 묶음) | 하위 폴더째 그대로. kind 는 folder | 복사. 글·그림 밖의 파일이 있으면 멈춘다. 이름은 영문·숫자·`_` 로 시작하는 ASCII 여야 해서(`__init__.py` 는 그대로 받는다) 한글 이름은 `--rename` 의 JSON(`{"옛 줄기": "새 줄기"}`)으로 바꾼다. `X.md`·`X_imgs/` 가 함께 바뀌고, 글 안에서는 링크·그림 경로(`](…)`·src·href 의 대상과 `X_imgs/`)만 고친다. 본문에 같은 낱말이 적혀도 그대로 둔다 |
| HWP·Keynote·zip | 받지 않는다 | 변환 수단이 없거나 먼저 풀어야 한다 |

도구가 낸 그림이 상한을 넘으면 같은 이름·형식으로 줄인다.

PPTX 가 윈도우 한글 폰트(맑은 고딕 등)를 지정하면 LibreOffice 는 한글을 통째로 빼고 영문·숫자만 그린다. 변환은 성공으로 끝나서 알아채기 어렵다. `soguem wiki add` 는 AppleSDGothicNeo 를 넣은 격리 프로필(`.cache/lo-profile`)로 변환하고, PDF 글자 레이어에 한글이 있는데 `pdffonts` 에 한글 폰트가 없으면 멈춘다. 손으로 돌릴 때도 같은 프로필을 쓴다:

```
/Applications/LibreOffice.app/Contents/MacOS/soffice -env:UserInstallation=file://$PWD/.cache/lo-profile --headless --convert-to pdf --outdir .cache/pdf 파일.pptx
```

추출한 뒤에는 결과에 한글이 있는지 먼저 본다. 슬라이드당 블록이 2개 미만이거나 본문이 부호·영문뿐이면 폰트가 빠진 것이다.

## 금지와 상한

`soguem wiki check` 가 막는다. 값은 `vault.json` 의 `raw` 에 있다.

| 키 | 막는 것 |
|---|---|
| `raw.forbiddenExtensions` | 둘 수 없는 확장자. 원래 파일(오피스·음성·영상·압축·HEIC)이 그대로 들어오지 않게 한다 |
| `raw.imageExtensions` · `imageMaxBytes` · `imageMaxEdge` | 그림 파일의 크기와 긴 변 |
| `raw.fileMaxBytes` | 그 밖의 파일 크기 |
| `raw.ignore` | 검사가 건너뛰는 이름(Finder 의 `.DS_Store`). vault 의 `.gitignore` 에도 둔다 |

## manifest

`raw/manifest.jsonl` 에 원본마다 JSON 한 줄을 더한다. 기존 줄은 고치거나 지우지 않는다. 필드 목록은 `raw.manifestFields` 다.

| 필드 | 값 |
|---|---|
| item | raw/ 아래 디렉터리 이름 |
| added | 넣은 날 YYYY-MM-DD |
| origin | 다시 구할 곳. URL 이나 원래 파일 경로 |
| kind | 들어온 것의 갈래(`raw.kinds`) |
| via | 바꾼 도구(`raw.vias`). 위 표의 도구 칸이다 |
| original_sha256 | 바꾸기 전 원래 파일의 sha256 (`shasum -a 256`). github-readme 는 받은 README 의 것이라 raw/ 의 파일과 같다. folder 는 이름을 바꾸기 전 디렉터리에서 파일마다 `<sha256>  ./<상대 경로>` 줄을 경로 순으로 이은 글의 sha256 이다(`find . -type f ! -name .DS_Store -print0 \| LC_ALL=C sort -z \| xargs -0 shasum -a 256 \| shasum -a 256`) |
| original_bytes | 원래 파일 크기. folder 는 파일 크기의 합 |

다시 구할 곳이 없어진 원본은 origin 에 주소 대신 그 사실을 적는다. 위키 쪽의 그 주소 링크도 지운다. 기존 줄을 고친 그 커밋만 `soguem wiki check --no-git` 으로 불변 검사를 건너뛴다. 사용자가 고치라고 할 때만 한다.
