---
name: extract
description: >-
  `soguem wiki extract` 로 PDF·PPTX·DOCX·이미지를 완전 로컬에서 구조 보존 Markdown + JSON(쪽·블록·좌표)으로 뽑고, 뽑은 뒤 머리 블록(버린 블록,
  빈 쪽, 수식 안의 낯선 글자)을 읽는다. PaddleOCR-VL-1.6 한 엔진이 그림으로 박힌 슬라이드·스캔본·디지털 PDF 를 같은 길로 다룬다.
  `soguem wiki add` 가 vault 에 PDF·PPTX 를 넣을 때 부르는 도구이고, 원본을 넣지 않고 결과만 볼 때 직접 부른다. "PDF 텍스트로 뽑아줘",
  "슬라이드 pptx 마크다운으로", "스캔본 OCR", "PDF 표 뽑아줘", "강의자료 텍스트로", "추출본 머리 블록 읽기" 같은 요청에 쓴다.
  환경과 판 고정은 soguem-knowledge:vault 의 references/tools.md.
allowed-tools: >-
  Bash(soguem wiki extract:*) Bash(soguem wiki setup:*)
---

# 추출 (soguem-knowledge:extract)

`soguem wiki extract <파일> --out-dir <곳>` 은 PDF·PPTX·DOCX·이미지를 `<이름>.md` + `<이름>.json` + `<이름>_imgs/` 로 바꾼다(soguem 의 `server/core/data/integrations/wiki/resources/doc_extract.py`). 완전 로컬이라 파일이 밖으로 나가지 않는다. `soguem wiki add` 가 PDF·PPTX 를 넣을 때 같은 도구를 부르니, 원본을 넣는 길이면 soguem-knowledge:vault 의 ingest 절차를 따르고 결과를 읽을 때 이 스킬의 「추출 뒤에 할 일」을 본다.

`soguem wiki extract` 뒤의 인자는 스크립트에 그대로 간다(옵션은 아래 표). vault 를 읽지 않아 어느 디렉터리에서든 같은 명령이다. 환경(uv 전용 환경, 미리 갖추는 `soguem wiki setup`, 바깥 명령)은 soguem-knowledge:vault 의 `references/tools.md`(`${CLAUDE_SKILL_DIR}/../vault/references/tools.md`) 다.

## 작동

쪽을 그림으로 렌더하고 레이아웃 모델(PP-DocLayoutV3, CPU)이 블록으로 자르면 블록마다 0.9B VLM(mlx-vlm 서버, GPU)이 읽는다. 텍스트 레이어가 있든 없든 같은 길이라 모드를 고를 일이 없다. 교재를 스캔해 붙인 슬라이드, 그림으로 내보낸 PDF, 디지털 논문이 다 같은 명령이다. 한국어와 LaTeX 수식을 둘 다 살리는 로컬 조합은 이것뿐이었다(2026-09-09 실측, MinerU 는 한국어를 망가뜨렸다).

파일 여러 개를 한 번에 넘기면 서버와 모델을 한 번만 올리고, 끝에 파일마다 요약 한 줄과 경로를 찍는다. 서버는 스크립트가 띄우고 내리며, 이미 떠 있으면 다시 쓴다. 남은 서버는 `pkill -f mlx_vlm.server`.

| 옵션 | 쓰임 |
|---|---|
| `--out-dir` · `--name` | 출력 디렉터리(기본 현재 디렉터리)와 이름(입력이 하나일 때, 기본은 입력 파일 이름) |
| `--pages 1-5,8` | 1부터 세는 쪽 선택. 슬라이드 번호가 그대로 쪽 번호다 |
| `--scale` | 쪽 렌더 배율, 기본 2.0(144dpi). 작은 글씨·첨자가 깨지면 2.8 |
| `--min-image-area` | 쪽 면적의 이 비율(%) 미만 그림은 장식으로 보고 저장하지 않는다. 기본 1.5, 다 받으려면 0 |
| `--max-tokens` | 블록당 생성 상한, 기본 2048. 환각 폭주를 자른다 |
| `--concurrency` | VL 동시 요청, 기본 1. 올리지 않는다. 동시 요청에서 블록이 「i e r e…」로 퇴화했고 1 이 오히려 빨랐다 |
| `--no-image-text` | 그림 안 글자 OCR 을 끈다. 기본은 켜짐이고 그림 아래 `> 그림 안 글자: …` 줄이 붙는다(그림 블록당 VL 호출 한 번) |
| `--keep-server` | 끝나도 서버를 내리지 않는다. 연달아 여러 번 돌릴 때 |
| `--overwrite` | 같은 이름의 출력을 덮어쓴다. 기본은 시작하기 전에 멈춘다. `raw/` 에 커밋한 추출본에는 쓰지 않는다. 일부 쪽만 다시 돌릴 때도 다른 `--name` 을 준다 |
| `--port` · `--model` | 서버 포트(8111)·가중치(`mlx-community/PaddleOCR-VL-1.6-5bit`) |

실측(M-series, 2026-09-09~10): 교재 스캔 슬라이드 83장 5.4분(장당 4초), 텍스트 슬라이드 장당 4~5초, 디지털 PDF 2쪽 15~19초.

| 입력 | 처리 | 주의 |
|---|---|---|
| `.pdf` | 쪽을 렌더해 추출 | 텍스트 레이어가 있어도 OCR 경로다. 머리의 「텍스트 레이어가 있던 쪽」이 전부면 `pdftotext -layout` 으로 교차 확인할 수 있다 |
| `.pptx` `.ppt` `.odp` | LibreOffice 로 PDF 렌더, 슬라이드 = 쪽 | 잘라 붙인 그림은 잘린 대로 나온다. 원본 그림의 나머지가 다음 장에 있으면 그것은 다음 장이다. OMML 수식도 렌더돼 읽힌다. 한글 폰트가 빠지는 문제와 격리 프로필은 soguem-knowledge:vault 의 `references/raw.md` |
| `.docx` `.doc` `.odt` `.xlsx` | LibreOffice 로 PDF 렌더 | `soguem wiki add` 는 DOCX 를 pandoc 으로, 표 문서를 LibreOffice HTML 로 넣는다. 이 경로는 쪽 모양이 필요할 때다 |
| `.png` `.jpg` … | 그대로 한 쪽 | 여러 장이면 파일을 여러 개 넘긴다 |

받지 않는 것: `.hwp`(변환 수단이 없다), 손글씨.

## 추출 뒤에 할 일

1. 머리 블록을 읽는다. 「반복 환각으로 버린 블록 N개 (쪽 …)」가 있으면 그 쪽은 원본을 열어 무엇이 있었는지 본다. 「블록이 하나도 안 나온 쪽」은 빈 쪽이거나 레이아웃이 못 잡은 것이니 `--scale 2.8` 로 그 쪽만 다시 돌린다. 빈 결과를 조용히 넘기지 않는다.
2. 「수식 안의 낯선 글자 N곳」은 한자·로마숫자가 수식에 들어간 자리다. 교재가 계수·부호 자리를 빈칸으로 정렬한 곳에서 VLM 이 빈칸과 뒤따르는 숫자를 없는 글자로 뭉갰거나(" 14"→"Ⅴ", 배율·크롭을 바꿔도 같은 자리에 같은 글자), 수식 사이의 한국어를 한자로 읽은 것("이다"→"宕다")이다. `⟨?글자⟩` 로 감싸 두니 한자는 한국어 조각으로 짐작하고, 로마숫자 자리는 값을 인용하기 전에 원본을 본다. 원문자(①)는 진짜 표기라 그대로 둔다. 「계수 자리의 그리스 문자」는 고유값 λ 처럼 진짜일 수 있어 바꾸지 않았다.
3. 오인식의 결을 안다. 본문 한국어와 행렬·수식은 잘 읽지만 장식 라벨(예제·정의 배지)과 작은 첨자를 자주 틀리고, 「피벗」→「피병」 같은 자모 오인식도 드물게 있다. 위키 쪽에 옮길 때 바로잡고 추출본은 고치지 않는다.
4. 그림은 이미지로 남고 안의 글자만 따라온다. 흐름도는 「그림 안 글자」 줄로 대개 충분하다. 그래프·도표의 뜻은 `<이름>_imgs/` 의 파일을 열어 눈으로 옮기고, 어떤 그림을 어떻게 읽었는지 위키 쪽에 적는다. 인용하는 쪽의 그림만 연다.
5. 쪽 번호·좌표를 근거로 댈 때는 JSON 을 본다. 블록마다 `label`·`bbox`·`order` 가 있고, 버린 블록은 `dropped`·`skipped`, 바꾼 글자는 `phantom`, 의심 그리스 문자는 `greek_coef`, 그림 안 글자는 `text` 로 남는다.

## 위키에 넣을 때

이 스킬은 뽑기와 결과 읽기까지다. 원본을 `raw/` 에 넣는 것은 `soguem wiki add`(soguem-knowledge:vault 의 ingest)이고, 추출본을 읽어 source 쪽을 쓰는 것은 soguem-knowledge:page-write 스킬이다. 머리 블록에 적힌 버린 블록과 그림으로만 남은 도표가 그 쪽 「한계」의 재료다.

## 하지 않는 것

텍스트 레이어를 우선하는 무손실 추출은 넣지 않았다. 엔진이 둘이면 모드 선택이 생기고 그 판단이 늘 틀렸다. 원문 그대로가 필요하면 `pdftotext -layout` 한 줄이다. 번역과 요약도 여기서 하지 않는다. 읽는 쪽(soguem-knowledge:page-write)의 일이다.
