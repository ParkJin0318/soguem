---
name: transcribe
description: >-
  `soguem wiki transcribe` 로 음성·영상을 완전 로컬(mlx-whisper)에서 시각이 붙은 마크다운 전사본으로 만들고, 전사가 조용히 빠뜨린 구간을
  커버리지 검사로 찾아 다시 묻는다. 전사 뒤에 미전사 초·깨진 창·반복 접음을 읽는다. `soguem wiki add` 가 vault 에 음성·영상을 넣을 때
  부르는 도구이고, 원본을 넣지 않고 결과만 볼 때 직접 부른다. "전사해줘", "받아쓰기", "이 영상 내용 텍스트로", "강의 녹화 전사",
  "회의 녹음 옮겨줘", "자막 뽑아줘" 같은 요청에 쓴다. 앱이 녹음한 미팅은 이 길이 아니라 soguem-meeting:cli 다. 환경과 판 고정은 soguem-knowledge:vault 의 references/tools.md.
allowed-tools: >-
  Bash(soguem wiki transcribe:*) Bash(soguem wiki setup:*)
---

# 전사 (soguem-knowledge:transcribe)

`soguem wiki transcribe <파일> --out-dir <곳>` 은 음성·영상을 `<이름>-전사.md` 로 바꾼다(soguem 의 `server/core/data/integrations/wiki/resources/transcribe.py`, mlx-whisper). 완전 로컬이라 파일이 밖으로 나가지 않는다. `soguem wiki add` 가 음성·영상을 넣을 때 같은 도구를 부르니, 원본을 넣는 길이면 soguem-knowledge:vault 의 ingest 절차를 따르고 결과를 읽을 때 이 스킬의 「전사 뒤에 할 일」을 본다.

`soguem wiki transcribe` 뒤의 인자는 스크립트에 그대로 간다(옵션은 아래 표). vault 를 읽지 않아 어느 디렉터리에서든 같은 명령이다. 바깥 명령 ffmpeg·ffprobe 가 있어야 한다. 환경(uv 전용 환경, 미리 갖추는 `soguem wiki setup`)은 soguem-knowledge:vault 의 `references/tools.md`(`${CLAUDE_SKILL_DIR}/../vault/references/tools.md`) 다.

## 작동

핵심은 모델이 아니라 커버리지 검사다. whisper 는 창 하나가 무음으로 판정되면 그 창만 통째로 빠뜨린 채 성공을 돌려준다. 검사가 없으면 절반이 사라져도 모른다(회의 녹음 한 건이 53% 유실된 채 완료로 남은 적이 있다). 스크립트는 빈 구간을 세고, 있으면 그 구간만 잘라 다시 묻고, 끝내 못 채운 초를 프론트매터 `transcript_missing_seconds` 에 남긴다.

규칙: 청킹·게인 없이 30초 창을 차례로 돌리고, 갭은 10초부터 보고, 재전사에서는 `no_speech_threshold` 0.95 하나만 완화하고, 연속 중복 줄을 접고, 결측은 접기 전에 센다. 압축률·로그확률·온도 폴백 임계는 건드리지 않는다. 환각 루프 차단기라 풀면 같은 문장이 수백 줄 나온다. 같은 규칙을 soguem 앱의 미팅 전사가 쓰니 규칙을 바꾸면 그쪽과 맞는지 본다.

파일 여러 개를 한 번에 넘기면 모델을 한 번만 올린다. `--name` 은 입력 순서대로 출력 이름 겸 제목이 되고, 스크립트가 「-전사」를 스스로 붙인다(이름에 미리 넣지 않는다). ffmpeg 가 읽는 형식은 그대로 받는다.

```bash
soguem wiki transcribe talk_1.mp4 talk_2.mp4 --name 1부 --name 2부 --out-dir ./out \
  --meta "series: sample-talk" --meta "part: 1" --prompt "검색 시스템 세미나다. BM25 와 재순위 모델을 다룬다."
```

| 옵션 | 쓰임 |
|---|---|
| `--prompt` · `--prompt-file` | 고유명사·전문용어를 미리 알려 준다. 결과 차이가 가장 큰 옵션이다. 용어를 늘어놓지 말고 한국어 한두 문장으로 쓴다. 고유명사 48개를 나열했더니 117분 녹음이 19분에서 끝났는데 미전사는 83초로 찍혔다 |
| `--meta "key: value"` | 프론트매터에 줄을 더한다(반복 가능) |
| `--by` · `--type` | 프론트매터 `generated.by`·`type`(기본 `transcript`) |
| `--lang` | 기본 `ko`. 다국어면 언어별로 나눠 돌린다 |
| `--model` | 기본 `mlx-community/whisper-large-v3-turbo` |
| `--gap-min` | 갭으로 볼 최소 초(기본 10) |
| `--no-second-pass` · `--json` | 재전사 끄기 · 세그먼트 원본을 `<이름>-세그먼트.json` 으로 저장 |
| `--overwrite` | 같은 이름의 출력을 덮어쓴다. 기본은 시작하기 전에 멈춘다. `raw/` 에 커밋한 전사본에는 쓰지 않고 다른 `--name` 으로 새 파일을 만든다 |

30분 녹음 한 편에 약 1분 30초(M-series). 10분을 넘길 만한 긴 녹음은 nohup 으로 떼어 돌린다(soguem-knowledge:vault 「명령」).

## 전사 뒤에 할 일

1. 「미전사 N초」를 읽는다. 0 이 아니면 그 구간이 실제로 무음인지 보고, 무음이 아니면 알린다. 숫자는 파일에 남으니 고쳐 쓰지 않는다.
2. 미전사 0 이어도 깨진 창이 있을 수 있다. 「c-A, A, A…」처럼 한글 없는 줄로 채운 30초 창은 전사된 것으로 잡힌다. 줄 수와 마지막 시각을 녹음 길이와 견주고 한글 없는 줄을 따로 센다.
3. 「반복 접음 N줄」은 말미 무음에서 같은 문장을 되풀이하는 알려진 환각을 접은 것이다. 정상이다.
4. 인명·용어 오인식이 남는다. 위키 쪽에 옮길 때 바로잡고 전사 파일은 고치지 않는다.

## 위키에 넣을 때

이 스킬은 전사와 결과 읽기까지다. 원본을 `raw/` 에 넣는 것은 `soguem wiki add`(soguem-knowledge:vault 의 ingest)이고, 전사본을 읽어 source 쪽을 쓰는 것은 soguem-knowledge:page-write 스킬이다. 음성·영상 파일은 `raw/` 에 두지 않는다(`soguem wiki check` 가 막고, 다시 구할 곳은 manifest 에 남는다). 미전사 초와 깨진 창은 그 쪽 「한계」에 적는다.

## 하지 않는 것

화자 분리, 자동 게인 보정, 에코 제거는 넣지 않았다. 강의·인터뷰 같은 단일 화자 녹음에서는 이득 없이 실패 지점만 늘린다. 여러 화자를 갈라야 하면 그때 따로 정한다.

Apple Silicon 이 아니면 mlx 가 돌지 않는다. 다른 기계로 옮길 때는 faster-whisper 로 갈아타되 커버리지 검사(빈 구간을 세고 그 구간만 다시 묻기)는 그대로 옮긴다. 그것이 이 도구의 알맹이다.
