# 쓰기 도구 (soguem wiki)

원본을 넣고 위키를 검사·점검하는 도구는 soguem CLI 의 `soguem wiki` 다. 2026-11-10 에 vault 에 있던 Python 엔진 `kb` 에서 옮겼다. vault 는 지금 폴더에서 위로 `vault.json` 을 찾아 정하므로 vault 안에서는 그냥 부르고, 밖에서는 `--vault <vault 폴더>` 를 준다(extract·transcribe·tone 은 vault 를 읽지 않아 어디서든 부른다). 규칙 값은 vault 루트의 `vault.json` 이다. 옵션과 돌린 뒤 할 일은 스킬과 soguem-knowledge:vault 에 있다.

| 명령 | 하는 일 | 쓰는 법 |
|---|---|---|
| `soguem wiki add <파일·디렉터리·주소>` | 원본을 바꿔 `raw/<YYYYMMDD>-<slug>/` 에 넣고 manifest 에 한 줄을 더한다 | [raw.md](raw.md), soguem-knowledge:vault 의 ingest |
| `soguem wiki extract <파일> --out-dir <곳>` | PDF·PPTX·DOCX·이미지 → `<이름>.md` + `<이름>.json` + `<이름>_imgs/` (PaddleOCR-VL-1.6). 원본을 넣지 않고 결과만 본다 | soguem-knowledge:extract 스킬 |
| `soguem wiki transcribe <파일> --out-dir <곳>` | 음성·영상 → `<이름>-전사.md` (TinyASR, 커버리지 검사). 원본을 넣지 않고 결과만 본다 | soguem-knowledge:transcribe 스킬 |
| `soguem wiki check` | 원본·위키 규칙 검사. 위반이 있으면 1 로 끝난다 | soguem-knowledge:vault |
| `soguem wiki index` | `wiki/index.html` 을 다시 만든다 | soguem-knowledge:vault |
| `soguem wiki verify [<쪽>…]` | 쪽을 쓴 뒤의 규칙·짜임·원본 대조 | soguem-knowledge:page-write 4단계 |
| `soguem wiki lint` | 사람이 판단할 점검 후보 | soguem-knowledge:vault 의 lint |
| `soguem wiki hook page\|git` | knowledge 팩의 훅. page 는 쪽을 쓴 직후의 검증(PostToolUse), git 은 vault 의 git 에 커밋 전 `soguem wiki check` 를 까는 것(SessionStart). 팩이 없는 곳에서 손으로 깔 때도 `soguem wiki hook git` | soguem-knowledge:page-write 「자동으로 도는 것」 |
| `soguem wiki setup [--only extract,transcribe,web]` | add·extract·transcribe 의 파이썬 환경과 OCR·전사 모델을 미리 갖추고 바깥 명령이 있는지 본다 | 아래 「환경」 |

extract·transcribe 뒤의 인자는 스크립트에 그대로 간다.

## 환경

- add·extract·transcribe 의 파이썬 몫(추출·전사·웹 본문 뽑기·그림 줄이기)은 soguem 가 스크립트로 들고 다닌다. uv 가 스크립트마다 lock 대로 전용 환경을 만든다(추출 1GB 남짓, VLM 서버 800MB 남짓). 위키를 켠 앱은 뜰 때 환경과 모델이 빠졌으면 스스로 갖춘다(설정의 준비 상태 「문서 추출·전사 도구」). 손으로 갖추려면 `soguem wiki setup` 이다. 둘 다 없으면 처음 부를 때 환경과 모델을 받느라 몇 분 걸린다. VL 가중치 774MB 는 Hugging Face 캐시, 레이아웃 모델은 `~/.paddlex/`, 전사 모델(언어마다 약 40MB)은 앱 데이터 폴더의 `transcription/` 에 둔다. 전사 모델은 앱의 미팅 전사와 같은 파일이다.
- uv 가 있어야 한다(`brew install uv`). Apple Silicon 이어야 추출의 mlx 가 돈다.
- 바깥 명령: LibreOffice(오피스 파일을 PDF·HTML 로), pandoc(DOCX), poppler 의 `pdftotext`·`pdffonts`(슬라이드 PDF 의 한글 폰트 확인), ffmpeg·ffprobe(전사의 길이 측정과 소리 변환). `soguem wiki setup` 이 있는지 알린다.
- 추출 서버 기록은 `~/.cache/soguem-cli/wiki-tools/logs/mlx-server.log` 다.
- 스크립트의 판·의존성은 soguem 레포의 `rust/crates/server-data/resources/wiki/` 에 있는 스크립트 머리와 그 옆의 lock 파일이다. 전사 모델의 판은 `rust/crates/server-data/resources/transcription/setup-transcription.sh` 에 있다.
